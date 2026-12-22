//! `std.ffi`: call native plugins written in Rust with `hidl-plugin-sdk`. Needs the
//! `ffi` capability, because a native library runs with all the rights of the process.
//!
//! A library is loaded once per thread and path. Loading the same file again gives a
//! handle to the same library, and closing it closes that handle everywhere.

use crate::json::{class_id, data_field};
use crate::support::*;
use hidl_ffi::{Library, PluginValue as P};
use hidl_runtime::buffer::BufferElem;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Ffi], FFI)];

const FFI: &[Export] = &[
    export!("ffi.load"(path: "text") -> "Library" => load),
    export!("ffi.plugin"(name: "text") -> "Library" => plugin),
    export_opt!("ffi.library_call"(library: "Library", function: "text", args: "list?") -> "dynamic" => call),
    export!("ffi.library_functions"(library: "Library") -> "list" => functions),
    export!("ffi.library_has"(library: "Library", function: "text") -> "bool" => has),
    export!("ffi.library_close"(library: "Library") -> "unit" => close),
];

pub(crate) const DOCS: &[Doc] = &[
    ("ffi.load", "Load a native plugin from a library file."),
    (
        "ffi.plugin",
        "The plugin of this project with that name, built by `hidl plugin build`.",
    ),
    (
        "ffi.library_call",
        "Call a function of a plugin with a list of arguments.",
    ),
    (
        "ffi.library_functions",
        "The functions of a plugin, as `{ name, doc, params, result }`.",
    ),
    ("ffi.library_has", "Whether a plugin has a function."),
    ("ffi.library_close", "Close a plugin handle."),
];

const KIND: &str = "Library";

const METHODS: &[(&str, &str)] = &[
    ("call", "core.ffi.library_call"),
    ("functions", "core.ffi.library_functions"),
    ("has", "core.ffi.library_has"),
    ("close", "core.ffi.library_close"),
];

pub(crate) const HANDLES: &[HandleKind] = &[(KIND, METHODS)];

thread_local! {
    static OPEN: RefCell<Table<Rc<Library>>> = const { RefCell::new(Table::new()) };
    /// The handle id of each path that was loaded on this thread.
    static PATHS: RefCell<BTreeMap<PathBuf, i64>> = const { RefCell::new(BTreeMap::new()) };
}

fn open(context: &str, h: &mut Heap, path: &Path) -> Result<V> {
    let path = std::path::absolute(path)
        .map_err(|e| fail(context, format!("{}: {e}", path.display())))?;
    let known = PATHS.with(|paths| paths.borrow().get(&path).copied());
    let open = known.and_then(|id| {
        OPEN.with(|table| table.borrow_mut().get_mut(id).map(|library| (id, library.clone())))
    });
    let (id, library) = match open {
        Some(open) => open,
        None => {
            let library = Rc::new(Library::load(&path).map_err(|e| fail(context, e))?);
            let id = next_id();
            OPEN.with(|table| table.borrow_mut().insert(id, library.clone()));
            PATHS.with(|paths| paths.borrow_mut().insert(path.clone(), id));
            (id, library)
        }
    };
    let manifest = library.manifest();
    let name = string(manifest.name.as_str())?;
    let version = string(manifest.version.as_str())?;
    let path = string(path.to_string_lossy().into_owned())?;
    new_handle(
        h,
        KIND,
        id,
        METHODS,
        vec![("name", name), ("version", version), ("path", path)],
    )
}

fn load(h: &mut Heap, a: &[V]) -> Result<V> {
    open("ffi.load", h, Path::new(text(a, 0)?))
}

fn plugin(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "ffi.plugin";
    let name = text(a, 0)?;
    // The name becomes a file name, so it may not say anything about directories.
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(fail(CONTEXT, format!("invalid plugin name `{name}`")));
    }
    let root = project_root().ok_or_else(|| fail(CONTEXT, "there is no project root"))?;
    let path = root
        .join(".hidl")
        .join("plugins")
        .join(format!("{name}.{}", std::env::consts::DLL_EXTENSION));
    if !path.is_file() {
        return Err(fail(
            CONTEXT,
            format!("plugin `{name}` is not built; run `hidl plugin build {name}`"),
        ));
    }
    open(CONTEXT, h, &path)
}

/// The library behind a handle. No table is borrowed while the caller uses it.
fn library(context: &str, h: &Heap, handle: &V) -> Result<Rc<Library>> {
    let id = handle_id(h, handle, KIND)?;
    OPEN.with(|table| table.borrow_mut().get_mut(id).cloned())
        .ok_or_else(|| fail(context, "the library is closed"))
}

