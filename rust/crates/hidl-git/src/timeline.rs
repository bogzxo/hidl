//! SC6: Unified chronological timeline merging saves, Git commits, and recordings.
//!
//! Lets Hex scrub across editor saves, commits, and replay recordings on a single
//! timeline.
use crate::{recordings::CommitRecording, repo::Commit};

/// Category tag for UI filtering on the unified timeline (SC6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimelineKind {
    Save,
    Commit,
    Recording,
}

/// One event on the unified Hex timeline (SC6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineEntry {
    Save {
        timestamp: i64,
        file: String,
        digest: String,
    },
    Commit {
        timestamp: i64,
        oid: String,
        author: String,
        summary: String,
    },
    Recording {
        timestamp: i64,
        path: String,
        commit: String,
        data_hash: String,
    },
}

impl TimelineEntry {
    pub fn timestamp(&self) -> i64 {
        match self {
            Self::Save { timestamp, .. }
            | Self::Commit { timestamp, .. }
            | Self::Recording { timestamp, .. } => *timestamp,
        }
    }

    pub fn kind(&self) -> TimelineKind {
        match self {
            Self::Save { .. } => TimelineKind::Save,
            Self::Commit { .. } => TimelineKind::Commit,
            Self::Recording { .. } => TimelineKind::Recording,
        }
    }
}

/// Unified, timestamp-sorted stream of saves, commits, and recordings (SC6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    entries: Vec<TimelineEntry>,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_save(&mut self, timestamp: i64, file: impl Into<String>, digest: impl Into<String>) {
        self.entries.push(TimelineEntry::Save {
            timestamp,
            file: file.into(),
            digest: digest.into(),
        });
    }

    pub fn push_commit(&mut self, commit: &Commit) {
        self.entries.push(TimelineEntry::Commit {
            timestamp: commit.timestamp,
            oid: commit.oid.clone(),
            author: commit.author.clone(),
            summary: commit.summary().to_owned(),
        });
    }

    pub fn push_recording(&mut self, recording: &CommitRecording) {
        self.entries.push(TimelineEntry::Recording {
            timestamp: recording.timestamp,
            path: recording.path.clone(),
            commit: recording.commit.clone(),
            data_hash: recording.data_hash.clone(),
        });
    }

    /// Sort entries chronologically (oldest first).
    pub fn sort(&mut self) {
        self.entries.sort_by_key(TimelineEntry::timestamp);
    }

    pub fn entries(&self) -> &[TimelineEntry] {
        &self.entries
    }

    /// Build a sorted timeline from saves, commits, and recordings.
    pub fn merge(
        saves: impl IntoIterator<Item = (i64, String, String)>,
        commits: &[Commit],
        recordings: &[CommitRecording],
    ) -> Self {
        let mut tl = Self::new();
        for (ts, file, digest) in saves {
            tl.push_save(ts, file, digest);
        }
        for c in commits {
            tl.push_commit(c);
        }
        for r in recordings {
            tl.push_recording(r);
        }
        tl.sort();
        tl
    }
}
