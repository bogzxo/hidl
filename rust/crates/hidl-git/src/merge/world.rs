use super::{MergeConflict, MergeOutcome};
use crate::diff::{canonical, same_value};
use hidl_syntax::{Ast, NodeId, NodeKind as N, ParseOptions, parse, spoken};
use std::collections::{BTreeMap, BTreeSet};

struct Item<'a> {
    key: String,
    text: &'a str,
    start: usize,
    comma: Option<usize>,
    block: Option<Block<'a>>,
}

struct Block<'a> {
    header: &'a str,
    insert: usize,
    braced: bool,
    children: BTreeMap<String, Item<'a>>,
}

fn item(ast: &Ast, id: NodeId, parent_start: usize) -> Option<Item<'_>> {
    let node = &ast.nodes[id];
    let source = ast.source();
    // With quotes or without, it is the same name.
    let name = node.name.and_then(|span| span.text(source)).map(spoken);
    let name = name.as_deref();
    let key = match (node.kind, name) {
        (N::Scene | N::Prefab, None) => String::new(),
        (N::Remove, Some(name)) => format!("remove {name}"),
        (N::Handler, Some(name)) => format!("on {name}"),
        (N::Property | N::Binding | N::Computed, Some(name)) => node
            .children
            .first()
            .map(|&id| &ast.nodes[id])
            .filter(|n| n.kind == N::Path)
            .and_then(|n| n.span.text(source))
            .map_or_else(|| name.to_owned(), canonical),
        (_, Some(name)) => name.to_owned(),
        _ => return None,
    };
    let text = node.span.text(source)?;
    let start = node.span.start;
    let comma = ast
        .tokens
        .get(
            ast.tokens
                .partition_point(|token| token.span.start < node.span.end),
        )
        .filter(|token| token.span.text(source) == Some(","))
        .map(|token| token.span.end - parent_start);
    let block = if matches!(
        node.kind,
        N::Scene | N::Prefab | N::Entity | N::Construction
    ) {
        let body = node
            .children
            .last()
            .map(|id| &ast.nodes[*id])
            .filter(|n| n.kind == N::Body);
        let braced = body.is_some();
        let children = body.map_or(node.children.as_slice(), |n| &n.children);
        let header_end = body.map_or_else(
            || {
                children
                    .first()
                    .map_or(node.span.end, |&id| ast.nodes[id].span.start)
            },
            |body| body.span.start + 1,
        );
        let mut keyed = BTreeMap::new();
        for &child in children {
            let item = item(ast, child, start)?;
            if keyed.insert(item.key.clone(), item).is_some() {
                return None;
            }
        }
        Some(Block {
            header: &source[start..header_end],
            insert: if braced { text.len() - 1 } else { text.len() },
            braced,
            children: keyed,
        })
    } else {
        None
    };
    Some(Item {
        key,
        text,
        start: start - parent_start,
        comma,
        block,
    })
}

fn document(ast: &Ast) -> Option<Item<'_>> {
    let &id = ast.nodes[ast.root].children.last()?;
    matches!(ast.nodes[id].kind, N::Scene | N::Prefab)
        .then(|| item(ast, id, 0))
        .flatten()
}

pub(super) fn merge(base: &str, ours: &str, theirs: &str) -> Option<MergeOutcome> {
    let sources = [base, ours, theirs].map(|source| parse(source, ParseOptions::default()));
    let world = |ast: &Ast| {
        ast.nodes[ast.root]
            .children
            .last()
            .is_some_and(|&id| matches!(ast.nodes[id].kind, N::Scene | N::Prefab))
    };
    if !sources.iter().any(|parsed| world(&parsed.ast)) {
        return None;
    }
    let [original, our, their] = sources.each_ref().map(|parsed| {
        parsed
            .errors
            .is_empty()
            .then(|| document(&parsed.ast))
            .flatten()
    });
    let (Some(original), Some(our), Some(their)) = (original, our, their) else {
        if same_value(ours, base) {
            return Some(MergeOutcome {
                merged: theirs.into(),
                conflicts: vec![],
            });
        }
        let conflicts = if same_value(ours, theirs) || same_value(theirs, base) {
            vec![]
        } else {
            vec![MergeConflict {
                path: "world document".into(),
                base: Some(base.into()),
                ours: Some(ours.into()),
                theirs: Some(theirs.into()),
            }]
        };
        return Some(MergeOutcome {
            merged: ours.into(),
            conflicts,
        });
    };
    let mut conflicts = Vec::new();
    let text = merge_item(
        Some(&original),
        Some(&our),
        Some(&their),
        &our.key,
        &mut conflicts,
    )?;
    let mut merged = ours.to_owned();
    merged.replace_range(our.start..our.start + our.text.len(), &text);
    Some(MergeOutcome { merged, conflicts })
}

