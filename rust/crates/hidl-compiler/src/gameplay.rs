//! Gameplay declaration metadata for hosts and authoring tools.
use crate::{Diagnostic, File, Resolution, Site, mir::FnId, tests::SceneTest};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Severity, Span, TokenKind};
pub use called::{Function, functions};
pub use layouts::check_reads;
use schema::{D2, D3, Member, MemberKind};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

pub mod assembled;
mod called;
pub mod drawings;
mod layouts;
pub mod schema;
pub mod words;

pub const WORLD_BINDINGS: &[&str] = &[
    "me", "nodes", "scene", "world", "prefabs", "environments", "materials", "garments", "layers", "tags", "actions", "input",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Lifecycle {
    Ready,
    Tick,
    FixedTick,
    Enable,
    Disable,
    Destroy,
    Reload,
    Quit,
}

impl Lifecycle {
    pub const COUNT: usize = 8;

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "ready" => Self::Ready,
            "tick" => Self::Tick,
            "fixed_tick" => Self::FixedTick,
            "enable" => Self::Enable,
            "disable" => Self::Disable,
            "destroy" => Self::Destroy,
            "reload" => Self::Reload,
            "quit" => Self::Quit,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    pub name: String,
    pub arguments: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthoredField {
    pub name: String,
    pub ty: Option<String>,
    /// Source expression, evaluated by the ordinary shape or class constructor.
    pub default: Option<String>,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub site: Site,
    pub fields: Vec<AuthoredField>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Behaviour {
    pub name: String,
    pub site: Site,
    pub parameters: Vec<AuthoredField>,
    pub target: Option<String>,
    pub expects: Vec<AuthoredField>,
    pub constructor: FnId,
    pub hooks: [Option<FnId>; Lifecycle::COUNT],
    /// What a [test in a scene](Ast::scene_test) says of itself. It is a behaviour of no entity, and its only function has its name.
    pub test: Option<SceneTest>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gameplay {
    pub components: Vec<Component>,
    pub behaviours: Vec<Behaviour>,
}

/// Host-provided closed maps of ambient fields and prefab sibling components.
/// A root or target absent from the schema remains dynamically resolved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldSchema {
    /// For each root (e.g. `nodes`), the available first-level property names and types.
    pub bindings: BTreeMap<String, BTreeMap<String, String>>,
    /// For each target path, the available sibling instance names and nominal types.
    pub targets: BTreeMap<String, BTreeMap<String, String>>,
    /// Whether this is the game as it is given away. A rule finds a mistake of its author, so it looks at none then,
    /// apart from what data from outside is made into.
    pub is_published: bool,
}

fn name<'a>(file: &File<'a>, id: NodeId) -> Option<&'a str> {
    file.ast.nodes[id].name?.text(file.source)
}

fn field(file: &File<'_>, id: NodeId) -> Option<AuthoredField> {
    let ast = &file.ast;
    let mut out = AuthoredField {
        name: name(file, id)?.into(),
        ty: None,
        default: None,
        annotations: vec![],
    };
    for &id in &ast.nodes[id].children {
        let node = &ast.nodes[id];
        match node.kind {
            N::Annotation => out.annotations.push(Annotation {
                name: name(file, id)?.into(),
                arguments: node
                    .children
                    .iter()
                    .filter_map(|&arg| ast.nodes[arg].span.text(file.source).map(str::to_owned))
                    .collect(),
            }),
            N::Type => out.ty = Some(file.type_text(node.span).to_owned()),
            N::Limits => {}
            _ => out.default = node.span.text(file.source).map(str::to_owned),
        }
    }
    Some(out)
}

pub(crate) fn collect(res: &Resolution<'_>) -> Gameplay {
    let mut out = Gameplay::default();
    let owners: BTreeMap<_, _> = res
        .frames
        .iter()
        .enumerate()
        .map(|(index, f)| ((f.file, f.owner), FnId(index as u32)))
        .collect();
    for (index, file) in res.files.iter().enumerate() {
        let ast = &file.ast;
        for (id, node) in ast.nodes.iter().enumerate() {
            let Some(word) = node.operator.and_then(|op| op.text(file.source)) else {
                continue;
            };
            let site = Site {
                file: index,
                span: node.span,
            };
            match (node.kind, word) {
                (N::Shape, "component") => {
                    if let Some(name) = name(file, id) {
                        out.components.push(Component {
                            name: name.into(),
                            site,
                            fields: node
                                .children
                                .iter()
                                .copied()
                                .filter(|&id| ast.nodes[id].kind == N::Field)
                                .filter_map(|id| field(file, id))
                                .collect(),
                        });
                    }
                }
                (N::Class, "behaviour" | "scene") => {
                    let (Some(name), Some(&constructor)) =
                        (name(file, id), owners.get(&(index, id)))
                    else {
                        continue;
                    };
                    let mut behaviour = Behaviour {
                        name: name.into(),
                        site,
                        parameters: vec![],
                        target: None,
                        expects: vec![],
                        constructor,
                        hooks: [None; Lifecycle::COUNT],
                        test: ast.scene_test(id).and_then(|_| SceneTest::of(ast, id).ok()),
                    };
                    for &id in &node.children {
                        let child = &ast.nodes[id];
                        match child.kind {
                            N::Parameter => behaviour.parameters.extend(field(file, id)),
                            N::Reference => {
                                behaviour.target = child.children.first().map(|&path| {
                                    crate::shapes::spelling(file, ast.nodes[path].span)
                                });
                            }
                            N::Contract => {
                                behaviour.expects.extend(
                                    child.children.iter().filter_map(|&id| field(file, id)),
                                );
                            }
                            N::Function
                                if child.operator.and_then(|s| s.text(file.source))
                                    == Some("on") =>
                            {
                                if let Some(hook) = child
                                    .name
                                    .and_then(|s| s.text(file.source))
                                    .and_then(Lifecycle::from_name)
                                {
                                    behaviour.hooks[hook as usize] =
                                        owners.get(&(index, id)).copied();
                                }
                            }
                            _ => {}
                        }
                    }
                    out.behaviours.push(behaviour);
                }
                _ => {}
            }
        }
    }
    out
}

/// The type of the variable that a hook `on change` belongs to, as its class writes it down.
fn of_hook(ast: &Ast, hook: NodeId) -> Option<Cow<'_, str>> {
    let of = text(ast, ast.nodes[ast.on_change(hook)?].name)?;
    let class = ast.nodes.iter().find(|node| node.kind == N::Class && node.children.contains(&hook))?;
    let is_it = |id: &&NodeId| matches!(ast.nodes[**id].kind, N::Var | N::Parameter) && text(ast, ast.nodes[**id].name) == Some(of);
    type_of(ast, *class.children.iter().find(is_it)?)
}

impl WorldSchema {
    pub(crate) fn validate(&self, res: &Resolution<'_>, gameplay: &Gameplay) -> Vec<Diagnostic> {
        let mut errors = Vec::new();
        for behaviour in &gameplay.behaviours {
            let file = &res.files[behaviour.site.file];
            let resolved: std::collections::BTreeSet<_> = res
                .references
                .iter()
                .filter(|r| r.site.file == behaviour.site.file)
                .map(|r| r.node)
                .collect();
            for node in &file.ast.nodes {
                if node.kind != N::Member
                    || node.span.start < behaviour.site.span.start
                    || node.span.end > behaviour.site.span.end
                {
                    continue;
                }
                let root = node.children[0];
                let receiver = &file.ast.nodes[root];
                if receiver.kind != N::Name || resolved.contains(&root) {
                    continue;
                }
                let Some(binding) = receiver
                    .span
                    .text(file.source)
                    .and_then(|n| self.bindings.get(n))
                else {
                    continue;
                };
                if let Some(span) = node.name
                    && let Some(member) = span.text(file.source)
                    && !binding.contains_key(member)
                {
                    errors.push(
                        Site {
                            file: behaviour.site.file,
                            span,
                        }
                        .error("T019", format!("Unknown world member '{member}'")),
                    );
                }
            }
            if let Some(target) = behaviour
                .target
                .as_ref()
                .and_then(|name| self.targets.get(name))
            {
                for field in &behaviour.expects {
                    if target.get(&field.name) != field.ty.as_ref() || field.ty.is_none() {
                        errors.push(behaviour.site.error(
                            "T019",
                            format!(
                                "The prefab doesn't have the required sibling '{}'",
                                field.name
                            ),
                        ));
                    }
                }
            }
        }
        errors
    }
}

/// What a name of the world leads to: an entity, a component, or a value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// `Entity`, the name of a component, or the type of a field. Its members are those of the
    /// [`schema`] and the `children`.
    pub ty: String,
    pub children: BTreeMap<String, Place>,
    /// Whether there may be more than is known here, so that no name is wrong.
    pub open: bool,
    /// Whether a script can put another value there.
    pub writable: bool,
    /// Why this name alone can't be used, if it can't.
    pub refused: Option<String>,
    /// Whether a script works it out each time it is read, so that it is kept nowhere.
    pub worked_out: bool,
}

/// What to say when `nodes` is asked for a `name` that several entities have. `ways` are the ways down to them.
pub fn several(name: &str, ways: &[String]) -> String {
    let mut distinct: Vec<_> = ways.iter().map(String::as_str).collect();
    distinct.sort_unstable();
    distinct.dedup();
    let count = ways.len();
    let all = format!("{count} child entities are named '{name}'");
    match &distinct[..] {
        [] => all,
        [_] => format!("{count} sibling entities are named '{name}'. Use unique names"),
        [first, second] => format!("{all}. Use `{first}` or `{second}`"),
        [first, second, ..] => format!("{all}. Use the full path, for example `{first}` or `{second}`"),
    }
}

/// What a project declares, for the texts and calls that name it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declared {
    /// `None` without a `project.hor`.
    pub layers: Option<BTreeSet<String>>,
    pub tags: Option<BTreeSet<String>>,
    /// Those of every project as well.
    pub actions: Option<BTreeSet<String>>,
    /// The actions with one list of keys, as `jump: [Space]` is. They have no `minus`.
    pub one_way: BTreeSet<String>,
    /// The cases of every enum.
    pub enums: BTreeMap<String, Vec<String>>,
    /// The enum and the case, of those that have values of their own.
    pub cases_with_values: BTreeSet<(String, String)>,
    /// The components that scripts declare, with what each of them has. `None` where nobody looked for them.
    pub components: Option<BTreeMap<String, Place>>,
    /// Name and type of the parameters of every top-level function whose name is used once.
    pub functions: BTreeMap<String, Vec<(String, String)>>,
    /// What can be called of every behaviour whose name is used once.
    pub called: BTreeMap<String, BTreeMap<String, Function>>,
    /// The entity of every prefab that has one, for what is written `prefabs.lamp` as a type. A copy can have more.
    pub copies: BTreeMap<String, Place>,
    /// The patterns under `keep`, for files that a published game has though nothing names them.
    pub keep: Vec<String>,
    /// The fields and parameters with an `@asset("prefab")`.
    pub prefabs: BTreeSet<String>,
    /// What the entities of all documents have below them and as their components, by name, for an entity that nobody
    /// knows more of, such as one from `world.query(…)`. What isn't the same everywhere is open.
    pub parts: BTreeMap<String, Place>,
    /// Whether these are all there are, so that another name is wrong.
    pub has_all_parts: bool,
}

/// The script of the host, with the functions of the engine.
pub(crate) const ENGINE: &str = "horizon.hor";

/// Something wrong in one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub span: Span,
    pub code: &'static str,
    pub message: String,
    pub suggestion: Option<String>,
}

impl Finding {
    /// Whether the game can't be started with it.
    pub fn severity(&self) -> Severity {
        match self.code {
            "W004" => Severity::Hint,
            "W005" | "W006" | "W010" | "W011" | "W012" | "W020" => Severity::Warning,
            _ => Severity::Error,
        }
    }

    /// As a diagnostic about the file with this number.
    pub fn diagnostic(self, file: usize) -> Diagnostic {
        let (severity, site) = (self.severity(), Site { file, span: self.span });
        let mut diagnostic = site.diagnostic(severity, self.code, self.message);
        diagnostic.suggestion = self.suggestion;
        diagnostic
    }

    /// The field `name` of `of`, which has another name now, and that name.
    pub(crate) fn renamed(span: Span, of: &str, name: &str) -> Option<(Self, &'static str)> {
        let new = schema::renamed(of, name)?;
        let message = format!("Use '{new}' instead of '{name}'.");
        Some((Self { span, code: "P007", message, suggestion: Some(new.into()) }.with_number(name), new))
    }

