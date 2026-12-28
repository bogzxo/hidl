//! Shared plumbing for the system library modules: export tables, argument readers,
//! value builders, per-thread resource handles and safe file access.

pub(crate) use crate::Capability;
pub(crate) use hidl_runtime::{
    Heap, Value as V,
    bindings::{Error, Export, Result},
};

use hidl_runtime::{BufferData, Fields, buffer::BufferElem};
use std::cell::Cell;

#[cfg(feature = "system")]
mod system;
#[cfg(feature = "system")]
pub(crate) use system::*;

// ---- export tables -------------------------------------------------------------

/// `export!("fs.exists"(path: "text") -> "bool" => exists)`: a function of fixed arity.
macro_rules! export {
    ($name:literal ($($arg:ident : $ty:literal),* $(,)?) -> $out:literal => $call:expr) => {
        $crate::support::Export::allocating(
            concat!("core.", $name),
            &[$((stringify!($arg), $ty)),*],
            $out,
            $call,
        )
    };
}

/// Same shape as `export!`, for functions with trailing optional (`"…?"`) parameters.
/// The body must begin with `arity(a, min, max)?`.
macro_rules! export_opt {
    ($name:literal ($($arg:ident : $ty:literal),* $(,)?) -> $out:literal => $call:expr) => {
        $crate::support::Export::allocating_variadic(
            concat!("core.", $name),
            &[$((stringify!($arg), $ty)),*],
            $out,
            $call,
        )
    };
}

pub(crate) use {export, export_opt};

pub(crate) type Group = (&'static [Capability], &'static [Export]);
pub(crate) type Doc = (&'static str, &'static str);
pub(crate) type HandleKind = (&'static str, &'static [(&'static str, &'static str)]);

// ---- failures -------------------------------------------------------------------

/// A recoverable host failure carrying a message.
pub(crate) fn fail(context: &str, detail: impl std::fmt::Display) -> Error {
    Error::Failed(format!("{context}: {detail}"))
}

/// `Error::Arity` unless `min <= a.len() <= max`.
pub(crate) fn arity(a: &[V], min: usize, max: usize) -> Result<()> {
    if a.len() < min || a.len() > max {
        return Err(Error::Arity {
            expected: if a.len() < min { min } else { max },
            actual: a.len(),
        });
    }
    Ok(())
}

// ---- limits ---------------------------------------------------------------------

/// Upper bounds on the data one library call may read or produce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub text_bytes: usize,
    pub items: usize,
    pub depth: usize,
    pub io_bytes: usize,
}

impl Limits {
    /// Limits for untrusted or embedded scripts.
    pub const SANDBOX: Self = Self {
        text_bytes: 1 << 20,
        items: 65_536,
        depth: 48,
        io_bytes: 1 << 20,
    };
    /// Limits for programs run by their own author.
    pub const HOST: Self = Self {
        text_bytes: 64 << 20,
        items: 4 << 20,
        depth: 128,
        io_bytes: 1 << 30,
    };
}

thread_local! {
    static LIMITS: Cell<Limits> = const { Cell::new(Limits::SANDBOX) };
}

/// The limits of this thread: [`Limits::SANDBOX`] until a host raises them.
pub(crate) fn limits() -> Limits {
    LIMITS.with(Cell::get)
}

pub(crate) fn set_limits(limits: Limits) {
    LIMITS.with(|current| current.set(limits));
}

const TOO_MUCH_TEXT: Error = Error::Data("text limit exceeded");
const TOO_MANY_ITEMS: Error = Error::Data("item limit exceeded");
const TOO_MANY_BYTES: Error = Error::Data("byte limit exceeded");

// ---- argument readers -----------------------------------------------------------

fn argument(a: &[V], i: usize) -> Result<&V> {
    a.get(i).ok_or(Error::Argument(i))
}

