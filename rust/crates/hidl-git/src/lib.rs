//! Source-control integration for HIDL v1 (SC1–SC6), pure Rust with zero C dependencies (D9).
//!
//! Combines a lightweight pure-Rust `.git` reader with HIDL's AST so diffs, blame, merges,
//! bisect, recordings, and timelines operate on structured values instead of raw lines.
pub mod bisect;
pub mod blame;
pub mod diff;
pub mod merge;
pub mod recordings;
pub mod repo;
pub mod timeline;
mod zlib;

pub use bisect::{BisectOutcome, BisectSession, run_bisect};
pub use blame::{CommitSnapshot, Provenance, ValueBlame, blame_history, blame_value};
pub use diff::{ValueChange, ValueMap, diff_sources, extract_values};
pub use merge::{MergeConflict, MergeOutcome, merge_three_way};
pub use recordings::{
    CommitRecording, CommitVerification, DivergenceReport, compare_recording_divergence,
    verify_recording_commit,
};
pub use repo::{Commit, GitError, ObjectKind, Repo, TreeEntry};
pub use timeline::{Timeline, TimelineEntry, TimelineKind};

/// Convenience entry point for Hex's `StructuralDiff` seam: compares two `.hor`
/// source texts at the semantic value level (key/path changes, not raw lines).
#[must_use]
pub fn diff_hor_sources(old_src: &str, new_src: &str) -> Vec<ValueChange> {
    diff_sources(old_src, new_src)
}

/// Convenience entry point for Hex's 3-way merge view: merges `.hor` source texts
/// semantically by value/property key before falling back to conflicts.
#[must_use]
pub fn merge_hor_sources(base: &str, ours: &str, theirs: &str) -> MergeOutcome {
    merge_three_way(base, ours, theirs)
}
