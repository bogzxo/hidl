//! What an annotation is for, and `@group("Jump")` and `@when(jumps)`, which say how Hex shows the values of a behaviour
//! or a component. A game takes no notice of these two, nor of `@fixed`, which says that nothing may move the entity.
use crate::{
    gameplay::{Finding, type_of},
    world::annotation,
};
use hidl_syntax::{Ast, Node, NodeId, NodeKind as N, Span, TokenKind};
use std::collections::{BTreeMap, BTreeSet};

const GROUP: &str = "`@group` takes the name of the group as a text, such as `@group(\"Jump\")`.";
const WHEN: &str = "`@when` asks for the other values, as in `@when(jumps)` or `@when(kind == ranged && !jumps)`. It compares \
                    them with `==` and `!=`, and has `!`, `&&` and `||`.";
const FIXED: &str = "`@fixed` stands alone, or asks for the values of the component, as in `@fixed(is_wired)` or \
                     `@fixed(kind == lamp && !is_loose)`. It compares them with `==` and `!=`, and has `!`, `&&` and `||`.";

/// What each annotation of a script stands in front of. `@if` can stand anywhere.
const IN_FRONT_OF: &[(&str, &str)] = &[
    ("color", "a value"),
    ("asset", "a value"),
    ("group", "a value"),
    ("when", "a value"),
    ("command", "a function"),
    ("primary", "a field of a struct"),
    ("marker", "a component"),
    ("needs", "a component"),
    ("fixed", "a component"),
    ("scene", "a test"),
    ("if", ""),
];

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

/// The values of the behaviours and components of a file, which all have a place in the inspector.
pub fn shown(ast: &Ast) -> BTreeSet<NodeId> {
    let owners = ast.nodes.iter().filter(|node| matches!(operator(ast, node), "behaviour" | "component"));
    owners.flat_map(|owner| &owner.children).copied().filter(|&id| is_value(ast.nodes[id].kind)).collect()
}

/// The values of a behaviour or a component of which some count only while a `@when` is so, or that has a `@fixed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conditional {
    /// The names of these values, each with its condition.
    pub when: Vec<(String, String)>,
    /// Each value with its type and with what it is if nobody sets it.
    pub values: BTreeMap<String, (String, String)>,
    /// While what its entity has to stay where it is, by its `@fixed`. It is empty if that is always so.
    pub fixed: Option<String>,
}

