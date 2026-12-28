//! `std.fs`: files and directories. Every function needs the `fs` capability.
//! Relative paths are resolved against the working directory of the process.

use crate::support::*;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Fs], FILES)];

const FILES: &[Export] = &[
    export!("fs.read_text"(path: "text") -> "text" => read_text),
    export!("fs.try_read_text"(path: "text") -> "text?" => try_read_text),
    export!("fs.read_bytes"(path: "text") -> "Buffer<u8>" => read_bytes),
    export!("fs.read_lines"(path: "text") -> "list<text>" => read_lines),
    export_opt!("fs.write_text"(path: "text", content: "text", atomic: "bool?") -> "unit" => write_text),
    export_opt!("fs.write_bytes"(path: "text", data: "dynamic", atomic: "bool?") -> "unit" => write_bytes),
    export!("fs.append_text"(path: "text", content: "text") -> "unit" => append_text),
    export!("fs.exists"(path: "text") -> "bool" => exists),
    export!("fs.is_file"(path: "text") -> "bool" => is_file),
    export!("fs.is_dir"(path: "text") -> "bool" => is_dir),
    export!("fs.mkdir_all"(path: "text") -> "unit" => mkdir_all),
    export!("fs.remove_file"(path: "text") -> "unit" => remove_file),
    export_opt!("fs.remove_dir"(path: "text", recursive: "bool?") -> "unit" => remove_dir),
    export!("fs.copy"(from: "text", to: "text") -> "unit" => copy),
    export!("fs.rename"(from: "text", to: "text") -> "unit" => rename),
    export!("fs.list_dir"(path: "text") -> "list<text>" => list_dir),
    export_opt!("fs.walk"(path: "text", max_depth: "int?") -> "list<FileEntry>" => walk),
    export!("fs.glob"(pattern: "text") -> "list<text>" => glob),
    export!("fs.stat"(path: "text") -> "FileInfo" => stat),
    export!("fs.data_dir"(name: "text") -> "text" => data_dir),
    export!("fs.temp_dir"() -> "text" => temp_dir),
    export_opt!("fs.temp_file"(prefix: "text?") -> "text" => temp_file),
];

pub(crate) const DOCS: &[Doc] = &[
    ("fs.read_text", "Read a whole UTF-8 file as text."),
    (
        "fs.try_read_text",
        "Read a whole UTF-8 file as text, or `null` when that is not possible.",
    ),
    ("fs.read_bytes", "Read a whole file as bytes."),
    ("fs.read_lines", "Read a UTF-8 file as a list of lines."),
    (
        "fs.write_text",
        "Create or replace a file with text. Pass `true` to replace it atomically.",
    ),
    (
        "fs.write_bytes",
        "Create or replace a file with bytes. Pass `true` to replace it atomically.",
    ),
    (
        "fs.append_text",
        "Add text at the end of a file, creating it when missing.",
    ),
    ("fs.exists", "Whether anything exists at the path."),
    ("fs.is_file", "Whether the path is a file."),
    ("fs.is_dir", "Whether the path is a directory."),
    (
        "fs.mkdir_all",
        "Create a directory and any missing parents.",
    ),
    ("fs.remove_file", "Delete a file."),
    (
        "fs.remove_dir",
        "Delete an empty directory, or a whole tree when `recursive` is `true`.",
    ),
    ("fs.copy", "Copy a file, replacing the destination."),
    ("fs.rename", "Move or rename a file or directory."),
    ("fs.list_dir", "The names in a directory, sorted."),
    (
        "fs.walk",
        "Everything under a directory, also in the directories inside of it.",
    ),
    ("fs.glob", "The paths matching a pattern such as `src/**/*.hor`."),
    (
        "fs.stat",
        "What the system knows of a file or a directory, such as its size.",
    ),
    (
        "fs.data_dir",
        "The data directory of an app, such as for its settings. Created if it doesn't exist.",
    ),
    ("fs.temp_dir", "The directory for temporary files."),
    (
        "fs.temp_file",
        "Create a new, empty temporary file and return its path.",
    ),
];

fn at<'a>(context: &'static str, path: &'a str) -> impl Fn(std::io::Error) -> Error + 'a {
    move |error| fail(context, format!("{path}: {error}"))
}

/// Read a file that may hold at most `cap` bytes.
fn load(context: &'static str, path: &str, cap: usize) -> Result<Vec<u8>> {
    let file = fs::File::open(path).map_err(at(context, path))?;
    let mut bytes = Vec::new();
    file.take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(at(context, path))?;
    if bytes.len() > cap {
        return Err(fail(
            context,
            format!("{path}: the file is larger than {cap} bytes"),
        ));
    }
    Ok(bytes)
}

