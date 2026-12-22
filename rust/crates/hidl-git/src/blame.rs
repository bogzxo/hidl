//! SC2: Per-value blame tracing who last changed a value, including provenance
//! through spreads (`...`) and `merge(shared, own)`.
use crate::{
    diff::{extract_values, same_value, walk_values},
    repo::{Commit, GitError, Repo},
};

/// One commit + file source pair ordered newest-first for [`blame_history`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitSnapshot {
    pub commit: String,
    pub author: String,
    pub timestamp: i64,
    pub summary: String,
    pub source: String,
}

/// Where a blamed value originates (direct assignment, spread, or `merge()` call).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provenance {
    Direct,
    Spread(String),
    Merge(Vec<String>),
}

/// Blame result for one structural value path (SC2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueBlame {
    pub path: String,
    pub value: String,
    pub commit: String,
    pub author: String,
    pub timestamp: i64,
    pub summary: String,
    pub provenance: Provenance,
}

/// Trace who last changed `value_path` in `file_path` by walking `repo`'s HEAD history.
pub fn blame_value(
    repo: &Repo,
    file_path: &str,
    value_path: &str,
    max_commits: usize,
) -> Result<Option<ValueBlame>, GitError> {
    let head = repo.head_oid()?;
    let commits: Vec<Commit> = repo.log(&head, max_commits)?;
    let mut snapshots = Vec::new();
    for c in commits {
        if let Ok(source) = repo.file_at_commit(&c.oid, file_path) {
            snapshots.push(CommitSnapshot {
                summary: c.summary().to_owned(),
                commit: c.oid,
                author: c.author,
                timestamp: c.timestamp,
                source,
            });
        }
    }
    Ok(blame_history(&snapshots, value_path))
}

/// Trace who last changed `value_path` over a newest-first list of [`CommitSnapshot`]s.
pub fn blame_history(commits: &[CommitSnapshot], value_path: &str) -> Option<ValueBlame> {
    let latest = commits.first()?;
    let latest_values = extract_values(&latest.source);
    let current_val = latest_values.get(value_path)?.clone();
    let provenance = detect_provenance(&latest.source, value_path);

    let mut owner = latest;
    for older in &commits[1..] {
        let older_values = extract_values(&older.source);
        match older_values.get(value_path) {
            Some(v) if same_value(v, &current_val) => owner = older,
            _ => break,
        }
    }

    Some(ValueBlame {
        path: value_path.to_owned(),
        value: current_val,
        commit: owner.commit.clone(),
        author: owner.author.clone(),
        timestamp: owner.timestamp,
        summary: owner.summary.clone(),
        provenance,
    })
}

/// Provenance of one value: read from its own expression first, then from
/// the declaration that holds it, never from unrelated declarations.
fn detect_provenance(source: &str, value_path: &str) -> Provenance {
    let parsed = hidl_syntax::parse(source, hidl_syntax::ParseOptions::default());
    let ast = &parsed.ast;
    let mut at = None;
    walk_values(ast, &mut |key, span| {
        if key == value_path {
            at = Some(span);
        }
    });
    let Some(span) = at else {
        return Provenance::Direct;
    };
    let src = ast.source();
    if let Some(found) = span.text(src).and_then(merge_args) {
        return found;
    }
    let decl = ast.nodes[ast.root]
        .children
        .iter()
        .map(|&c| ast.nodes[c].span)
        .find(|d| d.start <= span.start && span.end <= d.end);
    let Some(text) = decl.and_then(|d| d.text(src)) else {
        return Provenance::Direct;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("...") {
            let origin = rest.trim_end_matches([',', ';', ' ']).trim().to_owned();
            if !origin.is_empty() {
                return Provenance::Spread(origin);
            }
        }
    }
    text.find("merge(")
        .and_then(|i| merge_args(&text[i..]))
        .unwrap_or(Provenance::Direct)
}

fn merge_args(text: &str) -> Option<Provenance> {
    let idx = text.find("merge(")?;
    let inside = &text[idx + 6..];
    let end = inside.find(')')?;
    let args: Vec<String> = inside[..end]
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    (!args.is_empty()).then_some(Provenance::Merge(args))
}