    /// The field `name` that `what` has in one of its groups.
    fn in_a_group(what: &str, name: &str, group: &Member, field: &Member) -> Self {
        let new = format!("{}.{}", group.name, field.name);
        let message = format!("{what} has no '{name}'. Use '{new}'.");
        Self { span: Span::default(), code: "P007", message, suggestion: Some(new) }
    }

    /// With what else changes with the name. An editor doesn't offer to write the new name alone then.
    fn with_number(mut self, old: &str) -> Self {
        if let Some(number) = schema::renamed_number(old) {
            self.message = format!("{} {number}.", self.message);
            self.suggestion = None;
        }
        self
    }

    /// The member `name` that something of the type `ty` doesn't have. It is called `what`, as far as that tells more
    /// than its type.
    pub fn missing_member<'a>(
        what: &str,
        ty: &str,
        name: &str,
        names: impl Iterator<Item = &'a str> + Clone,
    ) -> Self {
        let span = Span::default();
        if let Some((group, field)) = schema::in_a_group(schema::members(ty.trim_end_matches('?')), name) {
            return Self { span, ..Self::in_a_group(what, name, group, field) };
        }
        if let Some(new) = schema::renamed(ty.trim_end_matches('?'), name)
            && names.clone().any(|name| name == new)
        {
            let message = format!("{what} has no '{name}'. Use '{new}'.");
            return Self { span, code: "P007", message, suggestion: Some(new.into()) }.with_number(name);
        }
        let message = format!("{what} has no member '{name}'.");
        match crate::names::asked_of_the_engine(ty, name) {
            Some(own) => Self { span, code: "T019", message: format!("{message} {own}"), suggestion: None },
            None => Self::unknown(span, "T019", message, name, names),
        }
    }

    /// The whole message, for where nothing stands beside it.
    pub fn full(self) -> String {
        crate::told(&self.message, self.suggestion.as_deref())
    }

    /// With the nearest of `names` as a suggestion, or all of them if they are few.
    pub fn unknown<'a>(
        span: Span,
        code: &'static str,
        what: String,
        name: &str,
        names: impl Iterator<Item = &'a str> + Clone,
    ) -> Self {
        let suggestion = crate::names::typo(name, names.clone()).or_else(|| crate::names::longer(name, names.clone()));
        let mut message = what;
        if suggestion.is_none() {
            let all: BTreeSet<_> = names.collect();
            if (1..=8).contains(&all.len()) {
                let all: Vec<_> = all.into_iter().collect();
                message.push_str(&format!(" Available: {}.", all.join(", ")));
            }
        }
        Self { span, code, message, suggestion }
    }
}

/// The files that `play_sound("assets/audio/coin.wav")` names, wherever it stands in a script. `missing` says what is
/// wrong with one that the project doesn't have.
pub fn check_sounds(
    ast: &Ast,
    shadowed: &dyn Fn(usize) -> Option<Own>,
    missing: &dyn Fn(&str) -> Option<String>,
) -> Vec<Finding> {
    let mut findings = vec![];
    if !ast.source().contains("play_sound") {
        return findings;
    }
    for node in ast.nodes.iter().filter(|node| node.kind == N::Call) {
        let [callee, given @ ..] = &node.children[..] else { continue };
        let callee = ast.nodes[*callee].span;
        if text(ast, Some(callee)) != Some("play_sound") || shadowed(callee.start).is_some() {
            continue;
        }
        let Some((value, file)) = audio_of(ast, given).and_then(|value| Some((value, literal_text(ast, value)?))) else { continue };
        let span = ast.nodes[value].span;
        if !crate::world::is_sound(&file) {
            let message = format!("'{file}' isn't a sound. Supported extensions: {}.", crate::world::SOUNDS.join(", "));
            findings.push(Finding { span, code: "T010", message, suggestion: None });
        } else if let Some(message) = missing(&file) {
            findings.push(Finding { span, code: "T019", message, suggestion: None });
        }
    }
    findings
}

/// The file among the arguments of `play_sound`.
fn audio_of(ast: &Ast, given: &[NodeId]) -> Option<NodeId> {
    given.iter().enumerate().find_map(|(at, &argument)| {
        let node = &ast.nodes[argument];
        let is_it = text(ast, node.name).map_or(at == 0, |name| name == "audio");
        is_it.then(|| node.children.last().copied().filter(|_| node.kind == N::Argument).unwrap_or(argument))
    })
}

/// The `scenes.cave` of a script that aren't among the `scenes` of the project. They are the same wherever they stand,
/// also in a function that belongs to no behaviour.
pub fn check_scenes<'a>(
    ast: &Ast,
    shadowed: &dyn Fn(usize) -> Option<Own>,
    scenes: impl Iterator<Item = &'a String> + Clone,
) -> Vec<Finding> {
    let mut findings = vec![];
    for node in ast.nodes.iter().filter(|node| node.kind == N::Member) {
        let of = &ast.nodes[node.children[0]];
        let (Some(span), Some(name)) = (node.name, text(ast, node.name)) else { continue };
        let asked = of.kind == N::Name && text(ast, Some(of.span)) == Some("scenes") && shadowed(of.span.start).is_none();
        if asked && !scenes.clone().any(|scene| scene == name) {
            let message = format!("Scene '{name}' not found in the project.");
            findings.push(Finding::unknown(span, "T019", message, name, scenes.clone().map(String::as_str)));
        }
    }
    findings
}

/// What the behaviours of a scene or a prefab get from `change_scene` or `spawn`.
#[derive(Default)]
pub struct Taking<'a> {
    /// The parameters of each behaviour that is written `for` it.
    pub takes: Vec<&'a [String]>,
    /// The parameters that have no value yet, and whose they are. The last says whether the call can give it.
    pub needs: Vec<(String, String, bool)>,
}

/// The names in `change_scene(scenes.cave, door: "west")` and `spawn(prefabs.bolt, at: me.position, way: up)` that nothing
/// there takes, and those that are missing. Their types are looked at when the script is compiled.
pub fn check_values<'a>(
    ast: &Ast,
    shadowed: &dyn Fn(usize) -> Option<Own>,
    taking: &dyn Fn(&str, &str) -> Taking<'a>,
) -> Vec<Finding> {
    let mut findings = vec![];
    for call in ast.nodes.iter().filter(|node| node.kind == N::Call) {
        let [callee, target, given @ ..] = &call.children[..] else { continue };
        let callee = ast.nodes[*callee].span;
        let (root, own) = match text(ast, Some(callee)) {
            Some("change_scene") => ("scenes", "fade"),
            Some("spawn") => ("prefabs", "at"),
            _ => continue,
        };
        if shadowed(callee.start).is_some() {
            continue;
        }
        let target = ast.nodes[*target].children.last().map(|&target| ast.nodes[target].span);
        let name = text(ast, target).and_then(|target| target.strip_prefix(root)?.strip_prefix('.'));
        let Some(of) = name.filter(|name| plain_name(name)) else { continue };
        let Taking { takes, needs } = taking(root, of);
        let given = || given.iter().filter_map(|&value| ast.nodes[value].name);
        for name in given() {
            let Some(given) = text(ast, Some(name)).filter(|&name| name != own) else { continue };
            if !takes.iter().any(|names| names.iter().any(|known| known == given)) {
                let known: Vec<_> = takes.iter().flat_map(|names| names.iter().map(String::as_str)).collect();
                let message = not_taken(root, of, given, (!takes.is_empty()).then_some(&known[..]));
                let suggestion = crate::names::typo(given, known.into_iter());
                findings.push(Finding { span: name, code: "T010", message, suggestion });
            }
        }
        for (name, whose, along) in needs {
            if along && given().any(|given| text(ast, Some(given)) == Some(&name)) {
                continue;
            }
            let what = &root[..root.len() - 1];
            let message = match along {
                true => format!("{whose} requires a value for `{name}`. Add `{name}: …` to this call or to the {what}."),
                false => format!(
                    "{whose} in `{root}.{of}` requires a value for `{name}`. Set it in the {what}, or declare the behaviour `for {root}.{of}` to pass it here."
                ),
            };
            findings.push(Finding { span: callee, code: "T010", message, suggestion: None });
        }
    }
    findings
}

/// `known` are the parameters of the behaviours of the scene or the prefab, if it has any.
pub(crate) fn not_taken(root: &str, of: &str, name: &str, known: Option<&[&str]>) -> String {
    let what = root.trim_end_matches('s');
    match known {
        None => format!(
            "Nothing in the {what} has a parameter `{name}`. Declare a behaviour `for {root}.{of}` with it."
        ),
        Some(known) if known.is_empty() => {
            format!("The behaviour `for {root}.{of}` has no parameter `{name}`.")
        }
        Some(known) => format!(
            "The behaviour `for {root}.{of}` has no parameter `{name}`. Available: {}.",
            known.join(", ")
        ),
    }
}

/// The members of a type of the engine, in a 3D project.
pub(crate) fn members_of(ty: &str) -> Option<&'static [Member]> {
    D3.shape(ty).or_else(|| D2.shape(ty))
}

/// What to say to who gives a group of fields, which is called `spelled` there, another value.
pub(crate) fn group_stays(group: &Member, spelled: &str) -> String {
    format!("'{}' is a group of fields and can't be assigned. Set its fields, for example `{spelled}.{}`.", group.name, group.first_of_group())
}

/// What kind of value a type is, as far as mixing it up with another is a mistake.
fn family(ty: &str) -> Option<&str> {
    Some(match ty.trim_end_matches('?') {
        "float" | "f32" | "f64" | "number" | "int" | "i64" | "u8" | "byte" => "number",
        "text" | "asset" | "choice" | "tag" | "action" => "text",
        "layer" | "layers" => "layers",
        "list" => "list",
        ty if ty.starts_with("list<") => "list",
        ty if ty.starts_with("map<") => "map",
        "tags" => "tags",
        ty @ ("angle" | "bool" | "vec2" | "vec3" | "vec4" | "quat" | "mat4" | "color" | "Entity" | "null" | "duration" | "place") => ty,
        _ => return None,
    })
}

/// How a number becomes a time.
pub(crate) fn in_seconds(number: &str) -> String {
    match number.replace('_', "").parse::<f64>() {
        Ok(_) => format!(" Use `{number}s`, or `300ms` for milliseconds."),
        Err(_) => " If it is in seconds, multiply it by `1s`.".into(),
    }
}

/// How a number becomes an angle.
pub(crate) fn in_degrees(number: &str) -> String {
    match number.replace('_', "").parse::<f64>() {
        Ok(_) => format!(" Use `{number}deg`."),
        Err(_) => " If it is in degrees, multiply it by `1deg`.".into(),
    }
}

fn is_whole(ty: &str) -> bool {
    matches!(ty.trim_end_matches('?'), "int" | "i64" | "u8" | "byte")
}

/// Whether a number can have a fraction. Of a `number` nobody knows.
fn is_part(ty: &str) -> bool {
    matches!(ty.trim_end_matches('?'), "float" | "f32" | "f64")
}

/// A type of the engine's table in words.
fn in_words(ty: &str) -> &str {
    match ty.trim_end_matches('?') {
        "choice" => "a fixed name",
        "tag" => "a tag",
        "action" => "an input action",
        "asset" => "a file path",
        "layer" => "a layer",
        "layers" => "layers",
        "color" => "a color such as `0xff4040`",
        "place" => "a position or an entity",
        ty => ty,
    }
}

/// Whether a value of type `got` can stand where `want` is asked for. Unknown types fit everywhere.
fn fits(want: &str, got: &str) -> bool {
    let is_component = |ty: &str| D2.component(bare(ty)).or_else(|| D3.component(bare(ty))).is_some();
    if is_component(want) && got != "null" {
        let is_known = is_component(got) || family(got).is_some() || bare(got) == "Entity";
        return bare(want) == bare(got) || !is_known;
    }
    // An entity is somewhere, and so is `me`. A part of it and what copies are made of are no places.
    if bare(want) == "place" && (is_component(got) || bare(got) == "Prefab") {
        return false;
    }
    let (Some(wanted), Some(given)) = (family(want), family(got)) else {
        return true;
    };
    match (wanted, given) {
        (_, "null") => want.ends_with('?'),
        ("color", "vec3" | "vec4" | "number") | ("layers", "number" | "text" | "list") => true,
        // The engine reads `[1, 2]` as a vector too.
        ("vec2" | "vec3" | "vec4" | "color" | "place", "list") => true,
        ("place", "vec3" | "Entity") => true,
        ("number", "number") => !(is_whole(want) && is_part(got)),
        _ => wanted == given,
    }
}

