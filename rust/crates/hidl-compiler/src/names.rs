use super::*;
use hidl_syntax::{NodeKind as N, TokenKind};

pub(crate) fn bindings(file: &File<'_>, id: NodeId) -> Vec<Span> {
    let node = &file.ast.nodes[id];
    if let Some(name) = node.name {
        return vec![name];
    }
    let mut spans = vec![];
    let mut todo = vec![id];
    while let Some(i) = todo.pop() {
        let n = &file.ast.nodes[i];
        if n.kind == N::Name {
            spans.extend(n.name);
        } else if i == id || n.kind == N::Pattern {
            todo.extend(n.children.iter().rev().filter(|&&c| {
                let kind = file.ast.nodes[c].kind;
                kind == N::Pattern || (n.kind == N::Pattern && kind == N::Name)
            }));
        }
    }
    spans
}

pub(crate) fn declaration(kind: N) -> bool {
    matches!(
        kind,
        N::Let
            | N::Var
            | N::Const
            | N::Function
            | N::Class
            | N::Interface
            | N::Enum
            | N::Union
            | N::Style
            | N::Shape
    )
}

pub(crate) fn is_type(kind: N) -> bool {
    matches!(
        kind,
        N::Class | N::Interface | N::Enum | N::Union | N::Shape | N::TypeParameter
    )
}

pub(crate) fn variable(kind: N) -> bool {
    matches!(kind, N::Let | N::Var | N::Const)
}

pub(crate) fn globals(
    i: usize,
    f: &File<'_>,
    frame: &mut Frame,
    errors: &mut Vec<Diagnostic>,
) -> Scope {
    let mut scope = Scope::new();
    let mut classes = vec![];
    for &class in &f.ast.nodes[f.ast.root].children {
        let name = f.ast.nodes[class]
            .name
            .and_then(|name| name.text(f.source))
            .unwrap_or_default();
        classes.extend(f.ast.statics(class).map(|id| (id, name)));
        classes.push((class, ""));
    }
    for (id, class) in classes {
        let node = &f.ast.nodes[id];
        if !declaration(node.kind) {
            continue;
        }
        let start = node
            .children
            .iter()
            .map(|&c| &f.ast.nodes[c])
            .take_while(|c| c.kind == N::Annotation)
            .last()
            .map_or(node.span.start, |a| a.span.end);
        let exported = !f
            .ast
            .tokens_in(Span {
                start,
                end: node.span.end,
            })
            .first()
            .is_some_and(|t| matches!(t.span.text(f.source), Some("private" | "internal")));
        for span in bindings(f, id) {
            let name = static_name(class, span.text(f.source).unwrap());
            let site = Site { file: i, span };
            // `_` is for what nobody needs, so there may be several.
            if let Some(prev) = scope.get(&name).filter(|_| name != "_") {
                // In an editor both sides of an `@if` are there. A compiler gets the one that counts.
                if [id, frame.slots[prev.index].node]
                    .iter()
                    .any(|&id| crate::chosen::is_guarded(&f.ast, id))
                {
                    continue;
                }
                errors.push(duplicate(site, &frame.slots[prev.index]));
                continue;
            }
            scope.insert(
                name.clone(),
                Slot {
                    frame: i,
                    index: frame.slots.len(),
                },
            );
            frame.slots.push(Binding {
                name,
                site,
                node: id,
                exported: exported && class.is_empty(),
                captured: false,
                per_iteration: false,
                is_type: is_type(node.kind),
                inherited: false,
            });
        }
    }
    scope
}

/// What a static member is called in the scope of its file. No other name has a dot in it.
pub(crate) fn static_name(class: &str, member: &str) -> String {
    match class {
        "" => member.to_owned(),
        _ => format!("{class}.{member}"),
    }
}

pub(crate) fn duplicate(site: Site, prev: &Binding) -> Diagnostic {
    let name = prev.name.rsplit('.').next().unwrap_or_default();
    let mut e = site.error("R003", format!("'{name}' is there twice"));
    e.related.push(prev.site);
    e
}