pub(crate) fn text<'a>(a: &'a [V], i: usize) -> Result<&'a str> {
    match argument(a, i)? {
        V::Text(s) if s.as_str().len() <= limits().text_bytes => Ok(s.as_str()),
        V::Text(_) => Err(TOO_MUCH_TEXT),
        _ => Err(Error::Argument(i)),
    }
}

pub(crate) fn int(a: &[V], i: usize) -> Result<i64> {
    match argument(a, i)? {
        V::Int(n) => Ok(*n),
        _ => Err(Error::Argument(i)),
    }
}

pub(crate) fn float(a: &[V], i: usize) -> Result<f64> {
    match argument(a, i)? {
        V::Int(n) => Ok(*n as f64),
        V::F32(n) => Ok(f64::from(*n)),
        V::F64(n) => Ok(*n),
        _ => Err(Error::Argument(i)),
    }
}

#[cfg(feature = "server")]
pub(crate) fn boolean(a: &[V], i: usize) -> Result<bool> {
    match argument(a, i)? {
        V::Bool(value) => Ok(*value),
        _ => Err(Error::Argument(i)),
    }
}

/// Whether argument `i` was given and is not `null`.
pub(crate) fn present(a: &[V], i: usize) -> bool {
    a.get(i).is_some_and(|value| !matches!(value, V::Null))
}

#[cfg(feature = "system")]
pub(crate) fn opt_text<'a>(a: &'a [V], i: usize) -> Result<Option<&'a str>> {
    present(a, i).then(|| text(a, i)).transpose()
}

pub(crate) fn opt_int(a: &[V], i: usize) -> Result<Option<i64>> {
    present(a, i).then(|| int(a, i)).transpose()
}

#[cfg(feature = "system")]
pub(crate) fn opt_bool(a: &[V], i: usize, default: bool) -> Result<bool> {
    if present(a, i) {
        boolean(a, i)
    } else {
        Ok(default)
    }
}

/// `Buffer<u8>` bytes, the UTF-8 bytes of a text, or a list of ints in 0..=255.
pub(crate) fn bytes(h: &Heap, a: &[V], i: usize) -> Result<Vec<u8>> {
    let cap = limits().io_bytes;
    match argument(a, i)? {
        V::Text(s) if s.as_str().len() <= cap => Ok(s.as_str().as_bytes().to_vec()),
        V::Text(_) => Err(TOO_MANY_BYTES),
        V::Buffer(buffer) => {
            let data = h.buffer(*buffer)?;
            if data.elem != BufferElem::U8 {
                return Err(Error::Argument(i));
            }
            if data.bytes.len() > cap {
                return Err(TOO_MANY_BYTES);
            }
            Ok(data.bytes.clone())
        }
        value @ (V::List(_) | V::Tuple(_)) => {
            let items = list(h, value)?;
            if items.len() > cap {
                return Err(TOO_MANY_BYTES);
            }
            items
                .iter()
                .map(|item| match item {
                    V::Int(n) => u8::try_from(*n).map_err(|_| Error::Argument(i)),
                    _ => Err(Error::Argument(i)),
                })
                .collect()
        }
        _ => Err(Error::Argument(i)),
    }
}

/// The fields of an Object or Map.
pub(crate) fn fields<'a>(h: &'a Heap, v: &V) -> Result<&'a Fields> {
    match v {
        V::Object(object) => Ok(h.object(*object)?),
        V::Map(map) => Ok(h.map(*map)?),
        _ => Err(Error::Argument(0)),
    }
}

#[cfg(feature = "links")]
pub(crate) fn field<'a>(h: &'a Heap, v: &V, key: &str) -> Result<Option<&'a V>> {
    Ok(fields(h, v)?.get(key))
}

/// Owned snapshot of an Object or Map in insertion order. `Null` gives an empty list.
pub(crate) fn pairs(h: &Heap, v: &V) -> Result<Vec<(String, V)>> {
    if matches!(v, V::Null) {
        return Ok(Vec::new());
    }
    Ok(fields(h, v)?
        .iter()
        .map(|(key, value)| (key.as_str().to_owned(), value.clone()))
        .collect())
}

