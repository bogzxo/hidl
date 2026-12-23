//! Everything the engine puts into a script's scope and into a document: one table for the
//! compiler, `hidl check` and the editor. The host has to provide what stands here, and no more.
use hidl_syntax::{ParseOptions, lex};

mod d2;
mod d3;

pub use d2::D2;
pub use d3::D3;

pub struct EngineSchema {
    pub components: &'static [Component],
    pub roots: &'static [Root],
    pub shapes: &'static [Shape],
    /// Types with a name but no members of their own here.
    pub types: &'static [&'static str],
}

pub struct Component {
    pub name: &'static str,
    pub members: &'static [Member],
    pub doc: &'static str,
}

/// A name that is there without an import, such as `me` or `physics3d`.
pub struct Root {
    pub name: &'static str,
    /// What the engine itself puts there. A document or the project may add more.
    pub members: &'static [Member],
    pub doc: &'static str,
}

pub struct Shape {
    pub name: &'static str,
    pub members: &'static [Member],
    pub doc: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    Field,
    Method,
    Event,
}

/// Its type is a type of the language, the name of a [`Shape`], or one of these: `color`; `asset`, the path
/// of a file; `choice`, one of `values`; `layers`, a set of layers; `layer`, a layer or a set of them;
/// `tag`. A `?` at the end means that it may be `null`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: &'static str,
    /// Of a method, what it returns.
    pub ty: &'static str,
    pub kind: MemberKind,
    pub writable: bool,
    pub doc: &'static str,
    /// Of a method.
    pub params: &'static [Param],
    /// Every value a `choice` can have.
    pub values: &'static [&'static str],
    /// As a document writes it. Empty for what isn't a field of a document.
    pub default: &'static str,
    /// Other names a document may use, or a script in 2D.
    pub aliases: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Param {
    pub name: &'static str,
    pub ty: &'static str,
    pub optional: bool,
    pub values: &'static [&'static str],
}

impl Member {
    const fn new(name: &'static str, ty: &'static str, kind: MemberKind, doc: &'static str) -> Self {
        Self {
            name,
            ty,
            kind,
            writable: matches!(kind, MemberKind::Field),
            doc,
            params: &[],
            values: &[],
            default: "",
            aliases: &[],
        }
    }

    const fn also(mut self, aliases: &'static [&'static str]) -> Self {
        self.aliases = aliases;
        self
    }

    /// `(from: vec3, layer?: layer) -> Hit3D?`, or the type of a field.
    pub fn signature(&self) -> String {
        if self.kind != MemberKind::Method {
            return self.ty.into();
        }
        let params: Vec<_> = self
            .params
            .iter()
            .map(|p| format!("{}{}: {}", p.name, if p.optional { "?" } else { "" }, p.ty))
            .collect();
        format!("({}) -> {}", params.join(", "), self.ty)
    }
}

/// A field that is not in a document.
const fn value(name: &'static str, ty: &'static str, doc: &'static str) -> Member {
    Member::new(name, ty, MemberKind::Field, doc)
}

const fn read_only(name: &'static str, ty: &'static str, doc: &'static str) -> Member {
    let mut member = value(name, ty, doc);
    member.writable = false;
    member
}

/// A field of a document, with its default.
const fn field(name: &'static str, ty: &'static str, default: &'static str, doc: &'static str) -> Member {
    let mut member = value(name, ty, doc);
    member.default = default;
    member
}

const fn choice(
    name: &'static str,
    values: &'static [&'static str],
    default: &'static str,
    doc: &'static str,
) -> Member {
    let mut member = field(name, "choice", default, doc);
    member.values = values;
    member
}

const fn method(name: &'static str, params: &'static [Param], ty: &'static str, doc: &'static str) -> Member {
    let mut member = Member::new(name, ty, MemberKind::Method, doc);
    member.params = params;
    member
}

const fn event(name: &'static str) -> Member {
    Member::new(name, "event", MemberKind::Event, "")
}

const fn param(name: &'static str, ty: &'static str) -> Param {
    Param { name, ty, optional: false, values: &[] }
}

const fn optional(name: &'static str, ty: &'static str) -> Param {
    Param { name, ty, optional: true, values: &[] }
}

