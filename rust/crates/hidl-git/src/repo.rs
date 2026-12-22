//! Pure-Rust `.git` repository reader (D9): HEAD, refs, tags, branches,
//! loose zlib objects, commit & tree parsing, and history traversal.
use crate::zlib::decompress_zlib;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    NotARepo(PathBuf),
    Io(String),
    CorruptObject(String),
    MissingObject(String),
    MissingRef(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotARepo(p) => write!(f, "not a git repository: {}", p.display()),
            Self::Io(e) => write!(f, "git I/O error: {e}"),
            Self::CorruptObject(e) => write!(f, "corrupt git object: {e}"),
            Self::MissingObject(oid) => write!(f, "missing git object: {oid}"),
            Self::MissingRef(r) => write!(f, "missing git ref: {r}"),
        }
    }
}

impl std::error::Error for GitError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Blob,
    Tree,
    Commit,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub oid: String,
    pub tree: String,
    pub parents: Vec<String>,
    pub author: String,
    pub timestamp: i64,
    pub message: String,
}

impl Commit {
    pub fn summary(&self) -> &str {
        self.message.lines().next().unwrap_or("")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    pub mode: String,
    pub name: String,
    pub oid: String,
}

impl TreeEntry {
    pub fn is_tree(&self) -> bool {
        self.mode == "40000" || self.mode == "040000"
    }
}

/// Lightweight read-only handle over a `.git` directory.
#[derive(Clone, Debug)]
pub struct Repo {
    git_dir: PathBuf,
}

impl Repo {
    /// Open a repository at `root` (containing `.git`) or directly at a `.git` directory.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, GitError> {
        let p = root.as_ref();
        let dot_git = p.join(".git");
        let git_dir = if dot_git.is_dir() {
            dot_git
        } else if dot_git.is_file() {
            let text = fs::read_to_string(&dot_git).map_err(|e| GitError::Io(e.to_string()))?;
            let target = text
                .trim()
                .strip_prefix("gitdir:")
                .map(str::trim)
                .ok_or_else(|| GitError::NotARepo(p.to_path_buf()))?;
            let resolved = PathBuf::from(target);
            if resolved.is_absolute() {
                resolved
            } else {
                p.join(resolved)
            }
        } else if p.join("HEAD").is_file() && p.join("objects").is_dir() {
            p.to_path_buf()
        } else {
            return Err(GitError::NotARepo(p.to_path_buf()));
        };
        Ok(Self { git_dir })
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Resolve `HEAD` to a commit SHA.
    pub fn head_oid(&self) -> Result<String, GitError> {
        let head = fs::read_to_string(self.git_dir.join("HEAD"))
            .map_err(|e| GitError::Io(e.to_string()))?;
        let trimmed = head.trim();
        if let Some(refname) = trimmed.strip_prefix("ref:") {
            self.resolve_ref(refname.trim())
        } else {
            Ok(trimmed.to_owned())
        }
    }

    /// Resolve a branch, tag, full ref name, or raw 40-char hex SHA.
    pub fn resolve_ref(&self, name: &str) -> Result<String, GitError> {
        if is_oid(name) {
            return Ok(name.to_ascii_lowercase());
        }
        let candidates = [
            name.to_owned(),
            format!("refs/heads/{name}"),
            format!("refs/tags/{name}"),
            format!("refs/remotes/{name}"),
        ];
        for cand in &candidates {
            let path = self.git_dir.join(cand);
            if path.is_file() {
                let text = fs::read_to_string(&path).map_err(|e| GitError::Io(e.to_string()))?;
                let val = text.trim();
                if let Some(sym) = val.strip_prefix("ref:") {
                    return self.resolve_ref(sym.trim());
                }
                return Ok(val.to_owned());
            }
        }
        let packed = self.read_packed_refs();
        for cand in &candidates {
            if let Some(oid) = packed.get(cand) {
                return Ok(oid.clone());
            }
        }
        Err(GitError::MissingRef(name.to_owned()))
    }

