//! `@if(…)`: leaves a declaration or a statement out of the program, by the machine it is made for, by whether it
//! is made to look for mistakes, and by the options of its project. What a script draws for its author goes as well, see
//! [`drawings`]. No byte moves: what is left out becomes blank.
use crate::{
    build::{OS, PROCESSORS, Target},
    gameplay::drawings,
};
use hidl_syntax::{Ast, Node, NodeId, NodeKind as N, Span};

/// The value of an option or of a part of a condition.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}
impl Data {
    pub fn read(raw: &str) -> Option<Self> {
        match raw {
            "true" => Some(Self::Bool(true)),
            "false" => Some(Self::Bool(false)),
            _ if raw.starts_with('"') => crate::graph::decode(raw).map(Self::Text),
            _ if raw.contains(['.', 'e', 'E']) => raw
                .parse()
                .ok()
                .filter(|n: &f64| n.is_finite())
                .map(Self::Float),
            _ => raw.parse().ok().map(Self::Int),
        }
    }
    /// How a script writes it.
    pub fn literal(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Int(value) => value.to_string(),
            Self::Float(value) => format!("{value:?}"),
            Self::Text(value) => format!("{value:?}"),
        }
    }
    pub fn ty(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Text(_) => "text",
        }
    }
}

/// What is wrong with a condition, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    pub span: Span,
    pub message: String,
}
type Result<T> = std::result::Result<T, Wrong>;

/// `source` as it is for `target`, or nothing if it is the same for every one. A text with mistakes in its syntax
/// stays as it is, and whoever compiles it reports them.
pub fn choose(source: &str, target: &Target) -> std::result::Result<Option<String>, Vec<Wrong>> {
    let drawn = !target.debug && source.contains("debug.");
    if !source.contains('@') && !drawn {
        return Ok(None);
    }
    let Some(parsed) = crate::parsed::one(source) else {
        return Ok(None);
    };
    if !parsed.errors.is_empty() {
        return Ok(None);
    }
    let ast = &parsed.ast;
    let (mut out, mut wrong) = (source.as_bytes().to_vec(), vec![]);
    let mut blank = |span: Span| {
        for byte in &mut out[span.start..span.end] {
            if !matches!(byte, b'\n' | b'\r') {
                *byte = b' ';
            }
        }
    };
    let (mut changed, mut blocks) = (false, vec![]);
    for (guard, of) in guards(ast) {
        changed = true;
        match condition(ast, guard).and_then(|node| holds(ast, node, target)) {
            Ok(true) => blank(guard.span),
            Ok(false) => {
                blank(guard.span);
                blank(of);
                // In a list of fields the comma goes with it.
                let next = ast
                    .tokens
                    .partition_point(|token| token.span.start < of.end);
                if let Some(comma) = ast
                    .tokens
                    .get(next)
                    .filter(|token| token.span.text(source) == Some(","))
                {
                    blank(comma.span);
                }
            }
            Err(found) => wrong.push(found),
        }
    }
    let drawings = if drawn { drawings::left_out(ast) } else { vec![] };
    for (place, needs_block) in drawings {
        changed = true;
        blank(Span { start: place.start, end: place.end });
        // Behind an `if` something has to stand, unless that went as well.
        if needs_block {
            blocks.push(place.start);
        }
    }
    for at in blocks {
        out[at..at + 2].copy_from_slice(b"{}");
    }
    match wrong.is_empty() {
        true => {
            Ok(changed.then(|| String::from_utf8(out).expect("only whole tokens became blanks")))
        }
        false => Err(wrong),
    }
}

/// The conditions of a file that can't be answered for any project. `config` is not looked at.
pub(crate) fn mistakes(ast: &Ast) -> impl Iterator<Item = Wrong> {
    guards(ast).filter_map(|(guard, _)| {
        let found = condition(ast, guard).and_then(|node| kind(ast, node, None));
        match found {
            Ok(None | Some("bool")) => None,
            Ok(Some(_)) => Some(Wrong {
                span: guard.span,
                message: NOT_BOOL.into(),
            }),
            Err(wrong) => Some(wrong),
        }
    })
}

/// Whether a condition stands in front of the declaration `id`.
pub(crate) fn is_guarded(ast: &Ast, id: NodeId) -> bool {
    ast.nodes[id]
        .children
        .iter()
        .any(|&c| is_guard(ast, &ast.nodes[c]))
}

const NOT_BOOL: &str = "`@if` asks for a bool, as `@if(target.os == \"windows\")`.";

fn is_guard(ast: &Ast, node: &Node) -> bool {
    node.kind == N::Annotation && node.name.and_then(|name| name.text(ast.source())) == Some("if")
}

/// Every `@if(…)` and what it is about.
fn guards(ast: &Ast) -> impl Iterator<Item = (&Node, Span)> {
    ast.nodes.iter().flat_map(move |parent| {
        parent
            .children
            .iter()
            .enumerate()
            .filter_map(move |(at, &id)| {
                let node = &ast.nodes[id];
                if !is_guard(ast, node) {
                    return None;
                }
                let mut rest = parent.children[at..].iter().map(|&id| &ast.nodes[id]);
                // An annotation is a child of what it stands in front of, or stands beside it, as in front of a block.
                let first = parent
                    .children
                    .iter()
                    .take_while(|&&id| ast.nodes[id].kind == N::Annotation)
                    .next();
                let start = first.map_or(node.span.start, |&id| ast.nodes[id].span.start);
                let of = match start == parent.span.start
                    && !matches!(parent.kind, N::Block | N::File)
                {
                    true => parent.span,
                    false => rest.find(|node| node.kind != N::Annotation)?.span,
                };
                Some((node, of))
            })
    })
}

