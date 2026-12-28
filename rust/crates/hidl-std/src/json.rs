//! `std.json`: JSON text to heap values and back.
//!
//! Conversion goes straight between heap values and the serde streaming API,
//! never through `serde_json::Value`, so object keys keep their order. The
//! serialize wrapper and the deserialize seed are shared with `std.toml`.
//!
//! JSON objects become ordered maps and arrays become lists. Integers that fit
//! `i64` are `int`, other numbers `float`, and `-0` is `0`. Duplicate keys,
//! trailing text and numbers out of range are rejected.

use crate::support::*;
use base64::Engine as _;
use hidl_runtime::buffer::BufferElem;
use hidl_runtime::{CLASS_TAG, ClosureData, Fields};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::ser::{self, Serialize, SerializeMap, SerializeSeq, Serializer};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::io;
#[cfg(feature = "system")]
use std::{io::Read, path::Path};

pub(crate) const INVALID: Error = Error::Data("invalid data");
pub(crate) const TOO_LARGE: Error = Error::Data("core limit exceeded");
pub(crate) const CYCLE: Error = Error::Data("cyclic data");

/// The key `toml` uses to hand a datetime to a serde visitor.
const TOML_DATETIME: &str = "$__toml_private_datetime";

/// The most keys one object may have. Heap maps are searched linearly, so this
/// stays bounded even when a host raises the other limits.
pub(crate) fn field_limit(limits: Limits) -> usize {
    if limits.items <= Limits::SANDBOX.items {
        4096
    } else {
        65_536
    }
}

// ---- reading ----------------------------------------------------------------

/// State shared by every level of one document being turned into heap values.
pub(crate) struct Load<'h> {
    heap: &'h mut Heap,
    limits: Limits,
    count: usize,
    toml: bool,
    /// A limit or heap failure, kept because serde errors only carry text.
    pub(crate) failure: Option<Error>,
}

impl<'h> Load<'h> {
    pub(crate) fn new(heap: &'h mut Heap, toml: bool) -> Self {
        Self {
            heap,
            limits: limits(),
            count: 0,
            toml,
            failure: None,
        }
    }

    pub(crate) fn seed(&mut self) -> Seed<'_, 'h> {
        Seed {
            load: self,
            depth: 0,
        }
    }
}

pub(crate) struct Seed<'a, 'h> {
    load: &'a mut Load<'h>,
    depth: usize,
}

impl Seed<'_, '_> {
    fn stop<E: de::Error>(&mut self, error: Error) -> E {
        self.load.failure = Some(error);
        E::custom("stopped")
    }

    fn enter<E: de::Error>(&mut self) -> std::result::Result<(), E> {
        self.load.count += 1;
        if self.depth > self.load.limits.depth || self.load.count > self.load.limits.items {
            return Err(self.stop(TOO_LARGE));
        }
        Ok(())
    }

    fn scalar<E: de::Error>(mut self, value: V) -> std::result::Result<V, E> {
        self.enter()?;
        Ok(value)
    }

    fn text_value<E: de::Error>(mut self, text: &str) -> std::result::Result<V, E> {
        self.enter()?;
        if text.len() > self.load.limits.text_bytes {
            return Err(self.stop(TOO_LARGE));
        }
        Ok(V::Text(text.into()))
    }

    fn heap<T, E: de::Error>(
        &mut self,
        result: std::result::Result<T, hidl_runtime::Trap>,
    ) -> std::result::Result<T, E> {
        match result {
            Ok(value) => Ok(value),
            Err(trap) => Err(self.stop(trap.into())),
        }
    }
}

/// The name of an entry, which is only copied out of the document if it has an escape in it.
struct Key;

impl<'de> DeserializeSeed<'de> for Key {
    type Value = Cow<'de, str>;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl<'de> Visitor<'de> for Key {
    type Value = Cow<'de, str>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a string")
    }

    fn visit_borrowed_str<E: de::Error>(self, name: &'de str) -> std::result::Result<Self::Value, E> {
        Ok(Cow::Borrowed(name))
    }

    fn visit_str<E: de::Error>(self, name: &str) -> std::result::Result<Self::Value, E> {
        Ok(Cow::Owned(name.to_owned()))
    }

    fn visit_string<E: de::Error>(self, name: String) -> std::result::Result<Self::Value, E> {
        Ok(Cow::Owned(name))
    }
}

