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

use crate::tree::parse_with_mistakes;
use crate::{Ast, Diagnostic, NodeId, NodeKind as N, Span, Tree, formatter, parse_document, spoken, unquote};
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
    let mut reader = Reader::new(tree);
    let data = reader.file();
    match data {
        Some(data) if reader.errors.is_empty() => Ok(data),
        _ => Err(reader.errors),
    }
}

/// Reads what it can of a file with data, and says what is wrong in the rest.
///
/// A value that no data has costs its own entry. Behind a wrong bracket or comma nothing is taken, because it could
/// stand in the wrong block.
pub fn read_some(source: &str) -> (Option<Data<'_>>, Vec<Diagnostic>) {
    some_of(source, source, Reader::file)
}

/// [`read_some`] for a file as Hex wrote them before, `let settings = { … };` with the `name` `settings`. Without one of
/// that name each `let` of the file is an entry. `vec(1, 2)` counts as `(1, 2)`, `\u001b` in a text as `\u{1b}`, and
/// `#define dusk` above it says nothing.
pub fn read_declared<'a>(source: &'a str, name: &'a str) -> (Option<Data<'a>>, Vec<Diagnostic>) {
    some_of(source, &as_today(source), |reader| reader.declared(name))
}

/// The lines with `#define` above everything else, each with its end.
fn defines(source: &str) -> impl Iterator<Item = Span> + '_ {
    let mut at = 0;
    let lines = source.split_inclusive('\n').map(move |line| {
        at += line.len();
        (line.trim_start_matches('\u{feff}').trim_start(), Span { start: at - line.len(), end: at })
    });
    let above = lines.take_while(|(line, _)| line.is_empty() || line.starts_with("//") || line.starts_with('#'));
    above.filter(|(line, _)| line.starts_with("#define ")).map(|(_, span)| span)
}

/// The characters written `\u001b`, each with the way to write it today, `\u{1b}`.
fn old_escapes(source: &str) -> Vec<(Span, String)> {
    let bytes = source.as_bytes();
    let unit = |at: usize| {
        let digits = source.get(at + 2..at + 6).filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
        bytes[at..].starts_with(b"\\u").then(|| u32::from_str_radix(digits, 16).ok())?
    };
    let (mut at, mut found) = (0, vec![]);
    while let Some(next) = bytes.get(at..).and_then(|rest| memchr::memchr(b'\\', rest)) {
        let start = at + next;
        let Some(mut code) = unit(start) else {
            // What stands behind it belongs to it, `\\` as well.
            at = start + 2;
            continue;
        };
        at = start + 6;
        // One character can be written as two halves.
        if (0xd800..0xdc00).contains(&code)
            && let Some(low) = unit(at).filter(|low| (0xdc00..0xe000).contains(low))
        {
            code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
            at += 6;
        }
        let ch = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
        found.push((Span::new(start, at), format!("\\u{{{:x}}}", u32::from(ch))));
    }
    found
}

/// `source` with blanks in the place of these lines and letters in the place of these characters, so that everything
/// else stays where it is.
fn as_today(source: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(source);
    for line in defines(source) {
        let blanks: String = source[line.start..line.end].bytes().map(|byte| if byte == b'\n' { '\n' } else { ' ' }).collect();
        text.to_mut().replace_range(line.start..line.end, &blanks);
    }
    for (Span { start, end }, _) in old_escapes(source) {
        text.to_mut().replace_range(start..end, &"_".repeat(end - start));
    }
    text
}

fn some_of<'a>(
    source: &'a str,
    counts: &str,
    read: impl FnOnce(&mut Reader<'a>) -> Option<Data<'a>>,
) -> (Option<Data<'a>>, Vec<Diagnostic>) {
    let (tree, mut wrong) = parse_with_mistakes(source, counts);
    let mut reader = Reader::new(tree);
    let mut data = read(&mut reader);
    if reader.is_declared {
        // The parser tells of the word in `vec(1, 2)`, which belongs to this form.
        wrong.retain(|one| one.code != "P007" || one.span.text(source) != Some("vec"));
    }
    let Some(first) = wrong.iter().map(|one| one.span.start).min() else {
        return (data, reader.errors);
    };
    let mut end = first;
    if let Some(data) = &mut data {
        // A bracket that is missing is told where the file ends, and what is in the wrong block then can only be seen.
        let is_open = source[first.min(source.len())..].chars().all(|ch| ch.is_whitespace() || "}]);,".contains(ch));
        // The parts of a file without a block around them are in none.
        let outer = margin(source, data.kind_span.start).filter(|_| data.kind_span.start < data.span.start);
        let mut is_known = true;
        let deeper = is_open.then(|| not_deeper(source, &data.entries, outer, &mut is_known));
        end = match deeper {
            Some(Some(at)) => at.min(first),
            Some(None) if !is_known && wrong.iter().any(|one| one.code == "P001") => 0,
            _ => first,
        };
        cut(source, &mut data.entries, end);
    }
    wrong.extend(reader.errors.into_iter().filter(|one| one.span.end <= end));
    (data, wrong)
}