/// The one candidate `name` is probably a misspelling of.
pub(crate) fn typo<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    hidl_syntax::layouts::nearest(name, candidates).map(str::to_owned)
}

/// Says that `what` has no member `name`, and what it has. The member that was probably meant comes beside it.
pub(crate) fn no_member(what: &str, name: &str, members: &[impl AsRef<str>]) -> (String, Option<String>) {
    let candidates = || members.iter().map(AsRef::as_ref);
    let suggestion = habit(name)
        .filter(|own| candidates().any(|member| member == *own))
        .map(str::to_owned)
        .or_else(|| typo(name, candidates()))
        .or_else(|| longer(name, candidates()));
    let mut message = format!("{what} has no member '{name}'.");
    if let Some(member) = &suggestion {
        message.push_str(&format!(" Did you mean '{member}'?"));
    } else if let Some((last, rest)) = members.split_last()
        && members.len() <= 16
    {
        let rest: Vec<_> = rest.iter().map(AsRef::as_ref).collect();
        message.push_str(&match rest[..] {
            [] => format!(" It has {}.", last.as_ref()),
            _ => format!(" It has {} and {}.", rest.join(", "), last.as_ref()),
        });
    }
    (message, suggestion)
}

/// What is said about a name that has no value yet where it is read.
pub(crate) fn too_early(name: &str) -> String {
    format!("'{name}' has no value yet here. What stands above it runs first")
}

/// What is said to somebody who isn't in `class` about something it keeps for itself.
pub(crate) fn private(name: &str, class: &str) -> String {
    format!("'{name}' is private in {class}, so only {class} itself can use it. What stands below `public:` is for everybody.")
}

/// The one candidate that has `name` as one of its words, as `order_in_layer` has `order`.
pub(crate) fn longer<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut found = candidates.filter(|candidate| candidate.split('_').any(|word| word == name));
    let only = found.next()?;
    found.next().is_none().then(|| only.to_owned())
}

pub(crate) fn unknown<'a>(
    site: Site,
    name: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Diagnostic {
    let mut err = site.error("R001", format!("Unknown name '{name}'"));
    let candidates: Vec<_> = candidates.collect();
    if let Some(&(_, own)) = ELSEWHERE.iter().find(|(other, _)| *other == name) {
        match plain(own) {
            true => err.suggestion = Some(own.to_owned()),
            false => err.message.push_str(&format!(". {own}")),
        }
    } else if crate::library::signature(&format!("math.{name}")).is_some() {
        err.suggestion = Some(format!("math.{name}"));
    } else {
        err.suggestion = typo(name, candidates.iter().copied());
    }
    err
}

/// What other languages call a member of a list or a text, for names too far from it to be a slip.
pub fn habit(name: &str) -> Option<&'static str> {
    Some(match name {
        "remove_at" | "delete" | "erase" => "remove",
        "add" | "append" | "push_back" | "Add" => "push",
        "where" | "Where" => "filter",
        "select" | "Select" => "map",
        "order_by" | "OrderBy" | "sortBy" | "sort" => "sort_by",
        "FirstOrDefault" | "find_first" => "find",
        "some" | "exists" | "Any" => "any",
        "every" | "All" => "all",
        "MinBy" | "minBy" | "min" => "min_by",
        "MaxBy" | "maxBy" | "max" => "max_by",
        "Insert" | "insert_at" => "insert",
        "pop_back" => "pop",
        "Clear" | "remove_all" | "removeAll" | "delete_all" => "clear",
        "size" | "len" | "count" | "Count" | "Length" => "length",
        _ => return None,
    })
}

/// The name a component of this type gets if nobody says another: `controller` for a `PlayerController`.
pub fn field_for(ty: &str) -> String {
    let last = ty.rfind(char::is_uppercase).unwrap_or(0);
    ty[last..].to_lowercase()
}

