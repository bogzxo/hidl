//! Shared plumbing for the system library modules: export tables, argument readers,
//! value builders, per-thread resource handles and safe file access.

pub(crate) use crate::Capability;
pub(crate) use hidl_runtime::{
    Heap, Value as V,
    bindings::{Error, Export, Result},
};

use hidl_runtime::{BufferData, Fields, buffer::BufferElem};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};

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
    static PROJECT_ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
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

// Part of the support interface; no module needs it yet.
#[allow(dead_code)]
pub(crate) fn float(a: &[V], i: usize) -> Result<f64> {
    match argument(a, i)? {
        V::Int(n) => Ok(*n as f64),
        V::F32(n) => Ok(f64::from(*n)),
        V::F64(n) => Ok(*n),
        _ => Err(Error::Argument(i)),
    }
}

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

pub(crate) fn opt_text<'a>(a: &'a [V], i: usize) -> Result<Option<&'a str>> {
    present(a, i).then(|| text(a, i)).transpose()
}

pub(crate) fn opt_int(a: &[V], i: usize) -> Result<Option<i64>> {
    present(a, i).then(|| int(a, i)).transpose()
}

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

// ---- host resources and handles -------------------------------------------------

static NEXT_ID: AtomicI64 = AtomicI64::new(1);

/// An id that is unique in this process, is never reused and starts at 1.
pub(crate) fn next_id() -> i64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Host resources by handle id. Keep one per thread:
/// `thread_local! { static T: RefCell<Table<X>> = const { RefCell::new(Table::new()) }; }`
pub(crate) struct Table<T> {
    items: BTreeMap<i64, T>,
}

impl<T> Table<T> {
    pub(crate) const fn new() -> Self {
        Self {
            items: BTreeMap::new(),
        }
    }
    pub(crate) fn insert(&mut self, id: i64, item: T) {
        self.items.insert(id, item);
    }
    pub(crate) fn get_mut(&mut self, id: i64) -> Option<&mut T> {
        self.items.get_mut(&id)
    }
    pub(crate) fn remove(&mut self, id: i64) -> Option<T> {
        self.items.remove(&id)
    }
    pub(crate) fn ids(&self) -> Vec<i64> {
        self.items.keys().copied().collect()
    }
    // Part of the support interface; no module needs it yet.
    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }
}

fn shape_of(kind: &str) -> String {
    format!("#std.{kind}")
}

/// A sealed object `{ kind, id, <extra>.., <method>.. }`. Each method is bound to the
/// named export and receives the handle as its first argument.
pub(crate) fn new_handle(
    h: &mut Heap,
    kind: &'static str,
    id: i64,
    methods: &[(&'static str, &'static str)],
    extra: Vec<(&str, V)>,
) -> Result<V> {
    let object = h.alloc_object()?;
    h.set_field(object, "kind", V::Text(kind.into()))?;
    h.set_field(object, "id", V::Int(id))?;
    for (key, value) in extra {
        h.set_field(object, key, value)?;
    }
    for &(method, export) in methods {
        let closure = h.alloc_bound_host(V::Object(object), export)?;
        h.set_field(object, method, V::Closure(closure))?;
    }
    h.seal_object(object, &shape_of(kind), None)?;
    Ok(V::Object(object))
}

/// The id of a handle of exactly this kind.
pub(crate) fn handle_id(h: &Heap, v: &V, kind: &'static str) -> Result<i64> {
    let wrong = || Error::Failed(format!("expected a {kind} handle"));
    let V::Object(object) = v else {
        return Err(wrong());
    };
    let fields = h.object(*object)?;
    if fields.shape() != Some(shape_of(kind).as_str()) {
        return Err(wrong());
    }
    match fields.get("id") {
        Some(V::Int(id)) => Ok(*id),
        _ => Err(wrong()),
    }
}

/// Attach one bound method to an ordinary unsealed object (`response.json()`).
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

// ---- paths and files ------------------------------------------------------------

pub(crate) fn project_root() -> Option<PathBuf> {
    PROJECT_ROOT.with(|root| root.borrow().clone())
}

pub(crate) fn set_project_root(root: Option<PathBuf>) {
    PROJECT_ROOT.with(|current| *current.borrow_mut() = root);
}