/// How far the line at `at` is moved in, if nothing else stands in front of it.
fn margin(source: &str, at: usize) -> Option<usize> {
    let line = source[..at].rfind('\n').map_or(0, |end| end + 1);
    let before = &source[line..at];
    let before = before.strip_suffix("let ").or_else(|| before.strip_suffix("const ")).unwrap_or(before);
    before.trim().is_empty().then_some(before.len())
}

/// Where the first entry stands that is moved in no further than the block it is in. Nothing `is_known` of one that
/// shares its line with the start of a block that goes on below, or with another entry.
fn not_deeper(source: &str, entries: &[Entry], outer: Option<usize>, is_known: &mut bool) -> Option<usize> {
    entries.iter().find_map(|entry| {
        let own = margin(source, entry.key_span.start);
        *is_known &= own.is_some();
        if own.zip(outer).is_some_and(|(own, outer)| own <= outer) {
            return Some(entry.key_span.start);
        }
        match &entry.item.value {
            Value::Block(inner) if entry.item.span.text(source).is_some_and(|text| text.contains('\n') || !text.ends_with('}')) => {
                not_deeper(source, inner, own, is_known)
            }
            _ => None,
        }
    })
}

/// Whether every bracket in it has its other half. A list without it ends in front of the mistake that says so.
fn is_closed(source: &str, item: &Item) -> bool {
    let text = item.span.text(source).unwrap_or_default();
    let ends = |open: char, close: char| !text.starts_with(open) || text.ends_with(close);
    let inner = match &item.value {
        Value::List(items) | Value::Vector(items) => items.iter().all(|item| is_closed(source, item)),
        Value::Block(entries) => entries.iter().all(|entry| is_closed(source, &entry.item)),
        _ => return true,
    };
    inner && ends('[', ']') && ends('(', ')') && ends('{', '}')
}

/// Takes away what doesn't end before `end`.
fn cut(source: &str, entries: &mut Vec<Entry>, end: usize) {
    entries.retain_mut(|entry| {
        if entry.item.span.end <= end && is_closed(source, &entry.item) {
            return true;
        }
        match &mut entry.item.value {
            Value::Block(inner) if entry.key_span.end <= end => {
                cut(source, inner, end);
                !inner.is_empty()
            }
            _ => false,
        }
    });
}

/// `let settings = { … };` as `hex_settings { … }`, with the comments and with every value as it is written.
/// It is an error if anything in the file is no data, and also if the new text wouldn't say the same.
pub fn from_declared(source: &str, name: &str, kind: &str) -> Result<String, Vec<Diagnostic>> {
    let (old, wrong) = read_declared(source, name);
    if !wrong.is_empty() {
        return Err(wrong);
    }
    let Some(old) = old else {
        return Err(vec![Diagnostic::new("P004", Span::default(), format!("`let {name} = {{ … }};` not found"))]);
    };
    let (tree, _) = parse_with_mistakes(source, &as_today(source));
    let mut changes: Vec<(Span, String)> = defines(source).map(|line| (line, String::new())).collect();
    let all: Vec<_> = tree.children(tree.root()).collect();
    let is_one = all.len() == 1 && tree.name(all[0]).map(spoken).as_deref() == Some(name);
    for &id in &all {
        let (whole, value) = (tree.span(id), tree.children(id).last().map_or(Span::default(), |value| tree.span(value)));
        let front = match is_one {
            true => format!("{kind} "),
            false => format!("{}: ", tree.name(id).unwrap_or_default()),
        };
        changes.push((Span { start: whole.start, end: value.start }, front));
        changes.push((Span { start: value.end, end: whole.end }, if is_one { "" } else { "," }.into()));
    }
    let mut open = all;
    while let Some(id) = open.pop() {
        if let Some((name, _)) = vector_call(&tree, id) {
            changes.push((name, String::new()));
        }
        let text = (tree.kind(id) == N::Literal).then(|| tree.span(id));
        for quoted in text.into_iter().chain(tree.name_span(id)) {
            let inside = old_escapes(tree.source_of(quoted)).into_iter();
            changes.extend(inside.map(|(at, new)| (Span::new(quoted.start + at.start, quoted.start + at.end), new)));
        }
        open.extend(tree.children(id));
    }
    let mut text = replaced(source, changes);
    if !is_one {
        text = format!("{kind} {{\n{text}\n}}\n");
    }
    let text = formatter::format_bytes(text.trim_start().as_bytes()).unwrap_or(text);
    let new = read(&text)?;
    match same_entries(&old.entries, &new.entries) {
        true => Ok(text),
        false => Err(vec![Diagnostic::new("P004", old.span, "The new form would change the meaning")]),
    }
}

/// The file with another value, written `value`, for the entry that `path` names, one name for each block. An entry that
/// isn't there is added at the end of its block. It works for both forms, and everything else stays as it is.
/// `name` is what [`read_declared`] looks for.
pub fn with_entry(source: &str, name: &str, path: &[&str], value: &str) -> Result<String, Vec<Diagnostic>> {
    entry_set(source, Form::File(name), path, value)
}

/// [`with_entry`] for `project.hor`, with the path `["run", "options", "cheats"]` for example.
pub fn with_project_entry(source: &str, path: &[&str], value: &str) -> Result<String, Vec<Diagnostic>> {
    entry_set(source, project_form(path), path, value)
}