/// Copy a value out of the heap. `items` counts the whole conversion, which bounds
/// shared structure; `depth` stops cycles.
fn outgoing(h: &Heap, v: &V, depth: usize, items: &mut usize) -> Result<P> {
    let limits = limits();
    let refuse = |detail: &str| fail("ffi.call", detail);
    *items += 1;
    if depth > limits.depth.min(hidl_ffi::MAX_DEPTH) || *items > limits.items {
        return Err(refuse("the argument is too large, too deep or cyclic"));
    }
    let number = |n: f64| {
        if n.is_finite() {
            Ok(P::Float(n))
        } else {
            Err(refuse("a number that is not finite cannot be passed"))
        }
    };
    let owned = |s: &str| {
        if s.len() > limits.text_bytes {
            Err(refuse("the text is too long"))
        } else {
            Ok(P::Text(s.to_owned()))
        }
    };
    Ok(match v {
        V::Null => P::Null,
        V::Bool(b) => P::Bool(*b),
        V::Int(n) | V::Frames(n) => P::Int(*n),
        V::F32(n) => number(f64::from(*n))?,
        V::F64(n)
        | V::Px(n)
        | V::Pt(n)
        | V::Em(n)
        | V::Percent(n)
        | V::Degrees(n)
        | V::Milliseconds(n)
        | V::Seconds(n) => number(*n)?,
        V::Text(t) | V::Motion(t) => owned(t.as_str())?,
        V::Version([a, b, c]) => P::Text(format!("{a}.{b}.{c}")),
        V::Vec2(_) | V::Vec3(_) | V::Vec4(_) => P::List(
            v.lanes()
                .unwrap_or_default()
                .iter()
                .map(|&lane| number(f64::from(lane)))
                .collect::<Result<_>>()?,
        ),
        V::Buffer(buffer) => {
            let data = h.buffer(*buffer)?;
            if data.bytes.len() > limits.io_bytes {
                return Err(refuse("the buffer is too large"));
            }
            if data.elem == BufferElem::U8 {
                P::Bytes(data.bytes.clone())
            } else {
                let mut out = Vec::new();
                for index in 0..data.len() {
                    let item = data.get(index)?;
                    out.push(outgoing(h, &item, depth + 1, items)?);
                }
                P::List(out)
            }
        }
        V::List(list) | V::Tuple(list) => {
            let mut out = Vec::new();
            for item in h.list(*list)? {
                out.push(outgoing(h, item, depth + 1, items)?);
            }
            P::List(out)
        }
        V::Object(_) | V::Map(_) => {
            let fields = fields(h, v)?;
            let instance = matches!(v, V::Object(_)) && class_id(fields).is_some();
            let mut out = Vec::new();
            for (key, value) in fields.iter() {
                if !data_field(h, instance, key.as_str(), value) {
                    continue;
                }
                out.push((
                    key.as_str().to_owned(),
                    outgoing(h, value, depth + 1, items)?,
                ));
            }
            P::Map(out)
        }
        _ => return Err(refuse("only plain data can be passed to a plugin")),
    })
}

/// Copy a plugin's value into the heap. Its depth is bounded by the decoder.
fn incoming(h: &mut Heap, value: P) -> Result<V> {
    Ok(match value {
        P::Null => V::Null,
        P::Bool(b) => V::Bool(b),
        P::Int(n) => V::Int(n),
        P::Float(n) => V::F64(n),
        P::Text(s) => string(s)?,
        P::Bytes(bytes) => buffer(h, bytes)?,
        P::List(items) => {
            if items.len() > limits().items {
                return Err(fail("ffi.call", "the result has too many items"));
            }
            let items = items
                .into_iter()
                .map(|item| incoming(h, item))
                .collect::<Result<_>>()?;
            list_of(h, items)?
        }
        P::Map(entries) => {
            if entries.len() > limits().items {
                return Err(fail("ffi.call", "the result has too many items"));
            }
            let entries = entries
                .into_iter()
                .map(|(key, value)| Ok((key, incoming(h, value)?)))
                .collect::<Result<_>>()?;
            map_of(h, entries)?
        }
    })
}

fn call(h: &mut Heap, a: &[V]) -> Result<V> {
    arity(a, 2, 3)?;
    let library = library("ffi.call", h, &a[0])?;
    let function = text(a, 1)?;
    let mut args = Vec::new();
    if present(a, 2) {
        let mut items = 0;
        for item in list(h, &a[2])? {
            args.push(outgoing(h, item, 0, &mut items)?);
        }
    }
    let name = library.manifest().name.as_str();
    let result = library
        .call(function, &args)
        .map_err(|e| fail(&format!("{name}.{function}"), e))?;
    incoming(h, result)
}

fn functions(h: &mut Heap, a: &[V]) -> Result<V> {
    let library = library("ffi.functions", h, &a[0])?;
    let mut out = Vec::new();
    for function in &library.manifest().functions {
        let mut params = Vec::new();
        for (name, kind) in &function.params {
            let name = string(name.as_str())?;
            let kind = string(kind.as_str())?;
            params.push(object_of(h, vec![("name", name), ("type", kind)])?);
        }
        let params = list_of(h, params)?;
        let name = string(function.name.as_str())?;
        let doc = string(function.doc.as_str())?;
        let result = string(function.result.as_str())?;
        out.push(object_of(
            h,
            vec![
                ("name", name),
                ("doc", doc),
                ("params", params),
                ("result", result),
            ],
        )?);
    }
    list_of(h, out)
}

fn has(h: &mut Heap, a: &[V]) -> Result<V> {
    let library = library("ffi.has", h, &a[0])?;
    let function = text(a, 1)?;
    Ok(V::Bool(
        library
            .manifest()
            .functions
            .iter()
            .any(|known| known.name == function),
    ))
}

fn close(h: &mut Heap, a: &[V]) -> Result<V> {
    let id = handle_id(h, &a[0], KIND)?;
    OPEN.with(|table| table.borrow_mut().remove(id));
    Ok(V::Null)
}
