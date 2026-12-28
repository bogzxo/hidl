//! `std.hor`: canonical, human-readable HIDL data.
//!
//! The writer emits an expression that the `hidl-syntax` parser accepts. The
//! reader parses with the same parser and builds values from a fixed set of data
//! forms. It never resolves a name, calls a function or runs code.
//!
//! | Value | Text |
//! |---|---|
//! | null, bool, int, float | literals; floats carry `.` or an exponent |
//! | text | `"..."` with HIDL escapes |
//! | list, tuple | `[1, 2]`, `(1, 2)` |
//! | anonymous object | `new { name: "A" }` |
//! | map | `{ "key": 1 }` |
//! | shape record, class instance | `Move { damage: 5 }` |
//! | enum case | `Loop.held`, `Shape.circle(2.5)` |
//! | vectors | `vec2(1, 2)`, `vec3(1, 2, 3)`, `vec4(1, 2, 3, 4)` |
//! | `Buffer<u8>` | `bytes("<base64>")` |
//! | units, versions | `4fr`, `12px`, `50%`, `90deg`, `250ms`, `1.5s`, `1.2.3` |
//!
//! An `f32` is written in its shortest round-trip form and reads back as
//! `float`, because HIDL has no `f32` literal. A one-element tuple has no literal
//! and is written as a list. Motion values are written as text. The parser limits
//! nesting, so at most about 60 nested lists or 30 nested objects can be written.

use crate::json::{
    CYCLE, INVALID, TOO_LARGE, class_id, data_field, field_limit, simple_name, variant_name,
};
#[cfg(feature = "system")]
use crate::json::{read_text_file, write_text_file};
use crate::support::*;
use base64::Engine as _;
use hidl_runtime::buffer::BufferElem;
use hidl_runtime::{Fields, TypeNames};
use hidl_syntax::{Ast, NodeId, NodeKind as N, ParseOptions, TokenKind as K};
use std::collections::BTreeSet;
use std::rc::Rc;

/// The deepest parser level a written value may start at. The parser allows 64,
/// and a negative vector lane needs two levels below its vector.
const PARSER_LEVELS: usize = 62;
/// The parser level of the root expression inside the reader's wrapper.
const ROOT_LEVEL: usize = 3;

const RESERVED: &[&str] = &[
    "Buffer", "as", "await", "break", "const", "continue", "curve", "else", "false",
    "for", "func", "if", "in", "let", "match", "new", "null", "par", "ref", "return",
    "table", "this", "thread", "true", "try", "var", "while", "with",
];

fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn type_name(s: &str) -> bool {
    identifier(s) && !RESERVED.contains(&s)
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn key_text(key: &str) -> String {
    if identifier(key) {
        key.to_owned()
    } else {
        quote(key)
    }
}

// ---- writer -------------------------------------------------------------------

/// Entries of a braced body, with each key already in its written form.
type Entries<'h> = Vec<(String, &'h V)>;

struct Writer<'h> {
    heap: &'h Heap,
    pretty: bool,
    limits: Limits,
    out: String,
    path: Vec<V>,
    count: usize,
}

impl<'h> Writer<'h> {
    fn push(&mut self, s: &str) -> Result<()> {
        if s.len() > self.limits.text_bytes.saturating_sub(self.out.len()) {
            return Err(TOO_LARGE);
        }
        self.out.push_str(s);
        Ok(())
    }

    fn newline(&mut self, indent: usize) -> Result<()> {
        self.push("\n")?;
        for _ in 0..indent {
            self.push("    ")?;
        }
        Ok(())
    }

    fn float(&mut self, v: f64) -> Result<()> {
        if !v.is_finite() {
            return Err(INVALID);
        }
        self.push(&format!("{v:?}"))
    }

    fn measure(&mut self, v: f64, unit: &str) -> Result<()> {
        if !v.is_finite() {
            return Err(INVALID);
        }
        self.push(&format!("{v}{unit}"))
    }

    fn vector(&mut self, name: &str, lanes: &[f32]) -> Result<()> {
        self.push(name)?;
        self.push("(")?;
        for (i, lane) in lanes.iter().enumerate() {
            if !lane.is_finite() {
                return Err(INVALID);
            }
            if i != 0 {
                self.push(", ")?;
            }
            let text = format!("{lane:?}");
            self.push(text.strip_suffix(".0").unwrap_or(&text))?;
        }
        self.push(")")
    }

