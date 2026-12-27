//! SC1: Structural value diffs over parsed HIDL ASTs.
//!
//! Compares normalized declaration and property values rather than raw lines, so
//! pure reformatting or whitespace edits produce an empty diff.
use hidl_syntax::{Ast, NodeId, NodeKind as N, ParseOptions, parse};
use std::collections::{BTreeMap, BTreeSet};

/// Flattened map of canonical value path (e.g. `"jab.damage"`) -> normalized value text.
pub type ValueMap = BTreeMap<String, String>;

/// One structural change between two versions of a HIDL file (SC1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueChange {
    Added {
        path: String,
        value: String,
    },
    Removed {
        path: String,
        value: String,
    },
    Changed {
        path: String,
        old: String,
        new: String,
    },
    Renamed {
        from: String,
        to: String,
        value: String,
    },
    /// Code or structure that has no single value changed: a function whose signature stayed the
    /// same (`func Hero.fire`), or `source` when the change is outside every named declaration.
    BodyChanged {
        path: String,
    },
}

/// A declaration that runs or is computed rather than holding a value.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CodeEntry {
    /// Parameters and result type as shown to the user, `(r: float): float`.
    signature: String,
    /// Token form of everything in front of the body, annotations included.
    head: String,
    /// Token form of the body, empty for a declaration without one.
    body: String,
}

/// Flattened map of declaration path (e.g. `"func Hero.fire"`) -> its code.
type CodeMap = BTreeMap<String, CodeEntry>;

/// Extract canonical `path -> normalized value` entries from HIDL source.
pub fn extract_values(source: &str) -> ValueMap {
    let parsed = parse(source, ParseOptions::default());
    let mut out = ValueMap::new();
    let ast = &parsed.ast;
    walk_values(ast, &mut |key, span| {
        if let Some(raw) = span.text(ast.source()) {
            out.insert(key, normalize_value(raw));
        }
    });
    out
}

/// Visit every leaf value of `ast` with its canonical path and the span of
/// its value expression: the same paths [`extract_values`] reports.
pub fn walk_values(ast: &Ast, f: &mut dyn FnMut(String, hidl_syntax::Span)) {
    for &child in &ast.nodes[ast.root].children {
        collect_node(ast, child, None, f);
    }
}

fn collect_node(
    ast: &Ast,
    id: NodeId,
    prefix: Option<&str>,
    out: &mut dyn FnMut(String, hidl_syntax::Span),
) {
    let src = ast.source();
    let n = &ast.nodes[id];
    match n.kind {
        N::Property | N::Field => {
            let Some(name) = n.name.and_then(|s| s.text(src)) else {
                return;
            };
            let name = n
                .children
                .iter()
                .find_map(|&c| {
                    let path = &ast.nodes[c];
                    (path.kind == N::Path)
                        .then(|| path.span.text(src))
                        .flatten()
                })
                .unwrap_or(name);
            let key = join_path(prefix, name);
            if let Some(&val_id) = n.children.last() {
                let val_node = &ast.nodes[val_id];
                if matches!(val_node.kind, N::Body | N::Object | N::Construction) {
                    for &sub in &val_node.children {
                        collect_node(ast, sub, Some(&key), out);
                    }
                    return;
                }
                if n.children.len() > 1 || n.kind == N::Property || !matches!(val_node.kind, N::Type | N::Limits) {
                    out(key, val_node.span);
                }
            }
        }
        N::Alias => {
            if let Some(name) = n.name.and_then(|s| s.text(src)) {
                out(join_path(prefix, name), n.span);
            }
        }
        N::Let | N::Var | N::Const => {
            let Some(name) = n.name.and_then(|s| s.text(src)) else {
                return;
            };
            let key = join_path(prefix, name);
            if let Some(&val_id) = n.children.last() {
                let val_node = &ast.nodes[val_id];
                if val_node.kind == N::Body {
                    for &sub in &val_node.children {
                        collect_node(ast, sub, Some(&key), out);
                    }
                    return;
                }
                if val_node.kind == N::Construction
                    && let Some(&body_id) = val_node.children.last()
                    && ast.nodes[body_id].kind == N::Body
                {
                    for &sub in &ast.nodes[body_id].children {
                        collect_node(ast, sub, Some(&key), out);
                    }
                    return;
                }
                out(key, val_node.span);
            }
        }
        N::Shape
        | N::Class
        | N::Enum
        | N::Style
        | N::Construction
        | N::Object
        | N::Body
        | N::Static
        | N::Scene
        | N::Prefab
        | N::Entity => {
            let next_prefix = n
                .name
                .and_then(|s| s.text(src))
                .map(|name| join_path(prefix, name));
            let active = next_prefix.as_deref().or(prefix);
            for &sub in &n.children {
                collect_node(ast, sub, active, out);
            }
        }
        N::Variant => {
            if let Some(name) = n.name {
                out(join_path(prefix, name.text(src).unwrap_or_default()), name);
            }
        }
        _ => {}
    }
}

