//! Files that hold data and no code: one word that says what it is, and a block with entries.
//!
//! ```hor
//! // The keys of the terminal.
//! keys {
//!     new_tab: "Ctrl+Shift+T",
//!     "a name with spaces": [1, 2.5, 90deg],
//!     color: (0.1, 0.5, 0.5, 1),
//!     inner: { shown: true, base: null },
//! }
//! ```
//!
//! Values are written as in a scene. Nothing is worked out in such a file, so whoever reads it needs no compiler.

use crate::{Ast, Diagnostic, NodeId, NodeKind as N, Span, Tree, parse_document, spoken, unquote};
use std::{borrow::Cow, collections::HashSet};

/// A file with data, as [`read`] gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Data<'a> {
    /// The word in front of the block, such as `keys`.
    pub kind: &'a str,
    pub kind_span: Span,
    /// The block with its braces.
    pub span: Span,
    pub entries: Vec<Entry<'a>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry<'a> {
    /// Without the quotes that it may have.
    pub key: Cow<'a, str>,
    pub key_span: Span,
    pub item: Item<'a>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item<'a> {
    pub value: Value<'a>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value<'a> {
    Null,
    Bool(bool),
    Number(Number<'a>),
    Text(String),
    /// A name of something else, such as `ranged` or `prefabs.coin`. Only who reads the file knows whether it is right.
    Name(&'a str),
    /// `(1, 2)`
    Vector(Vec<Item<'a>>),
    List(Vec<Item<'a>>),
    Block(Vec<Entry<'a>>),
}

/// A number with the digits it was written with, so that none gets lost.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Number<'a> {
    pub is_negative: bool,
    /// `1_000`, `2.5`, `0xff00ff`
    pub digits: &'a str,
    /// `deg`, `ms`, `%`, or nothing.
    pub unit: &'a str,
}

impl Number<'_> {
    pub fn value(&self) -> f64 {
        let digits = self.digits.replace('_', "");
        let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16).map(|n| n as f64).ok(),
            None => digits.parse().ok(),
        };
        // The lexer has let only numbers through.
        let value = value.unwrap_or(f64::NAN);
        if self.is_negative { -value } else { value }
    }
}

/// Whether the file is one with data, by how it looks. It may still have mistakes that [`read`] tells of.
pub fn is_data(ast: &Ast) -> bool {
    let [only] = ast.nodes[ast.root].children[..] else { return false };
    let Some(&block) = ast.nodes[only].children.first() else { return false };
    let kind = ast.nodes[block].children.first().map(|&id| &ast.nodes[id]);
    // A part of a layout has a large letter, `Panel { }`, and may have a name.
    let is_word = |of: &crate::Node| of.kind == N::Name && of.span.text(ast.source()).is_some_and(|text| text.starts_with(|c: char| c.is_lowercase()));
    ast.nodes[only].kind == N::Layout && ast.nodes[block].kind == N::Construction && ast.nodes[block].name.is_none() && kind.is_some_and(is_word)
}

/// Reads a file with data. What is wrong with it is said as in a script, with its places.
pub fn read(source: &str) -> Result<Data<'_>, Vec<Diagnostic>> {
    let tree = parse_document(source)?;
    let mut reader = Reader { tree, errors: vec![] };
    let data = reader.file();
    match data {
        Some(data) if reader.errors.is_empty() => Ok(data),
        _ => Err(reader.errors),
    }
}

/// Reads one entry of `project.hor`, whose value is a block with data. `None` if the project has no such entry.
pub fn read_of_project<'a>(source: &'a str, key: &str) -> Result<Option<Data<'a>>, Vec<Diagnostic>> {
    let tree = parse_document(source)?;
    let mut reader = Reader { tree, errors: vec![] };
    let data = reader.of_project(key);
    if reader.errors.is_empty() { Ok(data) } else { Err(reader.errors) }
}

