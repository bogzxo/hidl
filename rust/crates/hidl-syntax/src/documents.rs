//! Scenes and prefabs: what one says, and what is wrong with it whatever else the project has.
//!
//! ```hor
//! scene 2d
//! settings { gravity: (0, -980) }
//! entity Hero: prefabs.hero {
//!     position: (0, 4),
//!     body.mass: 3,
//!     remove shadow,
//!     Sprite2D look { asset: "assets/hero.png" },
//!     entity Lamp { },
//! }
//! ```
//!
//! The game reads a document with [`read`], and the check and the editor tell the same mistakes with [`mistakes`]. So
//! what one of them takes the other takes as well.

use crate::data::{Entry, Item, Reader};
use crate::{Ast, Diagnostic, NodeId, NodeKind as N, Span, parse_document, spoken};
use std::{borrow::Cow, collections::HashMap};

/// A game reads no more of them, so that a file from somewhere can't fill the memory.
pub const MOST_ENTITIES: usize = 100_000;

pub const NO_HEADER: &str = "A document starts with 'scene 2d', 'scene 3d', 'prefab 2d' or 'prefab 3d'.";

#[derive(Clone, Debug, PartialEq)]
pub struct Document<'a> {
    pub is_prefab: bool,
    /// Whether it starts with `scene 3d` or `prefab 3d`.
    pub is_3d: bool,
    /// What stands behind `namespace`, or nothing.
    pub namespace: Cow<'a, str>,
    pub settings: Vec<Entry<'a>>,
    /// The entities at the top, of which a prefab has one.
    pub entities: Vec<Entity<'a>>,
}

