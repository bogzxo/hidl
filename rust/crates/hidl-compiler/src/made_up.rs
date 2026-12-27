//! What `hidl test` makes up for the parameters of a test, `test "stays inside" (size: int in 1 to 64) { … }`: which types there
//! are values of, and what a test can't be given. The compiler writes into each test how its values come about, see
//! `mir/lower/made_up.rs`.
use crate::{Diagnostic, File, Resolution, Site, bases, mir::{Element, Type}, shapes};
use hidl_syntax::{NodeId, NodeKind as N};
use std::collections::BTreeSet;

type Place = (usize, NodeId);

/// The function of whoever runs a test that gives it one value after the other.
pub const GIVES: &str = "__given";

/// What values of a type are made of.
pub(crate) enum Kind<'t> {
    /// A number, a `bool`, a text or a vector.
    Plain(Type),
    /// The values of its fields.
    Struct(Place),
    /// One of its cases, with the values of that.
    Cases(Place),
    List(&'t str),
    /// The rest of the type, or `null`.
    Maybe(&'t str),
}

/// What the type is that a file spells so, without spaces. `None` if no value of it can be made up.
pub(crate) fn kind<'t>(res: &Resolution<'_>, file: usize, spelled: &'t str) -> Option<Kind<'t>> {
    if let Some(some) = spelled.strip_suffix('?') {
        return Some(Kind::Maybe(some));
    }
    if let Some(item) = spelled.strip_prefix("list<").and_then(|rest| rest.strip_suffix('>')) {
        return Some(Kind::List(item));
    }
    if let Some(place) = declared(res, file, spelled) {
        let ast = &res.files[place.0].ast;
        let node = &ast.nodes[place.1];
        if node.children.iter().any(|&child| ast.nodes[child].kind == N::TypeParameter) {
            return None;
        }
        return match node.kind {
            N::Shape => Some(Kind::Struct(place)),
            N::Enum | N::Union => Some(Kind::Cases(place)),
            _ => None,
        };
    }
    let ty = match spelled {
        "vec2" => Type::Vec2,
        "vec3" => Type::Vec3,
        "vec4" => Type::Vec4,
        "u8" | "byte" | "motion" => return None,
        _ => Element::parse(spelled)?.ty(),
    };
    Some(Kind::Plain(ty))
}

/// Where the type stands that a file calls so.
fn declared(res: &Resolution<'_>, file: usize, spelled: &str) -> Option<Place> {
    let qualified = || {
        let f = &res.files[file];
        let is_it = |reference: &&crate::Reference| reference.site.file == file && shapes::spelling(f, f.ast.nodes[reference.node].span) == spelled;
        res.references.iter().find(is_it).and_then(|reference| res.target(reference))
    };
    let slot = match spelled.contains('.') {
        true => qualified()?,
        false => res.file_scopes[file].get(spelled)?,
    };
    let binding = res.binding(slot);
    Some((binding.site.file, binding.node))
}

/// How the type of a declaration is written, without its aliases and without spaces.
pub(crate) fn spelled(file: &File<'_>, declaration: NodeId) -> Option<String> {
    let nodes = &file.ast.nodes;
    let ty = nodes[declaration].children.iter().find(|&&child| nodes[child].kind == N::Type)?;
    Some(shapes::spelling(file, nodes[*ty].span))
}

/// The cases of an enum or a union. Those that can't be there without another value of the same type stand behind the others, as
/// `sum(left: Tree, right: Tree)` does behind `leaf`.
pub(crate) fn cases(res: &Resolution<'_>, place: Place) -> Vec<NodeId> {
    let mut cases = cases_of(res, place);
    cases.sort_by_key(|&case| parts(res, (place.0, case)).iter().any(|part| needs(res, place.0, part, place, &mut BTreeSet::new())));
    cases
}

fn cases_of(res: &Resolution<'_>, (file, id): Place) -> Vec<NodeId> {
    let nodes = &res.files[file].ast.nodes;
    nodes[id].children.iter().copied().filter(|&case| nodes[case].kind == N::Variant).collect()
}

/// The types of the fields of a struct, or of what stands in the brackets of a case.
fn parts(res: &Resolution<'_>, (file, id): Place) -> Vec<String> {
    let f = &res.files[file];
    let nodes = &f.ast.nodes;
    let is_part = |part: &&NodeId| matches!(nodes[**part].kind, N::Field | N::Parameter);
    nodes[id].children.iter().filter(is_part).filter_map(|&part| spelled(f, part)).collect()
}

/// Whether every value of a type has a value of `of` in it.
fn needs(res: &Resolution<'_>, file: usize, spelled: &str, of: Place, seen: &mut BTreeSet<Place>) -> bool {
    let (place, cases) = match kind(res, file, spelled) {
        Some(Kind::Struct(place)) => (place, vec![place.1]),
        Some(Kind::Cases(place)) => (place, cases_of(res, place)),
        _ => return false,
    };
    if place == of || !seen.insert(place) {
        return place == of;
    }
    let has = |id: NodeId| parts(res, (place.0, id)).iter().any(|part| needs(res, place.0, part, of, seen));
    !cases.is_empty() && cases.into_iter().all(has)
}

/// A type that no value can be made up of, and where it stands: the names of the fields and cases that lead to it.
struct Unknown {
    spelled: String,
    path: Vec<String>,
}

fn unknown(res: &Resolution<'_>, file: usize, spelled: &str, seen: &mut BTreeSet<Place>) -> Option<Unknown> {
    let within = |of: Place, id: NodeId, seen: &mut BTreeSet<Place>| {
        let f = &res.files[of.0];
        let nodes = &f.ast.nodes;
        let mut parts = nodes[id].children.iter().filter(|&&part| matches!(nodes[part].kind, N::Field | N::Parameter));
        parts.find_map(|&part| {
            // Without a type it can be anything.
            let of_part = self::spelled(f, part).unwrap_or_else(|| "dynamic".to_owned());
            let mut found = unknown(res, of.0, &of_part, seen)?;
            found.path.insert(0, bases::text(&f.ast, nodes[part].name).to_owned());
            Some(found)
        })
    };
    match kind(res, file, spelled) {
        Some(Kind::Plain(_)) => None,
        Some(Kind::Maybe(rest) | Kind::List(rest)) => unknown(res, file, rest, seen),
        Some(Kind::Struct(place)) => seen.insert(place).then(|| within(place, place.1, seen))?,
        Some(Kind::Cases(place)) if seen.insert(place) => cases_of(res, place).into_iter().find_map(|case| {
            let mut found = within(place, case, seen)?;
            let ast = &res.files[place.0].ast;
            found.path.insert(0, bases::text(ast, ast.nodes[case].name).to_owned());
            Some(found)
        }),
        Some(Kind::Cases(_)) => None,
        None => Some(Unknown { spelled: spelled.to_owned(), path: vec![] }),
    }
}

/// What is wrong with the parameters of a test.
pub(crate) fn mistakes(res: &Resolution<'_>, file: usize, test: NodeId) -> Vec<Diagnostic> {
    let f = &res.files[file];
    let ast = &f.ast;
    let parameters = ast.nodes[test].children.iter().copied().filter(|&child| ast.nodes[child].kind == N::Parameter);
    let wrong = |parameter: NodeId| {
        let node = &ast.nodes[parameter];
        let name = bases::text(ast, node.name);
        let Some(ty) = node.children.iter().find(|&&child| ast.nodes[child].kind == N::Type) else {
            let message = format!("`hidl test` makes up the values of a test, so it has to know the type, as in `{name}: int in 1 to 64`.");
            return Some(Site { file, span: node.name.unwrap_or(node.span) }.error("T010", message));
        };
        if let Some(given) = ast.given(parameter) {
            let message = format!("`hidl test` makes up all values of a test, so '{name}' never begins with this one.");
            return Some(Site { file, span: ast.nodes[given].span }.error("T010", message));
        }
        let found = unknown(res, file, &spelled(f, parameter)?, &mut BTreeSet::new())?;
        let of = &found.spelled;
        let what = match found.path.is_empty() {
            true => format!("a `{of}`"),
            false => format!("a `{of}`, which `{name}.{}` is", found.path.join(".")),
        };
        let message = format!(
            "`hidl test` can't make up {what}. A test is given numbers, `bool`, texts, vectors, cases of enums, and structs and \
             lists of those. It makes everything else from them itself."
        );
        Some(Site { file, span: ast.nodes[*ty].span }.error("T010", message))
    };
    parameters.filter_map(wrong).collect()
}