impl<'de> DeserializeSeed<'de> for Seed<'_, '_> {
    type Value = V;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<V, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Seed<'_, '_> {
    type Value = V;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a data value")
    }

    fn visit_unit<E: de::Error>(self) -> std::result::Result<V, E> {
        self.scalar(V::Null)
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<V, E> {
        self.scalar(V::Bool(v))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<V, E> {
        self.scalar(V::Int(v))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<V, E> {
        match i64::try_from(v) {
            Ok(v) => self.scalar(V::Int(v)),
            Err(_) => Err(E::custom(format!("{v} is too large for an int"))),
        }
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<V, E> {
        if !v.is_finite() {
            return Err(E::custom("a number is too large for a float"));
        }
        self.scalar(V::F64(v))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<V, E> {
        self.text_value(v)
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> std::result::Result<V, A::Error> {
        self.enter::<A::Error>()?;
        let made = self.load.heap.alloc_list();
        let list = self.heap::<_, A::Error>(made)?;
        let depth = self.depth + 1;
        while let Some(item) = seq.next_element_seed(Seed {
            load: &mut *self.load,
            depth,
        })? {
            let pushed = self.load.heap.push(list, item);
            self.heap::<_, A::Error>(pushed)?;
        }
        Ok(V::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> std::result::Result<V, A::Error> {
        self.enter::<A::Error>()?;
        let mut key = map.next_key_seed(Key)?;
        if self.load.toml && key.as_deref() == Some(TOML_DATETIME) {
            let text = map.next_value::<String>()?;
            return Ok(V::Text(text.into()));
        }
        let made = self.load.heap.alloc_map();
        let handle = self.heap::<_, A::Error>(made)?;
        let depth = self.depth + 1;
        let cap = field_limit(self.load.limits);
        let mut fields = 0usize;
        while let Some(name) = key {
            fields += 1;
            if fields > cap || name.len() > self.load.limits.text_bytes {
                return Err(self.stop(TOO_LARGE));
            }
            let found = self
                .load
                .heap
                .map(handle)
                .map(|f| f.get(&name).is_some());
            if self.heap::<_, A::Error>(found)? {
                return Err(de::Error::custom(format!("{name:?} is there twice")));
            }
            let value = map.next_value_seed(Seed {
                load: &mut *self.load,
                depth,
            })?;
            let stored = self.load.heap.map_insert(handle, &name, value);
            self.heap::<_, A::Error>(stored)?;
            key = map.next_key_seed(Key)?;
        }
        Ok(V::Map(handle))
    }
}

/// Check integer tokens, which serde would otherwise read as floats when they do
/// not fit 64 bits, and read the integer `-0` as `0`.
fn integers<'t>(from: &str, text: &'t str) -> Result<Cow<'t, str>> {
    let bytes = text.as_bytes();
    let mut negative_zeros = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = i;
                while i < bytes.len()
                    && matches!(bytes[i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    i += 1;
                }
                let token = text.get(start..i).ok_or(INVALID)?;
                if !token.contains(['.', 'e', 'E']) {
                    if token == "-0" {
                        negative_zeros.push(start);
                    } else if token.parse::<i64>().is_err() {
                        return Err(fail(from, format!("{token} is no number that fits an int")));
                    }
                }
            }
            _ => i += 1,
        }
    }
    if negative_zeros.is_empty() {
        return Ok(Cow::Borrowed(text));
    }
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for at in negative_zeros {
        out.push_str(text.get(done..at).ok_or(INVALID)?);
        out.push(' ');
        done = at + 1;
    }
    out.push_str(text.get(done..).ok_or(INVALID)?);
    Ok(Cow::Owned(out))
}

/// Parse one JSON document into heap values, allocated in document order. `from` names the function in errors.
pub(crate) fn from_json(h: &mut Heap, from: &str, text: &str) -> Result<V> {
    if text.len() > limits().text_bytes {
        return Err(TOO_LARGE);
    }
    let text = integers(from, text)?;
    let mut load = Load::new(h, false);
    let mut deserializer = serde_json::Deserializer::from_str(&text);
    let result = load
        .seed()
        .deserialize(&mut deserializer)
        .and_then(|value| deserializer.end().map(|()| value));
    result.map_err(|error| load.failure.take().unwrap_or_else(|| fail(from, error)))
}

// ---- writing ----------------------------------------------------------------

#[derive(Clone, Copy, Default)]
pub(crate) struct Options {
    pretty: bool,
    bytes_array: bool,
    tagged: bool,
}

struct Out<'h> {
    heap: &'h Heap,
    limits: Limits,
    options: Options,
    path: RefCell<Vec<V>>,
    count: Cell<usize>,
    failure: RefCell<Option<Error>>,
}

/// A heap value as seen by a serde serializer.
pub(crate) struct Node<'a, 'h> {
    out: &'a Out<'h>,
    value: &'a V,
}

/// Run a serializer over `v`, reporting the conversion's own failure in
/// preference to the serializer's.
pub(crate) fn serialize_with<T>(
    h: &Heap,
    v: &V,
    options: Options,
    run: impl FnOnce(&Node<'_, '_>) -> Result<T>,
) -> Result<T> {
    let out = Out {
        heap: h,
        limits: limits(),
        options,
        path: RefCell::new(Vec::new()),
        count: Cell::new(0),
        failure: RefCell::new(None),
    };
    let result = run(&Node {
        out: &out,
        value: v,
    });
    result.map_err(|error| out.failure.borrow_mut().take().unwrap_or(error))
}

/// Enum identity `$hidl.case:<path>::<Enum>.<case>` as `(enum, case)`.
pub(crate) fn variant_name(shape: &str) -> Option<(&str, &str)> {
    let rest = shape.strip_prefix("$hidl.case:")?;
    let tail = rest.rsplit_once("::").map_or(rest, |(_, tail)| tail);
    tail.rsplit_once('.')
}

/// The plain name of a `<path>::<Name>` shape identity.
pub(crate) fn simple_name(identity: &str) -> &str {
    identity
        .rsplit_once("::")
        .map_or(identity, |(_, name)| name)
}

/// The class id of an instance, or `None` for any other object.
pub(crate) fn class_id(fields: &Fields) -> Option<usize> {
    let tag = fields.variant_tag()?;
    (fields.shape().is_none() && tag & CLASS_TAG != 0).then(|| (tag & !CLASS_TAG) as usize)
}

/// Whether a field is part of an object's data, as opposed to a method, a
/// bound host method or an event's subscriber list.
pub(crate) fn data_field(h: &Heap, instance: bool, key: &str, value: &V) -> bool {
    if instance && key.starts_with("$hidl.") {
        return false;
    }
    match value {
        V::Closure(c) => {
            !instance
                && !h
                    .closure(*c)
                    .is_ok_and(|data| data.function == ClosureData::BOUND_HOST)
        }
        _ => true,
    }
}

impl Node<'_, '_> {
    fn stop<E: ser::Error>(&self, error: Error) -> E {
        *self.out.failure.borrow_mut() = Some(error);
        E::custom("value cannot be encoded")
    }

    fn open<E: ser::Error>(&self) -> std::result::Result<(), E> {
        if self.out.path.borrow().contains(self.value) {
            return Err(self.stop(CYCLE));
        }
        self.out.path.borrow_mut().push(self.value.clone());
        Ok(())
    }

    fn close(&self) {
        self.out.path.borrow_mut().pop();
    }

    fn child<'b>(&'b self, value: &'b V) -> Node<'b, 'b> {
        Node {
            out: self.out,
            value,
        }
    }

    fn number<S: Serializer>(&self, v: f64, s: S) -> std::result::Result<S::Ok, S::Error> {
        if !v.is_finite() {
            return Err(self.stop(INVALID));
        }
        s.serialize_f64(v)
    }

    fn measure<S: Serializer>(&self, v: f64, unit: &str, s: S) -> std::result::Result<S::Ok, S::Error> {
        if !v.is_finite() {
            return Err(self.stop(INVALID));
        }
        s.serialize_str(&format!("{v}{unit}"))
    }

    fn items<S: Serializer>(&self, items: &[V], s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(items.len()))?;
        for item in items {
            seq.serialize_element(&self.child(item))?;
        }
        seq.end()
    }

    fn object<S: Serializer>(
        &self,
        fields: &Fields,
        is_object: bool,
        s: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let heap = self.out.heap;
        let tagged = self.out.options.tagged;
        if is_object && let Some((ty, case)) = fields.shape().and_then(variant_name) {
            if fields.iter().len() == 0 {
                return s.serialize_str(case);
            }
            let payload = Payload {
                node: self,
                fields,
            };
            let mut map = s.serialize_map(None)?;
            if tagged {
                map.serialize_entry("$type", ty)?;
            }
            map.serialize_entry(case, &payload)?;
            return map.end();
        }
        let class = if is_object { class_id(fields) } else { None };
        let name = match class {
            Some(id) => heap
                .type_names()
                .and_then(|names| names.classes.get(id))
                .map(|class| class.name.as_str()),
            None if is_object => fields
                .shape()
                .filter(|shape| !shape.starts_with('#'))
                .map(simple_name),
            None => None,
        };
        if fields.iter().len() > field_limit(self.out.limits) {
            return Err(self.stop(TOO_LARGE));
        }
        let mut map = s.serialize_map(None)?;
        let name = if tagged { name } else { None };
        if let Some(name) = name {
            map.serialize_entry("$type", name)?;
        }
        for (key, value) in fields.iter() {
            let key = key.as_str();
            if is_object && !data_field(heap, class.is_some(), key, value) {
                continue;
            }
            if name.is_some() && key == "$type" {
                continue;
            }
            map.serialize_entry(key, &self.child(value))?;
        }
        map.end()
    }
}

/// The payload of an enum variant, as an array.
struct Payload<'a, 'b, 'h> {
    node: &'b Node<'a, 'h>,
    fields: &'b Fields,
}