fn spatial(ty: &str) -> bool {
    matches!(family(ty), Some("vec2" | "vec3" | "vec4" | "quat" | "mat4"))
}

#[derive(Clone, Debug)]
enum Ty<'a> {
    Place(&'a Place),
    Value(String),
    ReadOnlyList { member: &'static Member, span: Span },
}

impl Ty<'_> {
    fn name(&self) -> &str {
        match self {
            Self::Place(place) => &place.ty,
            Self::Value(ty) => ty,
            Self::ReadOnlyList { member, .. } => member.ty,
        }
    }
}

/// A member, before it is read, written or called.
struct Found<'a> {
    ty: Option<Ty<'a>>,
    method: Option<&'static Member>,
    member: Option<&'static Member>,
    writable: bool,
    /// Whether it is known that this can't be called.
    value: bool,
    /// What a call of it takes and gives, if a behaviour has it.
    function: Option<&'a Function>,
}

/// What a call gives: the value, the name in front of it and the type.
type Given<'a> = (NodeId, Option<&'a str>, Option<Ty<'a>>);

type Scope<'a> = BTreeMap<String, Option<Ty<'a>>>;

/// The names of the engine that a declaration of a script sees.
pub type World = BTreeMap<String, Place>;

/// The engine's own names of a 3D project, for scripts that no document is known of.
pub fn engine_world() -> World {
    schema::NAMES_3D.iter().map(|&name| (name.to_owned(), root_place(name))).collect()
}

/// One of the [`Root`](schema::Root)s, with no more than the engine puts there.
pub fn root_place(name: &str) -> Place {
    Place { ty: name.into(), ..Place::default() }
}

/// What a name of the script's own is.
pub struct Own {
    pub function: bool,
    /// Its type, if that is known.
    pub ty: Option<String>,
}

struct Checker<'a> {
    ast: &'a Ast,
    world: &'a World,
    shadowed: &'a dyn Fn(usize) -> Option<Own>,
    declared: &'a Declared,
    /// Where a name or a path was asked whether it is `null`, and the values that this depends on.
    asked: crate::nulls::Sure,
    /// The values that names got and that certainly aren't `null`.
    there: BTreeSet<NodeId>,
    /// Whether it is a script of a 2D project. Of those the members of entities and components are checked, and what is
    /// put into them.
    flat: bool,
    /// Whether a plain name can stand for itself in this file.
    game: bool,
    /// Whether it is a test in a scene that is being read.
    test: bool,
    /// The fields of the behaviour that is being read, as far as their types are written down.
    this: Place,
    scopes: Vec<Scope<'a>>,
    findings: Vec<Finding>,
    /// The calls that give nothing.
    silent: BTreeSet<NodeId>,
    /// What is in the list that a member was asked of last, by that member.
    items: Option<(NodeId, String)>,
    /// What the next function that is written out gets, if a list hands its items to it.
    handed: Option<String>,
}

/// The type without its `?`.
fn bare(ty: &str) -> &str {
    ty.trim_end_matches('?')
}

/// Compares what a script says about the 3D world with what is there: members and calls, the types of what
/// it writes and passes, and the names of layers and tags. `world` gives the engine's names for a top-level
/// declaration, by the byte it starts at. `shadowed` says what the name at a byte is if it is one of the
/// script's own. What may be `null` has to be asked for first, like every other `T?`.
pub fn check_script<'a>(
    ast: &'a Ast,
    world: &dyn Fn(usize) -> &'a World,
    shadowed: &dyn Fn(usize) -> Option<Own>,
    declared: &'a Declared,
) -> Vec<Finding> {
    check(ast, &|start| Some(world(start)), None, shadowed, declared)
}

/// Looks for members that the engine's 2D components don't have, for writes to those that can only be read and for
/// values that don't fit. All of them would do nothing while the game runs, or stop another script. `world` gives no
/// names for a declaration that isn't in 2D, `all` does.
pub fn check_script_2d<'a>(
    ast: &'a Ast,
    world: &dyn Fn(usize) -> Option<&'a World>,
    all: &dyn Fn(usize) -> Option<&'a World>,
    shadowed: &dyn Fn(usize) -> Option<Own>,
    declared: &'a Declared,
) -> Vec<Finding> {
    check(ast, world, Some(all), shadowed, declared)
}

/// With the names of `all` it is the check of the 2D components, which every script comes by.
fn check<'a>(
    ast: &'a Ast,
    world: &dyn Fn(usize) -> Option<&'a World>,
    all: Option<&dyn Fn(usize) -> Option<&'a World>>,
    shadowed: &dyn Fn(usize) -> Option<Own>,
    declared: &'a Declared,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut asked = None;
    let (game, flat) = (words::is_game(ast), all.is_some());
    // Every script comes by here once in 2D, also one of a 3D project.
    let plain = if flat { words::words(ast) } else { BTreeMap::new() };
    let all = |start| all.and_then(|all| all(start));
    for (&id, kind) in &plain {
        let span = ast.nodes[id].span;
        let Some(name) = span.text(ast.source()) else { continue };
        // Whose field it is decides, and not its name.
        let typed = |start| shadowed(start).map(|own| own.ty);
        let mut tops = ast.nodes[ast.root].children.iter().map(|&id| ast.nodes[id].span);
        let top = tops.find(|top| top.start <= span.start && span.end <= top.end);
        let around = words::Around { typed: &typed, world: top.and_then(|top| all(top.start)) };
        // The component itself is meant, wherever the project declares it.
        if kind.ty == "component" && declared.components.as_ref().is_some_and(|all| all.contains_key(name)) {
            continue;
        }
        let holder = kind.of.map_or(words::Holder::Engine, |of| words::holder(ast, of, &around));
        match shadowed(span.start) {
            // A function is none of the known names, so there is no doubt which is meant.
            Some(own) if !own.function => {
                if holder == words::Holder::Engine || (holder == words::Holder::Unknown && kind.takes(name)) {
                    findings.extend(own_name(span, name, kind, own.ty.as_deref()));
                }
            }
            _ => {
                let mut cases = declared.enums.values().flatten();
                if holder != words::Holder::Engine && cases.any(|case| case == name) {
                    continue;
                }
                let finding = unknown_name(span, name, kind.ty, kind.values, declared);
                findings.extend(match holder {
                    words::Holder::Script => finding.map(|_| unknown_own(span, name, declared)),
                    _ => finding,
                });
            }
        }
    }
    // A test without a scene has nothing of the engine, and is told so for each name.
    for &id in ast.nodes[ast.root].children.iter().filter(|&&id| ast.test_name(id).is_none()) {
        let node = &ast.nodes[id];
        let Some(world) = world(node.span.start) else { continue };
        findings.extend(types_of_prefabs(ast, node.span, world));
        let mut this = Place { open: true, ..Place::default() };
        let mut parameters = Scope::new();
        for &child in &node.children {
            if matches!(ast.nodes[child].kind, N::Parameter | N::Let | N::Var | N::Const | N::Field)
                && let (Some(name), Some(ty)) = (text(ast, ast.nodes[child].name), type_of(ast, child))
            {
                this.children.insert(name.into(), Place { ty: ty.to_string(), writable: true, ..Place::default() });
                if ast.nodes[child].kind == N::Parameter {
                    parameters.insert(name.into(), Some(Ty::Value(ty.into())));
                }
            }
        }
        let scopes = vec![parameters];
        let sure = asked.take().unwrap_or_else(|| crate::nulls::sure(ast));
        let there = BTreeSet::new();
        let test = ast.scene_test(id).is_some();
        let mut checker = Checker { ast, world, shadowed, declared, asked: sure, there, flat, game, test, this, scopes, findings, silent: BTreeSet::new(), items: None, handed: None };
        checker.expr(id);
        (findings, asked) = (checker.findings, Some(checker.asked));
    }
    findings
}

fn text(ast: &Ast, span: Option<Span>) -> Option<&str> {
    span?.text(ast.source())
}

/// The types in `around` that name a prefab the project doesn't have, `func push(what: prefabs.lampz)`.
fn types_of_prefabs(ast: &Ast, around: Span, world: &World) -> Vec<Finding> {
    let Some(prefabs) = world.get("prefabs").filter(|prefabs| !prefabs.open) else { return vec![] };
    let is_inside = |span: Span| around.start <= span.start && span.end <= around.end;
    let types = ast.nodes.iter().filter(|node| node.kind == N::Type && is_inside(node.span));
    let named = types.filter_map(|node| {
        let name = bare(node.span.text(ast.source())?).trim_end().strip_prefix("prefabs.")?;
        let at = node.span.text(ast.source())?.find(name)?;
        let is_missing = plain_name(name) && !prefabs.children.contains_key(name);
        is_missing.then(|| {
            let known = prefabs.children.keys().map(String::as_str);
            let start = node.span.start + at;
            Finding { span: Span { start, end: start + name.len() }, ..Finding::missing_member("'prefabs'", "prefabs", name, known) }
        })
    });
    named.collect()
}

/// The type a declaration is written with, see [`within_file`](crate::aliases::within_file).
pub(crate) fn type_of(ast: &Ast, id: NodeId) -> Option<Cow<'_, str>> {
    crate::aliases::within_file(ast, id)
}

