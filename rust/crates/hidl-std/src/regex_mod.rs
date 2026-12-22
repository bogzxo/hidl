//! `std.regex`: regular expressions from the `regex` crate, which matches in linear time.
//! Offsets count Unicode scalar values, not bytes.

use crate::support::*;
use ::regex::{Captures, Regex, RegexBuilder};
use std::cell::RefCell;

pub(crate) const GROUPS: &[Group] = &[(&[], PURE)];

const PURE: &[Export] = &[
    export!("regex.is_match"(pattern: "text", subject: "text") -> "bool" => is_match),
    export!("regex.find"(pattern: "text", subject: "text") -> "dynamic" => find),
    export!("regex.find_all"(pattern: "text", subject: "text") -> "list" => find_all),
    export!("regex.captures"(pattern: "text", subject: "text") -> "dynamic" => captures),
    export!("regex.captures_all"(pattern: "text", subject: "text") -> "list" => captures_all),
    export!("regex.replace"(pattern: "text", subject: "text", replacement: "text") -> "text" => replace),
    export!("regex.replace_all"(pattern: "text", subject: "text", replacement: "text") -> "text" => replace_all),
    export!("regex.split"(pattern: "text", subject: "text") -> "list<text>" => split),
    export!("regex.escape"(subject: "text") -> "text" => escape),
];

pub(crate) const DOCS: &[Doc] = &[
    ("regex.is_match", "Whether the pattern matches anywhere."),
    (
        "regex.find",
        "The first match as `{ text, start, end }`, or `null`.",
    ),
    ("regex.find_all", "Every match, as `{ text, start, end }`."),
    (
        "regex.captures",
        "The groups of the first match as `{ text, groups, named }`, or `null`.",
    ),
    ("regex.captures_all", "The groups of every match."),
    (
        "regex.replace",
        "Replace the first match. `$1` and `${name}` refer to groups.",
    ),
    (
        "regex.replace_all",
        "Replace every match. `$1` and `${name}` refer to groups.",
    ),
    ("regex.split", "Cut the text at every match."),
    (
        "regex.escape",
        "Escape text so that a pattern matches it literally.",
    ),
];

const CACHE: usize = 128;
const PROGRAM_BYTES: usize = 10 << 20;

thread_local! {
    /// Compiled patterns, least recently used first.
    static COMPILED: RefCell<Vec<(String, Regex)>> = const { RefCell::new(Vec::new()) };
}

fn compile(context: &str, pattern: &str) -> Result<Regex> {
    COMPILED.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(index) = cache.iter().rposition(|(known, _)| known == pattern) {
            let entry = cache.remove(index);
            let regex = entry.1.clone();
            cache.push(entry);
            return Ok(regex);
        }
        let regex = RegexBuilder::new(pattern)
            .size_limit(PROGRAM_BYTES)
            .build()
            .map_err(|e| fail(context, e))?;
        if cache.len() >= CACHE {
            cache.remove(0);
        }
        cache.push((pattern.to_owned(), regex.clone()));
        Ok(regex)
    })
}

/// The compiled pattern of argument 0 and the text of argument 1.
fn operands<'a>(context: &str, a: &'a [V]) -> Result<(Regex, &'a str)> {
    Ok((compile(context, text(a, 0)?)?, text(a, 1)?))
}

/// Byte offsets to scalar offsets, for positions asked in increasing order.
struct Offsets<'a> {
    subject: &'a str,
    byte: usize,
    scalar: usize,
}

impl<'a> Offsets<'a> {
    fn new(subject: &'a str) -> Self {
        Self {
            subject,
            byte: 0,
            scalar: 0,
        }
    }
    fn at(&mut self, byte: usize) -> i64 {
        self.scalar += self.subject[self.byte..byte].chars().count();
        self.byte = byte;
        self.scalar as i64
    }
}

fn record(h: &mut Heap, offsets: &mut Offsets<'_>, found: ::regex::Match<'_>) -> Result<V> {
    let start = offsets.at(found.start());
    let end = offsets.at(found.end());
    let matched = string(found.as_str())?;
    object_of(
        h,
        vec![("text", matched), ("start", V::Int(start)), ("end", V::Int(end))],
    )
}

fn is_match(_: &mut Heap, a: &[V]) -> Result<V> {
    let (regex, subject) = operands("regex.is_match", a)?;
    Ok(V::Bool(regex.is_match(subject)))
}