impl Serialize for Payload<'_, '_, '_> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(self.fields.iter().len()))?;
        for (_, value) in self.fields.iter() {
            seq.serialize_element(&self.node.child(value))?;
        }
        seq.end()
    }
}

impl Serialize for Node<'_, '_> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let out = self.out;
        out.count.set(out.count.get() + 1);
        if out.path.borrow().len() > out.limits.depth || out.count.get() > out.limits.items {
            return Err(self.stop(TOO_LARGE));
        }
        let heap = out.heap;
        match self.value {
            V::Null => s.serialize_unit(),
            V::Bool(b) => s.serialize_bool(*b),
            V::Int(n) => s.serialize_i64(*n),
            // A number alone would not say of what. These are written as in a script.
            V::Frames(n) => s.serialize_str(&format!("{n}fr")),
            V::Px(n) => self.measure(*n, "px", s),
            V::Pt(n) => self.measure(*n, "pt", s),
            V::Em(n) => self.measure(*n, "em", s),
            V::Percent(n) => self.measure(*n, "%", s),
            V::Degrees(n) => self.measure(*n, "deg", s),
            V::Milliseconds(n) => self.measure(*n, "ms", s),
            V::Seconds(n) => self.measure(*n, "s", s),
            V::F32(n) if n.is_finite() => s.serialize_f32(*n),
            V::F64(n) => self.number(*n, s),
            V::Text(t) | V::Motion(t) => s.serialize_str(t.as_str()),
            V::Version([a, b, c]) => s.serialize_str(&format!("{a}.{b}.{c}")),
            // A matrix is sixteen numbers, column after column, as in glTF.
            V::Vec2(_) | V::Vec3(_) | V::Vec4(_) | V::Quat(_) | V::Mat4(_) => {
                let lanes = match self.value {
                    V::Quat(q) => q.as_slice(),
                    V::Mat4(m) => m.as_slice(),
                    vector => vector.lanes().unwrap_or_default(),
                };
                if lanes.iter().any(|lane| !lane.is_finite()) {
                    return Err(self.stop(INVALID));
                }
                let mut seq = s.serialize_seq(Some(lanes.len()))?;
                for lane in lanes {
                    seq.serialize_element(lane)?;
                }
                seq.end()
            }
            V::Buffer(b) => {
                let data = match heap.buffer(*b) {
                    Ok(data) => data,
                    Err(trap) => return Err(self.stop(trap.into())),
                };
                if data.elem == BufferElem::U8 {
                    // Checked before building the text, which is larger than the bytes.
                    if data.bytes.len() > out.limits.text_bytes {
                        return Err(self.stop(TOO_LARGE));
                    }
                    if !out.options.bytes_array {
                        let text = base64::engine::general_purpose::STANDARD.encode(&data.bytes);
                        return s.serialize_str(&text);
                    }
                }
                let mut seq = s.serialize_seq(Some(data.len()))?;
                for index in 0..data.len() {
                    match data.get(index) {
                        Ok(V::Int(n)) => seq.serialize_element(&n)?,
                        Ok(V::F32(n)) if n.is_finite() => seq.serialize_element(&n)?,
                        Ok(V::F64(n)) if n.is_finite() => seq.serialize_element(&n)?,
                        _ => return Err(self.stop(INVALID)),
                    }
                }
                seq.end()
            }
            V::List(l) | V::Tuple(l) => {
                let items = match heap.list(*l) {
                    Ok(items) => items,
                    Err(trap) => return Err(self.stop(trap.into())),
                };
                self.open()?;
                let done = self.items(items, s);
                self.close();
                done
            }
            V::Object(o) => {
                let fields = match heap.object(*o) {
                    Ok(fields) => fields,
                    Err(trap) => return Err(self.stop(trap.into())),
                };
                self.open()?;
                let done = self.object(fields, true, s);
                self.close();
                done
            }
            V::Map(m) => {
                let fields = match heap.map(*m) {
                    Ok(fields) => fields,
                    Err(trap) => return Err(self.stop(trap.into())),
                };
                self.open()?;
                let done = self.object(fields, false, s);
                self.close();
                done
            }
            _ => Err(self.stop(INVALID)),
        }
    }
}