    /// List all branch names under `refs/heads/` and `packed-refs`.
    pub fn branches(&self) -> Vec<String> {
        self.list_refs("refs/heads")
    }

    /// List all tag names under `refs/tags/` and `packed-refs`.
    pub fn tags(&self) -> Vec<String> {
        self.list_refs("refs/tags")
    }

    fn list_refs(&self, prefix: &str) -> Vec<String> {
        let mut names = BTreeSet::new();
        let dir = self.git_dir.join(prefix);
        collect_ref_files(&dir, prefix, prefix, &mut names);
        let packed = self.read_packed_refs();
        let slash = format!("{prefix}/");
        for k in packed.keys() {
            if let Some(short) = k.strip_prefix(&slash) {
                names.insert(short.to_owned());
            }
        }
        names.into_iter().collect()
    }

    fn read_packed_refs(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let Ok(text) = fs::read_to_string(self.git_dir.join("packed-refs")) else {
            return out;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            if let Some((oid, name)) = line.split_once(' ')
                && is_oid(oid)
            {
                out.insert(name.trim().to_owned(), oid.to_owned());
            }
        }
        out
    }

    /// Read and inflate a loose Git object by SHA.
    pub fn read_object(&self, oid: &str) -> Result<(ObjectKind, Vec<u8>), GitError> {
        if !is_oid(oid) {
            return Err(GitError::CorruptObject(format!("invalid oid: {oid}")));
        }
        let oid = oid.to_ascii_lowercase();
        let path = self.git_dir.join("objects").join(&oid[..2]).join(&oid[2..]);
        if !path.is_file() {
            return Err(GitError::MissingObject(oid));
        }
        let compressed = fs::read(&path).map_err(|e| GitError::Io(e.to_string()))?;
        let raw = decompress_zlib(&compressed).map_err(GitError::CorruptObject)?;
        let nul = raw
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| GitError::CorruptObject("missing object header NUL".into()))?;
        let header = std::str::from_utf8(&raw[..nul])
            .map_err(|_| GitError::CorruptObject("non-UTF8 object header".into()))?;
        let (kind_str, _) = header
            .split_once(' ')
            .ok_or_else(|| GitError::CorruptObject("malformed object header".into()))?;
        let kind = match kind_str {
            "blob" => ObjectKind::Blob,
            "tree" => ObjectKind::Tree,
            "commit" => ObjectKind::Commit,
            "tag" => ObjectKind::Tag,
            other => {
                return Err(GitError::CorruptObject(format!(
                    "unknown object kind: {other}"
                )));
            }
        };
        Ok((kind, raw[nul + 1..].to_vec()))
    }

    pub fn read_commit(&self, oid: &str) -> Result<Commit, GitError> {
        let (kind, body) = self.read_object(oid)?;
        if kind != ObjectKind::Commit {
            return Err(GitError::CorruptObject(format!("{oid} is not a commit")));
        }
        let text = String::from_utf8(body)
            .map_err(|_| GitError::CorruptObject("commit is not valid UTF-8".into()))?;
        let (headers, message) = text.split_once("\n\n").unwrap_or((&text, ""));
        let mut tree = String::new();
        let mut parents = Vec::new();
        let mut author = String::new();
        let mut timestamp = 0i64;
        for line in headers.lines() {
            if let Some(t) = line.strip_prefix("tree ") {
                tree = t.trim().to_owned();
            } else if let Some(p) = line.strip_prefix("parent ") {
                parents.push(p.trim().to_owned());
            } else if let Some(a) = line.strip_prefix("author ") {
                let (name, ts) = parse_identity(a);
                author = name;
                timestamp = ts;
            }
        }
        Ok(Commit {
            oid: oid.to_ascii_lowercase(),
            tree,
            parents,
            author,
            timestamp,
            message: message.to_owned(),
        })
    }

