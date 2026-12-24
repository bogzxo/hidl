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
    )
}

pub(crate) fn is_type(kind: N) -> bool {
    matches!(
        kind,
        N::Class | N::Interface | N::Enum | N::Union | N::Shape | N::TypeParameter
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
            if let Some(prev) = scope.get(&name) {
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
                exported: exported && class.is_empty(),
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
    let mut e = site.error(
        "R003",
        format!(
            "Duplicate binding '{}'",
            prev.name.rsplit('.').next().unwrap_or_default()
        ),
    );
    e.related.push(prev.site);
    e
}

// ASCII identifiers. Limit the edit-distance band to two characters,
// including on malformed editor input with unusually long identifiers.
fn distance(a: &str, b: &str) -> usize {
    if a.len().abs_diff(b.len()) > 2 {
        return 3;
    }
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let first = i.saturating_sub(2);
        let mut diagonal = row[first];
        row[first] = if first == 0 { i + 1 } else { 3 };
        for j in first..(i + 3).min(b.len()) {
            let before = row[j + 1];
            row[j + 1] = (diagonal + usize::from(x != b.as_bytes()[j]))
                .min(row[j] + 1)
                .min(before + 1);
            diagonal = before;
        }
        if i + 4 < row.len() {
            row[i + 4] = 3;
        }
    }
    row[b.len()]
}

/// The one candidate `name` is probably a misspelling of. A short name has to
/// be closer than a long one, or any two letters would be a typo of the rest.
/// Of two equally close ones, that is the one of the same length: swapping
/// letters is likelier than leaving some out.
pub(crate) fn typo<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut near: Vec<_> = candidates
        .map(|candidate| {
            let longer = name.len().abs_diff(candidate.len());
            ((distance(name, candidate), longer), candidate)
        })
        .filter(|&((d, _), candidate)| d <= 2 && d * 2 <= name.len().min(candidate.len()))
        .collect();
    near.sort_unstable();
    near.dedup();
    match near[..] {
        [(_, only)] => Some(only.to_owned()),
        [(first, best), (second, _), ..] if first < second => Some(best.to_owned()),
        _ => None,
    }
}

/// The one candidate that has `name` as one of its words, as `order_in_layer` has `order`.
pub(crate) fn longer<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut found = candidates.filter(|candidate| candidate.split('_').any(|word| word == name));
    let only = found.next()?;
    found.next().is_none().then(|| only.to_owned())
}

pub(crate) fn unknown<'a>(
    site: Site,
    name: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Diagnostic {
    let mut err = site.error("R001", format!("Unknown name '{name}'"));
    let mut closest = std::collections::BTreeSet::new();
    let mut best = 3;
    for candidate in candidates {
        let d = distance(name, candidate);
        if d < best {
            closest.clear();
            best = d;
        }
        if d == best && d <= 2 {
            closest.insert(candidate);
        }
    }
    if closest.len() == 1 {
        err.suggestion = closest.first().map(|s| s.to_string());
    } else if !closest.is_empty() {
        err.message.push_str(&format!(
            ". Candidates: {}",
            closest.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    err
}

pub(crate) fn words<'a>(f: &'a File<'_>, span: Span) -> impl Iterator<Item = Span> + 'a {
    f.ast
        .tokens_in(span)
        .iter()
        .filter(|t| t.kind == TokenKind::Word)
        .map(|t| t.span)
}