fn load_text(context: &'static str, path: &str) -> Result<String> {
    let limits = limits();
    let bytes = load(context, path, limits.text_bytes.min(limits.io_bytes))?;
    String::from_utf8(bytes).map_err(|_| fail(context, format!("{path}: the file is not UTF-8")))
}

fn read_text(_: &mut Heap, a: &[V]) -> Result<V> {
    string(load_text("fs.read_text", text(a, 0)?)?)
}

fn try_read_text(_: &mut Heap, a: &[V]) -> Result<V> {
    match load_text("fs.try_read_text", text(a, 0)?) {
        Ok(content) => string(content),
        Err(_) => Ok(V::Null),
    }
}

fn read_bytes(h: &mut Heap, a: &[V]) -> Result<V> {
    let data = load("fs.read_bytes", text(a, 0)?, limits().io_bytes)?;
    buffer(h, data)
}

fn read_lines(h: &mut Heap, a: &[V]) -> Result<V> {
    let content = load_text("fs.read_lines", text(a, 0)?)?;
    text_list_of(h, content.lines().map(str::to_owned))
}

fn store(context: &'static str, path: &str, data: &[u8], atomic: bool) -> Result<V> {
    if atomic {
        write_atomic(Path::new(path), data)
    } else {
        fs::write(path, data)
    }
    .map_err(at(context, path))?;
    Ok(V::Null)
}

fn write_text(_: &mut Heap, a: &[V]) -> Result<V> {
    arity(a, 2, 3)?;
    let atomic = opt_bool(a, 2, false)?;
    store("fs.write_text", text(a, 0)?, text(a, 1)?.as_bytes(), atomic)
}

fn write_bytes(h: &mut Heap, a: &[V]) -> Result<V> {
    arity(a, 2, 3)?;
    let atomic = opt_bool(a, 2, false)?;
    let data = bytes(h, a, 1)?;
    store("fs.write_bytes", text(a, 0)?, &data, atomic)
}

fn append_text(_: &mut Heap, a: &[V]) -> Result<V> {
    let (path, content) = (text(a, 0)?, text(a, 1)?);
    fs::File::options()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut file| file.write_all(content.as_bytes()))
        .map_err(at("fs.append_text", path))?;
    Ok(V::Null)
}

fn exists(_: &mut Heap, a: &[V]) -> Result<V> {
    Ok(V::Bool(Path::new(text(a, 0)?).exists()))
}

fn is_file(_: &mut Heap, a: &[V]) -> Result<V> {
    Ok(V::Bool(Path::new(text(a, 0)?).is_file()))
}

fn is_dir(_: &mut Heap, a: &[V]) -> Result<V> {
    Ok(V::Bool(Path::new(text(a, 0)?).is_dir()))
}

fn mkdir_all(_: &mut Heap, a: &[V]) -> Result<V> {
    let path = text(a, 0)?;
    fs::create_dir_all(path).map_err(at("fs.mkdir_all", path))?;
    Ok(V::Null)
}

fn remove_file(_: &mut Heap, a: &[V]) -> Result<V> {
    let path = text(a, 0)?;
    fs::remove_file(path).map_err(at("fs.remove_file", path))?;
    Ok(V::Null)
}

fn remove_dir(_: &mut Heap, a: &[V]) -> Result<V> {
    arity(a, 1, 2)?;
    let path = text(a, 0)?;
    if opt_bool(a, 1, false)? {
        fs::remove_dir_all(path)
    } else {
        fs::remove_dir(path)
    }
    .map_err(at("fs.remove_dir", path))?;
    Ok(V::Null)
}

fn copy(_: &mut Heap, a: &[V]) -> Result<V> {
    let (from, to) = (text(a, 0)?, text(a, 1)?);
    // Copying a file onto itself would empty it.
    if let (Ok(source), Ok(target)) = (fs::canonicalize(from), fs::canonicalize(to))
        && source == target
    {
        return Err(fail(
            "fs.copy",
            format!("{from}: source and destination are the same file"),
        ));
    }
    fs::copy(from, to).map_err(|e| fail("fs.copy", format!("{from} to {to}: {e}")))?;
    Ok(V::Null)
}

fn rename(_: &mut Heap, a: &[V]) -> Result<V> {
    let (from, to) = (text(a, 0)?, text(a, 1)?);
    fs::rename(from, to).map_err(|e| fail("fs.rename", format!("{from} to {to}: {e}")))?;
    Ok(V::Null)
}

fn too_many(context: &'static str) -> Error {
    fail(context, format!("more than {} entries", limits().items))
}

