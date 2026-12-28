//! `@marker(icon: person, color: 0x5AA9E6)` in front of a component. Hex then shows every entity that has one with this
//! icon in its viewport, and offers the component as a kind of marker. `@needs(each: team)` says that a scene with one of
//! them needs one for each value of a field. A game takes no notice of either.
use crate::{
    gameplay::{Finding, type_of},
    world::annotation,
};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::collections::{BTreeMap, BTreeSet};

/// The icons a marker can have, as Hex shows them for a choice.
pub const ICONS: &[&str] = &[
    "person", "crowd", "start", "signpost", "pin", "target", "danger", "forbidden", "fire", "lightning", "heart", "star", "key",
    "lock", "entrance", "exit", "chest", "gift", "gem", "book", "note", "letter", "speech", "sound", "music", "bell", "radio",
    "camera", "eye", "light", "gear", "tools", "magnet", "wand", "shield", "compass", "map", "house", "clock", "bug", "robot",
    "potion", "rocket", "snake", "animal", "question", "game", "food",
];

const SHAPES: &[&str] = &["point", "figure", "volume"];
const MARKER: &str = "`@marker` requires an icon and a color: `@marker(icon: person, color: 0x5AA9E6)`.";
const NEEDS: &str = "`@needs` requires one marker for each value of a field: `@needs(each: team)`.";
/// How many values a field may have that `@needs` goes through.
const MOST: usize = 64;

/// What Hex draws beside the icon.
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
    /// One of [`ICONS`].
    pub icon: &'static str,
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
    pub needs: Option<Needs>,
}

/// What `@needs` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    pub field: String,
    /// Every value it can have, as a document writes them.
    pub values: Vec<String>,
    /// The one it has where a document writes none.
    pub usual: String,
}

impl Kind {
    /// What to say if a scene has these markers of the kind, each with the value that is written for it, and lacks one that
    /// `@needs` asks for. A scene without any of them lacks nothing. Hex and the check both ask here.
    pub fn lacking<'a>(&'a self, there: impl IntoIterator<Item = Option<&'a str>>) -> Option<String> {
        let needs = self.needs.as_ref()?;
        let has: BTreeSet<&str> = there.into_iter().map(|value| value.map_or(&*needs.usual, case)).collect();
        let lacks: Vec<&str> = needs.values.iter().map(|value| &**value).filter(|value| !has.contains(value)).collect();
        (!has.is_empty() && !lacks.is_empty())
            .then(|| format!("Missing {} with {} {}", self.name, needs.field, lacks.join(", or ")))
    }
}

/// `Team.red` as a document writes it.
fn case(value: &str) -> &str {
    value.rsplit('.').next().unwrap_or(value).trim()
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
            let hint = if hint.is_empty() { format!(". Available: {}.", all.join(", ")) } else { hint };
            (at, format!("{what} '{name}' not found{hint}"))
        })
    };
    let (mut icon, mut color, mut shape) = (None, None, Shape::Point);
    for (name, value) in named(ast, id, MARKER)? {
        match &*name {
            "icon" => icon = Some(ICONS[one_of(value, "icon", ICONS)?]),
            "shape" => shape = [Shape::Point, Shape::Figure, Shape::Volume][one_of(value, "shape", SHAPES)?],
            "color" => {
                let at = ast.nodes[value].span;
                let digits = text(ast, at).strip_prefix("0x").filter(|digits| digits.len() == 6);
                let read = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
                color = Some(read.ok_or_else(|| (at, "The color must have 6 digits, for example `0x5AA9E6`.".to_owned()))?);
            }
            _ => return Err((span, format!("`@marker` has no '{name}'. Available: icon, color and shape."))),
        }
    }
    let (icon, color) = icon.zip(color).ok_or_else(|| (span, MARKER.to_owned()))?;
    Ok(Marker { icon, color, shape })
}

