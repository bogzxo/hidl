//! Deterministic replay and replay-check mode (WP-5.2, I2, I3, I13).
//!
//! A host runs ticks through [`TickHost`]. At every tick boundary the
//! runner captures a snapshot into a [`SnapshotRing`] and, at a chosen
//! interval, records a digest of the canonical state bytes into the effect
//! log as an [`EffectKind::External`](crate::recorder::EffectKind::External) effect
//! named [`STATE_EFFECT`](crate::recorder::STATE_EFFECT). A
//! replay of the recording therefore checks the state as well as the
//! effects, tick by tick, without a second file format.
//!
//! [`verify`](crate::replay::verify) is replay-check mode: it restores each retained snapshot,
//! re-runs the ticks up to the next one with recorded effects, and compares
//! the resulting state byte for byte with the snapshot that was captured.
use crate::{
    recorder::{
        ComparisonReport, Divergence, EffectKind, RecordedValue, Recorder, RecorderError,
        Recording, ReplayPolicy, format_hex, sha256,
    },
    ring::{Marker, MarkerKind, Pages, SnapshotRing},
};
use hidl_compiler::mir::{FnId, Source, Type};
use hidl_runtime::{Trap, Value, Vm, vm::Checkpoint};
use std::{fmt, ops::Range, rc::Rc, time::Duration};
use web_time::Instant;

pub use crate::recorder::STATE_EFFECT;

/// A host whose state can be snapshotted at tick boundaries and whose
/// ticks take every external input through a [`Recorder`].
pub trait TickHost {
    type Snapshot: Clone + Pages;
    /// Snapshot the complete host state at a clean tick boundary.
    fn capture(&mut self) -> Result<Self::Snapshot, String>;
    /// Replace the host state with `snapshot`.
    fn restore(&mut self, snapshot: &Self::Snapshot) -> Result<(), String>;
    /// Canonical same-build bytes compared by replay-check mode.
    fn state_bytes(&self, snapshot: &Self::Snapshot) -> Vec<u8>;
    /// Run tick `tick`. Every non-deterministic input must go through
    /// `recorder` (effects, input samples, clocks and random seeds).
    fn run_tick(&mut self, tick: u64, recorder: &Recorder) -> Result<(), String>;
}

/// Where a replayed state first differs from the recorded state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateMismatch {
    /// The boundary whose state differs.
    pub tick: u64,
    /// The snapshot the replay started from.
    pub from_tick: u64,
    /// First differing byte of the canonical state, or the shorter length.
    pub offset: usize,
    pub expected_len: usize,
    pub actual_len: usize,
    pub expected_digest: String,
    pub actual_digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayError {
    Host {
        tick: u64,
        message: String,
    },
    Recorder {
        tick: u64,
        error: RecorderError,
    },
    /// A replayed state differs from the snapshot captured at that boundary.
    State(Box<StateMismatch>),
    /// The recorded digest at a boundary differs from the replayed state.
    Digest {
        tick: u64,
        expected: String,
        actual: String,
    },
    /// The effects of a replayed window differ from the recording.
    Effects {
        from_tick: u64,
        to_tick: u64,
        report: ComparisonReport,
    },
    /// The replay asked for an effect the recording does not hold (I3).
    Diverged(Box<Divergence>),
    NoSnapshots,
    /// No retained snapshot at the start of this tick.
    NoSnapshotAt(u64),
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host { tick, message } => write!(f, "tick {tick}: {message}"),
            Self::Recorder { tick, error } => write!(f, "tick {tick}: {error}"),
            Self::State(m) => write!(
                f,
                "tick {} replayed from tick {} differs at byte {} ({} vs {} bytes, {} vs {})",
                m.tick,
                m.from_tick,
                m.offset,
                m.expected_len,
                m.actual_len,
                m.expected_digest,
                m.actual_digest
            ),
            Self::Digest {
                tick,
                expected,
                actual,
            } => write!(
                f,
                "tick {tick}: state digest {actual} differs from recorded {expected}"
            ),
            Self::Effects {
                from_tick,
                to_tick,
                report,
            } => write!(
                f,
                "ticks {from_tick}..{to_tick}: replayed effects differ: {report:?}"
            ),
            Self::Diverged(d) => write!(
                f,
                "tick {} step {}: replay diverged at effect {} ({:?}): {}",
                d.tick, d.step, d.sequence, d.reason, d.actual.name
            ),
            Self::NoSnapshots => write!(f, "no snapshots to replay from"),
            Self::NoSnapshotAt(t) => write!(f, "no retained snapshot at the start of tick {t}"),
        }
    }
}