/// A byte sink that refuses to grow past the text limit.
struct Bounded {
    bytes: Vec<u8>,
    limit: usize,
}

impl io::Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(io::Error::other("limit"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_json(h: &Heap, v: &V, options: Options) -> Result<String> {
    serialize_with(h, v, options, |node| {
        let mut sink = Bounded {
            bytes: Vec::new(),
            limit: limits().text_bytes,
        };
        let result = if options.pretty {
            node.serialize(&mut serde_json::Serializer::pretty(&mut sink))
        } else {
            node.serialize(&mut serde_json::Serializer::new(&mut sink))
        };
        result.map_err(|e| if e.is_io() { TOO_LARGE } else { INVALID })?;
        String::from_utf8(sink.bytes).map_err(|_| INVALID)
    })
}

/// Encode a value as JSON text, compact or with a two-space indent.
pub(crate) fn to_json(h: &Heap, v: &V, pretty: bool) -> Result<String> {
    write_json(
        h,
        v,
        Options {
            pretty,
            ..Options::default()
        },
    )
}

// ---- files --------------------------------------------------------------------

/// Read a UTF-8 file of at most the text limit, without its byte order mark.
#[cfg(feature = "system")]
pub(crate) fn read_text_file(context: &str, path: &str) -> Result<String> {
    let max = limits().text_bytes;
    let file = std::fs::File::open(path).map_err(|e| fail(context, format!("{path}: {e}")))?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| fail(context, format!("{path}: {e}")))?;
    if bytes.len() > max {
        return Err(fail(context, format!("{path}: file exceeds the text limit")));
    }
    let mut text = String::from_utf8(bytes)
        .map_err(|_| fail(context, format!("{path}: file is not UTF-8")))?;
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    Ok(text)
}

/// Replace a file atomically, creating its parent directories.
#[cfg(feature = "system")]
pub(crate) fn write_text_file(context: &str, path: &str, data: &[u8]) -> Result<()> {
    let target = Path::new(path);
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| fail(context, format!("{path}: {e}")))?;
    }
    write_atomic(target, data).map_err(|e| fail(context, format!("{path}: {e}")))
}

