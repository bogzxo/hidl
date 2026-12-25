//! `@marker(picture: person, color: 0x5AA9E6)` in front of a component. Hex then shows every entity that has one with this
//! picture in its view, and offers the component as a kind of marker. `@needs(each: team)` says that a scene with one of
//! them needs one for each value of a field. A game takes no notice of either.
use crate::{
    gameplay::{Finding, type_of},
    world::annotation,
};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::collections::BTreeMap;

/// The pictures a marker can have, as Hex shows them for a choice.
pub const PICTURES: &[&str] = &[
    "person", "crowd", "start", "signpost", "pin", "target", "danger", "forbidden", "fire", "lightning", "heart", "star", "key",
    "lock", "entrance", "exit", "chest", "gift", "gem", "book", "note", "letter", "speech", "sound", "music", "bell", "radio",
    "camera", "eye", "light", "gear", "tools", "magnet", "wand", "shield", "compass", "map", "house", "clock", "bug", "robot",
    "potion", "rocket", "snake", "animal", "question", "game", "food",
];

const SHAPES: &[&str] = &["point", "figure", "volume"];
const MARKER: &str = "`@marker` takes a picture and a colour, as in `@marker(picture: person, color: 0x5AA9E6)`.";
const NEEDS: &str = "`@needs` asks for one of these for each value of a field, as in `@needs(each: team)`.";
/// How many values a field may have that `@needs` goes through.
const MOST: usize = 64;

/// What Hex draws beside the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Point,
    /// Somebody of 1.8 m who stands there and looks ahead.
    Figure,
    /// The colliders of the entity, which let everything through.
    Volume,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    /// One of [`PICTURES`].
    pub picture: &'static str,
    /// `0xrrggbb`.
    pub color: u32,
    pub shape: Shape,
}

/// A component with a `@marker`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    pub name: String,
    /// Where the name stands.
    pub span: Span,
    pub marker: Marker,
    /// The field of `@needs`, with every value it can have as a document writes them.
    pub needs: Option<(String, Vec<String>)>,
}

type Checked<T> = Result<T, (Span, String)>;

fn text(ast: &Ast, span: Span) -> &str {
    span.text(ast.source()).unwrap_or("").trim()
}

fn components(ast: &Ast) -> impl Iterator<Item = NodeId> + '_ {
    let nodes = ast.nodes.iter().enumerate();
    let is_component = |span: Span| text(ast, span) == "component";
    nodes.filter(move |(_, node)| node.kind == N::Shape && node.operator.is_some_and(is_component)).map(|(id, _)| id)
}

/// The arguments of an annotation by their names.
fn named(ast: &Ast, id: NodeId, how: &str) -> Checked<Vec<(String, NodeId)>> {
    let note = &ast.nodes[id];
    let arguments = note.children.iter().map(|&id| {
        let argument = &ast.nodes[id];
        let name = argument.name.map(|name| text(ast, name).to_owned());
        name.zip(argument.children.first().copied()).ok_or_else(|| (note.span, how.to_owned()))
    });
    arguments.collect()
}

fn marker(ast: &Ast, id: NodeId) -> Checked<Marker> {
    let span = ast.nodes[id].span;
    let one_of = |value: NodeId, what: &str, all: &'static [&'static str]| {
        let (at, name) = (ast.nodes[value].span, text(ast, ast.nodes[value].span));
        all.iter().position(|known| *known == name).ok_or_else(|| {
            let hint = hidl_syntax::layouts::hint(name, all.iter().copied());
            let hint = if hint.is_empty() { format!(". There are {}.", all.join(", ")) } else { hint };
            (at, format!("There is no {what} '{name}'{hint}"))
        })
    };
    let (mut picture, mut color, mut shape) = (None, None, Shape::Point);
    for (name, value) in named(ast, id, MARKER)? {
        match &*name {
            "picture" => picture = Some(PICTURES[one_of(value, "picture", PICTURES)?]),
            "shape" => shape = [Shape::Point, Shape::Figure, Shape::Volume][one_of(value, "shape", SHAPES)?],
            "color" => {
                let at = ast.nodes[value].span;
                let digits = text(ast, at).strip_prefix("0x").filter(|digits| digits.len() == 6);
                let read = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
                color = Some(read.ok_or_else(|| (at, "The colour has six digits, as in `0x5AA9E6`.".to_owned()))?);
            }
            _ => return Err((span, format!("`@marker` has no '{name}'. It has picture, color and shape."))),
        }
    }
    let (picture, color) = picture.zip(color).ok_or_else(|| (span, MARKER.to_owned()))?;
    Ok(Marker { picture, color, shape })
}

