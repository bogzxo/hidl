//! Deterministic effect recorder, binary persistence, streaming, and replay comparison (WP-5.1).
//!
//! All non-determinism enters through [`Recorder`] at the host and `std/sys` boundary (D6, I3):
//! - `Kind::Effect` calls are recorded and replayed through [`VmEffectInterceptor`](crate::recorder::VmEffectInterceptor).
//! - `Kind::Engine` calls never pass through the recorder; they re-execute against snapshots.
//! - Recordings save and stream in canonical `HIDLREC1` format with commit hash, sorted
//!   file/data SHA-256 hashes, CPU family tag (I2), rolling record chain hashes, and a
//!   trailing stream SHA-256 digest.
pub mod hash;
pub mod value;
pub mod wire;

pub use hash::{Sha256, format_hex, normalize_commit_hash, parse_hex, sha256};
pub use value::{RecordedError, RecordedValue};
pub use wire::{StreamReader, StreamSummary, StreamWriter, compute_chain_hash};

use hidl_runtime::{
    Heap, Value, Vm,
    bindings::{self, EffectInterceptor},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fmt, fs,
    io::{Cursor, Read, Write},
    path::Path,
    rc::Rc,
};

/// Name of the per-boundary state digest effect written by replay runs.
pub const STATE_EFFECT: &str = "hidl.state";

/// The `HIDLREC1` format version written now. Version 1 is still read.
pub const FORMAT_VERSION: u32 = 2;

/// Explicit errors returned by recording, persistence, streaming, and replay APIs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecorderError {
    Io(String),
    CorruptData(String),
    TruncatedStream,
    ChecksumMismatch(String),
    UnsupportedVersion(u32),
    InvalidHash(String),
    InvalidCommitHash(String),
    CpuFamilyMismatch {
        recorded: String,
        current: String,
    },
    CommitMismatch {
        recorded: Option<String>,
        current: Option<String>,
    },
    DataHashMismatch {
        path: String,
        expected: [u8; 32],
        actual: [u8; 32],
    },
    MissingDataHash(String),
    UnexpectedDataHash(String),
    UnsupportedValue(String),
    InvalidValue(String),
    LimitExceeded(String),
    ReplayMismatch(Box<Divergence>),
    StreamClosed,
    Busy,
}

impl From<std::io::Error> for RecorderError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

impl fmt::Display for RecorderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "recording I/O error: {msg}"),
            Self::CorruptData(msg) => write!(f, "corrupt recording data: {msg}"),
            Self::TruncatedStream => f.write_str("recording stream ended before footer"),
            Self::ChecksumMismatch(msg) => write!(f, "recording checksum mismatch: {msg}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported recording format version {v}"),
            Self::InvalidHash(msg) => write!(f, "invalid SHA-256 hash: {msg}"),
            Self::InvalidCommitHash(s) => write!(f, "invalid commit hash '{s}'"),
            Self::CpuFamilyMismatch { recorded, current } => write!(
                f,
                "CPU family mismatch: recording is '{recorded}', host is '{current}' (I2)"
            ),
            Self::CommitMismatch { recorded, current } => write!(
                f,
                "commit mismatch: recording is {recorded:?}, current is {current:?}"
            ),
            Self::DataHashMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "data hash mismatch for '{path}': recorded {}, actual {}",
                format_hex(expected),
                format_hex(actual)
            ),
            Self::MissingDataHash(path) => write!(f, "missing data file '{path}' for replay"),
            Self::UnexpectedDataHash(path) => {
                write!(f, "unexpected data hash entry '{path}' not in recording")
            }
            Self::UnsupportedValue(msg) => write!(f, "unsupported effect value: {msg}"),
            Self::InvalidValue(msg) => write!(f, "invalid effect value: {msg}"),
            Self::LimitExceeded(msg) => write!(f, "recording limit exceeded: {msg}"),
            Self::ReplayMismatch(div) => write!(
                f,
                "strict replay diverged at sequence {} (tick {}, step {}): {:?}",
                div.sequence, div.tick, div.step, div.reason
            ),
            Self::StreamClosed => f.write_str("recording stream is already finalized"),
            Self::Busy => f.write_str("recorder is already borrowed or active"),
        }
    }
}

impl std::error::Error for RecorderError {}

/// Metadata stored at the head of every recording for deterministic replay verification (I2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingHeader {
    pub format_version: u32,
    pub cpu_family: String,
    pub build_id: String,
    pub host: String,
    pub commit: Option<String>,
    pub data_hashes: BTreeMap<String, [u8; 32]>,
}

