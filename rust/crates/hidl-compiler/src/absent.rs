//! What people from other languages write and HIDL doesn't have yet. Each of these gets one message that says so,
//! and none of them is taken and then does nothing.
use crate::{Diagnostic, File, Site};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::collections::BTreeSet;

const DEFAULT: &str = "Default values for the parameters of a function aren't there yet. Give the value at each call.";
const STRUCT_METHOD: &str =
    "Methods on a struct aren't there yet. Write a function that takes the struct, or make it a class.";
const STRUCT_BASE: &str = "A struct can't build on another type. Write the fields in it.";
const COMPUTED: &str = "Members that are computed aren't there yet. Write a function";
const STATIC: &str = "Members without an instance aren't there yet. Write it outside of the class.";
const MACRO: &str = "Macros and generators aren't there yet. `comptime` works out a value before the program runs.";
const MIGRATION: &str = "Bringing old data up to date with `migrate` isn't there yet.";
const TRANSLATION: &str = "Texts in several languages aren't there yet. Write the text itself.";
const PANEL: &str = "A script for a layout isn't there yet. A layout reads the scene by itself.";
const BINDING: &str = "`<=>` ties a part of a layout to a value. In a script, write `name: value`.";
const CURVE: &str = "Curves and gradients as values aren't there yet. Work it out in a function.";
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
    // Names that would be there, and where.
    let mut names: Vec<(Span, BTreeSet<&str>)> = vec![];
    for (id, node) in ast.nodes.iter().enumerate() {
        let children = || node.children.iter().map(|&c| (c, &ast.nodes[c]));
        match node.kind {
            N::Function | N::Lambda | N::Event => {
                for (_, param) in children().filter(|(_, c)| c.kind == N::Parameter) {
                    let mut parts = param.children.iter().map(|&c| &ast.nodes[c]);
                    if let Some(value) = parts.find(|c| !matches!(c.kind, N::Type | N::Annotation)) {
                        found.push(site(value.span).error("T020", DEFAULT));
                    }
                }
            }
            N::Shape => {
                for (_, child) in children() {
                    let (span, text) = match child.kind {
                        N::Function => (child.name.unwrap_or(child.span), STRUCT_METHOD),
                        N::Type => (child.span, STRUCT_BASE),
                        _ => continue,
                    };
                    found.push(site(span).error("T020", text));
                }
            }
            N::Macro | N::Generator | N::Generate | N::MacroCall => found.push(site(node.span).error("T020", MACRO)),
            N::Migration => found.push(site(node.span).error("T020", MIGRATION)),
            N::Location => found.push(site(node.span).error("T020", TRANSLATION)),
            N::Panel => found.push(site(node.name.unwrap_or(node.span)).error("T020", PANEL)),
            N::Binding => found.push(site(node.span).error("T010", BINDING)),
            N::Curve => found.push(site(node.span).error("T020", CURVE)),
            // `gradient(0x1a1030 at 0%, …)`
            N::Argument if node.children.len() > 1 => found.push(site(node.span).error("T020", CURVE)),
            N::Switch => found.extend(uncovered(files, ast, node).map(|(span, text)| site(span).error("T006", text))),
            N::Binary if text(ast, node.operator) == "in" => {
                found.push(site(node.operator.unwrap()).error("T020", MEMBERSHIP));
            }
            N::Class => names.extend(inherited(files, (file, id), &mut found).map(|names| (node.span, names))),
            N::Extend => {
                if let Some((_, target)) = children().find(|(_, c)| c.kind == N::Type)
                    && let Some(name) = plain(text(ast, Some(target.span)))
                    && classes(files, name).next().is_none()
                {
                    let message = format!("`extend` adds functions to a class. For {name}, write a function that takes it.");
                    found.push(site(target.span).error("T010", message));
                }
            }
            _ => {}
        }
        if matches!(node.kind, N::Class | N::Interface | N::Extend) {
            for (_, child) in children().filter(|(_, c)| has_word(ast, c, "static")) {
                found.push(site(child.name.unwrap_or(child.span)).error("T020", STATIC));
            }
        }
        if matches!(node.kind, N::Shape | N::Class | N::Interface | N::Extend) {
            for (_, child) in children().filter(|(_, c)| c.kind == N::Computed) {
                let name = text(ast, child.name);
                let instead = match node.kind {
                    N::Shape => " that takes the struct.".to_owned(),
                    _ => format!(", `func {name}() => …`."),
                };
                found.push(site(child.name.unwrap_or(child.span)).error("T020", format!("{COMPUTED}{instead}")));
                names.push((node.span, BTreeSet::from([name])));
            }
        }
    }
    errors.retain(|error| {
        let at = error.site.span;
        let named = |(span, names): &(Span, BTreeSet<&str>)| {
            span.start <= at.start && at.end <= span.end && names.contains(text(ast, Some(at)))
        };
        !(error.site.file == file && error.code == "R001" && names.iter().any(named))
    });
    errors.extend(found);
}