/// A name without the quotes that it may have.
#[derive(Clone, Debug, PartialEq)]
pub struct Name<'a> {
    pub text: Cow<'a, str>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entity<'a> {
    pub name: Name<'a>,
    /// The prefab it is made from, `prefabs.coin` or the file of one.
    pub base: Option<Name<'a>>,
    /// What is written in it, in the order of the file.
    pub edits: Vec<Edit<'a>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Edit<'a> {
    /// `position: (0, 4)`, or with a path `body.mass: 3`.
    Field(Vec<Name<'a>>, Item<'a>),
    Component {
        /// `Sprite2D`, with its dots if it has any.
        kind: Name<'a>,
        name: Name<'a>,
        fields: Vec<Entry<'a>>,
    },
    Remove(Name<'a>),
    Child(Entity<'a>),
}

/// Reads a scene or a prefab.
///
/// # Errors
/// Everything that is wrong with it, in the order of the file.
pub fn read(source: &str) -> Result<Document<'_>, Vec<Diagnostic>> {
    let mut reader = Reader::of_document(parse_document(source)?);
    let document = reader.document();
    reader.errors.sort_by_key(|wrong| wrong.span.start);
    match document {
        Some(document) if reader.errors.is_empty() => Ok(document),
        _ => Err(reader.errors),
    }
}

/// What is wrong in a document beside its syntax, of which the parser has told already.
pub fn mistakes(ast: &Ast) -> Vec<Diagnostic> {
    match ast.clean {
        true => read(ast.source()).err().unwrap_or_default(),
        false => vec![],
    }
}

/// What is wrong with a line about `name` that stands above it.
pub fn too_early(name: &str) -> String {
    format!("'{name}' is written further down. Put this line behind it, or into it")
}

fn count(entity: &Entity) -> usize {
    let inside = entity.edits.iter().map(|edit| if let Edit::Child(child) = edit { count(child) } else { 0 });
    1 + inside.sum::<usize>()
}

/// Whether `3d` is the second word of a header.
fn is_3d(header: &str) -> bool {
    let mut rest = header.trim_start_matches(|ch: char| ch.is_alphabetic());
    loop {
        rest = rest.trim_start();
        let comment = rest.strip_prefix("//").map(|text| (text, "\n")).or(rest.strip_prefix("/*").map(|text| (text, "*/")));
        let Some((text, end)) = comment else { return rest.starts_with("3d") };
        rest = text.split_once(end).map_or("", |(_, rest)| rest);
    }
}

impl<'a> Reader<'a> {
    fn document(&mut self) -> Option<Document<'a>> {
        let all: Vec<_> = self.tree.children(self.tree.root()).collect();
        let word = |span: Span, text: &str| {
            let length = text.find(|ch: char| !ch.is_alphanumeric()).unwrap_or(text.len()).max(1);
            Span { start: span.start, end: (span.start + length).min(span.end) }
        };
        let Some(&id) = all.iter().find(|&&id| matches!(self.tree.kind(id), N::Scene | N::Prefab)) else {
            let first = all.first().map_or(Span::default(), |&id| word(self.tree.span(id), self.tree.text(id)));
            self.errors.push(Diagnostic::new("P001", first, NO_HEADER));
            return None;
        };
        let header = word(self.tree.span(id), self.tree.text(id));
        let mut document = Document {
            is_prefab: self.tree.kind(id) == N::Prefab,
            is_3d: is_3d(self.tree.text(id)),
            namespace: Cow::Borrowed(""),
            settings: vec![],
            entities: vec![],
        };
        let mut has_settings = false;
        let parts: Vec<_> = self.tree.children(id).collect();
        for part in parts {
            let span = self.tree.span(part);
            match self.tree.kind(part) {
                N::Namespace => {
                    let path = self.tree.children(part).next();
                    document.namespace = path.map_or("".into(), |path| self.dotted(self.tree.span(path)).text);
                }
                N::Entity => document.entities.extend(self.entity(part, false)),
                N::Construction => {
                    let at = word(span, self.tree.text(part));
                    if document.is_prefab {
                        self.wrong(at, "A prefab has no settings, they belong to a scene");
                    } else if has_settings {
                        self.wrong(at, "The scene has settings already. Put these into them");
                    } else if !document.entities.is_empty() {
                        self.wrong(at, "The settings stand in front of the entities");
                    }
                    has_settings = true;
                    if let Some(body) = self.tree.children(part).last() {
                        document.settings = self.entries(body);
                    }
                }
                _ => {}
            }
        }
        match (document.is_prefab, &document.entities[..]) {
            (true, []) => self.wrong(header, "A prefab has an entity at its top, as in `entity Coin { }`"),
            (true, [first, more @ ..]) => {
                for entity in more {
                    let (name, first) = (&entity.name.text, &first.name.text);
                    let message = format!("A prefab has one entity at its top, and '{name}' is another one. Put it below '{first}', between its braces");
                    self.errors.push(Diagnostic::new("P004", entity.name.span, message));
                }
            }
            _ => {}
        }
        if document.entities.iter().map(count).sum::<usize>() > MOST_ENTITIES {
            self.wrong(header, format!("A document has at most {MOST_ENTITIES} entities"));
        }
        Some(document)
    }

    pub(crate) fn name(&self, span: Span) -> Name<'a> {
        Name { text: spoken(self.tree.source_of(span)), span }
    }

    /// The names of `Arm."left hand".position`, each with its place.
    fn path(&self, span: Span) -> Vec<Name<'a>> {
        let text = self.tree.source_of(span);
        let (mut names, mut at) = (vec![], 0);
        while let Some(first) = text[at..].chars().next() {
            let rest = &text[at..];
            let mut is_escaped = false;
            let length = match first {
                '"' => rest[1..].find(|ch| {
                    let ends = ch == '"' && !is_escaped;
                    is_escaped = ch == '\\' && !is_escaped;
                    ends
                }),
                _ => rest.find(|ch: char| !ch.is_alphanumeric() && ch != '_').or(Some(rest.len())),
            };
            let length = length.map_or(rest.len(), |length| if first == '"' { length + 2 } else { length });
            if length == 0 {
                at += first.len_utf8();
                continue;
            }
            names.push(self.name(Span::new(span.start + at, span.start + at + length)));
            at += length;
        }
        names
    }

    /// `prefabs.coin`, as one name.
    pub(crate) fn dotted(&self, span: Span) -> Name<'a> {
        let text = match &self.path(span)[..] {
            [only] => only.text.clone(),
            names => names.iter().map(|name| &*name.text).collect::<Vec<_>>().join(".").into(),
        };
        Name { text, span }
    }

    /// `has_more` says that a prefab gives the entity something, whether it is made from one or stands in one that is.
    fn entity(&mut self, id: NodeId, has_more: bool) -> Option<Entity<'a>> {
        let name = self.name(self.tree.name_span(id)?);
        let parts: Vec<_> = self.tree.children(id).collect();
        let body = parts.last().copied().filter(|&body| self.tree.kind(body) == N::Body)?;
        let base = parts.iter().find(|&&part| matches!(self.tree.kind(part), N::Path | N::Literal));
        let base = base.map(|&base| self.dotted(self.tree.span(base)));
        let has_more = has_more || base.is_some();
        let written: Vec<_> = self.tree.children(body).collect();
        let edits: Vec<_> = written.into_iter().filter_map(|id| self.edit(id, has_more)).collect();
        self.in_order(&edits, has_more);
        Some(Entity { name, base, edits })
    }

    fn edit(&mut self, id: NodeId, has_more: bool) -> Option<Edit<'a>> {
        let children: Vec<_> = self.tree.children(id).collect();
        match self.tree.kind(id) {
            N::Entity => self.entity(id, has_more).map(Edit::Child),
            N::Remove => Some(Edit::Remove(self.name(self.tree.name_span(id)?))),
            N::Property => {
                let path = match children[..] {
                    [path, _] => self.path(self.tree.span(path)),
                    _ => vec![self.name(self.tree.name_span(id)?)],
                };
                // `mind: Mind { fear: 3 }`, which is read as what it was meant to be.
                if let ([name], N::Construction) = (&path[..], self.tree.kind(*children.last()?)) {
                    let made: Vec<_> = self.tree.children(*children.last()?).collect();
                    let kind = self.dotted(self.tree.span(*made.first()?));
                    self.wrong(self.tree.span(id), format!("The type of a component comes first, as in `{} {} {{ }}`.", kind.text, name.text));
                    return Some(Edit::Component { kind, name: name.clone(), fields: self.entries(*made.last()?) });
                }
                Some(Edit::Field(path, self.item(*children.last()?)?))
            }
            N::Construction => {
                let (head, body) = (*children.first()?, *children.last()?);
                let kind = self.dotted(self.tree.span(head));
                let Some(name) = self.tree.name_span(id) else {
                    self.wrong(kind.span, format!("A component needs a name, such as `{} part {{ }}`.", kind.text));
                    return None;
                };
                Some(Edit::Component { kind, name: self.name(name), fields: self.entries(body) })
            }
            // `Mind(fear: 3)`, as something new is made in a script. A small word is a field that lacks its `:`.
            N::Call if self.tree.text(id).starts_with(char::is_uppercase) => {
                let made = self.dotted(self.tree.span(*children.first()?));
                let ty = made.text.rsplit('.').next().unwrap_or_default();
                let message = format!("A component has a name, and its values stand in braces, as in `{ty} part {{ }}`.");
                self.wrong(self.tree.span(id), message);
                None
            }
            _ => {
                self.wrong(self.tree.span(id), "Expected `name: value`, a component with a name, or an entity.");
                None
            }
        }
    }

    /// The game does what an entity says from the first line to the last. A line about something that only a later one
    /// makes has nothing to work on. With `has_more` it may be there from the prefab, which only the project tells.
    fn in_order(&mut self, edits: &[Edit<'a>], has_more: bool) {
        let (mut made, mut said, mut gone) = (HashMap::new(), HashMap::new(), HashMap::new());
        for (at, edit) in edits.iter().enumerate() {
            if let Edit::Component { name, .. } | Edit::Child(Entity { name, .. }) = edit {
                made.entry(&*name.text).or_insert(at);
            }
        }
        for (at, edit) in edits.iter().enumerate() {
            match edit {
                Edit::Field(path, _) => {
                    let Some((first, last)) = path.first().zip(path.last()) else { continue };
                    let span = Span { start: first.span.start, end: last.span.end };
                    let whole: Vec<_> = path.iter().map(|name| &*name.text).collect();
                    if !has_more && path.len() > 1 && made.get(&*first.text).is_some_and(|&place| place > at) {
                        self.wrong(span, too_early(&first.text));
                    }
                    if said.insert(whole, at).is_some() {
                        self.twice(span);
                    }
                }
                Edit::Remove(name) => {
                    if made.get(&*name.text).is_some_and(|&place| place < at) {
                        self.wrong(name.span, format!("'{}' is written above and taken away here. Leave one of the two out", name.text));
                    }
                    if gone.insert(&*name.text, at).is_some() {
                        self.twice(name.span);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Value;

    fn wrong(source: &str) -> Vec<String> {
        let found = read(source).expect_err(source);
        let line = |at: usize| source[..at].matches('\n').count() + 1;
        found.iter().map(|one| format!("{} {} {}", line(one.span.start), one.span.text(source).unwrap(), one.message)).collect()
    }

    #[test]
    fn a_scene_says_what_is_written_in_it() {
        let source = "// The first one.\nscene /* flat */ 3d\nnamespace Game.Rooms;\nsettings { tick_rate: 1_000 }\n\
            entity \"Big hall\": prefabs.hall {\n    position: (0, 1.5, -2),\n    Arm.\"left hand\".mass: 3,\n    remove lamp,\n    \
            Game.Door door { width: 2, tint: 0xff8000 },\n    entity Stool: \"props/stool.prefab.hor\" { },\n}\nentity Other { }\n";
        let scene = read(source).unwrap();
        assert!(scene.is_3d && !scene.is_prefab);
        assert_eq!(scene.namespace, "Game.Rooms");
        assert!(matches!(&scene.settings[0].item.value, Value::Number(number) if number.value() == 1000.0));
        let [hall, other] = &scene.entities[..] else { panic!("{scene:?}") };
        assert_eq!((&*hall.name.text, &*hall.base.as_ref().unwrap().text, &*other.name.text), ("Big hall", "prefabs.hall", "Other"));
        let [Edit::Field(at, _), Edit::Field(mass, _), Edit::Remove(lamp), Edit::Component { kind, name, fields }, Edit::Child(stool)] = &hall.edits[..] else {
            panic!("{hall:?}")
        };
        let texts = |path: &[Name]| path.iter().map(|name| name.text.to_string()).collect::<Vec<_>>();
        assert_eq!((texts(at), texts(mass)), (vec!["position".to_owned()], vec!["Arm".into(), "left hand".into(), "mass".into()]));
        assert_eq!((&*lamp.text, &*kind.text, &*name.text, fields.len()), ("lamp", "Game.Door", "door", 2));
        assert_eq!(stool.base.as_ref().unwrap().text, "props/stool.prefab.hor");
        assert!(!read("prefab 2d // not 3d\nentity A { }").unwrap().is_3d);
    }

    #[test]
    fn a_prefab_has_one_entity_at_its_top() {
        assert_eq!(
            wrong("prefab 2d\nentity Coin { }\nentity Shine { }\nentity Light { }"),
            [
                "3 Shine A prefab has one entity at its top, and 'Shine' is another one. Put it below 'Coin', between its braces",
                "4 Light A prefab has one entity at its top, and 'Light' is another one. Put it below 'Coin', between its braces",
            ]
        );
        assert_eq!(wrong("prefab 3d\n"), ["1 prefab A prefab has an entity at its top, as in `entity Coin { }`"]);
        assert_eq!(wrong("prefab 2d\nsettings { a: 1 }\nentity A { }"), ["2 settings A prefab has no settings, they belong to a scene"]);
        assert!(read("scene 2d\n").unwrap().entities.is_empty());
    }

    #[test]
    fn what_no_game_can_read_is_told_with_its_place() {
        let scene = |inside: &str| wrong(&format!("scene 2d\nentity A {{\n{inside}\n}}"));
        for (inside, wanted) in [
            ("mind.fear: 3,\nMind mind { }", "3 mind.fear 'mind' is written further down. Put this line behind it, or into it"),
            ("Mind mind { },\nremove mind", "4 mind 'mind' is written above and taken away here. Leave one of the two out"),
            ("remove mind,\nremove mind", "4 mind 'mind' is there twice."),
            ("position: (1, 2),\nposition: (1, 2)", "4 position 'position' is there twice."),
            ("Mind mind { a: { b: 1, b: 2 } }", "3 b 'b' is there twice."),
            ("Mind mind { a: (1, 2, 3, 4, 5) }", "3 (1, 2, 3, 4, 5) A vector is made of two to four numbers."),
            ("Mind mind { a: (1, 1e39) }", "3 (1, 1e39) 1e39 is too large, a number goes up to about 3.4e38."),
            ("Mind mind { a: (1deg, 2) }", "3 (1deg, 2) A vector is made of plain numbers, and this is an angle. Write the degrees without `deg`."),
            ("Mind mind { a: (1, b) }", "3 (1, b) A vector is made of two to four numbers."),
            ("Mind mind { a: 1e999 }", "3 1e999 This number is too large."),
            ("Mind mind { a: 2 + 2 }", "3 2 + 2 A document has plain values only: numbers, texts, names, lists and vectors."),
            ("Mind mind { a }", "3 a Expected `name: value`."),
            ("Mind { a: 1 }", "3 Mind A component needs a name, such as `Mind part { }`."),
            ("mind", "3 mind Expected `name: value`, a component with a name, or an entity."),
            ("mind: Mind { a: 1 }", "3 mind: Mind { a: 1 } The type of a component comes first, as in `Mind mind { }`."),
            ("mind: Mind { },\nmind.fear: 3", "3 mind: Mind { } The type of a component comes first, as in `Mind mind { }`."),
            ("position (1, 2)", "3 position (1, 2) Expected `name: value`, a component with a name, or an entity."),
            ("Mind(a: 1)", "3 Mind(a: 1) A component has a name, and its values stand in braces, as in `Mind part { }`."),
        ] {
            assert_eq!(scene(inside), [wanted], "{inside}");
        }
        let made = |of: &str| format!("scene 2d\nentity A: prefabs.a {{ {of} }}");
        assert!(read(&made("mind.fear: 3, Mind mind { }")).is_ok(), "it can be there from the prefab");
        assert!(read(&made("entity B { mind.fear: 3, Mind mind { } }")).is_ok());
        assert_eq!(wrong("scene 2d\nentity A { }\nsettings { a: 1 }"), ["3 settings The settings stand in front of the entities"]);
        assert_eq!(wrong("scene 2d\nsettings { a: 1 }\nsettings { b: 1 }"), ["3 settings The scene has settings already. Put these into them"]);
        assert_eq!(wrong("func main() { }"), [format!("1 func {NO_HEADER}")]);
        assert_eq!(wrong(""), [format!("1  {NO_HEADER}")]);
    }
}
