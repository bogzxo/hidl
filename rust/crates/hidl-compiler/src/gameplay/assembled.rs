//! Paths that a script puts together, as in `play_sound($"assets/audio/step{n}.wav")`. A game that is published takes
//! only files along that are named somewhere, so these would be missing there and nowhere else.
use super::{
    Declared, Finding, Own,
    schema::{D2, D3, Member},
    text,
};
use hidl_syntax::{Ast, NodeId, NodeKind as N};

/// How far a value is followed through variables and functions.
const DEEPEST: usize = 8;

/// Every path that is put together where the engine wants a file. `kept` are the patterns under `keep` in `project.hor`.
pub fn check(ast: &Ast, shadowed: &dyn Fn(usize) -> Option<Own>, kept: &[String]) -> Vec<Finding> {
    let mut findings = vec![];
    // Without a hole, a sum and a function of the library there is nothing to put together.
    if !ast
        .nodes
        .iter()
        .any(|node| matches!(node.kind, N::Interpolation | N::Binary) || node.kind == N::Member && text(ast, Some(node.span)).is_some_and(is_of_library))
    {
        return findings;
    }
    for node in &ast.nodes {
        let value = match (node.kind, &node.children[..]) {
            (N::Call, [callee, given @ ..]) => {
                let span = ast.nodes[*callee].span;
                let is_it =
                    text(ast, Some(span)) == Some("play_sound") && shadowed(span.start).is_none();
                super::audio_of(ast, given).filter(|_| is_it)
            }
            (N::Assignment, &[target, value]) => {
                let target = &ast.nodes[target];
                let is_it = target.kind == N::Member && text(ast, target.name).is_some_and(is_file);
                Some(value).filter(|_| is_it)
            }
            _ => None,
        };
        let Some(start) = value.and_then(|value| start(ast, value, DEEPEST)) else {
            continue;
        };
        if kept.iter().any(|pattern| may_keep(pattern, &start)) {
            continue;
        }
        let folder = start
            .rsplit_once('/')
            .map_or("assets", |(folder, _)| folder);
        let message = format!(
            "A published game takes only files along that a text names in full, and this path is put together. Write the \
             paths out, for example in a `match`, or say in `project.hor` which files go along, as in \
             `keep: [\"{folder}/**\"]`."
        );
        let span = ast.nodes[value.expect("it has a start")].span;
        findings.push(Finding {
            span,
            code: "W005",
            message,
            suggestion: None,
        });
    }
    findings
}

/// What is wrong with a text that `spawn` is given, if it isn't written there. One that comes from a field with
/// `@asset("prefab")` is a prefab. The scene that fills the field in names the file, and so it is published.
pub(super) fn no_prefab(ast: &Ast, value: NodeId, declared: &Declared) -> Option<(&'static str, String)> {
    let mut value = value;
    for _ in 0..DEEPEST {
        let node = &ast.nodes[value];
        let name = match node.kind {
            N::Name => text(ast, Some(node.span)),
            N::Member => text(ast, node.name),
            _ => None,
        };
        let Some(name) = name else { break };
        if declared.prefabs.contains(name) {
            return None;
        }
        let is_it = |id: &NodeId| crate::world::is_declared(ast.nodes[*id].kind) && text(ast, ast.nodes[*id].name) == Some(name);
        let mut all = (0..ast.nodes.len()).filter(is_it);
        // Of two with one name nobody knows here which is meant.
        let Some(only) = all.next().filter(|_| all.next().is_none()) else { break };
        if let Some(kind) = crate::world::asset_of(ast, only) {
            return Some(("T010", format!("'{name}' is a {kind}, and `spawn` takes a prefab.")));
        }
        if !matches!(ast.nodes[only].kind, N::Let | N::Const) {
            break;
        }
        let Some(&given) = ast.nodes[only].children.last() else { break };
        if let Some(path) = super::literal_text(ast, given)
            && !path.ends_with(".prefab.hor")
        {
            return Some(("T010", format!("'{path}' is no prefab, and `spawn` takes one, as in `spawn(prefabs.rock, …)`.")));
        }
        value = given;
    }
    let start = start(ast, value, DEEPEST).unwrap_or_default();
    let is_kept = declared.keep.iter().any(|pattern| may_keep(pattern, &start));
    let message = "Nobody knows which prefab this text names, so a published game may lack it. Put `@asset(\"prefab\")` in \
                   front of the field or parameter that it comes from, as in `@asset(\"prefab\") what: text`, or write \
                   `prefabs.rock`.";
    (!is_kept).then(|| ("W005", message.to_owned()))
}

/// Whether a function of this name puts texts together.
fn is_of_library(name: &str) -> bool {
    name.starts_with("core.text.") || name.starts_with("core.path.")
}

/// Whether a component of the engine has a field of this name that a script can give a file.
fn is_file(name: &str) -> bool {
    let is_it = |member: &Member| member.name == name && member.ty == "asset" && member.writable;
    [&D2, &D3].iter().any(|engine| {
        let components = engine.components.iter().map(|component| component.members);
        components.chain(engine.groups().map(|group| group.members)).flatten().any(is_it)
    })
}

/// Whether files that begin with `start` may be among those that `pattern` takes along.
fn may_keep(pattern: &str, start: &str) -> bool {
    let fixed = pattern
        .trim_start_matches("./")
        .split(['*', '?'])
        .next()
        .unwrap_or("");
    fixed.starts_with(start) || start.starts_with(fixed)
}

/// What a text that is put together begins with, or nothing if the script has all of it written out.
fn start(ast: &Ast, id: NodeId, depth: usize) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    let node = &ast.nodes[id];
    let c = &node.children;
    let of = |id: NodeId| start(ast, id, depth);
    let written = text(ast, Some(node.span)).unwrap_or("").trim();
    match node.kind {
        N::Interpolation => {
            let inside = written.trim_start_matches('$').trim_start_matches('"');
            let (start, _) = inside.split_once('{')?;
            Some(start.to_owned())
        }
        N::Binary => match text(ast, node.operator)?.trim() {
            "+" => super::literal_text(ast, c[0])
                .or_else(|| of(c[0]))
                .or(Some(String::new())),
            "??" => of(c[0]).or_else(|| of(c[1])),
            _ => None,
        },
        N::Call => {
            let name = text(ast, Some(ast.nodes[*c.first()?].span))?;
            if is_of_library(name) {
                return Some(String::new());
            }
            of(declared(ast, name, |kind| kind == N::Function)?)
        }
        N::Name => {
            let is_value = |kind| matches!(kind, N::Let | N::Var | N::Const);
            of(*ast.nodes[declared(ast, written, is_value)?]
                .children
                .last()?)
        }
        // The body comes last.
        N::Function => of(*c.last()?),
        // What it asks for comes first.
        N::Switch | N::If | N::Conditional => c.iter().skip(1).find_map(|&part| of(part)),
        N::Group | N::Tail | N::Block | N::Return | N::Arm => {
            c.iter().find_map(|&child| of(child))
        }
        _ => None,
    }
}

/// The declaration of this name, if the file has only one.
fn declared(ast: &Ast, name: &str, wanted: impl Fn(N) -> bool) -> Option<NodeId> {
    let is_it =
        |id: &NodeId| wanted(ast.nodes[*id].kind) && text(ast, ast.nodes[*id].name) == Some(name);
    let mut all = (0..ast.nodes.len()).filter(is_it);
    all.next().filter(|_| all.next().is_none())
}