impl RecordingHeader {
    /// Construct a header pinned to the current CPU architecture (`std::env::consts::ARCH`).
    pub fn current(host: impl Into<String>) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            cpu_family: std::env::consts::ARCH.to_owned(),
            build_id: String::new(),
            host: host.into(),
            commit: None,
            data_hashes: BTreeMap::new(),
        }
    }

    pub fn with_build_id(mut self, build_id: impl Into<String>) -> Self {
        self.build_id = build_id.into();
        self
    }

    /// Attach a validated Git commit hash (7..=64 ASCII hex digits).
    pub fn with_commit(mut self, commit: &str) -> Result<Self, RecorderError> {
        self.commit = Some(normalize_commit_hash(commit)?);
        Ok(self)
    }

    /// Hash raw bytes under logical `logical_path` and store its SHA-256 digest.
    pub fn with_data_bytes(mut self, logical_path: impl Into<String>, bytes: &[u8]) -> Self {
        self.data_hashes.insert(logical_path.into(), sha256(bytes));
        self
    }

    /// Record a precomputed SHA-256 digest for `logical_path`.
    pub fn with_data_hash(mut self, logical_path: impl Into<String>, digest: [u8; 32]) -> Self {
        self.data_hashes.insert(logical_path.into(), digest);
        self
    }

    /// Read `fs_path` from disk and record its SHA-256 digest under `logical_path`.
    pub fn with_data_file(
        self,
        logical_path: impl Into<String>,
        fs_path: impl AsRef<Path>,
    ) -> Result<Self, RecorderError> {
        let bytes = fs::read(fs_path)?;
        Ok(self.with_data_bytes(logical_path, &bytes))
    }

    /// This header for a run that follows the recording and may leave it. What
    /// such a run writes is written now, whatever the recording's version.
    fn continued(&self) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            ..self.clone()
        }
    }

    /// Verify that the recording matches this machine's CPU family (I2).
    pub fn verify_cpu_family(&self) -> Result<(), RecorderError> {
        let current = std::env::consts::ARCH;
        if self.cpu_family != current {
            return Err(RecorderError::CpuFamilyMismatch {
                recorded: self.cpu_family.clone(),
                current: current.to_owned(),
            });
        }
        Ok(())
    }

    /// Verify commit hash identity against `current_commit`.
    pub fn verify_commit(&self, current_commit: Option<&str>) -> Result<(), RecorderError> {
        let normalized = current_commit.map(normalize_commit_hash).transpose()?;
        if self.commit != normalized {
            return Err(RecorderError::CommitMismatch {
                recorded: self.commit.clone(),
                current: normalized,
            });
        }
        Ok(())
    }

    /// Verify every recorded data hash against `actual` (exact set and digest match).
    pub fn verify_data_hashes(
        &self,
        actual: &BTreeMap<String, [u8; 32]>,
    ) -> Result<(), RecorderError> {
        for (path, &expected) in &self.data_hashes {
            let Some(&got) = actual.get(path) else {
                return Err(RecorderError::MissingDataHash(path.clone()));
            };
            if got != expected {
                return Err(RecorderError::DataHashMismatch {
                    path: path.clone(),
                    expected,
                    actual: got,
                });
            }
        }
        for path in actual.keys() {
            if !self.data_hashes.contains_key(path) {
                return Err(RecorderError::UnexpectedDataHash(path.clone()));
            }
        }
        Ok(())
    }
}

/// Deterministic category of a recorded external effect (D6, I3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EffectKind {
    /// Any `#[hidl::export(effect)]` or `Bindings::install_effect` call (including `std/sys`).
    HostCall,
    /// Host input sample (key/button state at a deterministic entity identity and tick).
    Input,
    /// Explicit host clock reading.
    Clock,
    /// Explicit host random-number generator seed.
    RandomSeed,
    /// Host-defined deterministic external event.
    External,
}

impl EffectKind {
    pub(crate) fn tag(self) -> u8 {
        match self {
            Self::HostCall => 0,
            Self::Input => 1,
            Self::Clock => 2,
            Self::RandomSeed => 3,
            Self::External => 4,
        }
    }

    pub(crate) fn from_tag(tag: u8) -> Result<Self, RecorderError> {
        match tag {
            0 => Ok(Self::HostCall),
            1 => Ok(Self::Input),
            2 => Ok(Self::Clock),
            3 => Ok(Self::RandomSeed),
            4 => Ok(Self::External),
            other => Err(RecorderError::CorruptData(format!(
                "unknown effect kind tag {other}"
            ))),
        }
    }
}

/// Portable outcome of one effect invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectOutcome {
    Value(RecordedValue),
    Error(RecordedError),
}

/// One sequential effect entry with `(tick, step)` position and rolling SHA-256 chain identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectRecord {
    pub sequence: u64,
    pub tick: u64,
    pub step: u64,
    pub kind: EffectKind,
    pub name: String,
    pub args: Vec<RecordedValue>,
    pub outcome: EffectOutcome,
    pub chain_hash: [u8; 32],
}

impl EffectRecord {
    pub fn summary(&self) -> EffectSummary {
        EffectSummary {
            kind: self.kind,
            name: self.name.clone(),
            args: self.args.clone(),
        }
    }
}

/// Effect call identity without its outcome, used for replay matching and diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectSummary {
    pub kind: EffectKind,
    pub name: String,
    pub args: Vec<RecordedValue>,
}

/// Why a replay diverged from the recorded effect stream (I3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivergenceReason {
    UnexpectedEndOfRecording,
    KindMismatch,
    NameMismatch,
    ArgsMismatch,
}

/// First point where a replay forked from its recording (I3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    pub sequence: u64,
    pub tick: u64,
    pub step: u64,
    pub reason: DivergenceReason,
    pub expected: Option<EffectSummary>,
    pub actual: EffectSummary,
}

/// How [`Recorder`] handles an effect call that does not match the recorded stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayPolicy {
    /// Reject any mismatch or extra effect instead of executing live.
    Strict,
    /// Execute live from the first mismatch onward and mark the timeline diverged (I3).
    AllowDivergence,
}

/// Result of comparing two recordings for replay verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComparisonReport {
    Matched {
        count: u64,
        final_chain_hash: [u8; 32],
    },
    HeaderMismatch {
        field: &'static str,
        expected: String,
        actual: String,
    },
    RecordMismatch {
        sequence: u64,
        field: &'static str,
        expected: String,
        actual: String,
    },
    LengthMismatch {
        expected: u64,
        actual: u64,
    },
}