impl std::error::Error for ReplayError {}

/// Options shared by recording, replay and replay-check runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Record a state digest at every boundary whose tick is a multiple of
    /// this. Zero records none.
    pub digest_every: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self { digest_every: 1 }
    }
}

/// What a run or check covered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub ticks: u64,
    pub windows: u64,
    pub effects: u64,
    pub digests: u64,
    pub bytes_compared: u64,
    pub run_time: Duration,
    pub capture_time: Duration,
}

fn digest(bytes: &[u8]) -> String {
    format_hex(&sha256(bytes))
}

fn host<T>(tick: u64, r: Result<T, String>) -> Result<T, ReplayError> {
    r.map_err(|message| ReplayError::Host { tick, message })
}

fn recorder_error(tick: u64, error: RecorderError) -> ReplayError {
    match error {
        RecorderError::ReplayMismatch(d) => {
            digest_mismatch(&d).unwrap_or_else(|| ReplayError::Diverged(d))
        }
        error => ReplayError::Recorder { tick, error },
    }
}

fn digest_mismatch(d: &Divergence) -> Option<ReplayError> {
    if d.actual.name != STATE_EFFECT {
        return None;
    }
    let expected = d.expected.as_ref()?;
    if expected.name != STATE_EFFECT {
        return None;
    }
    let text = |args: &[RecordedValue]| match args.get(1) {
        Some(RecordedValue::Text(s)) => s.clone(),
        _ => String::new(),
    };
    Some(ReplayError::Digest {
        tick: d.tick,
        expected: text(&expected.args),
        actual: text(&d.actual.args),
    })
}

/// Capture and, when due, record the digest of the boundary at `tick`.
fn boundary<H: TickHost>(
    host_: &mut H,
    recorder: &Recorder,
    tick: u64,
    options: Options,
    summary: &mut Summary,
) -> Result<(H::Snapshot, Duration), ReplayError> {
    recorder.set_tick(tick);
    recorder.set_step(0);
    let started = Instant::now();
    let snapshot = host(tick, host_.capture())?;
    let cost = started.elapsed();
    summary.capture_time += cost;
    if options.digest_every != 0 && tick.is_multiple_of(options.digest_every) {
        let text = digest(&host_.state_bytes(&snapshot));
        let args = vec![
            RecordedValue::Int(i64::try_from(tick).unwrap_or(i64::MAX)),
            RecordedValue::Text(text),
        ];
        recorder
            .record_external(STATE_EFFECT, args, || Ok(RecordedValue::Null))
            .map_err(|e| recorder_error(tick, e))?
            .map_err(|e| ReplayError::Host {
                tick,
                message: format!("state digest effect failed: {e:?}"),
            })?;
        summary.digests += 1;
    }
    Ok((snapshot, cost))
}

fn run_one<H: TickHost>(host_: &mut H, recorder: &Recorder, t: u64) -> Result<(), ReplayError> {
    recorder.set_tick(t);
    recorder.set_step(0);
    let result = host_.run_tick(t, recorder);
    if let Some(error) = recorder.last_error() {
        return Err(recorder_error(t, error));
    }
    host(t, result)
}