/// As [`pairs`], with scalar values rendered as text. Entries holding `null` are left out.
#[cfg(feature = "links")]
pub(crate) fn text_pairs(h: &Heap, v: &V) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for (key, value) in pairs(h, v)? {
        let value = match value {
            V::Null => continue,
            V::Text(s) => s.as_str().to_owned(),
            V::Bool(b) => b.to_string(),
            V::Int(n) => n.to_string(),
            V::F32(n) => n.to_string(),
            V::F64(n) => n.to_string(),
            _ => return Err(Error::Argument(0)),
        };
        out.push((key, value));
    }
    Ok(out)
}

/// An id that is unique in this process, is never reused and starts at 1.
#[cfg(feature = "links")]
pub(crate) fn next_id() -> i64 {
    use std::sync::atomic::{AtomicI64, Ordering};
    static NEXT_ID: AtomicI64 = AtomicI64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Attach one bound method to an ordinary unsealed object (`response.json()`).
#[cfg(feature = "links")]
pub(crate) fn bind_method(
    h: &mut Heap,
    object: &V,
    method: &str,
    export: &'static str,
) -> Result<()> {
    let V::Object(target) = object else {
        return Err(Error::Argument(0));
    };
    let closure = h.alloc_bound_host(object.clone(), export)?;
    h.set_field(*target, method, V::Closure(closure))?;
    Ok(())
}

/// The items of a List or Tuple.
pub(crate) fn list<'a>(h: &'a Heap, v: &V) -> Result<&'a [V]> {
    match v {
        V::List(items) | V::Tuple(items) => Ok(h.list(*items)?),
        _ => Err(Error::Argument(0)),
    }
}

pub(crate) fn text_list(h: &Heap, v: &V) -> Result<Vec<String>> {
    list(h, v)?
        .iter()
        .map(|item| match item {
            V::Text(s) => Ok(s.as_str().to_owned()),
            _ => Err(Error::Argument(0)),
        })
        .collect()
}

// ---- value builders -------------------------------------------------------------

pub(crate) fn string(s: impl Into<String>) -> Result<V> {
    let s: String = s.into();
    if s.len() > limits().text_bytes {
        return Err(TOO_MUCH_TEXT);
    }
    Ok(V::Text(s.into()))
}

/// A new `Buffer<u8>` holding `bytes`.
pub(crate) fn buffer(h: &mut Heap, bytes: Vec<u8>) -> Result<V> {
    if bytes.len() > limits().io_bytes {
        return Err(TOO_MANY_BYTES);
    }
    Ok(V::Buffer(h.alloc_buffer_data(BufferData {
        elem: BufferElem::U8,
        bytes,
    })?))
}

pub(crate) fn list_of(h: &mut Heap, items: Vec<V>) -> Result<V> {
    if items.len() > limits().items {
        return Err(TOO_MANY_ITEMS);
    }
    Ok(V::List(h.list_from(items)?))
}

pub(crate) fn text_list_of(h: &mut Heap, items: impl IntoIterator<Item = String>) -> Result<V> {
    let cap = limits().items;
    let mut out = Vec::new();
    for item in items {
        if out.len() >= cap {
            return Err(TOO_MANY_ITEMS);
        }
        out.push(string(item)?);
    }
    list_of(h, out)
}

/// An ordered Map.
pub(crate) fn map_of(h: &mut Heap, entries: Vec<(String, V)>) -> Result<V> {
    if entries.len() > limits().items {
        return Err(TOO_MANY_ITEMS);
    }
    let map = h.alloc_map()?;
    for (key, value) in entries {
        h.map_insert(map, &key, value)?;
    }
    Ok(V::Map(map))
}

/// An unsealed Object.
pub(crate) fn object_of(h: &mut Heap, entries: Vec<(&str, V)>) -> Result<V> {
    let object = h.alloc_object()?;
    for (key, value) in entries {
        h.set_field(object, key, value)?;
    }
    Ok(V::Object(object))
}
