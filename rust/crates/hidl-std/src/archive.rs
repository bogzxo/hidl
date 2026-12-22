//! `std.archive`: zip, tar and tar.gz.
//!
//! Extraction checks every entry before writing any of them: names that are
//! absolute, carry a drive or contain `..`, and link entries, fail the whole
//! call. Existing symbolic links in the destination are never followed. The
//! total decompressed size is bounded by the I/O limit.

use crate::compress::drain;
use crate::json::{TOO_LARGE, write_text_file};
use crate::support::*;
use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use ::zip::write::SimpleFileOptions;
use ::zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Bytes still allowed out of one call.
struct Budget(usize);

impl Budget {
    fn new() -> Self {
        Self(limits().io_bytes)
    }

    fn read(&mut self, context: &str, reader: impl Read) -> Result<Vec<u8>> {
        let data = drain(context, reader, self.0)?;
        self.0 -= data.len();
        Ok(data)
    }

    fn charge(&mut self, len: usize) -> Result<()> {
        self.0 = self.0.checked_sub(len).ok_or(TOO_LARGE)?;
        Ok(())
    }
}

fn check_count(count: usize) -> Result<()> {
    if count > limits().items {
        return Err(TOO_LARGE);
    }
    Ok(())
}

/// Check an untrusted entry name and drop its empty and `.` parts. `None` means
/// the name is the destination itself.
fn entry_name(context: &str, raw: &str) -> Result<Option<String>> {
    let drive = raw.as_bytes().get(1) == Some(&b':');
    let climbs = raw.split(['/', '\\']).any(|p| p == "..");
    if climbs || drive || raw.contains('\0') || raw.starts_with(['/', '\\']) {
        return Err(fail(context, format!("unsafe entry name `{raw}`")));
    }
    let clean = raw
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
        .collect::<Vec<_>>()
        .join("/");
    Ok((!clean.is_empty()).then_some(clean))
}

/// Fail when anything already on the way from `root` to `target` is a link.
fn no_links(context: &str, root: &Path, target: &Path) -> Result<()> {
    let relative = target
        .strip_prefix(root)
        .map_err(|_| fail(context, "entry leaves the destination"))?;
    let mut at = root.to_path_buf();
    for part in relative.components() {
        at.push(part);
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(fail(
                    context,
                    format!("{}: will not write through a link", at.display()),
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(fail(context, format!("{}: {e}", at.display()))),
        }
    }
    Ok(())
}

/// Write one checked entry under `root`: a directory, or a file with `data`.
fn place(context: &str, root: &Path, name: &str, data: Option<&[u8]>) -> Result<()> {
    let target = safe_join(root, name)?;
    no_links(context, root, &target)?;
    let at = |e: io::Error| fail(context, format!("{}: {e}", target.display()));
    match data {
        None => fs::create_dir_all(&target).map_err(at),
        Some(data) => {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(at)?;
            }
            write_atomic(&target, data).map_err(at)
        }
    }
}

fn open(context: &str, path: &str) -> Result<File> {
    File::open(path).map_err(|e| fail(context, format!("{path}: {e}")))
}

// ---- walking a source directory -------------------------------------------------

struct Item {
    name: String,
    path: PathBuf,
    dir: bool,
}

