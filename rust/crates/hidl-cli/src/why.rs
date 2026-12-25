//! Why a test said no. The program is built once more with a function beside the test that does the same and gives the two
//! sides of the comparison that didn't hold, so a test that goes well costs nothing for it.
use hidl_compiler::File;
use hidl_runtime::Value;
use hidl_syntax::{NodeId, NodeKind as N, Span};

/// The parts of the last `&&` of a test, as they stand there.
pub(crate) struct Question {
    parts: Vec<Part>,
    /// What to write behind the file.
    pub added: String,
    /// The name of the function in there.
    pub name: String,
}

struct Part {
    span: Span,
    /// Of a comparison what stands left and right of the operator.
    sides: Option<[Span; 2]>,
}

const COMPARISONS: [&str; 6] = ["==", "!=", "<", "<=", ">", ">="];

/// How much to ask for. A side may have no type without the other, as a case of an enum, and then that doesn't compile.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asks {
    BothSides,
    /// Names are told as they are written.
    ButNames,
    OnlyWhich,
}

/// What to ask about the test that `function` declares. Nothing if it ends in another way than with a value.
pub(crate) fn question(file: &File<'_>, function: NodeId, asks: Asks) -> Option<Question> {
    let ast = &file.ast;
    let text = |span: Span| span.text(file.source);
    let name = text(ast.nodes[function].name?)?;
    let &body = ast.nodes[function].children.last()?;
    // What stands in front of the last value is done as before.
    let (before, last) = match ast.nodes[body].kind {
        N::Block => {
            let &last = ast.nodes[body].children.last()?;
            let start = text(ast.nodes[body].span)?.find('{')? + ast.nodes[body].span.start + 1;
            let before = Span { start, end: ast.nodes[last].span.start };
            let last = match ast.nodes[last].kind {
                N::Tail | N::Return => *ast.nodes[last].children.first()?,
                _ => return None,
            };
            (text(before)?, last)
        }
        _ => ("", body),
    };
    let (mut parts, mut todo) = (vec![], vec![last]);
    while let Some(id) = todo.pop() {
        let node = &ast.nodes[id];
        match (node.kind, &node.children[..]) {
            (N::Group, &[inside]) => todo.push(inside),
            (N::Binary, &[left, right]) if node.operator.and_then(text) == Some("&&") => todo.extend([right, left]),
            _ => parts.push(id),
        }
    }
    if let [only] = parts[..]
        && ast.nodes[only].kind == N::Literal
    {
        return None;
    }
    let mut asked = String::new();
    let mut found = vec![];
    for (index, &part) in parts.iter().enumerate() {
        let node = &ast.nodes[part];
        let operator = node.operator.and_then(text).filter(|operator| asks != Asks::OnlyWhich && COMPARISONS.contains(operator));
        let mut sides = None;
        match (node.kind, &node.children[..], operator) {
            (N::Binary | N::CompareChain, &[left, right], Some(operator)) => {
                // What stands in front, what is compared, its value and its text. A literal may get its type from the other
                // side, so it stays there.
                let side = |id: NodeId, name: &str| -> Option<[String; 4]> {
                    let written = text(ast.nodes[id].span)?;
                    Some(match ast.nodes[id].kind {
                        N::Literal => [String::new(), written.into(), written.into(), "null".into()],
                        N::Name if asks == Asks::ButNames => [String::new(), written.into(), "null".into(), "null".into()],
                        N::Name => [String::new(), written.into(), written.into(), format!("$\"{{{written}}}\"")],
                        _ => [format!("let {name} = {written}; "), name.into(), name.into(), format!("$\"{{{name}}}\"")],
                    })
                };
                let [first, a, a_value, a_text] = side(left, "left_side")?;
                let [second, b, b_value, b_text] = side(right, "right_side")?;
                let answer = format!("[{index}, {a_value}, {b_value}, {a_text}, {b_text}]");
                asked += &format!("{{ {first}{second}if !({a} {operator} {b}) {{ return {answer}; }} }}\n");
                sides = Some([ast.nodes[left].span, ast.nodes[right].span]);
            }
            _ => asked += &format!("if !({}) {{ return [{index}]; }}\n", text(node.span)?),
        }
        found.push(Part { span: node.span, sides });
    }
    let name = format!("why_{name}");
    let added = format!("\nfunc {name}(): dynamic {{ {before}\n{asked}null }}\n");
    Some(Question { parts: found, added, name })
}

impl Question {
    /// What the function said, for the one who reads it: the line of the part that didn't hold, and its two sides.
    pub(crate) fn answer(&self, file: &File<'_>, said: &[Value]) -> Option<String> {
        let &Value::Int(index) = said.first()? else { return None };
        let part = self.parts.get(usize::try_from(index).ok()?)?;
        let (line, _) = super::line_col(file.source, part.span.start);
        let written = in_one_line(part.span.text(file.source)?);
        let shown = |value: &Value, text: &Value, side: Span| match (value, text) {
            // With its quotes, so that a space at its end is seen.
            (Value::Text(value), _) => format!("{:?}", value.to_string()),
            (_, Value::Text(text)) => text.to_string(),
            _ => side.text(file.source).unwrap_or("").to_owned(),
        };
        Some(match (said, part.sides) {
            ([_, left, right, left_text, right_text], Some([left_side, right_side])) => {
                let (left, right) = (shown(left, left_text, left_side), shown(right, right_text, right_side));
                format!("line {line}, `{written}` isn't so\n  left:  {left}\n  right: {right}")
            }
            _ => format!("line {line}, `{written}` isn't so"),
        })
    }
}

fn in_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