/// The behaviours and components of a file with a `@when` or a `@fixed`, by their names.
pub fn conditional(ast: &Ast) -> BTreeMap<String, Conditional> {
    let mut found = BTreeMap::new();
    if !["@when", "@fixed"].iter().any(|note| ast.source().contains(note)) {
        return found;
    }
    for (id, owner) in ast.nodes.iter().enumerate() {
        let kind = operator(ast, owner);
        let Some(of) = owner.name.filter(|_| matches!(kind, "behaviour" | "component")) else { continue };
        let mut one = Conditional::default();
        if let Some(note) = annotation(ast, id, "fixed").filter(|_| kind == "component") {
            one.fixed = Some(argument(ast, note).map_or("", |condition| text(ast, ast.nodes[condition].span)).to_owned());
        }
        for &id in &owner.children {
            let value = &ast.nodes[id];
            let is_shown = is_value(value.kind) && (kind == "component" || value.kind == N::Parameter);
            let Some(name) = value.name.filter(|_| is_shown).map(|name| text(ast, name).to_owned()) else { continue };
            if let Some(condition) = annotation(ast, id, "when").and_then(|when| argument(ast, when)) {
                one.when.push((name.clone(), text(ast, ast.nodes[condition].span).to_owned()));
            }
            let is_written = |&&part: &&NodeId| !matches!(ast.nodes[part].kind, N::Type | N::Limits | N::Annotation);
            let written = value.children.iter().find(is_written).map_or("", |&part| text(ast, ast.nodes[part].span));
            one.values.insert(name, (type_of(ast, id).unwrap_or_else(|| "dynamic".into()).into_owned(), written.to_owned()));
        }
        if !one.when.is_empty() || one.fixed.is_some() {
            found.insert(text(ast, of).to_owned(), one);
        }
    }
    found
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

/// Finds annotations that don't exist, stand in front of something they can do nothing for, or don't fit its type.
fn misplaced(ast: &Ast) -> Vec<Finding> {
    let mut findings = vec![];
    let is_layout = ast.nodes.iter().any(|node| node.kind == N::Layout);
    for (owner, node) in ast.nodes.iter().enumerate() {
        for &id in node.children.iter().filter(|&&id| ast.nodes[id].kind == N::Annotation) {
            let note = &ast.nodes[id];
            let Some(name) = note.name.map(|span| text(ast, span)).filter(|name| !name.is_empty()) else { continue };
            let mut finding = |code, message| findings.push(Finding { span: note.span, code, message, suggestion: None });
            let Some(&(_, place)) = IN_FRONT_OF.iter().find(|(known, _)| *known == name) else {
                if matches!(name, "preview" | "design") {
                    if !is_layout {
                        finding("P004", format!("`@{name}` belongs in a layout, a file that ends with `.layout.hor`."));
                    }
                    continue;
                }
                if name == "range" {
                    finding("P007", range_behind(ast, owner, note));
                    continue;
                }
                let hint = hidl_syntax::layouts::hint(name, IN_FRONT_OF.iter().map(|(known, _)| *known));
                finding("R001", format!("There is no `@{name}`{hint}"));
                continue;
            };
            let fits = match place {
                "a value" => is_value(node.kind),
                "a function" => node.kind == N::Function,
                "a component" => operator(ast, node) == "component",
                "a field of a struct" => is_of_struct(ast, owner),
                "a test" => ast.scene_test(owner).is_some(),
                _ => true,
            };
            if !fits {
                finding("P004", format!("`@{name}` stands in front of {place}, and does nothing here."));
                continue;
            }
            let value = node.name.map_or("", |span| text(ast, span));
            let ty = type_of(ast, owner).unwrap_or_else(|| "dynamic".into());
            let ty = ty.trim_end_matches('?');
            match name {
                "color" if !matches!(ty, "vec3" | "vec4") && !may_be_alias(ast, ty) => {
                    finding("T010", format!("@color is for a vec3 or a vec4, and '{value}' is {ty}."));
                }
                _ => {}
            }
        }
    }
    findings
}

/// How what somebody wrote with `@range(1, 6)` is written.
fn range_behind(ast: &Ast, owner: NodeId, note: &Node) -> String {
    let ends: Vec<_> = note.children.iter().map(|&id| text(ast, ast.nodes[id].span)).collect();
    let (first, last) = match ends[..] {
        [first, last] => (first, last),
        _ => ("0", "10"),
    };
    let name = ast.nodes[owner].name.map_or("speed", |span| text(ast, span));
    let ty = type_of(ast, owner).unwrap_or_else(|| "int".into());
    format!("A range stands behind the type, as in `{name}: {ty} in {first} to {last}`.")
}

fn is_of_struct(ast: &Ast, field: NodeId) -> bool {
    let structs = ast.nodes.iter().filter(|node| node.kind == N::Shape && operator(ast, node) != "component");
    structs.into_iter().any(|node| node.children.contains(&field))
}

/// Says which annotations can do nothing where they stand. `enums` are the cases of the enums of the project, and those
/// of the file are known without it.
pub fn check(ast: &Ast, enums: &BTreeMap<String, Vec<String>>) -> Vec<Finding> {
    if !ast.source().contains('@') {
        return vec![];
    }
    let mut findings = misplaced(ast);
    findings.extend(crate::markers::check(ast, enums));
    findings.extend(crate::scene_tests::check(ast));
    let mut finding = |span, message: String| {
        findings.push(Finding {
            span,
            code: "T010",
            message,
            suggestion: None,
        });
    };
    for (id, owner) in ast.nodes.iter().enumerate() {
        let shown = matches!(operator(ast, owner), "behaviour" | "component");
        let fixed = annotation(ast, id, "fixed").filter(|_| operator(ast, owner) == "component");
        if let Some(note) = fixed.filter(|&note| !ast.nodes[note].children.is_empty()) {
            let condition = Condition { ast, enums, owner, note: "fixed", own: None };
            let result = argument(ast, note).ok_or_else(|| (ast.nodes[note].span, FIXED.into()));
            if let Err((span, message)) = result.and_then(|asked| condition.is_bool(asked)) {
                finding(span, message);
            }
        }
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
                        note: "when",
                        own: Some(value),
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

/// Whether a type may be an alias of another file, as this one doesn't know the name. What it stands for isn't known here then.
fn may_be_alias(ast: &Ast, ty: &str) -> bool {
    let is_name = ty.chars().all(|c| c.is_alphanumeric() || c == '_');
    let is_own = |id: NodeId| ast.nodes[id].name.is_some_and(|name| text(ast, name) == ty);
    is_name && crate::walk::type_name(ty, true).is_none() && !ast.top().any(is_own)
}

struct Condition<'a> {
    ast: &'a Ast,
    enums: &'a BTreeMap<String, Vec<String>>,
    owner: &'a Node,
    /// The annotation that it is in, `when` or `fixed`.
    note: &'static str,
    /// The value that it is about, unless it is about the whole component.
    own: Option<NodeId>,
}

type Checked<T> = Result<T, (Span, String)>;

impl Condition<'_> {
    /// What the annotation takes.
    fn takes(&self) -> String {
        if self.note == "fixed" { FIXED } else { WHEN }.into()
    }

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
                self.fits(name, &ty, c[1])
            }
            (N::Name, _) => {
                let (name, ty) = self.value(id)?;
                let message = || format!("'{name}' is {ty}. Compare it, as in `@{}({name} == …)`.", self.note);
                if ty == "bool" || self.may_be_alias(&ty) { Ok(()) } else { Err((node.span, message())) }
            }
            _ => Err((node.span, self.takes())),
        }
    }

    /// The name and the type of a value that it asks for.
    fn value(&self, id: NodeId) -> Checked<(&str, std::borrow::Cow<'_, str>)> {
        let node = &self.ast.nodes[id];
        if node.kind != N::Name {
            return Err((node.span, self.takes()));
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
            let others = values.filter(|&id| Some(id) != self.own).filter_map(named);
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
        if Some(value) == self.own {
            return Err((
                node.span,
                format!("'{name}' would be hidden by its own value. Ask for another one."),
            ));
        }
        Ok((name, type_of(self.ast, value).unwrap_or_else(|| "dynamic".into())))
    }

    fn may_be_alias(&self, ty: &str) -> bool {
        !self.enums.contains_key(ty) && may_be_alias(self.ast, ty)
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
        if self.may_be_alias(ty) {
            return Ok(());
        }
        let given = self.kind(id);
        let example = match ty {
            "bool" => "`true`",
            "text" => "`\"a text\"`",
            "int" => "`3`",
            "float" | "f32" | "f64" => "`0.5`",
            "angle" => "`90deg`",
            "duration" => "`0.5s`",
            "frames" => "`4fr`",
            _ => {
                return wrong(format!(
                    "'{name}' is {ty}, which `@{}` can't compare. It knows numbers, texts, `bool` and enums.",
                    self.note
                ));
            }
        };
        let fits = match ty {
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
