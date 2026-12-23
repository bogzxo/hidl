//! What people from other languages write and HIDL doesn't have yet. Each of these gets one message that says so,
//! and none of them is taken and then does nothing.
use crate::bases::{self, has_word, listed, text};
use crate::{Diagnostic, File, Site};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::collections::BTreeSet;

const NO_DEFAULT: &str = "Only a function with a name has default values. Give the value at each call.";
const INTERFACE_DEFAULT: &str = "An interface has no default values. Write them in the class.";
const OVERRIDE_DEFAULT: &str = "A function that replaces another one has the default values of that one. Leave this one out.";
const FUNCTION_DEFAULT: &str = "A default value can't have a function in it. Write the function by itself and give its name.";
const COMPONENT_FUNCTION: &str =
    "A component only holds values. Write the function in a behaviour, or one that takes the component.";
const STRUCT_WORD: &str = "Nothing builds on a struct, so its functions are written without this word.";
const STRUCT_BASE: &str = "A struct can't build on another type. Write the fields in it.";
const COMPUTED: &str = "Members that are computed aren't there yet. Write a function";
const STATIC: &str = "Members without an instance aren't there yet. Write it outside.";
const TRANSLATION: &str = "Texts in several languages aren't there yet. Write the text itself.";
const BINDING: &str = "`<=>` ties a part of a layout to a value. In a script, write `name: value`.";
const MEMBERSHIP: &str = "`in` only stands in a `for`. Asking whether something is in a list, a map, a text or a \
                          range isn't there yet.";

/// The errors of a file. The ones that only follow from them are taken out of `errors`.
pub(crate) fn check(files: &[File<'_>], file: usize, errors: &mut Vec<Diagnostic>) {
    let ast = &files[file].ast;
    // Layouts, scenes and prefabs have checks of their own.
    let is_script = |&c: &NodeId| match ast.nodes[c].kind {
        N::Scene | N::Prefab => false,
        N::Header => !text(ast, Some(ast.nodes[c].span)).starts_with("layout"),
        _ => true,
    };
    if !ast.nodes[ast.root].children.iter().all(is_script) {
        return;
    }
    let site = |span| Site { file, span };
    let mut found = vec![];
    let interfaces = ast.nodes.iter().filter(|node| node.kind == N::Interface);
    let in_interface: BTreeSet<NodeId> = interfaces.flat_map(|node| &node.children).copied().collect();
    // Names that would be there, and where.
    let mut names: Vec<(Span, BTreeSet<&str>)> = vec![];
    for (id, node) in ast.nodes.iter().enumerate() {
        let children = || node.children.iter().map(|&c| (c, &ast.nodes[c]));
        match node.kind {
            N::Function | N::Lambda | N::Event | N::Handler => {
                let mut last = None;
                for (_, param) in children().filter(|(_, c)| c.kind == N::Parameter) {
                    let mut parts = param.children.iter().copied();
                    let value = parts.find(|&c| !matches!(ast.nodes[c].kind, N::Type | N::Annotation));
                    let Some(value) = value else {
                        if let Some(last) = last {
                            let name = text(ast, param.name);
                            let message = format!("'{name}' has no default value, so it goes before '{last}'.");
                            found.push(site(param.name.unwrap_or(param.span)).error("T010", message));
                        }
                        continue;
                    };
                    last = Some(text(ast, param.name));
                    let message = if node.kind != N::Function {
                        NO_DEFAULT
                    } else if in_interface.contains(&id) {
                        INTERFACE_DEFAULT
                    } else if has_word(ast, node, "override") {
                        OVERRIDE_DEFAULT
                    } else if let Some(span) = function_in(ast, value) {
                        found.push(site(span).error("T010", FUNCTION_DEFAULT));
                        continue;
                    } else {
                        continue;
                    };
                    found.push(site(ast.nodes[value].span).error("T010", message));
                }
            }
            N::Shape => {
                for (_, child) in children() {
                    let (span, message) = match child.kind {
                        N::Function if text(ast, node.operator) == "component" => {
                            (child.name.unwrap_or(child.span), COMPONENT_FUNCTION)
                        }
                        N::Function if ["open", "abstract", "override"].iter().any(|word| has_word(ast, child, word)) => {
                            (child.name.unwrap_or(child.span), STRUCT_WORD)
                        }
                        N::Type => (child.span, STRUCT_BASE),
                        _ => continue,
                    };
                    found.push(site(span).error("T010", message));
                }
            }
            N::Location => found.push(site(node.span).error("T020", TRANSLATION)),
            N::Binding => found.push(site(node.span).error("T010", BINDING)),
            N::Switch => found.extend(uncovered(files, ast, node).map(|(span, text)| site(span).error("T006", text))),
            N::Binary if text(ast, node.operator) == "in" => {
                found.push(site(node.operator.unwrap()).error("T020", MEMBERSHIP));
            }
            N::Class => found.extend(bases::mistakes(files, (file, id))),
            N::Interface => found.extend(bases::interface_mistakes(files, (file, id))),
            N::Extend => {
                if let Some((_, target)) = children().find(|(_, c)| c.kind == N::Type)
                    && let Some(name) = plain(text(ast, Some(target.span)))
                    && classes(files, name).next().is_none()
                {
                    let instead = match named(files, name, |kind| kind == N::Shape).next() {
                        Some(_) => format!("{name} is a struct, so write its functions in it."),
                        None => format!("For {name}, write a function that takes it."),
                    };
                    let message = format!("`extend` adds functions to a class. {instead}");
                    found.push(site(target.span).error("T010", message));
                }
            }
            _ => {}
        }
        if matches!(node.kind, N::Shape | N::Class | N::Interface | N::Extend) {
            for (_, child) in children().filter(|(_, c)| has_word(ast, c, "static")) {
                found.push(site(child.name.unwrap_or(child.span)).error("T020", STATIC));
            }
        }
        if matches!(node.kind, N::Shape | N::Class | N::Interface | N::Extend) {
            for (_, child) in children().filter(|(_, c)| c.kind == N::Computed) {
                let name = text(ast, child.name);
                let message = format!("{COMPUTED}, `func {name}() => …`.");
                found.push(site(child.name.unwrap_or(child.span)).error("T020", message));
                names.push((node.span, BTreeSet::from([name])));
            }
        }
    }
    found.extend(crate::chosen::mistakes(ast).map(|wrong| site(wrong.span).error("C005", wrong.message)));
    errors.retain(|error| {
        let at = error.site.span;
        let named = |(span, names): &(Span, BTreeSet<&str>)| {
            span.start <= at.start && at.end <= span.end && names.contains(text(ast, Some(at)))
        };
        !(error.site.file == file && error.code == "R001" && names.iter().any(named))
    });
    for error in errors.iter_mut().filter(|error| error.site.file == file && error.code == "R001") {
        let name = text(ast, Some(error.site.span));
        if matches!(name, "target" | "profile" | "config") {
            error.message.push_str(&format!(". `{name}` is only known in `@if(…)`"));
            error.suggestion = None;
        }
    }
    errors.extend(found);
}

/// The first function that is written inside of a value.
fn function_in(ast: &Ast, value: NodeId) -> Option<Span> {
    let mut open = vec![value];
    while let Some(id) = open.pop() {
        let node = &ast.nodes[id];
        if node.kind == N::Lambda {
            return Some(node.span);
        }
        open.extend(node.children.iter().rev());
    }
    None
}

/// The name in `Fighter.Hero<int>`.
fn plain(ty: &str) -> Option<&str> {
    ty.split('<').next()?.rsplit('.').next().map(str::trim)
}

type Place = (usize, NodeId);

/// All classes and interfaces with this name, the parts of a partial one among them.
fn classes<'a>(files: &'a [File<'_>], name: &'a str) -> impl Iterator<Item = Place> + 'a {
    named(files, name, |kind| matches!(kind, N::Class | N::Interface))
}
fn named<'a>(files: &'a [File<'_>], name: &'a str, of: fn(N) -> bool) -> impl Iterator<Item = Place> + 'a {
    files.iter().enumerate().flat_map(move |(file, f)| {
        let nodes = f.ast.nodes.iter().enumerate();
        nodes
            .filter(move |(_, n)| of(n.kind) && text(&f.ast, n.name) == name)
            .map(move |(id, _)| (file, id))
    })
}

