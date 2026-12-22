use super::*;
use hidl_syntax::{NodeKind as N, TokenKind as K};
use std::collections::BTreeSet;

pub(crate) fn canonical(base: &str, path: &str) -> Option<String> {
    if path.is_empty()
        || path.starts_with(['/', '\\'])
        || path.ends_with(['/', '\\'])
        || matches!(path.rsplit(['/', '\\']).next(), Some("." | ".."))
        || path.contains(['\0', ':'])
    {
        return None;
    }
    let mut parts: Vec<_> = base.split('/').collect();
    parts.pop();
    for segment in path.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(segment),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(crate) fn decode(raw: &str) -> Option<String> {
    let mut chars = raw.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut path = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            path.push(c);
            continue;
        }
        path.push(match chars.next()? {
            '\\' => '\\',
            '"' => '"',
            'r' => '\r',
            'n' => '\n',
            't' => '\t',
            '0' => '\0',
            'u' if chars.next()? == '{' => {
                let digits: String = chars.by_ref().take_while(|&c| c != '}').collect();
                char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
            }
            _ => return None,
        });
    }
    Some(path)
}

pub(crate) struct LinkedScope {
    pub names: Scope,
    pub invalid: BTreeSet<String>,
    pub package: Option<packages::Lookups>,
}

pub(crate) fn link(
    files: &[File<'_>],
    ids: &BTreeMap<String, usize>,
    globals: &[Scope],
    frames: &[Frame],
    errors: &mut Vec<Diagnostic>,
) -> (Vec<Import>, Vec<LinkedScope>) {
    let mut scopes = vec![];
    let mut imports = vec![];
    for (i, f) in files.iter().enumerate() {
        let ast = &f.ast;
        let mut scope = LinkedScope {
            package: None,
            names: globals[i].clone(),
            invalid: BTreeSet::new(),
        };
        let mut selected = BTreeMap::new();
        for node in ast.nodes[ast.root]
            .children
            .iter()
            .map(|&n| &ast.nodes[n])
            .filter(|n| n.kind == N::Import)
        {
            // Reserve failed import names to avoid derivative lookup errors
            // and accidental fallback to an unrelated builtin.
            for span in node.children.iter().filter_map(|&c| ast.nodes[c].name) {
                scope
                    .invalid
                    .insert(span.text(f.source).unwrap().to_owned());
            }
            let Some(t) = ast
                .tokens_in(node.span)
                .iter()
                .find(|t| t.kind == K::String)
            else {
                continue;
            };
            let site = Site {
                file: i,
                span: t.span,
            };
            let Some(path) = t
                .span
                .text(f.source)
                .and_then(decode)
                .and_then(|s| canonical(&f.path, &s))
            else {
                errors.push(site.error(
                    "R001",
                    "Invalid import path or path outside the script root",
                ));
                continue;
            };
            let Some(&target) = ids.get(&path) else {
                errors.push(site.error("R001", format!("Unknown module '{path}'")));
                continue;
            };
            let mut imp = Import {
                site,
                target,
                selections: vec![],
            };
            for span in node.children.iter().filter_map(|&c| ast.nodes[c].name) {
                let name = span.text(f.source).unwrap();
                let site = Site { file: i, span };
                let Some(&slot) = globals[target].get(name) else {
                    let public = frames[target]
                        .slots
                        .iter()
                        .filter(|b| b.exported)
                        .map(|b| b.name.as_str());
                    errors.push(names::unknown(site, name, public));
                    continue;
                };
                let binding = &frames[target].slots[slot.index];
                if !binding.exported {
                    let mut e = site.error("R002", format!("'{name}' is not public in {path}"));
                    e.related.push(binding.site);
                    errors.push(e);
                    continue;
                }
                if let Some(&prev) = selected.get(name) {
                    if !globals[i].contains_key(name) {
                        scope.names.remove(name);
                    }
                    let mut e = site.error(
                        "R001",
                        format!("Ambiguous import '{name}', qualify the reference"),
                    );
                    e.related.push(prev);
                    errors.push(e);
                    continue;
                }
                selected.insert(name, site);
                // File declarations take precedence over explicit imports.
                scope.names.entry(name.to_owned()).or_insert(slot);
                imp.selections.push((span, slot));
            }
            imports.push(imp);
        }
        scope.invalid.retain(|name| !scope.names.contains_key(name));
        scopes.push(scope);
    }
    (imports, scopes)
}

// Iterative Kosaraju followed by dependency-first Kahn ordering. This
// avoids host stack growth on long chains and makes ties path-stable.
pub(crate) fn order(n: usize, imports: &[Import]) -> Vec<Vec<usize>> {
    let mut edges = vec![vec![]; n];
    let mut reverse = vec![vec![]; n];
    for e in imports {
        edges[e.site.file].push(e.target);
        reverse[e.target].push(e.site.file);
    }
    let mut seen = vec![false; n];
    let mut post = vec![];
    for root in 0..n {
        let mut todo = vec![(root, false)];
        while let Some((v, exit)) = todo.pop() {
            if exit {
                post.push(v);
            } else if !std::mem::replace(&mut seen[v], true) {
                todo.push((v, true));
                todo.extend(edges[v].iter().map(|&w| (w, false)));
            }
        }
    }
    let mut groups = vec![];
    let mut component = vec![usize::MAX; n];
    for &root in post.iter().rev() {
        if component[root] != usize::MAX {
            continue;
        }
        let mut group = vec![];
        let mut todo = vec![root];
        while let Some(v) = todo.pop() {
            if component[v] != usize::MAX {
                continue;
            }
            component[v] = groups.len();
            group.push(v);
            todo.extend(&reverse[v]);
        }
        group.sort_unstable();
        groups.push(group);
    }
    let mut degree = vec![0; groups.len()];
    let mut dependents = vec![vec![]; groups.len()];
    for e in imports {
        let (user, dep) = (component[e.site.file], component[e.target]);
        if user != dep {
            degree[user] += 1;
            dependents[dep].push(user);
        }
    }
    let mut ready: BTreeSet<_> = groups
        .iter()
        .enumerate()
        .filter(|(i, _)| degree[*i] == 0)
        .map(|(i, g)| (g[0], i))
        .collect();
    let mut result = vec![];
    while let Some((_, i)) = ready.pop_first() {
        result.push(std::mem::take(&mut groups[i]));
        for &d in &dependents[i] {
            degree[d] -= 1;
            if degree[d] == 0 {
                ready.insert((groups[d][0], d));
            }
        }
    }
    result
}