/// An entry that is replaced or removed as a whole doesn't have to be data, a version for example.
fn project_form<'a>(path: &[&'a str]) -> Form<'a> {
    Form::Project(if path.len() > 1 { path[0] } else { "" })
}

fn entry_set(source: &str, form: Form<'_>, path: &[&str], value: &str) -> Result<String, Vec<Diagnostic>> {
    let data = whole(source, form)?;
    let (mut entries, mut span) = (&data.entries, data.span);
    let mut path = path.iter();
    while let Some(&key) = path.next() {
        let found = entries.iter().find(|entry| entry.key == key);
        match found.map(|entry| (entry.item.span, &entry.item.value)) {
            Some((inner, Value::Block(below))) if !path.as_slice().is_empty() => (entries, span) = (below, inner),
            Some((old, _)) => {
                let new = path.rfold(value.to_owned(), |value, key| format!("{{ {}: {value} }}", quoted(key)));
                return checked(replaced(source, vec![(old, new)]), form);
            }
            None => {
                let new = path.rfold(value.to_owned(), |value, key| format!("{{ {}: {value} }}", quoted(key)));
                let changes = added(source, span, entries, &format!("{}: {new}", quoted(key)));
                return checked(replaced(source, changes), form);
            }
        }
    }
    Err(vec![Diagnostic::new("P004", data.span, "No entry specified")])
}

/// The file without the entry that `path` names, as in [`with_entry`], and as it is if there is none. What is said
/// behind the entry on its line goes along, everything else stays, also a comment above it.
pub fn without_entry(source: &str, name: &str, path: &[&str]) -> Result<String, Vec<Diagnostic>> {
    entry_gone(source, Form::File(name), path)
}

/// [`without_entry`] for `project.hor`. A block that is empty after that goes too, if no comment stands in it.
pub fn without_project_entry(source: &str, path: &[&str]) -> Result<String, Vec<Diagnostic>> {
    let form = project_form(path);
    let (mut text, mut path) = (entry_gone(source, form, path)?, path);
    if text == source {
        return Ok(text);
    }
    while let Some((_, block)) = path.split_last().filter(|(_, block)| !block.is_empty()) {
        let data = whole(&text, form)?;
        let mut found = Some((&data.entries, data.span));
        for key in block {
            found = found.and_then(|(entries, _)| {
                let entry = entries.iter().find(|entry| entry.key == *key)?;
                match &entry.item.value {
                    Value::Block(below) => Some((below, entry.item.span)),
                    _ => None,
                }
            });
        }
        let is_empty = |span: Span| text[span.start + 1..span.end - 1].trim().is_empty();
        if !found.is_some_and(|(entries, span)| entries.is_empty() && is_empty(span)) {
            break;
        }
        text = entry_gone(&text, form, block)?;
        path = block;
    }
    Ok(text)
}

fn entry_gone(source: &str, form: Form<'_>, path: &[&str]) -> Result<String, Vec<Diagnostic>> {
    let data = whole(source, form)?;
    let Some((last, blocks)) = path.split_last() else {
        return Err(vec![Diagnostic::new("P004", data.span, "No entry specified")]);
    };
    let mut entries = &data.entries;
    for key in blocks {
        match entries.iter().find(|entry| entry.key == *key).map(|entry| &entry.item.value) {
            Some(Value::Block(below)) => entries = below,
            _ => return Ok(source.into()),
        }
    }
    let Some(at) = entries.iter().position(|entry| entry.key == *last) else { return Ok(source.into()) };
    let (start, end) = (entries[at].key_span.start, entries[at].item.span.end);
    let rest = &source[end..];
    let behind = match rest.trim_start().strip_prefix(',') {
        Some(after) => source.len() - after.len(),
        None => end,
    };
    let line = source[behind..].find('\n').map(|end| behind + end + 1);
    let is_free = |end: usize| matches!(source[behind..end].trim(), text if text.is_empty() || text.starts_with("//"));
    let gap = |from: usize, to: usize| source[from..to].trim().trim_start_matches(',').is_empty();
    let (start, end) = match (margin(source, start), line) {
        (Some(own), Some(line)) if is_free(line) => (start - own, line),
        _ => match (at.checked_sub(1).map(|before| entries[before].item.span.end), entries.get(at + 1)) {
            (Some(before), _) if gap(before, start) => (before, end),
            (_, Some(next)) if gap(end, next.key_span.start) => (start, next.key_span.start),
            _ => (start, behind),
        },
    };
    checked(replaced(source, vec![(Span { start, end }, String::new())]), form)
}

