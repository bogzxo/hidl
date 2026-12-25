//! What the standard library has. The library itself stands on top of the compiler, so its names stand here once more,
//! and a test of hidl-std keeps them the same.
use crate::mir::{Def, InstData, Module, Op, Term, Value};
use crate::{Access, Diagnostic, Reference, STD_MODULES, Site, names};
use hidl_syntax::{Ast, NodeKind as N};
use std::collections::{BTreeMap, BTreeSet};

/// All functions without `core.`, one in each line, with what they take and give.
pub const FUNCTIONS: &str = include_str!("library.txt");

/// The functions without a module that calculate with any numbers, and how many.
pub(crate) const MATH: [(&str, usize); 17] = [
    ("abs", 1),
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
    ("asin", 1),
    ("acos", 1),
    ("atan", 1),
    ("sqrt", 1),
    ("floor", 1),
    ("ceil", 1),
    ("round", 1),
    ("min", 2),
    ("max", 2),
    ("atan2", 2),
    ("clamp", 3),
    ("lerp", 3),
    ("move_toward", 3),
];

/// The names that stand in the braces of a call such as `csv.parse(source, { headers: false })`. The library refuses any
/// other, so the check does too. A test of hidl-std tries those that need nothing outside of the program.
pub const OPTIONS: [(&str, &[&str]); 7] = [
    ("csv.parse", &["headers", "delimiter", "trim"]),
    ("csv.stringify", &["headers", "delimiter", "trim"]),
    ("json.encode", &["pretty", "bytes", "tagged"]),
    ("process.run", &["cwd", "env", "stdin", "timeout_ms"]),
    ("http.request", &["method", "url", "headers", "body", "json", "timeout_ms", "follow_redirects"]),
    ("http.response", &["status", "headers", "content_type", "body", "bytes", "json"]),
    ("http.server_cors", &["methods", "headers", "expose_headers", "max_age", "credentials"]),
];

/// Functions and whole modules that reach out of the program, to its files, the network, the clock and so on. A game has
/// none of them, because the same input has to give the same game. A test of hidl-std keeps them the same as there.
pub const OUTSIDE: [&str; 30] = [
    "archive.list_tar",
    "archive.list_tar_gz",
    "archive.list_zip",
    "archive.read_zip_entry",
    "archive.read_zip_text",
    "archive.tar_dir",
    "archive.tar_gz_dir",
    "archive.untar",
    "archive.untar_gz",
    "archive.unzip",
    "archive.zip_dir",
    "crypto.random_bytes",
    "crypto.random_float",
    "crypto.random_int",
    "crypto.uuid_v4",
    "env",
    "ffi",
    "fs",
    "hor.load",
    "hor.save",
    "hor.try_load",
    "http",
    "json.read_file",
    "json.write_file",
    "net",
    "path.absolute",
    "process",
    "time",
    "ui",
    "ws",
];

/// Whether a function, named without `core.`, reaches out of the program.
pub fn is_outside(path: &str) -> bool {
    let module = path.split_once('.').map_or(path, |(module, _)| module);
    OUTSIDE.contains(&path) || OUTSIDE.contains(&module)
}

/// What somebody who looks for this in a game wants instead.
fn in_a_game(path: &str) -> &'static str {
    match path.split_once('.') {
        Some(("time", _)) => ". `await 2s` waits, and `on fixed_tick(dt)` counts time with `dt`",
        Some(("crypto", _)) => ". Use `random.int(1, 6)` or `random.float(0, 1)`",
        _ => "",
    }
}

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

/// What of the library a program can get at.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reached {
    /// Modules, and functions that belong to none, that are looked up in `core`.
    looked_up: BTreeSet<String>,
    /// Functions as `math.pow`, and modules that the program does more with than to look up a function.
    used: BTreeSet<String>,
}