/// The field `@needs` asks for, with every value that it can have.
fn needs(ast: &Ast, component: NodeId, id: NodeId, enums: &BTreeMap<String, Vec<String>>) -> Checked<Needs> {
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
        return Err((at, format!("Field '{name}' not found{}", if hint.is_empty() { "." } else { &hint })));
    };
    let ty = type_of(ast, field).unwrap_or_else(|| "dynamic".into());
    let ty = &*ty;
    let of_file = ast.nodes.iter().find(|node| node.kind == N::Enum && node.name.is_some_and(|name| text(ast, name) == ty));
    let cases = of_file.map(|node| {
        let cases = node.children.iter().map(|&case| &ast.nodes[case]).filter(|case| case.kind == N::Variant);
        cases.filter_map(|case| Some(text(ast, case.name?).to_owned())).collect()
    });
    let is_value = |id: &&NodeId| !matches!(ast.nodes[**id].kind, N::Type | N::Limits | N::Annotation);
    let usual = ast.nodes[field].children.iter().find(is_value).map(|&id| case(text(ast, ast.nodes[id].span)).to_owned());
    // Without a value it begins with the first case, `false` or 0.
    let needs = |values: Vec<String>, first: &str| Needs { field: name.into(), usual: usual.unwrap_or_else(|| first.into()), values };
    if let Some(cases) = cases.or_else(|| enums.get(ty).cloned()) {
        let first = cases.first().cloned().unwrap_or_default();
        return Ok(needs(cases, &first));
    }
    let values = match ty {
        "bool" => Some(vec!["true".to_owned(), "false".to_owned()]),
        "int" => crate::aliases::limits_within(ast, field).and_then(|limits| crate::limits::known(ast, limits)).and_then(|range| {
            let (first, last) = (range.first?.number as i64, range.last?.number as i64);
            let last = if range.takes_last { last } else { last.checked_sub(1)? };
            let count = usize::try_from(last.checked_sub(first)?).ok()?;
            (count < MOST).then(|| (first..=last).map(|value| value.to_string()).collect())
        }),
        _ => None,
    };
    let message = || {
        format!("`@needs` requires an enum, a bool or an integer with a range of at most {MOST} values, such as `int in 1 to 4`. '{name}' is {ty}.")
    };
    let first = if ty == "bool" { "false" } else { "0" };
    values.map(|values| needs(values, first)).ok_or_else(|| (at, message()))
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
            None => Some((ast.nodes[note].span, "`@needs` requires a component with `@marker`.".into())),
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
                      /// Where a team begins.\n@marker(icon: person, color: 0x5AA9E6, shape: figure) @needs(each: side)\n\
                      component SpawnPoint { side: Side = red, wave: int in 0 to 3 = 0 }\n\
                      component Purse { coins: int = 0 }\n\
                      @marker(icon: key, color: 0xE9D35B) @needs(each: wave) component Lock { wave: int in 1 to 3 = 1 }";
        assert_eq!(messages(source), [""; 0]);
        let ast = hidl_syntax::parse(source, Default::default()).ast;
        let kinds = kinds(&ast, &BTreeMap::new());
        assert_eq!(kinds.iter().map(|kind| &*kind.name).collect::<Vec<_>>(), ["SpawnPoint", "Lock"]);
        assert_eq!(kinds[0].marker, Marker { icon: "person", color: 0x5AA9E6, shape: Shape::Figure });
        let sides = Needs { field: "side".into(), values: vec!["red".into(), "blue".into()], usual: "red".into() };
        assert_eq!(kinds[0].needs, Some(sides));
        assert_eq!(kinds[1].marker.shape, Shape::Point);
        assert_eq!(kinds[1].needs.as_ref().unwrap().values, ["1", "2", "3"]);
    }

    #[test]
    fn a_value_that_no_marker_has_is_told() {
        let source = "enum Side { red, deep_blue, green }\n\
                      @marker(icon: person, color: 0x5AA9E6) @needs(each: side) component Start { side: Side = Side.deep_blue }\n\
                      @marker(icon: key, color: 0xE9D35B) component Lock { }";
        let kinds = kinds(&hidl_syntax::parse(source, Default::default()).ast, &BTreeMap::new());
        let lacking = |there: &[Option<&str>]| kinds[0].lacking(there.iter().copied());
        assert_eq!(lacking(&[Some("red"), Some("red")]).as_deref(), Some("Missing Start with side deep_blue, or green"));
        assert_eq!(lacking(&[Some("red"), None]).as_deref(), Some("Missing Start with side green"), "one that says nothing is deep_blue");
        assert_eq!(lacking(&[Some("red"), None, Some("Side.green")]), None);
        assert_eq!(lacking(&[]), None, "a scene without any of them wants none");
        assert_eq!(kinds[1].lacking([None]), None);
    }

    #[test]
    fn what_is_wrong_with_a_marker_is_said() {
        for (source, says) in [
            ("@marker(icon: persn, color: 0x5AA9E6) component A { }", "icon 'persn' not found. Did you mean 'person'?"),
            ("@marker(icon: person) component A { }", "`@marker` requires an icon and a color: `@marker(icon: person,"),
            ("@marker(person, 0x5AA9E6) component A { }", "`@marker` requires an icon and a color: `@marker(icon: person,"),
            ("@marker(icon: person, color: 0x5AA9E6FF) component A { }", "must have 6 digits"),
            ("@marker(icon: person, color: 0x5AA9E6, shape: round) component A { }", "shape 'round' not found"),
            ("@marker(icon: person, color: 0x5AA9E6, size: 2) component A { }", "has no 'size'"),
            ("@needs(each: a) component A { a: bool = false }", "`@needs` requires a component with `@marker`."),
            ("@marker(icon: person, color: 0x5AA9E6) @needs(each: b) component A { a: bool = false }", "Field 'b' not found"),
            ("@marker(icon: person, color: 0x5AA9E6) @needs(each: a) component A { a: int = 0 }", "with a range of at most"),
            ("@marker(icon: person, color: 0x5AA9E6) @needs(each: a) component A { a: text = \"\" }", "'a' is text"),
            ("@marker(icon: person, color: 0x5AA9E6) func a() { }", "Use it before a component"),
        ] {
            let found = messages(source);
            assert!(found.len() == 1 && found[0].contains(says), "{source}: {found:?}");
        }
    }
}