/// What can stand where the name that starts at `offset` is, if names stand for themselves there: a `tag`, a
/// `layer`, a `choice` of these values and so on.
pub fn known_names(ast: &Ast, offset: usize) -> Option<(&'static str, &'static [&'static str])> {
    let mut words = words::words(ast).into_iter();
    let (_, kind) = words.find(|(id, _)| ast.nodes[*id].span.start == offset)?;
    Some((kind.ty.trim_end_matches('?'), kind.values))
}

/// The tags, layers, actions and components that a script or a layout names where the name stands for itself. One of them
/// may be a variable of the script.
pub fn names_in_script(ast: &Ast) -> Vec<crate::world::ProjectName> {
    let named = words::everywhere(ast).into_iter().filter_map(|(id, kind)| {
        let of = match kind.ty.trim_end_matches('?') {
            "tag" | "tags" => "tag",
            "layer" | "layers" => "layer",
            "action" => "action",
            "component" => "component",
            _ => return None,
        };
        let span = ast.nodes[id].span;
        Some(crate::world::ProjectName { span, of, name: span.text(ast.source())?.to_owned() })
    });
    named.collect()
}

/// The text of a string without holes.
pub(crate) fn literal_text(ast: &Ast, id: NodeId) -> Option<String> {
    let node = &ast.nodes[id];
    let first = ast.tokens_in(node.span).first()?;
    (node.kind == N::Literal && first.kind == TokenKind::String)
        .then(|| crate::graph::decode(node.span.text(ast.source())?))
        .flatten()
}

impl<'a> Checker<'a> {
    /// What is wrong in both kinds of game.
    fn mistake(&mut self, span: Span, code: &'static str, message: String) {
        self.findings.push(Finding { span, code, message, suggestion: None });
    }

    fn error(&mut self, span: Span, code: &'static str, message: String) {
        // The types of the 2D table are for reading.
        if self.flat {
            return;
        }
        self.findings.push(Finding { span, code, message, suggestion: None });
    }

    fn spelled(&self, id: NodeId) -> &'a str {
        self.ast.nodes[id].span.text(self.ast.source()).unwrap_or("").trim()
    }

    fn operator(&self, id: NodeId) -> &'a str {
        text(self.ast, self.ast.nodes[id].operator).unwrap_or("")
    }

    fn bind(&mut self, name: &str, ty: Option<Ty<'a>>) {
        self.scopes.last_mut().expect("a scope").insert(name.into(), ty);
    }

    /// Whether `value` is the name of a constant of this file that holds a written text.
    fn is_text_of_file(&self, value: NodeId) -> bool {
        let ast = self.ast;
        if ast.nodes[value].kind != N::Name || self.local(self.spelled(value)).is_some() {
            return false;
        }
        ast.nodes[ast.root].children.iter().any(|&id| {
            let node = &ast.nodes[id];
            matches!(node.kind, N::Let | N::Const)
                && text(ast, node.name) == Some(self.spelled(value))
                && node.children.last().is_some_and(|&held| literal_text(ast, held).is_some())
        })
    }

    fn local(&self, name: &str) -> Option<&Option<Ty<'a>>> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    /// The type of the name or the path at `id` without its `?` if the script asked whether it is `null`, or gave it a value.
    fn asked(&self, id: NodeId, ty: Ty<'a>) -> Ty<'a> {
        let is_sure = |ty: &str| {
            let values = self.asked.get(&id).filter(|_| ty.ends_with('?'));
            values.is_some_and(|values| values.iter().all(|value| self.there.contains(value)))
        };
        match ty {
            Ty::Value(ty) if is_sure(&ty) => Ty::Value(bare(&ty).to_owned()),
            Ty::Place(place) if is_sure(&place.ty) && place.children.is_empty() => Ty::Value(bare(&place.ty).to_owned()),
            ty => ty,
        }
    }

    /// The type of a value that something gets. It may be `null` if a `?.` in it may find nothing.
    fn given(&mut self, id: NodeId) -> Option<Ty<'a>> {
        let ty = self.expr(id).map(|ty| match ty.name().ends_with('?') || !crate::nulls::is_left_out(self.ast, id) {
            true => ty,
            false => Ty::Value(format!("{}?", ty.name())),
        });
        // One of which nothing is known counts as something.
        if ty.as_ref().is_none_or(|ty| !ty.name().ends_with('?') && ty.name() != "null") {
            self.there.insert(id);
        }
        ty
    }

    /// Says so if the value at `id`, which has the type `ty`, may be `null` and has to be something.
    fn needs(&mut self, id: NodeId, ty: &str, instead: Option<String>) {
        let is_known = |ty: &str| ty == "Entity" || ty.starts_with("list<") || family(ty).is_some() || members_of(ty).is_some();
        if ty.ends_with('?') && is_known(bare(ty)) {
            self.mistake(self.ast.nodes[id].span, "T016", crate::nulls::message(self.spelled(id), instead));
        }
    }

    fn all(&mut self, ids: &[NodeId]) {
        for &id in ids {
            self.expr(id);
        }
    }

    /// Reads everything below `id`, and gives its type if that is known.
    fn expr(&mut self, id: NodeId) -> Option<Ty<'a>> {
        let ast = self.ast;
        let node = &ast.nodes[id];
        let c = &node.children;
        match node.kind {
            N::Name => {
                let name = self.spelled(id);
                if let Some(ty) = self.local(name) {
                    return ty.clone().map(|ty| self.asked(id, ty));
                }
                if (self.shadowed)(node.span.start).is_some() {
                    return None;
                }
                self.world.get(name).map(Ty::Place)
            }
            N::Literal => {
                let token = ast.tokens_in(node.span).first()?;
                let ty = match token.kind {
                    TokenKind::Decimal | TokenKind::Hex => "int",
                    TokenKind::Real => "float",
                    TokenKind::String => "text",
                    TokenKind::Measure if self.spelled(id).ends_with("deg") => "angle",
                    TokenKind::Measure if self.spelled(id).ends_with('s') => "duration",
                    _ => match self.spelled(id) {
                        "true" | "false" => "bool",
                        "null" => "null",
                        _ => return None,
                    },
                };
                Some(Ty::Value(ty.into()))
            }
            N::Interpolation => {
                self.all(c);
                Some(Ty::Value("text".into()))
            }
            N::Group | N::Tail if c.len() == 1 => self.expr(c[0]),
            N::Tuple => {
                let is_number = |ty: Option<Ty>| ty.is_some_and(|ty| family(ty.name()) == Some("number"));
                let numbers = c.iter().filter(|&&id| is_number(self.expr(id))).count();
                let vector = ["vec2", "vec3", "vec4"].get(c.len().wrapping_sub(2)).filter(|_| numbers == c.len())?;
                Some(Ty::Value((*vector).into()))
            }
            N::List => {
                self.all(c);
                Some(Ty::Value("list".into()))
            }
            N::Member => {
                let found = self.member(id)?;
                if let Some(method) = found.method {
                    let message = format!("'{}' is a function. Call it: '{0}()'.", method.name);
                    self.error(node.name.unwrap_or(node.span), "T010", message);
                    return None;
                }
                found.ty.map(|ty| self.asked(id, ty))
            }
            N::Index | N::Slice if !c.is_empty() => {
                let of = self.expr(c[0]);
                self.all(&c[1..]);
                let of = of?.name().to_owned();
                self.needs(c[0], &of, None);
                let item = bare(&of).strip_prefix("list<")?.strip_suffix('>')?;
                // `path[2..]` is a list again.
                Some(Ty::Value(if node.kind == N::Slice { bare(&of) } else { item }.to_owned()))
            }
            N::Call => self.call(id),
            N::Unary => {
                let ty = self.expr(c[0]);
                if self.operator(id) == "await" && c.len() == 2 {
                    self.expr(c[1]);
                }
                match self.operator(id) {
                    "!" => Some(Ty::Value("bool".into())),
                    // What a task gives.
                    "await" => ty.map(|ty| match ty.name().strip_prefix("Task<").and_then(|of| of.strip_suffix('>')) {
                        Some(of) => Ty::Value(of.to_owned()),
                        None => ty,
                    }),
                    _ => ty,
                }
            }
            N::Binary | N::CompareChain => self.binary(id),
            N::Conditional if c.len() == 3 => {
                self.expr(c[0]);
                let (first, second) = (self.expr(c[1]), self.expr(c[2]));
                let (first, second) = (first?, second?);
                (first.name() == second.name()).then_some(first)
            }
            N::For => {
                let (&pattern, rest) = c.split_first()?;
                let (&list, body) = rest.split_first()?;
                let of = self.expr(list);
                if let Some(of) = &of {
                    self.needs(list, of.name(), None);
                }
                let list = of;
                self.scopes.push(Scope::new());
                for word in ast.tokens_in(ast.nodes[pattern].span).iter().filter(|t| t.kind == TokenKind::Word) {
                    self.bind(word.span.text(ast.source()).unwrap_or(""), None);
                }
                if ast.tokens_in(ast.nodes[pattern].span).len() == 1
                    && let Some(item) = list.as_ref().and_then(|list| list.name().strip_prefix("list<"))
                {
                    let item = item.trim_end_matches('>');
                    let component = self.declared.components.as_ref().and_then(|all| all.get(item));
                    self.bind(self.spelled(pattern), Some(component.map_or_else(|| Ty::Value(item.into()), Ty::Place)));
                }
                self.all(body);
                self.scopes.pop();
                None
            }
            N::Assignment => {
                self.takes_from_spawn(c.last().copied());
                self.assignment(id);
                self.keeps_nothing(c.last().copied());
                None
            }
            N::Let | N::Var | N::Const => {
                let value = c.iter().rev().find(|&&c| !matches!(ast.nodes[c].kind, N::Type | N::Limits | N::Annotation));
                self.takes_from_spawn(value.copied());
                let got = value.and_then(|&value| self.given(value));
                self.keeps_nothing(value.copied());
                let name = text(ast, node.name)?;
                let Some(written) = type_of(ast, id) else {
                    // `null` says nothing of what comes later.
                    self.bind(name, got.filter(|ty| ty.name() != "null"));
                    return None;
                };
                if let Some(got) = &got {
                    self.fits(&written, got.name(), name, ast.nodes[*value?].span);
                }
                let ty = match got {
                    Some(ty @ Ty::ReadOnlyList { .. }) if ty.name() == written.as_ref() => ty,
                    _ => Ty::Value(written.into()),
                };
                self.bind(name, Some(ty));
                None
            }
            N::Function | N::Lambda | N::Handler => {
                let mut handed = self.handed.take().filter(|_| node.kind == N::Lambda);
                if node.kind == N::Function {
                    self.nearly_called(id);
                }
                self.scopes.push(Scope::new());
                if let (N::Lambda, Some(name)) = (node.kind, text(ast, node.name)) {
                    self.bind(name, handed.take().map(Ty::Value));
                }
                let mut parameters = 0;
                for &child in c {
                    let part = &ast.nodes[child];
                    if part.kind == N::Parameter {
                        self.all(&part.children);
                        parameters += 1;
                        let hook = node.kind == N::Function && self.operator(id) == "on";
                        let ty = type_of(ast, child).or(hook.then_some(Cow::from("float")).filter(|_| {
                            matches!(text(ast, node.name), Some("tick" | "fixed_tick"))
                        }));
                        let ty = ty.or_else(|| of_hook(ast, id)).or_else(|| handed.take().map(Cow::from));
                        let name = text(ast, part.name);
                        let called = text(ast, node.name).filter(|_| node.kind == N::Function && !hook);
                        let ty = ty.or_else(|| schema::handed(called?, name?, parameters - 1, !self.flat).map(Cow::from));
                        if let Some(name) = name {
                            self.bind(name, ty.map(|ty| Ty::Value(ty.into())));
                        }
                    } else {
                        self.expr(child);
                    }
                }
                self.scopes.pop();
                None
            }
            N::Block | N::Arm => {
                self.scopes.push(Scope::new());
                self.all(c);
                self.scopes.pop();
                None
            }
            N::Pattern | N::Annotation | N::Type | N::Limits | N::Reference | N::Contract | N::Path => None,
            _ => {
                self.all(c);
                None
            }
        }
    }

    fn member(&mut self, id: NodeId) -> Option<Found<'a>> {
        let node = &self.ast.nodes[id];
        let receiver = node.children[0];
        let (span, name) = (node.name?, text(self.ast, node.name)?);
        if self.spelled(receiver) == "this" {
            let ty = self.this.children.get(name).map(|place| Ty::Value(place.ty.clone()));
            return Some(Found { ty, method: None, member: None, writable: true, value: false, function: None });
        }
        let of = self.expr(receiver)?;
        let (ty, known) = (of.name().to_owned(), self.findings.len());
        let found = self.member_in(id, of, span, name);
        // What it doesn't have anyway needs no question first.
        if self.findings.len() == known && self.operator(id) != "?." {
            self.needs(receiver, &ty, Some(format!("{}?.{name}", self.spelled(receiver))));
        }
        found
    }

    /// The member `name` of an `of`, which stands in front of the point of `id`.
    fn member_in(&mut self, id: NodeId, of: Ty<'a>, span: Span, name: &'a str) -> Option<Found<'a>> {
        let node = &self.ast.nodes[id];
        let receiver = node.children[0];
        // What the prefab has every copy has, and what else there may be is the same as with any entity.
        let copy = bare(of.name()).strip_prefix("prefabs.").and_then(|prefab| self.declared.copies.get(prefab));
        let of = match copy {
            Some(copy) if copy.children.contains_key(name) => Ty::Place(copy),
            Some(_) => Ty::Value("Entity".into()),
            None => of,
        };
        let members = if self.flat {
            let ty = if of.name().trim_end_matches('?') == "Entity" { "me" } else { of.name() };
            D2.shape(ty).or_else(|| D2.root(ty).map(|root| root.members))
        } else {
            members_of(of.name()).or_else(|| D3.root(of.name()).map(|root| root.members))
        };
        let called = |name: &str| members?.iter().find(|m| m.name == name);
        if let Some(member) = called(name) {
            if !self.test && of.name() == "input" && schema::ONLY_IN_TESTS.contains(&name) {
                let message = format!("`input.{name}` is only available in tests, for example `@scene(scenes.Level) test \"the hero jumps\" {{ … }}`.");
                self.mistake(span, "T019", message);
            }
            let method = (member.kind == MemberKind::Method).then_some(member);
            let ty = || {
                if !member.writable && member.ty.starts_with("list<") {
                    Ty::ReadOnlyList { member, span }
                } else {
                    Ty::Value(member.ty.to_owned())
                }
            };
            return Some(Found {
                ty: method.is_none().then(ty),
                method,
                member: Some(member),
                writable: member.writable,
                value: member.kind == MemberKind::Field,
                function: None,
            });
        }
        let renamed = Finding::renamed(span, of.name(), name).filter(|&(_, new)| {
            called(new).is_some() || (new == "position" && of.name().trim_end_matches('?') == "Entity")
        });
        let (children, open) = match of {
            Ty::Place(place) => {
                if let Some(child) = place.children.get(name) {
                    if let Some(why) = &child.refused {
                        self.error(span, "T019", format!("{why}."));
                        return None;
                    }
                    return Some(Found {
                        ty: Some(Ty::Place(child)),
                        method: None,
                        member: None,
                        writable: child.writable,
                        value: false,
                        function: self.declared.called.get(&place.ty).and_then(|all| all.get(name)),
                    });
                }
                (Some(&place.children), place.open)
            }
            // Of an entity from a query only what all entities have is known.
            Ty::Value(ref ty) if ty.trim_end_matches('?') == "Entity" => {
                if let Some(child) = self.declared.parts.get(name) {
                    let ty = Some(Ty::Place(child)).filter(|_| !child.ty.is_empty());
                    return Some(Found { ty, method: None, member: None, writable: child.writable, value: false, function: None });
                }
                (Some(&self.declared.parts), !self.declared.has_all_parts)
            }
            Ty::Value(_) | Ty::ReadOnlyList { .. } => (None, false),
        };
        if let Some((mut finding, _)) = renamed {
            let new = finding.suggestion.as_deref().unwrap_or("");
            finding.message = format!("'{}' has no '{name}'. Use '{new}'.", self.spelled(receiver));
            self.findings.push(finding);
            return None;
        }
        if let Some((group, field)) = members.and_then(|members| schema::in_a_group(members, name)) {
            let what = format!("'{}'", self.spelled(receiver));
            self.findings.push(Finding { span, ..Finding::in_a_group(&what, name, group, field) });
            return None;
        }
        if let Some(item) = of.name().strip_prefix("list<") {
            self.items = item.strip_suffix('>').map(|item| (id, item.to_owned()));
            if matches!(name, "push" | "pop" | "insert" | "remove" | "clear")
                && let Ty::ReadOnlyList { member, span } = of
            {
                self.error(span, "T010", format!("'{}' is read-only.", member.name));
                return None;
            }
            if !crate::names::LIST.contains(&name) {
                let (ty, what) = (of.name(), self.spelled(receiver));
                let (message, suggestion) = match crate::names::asked("list", Some(what), name) {
                    Some(how) => (format!("{ty} has no member '{name}'. {how}"), None),
                    None => crate::names::no_member(ty, name, crate::names::LIST),
                };
                self.findings.push(Finding { span, code: "T019", message, suggestion });
            }
            return None;
        }
        let lanes: &[&str] = match of.name() {
            "vec2" => &["x", "y"],
            "vec3" => &["x", "y", "z"],
            "vec4" | "quat" => &["x", "y", "z", "w"],
            _ => &[],
        };
        if !lanes.is_empty() {
            let colors = &["r", "g", "b", "a"][..lanes.len()];
            let swizzle = name.len() <= 4 && name.split("").filter(|c| !c.is_empty()).all(|c| lanes.contains(&c));
            let ty = match (of.name(), name.len()) {
                ("quat", _) if name == "euler" => "vec3",
                ("quat", 1) if swizzle => "float",
                ("quat", _) => "",
                (_, 1) if swizzle || colors.contains(&name) => "float",
                (_, 2) if swizzle => "vec2",
                (_, 3) if swizzle => "vec3",
                (_, 4) if swizzle => "vec4",
                _ => "",
            };
            if !ty.is_empty() {
                return Some(Found {
                    ty: Some(Ty::Value(ty.into())),
                    method: None,
                    member: None,
                    writable: true,
                    value: true,
                    function: None,
                });
            }
        } else if open || (members.is_none() && children.is_none_or(BTreeMap::is_empty)) {
            return None;
        }
        let what = self.spelled(receiver);
        let ty = of.name();
        if matches!(ty.trim_end_matches('?'), "Entity" | "me") {
            // One of its parts may have it, or a function of the language does that.
            let part = children.into_iter().flatten().find(|(_, part)| {
                let known = members_of(&part.ty).unwrap_or(&[]).iter().any(|m| m.name == name);
                part.ty != "Entity" && (known || part.children.contains_key(name))
            });
            // Or its place does, as `transform` of 3D.
            let place = members.unwrap_or(&[]).iter().find(|m| members_of(m.ty).is_some_and(|all| all.iter().any(|m| m.name == name)));
            let instead = match (name, part) {
                ("destroy" | "queue_free" | "kill" | "Destroy", _) => Some((format!("destroy({what})"), node.span)),
                ("translate" | "Translate" | "move_by", _) => Some((format!("{what}.position += …"), node.span)),
                (_, Some((part, _))) => Some((format!("{what}.{part}.{name}"), node.span)),
                _ => place.map(|place| (format!("{what}.{}.{name}", place.name), node.span)),
            };
            if let Some((new, span)) = instead {
                let message = format!("'{what}' has no member '{name}'. Use `{new}`.");
                self.findings.push(Finding { span, code: "T019", message, suggestion: None });
                return None;
            }
            // A component by the name it usually has.
            let mut meant = crate::names::meant_components(name, !self.flat);
            // In `me.audio.play()` it is one that can play.
            let behind = self.ast.nodes.iter().find(|n| n.kind == N::Member && n.children.first() == Some(&id));
            let has = |ty: &&str| members_of(ty).is_some_and(|all| all.iter().any(|m| behind.is_some_and(|n| text(self.ast, n.name) == Some(m.name))));
            if meant.iter().any(has) {
                meant.retain(has);
            }
            // Or by its type, as in `me.Coin`.
            let there = children.into_iter().flatten().find(|(_, part)| part.ty == name || meant.contains(&part.ty.as_str()));
            let how = match there {
                Some((called, part)) => format!("Its `{}` is available as `{what}.{called}`.", part.ty),
                None => {
                    let lines: Vec<_> = meant.iter().take(3).map(|ty| format!("`{ty} {name} {{}}`")).collect();
                    format!("Add {} to its entity in the scene or prefab.", lines.join(" or "))
                }
            };
            if there.is_some() || !meant.is_empty() {
                let message = format!("'{what}' has no member '{name}'. {how}");
                self.findings.push(Finding { span, code: "T019", message, suggestion: None });
                return None;
            }
        }
        let spoken = if what.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_')) { what } else { "value" };
        // Who is at the other side of a contact or behind a hit.
        let other = matches!(ty.trim_end_matches('?'), "Contact3D" | "WaterTouch3D" | "Impact3D" | "WaterAt" | "Hit3D" | "Hit2D" | "HitInfo2D" | "Ray3D");
        let who = ["entity", "source"].into_iter().find(|who| members.is_some_and(|all| all.iter().any(|m| m.name == *who)));
        let instead = match name {
            "other" | "collider" | "body" | "gameObject" if other => who.map(|who| format!("{spoken}.{who}")),
            "look_at" | "LookAt" if matches!(ty, "Entity" | "me" | "Transform3D") => {
                Some("me.transform.orientation = quat.look_at(me.world_position, place, vec3(0, 1, 0))".into())
            }
            "length" | "magnitude" | "len" if !lanes.is_empty() => Some(format!("length({spoken})")),
            "normalized" | "normalize" if !lanes.is_empty() => Some(format!("normalize({spoken})")),
            "distance" | "distance_to" if !lanes.is_empty() => Some(format!("distance({spoken}, other)")),
            "dot" if !lanes.is_empty() => Some(format!("dot({spoken}, other)")),
            "cross" if ty == "vec3" => Some(format!("cross({spoken}, other)")),
            "lerp" | "Lerp" if !lanes.is_empty() => Some(format!("lerp({spoken}, other, 0.5)")),
            "angle" | "to_angle" if ty == "vec2" => Some(format!("atan2({spoken}.y, {spoken}.x)")),
            "grounded" | "is_grounded" | "isGrounded" | "is_on_floor" if ty.starts_with("CharacterBody") => {
                Some(format!("{what}.on_floor()"))
            }
            // The two differ by one letter.
            _ if ty == "environment" && self.world.get("environments").is_some_and(|all| all.children.contains_key(name)) => {
                Some(format!("environment.blend_to(environments.{name}, time: 2s)"))
            }
            _ => None,
        };
        let what = if ty == what { format!("'{what}'") } else { format!("'{what}' ({ty})") };
        let names = (members.unwrap_or(&[]).iter().map(|m| m.name))
            .chain(children.into_iter().flat_map(|c| c.keys().map(String::as_str)))
            .chain(lanes.iter().copied());
        let message = format!("{what} has no member '{name}'.");
        let instead = instead.map(|new| format!("Use `{new}`."));
        let is_entity = matches!(ty.trim_end_matches('?'), "Entity" | "me");
        // No name of a part begins with a capital letter, a type does.
        let asked = if is_entity && name.starts_with(char::is_uppercase) { "get_component" } else { name };
        let asked = || crate::names::asked_of_the_engine(ty, name).or_else(|| crate::names::asked_of_the_engine(ty, asked));
        self.findings.push(match instead.or_else(|| asked().map(Into::into)) {
            Some(how) => Finding { span, code: "T019", message: format!("{message} {how}"), suggestion: None },
            None => Finding::unknown(span, "T019", message, name, names),
        });
        None
    }

    /// Whether somebody waits for what `spawn` doesn't give.
    fn takes_from_spawn(&mut self, value: Option<NodeId>) {
        let Some(value) = value.filter(|&value| self.ast.nodes[value].kind == N::Call) else { return };
        let callee = self.ast.nodes[value].children.first();
        let spawns = callee.is_some_and(|&callee| self.ast.nodes[callee].kind == N::Name && self.spelled(callee) == "spawn");
        if spawns && self.local("spawn").is_none() && !self.declared.functions.contains_key("spawn") {
            let message = "`spawn` returns nothing, because the entity is created at the end of the tick. Pass values as arguments: `spawn(prefabs.bolt, at: me.position, way: this.facing)`.";
            self.mistake(self.ast.nodes[value].span, "T010", message.into());
        }
    }

    fn call(&mut self, id: NodeId) -> Option<Ty<'a>> {
        let ast = self.ast;
        let c = &ast.nodes[id].children;
        let (&callee, arguments) = c.split_first()?;
        let target = &ast.nodes[callee];
        let name = self.spelled(callee);
        let found = if target.kind == N::Member && !name.starts_with("quat.") && !name.starts_with("mat4.") {
            self.member(callee)
        } else {
            if target.kind != N::Name && target.kind != N::Member {
                self.expr(callee);
            }
            None
        };
        // These hand each item of the list to a function.
        let each = text(ast, target.name).filter(|name| {
            matches!(*name, "map" | "filter" | "find" | "any" | "all" | "sort_by" | "min_by" | "max_by")
        });
        let item = self.items.take().filter(|(of, _)| *of == callee && each.is_some()).map(|(_, item)| item);
        let given: Vec<_> = arguments
            .iter()
            .map(|&argument| {
                let node = &ast.nodes[argument];
                let value = node.children.last().copied().filter(|_| node.kind == N::Argument).unwrap_or(argument);
                let named = text(ast, node.name).filter(|_| node.kind == N::Argument);
                self.handed = item.clone().filter(|_| ast.nodes[value].kind == N::Lambda);
                (value, named, self.given(value))
            })
            .collect();
        if let (Some(item), Some("filter" | "sort_by")) = (item, each) {
            return Some(Ty::Value(format!("list<{item}>")));
        }
        if let Some(found) = found {
            if let Some(function) = found.function {
                return self.called(id, text(ast, target.name)?, function, &given);
            }
            let Some(method) = found.method else {
                if found.value && found.ty.as_ref().is_some_and(|ty| family(ty.name()).is_some()) {
                    let ty = found.ty.as_ref().map_or("", Ty::name);
                    let message = format!("'{name}' is a {ty}, not a function.");
                    self.error(target.name.unwrap_or(target.span), "T010", message);
                }
                return None;
            };
            self.arguments(id, method, &given);
            // `world.all(SpawnPoint)` gives a list of those.
            let kind = method.params.iter().position(|param| param.ty == "component").and_then(|at| given.get(at));
            let ty = kind.map_or_else(|| method.ty.into(), |&(kind, ..)| format!("list<{}>", self.spelled(kind)));
            return Some(Ty::Value(ty));
        }
        let engine = if self.flat { &D2 } else { &D3 };
        if target.kind == N::Name
            && let Some(function) = engine.function(name)
            && self.local(name).is_none()
            && !self.declared.functions.contains_key(name)
            && (self.shadowed)(target.span.start).is_none()
        {
            self.arguments(id, function, &given);
            if name == "tween" {
                self.tween(&given);
            }
            return Some(Ty::Value(function.ty.into()));
        }
        if target.kind == N::Name
            && self.local(name).is_none()
            && !self.declared.functions.contains_key(name)
            && (self.shadowed)(target.span.start).is_none()
        {
            self.of_language(id, name, &given);
        }
        if name == "spawn"
            && self.local(name).is_none()
            && !self.declared.functions.contains_key(name)
            && let Some(&(value, None, ref ty)) = given.first()
        {
            let is_text = ty.as_ref().is_some_and(|ty| ty.name() == "text");
            let is_text_of_file = ty.is_none() && self.is_text_of_file(value);
            if let Some(text) = literal_text(ast, value) {
                let file = text.trim_end_matches(".hor").trim_end_matches(".prefab");
                let own = file.rsplit('/').next().unwrap_or(file);
                // The entity in it is often called almost like the file, `Box` in `box.prefab.hor`.
                let bare = |name: &str| name.replace('_', "").to_lowercase();
                let there = self.declared.copies.keys().find(|there| bare(there) == bare(own));
                let own = there.map_or(if plain_name(own) { own } else { "rock" }, String::as_str);
                let message = format!("`spawn` requires a prefab: `spawn(prefabs.{own}, …)`.");
                self.mistake(ast.nodes[value].span, "T010", message);
            } else if (is_text || is_text_of_file)
                && let Some((code, message)) = assembled::no_prefab(ast, value, self.declared)
                && (is_text || code == "T010")
            {
                self.mistake(ast.nodes[value].span, code, message);
            }
        }
        if target.kind == N::Name && self.local(name).is_none() {
            if let Some(params) = self.declared.functions.get(name) {
                for (index, (value, named, ty)) in given.iter().enumerate() {
                    let param = match named {
                        Some(named) => params.iter().find(|(name, _)| name == named),
                        None => params.get(index),
                    };
                    if let (Some((param, want)), Some(ty)) = (param, ty)
                        && (spatial(want) || spatial(ty.name()))
                    {
                        self.fits(want, ty.name(), param, ast.nodes[*value].span);
                    }
                }
                return None;
            }
            if (self.shadowed)(target.span.start).is_some() && !matches!(name, "vec2" | "vec3" | "vec4" | "quat" | "mat4") {
                return None;
            }
        }
        if name == "save"
            && let Some((value, _, Some(ty))) = given.get(1)
            && (matches!(ty.name(), "Entity" | "me") || D3.component(ty.name()).or_else(|| D2.component(ty.name())).is_some())
        {
            let message = "`save` can't store entities or components. Store the required values, for example `me.position`.";
            let span = ast.nodes[*value].span;
            self.findings.push(Finding { span, code: "T010", message: message.into(), suggestion: None });
        }
        let first = given.first().and_then(|(_, _, ty)| ty.as_ref()).map(|ty| ty.name().to_owned());
        let ty = match name {
            "vec2" | "vec3" | "vec4" | "quat" | "mat4" => name,
            "quat.from_euler" | "quat.axis_angle" | "quat.look_at" | "quat.rotate_toward" => "quat",
            "mat4.trs" | "mat4.perspective" => "mat4",
            "rotate_vec3" | "transform_point" | "transform_vector" | "cross" => "vec3",
            "asin" | "acos" | "atan" | "atan2" => "angle",
            "length" | "distance" | "dot" | "sqrt" | "sin" | "cos" | "tan" => "float",
            "move_toward" if first.as_deref() == Some("angle") => "angle",
            "lerp" | "move_toward" => {
                let vector = first.filter(|ty| matches!(ty.as_str(), "vec2" | "vec3" | "vec4"));
                return match (vector, name) {
                    (Some(ty), _) => Some(Ty::Value(ty)),
                    (None, "move_toward") => Some(Ty::Value("float".into())),
                    _ => None,
                };
            }
            "slerp" | "nlerp" | "normalize" | "inverse" | "transpose" => {
                return first.filter(|ty| spatial(ty)).map(Ty::Value);
            }
            _ => return None,
        };
        Some(Ty::Value(ty.into()))
    }

    /// Whether `destroy`, `save`, `load` and `quit`, which stand in no table of the engine, get what they take.
    fn of_language(&mut self, call: NodeId, name: &str, given: &[Given<'a>]) {
        let (count, says) = match name {
            "destroy" => (1, "`destroy` expects an entity. Use `destroy(me)` for the own entity."),
            "save" => (2, "`save` expects a name and a value: `save(\"best\", this.points);`."),
            "load" => (1, "`load` expects the name of a saved value: `load(\"best\") ?? 0`."),
            "quit" => (0, "`quit` expects no arguments. Use `quit()`."),
            _ => return,
        };
        if given.len() != count {
            return self.mistake(self.ast.nodes[call].span, "T010", says.into());
        }
        let Some((value, ty)) = given.iter().find(|(_, named, _)| *named != Some("value")).map(|(value, _, ty)| (*value, ty)) else {
            return;
        };
        let span = self.ast.nodes[value].span;
        let kind = ty.as_ref().and_then(|ty| family(ty.name())).filter(|kind| *kind != "null");
        if name != "destroy" {
            if kind.is_some_and(|kind| kind != "text") {
                self.mistake(span, "T010", format!("The first argument must be the name as text. {says}"));
            }
            return;
        }
        let what = self.spelled(value);
        let ty = ty.as_ref().map_or("", Ty::name);
        let is_part = D3.component(ty).or_else(|| D2.component(ty)).is_some();
        let message = match kind {
            _ if what == "this" => "`this` is the behaviour. Use `destroy(me)` for its entity.".to_owned(),
            _ if what.starts_with("prefabs.") => {
                format!("`{what}` is a prefab. `destroy` expects an instance, for example `me`.")
            }
            Some("list") => format!("`destroy` expects a single entity. Use `for one in {what} {{ destroy(one); }}`."),
            Some("text") => match literal_text(self.ast, value).filter(|name| plain_name(name)) {
                Some(name) => format!("`destroy` expects an entity, not a name. Use `scene.{name}`."),
                None => "`destroy` expects an entity, not a name.".to_owned(),
            },
            None if is_part => format!("`{what}` is a component. `destroy` expects the entity: `destroy(me);`."),
            Some(kind) if kind != "Entity" => format!("{says} Got {}.", in_words(ty)),
            _ => return,
        };
        self.mistake(span, "T010", message);
    }

    /// The field that a tween moves has to be one with values in between, and `to` one of them.
    fn tween(&mut self, given: &[(NodeId, Option<&'a str>, Option<Ty<'a>>)]) {
        let Some(&(field, None, _)) = given.first() else { return };
        let node = &self.ast.nodes[field];
        if node.kind != N::Member {
            return;
        }
        // What is wrong with the name was said when the arguments were looked at.
        let known = self.findings.len();
        let found = self.member(field);
        self.findings.truncate(known);
        let Some(found) = found else { return };
        let (name, span) = (text(self.ast, node.name).unwrap_or(""), node.name.unwrap_or(node.span));
        if found.method.is_none() && !found.writable {
            return self.mistake(span, "T010", format!("'{name}' is read-only."));
        }
        let ty = found.ty.as_ref().map_or("", Ty::name);
        let between = ["number", "angle", "vec2", "vec3", "vec4", "quat", "color", "duration"];
        if found.method.is_some() || family(ty).is_some_and(|family| !between.contains(&family)) {
            let message = format!(
                "'{name}' can't be interpolated. A tween requires a number, vector, angle, rotation, duration or color."
            );
            return self.mistake(span, "T010", message);
        }
        let to = given.iter().find(|(_, named, _)| *named == Some("to"));
        if let Some((value, _, Some(to))) = to {
            let (want, span) = (ty.trim_end_matches('?'), self.ast.nodes[*value].span);
            if family(want) == Some("color") && family(to.name()) == Some("text") {
                return self.mistake(span, "T010", "'to' must be a color such as `0xff4040`.".into());
            }
            match (family(want), family(to.name())) {
                // What to write in its place is said there.
                (Some("angle" | "duration"), _) | (_, Some("angle" | "duration" | "null")) => self.fits(want, to.name(), "to", span),
                _ if !fits(want, to.name()) && !is_whole(want) => {
                    self.mistake(span, "T010", format!("'to' must be {want} like '{name}', got {}.", to.name()));
                }
                _ => {
                    if let Some(member) = found.member {
                        self.in_range(*value, member);
                    }
                }
            }
        }
    }

    fn arguments(&mut self, call: NodeId, method: &Member, given: &[Given<'a>]) {
        let mut seen = vec![false; method.params.len()];
        for (index, (value, named, ty)) in given.iter().enumerate() {
            let span = self.ast.nodes[*value].span;
            let position = match named {
                Some(named) => method.params.iter().position(|p| p.name == *named),
                None => (index < method.params.len()).then_some(index),
            };
            let Some(position) = position else {
                if let Some((old, new)) = named.and_then(|old| Some((old, schema::renamed_argument(method.name, old)?))) {
                    let span = self.ast.nodes[call].children.iter().map(|&id| &self.ast.nodes[id]);
                    let span = span.filter(|node| text(self.ast, node.name) == Some(old)).find_map(|node| node.name);
                    let finding = Finding { span: span.unwrap_or(self.ast.nodes[*value].span), code: "P007", message: format!("Use '{new}' instead of '{old}'."), suggestion: Some(new.into()) };
                    self.findings.push(finding);
                    return;
                }
                let message = format!("'{}' expects {}.", method.name, method.signature());
                self.error(span, "T010", message);
                return;
            };
            seen[position] = true;
            let param = &method.params[position];
            let want = if param.optional { format!("{}?", param.ty) } else { param.ty.to_owned() };
            if let Some(ty) = ty.as_ref().filter(|ty| !self.is_told(*value, param.ty, param.values, ty.name())) {
                self.fits(&want, ty.name(), param.name, span);
            }
            self.named_value(*value, param.ty, param.values);
            if method.name == "rebind"
                && param.name == "button"
                && let Some(message) = literal_text(self.ast, *value).and_then(|button| crate::packages::Button::mistake(&button))
            {
                self.mistake(span, "T010", format!("{message} Use the names of `actions` in `project.hor`, such as `E`, `Mouse.Left` or `Pad.A`."));
            }
        }
        if method.name == "rebind" {
            self.rebound(method, given);
        }
        // Without a way there is nothing an `ease` could say about it.
        let place = |name: &str| method.params.iter().position(|param| param.name == name);
        if let (Some(fade), Some(ease)) = (place("fade"), place("ease"))
            && seen[ease]
            && !seen[fade]
        {
            let message = format!("`ease` requires a `fade`: `{}(fade: 1s, ease: in_out_sine)`.", method.name);
            self.mistake(self.ast.nodes[call].span, "T010", message);
        }
        let missing = method.params.iter().zip(seen).find(|(param, seen)| !param.optional && !seen);
        if let Some((param, _)) = missing {
            let message = format!("'{}' requires '{}'. It expects {}.", method.name, param.name, method.signature());
            self.error(self.ast.nodes[call].span, "T010", message);
        }
    }

    /// An action that nobody can give another button, which would stop the script.
    fn rebound(&mut self, method: &Member, given: &[Given<'a>]) {
        let value = |name: &str| {
            let place = method.params.iter().position(|param| param.name == name);
            let here = given.iter().enumerate().find(|(index, (_, named, _))| named.map_or(Some(*index) == place, |named| named == name));
            here.map(|(_, (value, ..))| *value)
        };
        let Some((action, name)) = value("action").and_then(|value| Some((value, self.known_name(value)?))) else { return };
        let mut engine = schema::ACTIONS.iter().chain(schema::ACTIONS_3D);
        if engine.any(|(known, keys)| *known == name && keys.is_empty()) {
            let message = format!("`{name}` is bound to mouse movement and has no button to rebind.");
            return self.mistake(self.ast.nodes[action].span, "T010", message);
        }
        if let Some(way) = value("way")
            && self.declared.one_way.contains(&name)
            && self.known_name(way).as_deref() == Some("minus")
        {
            let message = format!(
                "`{name}` has a single list of keys and no `minus`. Remove `way`, or define both directions in `actions` of `project.hor`: `{name}: {{ minus: [Q], plus: [E] }}`."
            );
            self.mistake(self.ast.nodes[way].span, "T010", message);
        }
    }

    /// `jump` where a known name stands, also in quotes. `None` for a value that is known in the game only.
    fn known_name(&self, value: NodeId) -> Option<String> {
        let node = &self.ast.nodes[value];
        let name = || node.span.text(self.ast.source()).filter(|_| node.kind == N::Name).filter(|name| self.local(name).is_none());
        literal_text(self.ast, value).or_else(|| name().map(str::to_owned))
    }

    /// A text that has to be one of a choice, or a layer or tag of the project.
    fn named_value(&mut self, value: NodeId, ty: &str, values: &'static [&'static str]) {
        // A plain name is looked at with all of them, in `check`.
        let Some(name) = literal_text(self.ast, value) else {
            return;
        };
        let span = self.ast.nodes[value].span;
        if let Some(finding) = unknown_name(span, &name, ty, values, self.declared) {
            self.findings.push(finding);
        } else if matches!(ty.trim_end_matches('?'), "choice" | "tag" | "tags" | "layer" | "layers" | "action" | "component")
            && self.game
            && plain_name(&name)
            && self.local(&name).is_none()
            && !self.declared.functions.contains_key(&name)
        {
            self.findings.push(quoted(span, name));
        }
    }

    fn fits(&mut self, want: &str, got: &str, name: &str, span: Span) {
        // An enum of the project takes its cases, which stand there as names.
        let is_enum = self.declared.enums.contains_key(want.trim_end_matches('?'));
        if !fits(want, got) || (is_enum && family(got).is_some() && !(got == "null" && want.ends_with('?'))) {
            // Mixing these up is a mistake in 2D as well.
            match (family(want), family(got)) {
                (Some("angle"), Some("number")) => {
                    let help = in_degrees(span.text(self.ast.source()).unwrap_or(""));
                    return self.mistake(span, "T010", format!("'{name}' must be an angle, got a number.{help}"));
                }
                (Some("duration"), Some(_)) => {
                    let help = match family(got) {
                        Some("number") => in_seconds(span.text(self.ast.source()).unwrap_or("")),
                        _ => String::new(),
                    };
                    return self.mistake(span, "T010", format!("'{name}' must be a duration such as `300ms`.{help}"));
                }
                (Some("number"), Some("duration")) => {
                    let help = "Divide it by `1s` to get seconds.";
                    return self.mistake(span, "T010", format!("'{name}' must be a number, got a duration. {help}"));
                }
                (Some("number"), Some("angle")) => {
                    let help = "Divide it by `1deg` to get degrees.";
                    return self.mistake(span, "T010", format!("'{name}' must be a number, got an angle. {help}"));
                }
                _ => {}
            }
            let message = if got == "null" {
                format!("'{name}' is {} and can't be null.", in_words(want))
            } else if is_whole(want) && is_part(got) {
                format!("'{name}' must be {want}, got {got}. Convert it with `as int`.")
            } else if got == "angle" && want.trim_end_matches('?') == "vec3" && name == "rotation" {
                "`rotation` in 3D has three angles (pitch, yaw, roll), got one. Use `transform.orientation = quat.axis_angle(vec3(0, 1, 0), angle)`."
                    .into()
            } else if bare(want) == "place" {
                let what = span.text(self.ast.source()).unwrap_or("");
                let help = match what.strip_prefix('"').and_then(|name| name.strip_suffix('"')).filter(|name| plain_name(name)) {
                    Some(name) => format!(" Use `scene.{name}` for an entity of the scene."),
                    None if D2.component(bare(got)).or_else(|| D3.component(bare(got))).is_some() => format!(" Use `{what}.entity` for its entity."),
                    None => String::new(),
                };
                format!("'{name}' must be {}, got {}.{help}", in_words(want), bare(got))
            } else {
                let mut message = format!("'{name}' must be {}, got {}.", in_words(want), got.trim_end_matches('?'));
                let lanes = match want.trim_end_matches('?') {
                    "vec2" => 2,
                    "vec3" => 3,
                    _ => 0,
                };
                // One number for all of them.
                let one = span.text(self.ast.source()).unwrap_or("");
                if lanes > 0 && family(got) == Some("number") && one.len() <= 20 && !one.contains(['(', ' ', '\n']) {
                    message.push_str(&format!(" Use `vec{lanes}({})`.", vec![one; lanes].join(", ")));
                }
                message
            };
            self.mistake(span, "T010", message);
        } else if got.ends_with('?') && !want.ends_with('?') && (family(want).is_some() || want == bare(got)) {
            let what = span.text(self.ast.source()).unwrap_or("");
            self.mistake(span, "T016", crate::nulls::message(what, None));
        }
    }

    /// A function that somebody thinks the engine calls, such as `on_collision`. It would do nothing, and say nothing.
    fn nearly_called(&mut self, id: NodeId) {
        let node = &self.ast.nodes[id];
        let Some(name) = text(self.ast, node.name) else { return };
        let calls = if self.flat { D2.calls } else { D3.calls };
        if let Some(message) = schema::not_yet(name).filter(|_| self.operator(id) != "on" && !self.flat) {
            return self.mistake(node.name.unwrap_or(node.span), "R001", message);
        }
        if self.operator(id) == "on" || calls.iter().any(|call| call.name == name) {
            return;
        }
        let mut takes = node.children.iter().map(|&child| &self.ast.nodes[child]).filter(|child| child.kind == N::Parameter);
        let takes = takes.next().map_or("", |first| text(self.ast, first.name).unwrap_or(""));
        if let Some(meant) = other_engines_hook(name, takes) {
            return self.nobody_calls(node, name, meant);
        }
        if !name.starts_with("on_") {
            return;
        }
        let touch = matches!(
            name,
            "on_collision" | "on_collide" | "on_collision_enter" | "on_trigger" | "on_trigger_enter" | "on_touch" | "on_overlap"
                | "on_body_entered" | "on_hit"
        );
        let meant = match hidl_syntax::layouts::nearest(name, calls.iter().map(|call| call.name).filter(|name| schema::not_yet(name).is_none())) {
            _ if name == "on_ragdoll" && !self.flat => "on_ragdoll",
            Some(near) => near,
            None if touch && !self.flat => "on_contact",
            None if matches!(name, "on_click" | "on_clicked" | "on_button" | "on_button_pressed") => "on_pressed",
            None => return,
        };
        self.nobody_calls(node, name, meant);
    }

    /// Says that only the engine could call the function `name`, and that it calls `meant`.
    fn nobody_calls(&mut self, node: &hidl_syntax::Node, name: &str, meant: &str) {
        // Then the script calls it on its own.
        let source = self.ast.source();
        let words = source.match_indices(name).filter(|(at, _)| {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            !source[..*at].ends_with(word) && !source[at + name.len()..].starts_with(word)
        });
        if words.count() == 1 {
            let message = format!("'{name}' is never called. The engine calls `{meant}`.");
            self.mistake(node.name.unwrap_or(node.span), "T019", message);
        }
    }

    fn assignment(&mut self, id: NodeId) {
        let ast = self.ast;
        let node = &ast.nodes[id];
        let &[target, value, ..] = &node.children[..] else {
            return self.all(&node.children);
        };
        let plain = self.operator(id) == "=";
        let place = &ast.nodes[target];
        if let Some((name, span)) = self.indexed_read_only_list(target) {
            self.expr(target);
            self.given(value);
            return self.error(span, "T010", format!("'{name}' is read-only."));
        }
        if place.kind != N::Member {
            self.expr(target);
            let got = self.given(value);
            if plain && place.kind == N::Name {
                let name = self.spelled(target);
                let before = self.local(name).cloned().flatten();
                // A variable that takes values of several types has none.
                let after = match (before, got) {
                    (Some(before), Some(got))
                        if family(before.name()) == family(got.name())
                            && (matches!(before, Ty::ReadOnlyList { .. }) || matches!(got, Ty::ReadOnlyList { .. })) =>
                    {
                        Some(got)
                    }
                    (Some(before), Some(got)) if got.name() == "null" || family(before.name()) == family(got.name()) => {
                        match before.name().ends_with('?') || !got.name().ends_with('?') && got.name() != "null" {
                            true => Some(before),
                            false => Some(Ty::Value(format!("{}?", before.name()))),
                        }
                    }
                    _ => None,
                };
                if let Some(slot) = self.scopes.iter_mut().rev().find_map(|scope| scope.get_mut(name)) {
                    *slot = after;
                }
            }
            return;
        }
        let found = self.member(target);
        let got = self.given(value);
        let Some(found) = found else { return };
        let name = text(ast, place.name).unwrap_or("");
        let span = place.name.unwrap_or(place.span);
        if let Some(member) = found.method {
            let message = format!("'{}' is a function and can't be assigned.", member.name);
            return self.error(span, "T010", message);
        }
        // The entity of a component isn't made of anything that a script could change.
        if name != "entity" && matches!(&found.ty, Some(Ty::Place(place)) if place.worked_out) {
            return self.mistake(span, "T010", crate::names::worked_out(name));
        }
        // Neither can a lane of it, such as `forward.x`.
        let mut fixed = (!found.writable).then_some(name);
        let mut below = place.children[0];
        while fixed.is_none() && ast.nodes[below].kind == N::Member {
            fixed = self.fixed_vector(below);
            below = ast.nodes[below].children[0];
        }
        if let Some(group) = found.member.filter(|member| member.is_group()) {
            let message = group_stays(group, self.spelled(target));
            return self.findings.push(Finding { span, code: "T010", message, suggestion: None });
        }
        if let Some(name) = fixed {
            let mut message = format!("'{name}' is read-only.");
            // A component stays the one it is, with new values.
            if let Some(Ty::Place(part)) = &found.ty
                && let Some((field, _)) = part.children.iter().find(|(_, field)| field.writable)
                && !found.writable
                && part.ty != "Entity"
            {
                message = format!("{message} Set its fields, for example `{}.{field}`.", self.spelled(target));
            }
            return self.findings.push(Finding { span, code: "T010", message, suggestion: None });
        }
        let step = matches!(self.operator(id), "+=" | "-=");
        if step
            && let (Some(want), Some(got)) = (&found.ty, &got)
            && let (Some(x), Some(y)) = (family(want.name()), family(got.name()))
            && x != y
        {
            // `text += number` puts them together.
            if !matches!(x, "text" | "list" | "map") {
                return self.fits(want.name(), got.name(), name, ast.nodes[value].span);
            }
        }
        let scales = matches!(self.operator(id), "+=" | "-=" | "*=" | "/=");
        if scales
            && let (Some(want), Some(got)) = (&found.ty, &got)
            && is_whole(want.name())
            && is_part(got.name())
        {
            return self.fits(want.name(), got.name(), name, ast.nodes[value].span);
        }
        if plain
            && let Some(want) = &found.ty
        {
            let known = self.findings.len();
            let is_told = |got: &Ty| found.member.is_some_and(|member| self.is_told(value, member.ty, member.values, got.name()));
            if let Some(got) = got.as_ref().filter(|got| !is_told(got)) {
                let span = ast.nodes[value].span;
                let raw = span.text(ast.source()).unwrap_or("");
                if got.name() == "bool"
                    && let Some(finding) = found.member.and_then(|member| bool_for_choice(span, raw, name, member))
                {
                    self.findings.push(finding);
                } else {
                    self.fits(want.name(), got.name(), name, span);
                }
            }
            if let Some(member) = found.member {
                self.named_value(value, member.ty, member.values);
                if self.findings.len() == known {
                    self.in_range(value, member);
                }
                let node = &ast.nodes[value];
                if node.kind == N::Name && self.local(self.spelled(value)).is_none() && (self.shadowed)(node.span.start).is_none() {
                    self.word_of_another(target, value, member);
                }
            }
        }
    }

    /// A number that the engine makes nothing of is told here, as it is in a scene.
    fn in_range(&mut self, value: NodeId, member: &Member) {
        if let Some(message) = crate::world::out_of_range(self.ast, value, member) {
            self.mistake(self.ast.nodes[value].span, "T010", message);
        }
    }

    /// The name `value` beside the field `member`. Another field that is called the same may take it, and here it is known
    /// which one it is.
    fn word_of_another(&mut self, field: NodeId, value: NodeId, member: &Member) {
        let name = self.spelled(value);
        if member.ty.trim_end_matches('?') == "choice" && words::takes(self.ast, field, name) {
            let span = self.ast.nodes[value].span;
            self.findings.extend(unknown_name(span, name, member.ty, member.values, self.declared));
        }
    }

    /// Whether `value`, which has the type `got`, is a variable where one of the known names can stand. It was looked at
    /// with those, in `check`, which says what is wrong with it.
    fn is_told(&self, value: NodeId, want: &'static str, values: &'static [&'static str], got: &str) -> bool {
        let node = &self.ast.nodes[value];
        let name = Some(node.span).filter(|_| node.kind == N::Name).and_then(|span| span.text(self.ast.source()));
        let kind = words::Kind::of(want, values);
        name.zip(kind).is_some_and(|(name, kind)| own_name(node.span, name, &kind, Some(got)).is_some())
    }

    /// The name of a member that is a vector and can only be read.
    fn fixed_vector(&mut self, id: NodeId) -> Option<&'a str> {
        // It was read before, and has reported what it had to.
        let count = self.findings.len();
        let found = self.member(id);
        self.findings.truncate(count);
        let member = found?.member?;
        (!member.writable && spatial(member.ty)).then_some(member.name)
    }

    /// A read-only list in a place such as `material.wear.effects[0].amount`.
    fn indexed_read_only_list(&mut self, mut id: NodeId) -> Option<(&'static str, Span)> {
        loop {
            let node = &self.ast.nodes[id];
            let receiver = *node.children.first()?;
            match node.kind {
                N::Index => {
                    let count = self.findings.len();
                    let of = self.expr(receiver);
                    self.findings.truncate(count);
                    if let Some(Ty::ReadOnlyList { member, span }) = of {
                        return Some((member.name, span));
                    }
                }
                N::Member | N::Group => {}
                _ => return None,
            }
            id = receiver;
        }
    }

    fn binary(&mut self, id: NodeId) -> Option<Ty<'a>> {
        let c = &self.ast.nodes[id].children;
        let &[left, right] = &c[..] else {
            self.all(c);
            return None;
        };
        let op = self.operator(id);
        let a = self.expr(left);
        let b = self.expr(right);
        if matches!(op, "+" | "-" | "*" | "/" | "%" | "<" | ">" | "<=" | ">=") {
            for (side, ty) in [(left, &a), (right, &b)] {
                if let Some(ty) = ty {
                    self.needs(side, ty.name(), None);
                }
            }
        }
        let value = |ty: &str| Some(Ty::Value(ty.to_owned()));
        if matches!(op, "==" | "!=") {
            for (tags, one) in [(&a, right), (&b, left)] {
                if tags.as_ref().is_some_and(|tags| tags.name() == "tags") && self.ast.nodes[one].kind != N::List {
                    let list = if one == right { left } else { right };
                    let no = if op == "==" { "" } else { "!" };
                    let (one, list) = (self.spelled(one), self.spelled(list));
                    let ask = if no.is_empty() { format!("{one} in {list}") } else { format!("!({one} in {list})") };
                    let message = format!("An entity can have several tags. Use `{ask}`.");
                    self.mistake(self.ast.nodes[id].span, "T010", message);
                    return Some(Ty::Value("bool".into()));
                }
            }
        }
        if matches!(op, "==" | "!=" | "in") {
            for (known, text) in [(left, right), (right, left)] {
                if self.ast.nodes[known].kind != N::Member {
                    continue;
                }
                let (is_text, span) = (literal_text(self.ast, text).is_some(), self.ast.nodes[text].span);
                let name = self.spelled(text);
                let is_bool = self.ast.nodes[text].kind == N::Literal && matches!(name, "true" | "false");
                let is_known_name = self.ast.nodes[text].kind == N::Name
                    && self.local(name).is_none()
                    && (self.shadowed)(span.start).is_none();
                if !is_text && !is_known_name && !is_bool {
                    continue;
                }
                let count = self.findings.len();
                let member = self.member(known).and_then(|found| found.member);
                self.findings.truncate(count);
                let Some(member) = member else { continue };
                if is_bool {
                    if let Some(finding) = bool_for_choice(span, name, member.name, member) {
                        self.findings.push(finding);
                    }
                    continue;
                }
                match is_text {
                    true => self.named_value(text, member.ty, member.values),
                    false => self.word_of_another(known, text, member),
                }
            }
        }
        if matches!(op, "+" | "-" | "%" | "==" | "!=" | "<" | ">" | "<=" | ">=")
            && let (Some(x), Some(y)) = (&a, &b)
            && let Some(number) = match (family(x.name()), family(y.name())) {
                (Some("angle"), Some("number")) => Some(right),
                (Some("number"), Some("angle")) => Some(left),
                _ => None,
            }
        {
            let help = in_degrees(self.spelled(number));
            self.mistake(self.ast.nodes[number].span, "T010", format!("Can't combine a number and an angle.{help}"));
        }
        if matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" | "in") {
            return value("bool");
        }
        if op == "??" {
            let (Ty::Value(a), b) = (a?, b?) else { return None };
            let a = a.trim_end_matches('?');
            return if a == b.name() { value(a) } else { None };
        }
        let (a, b) = (a?, b?);
        let (x, y) = (family(a.name())?, family(b.name())?);
        let vector = |ty: &str| matches!(ty, "vec2" | "vec3" | "vec4");
        match (op, x, y) {
            ("*", "quat", "quat" | "vec3") => value(y),
            ("*", "mat4", "mat4" | "vec4") => value(y),
            ("/", "angle", "angle") => value("float"),
            ("+" | "-", "angle", "angle") | ("*" | "/", "angle", "number") | ("*", "number", "angle") => value("angle"),
            (_, "quat", _) | (_, _, "quat") if matches!(op, "+" | "-" | "*" | "/") => {
                let message = format!("{} {op} {} isn't supported. Combine rotations with '*'.", x, y);
                self.error(self.ast.nodes[id].span, "T010", message);
                None
            }
            ("+" | "-" | "*" | "/", ..) if vector(x) && vector(y) && x != y => {
                self.error(self.ast.nodes[id].span, "T010", format!("{x} {op} {y} isn't supported."));
                None
            }
            ("+" | "-" | "*" | "/" | "%", "number", "number") => value(match (a.name(), b.name()) {
                (a, b) if is_whole(a) && is_whole(b) => "int",
                (a, b) if is_part(a) || is_part(b) => "float",
                _ => "number",
            }),
            ("+" | "-" | "*" | "/", ..) if x == y && vector(x) => value(x),
            ("*" | "/", _, "number") if vector(x) => value(x),
            ("*", "number", _) if vector(y) => value(y),
            _ => None,
        }
    }
}