/// Why the computed member `name` can't be set.
pub(crate) fn worked_out(name: &str) -> String {
    format!("'{name}' is worked out each time somebody reads it, so it can't be set. Change what it is made of.")
}

/// What a list has.
pub(crate) const LIST: &[&str] = &[
    "length", "push", "pop", "insert", "remove", "clear", "map", "filter", "find", "any", "all", "sort_by", "min_by", "max_by",
];

/// What people ask a list, a text or a map from habit, `of` being how that is written (a long one is named by its module), and how HIDL asks it.
pub fn asked(module: &str, of: Option<&str>, name: &str) -> Option<String> {
    let of = of.filter(|of| of.len() <= 30 && !of.contains(' ')).unwrap_or(module);
    let sample = if module == "list" { "2" } else { "\"a\"" };
    Some(match name {
        "contains" | "Contains" | "includes" | "has" | "has_key" | "contains_key" | "ContainsKey" => {
            format!("`in` asks that, as in `{sample} in {of}`.")
        }
        "keys" | "Keys" | "values" | "Values" | "with" | "without" if module == "map" => {
            format!("Write `core.map.{}({})`.", name.to_lowercase(), if name.starts_with("with") { "…" } else { of })
        }
        "add" | "Add" | "set" | "put" | "insert" if module == "map" => format!("Write `{of}[\"a\"] = value;`."),
        "is_empty" | "isEmpty" | "IsEmpty" | "empty" => format!("Write `{of}.length == 0`."),
        "first" | "First" if module == "list" => format!("The first item is `{of}[0]`, and `{of}.find(x => …)` looks for one."),
        "join" | "Join" if module == "list" => format!("Write `core.text.join({of}, \", \")`."),
        "last" | "Last" if module == "list" => format!("The last item is `{of}[^1]`."),
        _ => return None,
    })
}