/// Every regular file and empty directory under `root`, sorted by name. Links
/// are skipped, and so is `exclude`, the archive being written.
fn tree(context: &str, root: &str, exclude: &str) -> Result<Vec<Item>> {
    let at = |path: &Path, e: io::Error| fail(context, format!("{}: {e}", path.display()));
    let exclude = fs::canonicalize(exclude).ok();
    let mut out = Vec::new();
    let mut pending = vec![(PathBuf::from(root), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        let mut empty = true;
        for child in fs::read_dir(&dir).map_err(|e| at(&dir, e))? {
            let child = child.map_err(|e| at(&dir, e))?;
            empty = false;
            let path = child.path();
            let kind = child.file_type().map_err(|e| at(&path, e))?;
            if kind.is_symlink() {
                continue;
            }
            let name = child
                .file_name()
                .into_string()
                .map_err(|_| fail(context, "a file name is not UTF-8"))?;
            let name = format!("{prefix}{name}");
            if kind.is_dir() {
                pending.push((path, format!("{name}/")));
            } else if kind.is_file() {
                if exclude.is_some() && fs::canonicalize(&path).ok() == exclude {
                    continue;
                }
                out.push(Item {
                    name,
                    path,
                    dir: false,
                });
            }
            check_count(out.len() + pending.len())?;
        }
        if empty && !prefix.is_empty() {
            out.push(Item {
                name: prefix,
                path: dir,
                dir: true,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

// ---- zip --------------------------------------------------------------------------

fn options() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)
}

fn create_zip(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.create_zip";
    if !matches!(a[0], V::Object(_) | V::Map(_)) {
        return Err(Error::Argument(0));
    }
    let entries = pairs(h, &a[0])?;
    check_count(entries.len())?;
    let mut budget = Budget::new();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, value) in entries {
        if entry_name(CONTEXT, &name)?.is_none() {
            return Err(fail(CONTEXT, "an entry needs a name"));
        }
        if name.ends_with('/') {
            zip.add_directory(name.as_str(), options())
                .map_err(|e| fail(CONTEXT, e))?;
            continue;
        }
        let data = bytes(h, &[value], 0)?;
        budget.charge(data.len())?;
        zip.start_file(name.as_str(), options())
            .map_err(|e| fail(CONTEXT, e))?;
        zip.write_all(&data).map_err(|e| fail(CONTEXT, e))?;
    }
    let out = zip.finish().map_err(|e| fail(CONTEXT, e))?;
    buffer(h, out.into_inner())
}

fn read_zip(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.read_zip";
    let data = bytes(h, a, 0)?;
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|e| fail(CONTEXT, e))?;
    check_count(zip.len())?;
    let mut budget = Budget::new();
    let mut files = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| fail(CONTEXT, e))?;
        if entry.is_symlink() {
            return Err(fail(CONTEXT, "link entries are not supported"));
        }
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_owned();
        files.push((name, budget.read(CONTEXT, entry)?));
    }
    let mut out = Vec::with_capacity(files.len());
    for (name, data) in files {
        out.push((name, buffer(h, data)?));
    }
    map_of(h, out)
}

fn zip_dir(_: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.zip_dir";
    let source = text(a, 0)?;
    let target = text(a, 1)?;
    let items = tree(CONTEXT, source, target)?;
    let count = items.len();
    let mut budget = Budget::new();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for item in items {
        if item.dir {
            zip.add_directory(item.name.as_str(), options())
                .map_err(|e| fail(CONTEXT, e))?;
            continue;
        }
        let file = File::open(&item.path)
            .map_err(|e| fail(CONTEXT, format!("{}: {e}", item.path.display())))?;
        let data = budget.read(CONTEXT, file)?;
        zip.start_file(item.name.as_str(), options())
            .map_err(|e| fail(CONTEXT, e))?;
        zip.write_all(&data).map_err(|e| fail(CONTEXT, e))?;
    }
    let out = zip.finish().map_err(|e| fail(CONTEXT, e))?.into_inner();
    write_text_file(CONTEXT, target, &out)?;
    Ok(V::Int(count as i64))
}

fn zip_file(context: &str, path: &str) -> Result<ZipArchive<File>> {
    let zip = ZipArchive::new(open(context, path)?)
        .map_err(|e| fail(context, format!("{path}: {e}")))?;
    check_count(zip.len())?;
    Ok(zip)
}

fn unzip(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.unzip";
    let mut zip = zip_file(CONTEXT, text(a, 0)?)?;
    let root = PathBuf::from(text(a, 1)?);
    let mut plan = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|e| fail(CONTEXT, e))?;
        if entry.is_symlink() {
            return Err(fail(
                CONTEXT,
                format!("link entry `{}`", entry.name()),
            ));
        }
        let Some(name) = entry_name(CONTEXT, entry.name())? else {
            continue;
        };
        safe_join(&root, &name)?;
        plan.push((index, name, entry.is_dir()));
    }
    fs::create_dir_all(&root).map_err(|e| fail(CONTEXT, e))?;
    let mut budget = Budget::new();
    let mut written = Vec::new();
    for (index, name, dir) in plan {
        if dir {
            place(CONTEXT, &root, &name, None)?;
            continue;
        }
        let entry = zip.by_index(index).map_err(|e| fail(CONTEXT, e))?;
        let data = budget.read(CONTEXT, entry)?;
        place(CONTEXT, &root, &name, Some(&data))?;
        written.push(name);
    }
    text_list_of(h, written)
}

fn record(h: &mut Heap, name: String, size: u64, is_dir: bool, packed: Option<u64>) -> Result<V> {
    let mut fields = vec![
        ("name", string(name)?),
        ("size", V::Int(i64::try_from(size).unwrap_or(i64::MAX))),
    ];
    if let Some(packed) = packed {
        fields.push((
            "compressed_size",
            V::Int(i64::try_from(packed).unwrap_or(i64::MAX)),
        ));
    }
    fields.push(("is_dir", V::Bool(is_dir)));
    object_of(h, fields)
}

