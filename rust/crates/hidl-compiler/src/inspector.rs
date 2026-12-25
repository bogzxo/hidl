//! `@group("Jump")` and `@when(jumps)`: how Hex shows the values of a behaviour or a component. A game takes no notice of
//! them.
use crate::{
    gameplay::{Finding, type_of},
    world::annotation,
};
use hidl_syntax::{Ast, Node, NodeId, NodeKind as N, Span, TokenKind};
use std::collections::BTreeMap;

const GROUP: &str = "`@group` takes the name of the group as a text, such as `@group(\"Jump\")`.";
const WHEN: &str = "`@when` asks for the other values, as in `@when(jumps)` or `@when(kind == ranged && !jumps)`. It compares \
                    them with `==` and `!=`, and has `!`, `&&` and `||`.";

fn text(ast: &Ast, span: Span) -> &str {
    span.text(ast.source()).unwrap_or("").trim()
}

fn operator<'a>(ast: &'a Ast, node: &Node) -> &'a str {
    node.operator.map_or("", |span| text(ast, span))
}

/// Whether something has a place of its own in the inspector.
fn is_value(kind: N) -> bool {
    matches!(kind, N::Parameter | N::Field | N::Let | N::Var | N::Const)
}

/// The only argument of an annotation.
fn argument(ast: &Ast, annotation: NodeId) -> Option<NodeId> {
    let &[argument] = &ast.nodes[annotation].children[..] else {
        return None;
    };
    let argument = &ast.nodes[argument];
    argument
        .children
        .first()
        .copied()
        .filter(|_| argument.name.is_none())
}

/// Says which of the two can't do anything where they stand. `enums` are the cases of the enums of the project, and those
/// of the file are known without it.
pub fn check(ast: &Ast, enums: &BTreeMap<String, Vec<String>>) -> Vec<Finding> {
    let mut findings = vec![];
    if !ast.source().contains("@group") && !ast.source().contains("@when") {
        return findings;
    }
    let mut finding = |span, message: String| {
        findings.push(Finding {
            span,
            code: "T010",
            message,
            suggestion: None,
        });
    };
    for owner in &ast.nodes {
        let shown = matches!(operator(ast, owner), "behaviour" | "component");
        for &value in owner
            .children
            .iter()
            .filter(|&&id| is_value(ast.nodes[id].kind))
        {
            // The variables of a behaviour are its own.
            let shown = shown
                && (operator(ast, owner) == "component" || ast.nodes[value].kind == N::Parameter);
            let of = |name| annotation(ast, value, name);
            for (name, id) in ["group", "when"]
                .into_iter()
                .filter_map(|name| Some((name, of(name)?)))
            {
                let span = ast.nodes[id].span;
                if !shown {
                    finding(
                        span,
                        format!(
                            "`@{name}` is for the parameters of a behaviour and the fields of a component, which Hex shows."
                        ),
                    );
                } else if name == "group" {
                    let title = argument(ast, id)
                        .map(|id| text(ast, ast.nodes[id].span))
                        .and_then(crate::graph::decode);
                    if title.is_none_or(|title| title.trim().is_empty()) {
                        finding(span, GROUP.into());
                    }
                } else {
                    let condition = Condition {
                        ast,
                        enums,
                        owner,
                        own: value,
                    };
                    let result = match argument(ast, id) {
                        Some(node) => condition.is_bool(node),
                        None => Err((span, WHEN.into())),
                    };
                    if let Err((span, message)) = result {
                        finding(span, message);
                    }
                }
            }
        }
    }
    findings
}

struct Condition<'a> {
    ast: &'a Ast,
    enums: &'a BTreeMap<String, Vec<String>>,
    owner: &'a Node,
    /// Whose condition it is.
    own: NodeId,
}

type Checked<T> = Result<T, (Span, String)>;