/// What the engine calls in place of a function that another engine calls. `takes` is the name of its first value. A name
/// that a game could call from another script as well, such as `start()`, isn't among them.
fn other_engines_hook(name: &str, takes: &str) -> Option<&'static str> {
    let of_a_frame = matches!(takes, "dt" | "delta" | "delta_time" | "deltaTime" | "elapsed");
    Some(match name {
        "update" | "late_update" | "process" | "_process" | "on_update" | "on_tick" | "tick" if of_a_frame => "on tick(dt)",
        "fixed_update" | "physics_process" | "_physics_process" | "on_fixed_update" | "on_fixed_tick" | "physics_update"
            if of_a_frame =>
        {
            "on fixed_tick(dt)"
        }
        "_process" => "on tick(dt)",
        "_physics_process" => "on fixed_tick(dt)",
        "_ready" | "awake" | "on_ready" | "on_start" | "on_enable" | "on_spawn" if takes.is_empty() => "on ready",
        "on_destroy" | "on_destroyed" | "_exit_tree" if takes.is_empty() => "on destroy",
        _ => return None,
    })
}

/// Whether `name` can stand without quotes.
pub(crate) fn plain_name(name: &str) -> bool {
    let tokens = hidl_syntax::lex(name, Default::default()).tokens;
    tokens.first().is_some_and(|t| t.kind == TokenKind::Word && t.span.text(name) == Some(name))
        && !matches!(name, "true" | "false" | "null" | "this")
}