/// What a `match` over the cases of an enum or a union leaves out, or the arm it never gets to.
fn uncovered(files: &[File<'_>], ast: &Ast, node: &hidl_syntax::Node) -> Option<(Span, String)> {
    let mut covered = BTreeSet::new();
    let mut named = BTreeSet::new();
    let arms: Vec<_> = node.children.iter().map(|&c| &ast.nodes[c]).filter(|n| n.kind == N::Arm).collect();
    for (at, arm) in arms.iter().enumerate() {
        let pattern = text(ast, Some(ast.nodes[arm.children[0]].span));
        let guarded = arm.children.len() > 2;
        if pattern == "_" && !guarded {
            let next = arms.get(at + 1)?;
            return Some((next.span, "The arm above takes everything, so this one is never reached.".into()));
        }
        let case = pattern.split('(').next()?.rsplit('.').next()?.trim();
        named.insert(case);
        if !guarded {
            covered.insert(case);
        }
    }
    let mut least: Option<BTreeSet<&str>> = None;
    for file in files {
        let kinds = file.ast.nodes.iter().filter(|n| matches!(n.kind, N::Enum | N::Union));
        for kind in kinds {
            let cases = kind.children.iter().map(|&c| &file.ast.nodes[c]).filter(|n| n.kind == N::Variant);
            let cases: BTreeSet<_> = cases.map(|case| text(&file.ast, case.name)).collect();
            if named.is_empty() || !named.is_subset(&cases) {
                continue;
            }
            let missing: BTreeSet<_> = cases.difference(&covered).copied().collect();
            if least.as_ref().is_none_or(|least| missing.len() < least.len()) {
                least = Some(missing);
            }
        }
    }
    let missing = least.filter(|missing| !missing.is_empty())?;
    let word = Span { end: node.span.start + "match".len(), ..node.span };
    Some((word, format!("There is no arm for {}. Write one, or `_ => …` for all others.", listed(&missing))))
}