/// What is wrong in a file with data beside its syntax, of which the parser has told already.
pub fn mistakes(ast: &Ast) -> Vec<Diagnostic> {
    match ast.clean {
        true => read(ast.source()).err().unwrap_or_default(),
        false => vec![],
    }
}

struct Reader<'a> {
    tree: Tree<'a>,
    errors: Vec<Diagnostic>,
}

impl<'a> Reader<'a> {
    fn wrong(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(Diagnostic::new("P004", span, message));
    }

    fn file(&mut self) -> Option<Data<'a>> {
        const FORM: &str = "A file with data has one block, such as `settings { size: 2 }`, and nothing beside it";
        let root = self.tree.root();
        let all: Vec<_> = self.tree.children(root).collect();
        let first = all.first().copied();
        let block = first.filter(|&id| self.tree.kind(id) == N::Layout).and_then(|id| self.tree.children(id).next());
        let block = block.filter(|&id| self.tree.kind(id) == N::Construction && self.tree.name_span(id).is_none());
        let kind = |id| self.tree.children(id).next().filter(|&kind| self.tree.kind(kind) == N::Name);
        let Some((block, name)) = block.and_then(|id| Some((id, self.tree.span(kind(id)?)))) else {
            self.wrong(first.map_or(Span::default(), |id| self.tree.span(id)), FORM);
            return None;
        };
        if let Some(&more) = all.get(1) {
            self.wrong(self.tree.span(more), FORM);
        }
        let body = self.tree.children(block).last()?;
        Some(Data {
            kind: self.tree.source_of(name),
            kind_span: name,
            span: self.tree.span(body),
            entries: self.entries(body),
        })
    }

    fn of_project(&mut self, key: &str) -> Option<Data<'a>> {
        let tree = &self.tree;
        let project = tree.children(tree.root()).find(|&id| tree.kind(id) == N::Project)?;
        let body = tree.children(project).last()?;
        let is_it = |id: &NodeId| tree.name_span(*id).is_some_and(|name| spoken(tree.source_of(name)) == key);
        let entry = tree.children(body).find(is_it)?;
        let kind_span = tree.name_span(entry)?;
        let kind = tree.source_of(kind_span);
        let value = tree.children(entry).last()?;
        let span = tree.span(value);
        match self.item(value)?.value {
            Value::Block(entries) => Some(Data { kind, kind_span, span, entries }),
            _ => {
                self.wrong(span, format!("'{key}' is a block, `{key}: {{ … }}`"));
                None
            }
        }
    }

    fn entries(&mut self, body: NodeId) -> Vec<Entry<'a>> {
        let children: Vec<_> = self.tree.children(body).collect();
        let mut keys = HashSet::new();
        let mut entries = Vec::with_capacity(children.len());
        for id in children {
            let span = self.tree.span(id);
            let entry = (self.tree.kind(id) == N::Property).then(|| self.tree.name_span(id).zip(self.tree.children(id).last()));
            let Some(Some((key_span, value))) = entry else {
                self.wrong(span, "Data is made of entries such as `size: 2`");
                continue;
            };
            let written = self.tree.source_of(key_span);
            // The parser calls `a.b` by its first name.
            let behind = self.tree.source_of(Span::new(key_span.end, self.tree.span(value).start));
            if behind.trim_start().starts_with('.') {
                let rest = behind.split_once(':').map_or(behind, |(rest, _)| rest).trim_end();
                self.wrong(Span::new(key_span.start, key_span.end + rest.len()), "A name with a dot stands in quotes here");
            }
            let key = spoken(written);
            if !keys.insert(key.clone()) {
                self.wrong(key_span, format!("There is an entry '{key}' already"));
            }
            if let Some(item) = self.item(value) {
                entries.push(Entry { key, key_span, item });
            }
        }
        entries
    }

    fn item(&mut self, id: NodeId) -> Option<Item<'a>> {
        let (kind, span, text) = (self.tree.kind(id), self.tree.span(id), self.tree.text(id));
        let children: Vec<_> = self.tree.children(id).collect();
        let value = match kind {
            N::Literal => match text {
                "null" => Some(Value::Null),
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ if text.starts_with('"') => unquote(text).map(Value::Text),
                _ => number(text, false).map(Value::Number),
            },
            N::Unary if text.starts_with('-') => {
                let of = self.tree.text(children[0]);
                number(of, true).map(Value::Number)
            }
            N::Name | N::Member if text.split('.').all(is_word) => Some(Value::Name(text)),
            // What is wrong inside is said there.
            N::Tuple => Some(Value::Vector(self.items(children)?)),
            N::List => Some(Value::List(self.items(children)?)),
            N::Object => {
                let body = children.last().copied().filter(|&id| self.tree.kind(id) == N::Body);
                // An empty one may have no body of its own.
                Some(Value::Block(self.entries(body.unwrap_or(id))))
            }
            N::Body => Some(Value::Block(self.entries(id))),
            _ => None,
        };
        if value.is_none() {
            self.wrong(span, "Data is written out. Nothing is worked out here, and nothing is called");
        }
        Some(Item { value: value?, span })
    }

    fn items(&mut self, all: Vec<NodeId>) -> Option<Vec<Item<'a>>> {
        all.into_iter().map(|id| self.item(id)).collect()
    }
}