fn condition<'a>(ast: &'a Ast, guard: &'a Node) -> Result<&'a Node> {
    let mut parts = guard.children.iter().map(|&id| &ast.nodes[id]);
    let only = parts
        .next()
        .filter(|part| part.name.is_none() && parts.next().is_none());
    let node = only
        .and_then(|part| part.children.first())
        .map(|&id| &ast.nodes[id]);
    node.ok_or_else(|| Wrong {
        span: guard.span,
        message: NOT_BOOL.into(),
    })
}

fn holds(ast: &Ast, node: &Node, target: &Target) -> Result<bool> {
    kind(ast, node, Some(target))?;
    match value(ast, node, target)? {
        Data::Bool(value) => Ok(value),
        _ => Err(Wrong {
            span: node.span,
            message: NOT_BOOL.into(),
        }),
    }
}

fn operator<'a>(ast: &'a Ast, node: &Node) -> &'a str {
    node.operator
        .and_then(|span| span.text(ast.source()))
        .unwrap_or("")
}

fn spelling<'a>(ast: &'a Ast, node: &Node) -> &'a str {
    node.span.text(ast.source()).unwrap_or("").trim()
}

/// The type of a condition or a part of one, `None` if it depends on an option that isn't known.
fn kind(ast: &Ast, node: &Node, target: Option<&Target>) -> Result<Option<&'static str>> {
    let wrong = |message: String| {
        Err(Wrong {
            span: node.span,
            message,
        })
    };
    let part = |at: usize| &ast.nodes[node.children[at]];
    match node.kind {
        N::Group => kind(ast, part(0), target),
        N::Literal => match Data::read(spelling(ast, node)) {
            Some(value) => Ok(Some(value.ty())),
            None => wrong(NOT_BOOL.into()),
        },
        N::Member => match spelling(ast, node) {
            "target.os" | "target.arch" => Ok(Some("text")),
            "profile.debug" => Ok(Some("bool")),
            name => match (name.strip_prefix("config."), target) {
                (Some(_), None) => Ok(None),
                (Some(option), Some(target)) => match target.options.get(option) {
                    Some(value) => Ok(Some(value.ty())),
                    None => wrong(format!(
                        "project.hor has no option '{option}'. It lists them in `options: {{ {option}: false }}`."
                    )),
                },
                _ => wrong(UNKNOWN.into()),
            },
        },
        N::Unary if operator(ast, node) == "!" => match kind(ast, part(0), target)? {
            None | Some("bool") => Ok(Some("bool")),
            _ => wrong(NOT_BOOL.into()),
        },
        N::Binary => {
            let op = operator(ast, node);
            let sides = [kind(ast, part(0), target)?, kind(ast, part(1), target)?];
            match op {
                "&&" | "||" if sides.iter().all(|side| matches!(side, None | Some("bool"))) => {
                    Ok(Some("bool"))
                }
                "==" | "!=" => {
                    if let [Some(a), Some(b)] = sides
                        && a != b
                    {
                        return wrong(format!("One side is {a} and the other is {b}."));
                    }
                    for (name, value) in [(part(0), part(1)), (part(1), part(0))] {
                        let known = match spelling(ast, name) {
                            "target.os" => OS,
                            "target.arch" => PROCESSORS,
                            _ => continue,
                        };
                        if let Some(Data::Text(text)) = Data::read(spelling(ast, value))
                            && !known.contains(&text.as_str())
                        {
                            let known: Vec<_> =
                                known.iter().map(|name| format!("\"{name}\"")).collect();
                            let message =
                                format!("There is no \"{text}\". There is {}.", known.join(", "));
                            return Err(Wrong {
                                span: value.span,
                                message,
                            });
                        }
                    }
                    Ok(Some("bool"))
                }
                _ => wrong(UNKNOWN.into()),
            }
        }
        _ => wrong(UNKNOWN.into()),
    }
}

const UNKNOWN: &str = "`@if` knows `target.os`, `target.arch`, `profile.debug` and `config` with the options of \
                       project.hor. It compares them with `==` and `!=`, and has `!`, `&&` and `||`.";

fn value(ast: &Ast, node: &Node, target: &Target) -> Result<Data> {
    let part = |at: usize| value(ast, &ast.nodes[node.children[at]], target);
    let unknown = || Wrong {
        span: node.span,
        message: UNKNOWN.into(),
    };
    Ok(match node.kind {
        N::Group => part(0)?,
        N::Literal => Data::read(spelling(ast, node)).ok_or_else(unknown)?,
        N::Unary => Data::Bool(part(0)? != Data::Bool(true)),
        N::Binary => {
            let (a, b, yes) = (part(0)?, part(1)?, Data::Bool(true));
            Data::Bool(match operator(ast, node) {
                "&&" => a == yes && b == yes,
                "||" => a == yes || b == yes,
                "!=" => a != b,
                _ => a == b,
            })
        }
        _ => match spelling(ast, node) {
            "target.os" => Data::Text(target.os.clone()),
            "target.arch" => Data::Text(target.arch.clone()),
            "profile.debug" => Data::Bool(target.debug),
            name => name
                .strip_prefix("config.")
                .and_then(|option| target.options.get(option))
                .cloned()
                .ok_or_else(unknown)?,
        },
    })
}