impl ComparisonReport {
    pub fn is_match(&self) -> bool {
        matches!(self, Self::Matched { .. })
    }
}

/// Owned, immutable effect recording with verified chain integrity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    header: RecordingHeader,
    records: Vec<EffectRecord>,
    chain_hash: [u8; 32],
}

impl Recording {
    /// Validate sequence ordering and chain hashes to construct a [`Recording`].
    pub fn new(header: RecordingHeader, records: Vec<EffectRecord>) -> Result<Self, RecorderError> {
        let mut chain = [0u8; 32];
        for (idx, rec) in records.iter().enumerate() {
            if rec.sequence != idx as u64 {
                return Err(RecorderError::CorruptData(format!(
                    "effect sequence mismatch at index {idx}: got {}",
                    rec.sequence
                )));
            }
            let expected = compute_chain_hash(&chain, rec);
            if rec.chain_hash != expected {
                return Err(RecorderError::ChecksumMismatch(format!(
                    "record {} chain hash mismatch",
                    rec.sequence
                )));
            }
            chain = expected;
        }
        Ok(Self {
            header,
            records,
            chain_hash: chain,
        })
    }

    pub fn header(&self) -> &RecordingHeader {
        &self.header
    }

    pub fn records(&self) -> &[EffectRecord] {
        &self.records
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn chain_hash(&self) -> [u8; 32] {
        self.chain_hash
    }

    /// Verify CPU family, commit hash, and all data hashes against the current environment.
    pub fn verify_environment(
        &self,
        current_commit: Option<&str>,
        current_data: &BTreeMap<String, [u8; 32]>,
    ) -> Result<(), RecorderError> {
        self.header.verify_cpu_family()?;
        self.header.verify_commit(current_commit)?;
        self.header.verify_data_hashes(current_data)?;
        Ok(())
    }

    /// Compare this baseline recording against `other` header-for-header and effect-for-effect.
    /// The format versions may differ: they say how the bytes were laid out, not what ran.
    pub fn compare(&self, other: &Recording) -> ComparisonReport {
        if self.header.cpu_family != other.header.cpu_family {
            return ComparisonReport::HeaderMismatch {
                field: "cpu_family",
                expected: self.header.cpu_family.clone(),
                actual: other.header.cpu_family.clone(),
            };
        }
        if self.header.commit != other.header.commit {
            return ComparisonReport::HeaderMismatch {
                field: "commit",
                expected: format!("{:?}", self.header.commit),
                actual: format!("{:?}", other.header.commit),
            };
        }
        if self.header.data_hashes != other.header.data_hashes {
            return ComparisonReport::HeaderMismatch {
                field: "data_hashes",
                expected: format!("{} entries", self.header.data_hashes.len()),
                actual: format!("{} entries", other.header.data_hashes.len()),
            };
        }
        if let Some(report) = compare_records(&self.records, &other.records) {
            return report;
        }
        ComparisonReport::Matched {
            count: self.records.len() as u64,
            final_chain_hash: self.chain_hash,
        }
    }

    /// Write this recording in canonical `HIDLREC1` format.
    pub fn save_to_writer<W: Write>(&self, writer: W) -> Result<StreamSummary, RecorderError> {
        let mut stream = StreamWriter::new(writer, &self.header)?;
        for rec in &self.records {
            stream.write_record(rec)?;
        }
        stream.finish()
    }

    /// Save this recording to a file at `path`.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<StreamSummary, RecorderError> {
        let file = fs::File::create(path)?;
        self.save_to_writer(std::io::BufWriter::new(file))
    }

    /// Encode this recording into canonical bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, RecorderError> {
        let mut buf = Vec::new();
        self.save_to_writer(&mut buf)?;
        Ok(buf)
    }

    /// Load and verify a `HIDLREC1` recording from `reader`.
    pub fn load_from_reader<R: Read>(reader: R) -> Result<Self, RecorderError> {
        let mut stream = StreamReader::new(reader)?;
        let header = stream.header().clone();
        let mut records = Vec::new();
        while let Some(rec) = stream.next_record()? {
            records.push(rec);
        }
        let summary = stream.summary().ok_or(RecorderError::TruncatedStream)?;
        Ok(Self {
            header,
            records,
            chain_hash: summary.chain_hash,
        })
    }

    /// Load and verify a `HIDLREC1` recording from `path`.
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, RecorderError> {
        let file = fs::File::open(path)?;
        Self::load_from_reader(std::io::BufReader::new(file))
    }

    /// Decode and verify a `HIDLREC1` recording from in-memory bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, RecorderError> {
        Self::load_from_reader(Cursor::new(bytes))
    }
}