/// Which file an entry is in.
#[derive(Clone, Copy)]
enum Form<'a> {
    /// One with data, or one from before with the block of this name.
    File(&'a str),
    /// `project.hor`, of which only the entry of this name has to be data.
    Project(&'a str),
}

/// What is in a file without mistakes.
fn whole<'a>(source: &'a str, form: Form<'a>) -> Result<Data<'a>, Vec<Diagnostic>> {
    let name = match form {
        Form::File(name) => name,
        Form::Project(first) => {
            let mut reader = Reader::new(parse_document(source)?);
            let data = reader.project(first);
            return data.filter(|_| reader.errors.is_empty()).ok_or(reader.errors);
        }
    };
    let (data, wrong) = match read(source) {
        Ok(data) => return Ok(data),
        Err(_) => read_declared(source, name),
    };
    data.filter(|_| wrong.is_empty()).ok_or(wrong)
}

/// What to change so that `entry` stands at the end of the block at `span`.
fn added(source: &str, span: Span, entries: &[Entry], entry: &str) -> Vec<(Span, String)> {
    let here = |at: usize| Span { start: at, end: at };
    let Some((last, own)) = entries.last().map(|last| (last.item.span.end, margin(source, last.key_span.start))) else {
        let line = source[..span.start].rfind('\n').map_or(0, |end| end + 1);
        let outer = source[line..].len() - source[line..].trim_start_matches(' ').len();
        let (inner, outer) = (" ".repeat(outer + 4), " ".repeat(outer));
        // A comment in it stays, on the lines behind.
        let end = if source[span.start + 1..span.end - 1].trim().is_empty() { format!("\n{outer}") } else { String::new() };
        let place = if end.is_empty() { here(span.start + 1) } else { Span { start: span.start + 1, end: span.end - 1 } };
        return vec![(place, format!("\n{inner}{entry},{end}"))];
    };
    let rest = &source[last..span.end];
    let blanks = rest.len() - rest.trim_start().len();
    let (comma, behind) = match rest[blanks..].starts_with(',') {
        true => ("", last + blanks + 1),
        false => (",", last),
    };
    // What is said about the last entry on its line stays with it.
    let line = source[behind..span.end].find('\n').map(|end| &source[behind..behind + end]);
    match line {
        Some(line) if own.is_some() && (line.trim().is_empty() || line.trim_start().starts_with("//")) => {
            let own = " ".repeat(own.unwrap_or_default());
            vec![(here(last), comma.into()), (here(behind + line.trim_end().len()), format!("\n{own}{entry},"))]
        }
        _ => vec![(here(last), comma.into()), (here(behind), format!(" {entry}"))],
    }
}

fn quoted(key: &str) -> String {
    match is_word(key) && !key.starts_with(|ch: char| ch.is_ascii_digit()) {
        true => key.into(),
        false => format!("{key:?}"),
    }
}

/// Puts each text in its place. None of the places overlap.
fn replaced(source: &str, mut changes: Vec<(Span, String)>) -> String {
    changes.sort_by_key(|(span, _)| span.start);
    let (mut text, mut at) = (String::with_capacity(source.len()), 0);
    for (span, new) in changes {
        text.push_str(&source[at..span.start]);
        text.push_str(&new);
        at = span.end;
    }
    text.push_str(&source[at..]);
    text
}

/// `text`, if it can still be read.
fn checked(text: String, form: Form<'_>) -> Result<String, Vec<Diagnostic>> {
    let wrong = match whole(&text, form) {
        Ok(_) => vec![],
        Err(wrong) => wrong,
    };
    if wrong.is_empty() { Ok(text) } else { Err(wrong) }
}

fn same_entries(a: &[Entry], b: &[Entry]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.key == b.key && same(&a.item, &b.item))
}

/// The same value, wherever it stands.
fn same(a: &Item, b: &Item) -> bool {
    match (&a.value, &b.value) {
        (Value::Vector(a), Value::Vector(b)) | (Value::List(a), Value::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Block(a), Value::Block(b)) => same_entries(a, b),
        (a, b) => a == b,
    }
}

/// The word of `vec(1, 2)` and its values.
fn vector_call(tree: &Tree, id: NodeId) -> Option<(Span, Vec<NodeId>)> {
    let mut parts = tree.children(id);
    let name = parts.next().filter(|&name| tree.kind(id) == N::Call && tree.text(name) == "vec")?;
    let values = parts.map(|part| if tree.kind(part) == N::Argument { tree.children(part).last() } else { Some(part) });
    Some((tree.span(name), values.collect::<Option<_>>()?))
}

/// Reads one entry of `project.hor`, whose value is a block with data. `None` if the project has no such entry.
pub fn read_of_project<'a>(source: &'a str, key: &str) -> Result<Option<Data<'a>>, Vec<Diagnostic>> {
    let tree = parse_document(source)?;
    let mut reader = Reader::new(tree);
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

pub(crate) struct Reader<'a> {
    pub tree: Tree<'a>,
    pub errors: Vec<Diagnostic>,
    /// Whether the file is in the form from before.
    is_declared: bool,
    /// Whether it is a scene or a prefab, whose values are for the game.
    is_document: bool,
}

impl<'a> Reader<'a> {
    fn new(tree: Tree<'a>) -> Self {
        Self { tree, errors: vec![], is_declared: false, is_document: false }
    }

    pub fn of_document(tree: Tree<'a>) -> Self {
        Self { is_document: true, ..Self::new(tree) }
    }