    fn value(&mut self, v: &V, level: usize, indent: usize) -> Result<()> {
        self.count += 1;
        if level > PARSER_LEVELS
            || self.path.len() > self.limits.depth
            || self.count > self.limits.items
        {
            return Err(TOO_LARGE);
        }
        let heap = self.heap;
        match v {
            V::Null => self.push("null"),
            V::Bool(b) => self.push(if *b { "true" } else { "false" }),
            V::Int(n) => self.push(&n.to_string()),
            V::F64(n) => self.float(*n),
            V::F32(n) if n.is_finite() => self.push(&format!("{n:?}")),
            V::Text(t) | V::Motion(t) => {
                if t.as_str().len() > self.limits.text_bytes {
                    return Err(TOO_LARGE);
                }
                self.push(&quote(t.as_str()))
            }
            V::Frames(n) => self.push(&format!("{n}fr")),
            V::Px(n) => self.measure(*n, "px"),
            V::Pt(n) => self.measure(*n, "pt"),
            V::Em(n) => self.measure(*n, "em"),
            V::Percent(n) => self.measure(*n, "%"),
            V::Degrees(n) => self.measure(*n, "deg"),
            V::Milliseconds(n) => self.measure(*n, "ms"),
            V::Seconds(n) => self.measure(*n, "s"),
            V::Version([a, b, c]) => self.push(&format!("{a}.{b}.{c}")),
            V::Vec2(lanes) => self.vector("vec2", lanes),
            V::Vec3(lanes) => self.vector("vec3", lanes),
            V::Vec4(lanes) => self.vector("vec4", lanes.as_slice()),
            V::Buffer(b) => {
                let data = heap.buffer(*b)?;
                if data.elem != BufferElem::U8 {
                    return Err(Error::Data("only byte buffers can be written"));
                }
                if data.bytes.len() > self.limits.text_bytes {
                    return Err(TOO_LARGE);
                }
                let text = base64::engine::general_purpose::STANDARD.encode(&data.bytes);
                self.push("bytes(\"")?;
                self.push(&text)?;
                self.push("\")")
            }
            V::List(_) | V::Tuple(_) | V::Object(_) | V::Map(_) => {
                if self.path.contains(v) {
                    return Err(CYCLE);
                }
                self.path.push(v.clone());
                let done = match v {
                    V::List(l) => {
                        let items = heap.list(*l)?;
                        self.sequence("[", "]", items, level, indent)
                    }
                    V::Tuple(l) => {
                        let items = heap.list(*l)?;
                        if items.len() < 2 {
                            self.sequence("[", "]", items, level, indent)
                        } else {
                            self.sequence("(", ")", items, level, indent)
                        }
                    }
                    V::Object(o) => self.object(heap.object(*o)?, level, indent),
                    V::Map(m) => {
                        let entries = heap
                            .map(*m)?
                            .iter()
                            .map(|(key, value)| (quote(key.as_str()), value))
                            .collect();
                        self.body("", entries, level, indent)
                    }
                    _ => Err(INVALID),
                };
                self.path.pop();
                done
            }
            _ => Err(INVALID),
        }
    }

    /// Items separated by commas. Pretty output puts one item on each line as
    /// soon as any of them is a container.
    fn sequence(
        &mut self,
        open: &str,
        close: &str,
        items: &'h [V],
        level: usize,
        indent: usize,
    ) -> Result<()> {
        let multiline = self.pretty
            && items
                .iter()
                .any(|v| matches!(v, V::List(_) | V::Tuple(_) | V::Object(_) | V::Map(_)));
        self.push(open)?;
        for (i, item) in items.iter().enumerate() {
            if multiline {
                self.newline(indent + 1)?;
                self.value(item, level + 1, indent + 1)?;
                self.push(",")?;
            } else {
                if i != 0 {
                    self.push(", ")?;
                }
                self.value(item, level + 1, indent)?;
            }
        }
        if multiline {
            self.newline(indent)?;
        }
        self.push(close)
    }