/// Compare two effect sequences field by field; `None` when they match.
pub fn compare_records(
    expected: &[EffectRecord],
    actual: &[EffectRecord],
) -> Option<ComparisonReport> {
    let common = expected.len().min(actual.len());
    for i in 0..common {
        let a = &expected[i];
        let b = &actual[i];
        if a.kind != b.kind {
            return Some(ComparisonReport::RecordMismatch {
                sequence: a.sequence,
                field: "kind",
                expected: format!("{:?}", a.kind),
                actual: format!("{:?}", b.kind),
            });
        }
        if a.name != b.name {
            return Some(ComparisonReport::RecordMismatch {
                sequence: a.sequence,
                field: "name",
                expected: a.name.clone(),
                actual: b.name.clone(),
            });
        }
        if a.tick != b.tick {
            return Some(ComparisonReport::RecordMismatch {
                sequence: a.sequence,
                field: "tick",
                expected: a.tick.to_string(),
                actual: b.tick.to_string(),
            });
        }
        if a.step != b.step {
            return Some(ComparisonReport::RecordMismatch {
                sequence: a.sequence,
                field: "step",
                expected: a.step.to_string(),
                actual: b.step.to_string(),
            });
        }
        if a.args != b.args {
            return Some(ComparisonReport::RecordMismatch {
                sequence: a.sequence,
                field: "args",
                expected: format!("{:?}", a.args),
                actual: format!("{:?}", b.args),
            });
        }
        if a.outcome != b.outcome {
            return Some(ComparisonReport::RecordMismatch {
                sequence: a.sequence,
                field: "outcome",
                expected: format!("{:?}", a.outcome),
                actual: format!("{:?}", b.outcome),
            });
        }
        if a.chain_hash != b.chain_hash {
            return Some(ComparisonReport::RecordMismatch {
                sequence: a.sequence,
                field: "chain_hash",
                expected: format_hex(&a.chain_hash),
                actual: format_hex(&b.chain_hash),
            });
        }
    }
    if expected.len() != actual.len() {
        return Some(ComparisonReport::LengthMismatch {
            expected: expected.len() as u64,
            actual: actual.len() as u64,
        });
    }
    None
}

enum Mode {
    Record,
    Replay {
        source: Rc<Recording>,
        cursor: usize,
        policy: ReplayPolicy,
        /// Switch to recording when the source is exhausted (a fork).
        then_record: bool,
    },
}

struct RecorderState {
    header: RecordingHeader,
    mode: Mode,
    tick: u64,
    step: u64,
    /// Sequence number of `records[0]`: nonzero for a windowed replay that
    /// starts at a snapshot instead of at the beginning of the recording.
    base: u64,
    records: Vec<EffectRecord>,
    chain_hash: [u8; 32],
    divergence: Option<Divergence>,
    /// Accept a different [`STATE_EFFECT`] digest without diverging.
    soft_state: bool,
    /// First (tick, sequence) whose state digest differed from the recording.
    state_drift: Option<(u64, u64)>,
    last_error: Option<RecorderError>,
    pending_args: Option<Vec<RecordedValue>>,
    stream: Option<StreamWriter<Box<dyn Write>>>,
    finalized: bool,
}

impl RecorderState {
    fn append(&mut self, mut record: EffectRecord) -> Result<(), RecorderError> {
        if self.finalized {
            return Err(RecorderError::StreamClosed);
        }
        record.sequence = self.base + self.records.len() as u64;
        record.chain_hash = compute_chain_hash(&self.chain_hash, &record);
        if let Some(stream) = &mut self.stream {
            stream.write_record(&record)?;
        }
        self.chain_hash = record.chain_hash;
        self.records.push(record);
        Ok(())
    }

    fn match_replay(
        &mut self,
        kind: EffectKind,
        name: &str,
        args: &[RecordedValue],
        tick: u64,
        step: u64,
    ) -> ReplayDecision {
        if let Mode::Replay {
            source,
            cursor,
            then_record: true,
            ..
        } = &self.mode
            && *cursor >= source.records.len()
            && self.divergence.is_none()
        {
            self.mode = Mode::Record;
        }
        let Mode::Replay {
            source,
            cursor,
            policy,
            ..
        } = &mut self.mode
        else {
            return ReplayDecision::ExecuteLive;
        };
        if self.divergence.is_some() {
            return match policy {
                ReplayPolicy::Strict => ReplayDecision::Reject(self.divergence.clone().unwrap()),
                ReplayPolicy::AllowDivergence => ReplayDecision::ExecuteLive,
            };
        }
        let actual = EffectSummary {
            kind,
            name: name.to_owned(),
            args: args.to_vec(),
        };
        let Some(expected) = source.records.get(*cursor) else {
            let div = Divergence {
                sequence: self.base + self.records.len() as u64,
                tick,
                step,
                reason: DivergenceReason::UnexpectedEndOfRecording,
                expected: None,
                actual,
            };
            self.divergence = Some(div.clone());
            return match policy {
                ReplayPolicy::Strict => ReplayDecision::Reject(div),
                ReplayPolicy::AllowDivergence => ReplayDecision::ExecuteLive,
            };
        };
        let mismatch = if expected.kind != kind {
            Some(DivergenceReason::KindMismatch)
        } else if expected.name != name {
            Some(DivergenceReason::NameMismatch)
        } else if expected.args != args {
            Some(DivergenceReason::ArgsMismatch)
        } else {
            None
        };
        if let Some(reason) = mismatch {
            if self.soft_state
                && kind == EffectKind::External
                && name == STATE_EFFECT
                && expected.name == STATE_EFFECT
            {
                *cursor += 1;
                if self.state_drift.is_none() {
                    self.state_drift = Some((tick, self.base + self.records.len() as u64));
                }
                return ReplayDecision::ExecuteLive;
            }
            let div = Divergence {
                sequence: self.base + self.records.len() as u64,
                tick,
                step,
                reason,
                expected: Some(expected.summary()),
                actual,
            };
            self.divergence = Some(div.clone());
            return match policy {
                ReplayPolicy::Strict => ReplayDecision::Reject(div),
                ReplayPolicy::AllowDivergence => ReplayDecision::ExecuteLive,
            };
        }
        let outcome = expected.outcome.clone();
        *cursor += 1;
        ReplayDecision::Replayed(outcome)
    }
}