fn plain(name: &str) -> bool {
    name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// What people write from habit, and what that is in HIDL. Only for a name that is nothing here.
const ELSEWHERE: &[(&str, &str)] = &[
    ("string", "text"),
    ("String", "text"),
    ("str", "text"),
    ("char", "text"),
    ("double", "float"),
    ("Single", "f32"),
    ("integer", "int"),
    ("Integer", "int"),
    ("long", "int"),
    ("i32", "int"),
    ("u32", "int"),
    ("usize", "int"),
    ("boolean", "bool"),
    ("Boolean", "bool"),
    ("var", "dynamic"),
    ("any", "dynamic"),
    ("object", "dynamic"),
    ("Array", "list"),
    ("array", "list"),
    ("Vec", "list"),
    ("vector", "list"),
    ("Dictionary", "map"),
    ("dict", "map"),
    ("HashMap", "map"),
    ("Vector2", "vec2"),
    ("Vector3", "vec3"),
    ("Vector4", "vec4"),
    ("Quaternion", "quat"),
    ("Mathf", "math"),
    ("True", "true"),
    ("False", "false"),
    ("None", "null"),
    ("nil", "null"),
    ("NULL", "null"),
    ("nullptr", "null"),
    ("undefined", "null"),
    ("self", "this"),
    ("super", "base"),
    ("console", "`println(value);` prints a line"),
    ("Console", "`println(value);` prints a line"),
    ("Debug", "`println(value);` prints a line"),
    ("printf", "`println(value);` prints a line"),
    ("puts", "`println(value);` prints a line"),
    ("len", "`items.length` is how many items a list has, or letters a text"),
    ("readline", "read_line"),
    ("ReadLine", "read_line"),
    ("readLine", "read_line"),
    ("prompt", "read_line"),
    ("gets", "read_line"),
    ("scanf", "read_line"),
    ("Instantiate", SPAWN),
    ("instantiate", SPAWN),
    ("Destroy", "destroy"),
    ("queue_free", "`destroy(me);` ends the entity the behaviour is on"),
    ("LoadScene", NEXT),
    ("load_scene", NEXT),
    ("SceneManager", NEXT),
    ("get_tree", NEXT),
    ("FindObjectOfType", NAMED),
    ("Random", "random"),
    (
        "physics",
        "`physics2d.raycast(from, direction, distance)` asks what lies ahead, and `physics3d.raycast` in a 3D game",
    ),
    ("range", "`for i in 0..10` counts from 0 to 9"),
    (
        "rand",
        "`random.int(1, 6)` gives a whole number, `random.float(0, 1)` any between",
    ),
    (
        "randf",
        "`random.int(1, 6)` gives a whole number, `random.float(0, 1)` any between",
    ),
    (
        "randi",
        "`random.int(1, 6)` gives a whole number, `random.float(0, 1)` any between",
    ),
    (
        "randint",
        "`random.int(1, 6)` gives a whole number, `random.float(0, 1)` any between",
    ),
    (
        "deltaTime",
        "`dt` in `on fixed_tick(dt)` is the time since the last step",
    ),
    (
        "setTimeout",
        "`await 2s;` waits in the middle of a function",
    ),
    ("sleep", "`await 2s;` waits in the middle of a function"),
    (
        "start_coroutine",
        "`await 2s;` waits in the middle of any function",
    ),
    (
        "StartCoroutine",
        "`await 2s;` waits in the middle of any function",
    ),
    (
        "Time",
        "`dt` in `on fixed_tick(dt)` is the time since the last step",
    ),
    (
        "delta",
        "`dt` in `on fixed_tick(dt)` is the time since the last step",
    ),
    ("GetComponent", PART),
    ("get_component", PART),
    ("get_node", PART),
    ("transform", PLACE),
    ("gameObject", "me"),
    (
        "KeyCode",
        "`input.down(actions.jump)` asks for an action, whose keys stand in `project.hor`",
    ),
    ("Input", "input"),
    ("Math", "math"),
    ("List", "list"),
    ("Map", "map"),
    ("set", SET),
    ("Set", SET),
    ("HashSet", SET),
    ("sorted", "`core.list.sort(numbers)` gives them in order"),
    ("enumerate", "`for i, item in items` has the place too"),
    (
        "zip",
        "`for i, item in items` has the place too, and `others[i]` is the one beside it",
    ),
    ("parseInt", "`core.text.int(word)` reads a whole number"),
    ("parseFloat", "`core.text.float(word)` reads a number"),
    ("signal", "event"),
    ("lambda", "`x => x + 1` is a function without a name"),
    (
        "Some",
        "What may be missing has a `?` behind its type, and is a value or `null`",
    ),
];
/// The same for names that mean something only in a behaviour. A program may have forgotten its own `find`.
pub(crate) const IN_A_BEHAVIOUR: &[(&str, &str)] = &[
    ("find", NAMED),
    ("Find", NAMED),
    ("position", PLACE),
    ("rotation", PLACE),
    ("at", PLACE),
    ("velocity", "`me.body.velocity` is how fast it moves, if `body` is the name of its character body or rigid body"),
];
const SPAWN: &str = "`spawn(prefabs.name, at: place);` makes a new one";
const NEXT: &str = "`change_scene(scenes.name);` goes to another scene";
const NAMED: &str = "`scene.Hero` is an entity by its name, and `world.query(enemy)` gives all with that tag";
const PLACE: &str = "`me.at` is the place of the entity the behaviour is on, and `me.rotation` how it is turned";
const PART: &str = "`expects { body: CharacterBody2D }` names a component of the entity, and `me.body` is that one";
const SET: &str =
    "A `map<text, bool>` does what a set does, `seen[name] = true` and `name in seen`";

/// Components as other engines call them, without their `2D` or `3D`, and what that is here.
const PARTS: &[(&str, &str)] = &[
    (
        "StaticBody",
        "A `Collider3D` without a body beside it stands still, and so does a `RigidBody2D { kind: static }`",
    ),
    ("Rigidbody", "RigidBody"),
    ("BoxCollider", COLLIDER),
    ("SphereCollider", COLLIDER),
    ("CircleCollider", COLLIDER),
    ("CapsuleCollider", COLLIDER),
    ("MeshCollider", COLLIDER),
    ("CollisionShape", COLLIDER),
    (
        "Area",
        "A collider with `sensor: true` notices what touches it and stops nothing",
    ),
    ("CharacterController", "CharacterBody"),
    ("KinematicBody", "CharacterBody"),
    ("Mesh", MESH),
    ("MeshInstance", MESH),
    ("MeshRenderer", MESH),
    ("MeshFilter", MESH),
    ("SpriteRenderer", "Sprite"),
    ("AnimatedSprite", "Animator"),
    ("AnimationPlayer", "Animator"),
    ("Animation", "Animator"),
    (
        "PointLight",
        "In 2D it is a `Light2D`, and in 3D an `OmniLight3D`",
    ),
    (
        "Sun",
        "In 2D it is a `Light2D { type: directional }`, and in 3D a `DirectionalLight3D`",
    ),
    ("AudioStreamPlayer", "AudioSource"),
    ("AudioPlayer", "AudioSource"),
    ("ParticleSystem", "ParticleEmitter"),
    ("CPUParticles", "ParticleEmitter"),
    ("GPUParticles", "ParticleEmitter"),
    (
        "Label",
        "A `Text2D` stands in the world, and a layout in a `CanvasLayer` over it",
    ),
    (
        "Timer",
        "A behaviour waits with `await 2s;`, and needs no component for it",
    ),
    (
        "RayCast",
        "A script asks with `physics2d.raycast(from, direction, distance)`, and with `physics3d.raycast` in a 3D game",
    ),
    ("Node", "An entity in an entity is written `entity Arm { }`"),
    ("Transform", "The entity has its place itself, as in `entity Lamp { at: (0, 4), rotation: 90deg }`"),
];
const COLLIDER: &str = "One component has all shapes, `Collider3D { shape: sphere, radius: 0.5 }` and `Collider2D { shape: box }`";
const MESH: &str = "`NaniteMesh3D { asset: \"assets/chair.glb\" }` shows a model, and `PrototypeBlock3D` a plain block";

/// What the component `name` of another engine is here: a name, or a sentence.
pub fn part_elsewhere(
    name: &str,
    is_3d: bool,
) -> Option<std::result::Result<String, &'static str>> {
    let bare = name.trim_end_matches("2D").trim_end_matches("3D");
    let &(_, own) = PARTS.iter().find(|(other, _)| *other == bare)?;
    Some(match plain(own) {
        true => Ok(format!("{own}{}", if is_3d { "3D" } else { "2D" })),
        false => Err(own),
    })
}