fn text(ast: &Ast, span: Option<Span>) -> &str {
    span.and_then(|span| span.text(ast.source())).unwrap_or("").trim()
}

/// The name in `Fighter.Hero<int>`.
fn plain(ty: &str) -> Option<&str> {
    ty.split('<').next()?.rsplit('.').next().map(str::trim)
}

type Place = (usize, NodeId);

/// All classes and interfaces with this name, the parts of a partial one among them.
fn classes<'a>(files: &'a [File<'_>], name: &'a str) -> impl Iterator<Item = Place> + 'a {
    files.iter().enumerate().flat_map(move |(file, f)| {
        let nodes = f.ast.nodes.iter().enumerate();
        nodes
            .filter(move |(_, n)| matches!(n.kind, N::Class | N::Interface) && text(&f.ast, n.name) == name)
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

/// Whether `word` stands before the declaration of a member.
pub(crate) fn has_word(ast: &Ast, member: &hidl_syntax::Node, word: &str) -> bool {
    let head = Span { end: member.name.map_or(member.span.start, |name| name.start), ..member.span };
    ast.tokens_in(head).iter().any(|token| token.span.text(ast.source()) == Some(word))
}

fn listed(names: &BTreeSet<&str>) -> String {
    let quoted: Vec<_> = names.iter().map(|name| format!("'{name}'")).collect();
    match &quoted[..] {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => quoted.concat(),
    }
}

/// What a class would take over from the classes and interfaces it builds on, with a message for each of them.
fn inherited<'a>(files: &'a [File<'_>], class: Place, found: &mut Vec<Diagnostic>) -> Option<BTreeSet<&'a str>> {
    let ast = &files[class.0].ast;
    let node = &ast.nodes[class.1];
    let name = text(ast, node.name);
    let mut own = BTreeSet::new();
    for (file, id) in classes(files, name) {
        let ast = &files[file].ast;
        own.extend(ast.nodes[id].children.iter().map(|&c| text(ast, ast.nodes[c].name)));
    }
    let is_abstract = has_word(ast, node, "abstract");
    let mut all = BTreeSet::new();
    for &child in &node.children {
        let base = &ast.nodes[child];
        let Some(base_name) = plain(text(ast, Some(base.span))).filter(|_| base.kind == N::Type) else { continue };
        let mut missing = BTreeSet::new();
        // Functions without a body.
        let mut wanted = BTreeSet::new();
        let mut seen = BTreeSet::from([name]);
        let mut todo = vec![base_name];
        while let Some(base) = todo.pop() {
            if !seen.insert(base) {
                continue;
            }
            for (file, id) in classes(files, base) {
                let ast = &files[file].ast;
                for &member in &ast.nodes[id].children {
                    match ast.nodes[member].kind {
                        N::Type => todo.extend(plain(text(ast, Some(ast.nodes[member].span)))),
                        N::Field | N::Let | N::Var | N::Const | N::Event | N::Computed => {}
                        N::Function if has_body(ast, member) => {}
                        N::Function => {
                            wanted.insert(text(ast, ast.nodes[member].name));
                            continue;
                        }
                        _ => continue,
                    }
                    missing.insert(text(ast, ast.nodes[member].name));
                }
            }
        }
        missing.retain(|member| !member.is_empty() && !own.contains(member));
        if !missing.is_empty() {
            let list = listed(&missing);
            let it = if missing.len() == 1 { "it" } else { "them" };
            let message = format!(
                "{name} doesn't get {list} from {base_name}. Taking over what a class builds on isn't there yet, \
                 so write {it} in {name} too."
            );
            found.push(Site { file: class.0, span: base.span }.error("T020", message));
        }
        wanted.retain(|member| !member.is_empty() && !own.contains(member) && !missing.contains(member));
        if !wanted.is_empty() && !is_abstract {
            let message = format!("{base_name} asks for {}, which {name} doesn't have.", listed(&wanted));
            found.push(Site { file: class.0, span: base.span }.error("T010", message));
        }
        all.append(&mut missing);
    }
    Some(all).filter(|all| !all.is_empty())
}

fn has_body(ast: &Ast, function: NodeId) -> bool {
    let mut parts = ast.nodes[function].children.iter().map(|&c| ast.nodes[c].kind);
    parts.any(|kind| !matches!(kind, N::Parameter | N::Type | N::TypeParameter | N::Annotation))
}