enum ReplayDecision {
    ExecuteLive,
    Replayed(EffectOutcome),
    Reject(Divergence),
}

/// Single-threaded handle to the unified effect recorder / replayer (D6, I3).
///
/// Cloning a [`Recorder`] shares the same underlying chronological effect log so
/// VM host effects, `std/sys` capabilities, input samples, clocks, and random
/// seeds interleave in one deterministic sequence.
#[derive(Clone)]
pub struct Recorder {
    state: Rc<RefCell<RecorderState>>,
}

impl Recorder {
    /// Start an in-memory recording session.
    pub fn recording(header: RecordingHeader) -> Self {
        Self {
            state: Rc::new(RefCell::new(RecorderState {
                header,
                mode: Mode::Record,
                tick: 0,
                step: 0,
                base: 0,
                records: Vec::new(),
                chain_hash: [0u8; 32],
                divergence: None,
                soft_state: false,
                state_drift: None,
                last_error: None,
                pending_args: None,
                stream: None,
                finalized: false,
            })),
        }
    }

    /// Start a live streaming recording session writing each effect frame to `writer`.
    pub fn streaming<W: Write + 'static>(
        header: RecordingHeader,
        writer: W,
    ) -> Result<Self, RecorderError> {
        let boxed: Box<dyn Write> = Box::new(writer);
        let stream = StreamWriter::new(boxed, &header)?;
        Ok(Self {
            state: Rc::new(RefCell::new(RecorderState {
                header,
                mode: Mode::Record,
                tick: 0,
                step: 0,
                base: 0,
                records: Vec::new(),
                chain_hash: [0u8; 32],
                divergence: None,
                soft_state: false,
                state_drift: None,
                last_error: None,
                pending_args: None,
                stream: Some(stream),
                finalized: false,
            })),
        })
    }

    /// Start a replay session from `recording`, enforcing CPU-family equality (I2).
    pub fn replaying(recording: Recording, policy: ReplayPolicy) -> Result<Self, RecorderError> {
        recording.header.verify_cpu_family()?;
        Ok(Self::replaying_unchecked(recording, policy))
    }

    /// Start a replay session without rejecting a mismatched CPU family.
    pub fn replaying_unchecked(recording: Recording, policy: ReplayPolicy) -> Self {
        let header = recording.header.continued();
        Self {
            state: Rc::new(RefCell::new(RecorderState {
                header,
                mode: Mode::Replay {
                    source: Rc::new(recording),
                    cursor: 0,
                    policy,
                    then_record: false,
                },
                tick: 0,
                step: 0,
                base: 0,
                records: Vec::new(),
                chain_hash: [0u8; 32],
                divergence: None,
                soft_state: false,
                state_drift: None,
                last_error: None,
                pending_args: None,
                stream: None,
                finalized: false,
            })),
        }
    }

    /// Replay `recording` from the first effect of `from_tick`, as after
    /// restoring a snapshot taken at the start of that tick (WP-5.2).
    ///
    /// Observed records continue the source's sequence numbers and chain
    /// hashes, so [`Recorder::window_report`] compares them exactly with
    /// the recorded window. The recording is shared, not copied.
    pub fn replaying_window(
        recording: Rc<Recording>,
        policy: ReplayPolicy,
        from_tick: u64,
    ) -> Result<Self, RecorderError> {
        let cursor = recording.records.partition_point(|r| r.tick < from_tick);
        Self::replaying_from(recording, policy, cursor as u64, from_tick)
    }

    /// Replay `recording` from effect `sequence`, the [`Recorder::position`]
    /// a snapshot ring stored with the boundary at `tick`.
    pub fn replaying_from(
        recording: Rc<Recording>,
        policy: ReplayPolicy,
        sequence: u64,
        tick: u64,
    ) -> Result<Self, RecorderError> {
        recording.header.verify_cpu_family()?;
        let cursor = usize::try_from(sequence)
            .ok()
            .filter(|&n| n <= recording.records.len())
            .ok_or_else(|| {
                RecorderError::CorruptData(format!(
                    "replay start {sequence} is past the {} recorded effects",
                    recording.records.len()
                ))
            })?;
        let from_tick = tick;
        let chain_hash = cursor
            .checked_sub(1)
            .map_or([0u8; 32], |i| recording.records[i].chain_hash);
        let header = recording.header.continued();
        Ok(Self {
            state: Rc::new(RefCell::new(RecorderState {
                header,
                mode: Mode::Replay {
                    source: recording,
                    cursor,
                    policy,
                    then_record: false,
                },
                tick: from_tick,
                step: 0,
                base: cursor as u64,
                records: Vec::new(),
                chain_hash,
                divergence: None,
                soft_state: false,
                state_drift: None,
                last_error: None,
                pending_args: None,
                stream: None,
                finalized: false,
            })),
        })
    }

    /// Continue the timeline of `timeline` from effect `sequence` (the
    /// position stored with a snapshot), as after rewinding to it.
    ///
    /// Effects before `sequence` are kept as observed. Later effects replay
    /// from `timeline` while the run matches it. The first mismatch marks a
    /// divergence and runs live from there (I3). When the recorded future is
    /// used up without a mismatch, the recorder records live effects. The
    /// result is a complete recording: [`Recorder::finish`] works on it.
    pub fn fork_from(
        timeline: Rc<Recording>,
        sequence: u64,
        tick: u64,
    ) -> Result<Self, RecorderError> {
        let cursor = usize::try_from(sequence)
            .ok()
            .filter(|&n| n <= timeline.records.len())
            .ok_or_else(|| {
                RecorderError::CorruptData(format!(
                    "fork point {sequence} is past the {} recorded effects",
                    timeline.records.len()
                ))
            })?;
        let records = timeline.records[..cursor].to_vec();
        let chain_hash = records.last().map_or([0u8; 32], |r| r.chain_hash);
        Ok(Self {
            state: Rc::new(RefCell::new(RecorderState {
                header: timeline.header.continued(),
                mode: Mode::Replay {
                    source: timeline,
                    cursor,
                    policy: ReplayPolicy::AllowDivergence,
                    then_record: true,
                },
                tick,
                step: 0,
                base: 0,
                records,
                chain_hash,
                divergence: None,
                soft_state: false,
                state_drift: None,
                last_error: None,
                pending_args: None,
                stream: None,
                finalized: false,
            })),
        })
    }

    /// Everything this recorder knows about its timeline: effects observed
    /// so far, preceded by any skipped prefix and, while the replay still
    /// matches, followed by the recorded future it has not reached yet.
    pub fn timeline(&self) -> Recording {
        let st = self.state.borrow();
        let mut records = Vec::new();
        if let Mode::Replay { source, cursor, .. } = &st.mode {
            let base = (st.base as usize).min(source.records.len());
            records.extend_from_slice(&source.records[..base]);
            records.extend_from_slice(&st.records);
            if st.divergence.is_none() {
                records.extend_from_slice(&source.records[(*cursor).min(source.records.len())..]);
            }
        } else {
            records.extend_from_slice(&st.records);
        }
        let chain_hash = records.last().map_or([0u8; 32], |r| r.chain_hash);
        Recording {
            header: st.header.clone(),
            records,
            chain_hash,
        }
    }

    /// Whether the next effect runs live: recording, a fork past its
    /// recorded future, or a replay that diverged under
    /// [`ReplayPolicy::AllowDivergence`].
    pub fn is_live(&self) -> bool {
        let st = self.state.borrow();
        match &st.mode {
            Mode::Record => true,
            Mode::Replay {
                source,
                cursor,
                policy,
                then_record,
            } => {
                (*then_record && *cursor >= source.records.len() && st.divergence.is_none())
                    || (st.divergence.is_some() && *policy == ReplayPolicy::AllowDivergence)
            }
        }
    }

    /// Whether this recorder continues a timeline made by [`Recorder::fork_from`]
    /// and has not yet switched to plain recording.
    pub fn is_fork(&self) -> bool {
        matches!(
            self.state.borrow().mode,
            Mode::Replay {
                then_record: true,
                ..
            }
        )
    }

    /// Let replayed state digests differ without diverging. A fork after a
    /// code change expects different state; only different external
    /// effects fork the timeline (I3). See [`Recorder::state_drift`].
    pub fn soften_state_digests(&self) {
        self.state.borrow_mut().soft_state = true;
    }

    /// First (tick, sequence) where a softened state digest differed.
    pub fn state_drift(&self) -> Option<(u64, u64)> {
        self.state.borrow().state_drift
    }

    /// Sequence number the next appended effect will receive.
    pub fn position(&self) -> u64 {
        let st = self.state.borrow();
        st.base + st.records.len() as u64
    }

    /// Position of the next recorded effect a replay will hand out.
    pub fn replay_cursor(&self) -> Option<usize> {
        match &self.state.borrow().mode {
            Mode::Replay { cursor, .. } => Some(*cursor),
            Mode::Record => None,
        }
    }

    /// The next recorded effect a replay will hand out, if any.
    pub fn peek_replay(&self) -> Option<EffectRecord> {
        match &self.state.borrow().mode {
            Mode::Replay { source, cursor, .. } => source.records.get(*cursor).cloned(),
            Mode::Record => None,
        }
    }

    /// Compare effects observed since this replay started with the
    /// recorded effects it consumed. A missing tail counts as matched,
    /// so a window may end anywhere inside the recording.
    pub fn window_report(&self) -> Option<ComparisonReport> {
        let st = self.state.borrow();
        let Mode::Replay { source, cursor, .. } = &st.mode else {
            return None;
        };
        let start = st.base as usize;
        let end = (*cursor).max(start);
        let expected =
            &source.records[start.min(source.records.len())..end.min(source.records.len())];
        Some(
            compare_records(expected, &st.records).unwrap_or(ComparisonReport::Matched {
                count: st.records.len() as u64,
                final_chain_hash: st.chain_hash,
            }),
        )
    }

    /// Update the host tick counter attached to subsequent recorded effects.
    pub fn set_tick(&self, tick: u64) {
        self.state.borrow_mut().tick = tick;
    }

    pub fn tick(&self) -> u64 {
        self.state.borrow().tick
    }

    /// Update the fallback step counter for non-VM host effects.
    pub fn set_step(&self, step: u64) {
        self.state.borrow_mut().step = step;
    }

    pub fn step(&self) -> u64 {
        self.state.borrow().step
    }

    /// Create a [`VmEffectInterceptor`] backed by this recorder for [`hidl_runtime::bindings::Bindings`].
    pub fn vm_interceptor(&self) -> VmEffectInterceptor {
        VmEffectInterceptor {
            recorder: self.clone(),
        }
    }

    /// Attach this recorder directly to `vm.bindings` so all `Kind::Effect` calls
    /// (including `std/sys`) record and replay automatically while `Kind::Engine`
    /// calls continue running live (I3).
    pub fn attach_vm(&self, vm: &mut Vm) {
        vm.bindings.set_effect_interceptor(self.vm_interceptor());
    }

    /// Record or replay one host input sample identified by deterministic
    /// `(entity_index, entity_generation, tick, action)`.
    pub fn record_input(
        &self,
        entity_index: u32,
        entity_generation: u32,
        tick: u64,
        action: &str,
        live_bits: u8,
    ) -> Result<u8, RecorderError> {
        let args = vec![
            RecordedValue::Int(i64::from(entity_index)),
            RecordedValue::Int(i64::from(entity_generation)),
            RecordedValue::Text(action.to_owned()),
        ];
        let outcome = self.execute_host_effect(EffectKind::Input, action, tick, args, || {
            Ok(RecordedValue::Int(i64::from(live_bits)))
        })?;
        match outcome {
            EffectOutcome::Value(RecordedValue::Int(bits)) => u8::try_from(bits)
                .map_err(|_| RecorderError::CorruptData(format!("invalid button bits {bits}"))),
            other => Err(RecorderError::CorruptData(format!(
                "unexpected input effect outcome: {other:?}"
            ))),
        }
    }

    /// Record or replay a deterministic host clock reading.
    pub fn record_clock(
        &self,
        name: &str,
        live: impl FnOnce() -> i64,
    ) -> Result<i64, RecorderError> {
        let tick = self.tick();
        let outcome =
            self.execute_host_effect(EffectKind::Clock, name, tick, Vec::new(), || {
                Ok(RecordedValue::Int(live()))
            })?;
        match outcome {
            EffectOutcome::Value(RecordedValue::Int(v)) => Ok(v),
            other => Err(RecorderError::CorruptData(format!(
                "unexpected clock outcome: {other:?}"
            ))),
        }
    }

    /// Record or replay a deterministic host random seed `(state, stream)`.
    pub fn record_random_seed(
        &self,
        name: &str,
        live: impl FnOnce() -> (i64, i64),
    ) -> Result<(i64, i64), RecorderError> {
        let tick = self.tick();
        let outcome =
            self.execute_host_effect(EffectKind::RandomSeed, name, tick, Vec::new(), || {
                let (a, b) = live();
                Ok(RecordedValue::Tuple(vec![
                    RecordedValue::Int(a),
                    RecordedValue::Int(b),
                ]))
            })?;
        match outcome {
            EffectOutcome::Value(RecordedValue::Tuple(items)) => match items.as_slice() {
                [RecordedValue::Int(a), RecordedValue::Int(b)] => Ok((*a, *b)),
                _ => Err(RecorderError::CorruptData(
                    "invalid random seed tuple".into(),
                )),
            },
            other => Err(RecorderError::CorruptData(format!(
                "unexpected random seed outcome: {other:?}"
            ))),
        }
    }

    /// Record or replay an arbitrary deterministic host external effect.
    pub fn record_external(
        &self,
        name: &str,
        args: Vec<RecordedValue>,
        live: impl FnOnce() -> Result<RecordedValue, RecordedError>,
    ) -> Result<Result<RecordedValue, RecordedError>, RecorderError> {
        let tick = self.tick();
        let outcome = self.execute_host_effect(EffectKind::External, name, tick, args, live)?;
        Ok(match outcome {
            EffectOutcome::Value(v) => Ok(v),
            EffectOutcome::Error(e) => Err(e),
        })
    }

    fn execute_host_effect(
        &self,
        kind: EffectKind,
        name: &str,
        tick: u64,
        args: Vec<RecordedValue>,
        live: impl FnOnce() -> Result<RecordedValue, RecordedError>,
    ) -> Result<EffectOutcome, RecorderError> {
        let (step, decision) = {
            let mut st = self
                .state
                .try_borrow_mut()
                .map_err(|_| RecorderError::Busy)?;
            if st.finalized {
                return Err(RecorderError::StreamClosed);
            }
            let step = st.step;
            let decision = st.match_replay(kind, name, &args, tick, step);
            (step, decision)
        };
        let outcome = match decision {
            ReplayDecision::Reject(div) => {
                let err = RecorderError::ReplayMismatch(Box::new(div));
                self.state.borrow_mut().last_error = Some(err.clone());
                return Err(err);
            }
            ReplayDecision::Replayed(outcome) => outcome,
            ReplayDecision::ExecuteLive => match live() {
                Ok(v) => EffectOutcome::Value(v),
                Err(e) => EffectOutcome::Error(e),
            },
        };
        let mut st = self
            .state
            .try_borrow_mut()
            .map_err(|_| RecorderError::Busy)?;
        st.append(EffectRecord {
            sequence: 0,
            tick,
            step,
            kind,
            name: name.to_owned(),
            args,
            outcome: outcome.clone(),
            chain_hash: [0u8; 32],
        })?;
        Ok(outcome)
    }

    pub fn header(&self) -> RecordingHeader {
        self.state.borrow().header.clone()
    }

    pub fn len(&self) -> usize {
        self.state.borrow().records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.state.borrow().records.is_empty()
    }

    pub fn records(&self) -> Vec<EffectRecord> {
        self.state.borrow().records.clone()
    }

    pub fn divergence(&self) -> Option<Divergence> {
        self.state.borrow().divergence.clone()
    }

    pub fn is_diverged(&self) -> bool {
        self.state.borrow().divergence.is_some()
    }

    pub fn last_error(&self) -> Option<RecorderError> {
        self.state.borrow().last_error.clone()
    }

    /// Compare observed effects against the source recording when running in replay mode.
    pub fn compare_against_recorded(&self) -> Option<ComparisonReport> {
        let st = self.state.borrow();
        let Mode::Replay { source, .. } = &st.mode else {
            return None;
        };
        if st.base != 0 {
            drop(st);
            return self.window_report();
        }
        let observed = Recording {
            header: st.header.clone(),
            records: st.records.clone(),
            chain_hash: st.chain_hash,
        };
        Some(source.compare(&observed))
    }

    /// Finalize any attached streaming writer and return the complete owned [`Recording`].
    pub fn finish(&self) -> Result<Recording, RecorderError> {
        let mut st = self
            .state
            .try_borrow_mut()
            .map_err(|_| RecorderError::Busy)?;
        if let Some(err) = st.last_error.clone() {
            return Err(err);
        }
        if st.base != 0 {
            return Err(RecorderError::CorruptData(
                "a windowed replay holds part of a recording; use window_report".into(),
            ));
        }
        if let Some(stream) = st.stream.take() {
            stream.finish()?;
        }
        st.finalized = true;
        Ok(Recording {
            header: st.header.clone(),
            records: st.records.clone(),
            chain_hash: st.chain_hash,
        })
    }
}

