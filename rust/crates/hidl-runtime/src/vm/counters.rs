//! Execution heatmaps (F7) and per-line allocation counts (WP-2.7).
//!
//! Off by default and compiled out of the dispatch loop until enabled: the
//! VM runs a separate monomorphized loop while counting. Counts are flat
//! `u32` arrays per function indexed by instruction pointer, so a counted
//! step costs one increment; source lines are derived only when queried,
//! through the bytecode's debug sites. Counts are host telemetry: they are
//! not part of checkpoints, snapshot bytes or replay comparison.
//!
//! Compiled code made for counting only counts the blocks it enters. All
//! instructions of a block run as often as the block, unless compiled code
//! leaves in the middle of one, which [`Vm::leave_block`] sorts out. What an
//! instruction allocates is known for those compiled code does itself. It need
//! not make an object the interpreter would, and may make one the interpreter
//! would not, so what is really made there says nothing about the line.
use super::*;
use std::cell::{Cell as Count, OnceCell};
use std::rc::Rc;

pub(super) struct Counters {
    pub(super) program: Arc<Program>,
    pub(super) hits: Vec<Box<[u32]>>,
    pub(super) allocations: Vec<Box<[u32]>>,
    /// Instruction that ran last, and the heap allocation count before it.
    pub(super) last: Option<(u32, u32)>,
    pub(super) baseline: u64,
    /// How often compiled code entered each block, see [`block_offsets`].
    blocks: Rc<[Count<u64>]>,
    /// The first block of each function, and how many there are.
    offsets: Vec<u32>,
    /// Instruction pointer of the first instruction of each block.
    starts: Vec<u32>,
    /// Instruction pointer of each instruction, by function and its number.
    places: Vec<Box<[u32]>>,
    /// The instructions compiled code does itself where the interpreter
    /// allocates something, by function and instruction pointer.
    pub(super) makes: Vec<(FnId, u32)>,
    lines: OnceCell<Lines>,
}

/// The number of the first block of each function when the blocks of all
/// functions are numbered in order, and the number of blocks behind them.
#[doc(hidden)]
pub fn block_offsets(program: &Program) -> Vec<u32> {
    let mut at = 0;
    let functions = program.mir().functions.values().map(|f| {
        let start = at;
        at += f.blocks.len() as u32;
        start
    });
    let mut offsets: Vec<u32> = functions.collect();
    offsets.push(at);
    offsets
}

/// Which line each instruction is on.
struct Lines {
    /// File and line, in order.
    all: Vec<(usize, u32)>,
    /// By function and instruction pointer, the place in `all`.
    of: Vec<Box<[u32]>>,
}
/// No line, for an instruction the compiler came up with.
const NOWHERE: u32 = u32::MAX;
impl Lines {
    fn new(program: &Program) -> Self {
        let starts: Vec<Vec<usize>> = program
            .mir()
            .files
            .values()
            .map(|f| {
                std::iter::once(0)
                    .chain(f.text.match_indices('\n').map(|(i, _)| i + 1))
                    .collect()
            })
            .collect();
        let line = |site: &Site| {
            let starts = starts.get(site.file)?;
            let line = starts.partition_point(|&s| s <= site.span.start) as u32;
            Some((site.file, line))
        };
        let sites = || program.bytecode().iter().map(|e| e.debug_info.iter());
        let all: std::collections::BTreeSet<_> = sites().flatten().filter_map(line).collect();
        let all: Vec<_> = all.into_iter().collect();
        let place = |site| line(site).and_then(|l| all.binary_search(&l).ok());
        let of = sites().map(|row| {
            row.map(|s| place(s).map_or(NOWHERE, |i| i as u32))
                .collect()
        });
        Self {
            of: of.collect(),
            all,
        }
    }
}

