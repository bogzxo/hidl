//! Bounded ring of tick-boundary snapshots (WP-5.3).
//!
//! The ring keeps owned snapshots under a tiered retention policy, for
//! example every tick for the last 10 seconds and every 10th tick for the
//! last minute. Heap snapshots share unchanged slab pages copy-on-write
//! with each other and with the live heap, so the ring reports memory per
//! distinct page instead of per snapshot.
use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    time::Duration,
};

/// Memory a snapshot keeps alive: shared pages plus privately copied state.
pub trait Pages {
    /// Visit each shared page with its identity and shallow size in bytes.
    fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize));
    /// Shallow bytes this snapshot copied rather than shared.
    fn private_bytes(&self) -> usize;
}

impl Pages for hidl_runtime::vm::Checkpoint {
    fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        hidl_runtime::vm::Checkpoint::visit_pages(self, visit)
    }
    fn private_bytes(&self) -> usize {
        hidl_runtime::vm::Checkpoint::private_bytes(self)
    }
}

impl Pages for crate::dap::PumpCheckpoint {
    fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        self.vm().visit_pages(visit)
    }
    fn private_bytes(&self) -> usize {
        self.vm().private_bytes()
    }
}

/// Keep a snapshot when its age is at most `span` ticks and its tick is a
/// multiple of `every`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tier {
    pub every: u64,
    pub span: u64,
}

/// Which snapshots a [`SnapshotRing`] keeps. The newest snapshot is always
/// kept. `max_entries` and `max_bytes` evict the oldest snapshots first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retention {
    pub tiers: Vec<Tier>,
    pub max_entries: usize,
    pub max_bytes: Option<usize>,
}

impl Retention {
    /// Every tick for 10 seconds and every 10th tick for one minute.
    pub fn for_rate(ticks_per_second: u64) -> Self {
        let rate = ticks_per_second.max(1);
        Self {
            tiers: vec![
                Tier {
                    every: 1,
                    span: rate.saturating_mul(10),
                },
                Tier {
                    every: 10,
                    span: rate.saturating_mul(60),
                },
            ],
            max_entries: 4096,
            max_bytes: None,
        }
    }

    /// Reject tiers that would keep nothing or divide by zero.
    pub fn validate(&self) -> Result<(), RingError> {
        if self.tiers.is_empty() {
            return Err(RingError::Policy("at least one retention tier is required"));
        }
        if self.tiers.iter().any(|t| t.every == 0) {
            return Err(RingError::Policy("a tier must keep every 1 or more ticks"));
        }
        if self.max_entries == 0 {
            return Err(RingError::Policy("max_entries must be at least 1"));
        }
        Ok(())
    }

    /// Whether a snapshot at `tick` survives when the newest is at `newest`.
    pub fn keeps(&self, tick: u64, newest: u64) -> bool {
        if tick >= newest {
            return true;
        }
        let age = newest - tick;
        self.tiers
            .iter()
            .any(|t| age <= t.span && tick.is_multiple_of(t.every))
    }
}

impl Default for Retention {
    fn default() -> Self {
        Self::for_rate(60)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingError {
    Policy(&'static str),
}

impl fmt::Display for RingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Policy(why) => write!(f, "invalid retention policy: {why}"),
        }
    }
}

impl std::error::Error for RingError {}

/// One retained tick-boundary snapshot.
#[derive(Clone)]
pub struct Entry<S> {
    /// The tick that starts at this boundary.
    pub tick: u64,
    /// Effect sequence number of the first effect recorded after this
    /// boundary, so a replay can start here (WP-5.2).
    pub effects: u64,
    pub snapshot: S,
}

/// Why the timeline forked at a marked position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkerKind {
    /// Re-execution asked for an effect the recording does not hold, or a
    /// different one, and ran live from there (I3).
    Diverged(String),
    /// New code was swapped in at this tick boundary (fix-and-resume).
    Reload(String),
}

/// A position on the timeline where history forked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub tick: u64,
    pub step: u64,
    /// Effect sequence number at the fork.
    pub sequence: u64,
    pub kind: MarkerKind,
}

/// Retained memory, counting each distinct shared page once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Footprint {
    pub entries: usize,
    /// Page references across all entries.
    pub pages: usize,
    /// Distinct pages kept alive by the ring.
    pub unique_pages: usize,
    /// Distinct pages referenced by more than one entry.
    pub shared_pages: usize,
    /// Bytes if every snapshot copied every page.
    pub copied_bytes: usize,
    /// Bytes actually retained: distinct pages plus private state.
    pub retained_bytes: usize,
    pub private_bytes: usize,
}

/// Counters that survive eviction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingStats {
    pub captures: u64,
    pub evicted: u64,
    /// Pushes that replaced a recorded future after a rewind.
    pub forks: u64,
    /// Boundaries where the host could not capture a snapshot.
    pub gaps: u64,
    pub capture_time: Duration,
    pub last_capture: Duration,
}