/// `"coin"` where a plain name stands.
pub(crate) fn quoted(span: Span, name: String) -> Finding {
    let message = format!("Fixed names have no quotes: `{name}`.");
    Finding { span, code: "P007", message, suggestion: Some(name) }
}

/// A variable of the script that stands where a known name can, and is something else than a name.
fn own_name(span: Span, name: &str, kind: &words::Kind, ty: Option<&str>) -> Option<Finding> {
    let ty = ty?;
    let bare = ty.trim_end_matches('?');
    let wanted = kind.ty.trim_end_matches('?');
    let numbers = wanted.starts_with("layer") && (bare == "int" || bare.starts_with("list"));
    if numbers || matches!(bare, "text" | "dynamic" | "null" | "asset" | "") || bare == wanted {
        return None;
    }
    let (what, long) = match wanted {
        "choice" => ("a fixed name", None),
        "tag" | "tags" => ("a tag", Some(format!("tags.{name}"))),
        "component" => ("a component", None),
        "action" => ("an input action", Some(format!("actions.{name}"))),
        _ => ("a layer", Some(format!("layers.{name}"))),
    };
    let a = if ty.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) { "an" } else { "a" };
    let message = match (&long, kind.takes(name)) {
        (Some(long), _) => format!("'{name}' is {a} {ty} of this script, not {what}. Use `{long}` for the one of the project."),
        (None, true) => format!("'{name}' is {a} {ty} of this script, not {what}. Rename the variable."),
        (None, false) => format!("'{name}' is {a} {ty} of this script, not {what}."),
    };
    Some(Finding { span, code: "T010", message, suggestion: long })
}