// ---- exports ------------------------------------------------------------------

fn parse(h: &mut Heap, a: &[V]) -> Result<V> {
    if matches!(&a[0], V::Text(s) if s.as_str().len() > limits().text_bytes) {
        return Err(TOO_LARGE);
    }
    from_json(h, "json.parse", text(a, 0)?)
}

fn try_parse(h: &mut Heap, a: &[V]) -> Result<V> {
    Ok(parse(h, a).unwrap_or(V::Null))
}

fn stringify(h: &mut Heap, a: &[V]) -> Result<V> {
    string(to_json(h, &a[0], false)?)
}

fn stringify_pretty(h: &mut Heap, a: &[V]) -> Result<V> {
    string(to_json(h, &a[0], true)?)
}

fn encode(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "json.encode";
    let mut options = Options::default();
    // Another name here has to go into `library::OPTIONS` of the compiler, or the check refuses it.
    for (key, value) in pairs(h, &a[1])? {
        match (key.as_str(), &value) {
            ("pretty", V::Bool(b)) => options.pretty = *b,
            ("tagged", V::Bool(b)) => options.tagged = *b,
            ("bytes", V::Text(s)) if s.as_str() == "base64" => options.bytes_array = false,
            ("bytes", V::Text(s)) if s.as_str() == "array" => options.bytes_array = true,
            _ => return Err(fail(CONTEXT, format!("unsupported option `{key}`"))),
        }
    }
    string(write_json(h, &a[0], options)?)
}

