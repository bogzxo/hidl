//! `std.path`: path text. Everything is lexical and pure, except `path.absolute`, which
//! reads the working directory and therefore needs the `fs` capability.

use crate::support::*;
use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};

pub(crate) const GROUPS: &[Group] = &[
    (&[], PURE),
    #[cfg(feature = "system")]
    (&[Capability::Fs], HOST),
];

const PURE: &[Export] = &[
    export!("path.join"(a: "text", b: "text") -> "text" => join),
    export!("path.join_all"(parts: "list<text>") -> "text" => join_all),
    export!("path.dirname"(path: "text") -> "text" => dirname),
    export!("path.basename"(path: "text") -> "text" => basename),
    export!("path.stem"(path: "text") -> "text" => stem),
    export!("path.ext"(path: "text") -> "text" => ext),
    export!("path.with_ext"(path: "text", ext: "text") -> "text" => with_ext),
    export!("path.normalize"(path: "text") -> "text" => normalize),
    export!("path.is_absolute"(path: "text") -> "bool" => is_absolute),
    export!("path.relative"(path: "text", base: "text") -> "text" => relative),
    export!("path.separator"() -> "text" => separator),
];

#[cfg(feature = "system")]
const HOST: &[Export] = &[export!("path.absolute"(path: "text") -> "text" => absolute)];

pub(crate) const DOCS: &[Doc] = &[
    (
        "path.join",
        "Join two paths. An absolute second path replaces the first.",
    ),
    ("path.join_all", "Join a list of paths from left to right."),
    ("path.dirname", "The path without its last component."),
    ("path.basename", "The last component of the path."),
    ("path.stem", "The file name without its extension."),
    ("path.ext", "The extension, without the dot."),
    ("path.with_ext", "The path with another extension."),
    (
        "path.normalize",
        "Resolve `.` and `..` without accessing the file system.",
    ),
    ("path.is_absolute", "Whether the path is absolute."),
    ("path.relative", "The relative path from `base` to `path`."),
    ("path.separator", "The path separator of this system."),
    (
        "path.absolute",
        "The path made absolute against the working directory.",
    ),
];

fn show(path: impl AsRef<Path>) -> Result<V> {
    string(path.as_ref().to_string_lossy().into_owned())
}

fn join(_: &mut Heap, a: &[V]) -> Result<V> {
    show(Path::new(text(a, 0)?).join(text(a, 1)?))
}

fn join_all(h: &mut Heap, a: &[V]) -> Result<V> {
    let cap = limits().text_bytes;
    let mut out = PathBuf::new();
    for part in text_list(h, &a[0])? {
        out.push(part);
        if out.as_os_str().len() > cap {
            return Err(fail("path.join_all", "the path is too long"));
        }
    }
    show(out)
}

fn dirname(_: &mut Heap, a: &[V]) -> Result<V> {
    let path = Path::new(text(a, 0)?);
    match path.parent() {
        Some(parent) => show(parent),
        // A root is its own directory.
        None if path.has_root() => show(path),
        None => show(""),
    }
}

fn basename(_: &mut Heap, a: &[V]) -> Result<V> {
    show(Path::new(text(a, 0)?).file_name().unwrap_or_default())
}

fn stem(_: &mut Heap, a: &[V]) -> Result<V> {
    show(Path::new(text(a, 0)?).file_stem().unwrap_or_default())
}

fn ext(_: &mut Heap, a: &[V]) -> Result<V> {
    show(Path::new(text(a, 0)?).extension().unwrap_or_default())
}

fn with_ext(_: &mut Heap, a: &[V]) -> Result<V> {
    let mut path = PathBuf::from(text(a, 0)?);
    let extension = text(a, 1)?;
    let extension = extension.strip_prefix('.').unwrap_or(extension);
    // `set_extension` panics on a separator.
    if extension.contains(['/', '\\']) {
        return Err(fail("path.with_ext", "an extension can't contain a separator"));
    }
    if !path.set_extension(extension) {
        return Err(fail("path.with_ext", "the path has no file name"));
    }
    show(path)
}

fn normalized(path: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                // Nothing is above a root.
                Some(Component::RootDir) => {}
                _ => parts.push(part),
            },
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        return PathBuf::from(".");
    }
    parts.iter().collect()
}

fn normalize(_: &mut Heap, a: &[V]) -> Result<V> {
    show(normalized(Path::new(text(a, 0)?)))
}

fn is_absolute(_: &mut Heap, a: &[V]) -> Result<V> {
    Ok(V::Bool(Path::new(text(a, 0)?).is_absolute()))
}

fn same(a: &Component<'_>, b: &Component<'_>) -> bool {
    if cfg!(windows) {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    } else {
        a == b
    }
}

fn relative(_: &mut Heap, a: &[V]) -> Result<V> {
    let path = normalized(Path::new(text(a, 0)?));
    let base = normalized(Path::new(text(a, 1)?));
    let unrelated = || fail("path.relative", "there is no relative path between these two");
    let mut to: Vec<Component<'_>> = path.components().collect();
    let mut from: Vec<Component<'_>> = base.components().collect();
    // `.` stands for "here" and holds no step.
    to.retain(|part| *part != Component::CurDir);
    from.retain(|part| *part != Component::CurDir);
    let anchored = |parts: &[Component<'_>]| {
        matches!(
            parts.first(),
            Some(Component::Prefix(_) | Component::RootDir)
        )
    };
    if anchored(&to) != anchored(&from) {
        return Err(unrelated());
    }
    let shared = to
        .iter()
        .zip(&from)
        .take_while(|(a, b)| same(a, b))
        .count();
    if anchored(&to) && shared == 0 {
        return Err(unrelated());
    }
    let mut out = PathBuf::new();
    for part in &from[shared..] {
        if !matches!(part, Component::Normal(_)) {
            return Err(unrelated());
        }
        out.push("..");
    }
    for part in &to[shared..] {
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    show(out)
}

fn separator(_: &mut Heap, _: &[V]) -> Result<V> {
    string(MAIN_SEPARATOR.to_string())
}

#[cfg(feature = "system")]
fn absolute(_: &mut Heap, a: &[V]) -> Result<V> {
    let path = text(a, 0)?;
    let absolute =
        std::path::absolute(path).map_err(|e| fail("path.absolute", format!("{path}: {e}")))?;
    show(absolute)
}
