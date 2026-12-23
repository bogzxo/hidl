//! Translate flat compositor scripts to nested component bodies where the
//! parent graph is explicit. Retain unknown host calls for manual review.
use super::*;
use hidl_syntax::{Ast, NodeId};
use std::collections::BTreeMap;

struct Component {
    leading: String,
    header: String,
    fields: String,
    children: Vec<usize>,
}

fn path(value: &str) -> bool {
    value.split('.').all(|s| {
        s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

fn prop(name: &str, value: &str) -> Option<String> {
    if let Some(key) = value.strip_prefix("\"@").and_then(|v| v.strip_suffix('"'))
        && path(key)
    {
        return Some(format!("${key}"));
    }
    let args = value.strip_prefix("vec(")?.strip_suffix(')')?;
    let lanes = args.split(',').map(str::trim).collect::<Vec<_>>();
    if !(2..=4).contains(&lanes.len()) || lanes.iter().any(|x| x.parse::<f32>().is_err()) {
        return None;
    }
    if matches!(
        name,
        "padding"
            | "margin"
            | "size"
            | "pos"
            | "pivot_offset"
            | "min_size"
            | "max_size"
            | "intro_offset"
    ) {
        return Some(format!("({args})"));
    }
    if (matches!(name, "color" | "colour" | "tint" | "outline") || name.ends_with("_color"))
        && lanes.len() >= 3
    {
        let mut hex = String::from("0x");
        for lane in lanes {
            let x = lane.parse::<f32>().ok()?;
            let byte = (x * 255.).round() as u8;
            if x != f32::from(byte) / 255. {
                return None;
            }
            hex.push_str(&format!("{byte:02x}"));
        }
        return Some(hex);
    }
    None
}

fn fields<'a>(ast: &Ast, body: NodeId, source: &'a str) -> Option<(Option<&'a str>, String)> {
    let node = &ast.nodes[body];
    let mut parent = None;
    let mut changes = Changes::new(node.span.text(source)?);
    let start = node.span.start;
    for &id in &node.children {
        let n = &ast.nodes[id];
        if n.kind != N::Property {
            return None;
        }
        let key = n.name?.text(source)?;
        let value = ast.nodes[*n.children.last()?].span;
        let raw = value.text(source)?;
        if key == "parent" {
            if !path(raw) || parent.replace(raw).is_some() {
                return None;
            }
            let after = &source[n.span.end..node.span.end];
            let end = if after.trim_start().starts_with(',') {
                n.span.end + after.find(',')? + 1
            } else {
                n.span.end
            };
            changes.replace(
                Span {
                    start: n.span.start - start,
                    end: end - start,
                },
                "",
            );
        } else if let Some(text) = prop(key, raw) {
            changes.replace(
                Span {
                    start: value.start - start,
                    end: value.end - start,
                },
                text,
            );
        }
    }
    let body = changes.apply(&mut vec![]);
    let inner = body.strip_prefix('{')?.strip_suffix('}')?.trim();
    let mut body = inner.to_owned();
    if let Some(t) = lex(inner, ParseOptions::default())
        .tokens
        .iter()
        .rev()
        .find(|t| t.kind != K::Eof)
        && t.span.text(inner) != Some(",")
    {
        body.insert(t.span.end, ',');
    }
    Some((parent, body))
}

fn emit(nodes: &[Component], i: usize, depth: usize, out: &mut String) -> Option<()> {
    if depth > 64 {
        return None;
    }
    let c = &nodes[i];
    let indent = "    ".repeat(depth);
    for line in c.leading.lines() {
        out.push_str(&format!("{indent}{}\n", line.trim_start()));
    }
    out.push_str(&format!("{indent}{} {{\n", c.header));
    for line in c.fields.lines() {
        out.push_str(&format!("{indent}    {}\n", line.trim_start()));
    }
    for &child in &c.children {
        emit(nodes, child, depth + 1, out)?;
        out.push_str(",\n");
    }
    out.push_str(&format!("{indent}}}"));
    Some(())
}

pub(super) fn convert(source: &str, notes: &mut Vec<Note>) -> Option<String> {
    let parsed = parse(source, ParseOptions::default());
    // The old forms are what is converted here.
    if parsed.errors.iter().any(|e| e.code != "P007") {
        return None;
    }
    let ast = &parsed.ast;
    let mut names = BTreeMap::<&str, usize>::new();
    let mut roots = vec![];
    let mut components = Vec::<Component>::new();
    let mut prelude = String::from("layout\n");
    let mut pos = 0;
    let mut review = BTreeSet::new();
    for &id in &ast.nodes[ast.root].children {
        let statement = &ast.nodes[id];
        if !matches!(statement.kind, N::Let | N::Statement) {
            return None;
        }
        let call = &ast.nodes[*statement.children.last()?];
        if call.kind != N::Call || call.children.len() != 2 {
            return None;
        }
        let kind = ast.nodes[call.children[0]]
            .span
            .text(source)?
            .strip_prefix("compositor.")?;
        if !path(kind) {
            return None;
        }
        let argument = &ast.nodes[call.children[1]];
        let obj = &ast.nodes[*argument.children.first()?];
        let leading = source[pos..statement.span.start].trim().to_owned();
        pos = statement.span.end;
        if matches!(kind, "design" | "hidden_layers") {
            prelude.push_str(&leading);
            prelude.push('\n');
            prelude.push_str(statement.span.text(source)?);
            prelude.push('\n');
            review.insert("Review compositor setup calls retained before the component tree");
            continue;
        }
        if obj.kind != N::Object {
            return None;
        }
        if kind == "include" {
            review.insert("Resolve included components against the target project's layout assets");
        }
        let (parent, fields) = fields(ast, *obj.children.last()?, source)?;
        let index = components.len();
        if let Some(parent) = parent {
            let p = *names.get(parent)?;
            components[p].children.push(index);
        } else {
            roots.push(index);
        }
        let mut header = kind.to_owned();
        if let Some(name) = statement.name {
            let name = name.text(source)?;
            if names.insert(name, index).is_some() {
                return None;
            }
            header.push(' ');
            header.push_str(name);
        }
        components.push(Component {
            leading,
            header,
            fields,
            children: vec![],
        });
    }
    if roots.is_empty() {
        return None;
    }
    if roots.len() > 1 {
        review.insert(
            "Multiple roots share a new anonymous panel. Verify stacking, anchors and paint order",
        );
        prelude.push_str("panel {\n");
        for i in roots {
            emit(&components, i, 1, &mut prelude)?;
            prelude.push_str(",\n");
        }
        prelude.push('}');
    } else {
        emit(&components, roots[0], 0, &mut prelude)?;
    }
    prelude.push_str(&source[pos..]);
    if !parse(&prelude, ParseOptions::default()).errors.is_empty() {
        return None;
    }
    notes.push(Note{line:0,kind:Kind::Change,message:format!("Nested {} compositor calls by parent. Converted layout tuples, exact byte colors and localization keys",components.len())});
    review
        .insert("Validate component shapes, host bindings, localization and tree traversal order");
    for message in review {
        notes.push(Note {
            line: 0,
            kind: Kind::Review,
            message: message.into(),
        });
    }
    Some(prelude)
}