#[cfg(feature = "system")]
fn read_file(h: &mut Heap, a: &[V]) -> Result<V> {
    let path = text(a, 0)?;
    let source = read_text_file("json.read_file", path)?;
    from_json(h, &format!("json.read_file: {path}"), &source)
}

#[cfg(feature = "system")]
fn write_file(h: &mut Heap, a: &[V]) -> Result<V> {
    arity(a, 2, 3)?;
    let path = text(a, 0)?;
    let pretty = opt_bool(a, 2, false)?;
    let out = to_json(h, &a[1], pretty)?;
    write_text_file("json.write_file", path, out.as_bytes())?;
    Ok(V::Null)
}

/// One reference token of an RFC 6901 pointer with `~1` and `~0` decoded.
fn token(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '~' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '0' => '~',
            '1' => '/',
            _ => return None,
        });
    }
    Some(out)
}

fn index(token: &str) -> Option<usize> {
    let canonical = token == "0"
        || !token.starts_with('0') && token.bytes().all(|b| b.is_ascii_digit());
    if canonical { token.parse().ok() } else { None }
}

fn get_path(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "json.get_path";
    let pointer = text(a, 1)?;
    if pointer.is_empty() {
        return Ok(a[0].clone());
    }
    let Some(rest) = pointer.strip_prefix('/') else {
        return Err(fail(CONTEXT, "a pointer is empty or starts with `/`"));
    };
    let mut value = a[0].clone();
    for raw in rest.split('/') {
        let key = token(raw).ok_or_else(|| fail(CONTEXT, "invalid `~` escape"))?;
        let next = match &value {
            V::Object(o) => h.object(*o)?.get(&key).cloned(),
            V::Map(m) => h.map(*m)?.get(&key).cloned(),
            V::List(l) | V::Tuple(l) => {
                let items = h.list(*l)?;
                index(&key).and_then(|i| items.get(i).cloned())
            }
            _ => None,
        };
        match next {
            Some(next) => value = next,
            None => return Ok(V::Null),
        }
    }
    Ok(value)
}

const PURE: &[Export] = &[
    export!("json.parse"(source: "text") -> "dynamic" => parse),
    export!("json.try_parse"(source: "text") -> "dynamic" => try_parse),
    export!("json.stringify"(value: "dynamic") -> "text" => stringify),
    export!("json.stringify_pretty"(value: "dynamic") -> "text" => stringify_pretty),
    export!("json.encode"(value: "dynamic", options: "map") -> "text" => encode),
    export!("json.get_path"(value: "dynamic", pointer: "text") -> "dynamic" => get_path),
];

#[cfg(feature = "system")]
const FILES: &[Export] = &[
    export!("json.read_file"(path: "text") -> "dynamic" => read_file),
    export_opt!("json.write_file"(path: "text", value: "dynamic", pretty: "bool?") -> "unit" => write_file),
];

pub(crate) const GROUPS: &[Group] = &[
    (&[], PURE),
    #[cfg(feature = "system")]
    (&[Capability::Fs], FILES),
];

pub(crate) const DOCS: &[Doc] = &[
    ("json.parse", "Make a value of JSON text. With a type, `let save: Save = json.parse(text)`, it becomes a struct, otherwise maps and lists."),
    ("json.try_parse", "Like `json.parse`, but `null` if the text or a value in it doesn't fit, `let save: Save? = json.try_parse(text)`."),
    ("json.stringify", "Make JSON text of a value, which `json.parse` reads again."),
    ("json.stringify_pretty", "Like `json.stringify`, with a line for each value."),
    ("json.encode", "Encode a value as JSON with `pretty`, `bytes` and `tagged` options."),
    ("json.get_path", "The value at an RFC 6901 JSON Pointer, or null."),
    ("json.read_file", "Read a JSON file, as `json.parse` does with a text, `let save: Save = json.read_file(path)`."),
    ("json.write_file", "Write a value to a JSON file atomically."),
];
