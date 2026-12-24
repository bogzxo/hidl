//! `std.toml`: TOML text to heap values and back.
//!
//! Tables become ordered maps, arrays lists and datetimes text. Keys keep their
//! document order, because values go straight from the serde stream to the heap.

use crate::json::{Load, Options, serialize_with};
use crate::support::*;
use serde::de::DeserializeSeed;

fn parse(h: &mut Heap, a: &[V]) -> Result<V> {
    let source = text(a, 0)?;
    let mut load = Load::new(h, true);
    let result = load
        .seed()
        .deserialize(::toml::de::Deserializer::new(source));
    result.map_err(|error| {
        load.failure
            .take()
            .unwrap_or_else(|| fail("toml.parse", error))
    })
}

fn try_parse(h: &mut Heap, a: &[V]) -> Result<V> {
    Ok(parse(h, a).unwrap_or(V::Null))
}

fn stringify(h: &mut Heap, a: &[V]) -> Result<V> {
    if !matches!(a[0], V::Object(_) | V::Map(_)) {
        return Err(fail("toml.stringify", "the top-level value must be a table"));
    }
    let out = serialize_with(h, &a[0], Options::default(), |node| {
        ::toml::to_string(node).map_err(|e| fail("toml.stringify", e))
    })?;
    string(out)
}

const PURE: &[Export] = &[
    export!("toml.parse"(source: "text") -> "map" => parse),
    export!("toml.try_parse"(source: "text") -> "map" => try_parse),
    export!("toml.stringify"(value: "dynamic") -> "text" => stringify),
];

pub(crate) const GROUPS: &[Group] = &[(&[], PURE)];

pub(crate) const DOCS: &[Doc] = &[
    ("toml.parse", "Make a value of TOML text. With a type, `let settings: Settings = toml.parse(text)`, it becomes a struct, otherwise maps and lists."),
    ("toml.try_parse", "Like `toml.parse`, but `null` if the text or a value in it doesn't fit."),
    ("toml.stringify", "Encode a map or object as TOML text."),
];