fn find(h: &mut Heap, a: &[V]) -> Result<V> {
    let (regex, subject) = operands("regex.find", a)?;
    match regex.find(subject) {
        Some(found) => record(h, &mut Offsets::new(subject), found),
        None => Ok(V::Null),
    }
}

fn find_all(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "regex.find_all";
    let (regex, subject) = operands(CONTEXT, a)?;
    let mut offsets = Offsets::new(subject);
    let mut out = Vec::new();
    for found in regex.find_iter(subject) {
        if out.len() >= limits().items {
            return Err(fail(CONTEXT, "too many matches"));
        }
        out.push(record(h, &mut offsets, found)?);
    }
    list_of(h, out)
}

/// `{ text, groups, named }`. `groups` holds group 1 onwards, `null` where a group did
/// not take part in the match. `spent` counts what the whole call has produced.
fn groups(h: &mut Heap, regex: &Regex, found: &Captures<'_>, spent: &mut usize) -> Result<V> {
    let limits = limits();
    let part = |index: usize, spent: &mut usize| match found.get(index) {
        Some(group) => {
            *spent = spent.saturating_add(group.len() + 1);
            if *spent > limits.io_bytes {
                return Err(fail("regex.captures", "the result is too large"));
            }
            string(group.as_str())
        }
        None => {
            *spent = spent.saturating_add(1);
            Ok(V::Null)
        }
    };
    let whole = part(0, spent)?;
    let mut numbered = Vec::new();
    for index in 1..found.len() {
        numbered.push(part(index, spent)?);
    }
    let mut named = Vec::new();
    for (index, name) in regex.capture_names().enumerate() {
        if let Some(name) = name {
            named.push((name.to_owned(), part(index, spent)?));
        }
    }
    let numbered = list_of(h, numbered)?;
    let named = map_of(h, named)?;
    object_of(
        h,
        vec![("text", whole), ("groups", numbered), ("named", named)],
    )
}

fn captures(h: &mut Heap, a: &[V]) -> Result<V> {
    let (regex, subject) = operands("regex.captures", a)?;
    match regex.captures(subject) {
        Some(found) => groups(h, &regex, &found, &mut 0),
        None => Ok(V::Null),
    }
}

fn captures_all(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "regex.captures_all";
    let (regex, subject) = operands(CONTEXT, a)?;
    let mut spent = 0;
    let mut out = Vec::new();
    for found in regex.captures_iter(subject) {
        if out.len() >= limits().items {
            return Err(fail(CONTEXT, "too many matches"));
        }
        out.push(groups(h, &regex, &found, &mut spent)?);
    }
    list_of(h, out)
}

/// Replace up to `count` matches, checking the size before each expansion so that a
/// replacement full of group references cannot exhaust memory.
fn substitute(context: &str, a: &[V], count: usize) -> Result<V> {
    let (regex, subject) = operands(context, a)?;
    let replacement = text(a, 2)?;
    let references = replacement.bytes().filter(|&b| b == b'$').count();
    let cap = limits().text_bytes;
    let too_large = || fail(context, "the result is too large");
    let mut out = String::new();
    let mut copied = 0;
    for found in regex.captures_iter(subject).take(count) {
        let Some(whole) = found.get(0) else {
            continue;
        };
        let worst = references
            .saturating_mul(whole.len())
            .saturating_add(replacement.len())
            .saturating_add(whole.start() - copied);
        if out.len().saturating_add(worst) > cap {
            return Err(too_large());
        }
        out.push_str(&subject[copied..whole.start()]);
        found.expand(replacement, &mut out);
        copied = whole.end();
    }
    if out.len().saturating_add(subject.len() - copied) > cap {
        return Err(too_large());
    }
    out.push_str(&subject[copied..]);
    string(out)
}

fn replace(_: &mut Heap, a: &[V]) -> Result<V> {
    substitute("regex.replace", a, 1)
}

fn replace_all(_: &mut Heap, a: &[V]) -> Result<V> {
    substitute("regex.replace_all", a, usize::MAX)
}

fn split(h: &mut Heap, a: &[V]) -> Result<V> {
    let (regex, subject) = operands("regex.split", a)?;
    text_list_of(h, regex.split(subject).map(str::to_owned))
}

fn escape(_: &mut Heap, a: &[V]) -> Result<V> {
    string(::regex::escape(text(a, 0)?))
}
