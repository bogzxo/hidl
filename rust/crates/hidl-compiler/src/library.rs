//! What the standard library has. The library itself stands on top of the compiler, so its names stand here once more,
//! and a test of hidl-std keeps them the same.
use crate::{Access, Diagnostic, Reference, STD_MODULES, Site, names};
use hidl_syntax::{Ast, NodeKind as N};
use std::collections::{BTreeMap, BTreeSet};

/// All functions without `core.`, one in each line, with what they take and give.
pub const FUNCTIONS: &str = include_str!("library.txt");

fn names() -> impl Iterator<Item = &'static str> {
    FUNCTIONS.lines().filter_map(|line| Some(line.split_once('(')?.0))
}

/// What a function of the library takes and gives, in the words of the library.
pub(crate) struct Signature {
    /// Those that end with `?` may be left out.
    pub params: Vec<&'static str>,
    pub result: &'static str,
    /// It takes any number of further values.
    pub open: bool,
}
/// The function with this name without `core.`, such as `math.pow`.
pub(crate) fn signature(path: &str) -> Option<Signature> {
    let of = |line: &'static str| line.strip_prefix(path)?.strip_prefix('(');
    let (params, result) = FUNCTIONS.lines().find_map(of)?.rsplit_once(") ")?;
    let mut params: Vec<_> = params.split(", ").filter(|word| !word.is_empty()).collect();
    // Those with values that may be left out say how many there are.
    let more = params.last() == Some(&"..");
    if more {
        params.pop();
    }
    let open = more && !params.last().is_some_and(|word| word.ends_with('?'));
    Some(Signature { params, result, open })
}

/// The function of `core.text`, `core.list` or `core.map` that somebody looks for as a member `name` of such a value.
pub fn beside(module: &str, name: &str) -> Option<String> {
    let of = |path: &'static str| path.strip_prefix(module)?.strip_prefix('.');
    let own = names::typo(&name.replace("to_", "").replace("Case", ""), names().filter_map(of));
    let own = names::typo(name, names().filter_map(of)).or(own)?;
    (own != "length").then(|| format!("core.{module}.{own}"))
}

/// Calls into the library that nothing in it answers.
pub(crate) fn mistakes(ast: &Ast, file: usize, references: &[Reference]) -> Vec<Diagnostic> {
    // What a name or a path stands for, "" for `core` itself.
    let mut paths = BTreeMap::new();
    // Those of the file that was read last stand at the end.
    for reference in references.iter().rev().take_while(|r| r.site.file == file) {
        if let Access::Builtin(name) = reference.access {
            match name {
                "core" | "std" => paths.insert(reference.node, String::new()),
                _ if STD_MODULES.contains(&name) => paths.insert(reference.node, name.to_owned()),
                _ => None,
            };
        }
    }
    let mut found = vec![];
    // A type is no function either.
    let builtins = references.iter().rev().take_while(|r| r.site.file == file);
    let types = builtins.filter_map(|r| match r.access {
        Access::Builtin(name @ ("int" | "f32" | "f64" | "float" | "text" | "bool")) => Some((r.node, name)),
        _ => None,
    });
    let types: BTreeMap<_, _> = types.collect();
    for node in ast.nodes.iter().filter(|n| n.kind == N::Call && !types.is_empty()) {
        let Some(name) = node.children.first().and_then(|called| types.get(called)) else { continue };
        let message = match *name {
            "text" => "Write `$\"{value}\"`, which makes a text of any value".into(),
            "bool" => "Write a comparison, such as `value != 0`".into(),
            "int" => format!("Write `value as int`, or `core.text.int(value)` for {IN_TEXT}"),
            _ => format!("Write `value as {name}`, or `core.text.float(value)` for {IN_TEXT}"),
        };
        found.push(Site { file, span: node.span }.error("R001", message));
    }
    if paths.is_empty() {
        return found;
    }
    // The parts of a path come before the path.
    for (id, node) in ast.nodes.iter().enumerate().filter(|(_, n)| n.kind == N::Member) {
        let of = node.children.first().and_then(|of| paths.get(of));
        let (Some(of), Some(at)) = (of, node.name) else { continue };
        let Some(name) = at.text(ast.source()) else { continue };
        let of = if of.is_empty() { String::new() } else { format!("{of}.") };
        let below: BTreeSet<_> = names()
            .filter_map(|line| line.strip_prefix(&of))
            .map(|rest| rest.split('.').next().unwrap_or(rest))
            .collect();
        let path = format!("{of}{name}");
        if below.contains(name) {
            if !names().any(|line| line == path) {
                paths.insert(id, path);
            }
            continue;
        }
        let module = of.trim_end_matches('.');
        let message = if module.is_empty() {
            format!("The library has no '{name}'")
        } else {
            format!("`{module}` has no function '{name}'")
        };
        if module == "math" && matches!(name, "random" | "pick") {
            let message = if name == "pick" { "Write `random.pick(items)`" } else { RANDOM };
            found.push(Site { file, span: node.span }.error("R001", message));
            continue;
        }
        // `clamp`, `min` and the like need no module.
        if module == "math" && crate::walk::BUILTINS.contains(&&*name.to_ascii_lowercase()) {
            let message = match name.to_ascii_lowercase().as_str() {
                "pi" => "Write `pi`, without `math.`".into(),
                name => format!("Write `{name}(…)`, without `math.`"),
            };
            found.push(Site { file, span: node.span }.error("P007", message));
            continue;
        }
        if name == "contains" && matches!(module, "text" | "list" | "map") {
            let message = "`in` asks that, as in `2 in numbers`";
            found.push(Site { file, span: node.span }.error("P007", message));
            continue;
        }
        let mut error = Site { file, span: at }.error("R001", message);
        error.suggestion = names::typo(name, below.iter().copied()).or_else(|| names::longer(name, below.into_iter()));
        found.push(error);
    }
    // A module is no function.
    for node in ast.nodes.iter().filter(|n| n.kind == N::Call) {
        let Some(&called) = node.children.first() else { continue };
        let Some(path) = paths.get(&called).filter(|path| !names().any(|line| line == *path)) else { continue };
        let message = match path.as_str() {
            "random" => RANDOM.into(),
            "log" => "'log' is no function. Write `math.log(x)` for a logarithm, or `log.info(text)` for a message".into(),
            _ => match names().find(|line| line.strip_prefix(path.as_str()).is_some_and(|rest| rest.starts_with('.'))) {
                Some(one) => format!("'{path}' is no function. It has some, such as `{path}{}`", &one[path.len()..]),
                None => continue,
            },
        };
        found.push(Site { file, span: ast.nodes[called].span }.error("R001", message));
    }
    found
}

const IN_TEXT: &str = "a number that stands in a text";
const RANDOM: &str = "Write `random.int(1, 6)` for a whole number, or `random.float(0, 1)` for any between";