fn merge_item(
    base: Option<&Item<'_>>,
    ours: Option<&Item<'_>>,
    theirs: Option<&Item<'_>>,
    path: &str,
    conflicts: &mut Vec<MergeConflict>,
) -> Option<String> {
    let b = base.map(|item| item.text);
    let o = ours.map(|item| item.text);
    let t = theirs.map(|item| item.text);
    let same = |lhs, rhs| match (lhs, rhs) {
        (Some(l), Some(r)) => same_value(l, r),
        (None, None) => true,
        _ => false,
    };
    if same(o, t) || same(t, b) {
        return o.map(str::to_owned);
    }
    if let (Some(base), Some(ours), Some(theirs)) = (base, ours, theirs)
        && let (Some(b), Some(o), Some(t)) = (&base.block, &ours.block, &theirs.block)
        && b.braced == o.braced
        && o.braced == t.braced
        && (same_value(o.header, t.header)
            || same_value(o.header, b.header)
            || same_value(t.header, b.header))
    {
        let mut edits = Vec::new();
        if same_value(o.header, b.header) && !same_value(o.header, t.header) {
            edits.push((0, o.header.len(), t.header.to_owned()));
        }
        let keys: BTreeSet<_> = b
            .children
            .keys()
            .chain(o.children.keys())
            .chain(t.children.keys())
            .collect();
        let mut additions = Vec::new();
        let mut last = None;
        for key in keys {
            let own = o.children.get(key);
            let child_path = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let result = merge_item(
                b.children.get(key),
                own,
                t.children.get(key),
                &child_path,
                conflicts,
            );
            match (own, result) {
                (Some(old), Some(new)) => {
                    if last.is_none_or(|item: &Item<'_>| old.start > item.start) {
                        last = Some(old);
                    }
                    if old.text != new {
                        edits.push((old.start, old.start + old.text.len(), new));
                    }
                }
                (Some(old), None) => edits.push((
                    old.start,
                    old.comma.unwrap_or(old.start + old.text.len()),
                    String::new(),
                )),
                (None, Some(new)) => additions.push(new),
                (None, None) => {}
            }
        }
        if !additions.is_empty() {
            if o.braced
                && let Some(last) = last
                && last.comma.is_none()
            {
                let end = last.start + last.text.len();
                edits.push((end, end, ",".into()));
            }
            let separator = if o.braced { ",\n" } else { "\n" };
            // As the entries do that are there.
            let end = if o.braced && last.is_none_or(|last| last.comma.is_some()) {
                ","
            } else {
                ""
            };
            edits.push((
                o.insert,
                o.insert,
                format!("\n{}{end}\n", additions.join(separator)),
            ));
        }
        edits.sort_by_key(|&(start, end, _)| (start, end));
        let mut merged = ours.text.to_owned();
        for (start, end, replacement) in edits.into_iter().rev() {
            merged.replace_range(start..end, &replacement);
        }
        return Some(merged);
    }
    if same(o, b) {
        return t.map(str::to_owned);
    }
    conflicts.push(MergeConflict {
        path: path.to_owned(),
        base: b.map(str::to_owned),
        ours: o.map(str::to_owned),
        theirs: t.map(str::to_owned),
    });
    o.map(str::to_owned)
}