    /// `head { key: value, ... }`, one field per line when pretty.
    fn body(
        &mut self,
        head: &str,
        entries: Entries<'h>,
        level: usize,
        indent: usize,
    ) -> Result<()> {
        if entries.len() > field_limit(self.limits) {
            return Err(TOO_LARGE);
        }
        self.push(head)?;
        if entries.is_empty() {
            return self.push("{}");
        }
        self.push("{")?;
        for (i, (key, value)) in entries.into_iter().enumerate() {
            if self.pretty {
                self.newline(indent + 1)?;
            } else {
                self.push(if i == 0 { " " } else { ", " })?;
            }
            self.push(&key)?;
            self.push(": ")?;
            // A body and the expression in it each take a parser level.
            self.value(value, level + 2, indent + 1)?;
            if self.pretty {
                self.push(",")?;
            }
        }
        if self.pretty {
            self.newline(indent)?;
        } else {
            self.push(" ")?;
        }
        self.push("}")
    }

    fn payload(&mut self, items: &[&'h V], level: usize, indent: usize) -> Result<()> {
        self.push("(")?;
        for (i, item) in items.iter().enumerate() {
            if i != 0 {
                self.push(", ")?;
            }
            self.value(item, level + 1, indent)?;
        }
        self.push(")")
    }

    fn object(&mut self, fields: &'h Fields, level: usize, indent: usize) -> Result<()> {
        let heap = self.heap;
        if let Some((ty, case)) = fields.shape().and_then(variant_name)
            && type_name(ty)
            && identifier(case)
        {
            self.push(ty)?;
            self.push(".")?;
            self.push(case)?;
            if fields.iter().len() == 0 {
                return Ok(());
            }
            let items: Vec<&V> = fields.iter().map(|(_, value)| value).collect();
            return self.payload(&items, level, indent);
        }
        let class = class_id(fields);
        if fields.shape().is_none()
            && class.is_none()
            && let Some(V::Text(ty)) = fields.get("$type")
            && self.tagged(ty.as_str(), fields, level, indent)?
        {
            return Ok(());
        }
        let name = match class {
            Some(id) => heap
                .type_names()
                .and_then(|names| names.classes.get(id))
                .map(|class| class.name.as_str()),
            None => fields.shape().map(simple_name),
        };
        let head = match name.filter(|name| type_name(name)) {
            Some(name) => format!("{name} "),
            None => "new ".to_owned(),
        };
        let entries = fields
            .iter()
            .filter(|(key, value)| data_field(heap, class.is_some(), key.as_str(), value))
            .map(|(key, value)| (key_text(key.as_str()), value))
            .collect();
        self.body(&head, entries, level, indent)
    }

    /// Write an object that a decoder without the type made, in the form it was
    /// read from. Returns false when it is just an object with a `$type` key.
    fn tagged(
        &mut self,
        ty: &str,
        fields: &'h Fields,
        level: usize,
        indent: usize,
    ) -> Result<bool> {
        let heap = self.heap;
        let rest: Vec<(&str, &V)> = fields
            .iter()
            .map(|(key, value)| (key.as_str(), value))
            .filter(|(key, _)| *key != "$type")
            .collect();
        if let Some((name, case)) = ty.split_once('.') {
            if !type_name(name) || !identifier(case) {
                return Ok(false);
            }
            match rest.as_slice() {
                [] => self.push(ty)?,
                [("$payload", V::List(l))] => {
                    let items: Vec<&V> = heap.list(*l)?.iter().collect();
                    if items.is_empty() {
                        return Ok(false);
                    }
                    self.push(ty)?;
                    self.payload(&items, level, indent)?;
                }
                _ => return Ok(false),
            }
            return Ok(true);
        }
        if !type_name(ty) {
            return Ok(false);
        }
        let entries = rest
            .into_iter()
            .map(|(key, value)| (key_text(key), value))
            .collect();
        self.body(&format!("{ty} "), entries, level, indent)?;
        Ok(true)
    }
}

/// Write a value as HIDL data, on one line or in the formatter's layout.
pub(crate) fn to_hor(h: &Heap, v: &V, pretty: bool) -> Result<String> {
    let mut writer = Writer {
        heap: h,
        pretty,
        limits: limits(),
        out: String::new(),
        path: Vec::new(),
        count: 0,
    };
    writer.value(v, ROOT_LEVEL, 0)?;
    Ok(writer.out)
}

// ---- reader -------------------------------------------------------------------

const CONTEXT: &str = "hor.decode";

/// The text of a string literal, quotes included.
fn unescape(raw: &str) -> Option<String> {
    let mut chars = raw.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '\\' => '\\',
            '"' => '"',
            'r' => '\r',
            'n' => '\n',
            't' => '\t',
            '0' => '\0',
            'u' if chars.next()? == '{' => {
                let digits: String = chars.by_ref().take_while(|&c| c != '}').collect();
                char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
            }
            _ => return None,
        });
    }
    Some(out)
}

