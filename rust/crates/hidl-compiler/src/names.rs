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
            | N::Alias
    )
}

pub(crate) fn is_type(kind: N) -> bool {
    matches!(
        kind,
        N::Class | N::Interface | N::Enum | N::Union | N::Shape | N::Alias | N::TypeParameter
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
    // Nobody can name a test, so these stay here. Two files may have one with the same sentence.
    let mut tests = Scope::new();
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
            let is_test = class.is_empty() && hidl_syntax::sentence(&name).is_some();
            let scope = if is_test { &mut tests } else { &mut scope };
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
                exported: exported && class.is_empty() && !is_test,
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
    let mut e = site.error("R003", match hidl_syntax::sentence(&prev.name) {
        Some(_) => format!("There is a test {} already. Its sentence is how it is asked for, so each has its own.", prev.name),
        None => format!("'{name}' is there twice"),
    });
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

/// [`no_member`] for what is called, which was most likely meant to be one of the `functions`.
pub(crate) fn no_member_called(what: &str, name: &str, functions: &[impl AsRef<str>], members: &[impl AsRef<str>]) -> (String, Option<String>) {
    let function = Some(no_member(what, name, functions)).filter(|(_, suggestion)| suggestion.is_some());
    function.unwrap_or_else(|| no_member(what, name, members))
}

/// What is said where the text that is written `of` is asked for a `name` that no text has.
pub(crate) fn no_member_of_text(of: Option<&str>, name: &str) -> (String, Option<String>) {
    if let Some(how) = asked("text", of, name) {
        return (format!("text has no member '{name}'. {how}"), None);
    }
    let (message, suggestion) = no_member("text", name, &["length"]);
    match crate::library::beside("text", name) {
        Some(own) if suggestion.is_none() => {
            (format!("text has no member '{name}'. Write `{own}(…)`, with the text as its first value."), None)
        }
        _ => (message, suggestion),
    }
}

/// What a task has.
pub(crate) const TASK: &[&str] = &["running", "paused", "stop"];

/// What is said where the task that is written `of` is asked for a `name` that no task has.
pub(crate) fn no_member_of_task(of: Option<&str>, name: &str) -> (String, Option<String>) {
    let of = of.filter(|of| of.len() <= 30 && !of.contains(' ')).unwrap_or("task");
    let how = match name.to_ascii_lowercase().replace('_', "").as_str() {
        "done" | "isdone" | "finished" | "isfinished" | "completed" | "complete" | "iscompleted" => {
            format!("`!{of}.running` says whether it is over, and `await {of}` waits for that.")
        }
        "result" | "value" | "wait" | "join" | "then" => format!("`await {of}` waits for its end and gives what comes out of it."),
        "cancel" | "abort" | "kill" => format!("`{of}.stop()` ends it."),
        "pause" | "resume" => format!("`{of}.paused = true` lets it stand still, and with `false` it goes on."),
        _ => return no_member("A task", name, TASK),
    };
    (format!("A task has no member '{name}'. {how}"), None)
}

/// What is said about a name that has no value yet where it is read.
pub(crate) fn too_early(name: &str) -> String {
    format!("'{name}' has no value yet here. What stands above it runs first")
}

/// What is said to somebody who isn't in `class` about something it keeps for itself.
pub(crate) fn private(name: &str, class: &str) -> String {
    format!("'{name}' is private in {class}, so only {class} itself can use it. What stands below `public:` is for everybody.")
}

/// The one candidate that has `name` as one of its words, as `order_in_layer` has `order`, or that is one of the words of
/// `name`, as `pressed` is one of `is_pressed`.
pub(crate) fn longer<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let has = |whole: &str, one: &str| whole.split('_').any(|word| word == one);
    // `is_on` isn't meant to be an `on`.
    let mut found = candidates.filter(|candidate| has(candidate, name) || candidate.len() > 3 && has(name, candidate));
    let only = found.next()?;
    found.next().is_none().then(|| only.to_owned())
}

/// The candidates that have a word of `name` or that `name` has, as `remove_dir` and `remove_file` for `remove`.
pub(crate) fn related<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let words: Vec<_> = name.split('_').filter(|word| word.len() > 2).collect();
    candidates.filter(|candidate| candidate.split('_').any(|word| words.contains(&word))).collect()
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
    let ty = ty.trim_end_matches("2D").trim_end_matches("3D");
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
    "sum",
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
    ("range", "`for i in 0..10` counts from 0 to 9, and `for i in 1 to 10` from 1 to 10"),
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
    ("wait", "`await 2s;` waits, and in `race(…)` and `all(…)` a time stands alone, as in `race(ask(), 2s)`"),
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
    ("InvokeRepeating", REPEATS),
    ("yield", "`await 1fr;` waits for the next tick, and `await 1s;` for a second"),
    ("AddExplosionForce", EXPLODES),
    ("explode", EXPLODES),
    ("GetComponent", PART),
    ("get_component", PART),
    ("get_node", PART),
    ("transform", PLACE),
    ("gameObject", "me"),
    (
        "KeyCode",
        "`input.held(actions.jump)` asks for an action, whose keys stand in `project.hor`",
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
    ("every", REPEATS),
    ("restart", AGAIN),
    ("reload_scene", AGAIN),
    ("reload_current_scene", AGAIN),
    ("red", COLOR),
    ("green", COLOR),
    ("blue", COLOR),
    ("yellow", COLOR),
    ("white", COLOR),
    ("black", COLOR),
    ("Color", COLOR),
    ("hud", READS),
    ("layout", READS),
    ("ui", READS),
    ("play", "`play_sound(\"assets/coin.wav\");` plays a sound, and `me.animator.play(\"run\");` an animation"),
    ("PlaySound", "play_sound"),
    ("key_pressed", KEYS),
    ("is_key_pressed", KEYS),
    ("GetKeyDown", KEYS),
    ("emit", RAISES),
    ("emit_signal", RAISES),
    ("trigger", RAISES),
    ("timer", "`await 2s;` waits in the middle of a function"),
    ("create_timer", "`await 2s;` waits in the middle of a function"),
    ("invoke", "`await 2s;` waits in the middle of a function"),
    ("seconds", "A time has its unit, as in `await 2s;` and `await 200ms;`"),
];
const KEYS: &str = "`input.pressed(jump)` tells whether an action went down in this tick, whose keys stand in `project.hor`";
const RAISES: &str = "A class with `event died();` calls all who listen with `this.died();`, and `door.died += this.on_died;` listens";
const REPEATS: &str = "`while true { await 1s; … }` does something again and again, in a function that waits";
const EXPLODES: &str = "In a 3D game `physics3d.explode(place, radius: 6, impulse: 6000)` pushes what is near a place, and breaks what can break";
const AGAIN: &str = "`change_scene(scenes.name);` begins a scene, also the one that is running";
const COLOR: &str = "A color is written `0xff4040`, with two digits each for red, green and blue";
const READS: &str = "A layout reads the game by itself, as in `$\"{scene.Game.rules.score}\"`, so a script only changes its own fields";
const SPAWN: &str = "`spawn(prefabs.name, at: place);` makes a new one";
const NEXT: &str = "`change_scene(scenes.name);` goes to another scene";
const NAMED: &str = "`scene.Hero` is an entity by its name, and `world.query(enemy)` gives all with that tag";
const PLACE: &str = "`me.position` is the place of the entity the behaviour is on, and `me.rotation` how it is turned";
const PART: &str = "`expects { body: CharacterBody2D }` names a component of the entity, and `me.body` is that one";
const SET: &str =
    "A `map<text, bool>` does what a set does, `seen[name] = true` and `name in seen`";

const WEATHER: &str =
    "The `Environment3D` has the weather in its groups, as in `Environment3D environment { weather: { rain: 0.8 }, wind: { strength: 0.4 } }`";
const FOG: &str = "The `Environment3D` has the fog in a group, as in `Environment3D environment { fog: { density: 0.02 } }`";
const SKY: &str = "The `Environment3D` has the sky in a group, as in `Environment3D environment { sky: { mode: atmosphere } }`";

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
    ("NaniteMesh", "It is called `Mesh3D`"),
    ("Ground", "It is called `Terrain3D`"),
    ("GroundLayer", "It is called `TerrainLayer3D`"),
    ("StepSound", "It is called `FootstepSound3D`"),
    ("WorldEnvironment", "It is called `Environment3D`"),
    ("Weather", WEATHER),
    ("WindZone", WEATHER),
    ("Fog", FOG),
    ("FogVolume", FOG),
    ("ExponentialHeightFog", FOG),
    ("Skybox", SKY),
    ("SkyAtmosphere", SKY),
    ("PostProcessVolume", "The `Environment3D` has `exposure`, `bloom` and `grading`, and a `Camera3D` its lens"),
    ("Strike", "It is called `HitInfo2D`"),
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
    ("Timeline", CUTSCENE),
    ("PlayableDirector", CUTSCENE),
    ("LevelSequence", CUTSCENE),
    ("Cutscene", CUTSCENE),
    ("VirtualCamera", "Camera"),
    ("CinemachineCamera", "Camera"),
    ("CinemachineVirtualCamera", "Camera"),
    ("NavigationAgent", "It is called `NavMeshAgent3D`"),
    ("NavigationRegion", "It is called `NavMesh3D`"),
    ("NavMeshSurface", "It is called `NavMesh3D`"),
    ("GeometryCollection", "It is called `Breakable3D`"),
    ("Destructible", "It is called `Breakable3D`"),
    ("Spline", "It is called `Path3D`"),
    ("SplineContainer", "It is called `Path3D`"),
    ("Node", "An entity in an entity is written `entity Arm { }`"),
    ("Transform", "The entity has its place itself, as in `entity Lamp { position: (0, 4), rotation: 90deg }`"),
];
const CUTSCENE: &str = "A script tells a cutscene, in an `async func` that `cutscene.play(this.arrival())` plays";
const COLLIDER: &str = "One component has all shapes, `Collider3D { shape: sphere, radius: 0.5 }` and `Collider2D { shape: box }`";
const MESH: &str = "`Mesh3D { asset: \"assets/chair.glb\" }` shows a model, and `PrototypeBlock3D` a plain block";

