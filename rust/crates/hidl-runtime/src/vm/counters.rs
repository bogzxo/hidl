//! Execution heatmaps (F7) and per-line allocation counts (WP-2.7).
//!
//! Off by default and compiled out of the dispatch loop until enabled: the
//! VM runs a separate monomorphized loop while counting. Counts are flat
//! `u32` arrays per function indexed by instruction pointer, so a counted
//! step costs one increment; source lines are derived only when queried,
//! through the bytecode's debug sites. Counts are host telemetry: they are
//! not part of checkpoints, snapshot bytes or replay comparison.
use super::*;
use std::collections::BTreeMap;

pub(super) struct Counters {
    pub(super) program: Arc<Program>,
    pub(super) hits: Vec<Box<[u32]>>,
    pub(super) allocations: Vec<Box<[u32]>>,
    /// Instruction that ran last, and the heap allocation count before it.
    pub(super) last: Option<(u32, u32)>,
    pub(super) baseline: u64,
}

impl Counters {
    fn new(program: Arc<Program>) -> Self {
        let zeros = |p: &Program| -> Vec<Box<[u32]>> {
            p.bytecode()
                .iter()
                .map(|e| vec![0; e.code.len()].into_boxed_slice())
                .collect()
        };
        Self {
            hits: zeros(&program),
            allocations: zeros(&program),
            program,
            last: None,
            baseline: 0,
        }
    }

    /// Charge allocations made since the last instruction began to it.
    #[inline]
    pub(super) fn settle(&mut self, allocations: u64) {
        let delta = allocations.saturating_sub(self.baseline);
        if delta != 0
            && let Some((f, pc)) = self.last
            && let Some(slot) = self
                .allocations
                .get_mut(f as usize)
                .and_then(|row| row.get_mut(pc as usize))
        {
            *slot = slot.saturating_add(u32::try_from(delta).unwrap_or(u32::MAX));
        }
        self.baseline = allocations;
    }

    #[inline]
    pub(super) fn step(&mut self, f: FnId, pc: u32, allocations: u64) {
        self.settle(allocations);
        self.last = Some((f.0, pc));
        if let Some(slot) = self
            .hits
            .get_mut(f.0 as usize)
            .and_then(|row| row.get_mut(pc as usize))
        {
            *slot = slot.saturating_add(1);
        }
    }
}

/// Execution and allocation totals of one source line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineCount {
    /// Index into `Program::mir().files`.
    pub file: usize,
    pub path: String,
    /// 1-based.
    pub line: u32,
    /// How many times the line ran: the most-executed instruction on it.
    pub executions: u64,
    /// Every instruction executed on the line (the VM's step cost).
    pub steps: u64,
    /// Heap objects, lists, maps, cells, closures and coroutines created.
    pub allocations: u64,
}

impl Vm {
    /// Start counting executions and allocations per instruction for the
    /// current program. Counting again resets nothing; see [`Self::reset_counters`].
    pub fn enable_counters(&mut self) {
        let program = self.current.as_ref().unwrap_or(&self.program).clone();
        if self
            .counters
            .as_ref()
            .is_none_or(|c| !Arc::ptr_eq(&c.program, &program))
        {
            self.counters = Some(Box::new(Counters::new(program)));
        }
    }
    /// Stop counting and free the counters.
    pub fn disable_counters(&mut self) {
        self.counters = None;
    }
    pub fn counters_enabled(&self) -> bool {
        self.counters.is_some()
    }
    /// Zero every count, keeping counting enabled.
    pub fn reset_counters(&mut self) {
        if let Some(c) = &mut self.counters {
            for row in c.hits.iter_mut().chain(c.allocations.iter_mut()) {
                row.fill(0);
            }
            c.last = None;
        }
    }
    /// Executions of each instruction of `function`, indexed like
    /// `Program::debug_info(function)`.
    pub fn pc_hits(&self, function: FnId) -> Option<&[u32]> {
        self.counters
            .as_ref()?
            .hits
            .get(function.0 as usize)
            .map(|row| &row[..])
    }
    /// Heap allocations made by each instruction of `function`.
    pub fn pc_allocations(&self, function: FnId) -> Option<&[u32]> {
        self.counters
            .as_ref()?
            .allocations
            .get(function.0 as usize)
            .map(|row| &row[..])
    }
    /// Per-line totals for every line that ran or allocated, in file and
    /// line order. Empty when counting is off.
    pub fn line_execution_counts(&self) -> Vec<LineCount> {
        let Some(c) = &self.counters else {
            return vec![];
        };
        let program = &c.program;
        let files: Vec<_> = program.mir().files.values().collect();
        let starts: Vec<Vec<usize>> = files
            .iter()
            .map(|f| {
                std::iter::once(0)
                    .chain(f.text.match_indices('\n').map(|(i, _)| i + 1))
                    .collect()
            })
            .collect();
        let mut lines = BTreeMap::<(usize, u32), (u64, u64, u64)>::new();
        for (index, entry) in program.bytecode().iter().enumerate() {
            let hits = &c.hits[index];
            let allocations = &c.allocations[index];
            for (pc, site) in entry.debug_info.iter().enumerate() {
                let (h, a) = (hits[pc], allocations[pc]);
                if h == 0 && a == 0 {
                    continue;
                }
                let Some(starts) = starts.get(site.file) else {
                    continue;
                };
                let line = starts.partition_point(|&s| s <= site.span.start) as u32;
                let row = lines.entry((site.file, line)).or_default();
                row.0 = row.0.max(u64::from(h));
                row.1 += u64::from(h);
                row.2 += u64::from(a);
            }
        }
        lines
            .into_iter()
            .map(
                |((file, line), (executions, steps, allocations))| LineCount {
                    file,
                    path: files[file].path.clone(),
                    line,
                    executions,
                    steps,
                    allocations,
                },
            )
            .collect()
    }
    /// Snapshot raw per-function, per-PC execution counts (for merging worker telemetry).
    pub(crate) fn snapshot_pc_hits(&self) -> Option<Vec<Vec<u32>>> {
        let c = self.counters.as_ref()?;
        Some(c.hits.iter().map(|row| row.to_vec()).collect())
    }
    /// Per-line allocation totals (WP-2.7 heap inspector), `(file, line, count)`.
    pub fn allocation_counts(&self) -> Vec<(usize, u32, u64)> {
        self.line_execution_counts()
            .into_iter()
            .filter(|l| l.allocations != 0)
            .map(|l| (l.file, l.line, l.allocations))
            .collect()
    }
}