    pub fn read_tree(&self, oid: &str) -> Result<Vec<TreeEntry>, GitError> {
        let (kind, body) = self.read_object(oid)?;
        if kind != ObjectKind::Tree {
            return Err(GitError::CorruptObject(format!("{oid} is not a tree")));
        }
        let mut entries = Vec::new();
        let mut pos = 0usize;
        while pos < body.len() {
            let space = body[pos..]
                .iter()
                .position(|&b| b == b' ')
                .ok_or_else(|| GitError::CorruptObject("tree entry missing space".into()))?
                + pos;
            let mode = std::str::from_utf8(&body[pos..space])
                .map_err(|_| GitError::CorruptObject("non-UTF8 tree mode".into()))?
                .to_owned();
            let nul = body[space + 1..]
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| GitError::CorruptObject("tree entry missing NUL".into()))?
                + space
                + 1;
            let name = std::str::from_utf8(&body[space + 1..nul])
                .map_err(|_| GitError::CorruptObject("non-UTF8 tree entry name".into()))?
                .to_owned();
            let oid_start = nul + 1;
            let oid_end = oid_start + 20;
            if oid_end > body.len() {
                return Err(GitError::CorruptObject("truncated tree entry SHA".into()));
            }
            let entry_oid = hex_encode(&body[oid_start..oid_end]);
            entries.push(TreeEntry {
                mode,
                name,
                oid: entry_oid,
            });
            pos = oid_end;
        }
        Ok(entries)
    }

    /// Read the UTF-8 contents of `file_path` (slash-separated) at `commit_oid`.
    pub fn file_at_commit(&self, commit_oid: &str, file_path: &str) -> Result<String, GitError> {
        let commit = self.read_commit(commit_oid)?;
        let mut current_tree = commit.tree;
        let parts: Vec<&str> = file_path
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .collect();
        for (i, part) in parts.iter().enumerate() {
            let entries = self.read_tree(&current_tree)?;
            let entry = entries
                .into_iter()
                .find(|e| e.name == *part)
                .ok_or_else(|| GitError::MissingObject(format!("{commit_oid}:{file_path}")))?;
            if i + 1 == parts.len() {
                let (kind, bytes) = self.read_object(&entry.oid)?;
                if kind != ObjectKind::Blob {
                    return Err(GitError::CorruptObject(format!("{file_path} is not a blob")));
                }
                return String::from_utf8(bytes)
                    .map_err(|_| GitError::CorruptObject("blob is not valid UTF-8".into()));
            }
            current_tree = entry.oid;
        }
        Err(GitError::MissingObject(format!("{commit_oid}:{file_path}")))
    }

    /// Walk first-parent history starting from `start_oid`, newest first, up to `limit` commits.
    pub fn log(&self, start_oid: &str, limit: usize) -> Result<Vec<Commit>, GitError> {
        let mut out = Vec::new();
        let mut current = Some(start_oid.to_owned());
        while let Some(oid) = current {
            if out.len() >= limit {
                break;
            }
            let commit = self.read_commit(&oid)?;
            current = commit.parents.first().cloned();
            out.push(commit);
        }
        Ok(out)
    }
}

fn collect_ref_files(dir: &Path, base_prefix: &str, current_prefix: &str, out: &mut BTreeSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let full = format!("{current_prefix}/{name}");
        if path.is_dir() {
            collect_ref_files(&path, base_prefix, &full, out);
        } else if let Some(short) = full.strip_prefix(&format!("{base_prefix}/")) {
            out.insert(short.to_owned());
        }
    }
}

fn parse_identity(raw: &str) -> (String, i64) {
    let Some(lt) = raw.find('<') else {
        return (raw.trim().to_owned(), 0);
    };
    let name = raw[..lt].trim().to_owned();
    let after = raw[lt..].split_once('>').map(|(_, r)| r.trim()).unwrap_or("");
    let ts = after
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    (name, ts)
}

fn is_oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