/// Run `ticks` through `host`, snapshotting every boundary into `ring`.
///
/// With a recording recorder this records a session. With a replaying
/// recorder (from the start of the recording) it replays one: effects come
/// from the recording and every recorded state digest is checked.
pub fn run<H: TickHost>(
    host_: &mut H,
    recorder: &Recorder,
    ring: &mut SnapshotRing<H::Snapshot>,
    ticks: Range<u64>,
    options: Options,
) -> Result<Summary, ReplayError> {
    let started = Instant::now();
    let mut summary = Summary::default();
    let first = recorder.position();
    for t in ticks.clone() {
        let (snapshot, cost) = boundary(host_, recorder, t, options, &mut summary)?;
        ring.push(t, recorder.position(), snapshot, cost);
        run_one(host_, recorder, t)?;
        mark_forks(recorder, ring);
        summary.ticks += 1;
    }
    let (snapshot, cost) = boundary(host_, recorder, ticks.end, options, &mut summary)?;
    ring.push(ticks.end, recorder.position(), snapshot, cost);
    mark_forks(recorder, ring);
    if !recorder.is_fork()
        && let Some(report) = recorder.window_report()
        && !report.is_match()
    {
        return Err(ReplayError::Effects {
            from_tick: ticks.start,
            to_tick: ticks.end,
            report,
        });
    }
    summary.effects = recorder.position() - first;
    summary.run_time = started.elapsed();
    Ok(summary)
}

/// Mark where `recorder`'s run left its recording, once per fork point.
pub fn mark_forks<S: Pages>(recorder: &Recorder, ring: &mut SnapshotRing<S>) {
    if let Some(d) = recorder.divergence() {
        ring.mark(Marker {
            tick: d.tick,
            step: d.step,
            sequence: d.sequence,
            kind: MarkerKind::Diverged(format!("{:?} at effect {}", d.reason, d.actual.name)),
        });
    }
    if let Some((tick, sequence)) = recorder.state_drift() {
        ring.mark(Marker {
            tick,
            step: 0,
            sequence,
            kind: MarkerKind::Diverged("state differs from the recording".into()),
        });
    }
}

/// Jump to the boundary at `tick` (WP-5.4): restore the latest retained
/// snapshot at or before it and re-run forward with recorded effects.
///
/// Returns a recorder that continues the timeline from `tick`: it replays
/// the rest of `timeline` while the run matches, then records. Any
/// divergence or state digest mismatch on the way is an error, because the
/// code is unchanged and the run must reproduce the recording (I2).
pub fn seek<H: TickHost>(
    host_: &mut H,
    timeline: &Rc<Recording>,
    ring: &SnapshotRing<H::Snapshot>,
    tick: u64,
    options: Options,
) -> Result<Recorder, ReplayError> {
    let entry = ring.at_or_before(tick).ok_or(ReplayError::NoSnapshots)?;
    let (from, effects) = (entry.tick, entry.effects);
    host(from, host_.restore(&entry.snapshot))?;
    let recorder = Recorder::fork_from(timeline.clone(), effects, from)
        .map_err(|e| recorder_error(from, e))?;
    let mut summary = Summary::default();
    for t in from..tick {
        if t != from {
            boundary(host_, &recorder, t, options, &mut summary)?;
        }
        tick_strict(host_, &recorder, t)?;
    }
    if tick != from {
        boundary(host_, &recorder, tick, options, &mut summary)?;
        strict(&recorder)?;
    }
    Ok(recorder)
}

fn strict(recorder: &Recorder) -> Result<(), ReplayError> {
    match recorder.divergence() {
        Some(d) => Err(digest_mismatch(&d).unwrap_or(ReplayError::Diverged(Box::new(d)))),
        None => Ok(()),
    }
}

fn tick_strict<H: TickHost>(host_: &mut H, recorder: &Recorder, t: u64) -> Result<(), ReplayError> {
    run_one(host_, recorder, t)?;
    strict(recorder)
}

/// Outcome of [`fix_and_resume`].
pub struct Resumed {
    /// Continues the forked timeline: pass it to [`run`] for later ticks.
    pub recorder: Recorder,
    /// What the host's change reported, for the timeline marker.
    pub change: String,
    /// Whether the re-executed tick passed. An error is the new fault.
    pub result: Result<(), ReplayError>,
}