/// Bounded, tick-ordered snapshot store.
pub struct SnapshotRing<S> {
    retention: Retention,
    entries: BTreeMap<u64, Entry<S>>,
    markers: Vec<Marker>,
    stats: RingStats,
}

impl<S: Pages> SnapshotRing<S> {
    pub fn new(retention: Retention) -> Result<Self, RingError> {
        retention.validate()?;
        Ok(Self {
            retention,
            entries: BTreeMap::new(),
            markers: Vec::new(),
            stats: RingStats::default(),
        })
    }

    pub fn retention(&self) -> &Retention {
        &self.retention
    }

    pub fn stats(&self) -> RingStats {
        self.stats
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Store the snapshot taken at the start of `tick`. A tick at or before
    /// the newest entry starts a new timeline: entries from that tick on are
    /// dropped first.
    pub fn push(&mut self, tick: u64, effects: u64, snapshot: S, cost: Duration) {
        if self.entries.range(tick..).next().is_some() {
            let dropped = self.entries.split_off(&tick);
            self.stats.evicted += dropped.len() as u64;
            self.stats.forks += 1;
            self.markers.retain(|m| m.tick <= tick);
        }
        self.entries.insert(
            tick,
            Entry {
                tick,
                effects,
                snapshot,
            },
        );
        self.stats.captures += 1;
        self.stats.capture_time += cost;
        self.stats.last_capture = cost;
        self.prune();
    }

    /// Count a boundary the host could not snapshot.
    pub fn note_gap(&mut self) {
        self.stats.gaps += 1;
    }

    fn prune(&mut self) {
        let Some(newest) = self.newest_tick() else {
            return;
        };
        let before = self.entries.len();
        let retention = &self.retention;
        self.entries
            .retain(|&tick, _| retention.keeps(tick, newest));
        while self.entries.len() > self.retention.max_entries.max(1) {
            self.entries.pop_first();
        }
        if let Some(limit) = self.retention.max_bytes {
            while self.entries.len() > 1 && self.footprint().retained_bytes > limit {
                self.entries.pop_first();
            }
        }
        self.stats.evicted += (before - self.entries.len()) as u64;
        if let Some(oldest) = self.oldest_tick() {
            self.markers.retain(|m| m.tick >= oldest);
        }
    }

    /// Drop every entry and marker after `tick`.
    pub fn truncate_after(&mut self, tick: u64) {
        if let Some(next) = tick.checked_add(1) {
            let dropped = self.entries.split_off(&next);
            self.stats.evicted += dropped.len() as u64;
        }
        self.markers.retain(|m| m.tick <= tick);
    }

    /// Record where the timeline forked. Markers older than the oldest
    /// retained entry are dropped with it.
    pub fn mark(&mut self, marker: Marker) {
        if !self.markers.contains(&marker) {
            self.markers.push(marker);
            self.markers.sort_by_key(|m| (m.tick, m.step, m.sequence));
        }
    }

    /// Drop markers at or after `tick`, for a timeline about to be re-run.
    pub fn clear_markers_from(&mut self, tick: u64) {
        self.markers.retain(|m| m.tick < tick);
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    pub fn get(&self, tick: u64) -> Option<&Entry<S>> {
        self.entries.get(&tick)
    }

    /// The latest retained boundary at or before `tick`.
    pub fn at_or_before(&self, tick: u64) -> Option<&Entry<S>> {
        self.entries.range(..=tick).next_back().map(|(_, e)| e)
    }

    /// The earliest retained boundary after `tick`.
    pub fn after(&self, tick: u64) -> Option<&Entry<S>> {
        let next = tick.checked_add(1)?;
        self.entries.range(next..).next().map(|(_, e)| e)
    }

    pub fn oldest(&self) -> Option<&Entry<S>> {
        self.entries.values().next()
    }

    pub fn newest(&self) -> Option<&Entry<S>> {
        self.entries.values().next_back()
    }

    pub fn oldest_tick(&self) -> Option<u64> {
        self.entries.keys().next().copied()
    }

    pub fn newest_tick(&self) -> Option<u64> {
        self.entries.keys().next_back().copied()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Entry<S>> + ExactSizeIterator {
        self.entries.values()
    }

    /// Count distinct pages once across all retained snapshots.
    pub fn footprint(&self) -> Footprint {
        let mut seen: HashMap<usize, (usize, u32)> = HashMap::new();
        let mut out = Footprint {
            entries: self.entries.len(),
            ..Footprint::default()
        };
        for entry in self.entries.values() {
            out.private_bytes += entry.snapshot.private_bytes();
            entry.snapshot.visit_pages(&mut |id, bytes| {
                out.pages += 1;
                out.copied_bytes += bytes;
                seen.entry(id).or_insert((bytes, 0)).1 += 1;
            });
        }
        out.unique_pages = seen.len();
        out.shared_pages = seen.values().filter(|(_, refs)| *refs > 1).count();
        out.copied_bytes += out.private_bytes;
        out.retained_bytes =
            seen.values().map(|(bytes, _)| bytes).sum::<usize>() + out.private_bytes;
        out
    }
}