    /// A text as today's language writes it.
    fn today(&self, written: &'a str) -> Cow<'a, str> {
        match self.is_declared && written.contains("\\u") {
            true => replaced(written, old_escapes(written)).into(),
            false => written.into(),
        }
    }

    pub fn wrong(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(Diagnostic::new("P004", span, message));
    }

    /// What is wrong with a name of a scene or a prefab that has been there already.
    pub fn twice(&mut self, span: Span) {
        let message = format!("Duplicate '{}'.", spoken(self.tree.source_of(span)));
        self.errors.push(Diagnostic::new("T003", span, message));
    }

    fn file(&mut self) -> Option<Data<'a>> {
        const FORM: &str = "A data file contains a single block, for example `settings { size: 2 }`";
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

    fn declared(&mut self, name: &'a str) -> Option<Data<'a>> {
        self.is_declared = true;
        let mut entries = vec![];
        let all: Vec<_> = self.tree.children(self.tree.root()).collect();
        for id in all {
            let key = self.tree.name_span(id).filter(|_| matches!(self.tree.kind(id), N::Let | N::Const));
            let Some((key_span, value)) = key.zip(self.tree.children(id).last()) else {
                self.wrong(self.tree.span(id), format!("Only `let {name} = {{ … }};` is allowed here"));
                continue;
            };
            let key = spoken(self.tree.source_of(key_span));
            if let Some(item) = self.item(value) {
                entries.push(Entry { key, key_span, item });
            }
        }
        // A file without the block around it has its parts beside each other.
        let Some(at) = entries.iter().position(|entry| entry.key == name) else {
            let first = entries.first()?;
            let span = Span { start: first.key_span.start, end: entries.last()?.item.span.end };
            return Some(Data { kind: name, kind_span: first.key_span, span, entries });
        };
        let Entry { key_span, item, .. } = entries.swap_remove(at);
        for more in entries {
            self.wrong(more.key_span, format!("Nothing is allowed next to `let {name} = {{ … }};`"));
        }
        match item.value {
            Value::Block(entries) => Some(Data { kind: name, kind_span: key_span, span: item.span, entries }),
            _ => {
                self.wrong(item.span, format!("'{name}' must be a block: `let {name} = {{ … }};`"));
                None
            }
        }
    }

    /// The whole block. Only the entry `first` is looked into, since a version, for example, is no data.
    fn project(&mut self, first: &str) -> Option<Data<'a>> {
        let project = self.tree.children(self.tree.root()).find(|&id| self.tree.kind(id) == N::Project);
        let Some(body) = project.and_then(|id| self.tree.children(id).last()) else {
            self.wrong(Span::default(), "`project { … }` not found in the file");
            return None;
        };
        let span = self.tree.span(body);
        let children: Vec<_> = self.tree.children(body).collect();
        let mut entries = vec![];
        for id in children {
            let Some((key_span, value)) = self.tree.name_span(id).zip(self.tree.children(id).last()) else { continue };
            let key = spoken(self.tree.source_of(key_span));
            let item = match key == first {
                true => self.item(value)?,
                false => Item { value: Value::Null, span: self.tree.span(value) },
            };
            entries.push(Entry { key, key_span, item });
        }
        Some(Data { kind: "project", kind_span: Span { end: span.start, ..span }, span, entries })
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
                self.wrong(span, format!("'{key}' must be a block: `{key}: {{ … }}`"));
                None
            }
        }
    }

    pub fn entries(&mut self, body: NodeId) -> Vec<Entry<'a>> {
        let children: Vec<_> = self.tree.children(body).collect();
        let mut keys = HashSet::new();
        let mut entries = Vec::with_capacity(children.len());
        for id in children {
            let span = self.tree.span(id);
            let entry = (self.tree.kind(id) == N::Property).then(|| self.tree.name_span(id).zip(self.tree.children(id).last()));
            let Some(Some((key_span, value))) = entry else {
                self.wrong(span, if self.is_document { NO_ENTRY } else { "Data must consist of entries, for example `size: 2`" });
                continue;
            };
            let written = self.tree.source_of(key_span);
            // The parser calls `a.b` by its first name.
            let behind = self.tree.source_of(Span::new(key_span.end, self.tree.span(value).start));
            if behind.trim_start().starts_with('.') {
                let rest = behind.split_once(':').map_or(behind, |(rest, _)| rest).trim_end();
                let span = Span::new(key_span.start, key_span.end + rest.len());
                match self.is_document {
                    true => self.wrong(span, in_blocks(&format!("{written}{rest}"), self.tree.text(value))),
                    false => self.wrong(span, "Names with a dot require quotes here"),
                }
            }
            let key = match self.today(written) {
                Cow::Borrowed(written) => spoken(written),
                Cow::Owned(written) => spoken(&written).into_owned().into(),
            };
            if !keys.insert(key.clone()) {
                match self.is_document {
                    true => self.twice(key_span),
                    false => self.wrong(key_span, format!("Duplicate entry '{key}'")),
                }
            }
            if let Some(item) = self.item(value) {
                entries.push(Entry { key, key_span, item });
            }
        }
        entries
    }

    pub fn item(&mut self, id: NodeId) -> Option<Item<'a>> {
        let (kind, span, text) = (self.tree.kind(id), self.tree.span(id), self.tree.text(id));
        let children: Vec<_> = self.tree.children(id).collect();
        let value = match kind {
            N::Literal => match text {
                "null" => Some(Value::Null),
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ if text.starts_with('"') => unquote(&self.today(text)).map(Value::Text),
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
            N::Call if self.is_declared && let Some((_, parts)) = vector_call(&self.tree, id) => {
                Some(Value::Vector(self.items(parts)?))
            }
            _ => None,
        };
        if value.is_none() {
            self.wrong(span, match self.is_document {
                true => "Documents only support plain values: numbers, texts, names, lists and vectors.",
                false => "Expressions and calls aren't supported in data",
            });
        }
        let value = value?;
        if self.is_document && let Err(message) = is_for_the_game(&value) {
            self.wrong(span, message);
        }
        Some(Item { value, span })
    }

    fn items(&mut self, all: Vec<NodeId>) -> Option<Vec<Item<'a>>> {
        all.into_iter().map(|id| self.item(id)).collect()
    }
}