/// Join an untrusted relative entry name under `root`.
///
/// Both `/` and `\` separate components, on every platform. Rejected: absolute paths,
/// drive and UNC prefixes, `..` components, NUL, and names that leave nothing to join.
/// On Windows also rejected: `:` (drives and alternate streams), other characters a
/// file name cannot hold, reserved device names, and trailing dots or spaces (which
/// Windows strips, so that `.. ` would mean `..`).
///
/// This is a check of the name only. A caller that must not follow links has to check
/// the file system itself.
pub(crate) fn safe_join(root: &Path, entry: &str) -> Result<PathBuf> {
    let reject = || fail("path", format!("unsafe relative path `{}`", entry.escape_debug()));
    let drive = entry.as_bytes().get(1) == Some(&b':')
        && entry.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    if drive || entry.contains('\0') || entry.starts_with(['/', '\\']) {
        return Err(reject());
    }
    let mut out = root.to_path_buf();
    let mut joined = false;
    for part in entry.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || (cfg!(windows) && !windows_name_is_safe(part)) {
            return Err(reject());
        }
        out.push(part);
        joined = true;
    }
    if joined { Ok(out) } else { Err(reject()) }
}

/// Whether Windows takes `name` literally, as an ordinary file name.
fn windows_name_is_safe(name: &str) -> bool {
    if name.ends_with(['.', ' '])
        || name.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c))
    {
        return false;
    }
    // A device name stays a device with any extension: `NUL.txt` is `NUL`.
    let stem = name.split('.').next().unwrap_or_default().trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) {
        return false;
    }
    let numbered = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"));
    !numbered.is_some_and(|digit| {
        let mut chars = digit.chars();
        matches!(
            (chars.next(), chars.next()),
            (Some('0'..='9' | '¹' | '²' | '³'), None)
        )
    })
}

/// Write to a new sibling file, flush it, then rename it over `path`, so that a reader
/// never sees a partly written file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the path does not name a file")
    })?;
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(format!(".{}-{}.tmp", std::process::id(), next_id()));
    let temporary = path.with_file_name(temporary_name);
    let mut file = std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all())
        .and_then(|()| keep_permissions(path, &file));
    drop(file);
    let result = written.and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        // The temporary file is ours: it was created with `create_new` above.
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// Carry the mode of an existing file over to its replacement.
#[cfg(unix)]
fn keep_permissions(path: &Path, file: &std::fs::File) -> io::Result<()> {
    match std::fs::metadata(path) {
        Ok(existing) => file.set_permissions(existing.permissions()),
        Err(_) => Ok(()),
    }
}

#[cfg(not(unix))]
fn keep_permissions(_path: &Path, _file: &std::fs::File) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_keeps_relative_entries_under_the_root() {
        let root = Path::new("root");
        for (entry, expected) in [
            ("a.txt", "root/a.txt"),
            ("a/b/c", "root/a/b/c"),
            ("a\\b", "root/a/b"),
            ("./a//./b/", "root/a/b"),
            ("...a", "root/...a"),
            ("console.log", "root/console.log"),
            ("com10", "root/com10"),
        ] {
            assert_eq!(
                safe_join(root, entry).ok(),
                Some(PathBuf::from(expected)),
                "{entry}"
            );
        }
    }

    #[test]
    fn safe_join_rejects_escapes() {
        let root = Path::new("root");
        for entry in [
            "",
            ".",
            "./",
            "..",
            "../a",
            "a/../../b",
            "a\\..\\b",
            "..\\a",
            "/etc/passwd",
            "\\windows",
            "\\\\server\\share\\x",
            "//server/share/x",
            "C:\\x",
            "c:x",
            "a\0b",
        ] {
            assert!(safe_join(root, entry).is_err(), "{entry:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn safe_join_rejects_names_windows_rewrites() {
        let root = Path::new("root");
        for entry in [
            "CON",
            "nul",
            "NUL.txt",
            "aux .c",
            "a/COM1",
            "lpt9.log",
            "com¹",
            "conin$",
            "a.",
            "a ",
            ".. ",
            "...",
            "a:stream",
            "a/C:/b",
            "what?",
            "a*b",
        ] {
            assert!(safe_join(root, entry).is_err(), "{entry:?}");
        }
    }

    #[test]
    fn write_atomic_creates_and_replaces() {
        let dir = std::env::temp_dir().join(format!(
            "hidl-std-atomic-{}-{}",
            std::process::id(),
            next_id()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("file.txt");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