struct Reader<'a, 'h> {
    ast: &'a Ast,
    heap: &'h mut Heap,
    names: Option<TypeNames>,
    limits: Limits,
    count: usize,
}

impl<'a> Reader<'a, '_> {
    /// The source text of a node or token.
    fn source(&self, span: hidl_syntax::Span) -> &'a str {
        let ast: &'a Ast = self.ast;
        span.text(ast.source()).unwrap_or_default()
    }

    fn reject(&self, id: NodeId, message: &str) -> Error {
        let start = self.ast.nodes[id].span.start;
        // The wrapper adds one line above the data.
        let line = self
            .ast
            .source()
            .get(..start)
            .map_or(1, |before| before.matches('\n').count().max(1));
        fail(CONTEXT, format!("line {line}: {message}"))
    }

    fn token_kind(&self, id: NodeId) -> Option<K> {
        self.ast
            .tokens_in(self.ast.nodes[id].span)
            .first()
            .map(|token| token.kind)
    }

    fn operator(&self, id: NodeId) -> Option<&'a str> {
        self.ast.nodes[id].operator.map(|span| self.source(span))
    }

    fn name(&self, id: NodeId) -> Option<&'a str> {
        self.ast.nodes[id].name.map(|span| self.source(span))
    }

    fn value(&mut self, id: NodeId, depth: usize) -> Result<V> {
        let ast: &'a Ast = self.ast;
        let node = &ast.nodes[id];
        if node.kind == N::Group {
            return match node.children.as_slice() {
                [child] => self.value(*child, depth),
                _ => Err(self.reject(id, "expected one value")),
            };
        }
        self.count += 1;
        if depth > self.limits.depth || self.count > self.limits.items {
            return Err(TOO_LARGE);
        }
        match node.kind {
            N::Literal => self.literal(id, false),
            N::Unary => match node.children.as_slice() {
                [child] if self.operator(id) == Some("-") && ast.nodes[*child].kind == N::Literal => {
                    self.literal(*child, true)
                }
                _ => Err(self.reject(id, "operators aren't allowed in data")),
            },
            N::List => {
                let list = self.heap.alloc_list()?;
                for &child in &node.children {
                    let item = self.value(child, depth + 1)?;
                    self.heap.push(list, item)?;
                }
                Ok(V::List(list))
            }
            N::Tuple => {
                let mut items = Vec::new();
                for &child in &node.children {
                    items.push(self.value(child, depth + 1)?);
                }
                Ok(V::Tuple(self.heap.list_from(items)?))
            }
            N::Object => self.object(id, depth),
            N::Construction => self.construction(id, depth),
            N::Member => {
                let (ty, case) = self.case(id)?;
                self.variant(id, ty, case, Vec::new())
            }
            N::Call => self.call(id, depth),
            _ => Err(self.reject(id, "not a data value")),
        }
    }

    fn literal(&mut self, id: NodeId, negative: bool) -> Result<V> {
        let kind = self.token_kind(id);
        let text = self.source(self.ast.nodes[id].span);
        let bad = |this: &Self| this.reject(id, "invalid literal");
        match (kind, text) {
            (_, "null") if !negative => Ok(V::Null),
            (_, "true") if !negative => Ok(V::Bool(true)),
            (_, "false") if !negative => Ok(V::Bool(false)),
            (Some(K::String), _) if !negative => {
                let decoded = unescape(text).ok_or_else(|| bad(self))?;
                Ok(V::Text(decoded.into()))
            }
            (Some(K::Version), _) if !negative => {
                let parts = text
                    .replace('_', "")
                    .split('.')
                    .map(str::parse)
                    .collect::<std::result::Result<Vec<u32>, _>>()
                    .map_err(|_| bad(self))?;
                Ok(V::Version(parts.try_into().map_err(|_| bad(self))?))
            }
            (Some(K::Decimal | K::Hex), _) => {
                let digits = text.replace('_', "");
                let magnitude = match digits.strip_prefix("0x") {
                    Some(hex) => u64::from_str_radix(hex, 16),
                    None => digits.parse::<u64>(),
                }
                .map_err(|_| bad(self))?;
                if magnitude > i64::MAX as u64 + u64::from(negative) {
                    return Err(bad(self));
                }
                let value = magnitude as i64;
                Ok(V::Int(if negative {
                    value.wrapping_neg()
                } else {
                    value
                }))
            }
            (Some(K::Real), _) => Ok(V::F64(self.float(id, text, negative)?)),
            (Some(K::Measure), _) => {
                // `ms` is tried before `s`.
                let (digits, unit) = ["px", "pt", "em", "%", "deg", "fr", "ms", "s"]
                    .into_iter()
                    .find_map(|unit| text.strip_suffix(unit).map(|digits| (digits, unit)))
                    .ok_or_else(|| bad(self))?;
                if unit == "fr" {
                    let n = digits
                        .replace('_', "")
                        .parse::<u64>()
                        .map_err(|_| bad(self))?;
                    if n > i64::MAX as u64 + u64::from(negative) {
                        return Err(bad(self));
                    }
                    let n = n as i64;
                    return Ok(V::Frames(if negative { n.wrapping_neg() } else { n }));
                }
                let n = self.float(id, digits, negative)?;
                Ok(match unit {
                    "px" => V::Px(n),
                    "pt" => V::Pt(n),
                    "em" => V::Em(n),
                    "%" => V::Percent(n),
                    "deg" => V::Degrees(n),
                    "ms" => V::Milliseconds(n),
                    _ => V::Seconds(n),
                })
            }
            _ => Err(bad(self)),
        }
    }

    fn float(&self, id: NodeId, digits: &str, negative: bool) -> Result<f64> {
        digits
            .replace('_', "")
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| if negative { -n } else { n })
            .ok_or_else(|| self.reject(id, "number out of range"))
    }

    /// A numeric vector lane, parsed at `f32` width so it rounds only once.
    fn lane(&self, id: NodeId) -> Result<f32> {
        let node = &self.ast.nodes[id];
        let (target, negative) = match (node.kind, node.children.as_slice()) {
            (N::Unary, [child]) if self.operator(id) == Some("-") => (*child, true),
            _ => (id, false),
        };
        let bad = || self.reject(id, "a vector component must be a number");
        if self.ast.nodes[target].kind != N::Literal
            || !matches!(self.token_kind(target), Some(K::Decimal | K::Real))
        {
            return Err(bad());
        }
        self.source(self.ast.nodes[target].span)
            .replace('_', "")
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| if negative { -n } else { n })
            .ok_or_else(bad)
    }

    /// The `key: value` entries of a braced body, rejecting every other form.
    fn entries(&self, body: NodeId) -> Result<Vec<(String, NodeId)>> {
        let node = &self.ast.nodes[body];
        if node.kind != N::Body {
            return Err(self.reject(body, "expected a body"));
        }
        if node.children.len() > field_limit(self.limits) {
            return Err(TOO_LARGE);
        }
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for &entry in &node.children {
            let bad = || self.reject(entry, "expected `key: value`");
            let property = &self.ast.nodes[entry];
            if property.kind != N::Property || self.operator(entry) != Some(":") {
                return Err(bad());
            }
            let name = self.name(entry).ok_or_else(bad)?;
            let (key, value) = match property.children.as_slice() {
                [value] if name.starts_with('"') => (unescape(name).ok_or_else(bad)?, *value),
                [path, value]
                    if self.ast.nodes[*path].kind == N::Path
                        && self.source(self.ast.nodes[*path].span) == name =>
                {
                    (name.to_owned(), *value)
                }
                _ => return Err(bad()),
            };
            if !seen.insert(key.clone()) {
                return Err(self.reject(entry, "duplicate key"));
            }
            out.push((key, value));
        }
        Ok(out)
    }

    /// `new { ... }` is an anonymous object, a bare `{ ... }` a map.
    fn object(&mut self, id: NodeId, depth: usize) -> Result<V> {
        let ast: &'a Ast = self.ast;
        let node = &ast.nodes[id];
        let [body] = node.children.as_slice() else {
            return Err(self.reject(id, "expected a body"));
        };
        let anonymous = ast
            .tokens_in(node.span)
            .first()
            .is_some_and(|token| self.source(token.span) == "new");
        let entries = self.entries(*body)?;
        if anonymous {
            let object = self.heap.alloc_object()?;
            for (key, child) in entries {
                let value = self.value(child, depth + 1)?;
                self.heap.set_field(object, &key, value)?;
            }
            Ok(V::Object(object))
        } else {
            let map = self.heap.alloc_map()?;
            for (key, child) in entries {
                let value = self.value(child, depth + 1)?;
                self.heap.map_insert(map, &key, value)?;
            }
            Ok(V::Map(map))
        }
    }

    fn construction(&mut self, id: NodeId, depth: usize) -> Result<V> {
        let ast: &'a Ast = self.ast;
        let node = &ast.nodes[id];
        let (head, body) = match node.children.as_slice() {
            [head, body] if node.name.is_none() && ast.nodes[*head].kind == N::Name => {
                (*head, *body)
            }
            _ => return Err(self.reject(id, "expected `Name { key: value }`")),
        };
        let name = self.source(ast.nodes[head].span);
        let mut values = Vec::new();
        for (key, child) in self.entries(body)? {
            values.push((key, self.value(child, depth + 1)?));
        }
        let record = self.names.as_ref().and_then(|names| {
            names
                .records
                .iter()
                .find(|identity| simple_name(identity) == name)
                .cloned()
        });
        if let Some(identity) = record {
            let object = self.heap.alloc_object()?;
            for (key, value) in values {
                self.heap.set_field(object, &key, value)?;
            }
            self.heap.seal_object(object, &identity, None)?;
            return Ok(V::Object(object));
        }
        let declared = self.names.as_ref().and_then(|names| {
            names
                .classes
                .iter()
                .find(|class| class.name == name)
                .map(|class| class.fields.clone())
        });
        let object = self.heap.alloc_object()?;
        if let Some(declared) = declared {
            // Every declared field, in layout order, then whatever else was read.
            for field in declared {
                let value = match values.iter().position(|(key, _)| *key == field) {
                    Some(at) => values.remove(at).1,
                    None => V::Null,
                };
                self.heap.set_field(object, &field, value)?;
            }
        } else {
            if values.iter().any(|(key, _)| key == "$type") {
                return Err(self.reject(id, "duplicate key"));
            }
            self.heap
                .set_field(object, "$type", V::Text(name.into()))?;
        }
        for (key, value) in values {
            self.heap.set_field(object, &key, value)?;
        }
        Ok(V::Object(object))
    }

    /// The two names of `Enum.case`.
    fn case(&self, id: NodeId) -> Result<(&'a str, &'a str)> {
        let node = &self.ast.nodes[id];
        let bad = || self.reject(id, "names aren't allowed in data");
        match (node.kind, node.children.as_slice()) {
            (N::Member, [base])
                if self.operator(id) == Some(".") && self.ast.nodes[*base].kind == N::Name =>
            {
                let ty = self.source(self.ast.nodes[*base].span);
                let case = self.name(id).ok_or_else(bad)?;
                Ok((ty, case))
            }
            _ => Err(bad()),
        }
    }

    fn variant(&mut self, id: NodeId, ty: &str, case: &str, payload: Vec<V>) -> Result<V> {
        let known = self.names.as_ref().and_then(|names| {
            names
                .variants
                .iter()
                .find(|v| v.enum_name == ty && v.case == case)
                .cloned()
        });
        let object = self.heap.alloc_object()?;
        if let Some(known) = known {
            if known.keys.len() != payload.len() {
                return Err(self.reject(id, "wrong number of payload values"));
            }
            for (key, value) in known.keys.iter().zip(payload) {
                self.heap.set_field(object, key, value)?;
            }
            self.heap.seal_object(object, &known.identity, None)?;
            self.heap.set_variant_tag(object, known.tag)?;
        } else {
            let text = format!("{ty}.{case}");
            self.heap
                .set_field(object, "$type", V::Text(text.into()))?;
            if !payload.is_empty() {
                let list = self.heap.list_from(payload)?;
                self.heap.set_field(object, "$payload", V::List(list))?;
            }
        }
        Ok(V::Object(object))
    }

    /// The only calls that are data: vector and byte constructors, and enum
    /// cases with a payload.
    fn call(&mut self, id: NodeId, depth: usize) -> Result<V> {
        let ast: &'a Ast = self.ast;
        let node = &ast.nodes[id];
        let not_data = "calls aren't allowed in data";
        let Some((&callee, arguments)) = node.children.split_first() else {
            return Err(self.reject(id, not_data));
        };
        if node.operator.is_some() {
            return Err(self.reject(id, not_data));
        }
        let mut values = Vec::new();
        for &argument in arguments {
            let argument = &ast.nodes[argument];
            match argument.children.as_slice() {
                [value] if argument.kind == N::Argument && argument.name.is_none() => {
                    values.push(*value);
                }
                _ => return Err(self.reject(id, not_data)),
            }
        }
        if ast.nodes[callee].kind == N::Member {
            let (ty, case) = self.case(callee)?;
            if values.is_empty() {
                return Err(self.reject(id, not_data));
            }
            let mut payload = Vec::new();
            for value in values {
                payload.push(self.value(value, depth + 1)?);
            }
            return self.variant(id, ty, case, payload);
        }
        if ast.nodes[callee].kind != N::Name {
            return Err(self.reject(id, not_data));
        }
        match (self.source(ast.nodes[callee].span), values.as_slice()) {
            ("vec2", &[x, y]) => Ok(V::Vec2([self.lane(x)?, self.lane(y)?])),
            ("vec3", &[x, y, z]) => Ok(V::Vec3([self.lane(x)?, self.lane(y)?, self.lane(z)?])),
            ("vec4", &[x, y, z, w]) => Ok(V::Vec4(Rc::new([
                self.lane(x)?,
                self.lane(y)?,
                self.lane(z)?,
                self.lane(w)?,
            ]))),
            ("bytes", &[encoded]) => {
                if ast.nodes[encoded].kind != N::Literal
                    || self.token_kind(encoded) != Some(K::String)
                {
                    return Err(self.reject(id, "bytes requires base64 text"));
                }
                let data = unescape(self.source(ast.nodes[encoded].span))
                    .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
                    .ok_or_else(|| self.reject(id, "invalid base64"))?;
                buffer(self.heap, data)
            }
            _ => Err(self.reject(id, not_data)),
        }
    }
}