const NO_ENTRY: &str = "Expected `name: value`.";

/// What to say of `path: value` in a component. Only an instance of a prefab changes one value by its path.
fn in_blocks(path: &str, value: &str) -> String {
    let names: Vec<_> = path.split('.').map(str::trim).collect();
    let value = if value.len() > 40 || value.contains('\n') { "…" } else { value };
    let whole = names.iter().rev().skip(1).fold(format!("{}: {value}", names[names.len() - 1]), |inside, name| format!("{name}: {{ {inside} }}"));
    format!("Fields of `{}` belong in its block, for example `{whole}`.", names[0])
}

/// The game keeps the numbers of a vector with 32 bits, and has none with more than four.
fn is_for_the_game(value: &Value) -> Result<(), String> {
    let fits = |item: &Item| matches!(item.value, Value::Number(number) if number.unit.is_empty());
    let too_large = |item: &Item| match item.value {
        Value::Number(number) if !(number.value() as f32).is_finite() => Some(number.digits.to_owned()),
        _ => None,
    };
    match value {
        Value::Number(number) if !number.value().is_finite() => Err("The number is out of range.".into()),
        Value::Vector(items) if let Some(number) = items.iter().find_map(too_large) => {
            Err(format!("{number} is out of range. The maximum is about 3.4e38."))
        }
        Value::Vector(items) if let Some(unit) = items.iter().find_map(unit_of) => {
            let (is, help) = match unit {
                "deg" => ("an angle", " Write the degrees without `deg`."),
                "s" | "ms" => ("a duration", ""),
                "fr" => ("a number of frames", ""),
                _ => ("a length", ""),
            };
            Err(format!("A vector must contain plain numbers, found {is}.{help}"))
        }
        Value::Vector(items) if !(2..=4).contains(&items.len()) || !items.iter().all(fits) => {
            Err("A vector must have two to four numbers.".into())
        }
        _ => Ok(()),
    }
}

