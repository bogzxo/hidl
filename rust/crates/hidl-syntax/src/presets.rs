//! Files with the fields of one component: presets for the environment of a scene, `environments/storm.environment.hor`, and
//! materials, `materials/brick.material.hor`.
//!
//! ```hor
//! environment Storm: environments.overcast {
//!     fog: { density: 0.05 },
//!     time_of_day: 18.5,
//! }
//! ```
//!
//! What is here knows only the form, so that an engine without scripts can read them too. `hidl_compiler::presets`
//! also knows the fields.

use crate::data::{Entry, Reader};
use crate::documents::Name;
use crate::{Ast, Diagnostic, NodeKind as N, Span, parse_document};

/// What a preset is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The environment of a scene.
    Environment,
    Material,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Environment, Self::Material];

    /// By the name of the file. `None` for one that holds no preset.
    pub fn of(path: &str) -> Option<Self> {
        let path = path.to_ascii_lowercase();
        Self::ALL.into_iter().find(|kind| path.ends_with(kind.ending()))
    }

    /// The end of the name of such a file. What stands in front of it is how scripts call the preset.
    pub fn ending(self) -> &'static str {
        match self {
            Self::Environment => ".environment.hor",
            Self::Material => ".material.hor",
        }
    }

    /// The word in front of the name in the file.
    pub fn word(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::Material => "material",
        }
    }

    /// What scripts find all of them behind, and a preset the one that it builds on.
    pub fn list(self) -> &'static str {
        match self {
            Self::Environment => "environments",
            Self::Material => "materials",
        }
    }

    /// The component whose fields it has.
    pub fn component(self) -> &'static str {
        match self {
            Self::Environment => "Environment3D",
            Self::Material => "Material3D",
        }
    }

    /// What messages call one.
    pub fn noun(self) -> &'static str {
        match self {
            Self::Environment => "preset",
            Self::Material => "material",
        }
    }

    /// A short one.
    pub fn example(self) -> &'static str {
        match self {
            Self::Environment => "environment Storm { fog: { density: 0.05 } }",
            Self::Material => "material Brick { roughness: 0.9 }",
        }
    }

    fn form(self) -> String {
        format!("A {} file must contain a single named block, for example `{}`.", self.noun(), self.example())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset<'a> {
    pub name: Name<'a>,
    /// `environments.overcast` or `materials.brick` as it is written, if it builds on another one.
    pub base: Option<Name<'a>>,
    /// In the order of the file. A group is an entry with a block of its own.
    pub fields: Vec<Entry<'a>>,
}

/// Whether the file holds a preset, by its name.
pub fn is_preset(path: &str) -> bool {
    Kind::of(path).is_some()
}

/// Reads a preset. Its base stands in a file of its own, which isn't looked at.
///
/// # Errors
/// Everything that is wrong with it, in the order of the file.
pub fn read(kind: Kind, source: &str) -> Result<Preset<'_>, Vec<Diagnostic>> {
    let mut reader = Reader::of_document(parse_document(source).map_err(|errors| unread(kind, source, errors))?);
    let preset = reader.preset(kind);
    reader.errors.sort_by_key(|wrong| wrong.span.start);
    match preset {
        Some(preset) if reader.errors.is_empty() => Ok(preset),
        _ => Err(reader.errors),
    }
}

/// What is told of a preset that the parser can't read. Without its first word the parser takes it for a script, and what it
/// misses there is no help.
pub fn unread(kind: Kind, source: &str, errors: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let tokens = crate::lex(source, crate::ParseOptions::default()).tokens;
    let Some(first) = tokens.iter().find(|token| !token.kind.is_trivia()).map(|token| token.span) else { return errors };
    if errors.is_empty() || first.text(source) == Some(kind.word()) {
        return errors;
    }
    let line = source[first.start..].lines().next().map_or(0, str::len);
    vec![Diagnostic::new("P004", Span { end: first.start + line, ..first }, kind.form())]
}

/// What is wrong in a preset beside its syntax, of which the parser has told already.
pub fn mistakes(kind: Kind, ast: &Ast) -> Vec<Diagnostic> {
    match ast.clean {
        true => read(kind, ast.source()).err().unwrap_or_default(),
        false => vec![],
    }
}