/// A name nobody knows, beside a field of the script's own.
fn unknown_own(span: Span, name: &str, declared: &Declared) -> Finding {
    let cases = declared.enums.values().flatten().map(String::as_str);
    let hint = hidl_syntax::layouts::hint(name, cases);
    Finding { span, code: "T010", message: format!("'{name}' not found{}", if hint.is_empty() { "." } else { &hint }), suggestion: None }
}

/// A `bool` written for a `choice` that has `on` and `off`, such as `Mesh3D.cast_shadows`.
fn bool_for_choice(span: Span, raw: &str, name: &str, member: &Member) -> Option<Finding> {
    if member.ty.trim_end_matches('?') != "choice" || !member.values.contains(&"on") || !member.values.contains(&"off") {
        return None;
    }
    let fix = match raw {
        "true" => Some("on".to_owned()),
        "false" => Some("off".to_owned()),
        _ => None,
    };
    let hint = fix.as_ref().map_or_else(String::new, |fix| format!(" Use `{fix}`."));
    let message = format!("'{name}' must be one of {}, got bool.{hint}", member.values.join(", "));
    Some(Finding { span, code: "T010", message, suggestion: fix })
}

/// `name` as the value of a choice, a layer or a tag.
pub(crate) fn unknown_name(
    span: Span,
    name: &str,
    ty: &str,
    values: &'static [&'static str],
    declared: &Declared,
) -> Option<Finding> {
    let ty = ty.trim_end_matches('?');
    let named = match ty {
        "choice" if values.contains(&name) => return None,
        "choice" => {
            let same = |value: &&&str| {
                value.replace('_', "").eq_ignore_ascii_case(name) || (**value == "box" && name.eq_ignore_ascii_case("aabb"))
            };
            if let Some(&new) = values.iter().find(same) {
                let message = format!("Use '{new}' instead of '{name}'.");
                return Some(Finding { span, code: "P007", message, suggestion: Some(new.into()) });
            }
            let message = format!("'{name}' not found.");
            return Some(Finding::unknown(span, "T010", message, name, values.iter().copied()));
        }
        "layer" | "layers" => &declared.layers,
        "tag" | "tags" => &declared.tags,
        "action" => &declared.actions,
        "component" => {
            let known = declared.components.as_ref()?;
            let is_there = known.contains_key(name);
            if !is_there && declared.called.contains_key(name) {
                let message = format!("'{name}' is a behaviour. Queries only support a `component` or a tag. Add a tag to the entities and use `world.query(door)`.");
                return Some(Finding { span, code: "T019", message, suggestion: None });
            }
            let message = format!("Component '{name}' isn't declared in any script.");
            let known = known.keys().map(String::as_str);
            return (!is_there).then(|| Finding::unknown(span, "T019", message, name, known));
        }
        _ => return None,
    };
    let named = named.as_ref()?;
    if named.contains(name) || (ty == "tag" && name.is_empty()) {
        return None;
    }
    // Every layer, where there can be several.
    if name == "all" && ty == "layers" {
        return None;
    }
    let kind = match ty {
        "layers" => "layer",
        "tags" => "tag",
        ty => ty,
    };
    let message = format!("project.hor has no {kind} '{name}'.");
    Some(Finding::unknown(span, "T019", message, name, named.iter().map(String::as_str)))
}