const fn one_of(name: &'static str, values: &'static [&'static str]) -> Param {
    Param { name, ty: "choice", optional: false, values }
}

impl EngineSchema {
    pub fn component(&self, name: &str) -> Option<&'static Component> {
        // Documents may write the whole name, `Horizon.Physics.Collider3D`.
        let name = name.rsplit('.').next()?;
        self.components.iter().find(|c| c.name == name)
    }

    pub fn root(&self, name: &str) -> Option<&'static Root> {
        self.roots.iter().find(|r| r.name == name)
    }

    /// The members of a value of this type, `?` or not.
    pub fn shape(&self, ty: &str) -> Option<&'static [Member]> {
        let ty = ty.trim_end_matches('?');
        let shape = self.shapes.iter().find(|s| s.name == ty).map(|s| s.members);
        shape.or_else(|| self.component(ty).map(|c| c.members))
    }

    /// `name` if a script can write it as a type.
    pub fn type_name(&self, name: &str) -> Option<&'static str> {
        let components = self.components.iter().map(|c| c.name);
        components.chain(self.shapes.iter().map(|s| s.name)).chain(self.types.iter().copied()).find(|&t| t == name)
    }
}

/// The names only a 3D project has. A script's own names win over them.
pub const NAMES_3D: &[&str] = &["physics3d", "pipeline3d"];

/// Prefabs that come with the engine. A project without a file of that name gets the engine's.
pub const ENGINE_PREFABS: &[&str] = &["character_controller_3d"];

/// The host names a project's scripts are resolved with, for
/// [`resolve_with_effects`](crate::resolve_with_effects) and
/// [`resolve_packages_with_effects`](crate::packages::resolve_packages_with_effects). Everything that
/// checks, builds or runs a project asks here, so that all of them know the same names.
pub fn host_names(is_3d: bool) -> &'static [&'static str] {
    if is_3d { NAMES_3D } else { &[] }
}

/// Whether a project is 3D: one of its scenes or prefabs is. Takes the text of every `.hor` file, or of its
/// scenes and prefabs alone.
pub fn is_3d<'a>(sources: impl IntoIterator<Item = &'a str>) -> bool {
    sources.into_iter().any(is_3d_document)
}

/// Whether this is the text of a `scene 3d` or a `prefab 3d`.
pub fn is_3d_document(source: &str) -> bool {
    // Few files are, and lexing all of them to find out would take a while.
    if !source.contains("3d") {
        return false;
    }
    let tokens = lex(source, ParseOptions::default()).tokens;
    let mut words = tokens.iter().filter(|t| !t.kind.is_trivia()).map(|t| t.span.text(source).unwrap_or(""));
    matches!(words.next(), Some("scene" | "prefab")) && words.next() == Some("3d")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn a_project_is_3d_if_one_document_is() {
        assert!(is_3d(["scene 3d"]));
        assert!(is_3d(["namespace A;", "// a prefab\nprefab 3d\nentity A {}"]));
        assert!(!is_3d([]));
        assert!(!is_3d(["scene 2d", "prefab 2d Player {}", "namespace A; // scene 3d", "let scene = \"3d\";"]));
        assert_eq!(host_names(false), [""; 0]);
    }

    #[test]
    fn no_name_stands_in_the_table_twice() {
        for schema in [&D2, &D3] {
            let unique = |names: Vec<&str>| {
                let count = names.len();
                assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), count, "{names:?}");
            };
            unique(schema.roots.iter().map(|r| r.name).collect());
            unique(schema.components.iter().map(|c| c.name).chain(schema.shapes.iter().map(|s| s.name)).collect());
            let members = (schema.components.iter().map(|c| c.members))
                .chain(schema.roots.iter().map(|r| r.members))
                .chain(schema.shapes.iter().map(|s| s.members));
            for members in members {
                unique(members.iter().flat_map(|m| m.aliases.iter().copied().chain([m.name])).collect());
                for member in members {
                    // A text of the 2D world can have names it has to be one of, and is written in quotes.
                    assert!(member.values.is_empty() || matches!(member.ty, "choice" | "text"), "{member:?}");
                    assert!(member.ty != "choice" || !member.values.is_empty(), "{member:?}");
                    if !member.values.is_empty() && !member.default.is_empty() {
                        assert!(member.values.contains(&member.default.trim_matches('"')), "{member:?}");
                    }
                    // Only the last parameters can be left out.
                    assert!(member.params.is_sorted_by_key(|p| p.optional), "{member:?}");
                }
            }
        }
        for name in NAMES_3D {
            assert!(D3.root(name).is_some() && D2.root(name).is_none());
        }
    }
}