const BY_NAME: &str = "An entity of the scene is asked for by its name, as in `scene.Hero`.";
const BY_TAG: &str = "`world.query(enemy)` gives all entities with that tag.";
/// What other engines ask an entity, a component or `input` for, each with the names it has there, and how that is done
/// here. A component stands without its `2D` or `3D`.
const ASKED_OF_THE_ENGINE: &[(&str, &[&str], &str)] = &[
    (
        "input",
        &["get_axis", "GetAxis", "GetAxisRaw", "get_action_strength", "get_vector"],
        "`input.axis(move_x)` gives how far an action is pressed, from -1 to 1.",
    ),
    (
        "input",
        &["get_key", "GetKey", "GetButton", "is_action_pressed", "is_key_pressed", "is_down"],
        "`input.held(jump)` tells whether an action is held, whose keys stand in `project.hor`.",
    ),
    (
        "input",
        &["get_key_down", "GetKeyDown", "GetButtonDown", "is_action_just_pressed", "just_pressed"],
        "`input.pressed(jump)` tells whether an action went down in this tick, whose keys stand in `project.hor`.",
    ),
    (
        "input",
        &["mouse_position", "mousePosition", "get_mouse_position"],
        "`input.pointer()` tells where the pointer is.",
    ),
    (
        "CharacterBody",
        &["add_force", "AddForce", "apply_force", "apply_impulse", "apply_central_impulse", "push"],
        "It goes as fast as its `velocity` says. Only a rigid body is pushed.",
    ),
    (
        "CharacterBody",
        &["move", "Move", "move_and_slide", "move_and_collide", "SimpleMove"],
        "Set its `velocity` in `on fixed_tick(dt)`, and the engine moves it.",
    ),
    ("CharacterBody", &["jump", "Jump"], "A jump is a `velocity` that goes up, given when `on_floor()` is true."),
    (
        "RigidBody",
        &["add_force", "AddForce", "apply_force", "add_impulse", "AddImpulse", "apply_central_force", "apply_central_impulse"],
        "`apply_impulse(impulse)` does that, and a force over a tick is the impulse `force * dt`.",
    ),
    ("RigidBody", &["add_explosion_force", "AddExplosionForce"], EXPLOSION),
    ("physics", &["add_explosion", "AddExplosion", "AddExplosionForce", "add_explosion_force", "explosion"], EXPLOSION),
    ("Breakable", &["fracture", "Fracture", "smash", "explode"], "`shatter()` breaks it."),
    ("pipeline3d", &["set_fog", "fog", "fog_density"], "`environment.fog` has it, as in `environment.fog.density = 0.02;`."),
    ("pipeline3d", &["set_bloom", "bloom", "bloom_intensity"], "`environment.bloom` has it, as in `environment.bloom.intensity = 0.3;`."),
    ("pipeline3d", &["exposure", "exposure_bias"], "`environment.exposure` has it, as in `environment.exposure.bias = 1;`."),
    ("pipeline3d", &["gi"], "`environment.gi` has it, as in `environment.gi.mode = probes;`."),
    (
        "NavMeshAgent",
        &["set_destination", "SetDestination", "destination", "target_position", "set_target_position", "go_to", "walk_to"],
        "`await me.agent.move_to(place)` goes there, and gives `false` if it doesn't get there.",
    ),
    (
        "Locomotion",
        &["set_destination", "SetDestination", "destination", "go_to", "move_to"],
        "`await me.walk.walk_to(place)` goes straight there. Around walls a `NavMeshAgent3D` finds the way, with `move_to`.",
    ),
    (
        "Animator",
        &["set_trigger", "SetTrigger", "set_bool", "SetBool", "set_float", "SetFloat", "crossfade", "cross_fade", "CrossFade"],
        "A script says itself which animation plays, with `play(\"run\")`. In 3D `play(\"Run\", 200ms)` goes over to it in that time.",
    ),
    (
        "Camera",
        &["make_current", "MakeCurrent", "current", "is_current", "priority", "Priority", "set_view_target", "SetViewTarget"],
        "`show(fade: 1s)` goes over to this camera, and `show()` cuts to it. `active` tells whether the game is seen through it.",
    ),
    (
        "Entity",
        &["get", "component", "get_component", "GetComponent", "get_node", "GetNode", "find_child", "GetComponentInChildren"],
        "A component and an entity below it are asked for by the name they have in the scene, as in `me.body`.",
    ),
    ("Entity", &["add_component", "AddComponent", "add_child"], "A script makes whole entities, with `spawn(prefabs.name, at: place);`."),
    ("Entity", &["set_active", "SetActive", "visible", "active", "show", "hide"], "`enabled` tells whether it takes part in the game."),
    ("Entity", &["CompareTag", "compare_tag", "is_in_group", "has_tag"], "Compare its `tag`, as in `me.tag == player`."),
    ("scene", FINDS, BY_NAME),
    ("world", FINDS, BY_NAME),
    ("scene", FIND_ALL, BY_TAG),
    ("world", FIND_ALL, BY_TAG),
];