/// The unit that a number is written with.
fn unit_of<'a>(item: &Item<'a>) -> Option<&'a str> {
    match item.value {
        Value::Number(number) if !number.unit.is_empty() => Some(number.unit),
        _ => None,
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

    const BEFORE: &str = "// Mine.\n#define dusk\n#define hex_settings\nlet settings = {\n    // The size of a letter.\n    editor: {\n        size: 13.50, // big\n        \
                          \"word wrap\": true,\n    },\n    terminal: { color: vec(0.1, 0.5, 0.5, 1), key: \"a\\\\b\" },\n};\n";

    fn names(data: &Data) -> Vec<String> {
        fn all(entries: &[Entry], before: &str, names: &mut Vec<String>) {
            for entry in entries {
                match &entry.item.value {
                    Value::Block(inner) => all(inner, &format!("{before}{}.", entry.key), names),
                    _ => names.push(format!("{before}{}", entry.key)),
                }
            }
        }
        let mut names = vec![];
        all(&data.entries, "", &mut names);
        names
    }

    #[test]
    fn the_form_from_before_becomes_the_new_one() {
        let new = from_declared(BEFORE, "settings", "hex_settings").unwrap();
        assert_eq!(
            new,
            "// Mine.\nhex_settings {\n    // The size of a letter.\n    editor: {\n        size: 13.50, // big\n        \
             \"word wrap\": true,\n    },\n    terminal: { color: (0.1, 0.5, 0.5, 1), key: \"a\\\\b\" },\n}\n"
        );
        // Its parts beside each other, without the block around them.
        let parts = "let editor = { a: 1 };\n// Two.\nlet terminal = { b: 2 };\n";
        let new = from_declared(parts, "settings", "hex_settings").unwrap();
        assert_eq!(new, "hex_settings {\n    editor: { a: 1 },\n    // Two.\n    terminal: { b: 2 },\n}\n");
        for not_data in ["let settings = { a: 1 + 2 };", "let settings = 3;", "", "// Nothing.\n", "keys { a: 1 }", "let settings = { a: 1 "] {
            assert!(from_declared(not_data, "settings", "hex_settings").is_err(), "{not_data}");
        }
        // A mistake beside a `vec` is still one, and a new file has none.
        let (data, wrong) = read_declared("let keys = { a: vec(1, 2), b: vec(1, 2) + 1, c: 3 };", "keys");
        assert_eq!((names(&data.unwrap()), wrong.len()), (vec!["a".to_owned(), "c".to_owned()], 1));
        assert!(read("keys { a: vec(1, 2) }").is_err());
        // It is new already.
        assert!(read(&new).is_ok() && from_declared(&new, "settings", "hex_settings").is_err());
    }

    #[test]
    fn characters_in_the_form_from_before_read_as_they_were_meant() {
        let old = "let keys = {\n    // \\u001b\n    a: \"\\u001b[0m\", \"b\\u0007\": \"\\\\u0041 \\ud83d\\ude00 \\u{41}\", c: \"\\ud83d\",\n};\n";
        let (data, wrong) = read_declared(old, "keys");
        let data = data.unwrap();
        let all: Vec<_> = data.entries.iter().map(|entry| (&*entry.key, &entry.item.value)).collect();
        let text = |text: &str| Value::Text(text.into());
        assert_eq!((wrong.len(), all.len()), (0, 3), "{wrong:?}");
        assert_eq!(all[0], ("a", &text("\u{1b}[0m")));
        assert_eq!(all[1], ("b\u{7}", &text("\\u0041 \u{1f600} A")));
        assert_eq!(all[2], ("c", &text("\u{fffd}")));
        // The places are those of the file.
        assert_eq!(data.entries[1].item.span.text(old), Some("\"\\\\u0041 \\ud83d\\ude00 \\u{41}\""));
        let new = from_declared(old, "keys", "keys").unwrap();
        for part in ["// \\u001b\n", "a: \"\\u{1b}[0m\"", "\"b\\u{7}\": \"\\\\u0041 \\u{1f600} \\u{41}\"", "c: \"\\u{fffd}\""] {
            assert!(new.contains(part), "{part} {new}");
        }
        let marked = format!("\u{feff}#define dusk\n{old}");
        assert_eq!(read_declared(&marked, "keys").1, []);
        // The language of today doesn't have it, and other mistakes in a text stay ones.
        assert!(read("keys { a: \"\\u001b\" }").is_err());
        for text in ["\\u00", "\\u00zz", "\\x41", "\\"] {
            assert!(!read_declared(&format!("let keys = {{ a: \"{text}\" }};"), "keys").1.is_empty(), "{text}");
        }
    }

    #[test]
    fn what_can_be_read_of_a_file_with_mistakes() {
        for (text, there, count) in [
            ("{\n    editor: {\n        a: 1,\n        b: 2 + 3,\n    },\n    terminal: { c: 3 },\n}", &["editor.a", "terminal.c"][..], 1),
            // A comma is missing behind `a`.
            ("{\n    editor: {\n        a: 1\n        b: 2,\n    },\n    terminal: { c: 3 },\n}", &["editor.a"], 1),
            // The bracket of `editor` is missing, and so `terminal` would be a part of it.
            ("{\n    editor: {\n        a: 1,\n        b: 2,\n    terminal: {\n        c: 3,\n    },\n}", &["editor.a", "editor.b"], 0),
            ("{\n    x: 1,\n    editor: { a: [1, 2 },\n    terminal: { c: 3 },\n}", &["x"], 0),
            // The last bracket is missing, and every line is moved in as far as its block says.
            ("{\n    editor: {\n        a: 1,\n    },\n    terminal: { c: 3 },\n", &["editor.a", "terminal.c"], 0),
            ("{\n    editor: {\n        a: 1,\n        b: 2", &["editor.a", "editor.b"], 0),
            // Nobody can say where the bracket belongs.
            ("{\n    editor: { a: 1, terminal: { c: 3 },\n}", &[], 0),
            ("{ editor: { a: 1, terminal: { c: 3 } }", &[], 0),
        ] {
            for (source, (data, wrong)) in [
                (format!("keys {text}\n"), None),
                (format!("let keys = {text};\n"), Some("keys")),
            ]
            .iter()
            .map(|(source, name)| (source, name.map_or_else(|| read_some(source), |name| read_declared(source, name))))
            {
                assert_eq!(names(&data.expect(source)), there, "{source}");
                assert!(if count > 0 { wrong.len() == count } else { !wrong.is_empty() }, "{source} {wrong:?}");
            }
        }
        assert_eq!(read_some(BEFORE).0, None);
        let (data, wrong) = read_declared(BEFORE, "settings");
        assert_eq!((names(&data.unwrap()).len(), wrong.len()), (4, 0));
    }

    #[test]
    fn one_entry_changes_and_the_rest_stays() {
        let set = |path: &[&str], value: &str| with_entry(BEFORE, "settings", path, value).unwrap();
        // As Hex writes them, and with nothing in it.
        let keys = "#define dusk\n\nlet keys = {\n};\n";
        assert_eq!(with_entry(keys, "keys", &["find"], "\"Ctrl+F\"").unwrap(), "#define dusk\n\nlet keys = {\n    find: \"Ctrl+F\",\n};\n");
        assert_eq!(from_declared(keys, "keys", "keys").unwrap(), "keys {}\n");
        assert!(from_declared("#if dusk\nlet keys = {};\n#endif\n", "keys", "keys").is_err());
        assert_eq!(set(&["editor", "size"], "14"), BEFORE.replace("13.50", "14"));
        let wrap = "\"word wrap\": true,\n";
        assert_eq!(set(&["editor", "tab size"], "4"), BEFORE.replace(wrap, &format!("{wrap}        \"tab size\": 4,\n")));
        assert!(set(&["terminal", "bell"], "false").contains("key: \"a\\\\b\", bell: false }"));
        let deep = set(&["extensions", "moves", "on"], "true");
        let (data, wrong) = read_declared(&deep, "settings");
        assert_eq!((names(&data.unwrap()).pop().unwrap().as_str(), wrong.len()), ("extensions.moves.on", 0));
        let new = "keys {\n    a: 1, // one\n}\n";
        assert_eq!(with_entry(new, "keys", &["b"], "2").unwrap(), "keys {\n    a: 1, // one\n    b: 2,\n}\n");
        assert_eq!(with_entry("keys {}\n", "keys", &["b"], "2").map(|text| read(&text).unwrap().entries.len()), Ok(1));
        assert!(with_entry(new, "keys", &["b"], "2 +").is_err() && with_entry("keys { a: }", "keys", &["b"], "2").is_err());
    }

    #[test]
    fn one_entry_goes_and_the_rest_stays() {
        let left = |source: &str, path: &[&str]| without_entry(source, "keys", path).unwrap();
        let lines = "keys {\n    // Above.\n    a: 1, // one\n    b: {\n        c: 2,\n    },\n    d: 3\n}\n";
        assert_eq!(left(lines, &["a"]), lines.replace("    a: 1, // one\n", ""));
        assert_eq!(left(lines, &["b"]), lines.replace("    b: {\n        c: 2,\n    },\n", ""));
        assert_eq!(left(lines, &["b", "c"]), lines.replace("        c: 2,\n", ""));
        assert_eq!(left(lines, &["d"]), lines.replace("    d: 3\n", ""));
        for path in [&["e"][..], &["a", "c"], &["b", "e"]] {
            assert_eq!(left(lines, path), lines);
        }
        let short = "#define dusk\n\nlet keys = { a: { x: 1, y: 2, z: 3 }, b: { x: 1 } };\n";
        assert_eq!(left(short, &["a", "x"]), short.replace("x: 1, y", "y"));
        assert_eq!(left(short, &["a", "y"]), short.replace(", y: 2", ""));
        assert_eq!(left(short, &["a", "z"]), short.replace(", z: 3", ""));
        assert_eq!(left(short, &["b"]), short.replace(", b: { x: 1 }", ""));
        assert!(whole(&left(short, &["b", "x"]), Form::File("keys")).is_ok());
        assert!(without_entry(lines, "keys", &[]).is_err() && without_entry("keys { a: }", "keys", &["a"]).is_err());
        // Putting one in and taking it out again gives the same file.
        let more = with_entry(lines, "keys", &["b", "f"], "4").unwrap();
        assert!(more != lines && left(&more, &["b", "f"]) == lines);
    }

    #[test]
    fn one_entry_of_a_project_changes_and_the_rest_stays() {
        let source = "// Ours.\nproject {\n    name: \"a\",\n    version: 0.1.0, // soon more\n    entry: Shop.main,\n}\n";
        let set = |source: &str, path: &[&str], value: &str| with_project_entry(source, path, value).unwrap();
        let left = |source: &str, path: &[&str]| without_project_entry(source, path).unwrap();
        // The block isn't there yet, and it goes again with the last thing in it.
        let entry = "    entry: Shop.main,\n";
        let more = set(source, &["run", "history"], "10s");
        assert_eq!(more, source.replace(entry, &format!("{entry}    run: {{ history: 10s }},\n")));
        let both = set(&more, &["run", "options", "cheats"], "true");
        assert_eq!(both, more.replace("10s }", "10s, options: { cheats: true } }"));
        assert_eq!(left(&both, &["run", "options", "cheats"]), more);
        assert_eq!(left(&more, &["run", "history"]), source);
        // A version is no data, and it is replaced and added all the same.
        let newer = source.replace("0.1.0", "0.2.0");
        assert_eq!(set(source, &["version"], "0.2.0"), newer);
        assert_eq!(set("project { name: \"a\" }", &["version"], "0.2.0"), "project { name: \"a\", version: 0.2.0 }");
        assert!(with_project_entry(source, &["version"], "0.2.0 }").is_err());
        // A value that means nothing can be put right.
        assert_eq!(set(&more.replace("10s", "10"), &["run", "history"], "20s"), more.replace("10s", "20s"));
        let lines = "project {\n    run: {\n        // Long.\n        history: 60s,\n    },\n    build: { debug: true },\n}\n";
        assert_eq!(left(lines, &["run", "history"]), lines.replace("        history: 60s,\n", ""));
        assert_eq!(left(lines, &["build", "debug"]), lines.replace("    build: { debug: true },\n", ""));
        assert_eq!(set(lines, &["run", "code"], "interpreted"), lines.replace("60s,\n", "60s,\n        code: interpreted,\n"));
        for path in [&["run", "code"][..], &["test", "code"], &["locks"]] {
            assert_eq!(left(lines, path), lines);
        }
        assert_eq!(left("project { run: {} }", &["run", "code"]), "project { run: {} }");
        let refused = |source: &str| with_project_entry(source, &["run", "history"], "1s").is_err();
        assert!(refused("project { name: }") && refused("run { history: 2s }") && refused("project { run: { sum: 1 + 2 } }"));
        assert!(without_project_entry(source, &[]).is_err() && with_project_entry(source, &["run", "code"], "a b").is_err());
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
