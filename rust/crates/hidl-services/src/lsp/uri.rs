//! Bidirectional `file://` URI <-> canonical [`crate::Analysis`] virtual path mapping
//! and bounded workspace `.hor` / `project.hor` discovery.
use crate::Analysis;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const MAX_SCAN_FILES: usize = 10_000;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Default)]
pub struct WorkspacePaths {
    roots: Vec<PathBuf>,
    uri_to_virtual: BTreeMap<String, String>,
    virtual_to_uri: BTreeMap<String, String>,
}

impl WorkspacePaths {
    pub fn add_root_uri(&mut self, uri: &str) {
        if let Some(path) = file_uri_to_path(uri) {
            self.add_root_path(path);
        }
    }

    pub fn add_root_path(&mut self, path: PathBuf) {
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        if !self.roots.contains(&canonical) {
            self.roots.push(canonical);
        }
    }

    /// Map an LSP document URI to a canonical virtual path accepted by [`Analysis`].
    pub fn uri_to_virtual(&mut self, uri: &str) -> String {
        let key = canonical_uri_key(uri);
        if let Some(existing) = self.uri_to_virtual.get(&key) {
            return existing.clone();
        }
        let virtual_path = if let Some(fs_path) = file_uri_to_path(uri) {
            self.path_to_virtual(&fs_path)
        } else {
            sanitize_virtual(uri)
        };
        self.uri_to_virtual.insert(key, virtual_path.clone());
        self.virtual_to_uri
            .entry(virtual_path.clone())
            .or_insert_with(|| uri.to_owned());
        virtual_path
    }

    /// Map an [`Analysis`] virtual path back to its original or reconstructed `file://` URI.
    pub fn virtual_to_uri(&self, virtual_path: &str) -> String {
        if let Some(uri) = self.virtual_to_uri.get(virtual_path) {
            return uri.clone();
        }
        if let Some(root) = self.roots.first() {
            let joined = root.join(virtual_path);
            return path_to_file_uri(&joined);
        }
        format!("file:///{virtual_path}")
    }

    /// Canonical workspace root folders, in the order the client named them.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// The local file behind a virtual path, when it maps to a `file://` URI.
    pub fn virtual_to_path(&self, virtual_path: &str) -> Option<PathBuf> {
        file_uri_to_path(&self.virtual_to_uri(virtual_path))
    }

    fn path_to_virtual(&self, fs_path: &Path) -> String {
        let norm = fs::canonicalize(fs_path).unwrap_or_else(|_| fs_path.to_path_buf());
        for (idx, root) in self.roots.iter().enumerate() {
            if let Ok(rel) = norm.strip_prefix(root) {
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                if !rel_str.is_empty() {
                    return if self.roots.len() > 1 {
                        format!("ws{idx}/{rel_str}")
                    } else {
                        rel_str
                    };
                }
            }
        }
        sanitize_virtual(&norm.to_string_lossy())
    }