const EXPLOSION: &str =
    "In a 3D game `physics3d.explode(place, radius: 6, impulse: 6000)` pushes what is near a place, and breaks what can break.";

/// What is asked of `scene` and `world` to get an entity.
const FINDS: &[&str] = &["find", "Find", "get_node", "GetNode", "find_child", "get", "get_entity", "find_entity"];
const FIND_ALL: &[&str] =
    &["find_all", "find_by_tag", "FindWithTag", "FindGameObjectsWithTag", "get_nodes_in_group", "with_tag", "tagged", "entities"];

/// How HIDL does what `name` of `ty` does in another engine, as a sentence.
pub(crate) fn asked_of_the_engine(ty: &str, name: &str) -> Option<&'static str> {
    let ty = match ty.trim_end_matches('?') {
        "me" => "Entity",
        "physics2d" | "physics3d" => "physics",
        ty => ty.trim_end_matches("2D").trim_end_matches("3D"),
    };
    ASKED_OF_THE_ENGINE.iter().find(|(of, names, _)| *of == ty && names.contains(&name)).map(|(_, _, own)| *own)
}

/// The components somebody means who asks an entity for `name`, such as `Animator3D` for `animator` and `AudioSource3D`
/// for `audio`.
pub(crate) fn meant_components(name: &str, is_3d: bool) -> Vec<&'static str> {
    let schema = if is_3d { &crate::gameplay::schema::D3 } else { &crate::gameplay::schema::D2 };
    let all = || schema.usable().map(|c| c.name);
    let last: Vec<_> = all().filter(|ty| field_for(ty) == name).collect();
    let begins = |ty: &&str| {
        let end = ty[1..].find(|c: char| !c.is_lowercase()).map_or(ty.len(), |end| end + 1);
        ty[..end].eq_ignore_ascii_case(name)
    };
    if last.is_empty() { all().filter(begins).collect() } else { last }
}