/// The field `@needs` asks for, with every value that it can have.
fn needs(ast: &Ast, component: NodeId, id: NodeId, enums: &BTreeMap<String, Vec<String>>) -> Checked<(String, Vec<String>)> {
    let span = ast.nodes[id].span;
    let [(each, value)] = &named(ast, id, NEEDS)?[..] else { return Err((span, NEEDS.into())) };
    if each != "each" {
        return Err((span, NEEDS.into()));
    }
    let at = ast.nodes[*value].span;
    let name = text(ast, at);
    let fields = ast.nodes[component].children.iter().copied().filter(|&id| ast.nodes[id].kind == N::Field);
    let named = |id: NodeId| ast.nodes[id].name.map_or("", |name| text(ast, name));
    let Some(field) = fields.clone().find(|&id| named(id) == name) else {
        let hint = hidl_syntax::layouts::hint(name, fields.map(named));
        return Err((at, format!("There is no field '{name}' here{}", if hint.is_empty() { "." } else { &hint })));
    };
    let ty = type_of(ast, field).unwrap_or("dynamic");
    let of_file = ast.nodes.iter().find(|node| node.kind == N::Enum && node.name.is_some_and(|name| text(ast, name) == ty));
    let cases = of_file.map(|node| {
        let cases = node.children.iter().map(|&case| &ast.nodes[case]).filter(|case| case.kind == N::Variant);
        cases.filter_map(|case| Some(text(ast, case.name?).to_owned())).collect()
    });
    if let Some(cases) = cases.or_else(|| enums.get(ty).cloned()) {
        return Ok((name.into(), cases));
    }
    let values = match ty {
        "bool" => Some(vec!["true".to_owned(), "false".to_owned()]),
        "int" => annotation(ast, field, "range").and_then(|range| {
            let ends = ast.nodes[range].children.iter().map(|&id| text(ast, ast.nodes[id].span).replace('_', "").parse::<i64>());
            let &[low, high] = &ends.collect::<Result<Vec<_>, _>>().ok()?[..] else { return None };
            let count = usize::try_from(high.checked_sub(low)?).ok()?;
            (count < MOST).then(|| (low..=high).map(|value| value.to_string()).collect())
        }),
        _ => None,
    };
    let message = || {
        format!("`@needs` goes through the values of an enum, a bool, or a whole number with a `@range` of at most {MOST}, and '{name}' is {ty}.")
    };
    values.map(|values| (name.to_owned(), values)).ok_or_else(|| (at, message()))
}

/// Every kind of marker that a script declares, without those that are written wrong. `enums` are the cases of the enums
/// of the project.
pub fn kinds(ast: &Ast, enums: &BTreeMap<String, Vec<String>>) -> Vec<Kind> {
    let kind = |id: NodeId| {
        let span = ast.nodes[id].name?;
        let marker = marker(ast, annotation(ast, id, "marker")?).ok()?;
        let needs = annotation(ast, id, "needs").and_then(|note| needs(ast, id, note, enums).ok());
        Some(Kind { name: text(ast, span).into(), span, marker, needs })
    };
    components(ast).filter_map(kind).collect()
}

