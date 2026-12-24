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
/// The function with this name without `core.`, such as `math.sin`.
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
    if paths.is_empty() {
        return vec![];
    }
    let mut found = vec![];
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
        // `clamp`, `min` and the like need no module.
        if module == "math" && crate::walk::BUILTINS.contains(&name) {
            let message = format!("Write `{name}(…)`, without `math.`");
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
    found
}
