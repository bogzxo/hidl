//! SC5: Recordings tied to Git commit SHAs and data hashes.
//!
//! Tracks the exact commit and source digest a recording was captured against, and
//! reports structural divergence when replaying against current workspace sources.
use crate::{
    diff::{ValueChange, diff_sources},
    repo::{GitError, Repo},
};
use hidl_debug::{Recording, RecordingHeader};
use sha2::{Digest, Sha256};

/// Metadata binding a saved recording to its originating commit and data hash (SC5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRecording {
    pub path: String,
    pub commit: String,
    pub data_hash: String,
    pub source_file: String,
    pub timestamp: i64,
}

impl CommitRecording {
    /// Construct a [`CommitRecording`] directly from a `hidl-debug` [`Recording`].
    pub fn from_recording(
        path: impl Into<String>,
        recording: &Recording,
        source_file: impl Into<String>,
        timestamp: i64,
    ) -> Option<Self> {
        let header = recording.header();
        let commit = header.commit.clone()?;
        let source_file = source_file.into();
        let data_hash = header
            .data_hashes
            .get(&source_file)
            .map(|h| hash_bytes(h))
            .unwrap_or_default();
        Some(Self {
            path: path.into(),
            commit,
            data_hash,
            source_file,
            timestamp,
        })
    }

    /// Whether a `hidl-debug` [`RecordingHeader`] matches this recording's commit SHA.
    pub fn matches_header(&self, header: &RecordingHeader) -> bool {
        header.commit.as_deref() == Some(self.commit.as_str())
    }
}

/// Result of checking a recording against a repository's current commit and file contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitVerification {
    Match { commit: String },
    CommitMoved { recorded: String, current: String },
    DataHashMismatch { expected: String, actual: String },
}

/// Structural divergence between a recording's commit source and current code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DivergenceReport {
    pub commit: String,
    pub current_commit: Option<String>,
    pub changes: Vec<ValueChange>,
}

impl DivergenceReport {
    pub fn has_divergence(&self) -> bool {
        !self.changes.is_empty()
    }
}

/// Compute a canonical lowercase SHA-256 hex digest for source/data bytes.
pub fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Verify that `recording`'s commit SHA matches `repo`'s HEAD and its data hash matches.
pub fn verify_recording_commit(
    repo: &Repo,
    recording: &CommitRecording,
) -> Result<CommitVerification, GitError> {
    let recorded_source = repo.file_at_commit(&recording.commit, &recording.source_file)?;
    let actual_hash = hash_bytes(recorded_source.as_bytes());
    if actual_hash != recording.data_hash {
        return Ok(CommitVerification::DataHashMismatch {
            expected: recording.data_hash.clone(),
            actual: actual_hash,
        });
    }
    let head = repo.head_oid()?;
    if head != recording.commit {
        return Ok(CommitVerification::CommitMoved {
            recorded: recording.commit.clone(),
            current: head,
        });
    }
    Ok(CommitVerification::Match { commit: head })
}

/// Compare the source file at `recording.commit` against `current_source` to report
/// structural value divergence (SC5).
pub fn compare_recording_divergence(
    repo: &Repo,
    recording: &CommitRecording,
    current_source: &str,
) -> Result<DivergenceReport, GitError> {
    let recorded_source = repo.file_at_commit(&recording.commit, &recording.source_file)?;
    let current_commit = repo.head_oid().ok();
    let changes = diff_sources(&recorded_source, current_source);
    Ok(DivergenceReport {
        commit: recording.commit.clone(),
        current_commit,
        changes,
    })
}