/// Parse HIDL data text into heap values.
pub(crate) fn from_hor(h: &mut Heap, text: &str) -> Result<V> {
    let limits = limits();
    if text.len() > limits.text_bytes {
        return Err(TOO_LARGE);
    }
    let data = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Parentheses make the parser read one expression, even one starting `{`.
    let source = format!("let data = (\n{data}\n);\n");
    let parsed = hidl_syntax::parse(&source, ParseOptions::default());
    if let Some(error) = parsed.errors.first() {
        return Err(fail(CONTEXT, &error.message));
    }
    let ast = &parsed.ast;
    let not_one = || fail(CONTEXT, "expected exactly one value");
    let [binding] = ast.nodes[ast.root].children.as_slice() else {
        return Err(not_one());
    };
    let binding = &ast.nodes[*binding];
    let [group] = binding.children.as_slice() else {
        return Err(not_one());
    };
    if binding.kind != N::Let || ast.nodes[*group].kind != N::Group {
        return Err(not_one());
    }
    let names = h.type_names().cloned();
    let mut reader = Reader {
        ast,
        heap: h,
        names,
        limits,
        count: 0,
    };
    reader.value(*group, 0)
}

// ---- applying data to a live object -------------------------------------------

fn apply_fields(h: &mut Heap, target: &V, data: &V, depth: usize) -> Result<()> {
    const APPLY: &str = "hor.apply";
    if depth > limits().depth {
        return Err(TOO_LARGE);
    }
    let &V::Object(object) = target else {
        return Err(fail(APPLY, "the target isn't an object"));
    };
    if h.object(object)?.shape().is_some() {
        return Err(fail(APPLY, "the target is a read-only record"));
    }
    for (key, value) in pairs(h, data)? {
        if key == "$type" || key.starts_with("$hidl.") {
            continue;
        }
        let Some(current) = h.object(object)?.get(&key).cloned() else {
            continue;
        };
        let value = match (&current, value) {
            (V::Closure(_), _) => continue,
            // A nested instance keeps its methods too.
            (V::Object(inner), value @ (V::Object(_) | V::Map(_)))
                if class_id(h.object(*inner)?).is_some() =>
            {
                if current != value {
                    apply_fields(h, &current, &value, depth + 1)?;
                }
                continue;
            }
            (V::F32(_), V::F64(n)) => V::F32(n as f32),
            (V::F32(_), V::Int(n)) => V::F32(n as f32),
            (V::F64(_), V::Int(n)) => V::F64(n as f64),
            (_, value) => value,
        };
        h.set_field(object, &key, value)?;
    }
    Ok(())
}