impl<'a> Reader<'a> {
    fn preset(&mut self, kind: Kind) -> Option<Preset<'a>> {
        let all: Vec<_> = self.tree.children(self.tree.root()).collect();
        let block = all.first().filter(|&&id| self.tree.kind(id) == N::Layout).and_then(|&id| self.tree.children(id).next());
        let parts: Vec<_> = block.map_or(vec![], |id| self.tree.children(id).collect());
        let is_it = parts.first().is_some_and(|&word| self.tree.text(word) == kind.word());
        let Some((block, name)) = block.filter(|_| is_it).and_then(|id| Some((id, self.tree.name_span(id)?))) else {
            // Without a name the word is all that is there of it.
            let first = all.first().map_or(Span::default(), |&id| self.tree.span(id));
            let line = self.tree.source_of(first).lines().next().map_or(0, str::len);
            self.wrong(Span { end: first.start + line, ..first }, kind.form());
            return None;
        };
        if let Some(&more) = all.get(1) {
            self.wrong(self.tree.span(more), kind.form());
        }
        let base = match parts[..] {
            [_, base, _] => {
                let base = self.dotted(self.tree.span(base));
                let is_one = base.text.split_once('.').is_some_and(|(root, name)| root == kind.list() && !name.contains('.'));
                if !is_one {
                    let last = base.text.rsplit('.').next().unwrap_or_default();
                    let message = format!("Expected the base {} after `:`, for example `{}.{last}`.", kind.noun(), kind.list());
                    self.wrong(base.span, message);
                }
                Some(base)
            }
            _ => None,
        };
        let fields = self.entries(self.tree.children(block).last()?);
        Some(Preset { name: self.name(name), base, fields })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Value;

    #[test]
    fn a_preset_has_a_name_a_base_and_fields() {
        let text = "// Rain.\nenvironment Storm /* the big one */ : environments.overcast\n{\n    fog: { density: 0.05, color: (1, 0, 0) },\n    time_of_day: 18.5,\n}\n";
        let preset = read(Kind::Environment, text).unwrap();
        assert_eq!((&*preset.name.text, preset.base.as_ref().map(|base| &*base.text)), ("Storm", Some("environments.overcast")));
        assert_eq!(preset.fields.iter().map(|field| &*field.key).collect::<Vec<_>>(), ["fog", "time_of_day"]);
        let Value::Block(fog) = &preset.fields[0].item.value else { panic!("{:?}", preset.fields[0]) };
        assert_eq!(fog.iter().map(|field| &*field.key).collect::<Vec<_>>(), ["density", "color"]);
        let preset = read(Kind::Environment, "\u{feff}environment Noon { }").unwrap();
        assert_eq!((&*preset.name.text, preset.base, preset.fields.len()), ("Noon", None, 0));
    }

    #[test]
    fn a_wrong_preset_says_where_and_how() {
        for (text, place, says) in [
            ("", "", "A preset file must contain a single named block, for example"),
            ("environment { }", "environment { }", "A preset file must contain a single named block, for example"),
            ("storm { fog: { density: 1 } }", "storm { fog: { density: 1 } }", "A preset file must contain a single named block, for example"),
            ("func main() { }", "func main() { }", "A preset file must contain a single named block, for example"),
            ("// Fog.\nfog: { density: 1 }\nwind: { }", "fog: { density: 1 }", "A preset file must contain a single named block, for example"),
            ("environment Storm { }\nenvironment Rain { }", "environment Rain { }", "must contain a single named block"),
            ("environment Storm: overcast { }", "overcast", "for example `environments.overcast`"),
            ("environment Storm: prefabs.overcast { }", "prefabs.overcast", "for example `environments.overcast`"),
            ("environment Storm { fog.density: 0.4 }", "fog.density", "fog: { density: 0.4 }"),
            ("environment Storm { fog: { density: 1, density: 2 } }", "density", "Duplicate"),
        ] {
            let wrong = read(Kind::Environment, text).expect_err(text);
            assert_eq!(wrong.len(), 1, "{text}: {wrong:?}");
            assert_eq!(wrong[0].span.text(text), Some(place), "{text}");
            assert!(wrong[0].message.contains(says), "{text}: {}", wrong[0].message);
        }
        for (text, says) in [
            ("environment Brick { }", "A material file must contain a single named block, for example `material Brick { roughness: 0.9 }`."),
            ("material Brick: brick { }", "Expected the base material after `:`, for example `materials.brick`."),
            ("material Brick: environments.brick { }", "Expected the base material after `:`, for example `materials.brick`."),
        ] {
            let wrong = read(Kind::Material, text).expect_err(text);
            assert_eq!(wrong.iter().map(|one| &*one.message).collect::<Vec<_>>(), [says], "{text}");
        }
        let preset = read(Kind::Material, "material WetBrick: materials.brick { roughness: 0.2, coat: { strength: 1 } }").unwrap();
        assert_eq!((preset.base.map(|base| base.text.into_owned()), preset.fields.len()), (Some("materials.brick".into()), 2));
        // Only a layout and a preset have something behind a `:` there.
        assert!(crate::parse("panel Storm: big.one { }", Default::default()).errors.iter().any(|one| one.code == "P004"));
    }
}