fn is_word(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|ch| ch.is_alphanumeric() || ch == '_')
}

/// `text` is a literal of the lexer, or something that no data has.
fn number(text: &str, is_negative: bool) -> Option<Number<'_>> {
    if !text.starts_with(|ch: char| ch.is_ascii_digit()) {
        return None;
    }
    if text.starts_with("0x") || text.starts_with("0X") {
        return Some(Number { is_negative, digits: text, unit: "" });
    }
    // `1e5` has a letter that is none of a unit, and `1em` the other way round.
    let exponent = |at: usize| {
        let rest = text[at + 1..].trim_start_matches(['+', '-']);
        rest.starts_with(|ch: char| ch.is_ascii_digit())
    };
    let mut end = text.len();
    for (at, ch) in text.char_indices() {
        let goes_on = ch.is_ascii_digit()
            || matches!(ch, '.' | '_')
            || matches!(ch, 'e' | 'E') && exponent(at)
            || matches!(ch, '+' | '-') && text[..at].ends_with(['e', 'E']);
        if !goes_on {
            end = at;
            break;
        }
    }
    let (digits, unit) = text.split_at(end);
    // A version and a size, `1.2.3` and `320x240`, are no numbers.
    let is_number = digits.matches('.').count() < 2 && matches!(unit, "" | "deg" | "ms" | "s" | "fr" | "px" | "pt" | "em" | "%");
    is_number.then_some(Number { is_negative, digits, unit })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong(source: &str) -> Vec<(String, String)> {
        let found = read(source).expect_err(source);
        found.into_iter().map(|d| (d.span.text(source).unwrap().to_owned(), d.message)).collect()
    }

    #[test]
    fn a_file_is_one_block_with_values() {
        let source = "// The keys.\nkeys {\n    /// One.\n    a: \"x\\n\", \"b c\": [1, -2.5, 90deg], at: (1_000, 0xff),\n    \
                      in: { shown: true, none: null, empty: {} }, kind: ranged, of: prefabs.coin, big: 1e-7,\n}\n";
        let data = read(source).unwrap();
        assert_eq!((data.kind, data.entries.len()), ("keys", 7));
        let keys: Vec<_> = data.entries.iter().map(|entry| &*entry.key).collect();
        assert_eq!(keys, ["a", "b c", "at", "in", "kind", "of", "big"]);
        let value = |at: usize| &data.entries[at].item.value;
        let numbers = |items: &[Item]| -> Vec<(f64, String)> {
            let one = |item: &Item| match item.value {
                Value::Number(number) => (number.value(), number.unit.to_owned()),
                _ => panic!("{item:?}"),
            };
            items.iter().map(one).collect()
        };
        assert_eq!(*value(0), Value::Text("x\n".into()));
        let Value::List(list) = value(1) else { panic!() };
        assert_eq!(numbers(list), [(1.0, "".into()), (-2.5, "".into()), (90.0, "deg".into())]);
        let Value::Vector(at) = value(2) else { panic!() };
        assert_eq!(numbers(at), [(1000.0, "".into()), (255.0, "".into())]);
        let Value::Block(inner) = value(3) else { panic!() };
        let inner: Vec<_> = inner.iter().map(|entry| (&*entry.key, &entry.item.value)).collect();
        assert_eq!(inner, [("shown", &Value::Bool(true)), ("none", &Value::Null), ("empty", &Value::Block(vec![]))]);
        assert_eq!((value(4), value(5)), (&Value::Name("ranged"), &Value::Name("prefabs.coin")));
        assert_eq!(numbers(std::slice::from_ref(&data.entries[6].item)), [(1e-7, "".into())]);
        // The places are those of the text, so that an editor can put a new value there.
        assert_eq!(data.entries[1].item.span.text(source), Some("[1, -2.5, 90deg]"));
        assert_eq!(data.entries[1].key_span.text(source), Some("\"b c\""));
    }

    #[test]
    fn nothing_is_worked_out_in_data() {
        for (source, place) in [
            ("keys { a: 1 + 2 }", "1 + 2"),
            ("keys { a: size(2) }", "size(2)"),
            ("keys { a: [1, x => 2] }", "x => 2"),
            ("keys { a: $\"{b}\" }", "$\"{b}\""),
            ("keys { a: 1.2.3 }", "1.2.3"),
            ("keys { a }", "a"),
            ("keys { a.b: 1 }", "a.b"),
            ("keys { a: 1, \"a\": 2 }", "\"a\""),
            ("keys { a: 1 }\nmore { b: 2 }", "more { b: 2 }"),
            ("keys { a: 1 }\nfunc f() {}", "func f() {}"),
            ("let keys = { a: 1 };", "let keys = { a: 1 };"),
        ] {
            let found = wrong(source);
            assert_eq!((found.len(), &*found[0].0), (1, place), "{source} {found:?}");
        }
        assert!(!wrong("").is_empty());
        assert!(!wrong("keys { a: 1").is_empty());
    }

    #[test]
    fn a_project_has_blocks_of_data_as_well() {
        let source = "project {\n    name: \"a\",\n    version: 1.0.0,\n    keys: { a: 1 },\n    level: 2,\n    sum: { a: 1 + 2 },\n}\n";
        let data = read_of_project(source, "keys").unwrap().expect("the keys");
        assert_eq!((data.kind, data.entries.len(), data.span.text(source)), ("keys", 1, Some("{ a: 1 }")));
        assert_eq!(read_of_project(source, "locks"), Ok(None));
        for (key, place) in [("level", "2"), ("sum", "1 + 2")] {
            let wrong = read_of_project(source, key).unwrap_err();
            assert_eq!((wrong.len(), wrong[0].span.text(source)), (1, Some(place)));
        }
    }

    #[test]
    fn a_file_with_data_is_told_from_a_script() {
        let is = |source: &str| is_data(&crate::parse(source, Default::default()).ast);
        assert!(is("// Keys.\nkeys {\n    a: 1,\n}\n") && is("keys {}"));
        assert!(!is("") && !is("let a = { b: 1 };") && !is("func f() {}") && !is("keys { a: 1 }\nlet b = 1;"));
        assert!(!is("project { name: \"a\" }") && !is("scene 2d\nentity A {}\n"));
    }

    #[test]
    fn the_formatter_knows_data() {
        let source = "keys { a: 1,\n  // Two.\n  \"b c\": (1,2) }";
        let formatted = crate::formatter::format_bytes(source.as_bytes()).unwrap();
        assert_eq!(formatted, "keys {\n    a: 1,\n    // Two.\n    \"b c\": (1, 2),\n}\n");
        assert_eq!(read(&formatted).unwrap().entries.len(), read(source).unwrap().entries.len());
    }
}