pub(crate) fn words<'a>(f: &'a File<'_>, span: Span) -> impl Iterator<Item = Span> + 'a {
    f.ast
        .tokens_in(span)
        .iter()
        .filter(|t| t.kind == TokenKind::Word)
        .map(|t| t.span)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay::schema::{D2, D3};

    #[test]
    fn what_a_component_is_called_here_is_there() {
        for (name, _) in PARTS {
            for (schema, is_3d) in [(&D2, false), (&D3, true)] {
                let kind = if is_3d { "3D" } else { "2D" };
                let name = format!("{name}{kind}");
                assert!(schema.component(&name).is_none(), "{name}");
                if let Some(Ok(own)) = part_elsewhere(&name, is_3d)
                    && own != "Sprite3D"
                {
                    assert!(schema.component(&own).is_some(), "{name} {own}");
                }
            }
        }
        assert_eq!(
            part_elsewhere("Rigidbody", true),
            Some(Ok("RigidBody3D".into()))
        );
        assert_eq!(part_elsewhere("Wheel3D", true), None);
    }

    #[test]
    fn names_of_other_languages_are_known_once() {
        let mut seen = std::collections::BTreeSet::new();
        for (name, _) in ELSEWHERE.iter().chain(IN_A_BEHAVIOUR) {
            assert!(seen.insert(name), "{name} is there twice");
        }
    }
}