impl Reached {
    /// `None` if the program does more with `core` than to look something up in it, and so could reach everything.
    pub fn of(module: &Module) -> Option<Self> {
        let mut found = Self::default();
        for f in module.functions.values() {
            let made = |value: Value| match f.values[value].def {
                Def::Inst(inst) => Some(&f.insts[inst]),
                Def::Param(..) => None,
            };
            let is_core = |value| made(value).is_some_and(|inst| inst.op == Op::Core);
            // The module or function that was looked up in `core`.
            let part = |value| match made(value) {
                Some(InstData { op: Op::Member(name), args, .. }) if is_core(args[0]) => Some(name.as_str()),
                _ => None,
            };
            for inst in f.insts.values() {
                for (place, &arg) in inst.args.iter().enumerate() {
                    let member = match &inst.op {
                        Op::Member(name) if place == 0 => Some(name),
                        _ => None,
                    };
                    match (is_core(arg), part(arg), member) {
                        (true, _, None) => return None,
                        (true, _, Some(name)) => {
                            found.looked_up.insert(name.to_string());
                        }
                        (_, Some(module), Some(name)) => {
                            found.used.insert(format!("{module}.{name}"));
                        }
                        (_, Some(module), None) => {
                            found.used.insert(module.to_owned());
                        }
                        _ => {}
                    }
                }
            }
            for end in f.blocks.values().filter_map(|block| block.end.as_ref()) {
                let edges = end.term.edges().iter().flat_map(|edge| edge.args.iter().copied());
                let own = match end.term {
                    Term::Branch(value, _) | Term::Return(Some(value)) => Some(value),
                    _ => None,
                };
                for value in edges.chain(own) {
                    if is_core(value) {
                        return None;
                    }
                    found.used.extend(part(value).map(str::to_owned));
                }
            }
        }
        Some(found)
    }

    /// Those of these functions, named without `core.`, that a program needs. It finds the same as with all of them,
    /// also where it looks for one that isn't there.
    pub fn choose<'a>(&self, all: &[&'a str]) -> BTreeSet<&'a str> {
        let module = |path: &'a str| path.split_once('.').map_or(path, |(module, _)| module);
        let is_used = |path: &str| self.used.contains(path);
        let mut chosen: BTreeSet<&str> =
            all.iter().copied().filter(|path| is_used(path) || is_used(module(path))).collect();
        let known: BTreeSet<&str> = chosen.iter().map(|path| module(path)).collect();
        let bare = |path: &&'a str| self.looked_up.contains(module(path)) && !known.contains(module(path));
        chosen.extend(all.iter().copied().filter(bare));
        chosen
    }
}

/// Calls into the library that nothing in it answers.
pub(crate) fn mistakes(ast: &Ast, file: usize, references: &[Reference], game: bool) -> Vec<Diagnostic> {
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
            } else if game && is_outside(&path) {
                let message = format!("A game has no `{path}`, only programs and tests have it{}", in_a_game(&path));
                found.push(Site { file, span: node.span }.error("R001", message));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Profile, compile};

    const ALL: [&str; 6] = ["list.sort", "math.pow", "print", "text.lower", "text.slice", "text.upper"];

    fn chosen(body: &str) -> Option<Vec<&'static str>> {
        let source = format!("func f(name: dynamic): dynamic {{ {body} }}");
        let program = compile(&[crate::Module { path: "a.hor", source: &source }], Profile::Dev);
        assert!(program.error().is_none(), "{body}: {:?}", program.error());
        Some(Reached::of(program.mir())?.choose(&ALL).into_iter().collect())
    }

    #[test]
    fn a_program_reaches_what_it_names() {
        assert_eq!(chosen("1"), Some(vec![]));
        assert_eq!(chosen("core.text.upper(name)"), Some(vec!["text.upper"]));
        assert_eq!(chosen("print(name); core.text.lower(name)"), Some(vec!["print", "text.lower"]));
        assert_eq!(chosen("core.value.typeof(core.text)"), Some(vec!["text.lower", "text.slice", "text.upper"]));
        assert_eq!(chosen("core.value.typeof(core)"), None);
        // To look for one that isn't there fails as it does beside all the others.
        let typo = Reached { looked_up: ["text".into()].into(), used: ["text.uper".into()].into() };
        assert_eq!(typo.choose(&ALL).into_iter().collect::<Vec<_>>(), ["text.lower", "text.slice", "text.upper"]);
    }
}