/// Fix-and-resume (WP-5.5, R4, D8, I3, I10, I11).
///
/// Restores the snapshot taken at the start of `tick` (the faulting tick),
/// lets `apply` swap in new code at that boundary, and re-executes the tick
/// with the recorded effects of `timeline`. Recorded inputs keep replaying;
/// different state is expected and only marked. An effect the recording
/// lacks runs live and marks the timeline as diverged (I3). The retained
/// future after `tick` is dropped. Because execution restarts at a tick
/// boundary, no frame runs code whose layout changed (I11).
///
/// Refuses without touching the host when no snapshot starts `tick`.
pub fn fix_and_resume<H: TickHost>(
    host_: &mut H,
    timeline: &Rc<Recording>,
    ring: &mut SnapshotRing<H::Snapshot>,
    tick: u64,
    apply: impl FnOnce(&mut H) -> Result<String, String>,
) -> Result<Resumed, ReplayError> {
    let entry = ring.get(tick).ok_or(ReplayError::NoSnapshotAt(tick))?;
    let effects = entry.effects;
    let snapshot = entry.snapshot.clone();
    let recorder = Recorder::fork_from(timeline.clone(), effects, tick)
        .map_err(|e| recorder_error(tick, e))?;
    recorder.soften_state_digests();
    host(tick, host_.restore(&snapshot))?;
    let change = match apply(host_) {
        Ok(change) => change,
        Err(message) => {
            // Leave the host at the restored boundary with the old code.
            host(tick, host_.restore(&snapshot))?;
            return Err(ReplayError::Host { tick, message });
        }
    };
    ring.truncate_after(tick);
    ring.clear_markers_from(tick);
    ring.mark(Marker {
        tick,
        step: 0,
        sequence: effects,
        kind: MarkerKind::Reload(change.clone()),
    });
    let result = run_one(host_, &recorder, tick);
    mark_forks(&recorder, ring);
    Ok(Resumed {
        recorder,
        change,
        result,
    })
}

/// The last boundary tick a recording made by [`run`] reaches.
pub fn recorded_end(recording: &Recording) -> Option<u64> {
    recording
        .records()
        .iter()
        .rev()
        .find(|r| r.kind == EffectKind::External && r.name == STATE_EFFECT)
        .map(|r| r.tick)
}

/// Replay-check mode (WP-5.2): re-run every window between consecutive
/// retained snapshots from the earlier snapshot, with effects from
/// `recording`, and compare the state at the later boundary byte for byte.
///
/// The host is left at the state of the newest snapshot, reproduced.
pub fn verify<H: TickHost>(
    host_: &mut H,
    recording: &Rc<Recording>,
    ring: &SnapshotRing<H::Snapshot>,
    options: Options,
) -> Result<Summary, ReplayError> {
    let started = Instant::now();
    let mut summary = Summary::default();
    let entries: Vec<_> = ring.iter().collect();
    if entries.is_empty() {
        return Err(ReplayError::NoSnapshots);
    }
    for pair in entries.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        host(a.tick, host_.restore(&a.snapshot))?;
        let recorder =
            Recorder::replaying_from(recording.clone(), ReplayPolicy::Strict, a.effects, a.tick)
                .map_err(|e| recorder_error(a.tick, e))?;
        for t in a.tick..b.tick {
            if t != a.tick {
                boundary(host_, &recorder, t, options, &mut summary)?;
            }
            run_one(host_, &recorder, t)?;
            summary.ticks += 1;
        }
        recorder.set_tick(b.tick);
        let replayed = host(b.tick, host_.capture())?;
        let expected = host_.state_bytes(&b.snapshot);
        let actual = host_.state_bytes(&replayed);
        summary.bytes_compared += expected.len() as u64;
        if expected != actual {
            let offset = expected
                .iter()
                .zip(&actual)
                .position(|(x, y)| x != y)
                .unwrap_or(expected.len().min(actual.len()));
            return Err(ReplayError::State(Box::new(StateMismatch {
                tick: b.tick,
                from_tick: a.tick,
                offset,
                expected_len: expected.len(),
                actual_len: actual.len(),
                expected_digest: digest(&expected),
                actual_digest: digest(&actual),
            })));
        }
        if options.digest_every != 0 && b.tick.is_multiple_of(options.digest_every) {
            boundary(host_, &recorder, b.tick, options, &mut summary)?;
        }
        let report = recorder
            .window_report()
            .unwrap_or(ComparisonReport::Matched {
                count: 0,
                final_chain_hash: [0; 32],
            });
        let consumed = recorder.replay_cursor().unwrap_or(0) as u64;
        if !report.is_match() || consumed != b.effects {
            return Err(ReplayError::Effects {
                from_tick: a.tick,
                to_tick: b.tick,
                report: if report.is_match() {
                    ComparisonReport::LengthMismatch {
                        expected: b.effects - a.effects,
                        actual: consumed.saturating_sub(a.effects),
                    }
                } else {
                    report
                },
            });
        }
        summary.effects += b.effects - a.effects;
        summary.windows += 1;
    }
    summary.run_time = started.elapsed();
    Ok(summary)
}