    /// Scan configured workspace roots for `.hor` files and `project.hor` package roots.
    /// Skips symlinks and common build/VCS directories.
    pub fn index_workspace(&mut self, analysis: &mut Analysis) -> Vec<String> {
        let roots = self.roots.clone();
        let mut package_dirs: BTreeSet<String> = BTreeSet::new();
        let mut indexed = Vec::new();
        let mut count = 0usize;

        for root in &roots {
            let mut stack = vec![root.clone()];
            while let Some(dir) = stack.pop() {
                let Ok(entries) = fs::read_dir(&dir) else {
                    continue;
                };
                let mut paths: Vec<PathBuf> =
                    entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
                paths.sort();
                for path in paths {
                    if count >= MAX_SCAN_FILES {
                        break;
                    }
                    let Ok(meta) = fs::symlink_metadata(&path) else {
                        continue;
                    };
                    if meta.file_type().is_symlink() {
                        continue;
                    }
                    if meta.is_dir() {
                        let skip = path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|name| {
                                name.starts_with('.')
                                    || matches!(
                                        name.to_ascii_lowercase().as_str(),
                                        "target"
                                            | "dist"
                                            | "publish"
                                            | "build"
                                            | "out"
                                            | "node_modules"
                                            | "bin"
                                            | "obj"
                                    )
                            });
                        if !skip {
                            stack.push(path);
                        }
                    } else if meta.is_file()
                        && crate::analysis::world::asset_kind(&path.to_string_lossy()).is_some()
                    {
                        let vpath = self.uri_to_virtual(&path_to_file_uri(&path));
                        let _ = analysis.set_asset_file(&vpath, true);
                        count += 1;
                    } else if meta.is_file()
                        && meta.len() <= MAX_FILE_BYTES
                        && path.extension().is_some_and(|e| e == "hor")
                        && path.file_name().is_none_or(|n| n != "project.lock.hor")
                        && let Ok(text) = fs::read_to_string(&path)
                    {
                        let uri = path_to_file_uri(&path);
                        let vpath = self.uri_to_virtual(&uri);
                        if path.file_name().is_some_and(|n| n == "project.hor") {
                            let dir_part = vpath.rsplit_once('/').map_or("", |(d, _)| d);
                            package_dirs.insert(dir_part.to_owned());
                        }
                        if analysis.set_file(&vpath, text).is_ok() {
                            indexed.push(vpath);
                            count += 1;
                        }
                    }
                }
            }
        }

        if !package_dirs.is_empty() {
            let refs: Vec<&str> = package_dirs.iter().map(String::as_str).collect();
            let _ = analysis.set_package_roots(&refs);
        }
        indexed
    }
}

/// Canonical key for URI lookup so `file:///D:/...`, `file:///d:/...`,
/// `file:///d%3A/...`, and backslash variants always hit the same document entry.
fn canonical_uri_key(uri: &str) -> String {
    let raw = if let Some(path) = file_uri_to_path(uri) {
        path_to_file_uri(&path)
    } else {
        uri.replace('\\', "/")
    };
    if cfg!(windows) {
        raw.to_ascii_lowercase()
    } else {
        raw
    }
}

/// Convert a `file://` URI into a local [`PathBuf`], handling Windows drive letters
/// (`file:///D:/...`, `file:///d%3A/...`) and percent-encoding.
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(path_part)?;
    let trimmed = if cfg!(windows) {
        if decoded.starts_with('/')
            && decoded.as_bytes().get(2) == Some(&b':')
            && decoded.as_bytes()[1].is_ascii_alphabetic()
        {
            &decoded[1..]
        } else {
            &decoded
        }
    } else {
        &decoded
    };
    Some(PathBuf::from(trimmed))
}

/// Convert a local filesystem [`Path`] into a `file://` URI.
pub fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let stripped = raw.strip_prefix("//?/").unwrap_or(&raw);
    let mut encoded = String::with_capacity(stripped.len() + 16);
    encoded.push_str("file://");
    if !stripped.starts_with('/') {
        encoded.push('/');
    }
    for (i, b) in stripped.bytes().enumerate() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~')
            || (b == b':' && i == 1);
        if keep {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    encoded
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex(bytes.get(i + 1).copied()?)?;
            let lo = hex(bytes.get(i + 2).copied()?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn sanitize_virtual(raw: &str) -> String {
    let mut parts = Vec::new();
    for seg in raw.split(['/', '\\', ':']) {
        if matches!(seg, "" | "." | "..") {
            continue;
        }
        let cleaned: String = seg
            .chars()
            .filter(|c| !matches!(c, '\0' | ':' | '\\'))
            .collect();
        if !cleaned.is_empty() {
            parts.push(cleaned);
        }
    }
    if parts.is_empty() {
        "untitled.hor".into()
    } else {
        parts.join("/")
    }
}