// ---- exports ------------------------------------------------------------------

fn encode(h: &mut Heap, a: &[V]) -> Result<V> {
    string(to_hor(h, &a[0], false)?)
}

fn encode_pretty(h: &mut Heap, a: &[V]) -> Result<V> {
    string(to_hor(h, &a[0], true)?)
}

fn decode(h: &mut Heap, a: &[V]) -> Result<V> {
    from_hor(h, text(a, 0)?)
}

fn try_decode(h: &mut Heap, a: &[V]) -> Result<V> {
    Ok(decode(h, a).unwrap_or(V::Null))
}

#[cfg(feature = "system")]
fn save(h: &mut Heap, a: &[V]) -> Result<V> {
    let path = text(a, 0)?;
    let mut out = to_hor(h, &a[1], true)?;
    out.push('\n');
    write_text_file("hor.save", path, out.as_bytes())?;
    Ok(V::Null)
}

#[cfg(feature = "system")]
fn load(h: &mut Heap, a: &[V]) -> Result<V> {
    let source = read_text_file("hor.load", text(a, 0)?)?;
    from_hor(h, &source)
}

#[cfg(feature = "system")]
fn try_load(h: &mut Heap, a: &[V]) -> Result<V> {
    Ok(load(h, a).unwrap_or(V::Null))
}