/// A VM host that calls one script function per tick.
///
/// The function takes no arguments, `(tick: int)`, or
/// `(tick: int, clock: int)`. The clock is milliseconds since the host
/// started, read through the recorder, so replays receive the recorded
/// reading. Module globals carry state between ticks.
pub struct ScriptHost {
    vm: Vm,
    entry: FnId,
    params: usize,
    started: Instant,
    output: Vec<(u64, String)>,
}

impl ScriptHost {
    /// Initialize `vm` and select `entry` as the tick function.
    pub fn new(mut vm: Vm, entry: FnId) -> Result<Self, String> {
        let signature = vm.program().entry(entry).ok_or("unknown tick function")?;
        let params = signature.params.len();
        if params > 2 || signature.params.iter().any(|t| *t != Type::Int) {
            return Err(format!(
                "tick function {} takes (), (tick: int) or (tick: int, clock: int)",
                signature.name
            ));
        }
        vm.initialize().map_err(|e| trap(&vm, e))?;
        if let Some(e) = fault(&vm) {
            return Err(e);
        }
        vm.finish_tick().map_err(|e| trap(&vm, e))?;
        Ok(Self {
            vm,
            entry,
            params,
            started: Instant::now(),
            output: vec![],
        })
    }

    pub fn vm(&self) -> &Vm {
        &self.vm
    }

    /// Script log lines with the tick that printed them.
    pub fn take_output(&mut self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.output)
    }
}

fn fault(vm: &Vm) -> Option<String> {
    let f = vm.fault()?;
    let path = vm
        .program()
        .mir()
        .files
        .get(Source(f.site.file as u32))
        .map_or("<unknown>", |file| file.path.as_str());
    Some(format!(
        "{path}:{}:{}..{} {} {:?}",
        f.line,
        f.site.span.start,
        f.site.span.end,
        f.reason.code(),
        f.reason
    ))
}

fn trap(vm: &Vm, e: Trap) -> String {
    fault(vm).unwrap_or_else(|| e.to_string())
}

impl TickHost for ScriptHost {
    type Snapshot = Checkpoint;
    fn capture(&mut self) -> Result<Checkpoint, String> {
        self.vm.checkpoint().map_err(|e| e.to_string())
    }
    fn restore(&mut self, snapshot: &Checkpoint) -> Result<(), String> {
        self.vm.restore(snapshot).map_err(|e| e.to_string())
    }
    fn state_bytes(&self, snapshot: &Checkpoint) -> Vec<u8> {
        snapshot.to_state_bytes()
    }
    fn run_tick(&mut self, tick: u64, recorder: &Recorder) -> Result<(), String> {
        let number = i64::try_from(tick).map_err(|_| "tick out of range")?;
        let mut args = vec![];
        if self.params >= 1 {
            args.push(Value::Int(number));
        }
        if self.params == 2 {
            let started = self.started;
            let clock = recorder
                .record_clock("host.clock", || {
                    i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX)
                })
                .map_err(|e| e.to_string())?;
            args.push(Value::Int(clock));
        }
        let result = self.vm.call(self.entry, &args);
        let logs = self.vm.take_logs();
        self.output
            .extend(logs.into_iter().map(|line| (tick, line)));
        if let Some(e) = fault(&self.vm) {
            self.vm.abandon();
            return Err(e);
        }
        result.map_err(|e| trap(&self.vm, e))?;
        self.vm.finish_tick().map_err(|e| trap(&self.vm, e))
    }
}