fn join_path(prefix: Option<&str>, name: &str) -> String {
    match prefix {
        Some(p) if !p.is_empty() => format!("{p}.{name}"),
        _ => name.to_owned(),
    }
}

/// Normalize whitespace inside an expression string so pure reformatting compares equal.
/// Comments inside the value are dropped: `3 + // seven\n 4` is `3 + 4`.
pub fn normalize_value(raw: &str) -> String {
    let lexed = hidl_syntax::lex(raw, ParseOptions::default());
    if !lexed.errors.is_empty() {
        return raw.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let mut out = String::with_capacity(raw.len());
    let mut end = None;
    for t in &lexed.tokens {
        let Some(text) = t.span.text(raw) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        if end.is_some_and(|e| e < t.span.start) {
            out.push(' ');
        }
        out.push_str(text);
        end = Some(t.span.end);
    }
    out
}

/// Token form of a value for comparison: `a+b`, `a + b` and `a +\n b`
/// (or with comments between) are the same value.
pub fn canonical(raw: &str) -> String {
    let lexed = hidl_syntax::lex(raw, ParseOptions::default());
    if !lexed.errors.is_empty() {
        return normalize_value(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut word = false;
    for t in &lexed.tokens {
        let Some(text) = t.span.text(raw) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let w = text.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '"');
        if w && word {
            out.push(' ');
        }
        word = text.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '"');
        out.push_str(text);
    }
    out
}

/// Whether two extracted values are the same up to formatting.
pub fn same_value(a: &str, b: &str) -> bool {
    a == b || canonical(a) == canonical(b)
}

/// Compute the structural value diff between two HIDL source texts (SC1).
///
/// Pure formatting/whitespace changes produce an empty `Vec`, and only those do: a caller may
/// read an empty result as "nothing changed". When one key disappears and another appears with
/// the exact same normalized value in the same parent scope, it is reported as
/// [`ValueChange::Renamed`]. Functions and other code are compared by signature and body.
pub fn diff_sources(old_src: &str, new_src: &str) -> Vec<ValueChange> {
    let (old_values, old_code) = extract_declarations(old_src);
    let (new_values, new_code) = extract_declarations(new_src);
    let mut changes = diff_value_maps(&old_values, &new_values);
    diff_code_maps(&old_code, &new_code, &mut changes);
    if changes.is_empty() && !same_value(old_src, new_src) {
        changes.push(ValueChange::BodyChanged {
            path: "source".to_owned(),
        });
    }
    changes
}

/// The values of [`extract_values`] with those of `project` and layout blocks added, and the code
/// next to them. Merge and blame keep to [`walk_values`], whose paths they write back.
fn extract_declarations(source: &str) -> (ValueMap, CodeMap) {
    let parsed = parse(source, ParseOptions::default());
    let ast = &parsed.ast;
    let mut values = ValueMap::new();
    let mut code = CodeMap::new();
    {
        let mut value = |key, span: hidl_syntax::Span| {
            if let Some(raw) = span.text(ast.source()) {
                values.insert(key, normalize_value(raw));
            }
        };
        walk_values(ast, &mut value);
        for &child in &ast.nodes[ast.root].children {
            let prefix = match ast.nodes[child].kind {
                N::Project => "project",
                N::Layout => "layout",
                _ => continue,
            };
            for &sub in &ast.nodes[child].children {
                collect_node(ast, sub, Some(prefix), &mut value);
            }
        }
    }
    for &child in &ast.nodes[ast.root].children {
        collect_code(ast, child, None, &mut code);
    }
    (values, code)
}

/// Visit functions, lifecycle hooks, handlers, events and computed members. A function
/// is one entry: what is declared inside its body belongs to it.
fn collect_code(ast: &Ast, id: NodeId, prefix: Option<&str>, out: &mut CodeMap) {
    let src = ast.source();
    let node = &ast.nodes[id];
    let variable = ast.on_change(id).map(|name| ast.nodes[name].span);
    let named = node.name.or(variable);
    let name = named.and_then(|span| span.text(src));
    let word = match node.kind {
        // `on tick(dt)` in a behaviour is a function whose operator is the `on`.
        N::Function if variable.is_some() => "on change ",
        N::Function if node.operator.and_then(|s| s.text(src)) == Some("on") => "on ",
        N::Function => "func ",
        N::Handler => "on ",
        N::Event => "event ",
        N::Computed => "",
        N::Property
        | N::Field
        | N::Let
        | N::Var
        | N::Const
        | N::Class
        | N::Shape
        | N::Interface
        | N::Extend
        | N::Style
        | N::Scene
        | N::Prefab
        | N::Entity
        | N::Layout
        | N::Construction
        | N::Object
        | N::Static
        | N::Body => {
            // `extend Vec2` has no name of its own, its members are known by the type.
            let extended = (node.kind == N::Extend)
                .then(|| node.children.iter().find(|&&c| ast.nodes[c].kind == N::Type))
                .flatten()
                .and_then(|&c| ast.nodes[c].span.text(src));
            let inner = name.or(extended).map(|name| join_path(prefix, name));
            for &sub in &node.children {
                collect_code(ast, sub, inner.as_deref().or(prefix), out);
            }
            return;
        }
        _ => return,
    };
    let Some(name) = name else { return };
    let body = node.children.last().map(|&c| &ast.nodes[c]).filter(|n| {
        !matches!(
            n.kind,
            N::Parameter | N::Type | N::Limits | N::TypeParameter | N::Annotation
        )
    });
    let head_end = body.map_or(node.span.end, |b| b.span.start);
    let text = |from: usize, to: usize| src.get(from..to).unwrap_or_default();
    let name_end = named.map_or(node.span.start, |span| span.end);
    let entry = CodeEntry {
        signature: normalize_value(text(name_end, head_end))
            .trim_end_matches([' ', ';', '=', '>'])
            .to_owned(),
        head: canonical(text(node.span.start, head_end)),
        body: body
            .and_then(|b| b.span.text(src))
            .map(canonical)
            .unwrap_or_default(),
    };
    // Overloads share a name: number them in source order so that none hides another.
    let path = format!("{word}{}", join_path(prefix, name));
    let mut key = path.clone();
    let mut nth = 2;
    while out.contains_key(&key) {
        key = format!("{path}#{nth}");
        nth += 1;
    }
    out.insert(key, entry);
}

fn diff_code_maps(old: &CodeMap, new: &CodeMap, changes: &mut Vec<ValueChange>) {
    for (path, was) in old {
        let Some(now) = new.get(path) else { continue };
        if was.signature != now.signature && was.head != now.head {
            changes.push(ValueChange::Changed {
                path: path.clone(),
                old: was.signature.clone(),
                new: now.signature.clone(),
            });
        } else if was.head != now.head {
            // Only an annotation or a modifier in front of the name is different.
            changes.push(ValueChange::BodyChanged { path: path.clone() });
            continue;
        }
        if was.body != now.body {
            changes.push(ValueChange::BodyChanged { path: path.clone() });
        }
    }
    let mut added: Vec<(&String, &CodeEntry)> =
        new.iter().filter(|(k, _)| !old.contains_key(*k)).collect();
    for (from, was) in old.iter().filter(|(k, _)| !new.contains_key(*k)) {
        let renamed = added.iter().position(|(to, now)| {
            !was.body.is_empty()
                && now.body == was.body
                && now.signature == was.signature
                && parent_scope(to) == parent_scope(from)
        });
        changes.push(match renamed {
            Some(at) => ValueChange::Renamed {
                from: from.clone(),
                to: added.remove(at).0.clone(),
                value: was.signature.clone(),
            },
            None => ValueChange::Removed {
                path: from.clone(),
                value: was.signature.clone(),
            },
        });
    }
    changes.extend(added.into_iter().map(|(path, now)| ValueChange::Added {
        path: path.clone(),
        value: now.signature.clone(),
    }));
}

pub fn diff_value_maps(old: &ValueMap, new: &ValueMap) -> Vec<ValueChange> {
    let mut changes = Vec::new();
    let mut removed: Vec<(String, String)> = Vec::new();
    let mut added: Vec<(String, String)> = Vec::new();

    for (k, old_val) in old {
        match new.get(k) {
            Some(new_val) if same_value(new_val, old_val) => {}
            Some(new_val) => changes.push(ValueChange::Changed {
                path: k.clone(),
                old: old_val.clone(),
                new: new_val.clone(),
            }),
            None => removed.push((k.clone(), old_val.clone())),
        }
    }
    for (k, new_val) in new {
        if !old.contains_key(k) {
            added.push((k.clone(), new_val.clone()));
        }
    }

    // Detect renames: matching parent scope and identical normalized value.
    let mut matched_added = BTreeSet::new();
    for (old_path, old_val) in removed {
        let old_parent = parent_scope(&old_path);
        if let Some(pos) = added.iter().position(|(new_path, new_val)| {
            !matched_added.contains(new_path)
                && parent_scope(new_path) == old_parent
                && same_value(new_val, &old_val)
        }) {
            let (new_path, _) = &added[pos];
            matched_added.insert(new_path.clone());
            changes.push(ValueChange::Renamed {
                from: old_path,
                to: new_path.clone(),
                value: old_val,
            });
        } else {
            changes.push(ValueChange::Removed {
                path: old_path,
                value: old_val,
            });
        }
    }
    for (new_path, new_val) in added {
        if !matched_added.contains(&new_path) {
            changes.push(ValueChange::Added {
                path: new_path,
                value: new_val,
            });
        }
    }
    changes
}

fn parent_scope(path: &str) -> &str {
    path.rsplit_once('.').map(|(p, _)| p).unwrap_or("")
}