/// [`EffectInterceptor`] adapter connecting [`Recorder`] to [`hidl_runtime::bindings::Bindings`].
pub struct VmEffectInterceptor {
    recorder: Recorder,
}

impl EffectInterceptor for VmEffectInterceptor {
    fn before_effect(
        &mut self,
        name: &'static str,
        step: u64,
        heap: &mut Heap,
        args: &[Value],
    ) -> Option<bindings::Result<Value>> {
        let mut recorded_args = Vec::with_capacity(args.len());
        for arg in args {
            match RecordedValue::from_vm(heap, arg) {
                Ok(v) => recorded_args.push(v),
                Err(err) => {
                    if let Ok(mut st) = self.recorder.state.try_borrow_mut() {
                        st.last_error = Some(err);
                    }
                    return Some(Err(bindings::Error::Data(
                        "unsupported effect value for recording",
                    )));
                }
            }
        }
        let Ok(mut st) = self.recorder.state.try_borrow_mut() else {
            return Some(Err(bindings::Error::Denied));
        };
        if st.finalized {
            st.last_error = Some(RecorderError::StreamClosed);
            return Some(Err(bindings::Error::Denied));
        }
        let tick = st.tick;
        match st.match_replay(EffectKind::HostCall, name, &recorded_args, tick, step) {
            ReplayDecision::ExecuteLive => {
                st.pending_args = Some(recorded_args);
                None
            }
            ReplayDecision::Reject(div) => {
                st.last_error = Some(RecorderError::ReplayMismatch(Box::new(div)));
                Some(Err(bindings::Error::Denied))
            }
            ReplayDecision::Replayed(outcome) => {
                let materialized = match &outcome {
                    EffectOutcome::Value(v) => match v.to_vm(heap) {
                        Ok(val) => Ok(val),
                        Err(err) => {
                            st.last_error = Some(err);
                            return Some(Err(bindings::Error::Data(
                                "failed to materialize replayed effect value",
                            )));
                        }
                    },
                    EffectOutcome::Error(err) => Err(err.to_binding()),
                };
                if let Err(err) = st.append(EffectRecord {
                    sequence: 0,
                    tick,
                    step,
                    kind: EffectKind::HostCall,
                    name: name.to_owned(),
                    args: recorded_args,
                    outcome,
                    chain_hash: [0u8; 32],
                }) {
                    st.last_error = Some(err);
                    return Some(Err(bindings::Error::Data(
                        "failed to append replayed effect record",
                    )));
                }
                Some(materialized)
            }
        }
    }