/// What is wrong with the annotations of markers in a file.
pub(crate) fn check(ast: &Ast, enums: &BTreeMap<String, Vec<String>>) -> Vec<Finding> {
    let mut findings = vec![];
    for id in components(ast) {
        let marked = annotation(ast, id, "marker");
        let wrong = marked.and_then(|note| marker(ast, note).err());
        let needed = annotation(ast, id, "needs");
        let unmet = needed.and_then(|note| match marked {
            Some(_) => needs(ast, id, note, enums).err(),
            None => Some((ast.nodes[note].span, "`@needs` belongs to a component with a `@marker`.".into())),
        });
        let finding = |(span, message)| Finding { span, code: "T010", message, suggestion: None };
        findings.extend(wrong.into_iter().chain(unmet).map(finding));
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(source: &str) -> Vec<String> {
        let parsed = hidl_syntax::parse(source, Default::default());
        assert!(parsed.errors.is_empty(), "{source}: {:?}", parsed.errors);
        crate::inspector::check(&parsed.ast, &BTreeMap::new()).into_iter().map(|found| found.message).collect()
    }

    #[test]
    fn a_kind_of_marker_is_read() {
        let source = "enum Side { red, blue }\n\
                      /// Where a team begins.\n@marker(picture: person, color: 0x5AA9E6, shape: figure) @needs(each: side)\n\
                      component SpawnPoint { side: Side = red, @range(0, 3) wave: int = 0 }\n\
                      component Purse { coins: int = 0 }\n\
                      @marker(picture: key, color: 0xE9D35B) @needs(each: wave) component Lock { @range(1, 3) wave: int = 1 }";
        assert_eq!(messages(source), [""; 0]);
        let ast = hidl_syntax::parse(source, Default::default()).ast;
        let kinds = kinds(&ast, &BTreeMap::new());
        assert_eq!(kinds.iter().map(|kind| &*kind.name).collect::<Vec<_>>(), ["SpawnPoint", "Lock"]);
        assert_eq!(kinds[0].marker, Marker { picture: "person", color: 0x5AA9E6, shape: Shape::Figure });
        assert_eq!(kinds[0].needs, Some(("side".into(), vec!["red".into(), "blue".into()])));
        assert_eq!(kinds[1].marker.shape, Shape::Point);
        assert_eq!(kinds[1].needs.as_ref().unwrap().1, ["1", "2", "3"]);
    }

    #[test]
    fn what_is_wrong_with_a_marker_is_said() {
        for (source, says) in [
            ("@marker(picture: persn, color: 0x5AA9E6) component A { }", "There is no picture 'persn'"),
            ("@marker(picture: person) component A { }", "takes a picture and a colour"),
            ("@marker(person, 0x5AA9E6) component A { }", "takes a picture and a colour"),
            ("@marker(picture: person, color: 0x5AA9E6FF) component A { }", "six digits"),
            ("@marker(picture: person, color: 0x5AA9E6, shape: round) component A { }", "There is no shape 'round'"),
            ("@marker(picture: person, color: 0x5AA9E6, size: 2) component A { }", "has no 'size'"),
            ("@needs(each: a) component A { a: bool = false }", "belongs to a component with a `@marker`"),
            ("@marker(picture: person, color: 0x5AA9E6) @needs(each: b) component A { a: bool = false }", "There is no field 'b'"),
            ("@marker(picture: person, color: 0x5AA9E6) @needs(each: a) component A { a: int = 0 }", "with a `@range`"),
            ("@marker(picture: person, color: 0x5AA9E6) @needs(each: a) component A { a: text = \"\" }", "'a' is text"),
            ("@marker(picture: person, color: 0x5AA9E6) func a() { }", "in front of a component"),
        ] {
            let found = messages(source);
            assert!(found.len() == 1 && found[0].contains(says), "{source}: {found:?}");
        }
    }
}
