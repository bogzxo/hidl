//! Bidirectional `file://` URI <-> canonical [`crate::Analysis`] virtual path mapping
//! and bounded workspace `.hor` / `project.hor` discovery.
use crate::Analysis;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const MAX_SCAN_FILES: usize = 10_000;
/// Pictures, sounds and models, of which only the names are kept.
const MAX_SCAN_ASSETS: usize = 100_000;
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
            let real = fs::canonicalize(&fs_path).unwrap_or(fs_path);
            self.path_to_virtual(&real)
        } else {
            sanitize_virtual(uri)
        };
        self.keep(key, uri, &virtual_path);
        virtual_path
    }

    fn keep(&mut self, key: String, uri: &str, virtual_path: &str) {
        self.uri_to_virtual.insert(key, virtual_path.to_owned());
        self.virtual_to_uri
            .entry(virtual_path.to_owned())
            .or_insert_with(|| uri.to_owned());
    }

    /// [`Self::uri_to_virtual`] for a file found below a root, which has no link in its path.
    fn found_to_virtual(&mut self, path: &Path) -> String {
        let uri = path_to_file_uri(path);
        let key = if cfg!(windows) {
            uri.to_ascii_lowercase()
        } else {
            uri.clone()
        };
        if let Some(existing) = self.uri_to_virtual.get(&key) {
            return existing.clone();
        }
        let virtual_path = self.path_to_virtual(path);
        self.keep(key, &uri, &virtual_path);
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

    fn path_to_virtual(&self, norm: &Path) -> String {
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
        let mut scripts = Vec::new();
        let mut assets = Vec::new();

        for root in &roots {
            let mut stack = vec![root.clone()];
            while let Some(dir) = stack.pop() {
                let Ok(entries) = fs::read_dir(&dir) else {
                    continue;
                };
                let mut entries: Vec<_> = entries
                    .filter_map(|entry| {
                        let entry = entry.ok()?;
                        Some((entry.path(), entry.file_type().ok()?))
                    })
                    .collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                for (path, kind) in entries {
                    if kind.is_dir() {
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
                    } else if !kind.is_file() {
                        continue;
                    } else if crate::analysis::world::asset_kind(&path.to_string_lossy()).is_some()
                    {
                        if assets.len() < MAX_SCAN_ASSETS {
                            assets.push(self.found_to_virtual(&path));
                        }
                    } else if scripts.len() < MAX_SCAN_FILES
                        && path.extension().is_some_and(|e| e == "hor")
                        && path.file_name().is_none_or(|n| n != "project.lock.hor")
                    {
                        scripts.push(path);
                    }
                }
            }
        }

        let mut files = Vec::new();
        for (path, text) in scripts.iter().zip(read_all(&scripts)) {
            let Some(text) = text else {
                continue;
            };
            let vpath = self.found_to_virtual(path);
            if path.file_name().is_some_and(|n| n == "project.hor") {
                let dir_part = vpath.rsplit_once('/').map_or("", |(d, _)| d);
                package_dirs.insert(dir_part.to_owned());
            }
            files.push((vpath, text));
        }
        let _ = analysis.add_asset_files(assets);
        let indexed = analysis.add_files(files);

        if !package_dirs.is_empty() {
            let refs: Vec<&str> = package_dirs.iter().map(String::as_str).collect();
            let _ = analysis.set_package_roots(&refs);
        }
        indexed
    }
}

/// The texts of these files, in their order. Small files wait longer for the disk than for anything
/// else, so several are read at a time.
fn read_all(paths: &[PathBuf]) -> Vec<Option<String>> {
    let read = |path: &PathBuf| {
        let small = fs::metadata(path).is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES);
        small.then(|| fs::read_to_string(path).ok()).flatten()
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let part = paths.len().div_ceil(threads).max(16);
    std::thread::scope(|scope| {
        let parts: Vec<_> = paths
            .chunks(part)
            .map(|part| scope.spawn(move || part.iter().map(read).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap_or_default())
            .collect()
    })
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