fn list_zip(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.list_zip";
    let mut zip = zip_file(CONTEXT, text(a, 0)?)?;
    let mut out = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|e| fail(CONTEXT, e))?;
        out.push(record(
            h,
            entry.name().to_owned(),
            entry.size(),
            entry.is_dir(),
            Some(entry.compressed_size()),
        )?);
    }
    list_of(h, out)
}

fn zip_entry(context: &str, a: &[V]) -> Result<Vec<u8>> {
    let mut zip = zip_file(context, text(a, 0)?)?;
    let name = text(a, 1)?;
    let entry = zip
        .by_name(name)
        .map_err(|e| fail(context, format!("{name}: {e}")))?;
    if entry.is_symlink() || entry.is_dir() {
        return Err(fail(context, format!("{name}: not a file entry")));
    }
    Budget::new().read(context, entry)
}

fn read_zip_entry(h: &mut Heap, a: &[V]) -> Result<V> {
    let data = zip_entry("archive.read_zip_entry", a)?;
    buffer(h, data)
}

fn read_zip_text(_: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.read_zip_text";
    let data = zip_entry(CONTEXT, a)?;
    string(String::from_utf8(data).map_err(|e| fail(CONTEXT, e))?)
}

// ---- tar ----------------------------------------------------------------------------

fn pack_tar(context: &str, a: &[V]) -> Result<(Vec<u8>, usize)> {
    let items = tree(context, text(a, 0)?, text(a, 1)?)?;
    let count = items.len();
    let mut budget = Budget::new();
    let mut builder = ::tar::Builder::new(Vec::new());
    for item in items {
        let mut header = ::tar::Header::new_gnu();
        header.set_mtime(0);
        if item.dir {
            header.set_entry_type(::tar::EntryType::dir());
            header.set_mode(0o755);
            header.set_size(0);
            builder
                .append_data(&mut header, &item.name, io::empty())
                .map_err(|e| fail(context, e))?;
            continue;
        }
        let file = File::open(&item.path)
            .map_err(|e| fail(context, format!("{}: {e}", item.path.display())))?;
        let data = budget.read(context, file)?;
        header.set_entry_type(::tar::EntryType::file());
        header.set_mode(0o644);
        header.set_size(data.len() as u64);
        builder
            .append_data(&mut header, &item.name, data.as_slice())
            .map_err(|e| fail(context, e))?;
    }
    let out = builder.into_inner().map_err(|e| fail(context, e))?;
    Ok((out, count))
}

fn tar_dir(_: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.tar_dir";
    let (out, count) = pack_tar(CONTEXT, a)?;
    write_text_file(CONTEXT, text(a, 1)?, &out)?;
    Ok(V::Int(count as i64))
}

fn tar_gz_dir(_: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "archive.tar_gz_dir";
    let (tar, count) = pack_tar(CONTEXT, a)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&tar).map_err(|e| fail(CONTEXT, e))?;
    let out = encoder.finish().map_err(|e| fail(CONTEXT, e))?;
    write_text_file(CONTEXT, text(a, 1)?, &out)?;
    Ok(V::Int(count as i64))
}

/// The whole tar stream of a file, decompressed and bounded.
fn load_tar(context: &str, path: &str, gzip: bool) -> Result<Vec<u8>> {
    let file = open(context, path)?;
    let max = limits().io_bytes;
    if gzip {
        drain(context, MultiGzDecoder::new(file), max)
    } else {
        drain(context, file, max)
    }
}

struct TarEntry<'a, 't> {
    name: String,
    link: bool,
    dir: bool,
    size: u64,
    data: ::tar::Entry<'a, &'t [u8]>,
}

/// Visit the entries of a tar stream, leaving out global metadata.
fn each_entry(
    context: &str,
    tar: &[u8],
    mut visit: impl FnMut(TarEntry<'_, '_>) -> Result<()>,
) -> Result<()> {
    let mut archive = ::tar::Archive::new(tar);
    let mut count = 0usize;
    for entry in archive.entries().map_err(|e| fail(context, e))? {
        let entry = entry.map_err(|e| fail(context, e))?;
        count += 1;
        check_count(count)?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() {
            continue;
        }
        let name = String::from_utf8(entry.path_bytes().into_owned())
            .map_err(|_| fail(context, "an entry name is not UTF-8"))?;
        let plain = kind.is_file() || kind.is_contiguous();
        // Old archives mark directories only with a trailing slash.
        let dir = kind.is_dir() || plain && name.ends_with('/');
        let size = entry.size();
        visit(TarEntry {
            name,
            link: !plain && !dir,
            dir,
            size,
            data: entry,
        })?;
    }
    Ok(())
}