impl Condition<'_> {
    fn is_bool(&self, id: NodeId) -> Checked<()> {
        let node = &self.ast.nodes[id];
        let c = &node.children;
        match (node.kind, operator(self.ast, node)) {
            (N::Group, _) => self.is_bool(c[0]),
            (N::Unary, "!") => self.is_bool(c[0]),
            (N::Binary, "&&" | "||") => {
                self.is_bool(c[0])?;
                self.is_bool(c[1])
            }
            (N::Binary, "==" | "!=") => {
                let (name, ty) = self.value(c[0])?;
                self.fits(name, ty, c[1])
            }
            (N::Name, _) => match self.value(id)? {
                (_, "bool") => Ok(()),
                (name, ty) => Err((
                    node.span,
                    format!("'{name}' is {ty}. Compare it, as in `@when({name} == …)`."),
                )),
            },
            _ => Err((node.span, WHEN.into())),
        }
    }

    /// The name and the type of one of the other values.
    fn value(&self, id: NodeId) -> Checked<(&str, &str)> {
        let node = &self.ast.nodes[id];
        if node.kind != N::Name {
            return Err((node.span, WHEN.into()));
        }
        let name = text(self.ast, node.span);
        let values = self
            .owner
            .children
            .iter()
            .copied()
            .filter(|&id| is_value(self.ast.nodes[id].kind));
        let named = |id: NodeId| self.ast.nodes[id].name.map(|span| text(self.ast, span));
        let Some(value) = values.clone().find(|&id| named(id) == Some(name)) else {
            let others = values.filter(|&id| id != self.own).filter_map(named);
            let mut found = Finding::unknown(
                node.span,
                "T010",
                format!("There is no value '{name}' here."),
                name,
                others,
            );
            if let Some(near) = found.suggestion.take() {
                found.message.push_str(&format!(" Did you mean '{near}'?"));
            }
            return Err((node.span, found.message));
        };
        if value == self.own {
            return Err((
                node.span,
                format!("'{name}' would be hidden by its own value. Ask for another one."),
            ));
        }
        Ok((name, type_of(self.ast, value).unwrap_or("dynamic")))
    }

    /// Whether the value `name` of the type `ty` can ever be what `id` says.
    fn fits(&self, name: &str, ty: &str, id: NodeId) -> Checked<()> {
        let node = &self.ast.nodes[id];
        let written = text(self.ast, node.span);
        let wrong = |message: String| Err((node.span, message));
        let own = |enumeration: &&Node| {
            enumeration.kind == N::Enum
                && enumeration
                    .name
                    .is_some_and(|name| text(self.ast, name) == ty)
        };
        let of_file = self.ast.nodes.iter().find(own).map(|found| {
            let cases = found
                .children
                .iter()
                .map(|&case| &self.ast.nodes[case])
                .filter(|case| case.kind == N::Variant);
            cases
                .filter_map(|case| Some(text(self.ast, case.name?)))
                .collect::<Vec<_>>()
        });
        let of_project = || Some(self.enums.get(ty)?.iter().map(String::as_str).collect());
        if let Some(cases) = of_file.or_else(of_project) {
            return match node.kind == N::Name && cases.contains(&written) {
                true => Ok(()),
                false => wrong(format!("'{name}' is {ty}, which has {}.", cases.join(", "))),
            };
        }
        let given = self.kind(id);
        let example = match ty {
            "bool" => "`true`",
            "text" => "`\"a text\"`",
            "int" | "i64" => "`3`",
            "float" | "f32" | "f64" => "`0.5`",
            "angle" => "`90deg`",
            "duration" => "`0.5s`",
            "frames" => "`4fr`",
            _ => {
                return wrong(format!(
                    "'{name}' is {ty}, which `@when` can't compare. It knows numbers, texts, `bool` and enums."
                ));
            }
        };
        let fits = match ty {
            "i64" => given == "int",
            "float" | "f32" | "f64" => matches!(given, "int" | "float"),
            _ => given == ty,
        };
        match fits {
            true => Ok(()),
            false => wrong(format!("'{name}' is {ty}, and {written} is no value of it. Write one like {example}.")),
        }
    }

    /// The type of something that is written out, or nothing for anything else.
    fn kind(&self, id: NodeId) -> &'static str {
        let node = &self.ast.nodes[id];
        let first = self.ast.tokens_in(node.span).first().map(|token| token.kind);
        match (node.kind, first) {
            (N::Unary, _) if operator(self.ast, node) == "-" => match self.kind(node.children[0]) {
                "text" | "bool" => "",
                number => number,
            },
            (N::Literal, Some(TokenKind::String)) => "text",
            (N::Literal, Some(TokenKind::Decimal | TokenKind::Hex)) => "int",
            (N::Literal, Some(TokenKind::Real)) => "float",
            (N::Literal, Some(TokenKind::Measure)) => {
                let unit = text(self.ast, node.span)
                    .trim_start_matches(|ch: char| ch.is_ascii_digit() || matches!(ch, '.' | '_'));
                match unit {
                    "deg" => "angle",
                    "s" | "ms" => "duration",
                    "fr" => "frames",
                    _ => "",
                }
            }
            (N::Literal, _) if matches!(text(self.ast, node.span), "true" | "false") => "bool",
            _ => "",
        }
    }
}