    fn after_effect(
        &mut self,
        name: &'static str,
        step: u64,
        heap: &Heap,
        args: &[Value],
        outcome: &bindings::Result<Value>,
        replayed: bool,
    ) {
        if replayed {
            return;
        }
        let Ok(mut st) = self.recorder.state.try_borrow_mut() else {
            return;
        };
        let recorded_args = match st.pending_args.take() {
            Some(captured) => captured,
            None => {
                let mut fallback = Vec::with_capacity(args.len());
                for arg in args {
                    match RecordedValue::from_vm(heap, arg) {
                        Ok(v) => fallback.push(v),
                        Err(err) => {
                            st.last_error = Some(err);
                            return;
                        }
                    }
                }
                fallback
            }
        };
        let recorded_outcome = match outcome {
            Ok(v) => match RecordedValue::from_vm(heap, v) {
                Ok(rv) => EffectOutcome::Value(rv),
                Err(err) => {
                    st.last_error = Some(err);
                    return;
                }
            },
            Err(err) => EffectOutcome::Error(RecordedError::from_binding(err)),
        };
        let tick = st.tick;
        if let Err(err) = st.append(EffectRecord {
            sequence: 0,
            tick,
            step,
            kind: EffectKind::HostCall,
            name: name.to_owned(),
            args: recorded_args,
            outcome: recorded_outcome,
            chain_hash: [0u8; 32],
        }) {
            st.last_error = Some(err);
        }
    }
}
