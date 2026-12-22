//! What only the modules of the `system` feature need: resource handles, the
//! project root, and paths and files.
use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};

thread_local! {
    static PROJECT_ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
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