fn apply(h: &mut Heap, a: &[V]) -> Result<V> {
    apply_fields(h, &a[0], &a[1], 0)?;
    Ok(a[0].clone())
}

const PURE: &[Export] = &[
    export!("hor.encode"(value: "dynamic") -> "text" => encode),
    export!("hor.encode_pretty"(value: "dynamic") -> "text" => encode_pretty),
    export!("hor.decode"(text: "text") -> "dynamic" => decode),
    export!("hor.try_decode"(text: "text") -> "dynamic" => try_decode),
    export!("hor.apply"(target: "dynamic", data: "dynamic") -> "dynamic" => apply),
];

#[cfg(feature = "system")]
const FILES: &[Export] = &[
    export!("hor.save"(path: "text", value: "dynamic") -> "unit" => save),
    export!("hor.load"(path: "text") -> "dynamic" => load),
    export!("hor.try_load"(path: "text") -> "dynamic" => try_load),
];

pub(crate) const GROUPS: &[Group] = &[
    (&[], PURE),
    #[cfg(feature = "system")]
    (&[Capability::Fs], FILES),
];

pub(crate) const DOCS: &[Doc] = &[
    ("hor.encode", "Write a value as one line of HIDL data."),
    ("hor.encode_pretty", "Write a value as formatted HIDL data."),
    ("hor.decode", "Read HIDL data text without running any code."),
    ("hor.try_decode", "Read HIDL data text, or return null when it is invalid."),
    ("hor.save", "Save a value to a .hor file atomically."),
    ("hor.load", "Load a value from a .hor file."),
    ("hor.try_load", "Load a value from a .hor file, or return null."),
    (
        "hor.apply",
        "Copy matching fields of loaded data onto a live object or class instance.",
    ),
];
