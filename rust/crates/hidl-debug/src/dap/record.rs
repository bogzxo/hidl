//! What the current entry did, step by step: the line at every boundary, what
//! was allocated and which function ran.
//!
//! Compiled code does none of this. The entry runs again on another machine,
//! from the state it started in, when somebody asks (`hidl/timeline`,
//! `hidl/heatmap`, `hidl/functionCosts`). That is as exact, because a run always
//! repeats. Where it cannot run again, the session follows every instruction
//! from the start.
use super::*;

/// The answer to a request that waited behind others until it was pointless.
/// DAP says this to a client that cancelled one.
pub(super) const OVERTAKEN: &str = "cancelled";

#[derive(Default)]
pub(super) struct Record {
    /// Position at each boundary of the entry: `trace[step - 1]`.
    pub(super) trace: Vec<u32>,
    /// Heap allocations made between boundary `step - 1` and `step`, for
    /// the steps that allocated.
    pub(super) allocs: BTreeMap<u64, u64>,
    /// Heap allocation counter at the previous boundary.
    alloc_mark: u64,
    /// The function that runs after boundary `step`: `next[step - 1]`.
    pub(super) next: Vec<Option<u32>>,
    /// Functions whose frame appeared at a boundary.
    pub(super) calls: BTreeMap<u64, Vec<u32>>,
}

impl Record {
    pub(super) fn new(vm: &Vm) -> Self {
        Self {
            alloc_mark: vm.heap().allocations(),
            ..Self::default()
        }
    }
    pub(super) fn trace(&mut self, step: u64, packed: u32) {
        let Some(i) = (step as usize).checked_sub(1) else {
            return;
        };
        if i < self.trace.len() {
            self.trace[i] = packed;
        } else if i == self.trace.len() && i < TRACE_LIMIT {
            self.trace.push(packed);
        }
    }
    pub(super) fn allocated(&mut self, step: u64, vm: &Vm) {
        let allocations = vm.heap().allocations();
        let made = allocations.saturating_sub(self.alloc_mark);
        self.alloc_mark = allocations;
        if made > 0 {
            self.allocs.insert(step, made);
        }
    }
    /// Record the frames at boundary `step`. `depth` is the frame count at
    /// the previous boundary.
    pub(super) fn boundary(&mut self, step: u64, vm: &Vm, depth: usize) {
        self.allocated(step, vm);
        let Some(index) = (step as usize).checked_sub(1).filter(|&i| i < TRACE_LIMIT) else {
            return;
        };
        // The entry's own frame is counted through `entry`.
        let known = if step == 1 { 1 } else { depth };
        let frames = vm.frames();
        if self.next.len() <= index {
            self.next.resize(index + 1, None);
        }
        self.next[index] = frames.last().map(|f| f.function.0);
        match frames.get(known..) {
            None | Some([]) => self.calls.remove(&step),
            Some(pushed) => {
                let pushed = pushed.iter().map(|f| f.function.0).collect();
                self.calls.insert(step, pushed)
            }
        };
    }
    /// The function whose instruction ran to reach boundary `step`, in an entry
    /// that called `entry`.
    pub(super) fn ran(&self, entry: Option<u32>, step: u64) -> Option<u32> {
        match step {
            0 => None,
            1 => entry,
            _ => self.next.get(step as usize - 2).copied().flatten(),
        }
    }
}

impl Adapter {
    /// Whether the session follows every instruction itself, because it could
    /// not run them again.
    pub(super) fn follows(&self) -> bool {
        self.stops.record.is_some()
    }
    /// Follow every instruction from here on, and catch up with what ran.
    pub(super) fn follow(&mut self) {
        if self.guest {
            return;
        }
        // What it prints from here on is new.
        let stops = &mut self.stops;
        stops.printed = stops.printed.min(self.step);
        stops.print = stops.print.min(self.step);
        if !self.follows() {
            self.catch_up();
            let record = self.scratch.take().and_then(|mut s| s.stops.record.take());
            let mut record = record.unwrap_or_else(|| Record::new(self.vm()));
            record.alloc_mark = self.vm().heap().allocations();
            self.stops.record = Some(record);
        }
    }
    /// What the entry did up to the furthest boundary it reached.
    pub(super) fn record(&self) -> &Record {
        static NOTHING: Record = Record {
            trace: Vec::new(),
            allocs: BTreeMap::new(),
            alloc_mark: 0,
            next: Vec::new(),
            calls: BTreeMap::new(),
        };
        let own = self.stops.record.as_ref();
        let own = own.or_else(|| self.scratch.as_ref()?.stops.record.as_ref());
        own.unwrap_or(&NOTHING)
    }
    /// Run the entry again on a machine of its own, up to where the session got.
    pub(super) fn catch_up(&mut self) {
        self.catch_up_until(Arc::default());
    }
    /// The same for a request that lets others go first. It is asked again
    /// after those, and goes on from where it was.
    pub(super) fn catch_up_or_yield(&mut self) -> Result<()> {
        let attention = match self.yields {
            true => self.attention.clone(),
            false => Arc::default(),
        };
        match self.catch_up_until(attention) {
            true => Ok(()),
            false => Err(OVERTAKEN.into()),
        }
    }
    /// Returns false if `attention` stopped it on the way.
    fn catch_up_until(&mut self, attention: Arc<AtomicBool>) -> bool {
        // The end has no position, but what the last instruction allocated.
        let furthest = self.furthest.max(self.end_step.unwrap_or(0));
        // Nothing is kept beyond that.
        let furthest = furthest.min(TRACE_LIMIT as u64 + 1);
        if self.follows() || furthest == 0 {
            return true;
        }
        let mut scratch = match self.scratch.take() {
            Some(scratch) => scratch,
            None => {
                let Ok((vm, call)) = self.restore_origin() else {
                    return true;
                };
                let entry = self.target.entry;
                let mut scratch = Adapter::new(Target {
                    vm,
                    entry,
                    args: vec![],
                });
                // Timers elapse in it as they did here.
                scratch.tick = match self.tick {
                    Tick::Once => Tick::Once,
                    _ => Tick::Active,
                };
                scratch.skips_waits = self.skips_waits;
                scratch.follower = true;
                scratch.stops.quiet = true;
                scratch.stops.record = Some(Record::new(&scratch.target.vm));
                scratch.stops.running = Some(Run::Continue);
                scratch.enter(&call, Some(0));
                Box::new(scratch)
            }
        };
        scratch.attention = attention.clone();
        let mut done = true;
        while scratch.step < furthest && scratch.stops.running.is_some() && !scratch.ended {
            if attention.load(Ordering::Acquire) {
                done = false;
                break;
            }
            scratch.go(Some(furthest - scratch.step));
            if scratch.waiting.is_some() && !scratch.wait_briefly() {
                break;
            }
        }
        let _ = scratch.target.vm.take_output();
        self.scratch = Some(scratch);
        done
    }
}