/// The numbers of a vector that others have a name for, `vec3(0, 1, 0)` for `vec3.up`.
pub(crate) fn named_vector(text: &str) -> Option<&'static str> {
    let (of, rest) = text.split_once('.')?;
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    Some(match (of, rest[..end].to_ascii_lowercase().as_str()) {
        ("vec2", "zero") => "vec2(0, 0)",
        ("vec2", "one") => "vec2(1, 1)",
        ("vec2", "up") => "vec2(0, 1)",
        ("vec2", "down") => "vec2(0, -1)",
        ("vec2", "right") => "vec2(1, 0)",
        ("vec2", "left") => "vec2(-1, 0)",
        ("vec3", "zero") => "vec3(0, 0, 0)",
        ("vec3", "one") => "vec3(1, 1, 1)",
        ("vec3", "up") => "vec3(0, 1, 0)",
        ("vec3", "down") => "vec3(0, -1, 0)",
        ("vec3", "right") => "vec3(1, 0, 0)",
        ("vec3", "left") => "vec3(-1, 0, 0)",
        ("vec3", "forward") => "vec3(0, 0, -1)",
        ("vec3", "back") => "vec3(0, 0, 1)",
        _ => return None,
    })
}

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
    fn what_an_engine_is_asked_for_from_habit_is_nothing_here() {
        for (of, names, own) in ASKED_OF_THE_ENGINE {
            assert!(own.ends_with('.') && !names.is_empty(), "{own}");
            let mut is_there = false;
            for (schema, kind) in [(&D2, "2D"), (&D3, "3D")] {
                let ty = if *of == "physics" { format!("{of}{}", kind.to_lowercase()) } else { format!("{of}{kind}") };
                let root = match *of {
                    "Entity" => "me",
                    "physics" => ty.as_str(),
                    of => of,
                };
                // Some things are only in one of the two worlds.
                let Some(members) = schema.root(root).map(|root| root.members).or_else(|| schema.shape(&ty)) else { continue };
                is_there = true;
                for name in *names {
                    assert!(!members.iter().any(|member| member.name == *name), "{ty} has {name}");
                    assert_eq!(asked_of_the_engine(&format!("{ty}?"), name), Some(*own), "{of}.{name}");
                }
            }
            assert!(is_there, "{of}");
        }
    }

    #[test]
    fn a_component_is_found_by_the_name_it_usually_has() {
        assert_eq!(field_for("CharacterController3D"), "controller");
        assert_eq!(field_for("Player"), "player");
        assert_eq!(meant_components("animator", true), ["Animator3D"]);
        assert_eq!(meant_components("body", false).len(), 2);
        assert!(meant_components("audio", true).contains(&"AudioSource3D"));
        assert!(meant_components("health", true).is_empty());
    }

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