fn unpack(h: &mut Heap, a: &[V], context: &str, gzip: bool) -> Result<V> {
    let tar = load_tar(context, text(a, 0)?, gzip)?;
    let root = PathBuf::from(text(a, 1)?);
    // Check every entry before writing the first.
    each_entry(context, &tar, |entry| {
        if entry.link {
            return Err(fail(
                context,
                format!("link or special entry `{}`", entry.name),
            ));
        }
        if let Some(name) = entry_name(context, &entry.name)? {
            safe_join(&root, &name)?;
        }
        Ok(())
    })?;
    fs::create_dir_all(&root).map_err(|e| fail(context, e))?;
    let mut budget = Budget::new();
    let mut written = Vec::new();
    each_entry(context, &tar, |entry| {
        let Some(name) = entry_name(context, &entry.name)? else {
            return Ok(());
        };
        if entry.dir {
            return place(context, &root, &name, None);
        }
        let data = budget.read(context, entry.data)?;
        place(context, &root, &name, Some(&data))?;
        written.push(name);
        Ok(())
    })?;
    text_list_of(h, written)
}

fn untar(h: &mut Heap, a: &[V]) -> Result<V> {
    unpack(h, a, "archive.untar", false)
}

fn untar_gz(h: &mut Heap, a: &[V]) -> Result<V> {
    unpack(h, a, "archive.untar_gz", true)
}

fn list_entries(h: &mut Heap, a: &[V], context: &str, gzip: bool) -> Result<V> {
    let tar = load_tar(context, text(a, 0)?, gzip)?;
    let mut out = Vec::new();
    each_entry(context, &tar, |entry| {
        out.push(record(h, entry.name, entry.size, entry.dir, None)?);
        Ok(())
    })?;
    list_of(h, out)
}

fn list_tar(h: &mut Heap, a: &[V]) -> Result<V> {
    list_entries(h, a, "archive.list_tar", false)
}

fn list_tar_gz(h: &mut Heap, a: &[V]) -> Result<V> {
    list_entries(h, a, "archive.list_tar_gz", true)
}

// ---- exports -------------------------------------------------------------------------

const PURE: &[Export] = &[
    export!("archive.create_zip"(entries: "map") -> "Buffer<u8>" => create_zip),
    export!("archive.read_zip"(data: "Buffer<u8>") -> "map" => read_zip),
];

const FILES: &[Export] = &[
    export!("archive.zip_dir"(src_dir: "text", dst_zip: "text") -> "int" => zip_dir),
    export!("archive.unzip"(src_zip: "text", dst_dir: "text") -> "list<text>" => unzip),
    export!("archive.list_zip"(src_zip: "text") -> "list" => list_zip),
    export!("archive.read_zip_entry"(src_zip: "text", entry: "text") -> "Buffer<u8>" => read_zip_entry),
    export!("archive.read_zip_text"(src_zip: "text", entry: "text") -> "text" => read_zip_text),
    export!("archive.tar_gz_dir"(src_dir: "text", dst_file: "text") -> "int" => tar_gz_dir),
    export!("archive.tar_dir"(src_dir: "text", dst_file: "text") -> "int" => tar_dir),
    export!("archive.untar_gz"(src_file: "text", dst_dir: "text") -> "list<text>" => untar_gz),
    export!("archive.untar"(src_file: "text", dst_dir: "text") -> "list<text>" => untar),
    export!("archive.list_tar_gz"(src_file: "text") -> "list" => list_tar_gz),
    export!("archive.list_tar"(src_file: "text") -> "list" => list_tar),
];

pub(crate) const GROUPS: &[Group] = &[(&[], PURE), (&[Capability::Fs], FILES)];

pub(crate) const DOCS: &[Doc] = &[
    ("archive.create_zip", "Build a zip in memory from a map of names to text or bytes."),
    ("archive.read_zip", "Read a zip held in memory as a map of names to bytes."),
    ("archive.zip_dir", "Zip the files of a directory and return the entry count."),
    ("archive.unzip", "Extract a zip file safely and return the paths written."),
    ("archive.list_zip", "List the entries of a zip file."),
    ("archive.read_zip_entry", "Read one entry of a zip file as bytes."),
    ("archive.read_zip_text", "Read one entry of a zip file as UTF-8 text."),
    ("archive.tar_gz_dir", "Pack a directory as tar.gz and return the entry count."),
    ("archive.tar_dir", "Pack a directory as tar and return the entry count."),
    ("archive.untar_gz", "Extract a tar.gz file safely and return the paths written."),
    ("archive.untar", "Extract a tar file safely and return the paths written."),
    ("archive.list_tar_gz", "List the entries of a tar.gz file."),
    ("archive.list_tar", "List the entries of a tar file."),
];
