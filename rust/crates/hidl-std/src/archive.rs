//! `std.archive`: zip, tar and tar.gz.
//!
//! Extraction checks every entry before writing any of them: names that are
//! absolute, carry a drive or contain `..`, and link entries, fail the whole
//! call. Existing symbolic links in the destination are never followed. The
//! total decompressed size is bounded by the I/O limit.

use crate::compress::drain;
use crate::json::TOO_LARGE;
use crate::support::*;
use std::io::{Cursor, Read, Write};
use ::zip::write::SimpleFileOptions;
use ::zip::{CompressionMethod, ZipArchive, ZipWriter};

#[cfg(feature = "system")]
mod files;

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
            return Err(fail(CONTEXT, "an entry requires a name"));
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
            return Err(fail(CONTEXT, "link entries aren't supported"));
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

// ---- exports -------------------------------------------------------------------------

const PURE: &[Export] = &[
    export!("archive.create_zip"(entries: "map") -> "Buffer<u8>" => create_zip),
    export!("archive.read_zip"(data: "Buffer<u8>") -> "map<text, Buffer<u8>>" => read_zip),
];

pub(crate) const GROUPS: &[Group] = &[
    (&[], PURE),
    #[cfg(feature = "system")]
    (&[Capability::Fs], files::FILES),
];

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