fn list_dir(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "fs.list_dir";
    let path = text(a, 0)?;
    let mut names = Vec::new();
    for entry in fs::read_dir(path).map_err(at(CONTEXT, path))? {
        let entry = entry.map_err(at(CONTEXT, path))?;
        if names.len() >= limits().items {
            return Err(too_many(CONTEXT));
        }
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    text_list_of(h, names)
}

fn walk(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "fs.walk";
    arity(a, 1, 2)?;
    let path = text(a, 0)?;
    let mut walker = ::walkdir::WalkDir::new(path)
        .min_depth(1)
        .follow_links(false)
        .sort_by_file_name();
    if let Some(depth) = opt_int(a, 1)? {
        let depth = usize::try_from(depth).map_err(|_| Error::Argument(1))?;
        walker = walker.max_depth(depth);
    }
    let mut records = Vec::new();
    for entry in walker {
        let entry = entry.map_err(|e| fail(CONTEXT, e))?;
        if records.len() >= limits().items {
            return Err(too_many(CONTEXT));
        }
        let is_dir = entry.file_type().is_dir();
        let size = if is_dir {
            0
        } else {
            entry.metadata().map_err(|e| fail(CONTEXT, e))?.len()
        };
        let name = string(entry.path().to_string_lossy().into_owned())?;
        records.push(object_of(
            h,
            vec![
                ("path", name),
                ("is_dir", V::Bool(is_dir)),
                ("size", V::Int(size.try_into().unwrap_or(i64::MAX))),
            ],
        )?);
    }
    list_of(h, records)
}

fn glob(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "fs.glob";
    let pattern = text(a, 0)?;
    let mut found = Vec::new();
    for entry in ::glob::glob(pattern).map_err(|e| fail(CONTEXT, e))? {
        let entry = entry.map_err(|e| fail(CONTEXT, e))?;
        if found.len() >= limits().items {
            return Err(too_many(CONTEXT));
        }
        found.push(entry.to_string_lossy().into_owned());
    }
    found.sort();
    text_list_of(h, found)
}

fn millis(time: std::io::Result<SystemTime>) -> V {
    let Ok(time) = time else {
        return V::Null;
    };
    let millis = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_millis())
            .map_or(i64::MIN, |millis| -millis),
    };
    V::Int(millis)
}

fn stat(h: &mut Heap, a: &[V]) -> Result<V> {
    let path = text(a, 0)?;
    let meta = fs::metadata(path).map_err(at("fs.stat", path))?;
    object_of(
        h,
        vec![
            ("size", V::Int(meta.len().try_into().unwrap_or(i64::MAX))),
            ("modified_ms", millis(meta.modified())),
            ("created_ms", millis(meta.created())),
            ("is_file", V::Bool(meta.is_file())),
            ("is_dir", V::Bool(meta.is_dir())),
            ("readonly", V::Bool(meta.permissions().readonly())),
        ],
    )
}

/// The one of the system for the programs of whoever sits there, which no other computer gets to see. `HIDL_DATA_DIR` is another
/// place for it, so that a test doesn't touch what somebody has.
fn data_dir(_: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "fs.data_dir";
    let name = text(a, 0)?;
    if name.trim().is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':', '\0']) {
        return Err(fail(CONTEXT, format!("'{name}' isn't a valid directory name")));
    }
    let own = std::env::var_os("HIDL_DATA_DIR").filter(|folder| !folder.is_empty()).map(std::path::PathBuf::from);
    let all = own.or_else(dirs::data_local_dir).ok_or_else(|| fail(CONTEXT, "the system has no data directory"))?;
    let folder = all.join(name);
    std::fs::create_dir_all(&folder).map_err(|error| fail(CONTEXT, format!("{}: {error}", folder.display())))?;
    string(folder.to_string_lossy().into_owned())
}

fn temp_dir(_: &mut Heap, _: &[V]) -> Result<V> {
    string(std::env::temp_dir().to_string_lossy().into_owned())
}

fn temp_file(_: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "fs.temp_file";
    arity(a, 0, 1)?;
    let prefix = opt_text(a, 0)?.unwrap_or("hidl-");
    if prefix.contains(['/', '\\', '\0']) {
        return Err(fail(CONTEXT, "a prefix cannot contain path separators"));
    }
    let file = ::tempfile::Builder::new()
        .prefix(prefix)
        .tempfile()
        .map_err(|e| fail(CONTEXT, e))?;
    let (_, path) = file.keep().map_err(|e| fail(CONTEXT, e.error))?;
    string(path.to_string_lossy().into_owned())
}