impl Counters {
    fn new(program: Arc<Program>) -> Self {
        let zeros = |p: &Program| -> Vec<Box<[u32]>> {
            p.bytecode()
                .iter()
                .map(|e| vec![0; e.code.len()].into_boxed_slice())
                .collect()
        };
        let offsets = block_offsets(&program);
        let mut starts = Vec::with_capacity(offsets.last().map_or(0, |&n| n as usize));
        let mut places = Vec::new();
        for f in program.mir().functions.values() {
            let mut pc = 0;
            let mut of = vec![0; f.insts.len()].into_boxed_slice();
            for block in f.blocks.values() {
                starts.push(pc);
                for (&i, at) in block.insts.iter().zip(pc..) {
                    of[i.0 as usize] = at;
                }
                pc += block.insts.len() as u32 + 1;
            }
            places.push(of);
        }
        Self {
            hits: zeros(&program),
            allocations: zeros(&program),
            blocks: starts.iter().map(|_| Count::new(0)).collect(),
            offsets,
            starts,
            places,
            makes: Vec::new(),
            lines: OnceCell::new(),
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

    /// The blocks of a function: how often each was entered, and its
    /// instructions.
    fn blocks_of(&self, f: FnId) -> impl Iterator<Item = (u64, std::ops::Range<usize>)> {
        let f = f.0 as usize;
        let blocks = self.offsets[f] as usize..self.offsets[f + 1] as usize;
        let end = self.hits[f].len();
        let starts = &self.starts[blocks.clone()];
        self.blocks[blocks]
            .iter()
            .enumerate()
            .map(move |(i, count)| {
                let to = starts.get(i + 1).map_or(end, |&s| s as usize);
                (count.get(), starts[i] as usize..to)
            })
    }
    /// The instructions of `f` in `makes`.
    fn made_in(&self, f: FnId) -> &[(FnId, u32)] {
        let from = self.makes.partition_point(|m| m.0 < f);
        let to = self.makes.partition_point(|m| m.0 <= f);
        &self.makes[from..to]
    }
    /// Executions and allocations of each instruction of `f`.
    fn totals(&self, f: FnId) -> (Vec<u64>, Vec<u64>) {
        let row = |rows: &[Box<[u32]>]| -> Vec<u64> {
            rows[f.0 as usize].iter().map(|&n| u64::from(n)).collect()
        };
        let mut hits = row(&self.hits);
        let mut allocations = row(&self.allocations);
        let mut makes = self.made_in(f).iter().peekable();
        for (count, at) in self.blocks_of(f) {
            while let Some((_, pc)) = makes.next_if(|m| (m.1 as usize) < at.end) {
                allocations[*pc as usize] += count;
            }
            if count != 0 {
                hits[at].iter_mut().for_each(|n| *n += count);
            }
        }
        (hits, allocations)
    }

    /// Compiled code entered the block with instruction `pc` of `f`, and of its
    /// instructions only those before `end` ran.
    fn leave(&mut self, f: FnId, pc: u32, end: u32) {
        let row = f.0 as usize;
        let blocks = self.offsets[row] as usize..self.offsets[row + 1] as usize;
        let block = blocks.start + self.starts[blocks].partition_point(|&s| s <= pc) - 1;
        let count = &self.blocks[block];
        count.set(count.get().saturating_sub(1));
        let from = self.starts[block];
        for n in &mut self.hits[row][from as usize..end as usize] {
            *n = n.saturating_add(1);
        }
        let makes = self.makes.partition_point(|m| *m < (f, from))
            ..self.makes.partition_point(|m| *m < (f, end));
        for &(_, pc) in &self.makes[makes] {
            let n = &mut self.allocations[row][pc as usize];
            *n = n.saturating_add(1);
        }
    }
    /// Take away what a block that compiled code entered at `pc` counts too much.
    fn join(&mut self, f: FnId, pc: u32) {
        let row = f.0 as usize;
        let blocks = self.offsets[row] as usize..self.offsets[row + 1] as usize;
        let starts = &self.starts[blocks];
        let from = starts[starts.partition_point(|&s| s <= pc) - 1];
        for n in &mut self.hits[row][from as usize..pc as usize] {
            *n = n.saturating_sub(1);
        }
        let makes = self.makes.partition_point(|m| *m < (f, from))
            ..self.makes.partition_point(|m| *m < (f, pc));
        for &(_, pc) in &self.makes[makes] {
            let n = &mut self.allocations[row][pc as usize];
            *n = n.saturating_sub(1);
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

/// Execution and allocation totals of one function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionCount {
    pub function: FnId,
    pub calls: u64,
    /// Every instruction of its own, without those of what it calls.
    pub steps: u64,
    pub allocations: u64,
}

/// The counts of a machine that doesn't count for a while.
pub struct HeldCounts(Option<Box<Counters>>);

impl Vm {
    /// Stop counting for now, for what is run once more and has been counted
    /// already. [`Self::go_on_counting`] takes the counts back.
    pub fn hold_counters(&mut self) -> HeldCounts {
        let held = HeldCounts(self.counters.take());
        if held.0.is_some() {
            self.choose_native();
        }
        held
    }
    /// Go on from `held`, or stop counting if nothing was counted then. Counts
    /// of a program that is no longer the one that runs begin anew.
    pub fn go_on_counting(&mut self, held: HeldCounts) {
        let counted = held.0.is_some();
        if counted || self.counters.is_some() {
            self.counters = held.0;
            self.choose_native();
        }
        if counted {
            self.enable_counters();
        }
    }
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
            self.choose_native();
        }
    }
    /// Stop counting and free the counters.
    pub fn disable_counters(&mut self) {
        self.counters = None;
        self.choose_native();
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
            c.blocks.iter().for_each(|n| n.set(0));
            c.last = None;
        }
    }
    /// Executions of each instruction of `function`, indexed like
    /// `Program::debug_info(function)`.
    pub fn pc_hits(&self, function: FnId) -> Option<Vec<u32>> {
        Some(self.pc_totals(function)?.0)
    }
    /// Heap allocations made by each instruction of `function`.
    pub fn pc_allocations(&self, function: FnId) -> Option<Vec<u32>> {
        Some(self.pc_totals(function)?.1)
    }
    fn pc_totals(&self, function: FnId) -> Option<(Vec<u32>, Vec<u32>)> {
        let c = self.counters.as_ref()?;
        c.hits.get(function.0 as usize)?;
        let (hits, allocations) = c.totals(function);
        let short = |row: Vec<u64>| {
            let short = row
                .into_iter()
                .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
            short.collect()
        };
        Some((short(hits), short(allocations)))
    }
    /// Per-line totals for every line that ran or allocated, in file and
    /// line order. Empty when counting is off.
    pub fn line_execution_counts(&self) -> Vec<LineCount> {
        let Some(c) = &self.counters else {
            return vec![];
        };
        let lines = c.lines.get_or_init(|| Lines::new(&c.program));
        let mut totals = vec![(0u64, 0u64, 0u64); lines.all.len()];
        for (index, of) in lines.of.iter().enumerate() {
            let (hits, allocations) = c.totals(FnId(index as u32));
            for ((&line, h), a) in of.iter().zip(hits).zip(allocations) {
                if let Some(row) = totals.get_mut(line as usize) {
                    row.0 = row.0.max(h);
                    row.1 += h;
                    row.2 += a;
                }
            }
        }
        let files: Vec<_> = c.program.mir().files.values().collect();
        let ran = lines
            .all
            .iter()
            .zip(totals)
            .filter(|(_, n)| n.1 != 0 || n.2 != 0);
        ran.map(
            |(&(file, line), (executions, steps, allocations))| LineCount {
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
    /// Totals for every function that ran, in the order of their numbers. Empty when counting is off.
    pub fn function_execution_counts(&self) -> Vec<FunctionCount> {
        let Some(c) = &self.counters else {
            return vec![];
        };
        let all = (0..c.hits.len() as u32).map(|index| {
            let function = FnId(index);
            let (hits, allocations) = c.totals(function);
            // Nothing comes back to the first instruction, a loop has a block of its own.
            let calls = hits.first().copied().unwrap_or(0);
            FunctionCount { function, calls, steps: hits.iter().sum(), allocations: allocations.iter().sum() }
        });
        all.filter(|n| n.steps != 0 || n.allocations != 0).collect()
    }
    /// Snapshot raw per-function, per-PC execution counts (for merging worker telemetry).
    pub(crate) fn snapshot_pc_hits(&self) -> Option<Vec<Vec<u32>>> {
        let functions = 0..self.counters.as_ref()?.hits.len();
        functions.map(|f| self.pc_hits(FnId(f as u32))).collect()
    }

    /// The counts of the blocks of the program, while something counts. They
    /// live as long as this does.
    #[doc(hidden)]
    pub fn block_counts(&self) -> Option<Rc<[Count<u64>]>> {
        Some(self.counters.as_ref()?.blocks.clone())
    }
    /// Compiled code that counts blocks leaves a frame in the middle of one, at
    /// `pc`. Say so before [`Self::leave_frame`]. The interpreter counts what it
    /// runs from there on.
    #[doc(hidden)]
    pub fn leave_block(&mut self, function: FnId, pc: u32) {
        // It runs the instruction of the innermost frame again, unless a part
        // of that happened. The other frames are at a call that goes on.
        let done = self.leaving();
        if let Some(c) = &mut self.counters {
            c.leave(function, pc, pc + u32::from(done));
        }
    }
    /// Compiled code went on at `pc`, and counted the whole block for that. The
    /// interpreter had counted what is in front.
    pub(super) fn join_block(&mut self, function: FnId, pc: u32) {
        if let Some(c) = &mut self.counters {
            c.join(function, pc);
        }
    }
    /// Compiled code has the interpreter do an instruction. Allocations from
    /// here to [`Self::charged`] are those of that instruction.
    #[doc(hidden)]
    #[inline]
    pub fn charge(&mut self, function: FnId, inst: hidl_compiler::mir::Inst) {
        if self.counters.is_some() {
            self.charge_to(function, inst);
        }
    }
    #[cold]
    fn charge_to(&mut self, function: FnId, inst: hidl_compiler::mir::Inst) {
        let Some(c) = &self.counters else {
            return;
        };
        let pc = c.places[function.0 as usize][inst.0 as usize];
        self.charge_place(function, pc);
    }
    /// [`Self::charge`] with the place of the instruction.
    pub(super) fn charge_place(&mut self, function: FnId, pc: u32) {
        let allocations = self.heap.allocations();
        let Some(c) = &mut self.counters else {
            return;
        };
        c.last = Some((function.0, pc));
        c.baseline = allocations;
    }
    #[doc(hidden)]
    #[inline]
    pub fn charged(&mut self) {
        let allocations = self.heap.allocations();
        if let Some(c) = &mut self.counters {
            c.settle(allocations);
            c.last = None;
        }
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
