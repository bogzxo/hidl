//! VM concurrency runtime: `thread func` dispatch, deterministic `TaskId`,
//! tick-boundary delivery, `within Nfr`, `all`/`race`,
//! `cancel_owner`, time-travel replay, worker telemetry, and deterministic
//! fixed-256-chunk `par map` (C2, C3, C4, C5).

use super::*;
use crate::{
    buffer::BufferData,
    frozen::FrozenNode,
    pool::{WorkerCompletion, WorkerPool},
    portable::PortableValue,
    task::{
        MAX_INLINE_REPLAY_BYTES, TaskCombinator, TaskDescriptor, TaskFailure, TaskHandleData,
        TaskId, TaskRecord, TaskReplayEntry, TaskStatus,
    },
};
use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};
use web_time::Instant;

/// Length of one frame for runs that have no host frame loop (60 Hz).
const UNHOSTED_FRAME: Duration = Duration::from_nanos(16_666_667);

/// How long a tick waits for work that another run had done by then.
const LATEST: Duration = Duration::from_secs(30);

/// For each task the tick in which it ended, and whether it had a result then.
pub type TaskEnds = BTreeMap<TaskId, (u64, bool)>;

/// Runtime concurrency state owned by the simulation [`Vm`] (excluded from worker isolates).
pub(super) struct ConcurrencyState {
    pub(super) pool: Option<WorkerPool>,
    pub(super) worker_threads: usize,
    pub(super) artificial_delay: Duration,
    pub(super) current_tick: u64,
    pub(super) current_owner: Option<u64>,
    pub(super) spawn_seq: u32,
    pub(super) tasks: super::tasks::Tasks,
    pub(super) known: known_tasks::KnownTasks,
    /// Recorded completions for deterministic replay & time-travel checkpoints.
    pub(super) recording: bool,
    pub(super) replay_log: Vec<TaskReplayEntry>,
    /// When `Some`, `drain_completed_tasks` delivers strictly from this replay log
    /// on the exact recorded `completion_tick`, ignoring wall-clock worker order.
    pub(super) replay_mode: Option<Vec<TaskReplayEntry>>,
    /// See [`Vm::set_task_ends`].
    ends: Option<TaskEnds>,
    /// Per-task pending deadline attached by `await task within deadline`.
    pub(super) is_worker_isolate: bool,
    /// Whether the pool has the library, which doesn't change.
    library_given: bool,
    /// Worker execution counts merged back from completed worker isolates (C2, C4).
    pub(super) worker_hits: Vec<Vec<u32>>,
    /// Cached `Task` values per waiter coroutine handle when awaiting a task.
    pub(super) task_waiters: Vec<(Handle<Coroutine>, TaskId)>,
    /// Those of them whose task was told of, in the order in which they go on.
    pub(super) due: VecDeque<(Handle<Coroutine>, TaskId)>,
    pub(super) calls: apart::Calls,
    /// Finished worker results not yet applied: telemetry can be read at any
    /// time, but results only take effect at a drain.
    pub(super) pending: Vec<WorkerCompletion>,
    /// Tasks submitted to the pool that have not reported back.
    pub(super) in_flight: usize,
    /// Count worker line executions even while this VM keeps no counters.
    pub(super) count_worker_hits: bool,
    /// The initializers a task's function needs, by function, in an isolate.
    needs: BTreeMap<FnId, Arc<[FnId]>>,
    pub(super) unheard: unheard::Unheard,
}

/// Cancel running tasks before the pool joins its threads, so that dropping a
/// VM cannot hang on a task that never returns.
impl Drop for ConcurrencyState {
    fn drop(&mut self) {
        for record in self.tasks.values() {
            record.cancel.cancel();
        }
    }
}

impl Default for ConcurrencyState {
    fn default() -> Self {
        Self {
            pool: None,
            worker_threads: crate::pool::default_worker_threads(),
            artificial_delay: Duration::ZERO,
            current_tick: 0,
            current_owner: None,
            spawn_seq: 0,
            tasks: Default::default(),
            known: Default::default(),
            recording: true,
            replay_log: Vec::new(),
            replay_mode: None,
            ends: None,
            is_worker_isolate: false,
            library_given: false,
            worker_hits: Vec::new(),
            task_waiters: Vec::new(),
            due: VecDeque::new(),
            calls: Default::default(),
            pending: Vec::new(),
            in_flight: 0,
            count_worker_hits: false,
            needs: BTreeMap::new(),
            unheard: Default::default(),
        }
    }
}

impl ConcurrencyState {
    fn is_early(&self, tick: u64, id: TaskId) -> bool {
        let by_ends = self.ends.as_ref().is_some_and(|ends| {
            ends.get(&id).is_none_or(|&(end, computed)| tick < end || (tick == end && !computed))
        });
        by_ends || self.known.is_early(tick, id)
    }
    pub(super) fn task_mut(&mut self, id: &TaskId) -> Option<&mut TaskRecord> {
        self.tasks.get_mut(id).map(Arc::make_mut)
    }
    pub(super) fn ensure_pool(&mut self) -> &WorkerPool {
        if self.pool.is_none() {
            let pool = WorkerPool::new(self.worker_threads);
            if !self.artificial_delay.is_zero() {
                pool.set_artificial_delay(self.artificial_delay);
            }
            self.pool = Some(pool);
        }
        self.pool.as_ref().unwrap()
    }
}

impl Vm {
    /// Mark this VM as a private worker isolate (never spawns nested pools).
    pub(crate) fn mark_worker_isolate(&mut self) {
        self.concurrency.is_worker_isolate = true;
    }

    /// Have this done on each thread of the workers before anything of this machine runs there, for what a host keeps
    /// by the thread.
    pub fn set_worker_setup(&mut self, setup: impl Fn() + Send + Sync + 'static) {
        self.worker_setup = Some(Arc::new(setup));
    }

    /// Replace this VM's cooperative cancellation token (used by worker isolates).
    pub(crate) fn set_cancel_token(&mut self, cancel: Arc<StopFlag>) {
        self.use_flag(cancel);
    }

    /// Configure the worker isolate pool thread count (default `(cpus - 3).max(2)`). With 0 a task runs when its
    /// results are collected, as it does in a browser.
    pub fn set_worker_threads(&mut self, threads: usize) {
        if std::mem::replace(&mut self.concurrency.worker_threads, threads) != threads {
            self.concurrency.pool = None;
            self.concurrency.library_given = false;
            self.concurrency.in_flight = 0;
        }
    }

    /// Count the lines `thread func` tasks execute, without counting on this VM.
    pub fn set_worker_hit_counting(&mut self, enabled: bool) {
        self.concurrency.count_worker_hits = enabled;
    }

    /// Merge the line counts of finished worker tasks. Their results stay
    /// unapplied until the next drain, so scripts observe no difference.
    pub fn collect_worker_telemetry(&mut self) {
        let completions = self
            .concurrency
            .pool
            .as_ref()
            .map(WorkerPool::drain_completions)
            .unwrap_or_default();
        for mut completion in completions {
            self.concurrency.in_flight = self.concurrency.in_flight.saturating_sub(1);
            if let Some(hits) = completion.pc_hits.take() {
                self.merge_worker_pc_hits(hits);
            }
            self.concurrency.pending.push(completion);
        }
    }

    /// Wait up to `timeout` for running worker tasks, then merge their line
    /// counts. Used when an entry ends with tasks it never awaited.
    pub fn settle_worker_telemetry(&mut self, timeout: Duration) {
        let start = Instant::now();
        loop {
            self.collect_worker_telemetry();
            if self.concurrency.in_flight == 0 || start.elapsed() >= timeout {
                break;
            }
            self.rest();
        }
    }

    /// Gives the workers some time. Without any there is nobody to wait for.
    fn rest(&self) {
        if self.concurrency.pool.as_ref().is_none_or(|pool| pool.thread_count() > 0) {
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// Host/test hook: add an artificial delay to every worker task (e.g. `10×` slower)
    /// to verify deterministic tick-boundary replay delivers on the exact same tick.
    pub fn set_worker_artificial_delay(&mut self, delay: Duration) {
        self.concurrency.artificial_delay = delay;
        if let Some(pool) = &self.concurrency.pool {
            pool.set_artificial_delay(delay);
        }
    }

    /// Current simulation tick used to stamp `TaskId = (spawn_tick, spawn_seq)`.
    pub fn current_tick(&self) -> u64 {
        self.concurrency.current_tick
    }

    /// Advance/set the current simulation tick.
    pub fn set_current_tick(&mut self, tick: u64) {
        if tick != self.concurrency.current_tick {
            self.concurrency.current_tick = tick;
            self.concurrency.spawn_seq = 0;
        }
    }

    /// Advance the tick counter by 1 and reset `spawn_seq` for the new tick.
    pub fn advance_tick(&mut self) -> u64 {
        self.concurrency.current_tick = self.concurrency.current_tick.saturating_add(1);
        self.concurrency.spawn_seq = 0;
        self.concurrency.current_tick
    }

    /// Set the owning entity/behaviour ID stamped onto newly spawned tasks so
    /// [`Self::cancel_owner`] ends them when it is destroyed.
    pub fn set_current_owner(&mut self, owner: Option<u64>) {
        self.concurrency.current_owner = owner;
    }

    /// Enable or disable recording of task completions in [`Self::task_replay_log`].
    pub fn enable_task_recording(&mut self, enabled: bool) {
        self.concurrency.recording = enabled;
    }

    /// Recorded task completions `(task_id, completion_tick, result_hash, optional_result)`.
    pub fn task_replay_log(&self) -> &[TaskReplayEntry] {
        &self.concurrency.replay_log
    }

    /// Enter deterministic replay mode using a previously recorded task completion log.
    /// `drain_completed_tasks(tick)` will deliver results on the exact recorded
    /// `completion_tick`, even if worker threads are throttled `10×`.
    pub fn set_task_replay_log(&mut self, log: Vec<TaskReplayEntry>) {
        self.concurrency.replay_mode = Some(log);
    }

    /// Takes what [`Self::task_replay_log`] has so far, which would forget the oldest of a long run.
    pub fn take_task_replay_log(&mut self) -> Vec<TaskReplayEntry> {
        std::mem::take(&mut self.concurrency.replay_log)
    }

    /// Let every task end in the tick in which it ended in another run, given by its id, and not at all if that run
    /// had not seen its end. The workers do the work again, and a tick waits for one that is late. `false` beside a
    /// tick is for a task that was stopped in it, so its result comes too late. Gives what was set before.
    pub fn set_task_ends(&mut self, ends: Option<TaskEnds>) -> Option<TaskEnds> {
        std::mem::replace(&mut self.concurrency.ends, ends)
    }

    /// Waits for the results that another run had by now.
    fn wait_for_ends(&mut self, tick: u64) {
        let start = Instant::now();
        while start.elapsed() < LATEST {
            let state = &self.concurrency;
            let Some(ends) = &state.ends else { return };
            let is_late = |record: &TaskRecord| {
                matches!(record.status, TaskStatus::Running)
                    && record.descriptor.is_some()
                    && ends.get(&record.id).is_some_and(|&(end, computed)| computed && end <= tick)
                    // One that is known already never gets to a worker.
                    && !state.known.has_result(&record.id)
                    && !state.pending.iter().any(|done| done.task_id == record.id)
            };
            if !state.tasks.open().any(|record| is_late(record)) {
                return;
            }
            self.rest();
            self.collect_worker_telemetry();
        }
    }

    /// Waits for the results of every `thread func` that was started, up to `longest`, so that a run which goes as fast as it
    /// can has them with the next tick each time. What takes longer comes into `left` and isn't waited for any more.
    pub fn wait_for_workers(&mut self, longest: Duration, left: &mut std::collections::BTreeSet<TaskId>) {
        let start = Instant::now();
        loop {
            self.collect_worker_telemetry();
            let state = &self.concurrency;
            let is_at_work = |record: &TaskRecord| {
                matches!(record.status, TaskStatus::Running)
                    && record.descriptor.is_some()
                    && !left.contains(&record.id)
                    && !state.pending.iter().any(|done| done.task_id == record.id)
            };
            let at_work: Vec<_> = state.tasks.open().filter(|record| is_at_work(record)).map(|record| record.id).collect();
            if at_work.is_empty() || self.cancel.is_cancelled() {
                return;
            }
            if start.elapsed() >= longest {
                left.extend(at_work);
                return;
            }
            self.rest();
        }
    }

    /// Leave replay mode and return to live worker completion delivery.
    pub fn clear_task_replay_mode(&mut self) {
        self.concurrency.replay_mode = None;
    }

    /// Active worker tasks for DAP `threads` reporting: `(synthetic_id, label)`.
    pub fn active_workers(&self) -> Vec<(u64, String)> {
        self.concurrency
            .pool
            .as_ref()
            .map(WorkerPool::active_workers)
            .unwrap_or_default()
    }

    /// Forget the merged worker counts, before work they cover runs again.
    pub fn reset_worker_telemetry(&mut self) {
        self.concurrency.worker_hits.clear();
    }

    /// `(function, calls, steps)` of the work `thread func` tasks have run.
    ///
    /// A call is an execution of the first instruction that no unconditional
    /// jump back to it accounts for.
    pub fn worker_function_counts(&self) -> Vec<(FnId, u64, u64)> {
        let program = self.current.as_ref().unwrap_or(&self.program);
        let mut out = vec![];
        for (index, (entry, hits)) in program
            .bytecode()
            .iter()
            .zip(&self.concurrency.worker_hits)
            .enumerate()
        {
            let steps: u64 = hits.iter().map(|&h| u64::from(h)).sum();
            if steps == 0 {
                continue;
            }
            let repeats: u64 = entry
                .code
                .iter()
                .zip(hits)
                .filter(|(code, _)| {
                    matches!(code, hidl_compiler::bytecode::Code::Jump(edge) if edge.pc == 0)
                })
                .map(|(_, &h)| u64::from(h))
                .sum();
            let first = hits.first().map_or(0, |&h| u64::from(h));
            out.push((FnId(index as u32), first.saturating_sub(repeats), steps));
        }
        out
    }

    /// Per-line worker execution counts merged from completed worker tasks (C2, C4).
    pub fn worker_line_execution_counts(&self) -> Vec<LineCount> {
        if self.concurrency.worker_hits.is_empty() {
            return Vec::new();
        }
        let program = self.current.as_ref().unwrap_or(&self.program);
        let files: Vec<_> = program.mir().files.values().collect();
        let starts: Vec<Vec<usize>> = files
            .iter()
            .map(|f| {
                std::iter::once(0)
                    .chain(f.text.match_indices('\n').map(|(i, _)| i + 1))
                    .collect()
            })
            .collect();
        let mut lines = BTreeMap::<(usize, u32), (u64, u64)>::new();
        for (fn_idx, entry) in program.bytecode().iter().enumerate() {
            let Some(hits) = self.concurrency.worker_hits.get(fn_idx) else {
                continue;
            };
            for (pc, site) in entry.debug_info.iter().enumerate() {
                let h = hits.get(pc).copied().unwrap_or(0);
                if h == 0 {
                    continue;
                }
                let Some(file_starts) = starts.get(site.file) else {
                    continue;
                };
                let line = file_starts.partition_point(|&s| s <= site.span.start) as u32;
                let row = lines.entry((site.file, line)).or_default();
                row.0 = row.0.max(u64::from(h));
                row.1 += u64::from(h);
            }
        }
        lines
            .into_iter()
            .map(|((file, line), (executions, steps))| LineCount {
                file,
                path: files[file].path.clone(),
                line,
                executions,
                steps,
                allocations: 0,
            })
            .collect()
    }

    pub(crate) fn merge_worker_pc_hits(&mut self, hits: Vec<Vec<u32>>) {
        if self.concurrency.worker_hits.len() < hits.len() {
            self.concurrency
                .worker_hits
                .resize_with(hits.len(), Vec::new);
        }
        for (fn_idx, row) in hits.into_iter().enumerate() {
            let dst = &mut self.concurrency.worker_hits[fn_idx];
            if dst.len() < row.len() {
                dst.resize(row.len(), 0);
            }
            for (pc, count) in row.into_iter().enumerate() {
                dst[pc] = dst[pc].saturating_add(count);
            }
        }
    }

    pub(crate) fn reset_isolate_for_task(&mut self) {
        self.frames.clear();
        self.regs.clear();
        self.scratch.clear();
        self.handlers.clear();
        self.marks.clear();
        self.suspended.clear();
        self.late.clear();
        self.frame_timers.clear();
        self.duration_timers.clear();
        self.timer_seq = 0;
        self.fault = None;
        self.patch = None;
        self.deferred_entry = None;
        self.status = Status::Ready;
        self.steps = 0;
        self.initialized = 0;
        self.globals.fill(None);
        Rc::make_mut(&mut self.functions).fill(None);
        self.contracts.get_mut().clear();
        self.signed = Default::default();
        self.core = None;
        #[cfg(feature = "bindings")]
        self.hosts.clear();
        self.heap.reset_for_task();
        self.use_flag(Arc::default());
    }

    /// Execute a function or zero-capture worker lambda directly on this worker
    /// isolate (never re-spawns a task, and allows `f.parent.is_some()` lambdas
    /// used by `thread (...) => ...` and `par map`). A fault is an
    /// error here in every profile, as whoever waits has to hear of it.
    pub(crate) fn call_worker_fn(&mut self, fn_id: FnId, args: &[Value]) -> Host<Value> {
        let all = self.program.mir().initializers.len();
        if self.initialized < all {
            self.ready()?;
            let mir = self.program.mir();
            let needs = self.concurrency.needs.entry(fn_id);
            let needs = needs.or_insert_with(|| super::reach::initializers(mir, fn_id).into());
            for &id in needs.clone().iter() {
                self.enter(id, &[], None)?;
                if self.fault.is_some() {
                    return Err(Trap::Fault);
                }
            }
            // Nothing it can get to reads what the others set.
            self.initialized = all;
        }
        self.ready()?;
        let program = self.program.clone();
        let Some(f) = program
            .mir()
            .functions
            .get(fn_id)
            .filter(|_| !self.is_initializer(fn_id))
        else {
            return Err(Trap::OutOfBounds);
        };
        // What isn't a plain value crosses to a worker frozen. A parameter that
        // declares its type holds an ordinary value, so the worker gets a copy
        // of its own.
        let mut args = args.to_vec();
        for (arg, ty) in args.iter_mut().zip(&f.params) {
            if let &mut Value::Frozen(h) = &mut *arg
                && !matches!(ty, Type::Dynamic | Type::Frozen)
            {
                let frozen = self.heap.frozen(h)?.clone();
                *arg = frozen.thaw(&mut self.heap)?;
            }
        }
        let result = self.enter(fn_id, &args, None)?;
        match self.fault {
            Some(_) => Err(Trap::Fault),
            None => Ok(result),
        }
    }

    fn next_task_id(&mut self) -> TaskId {
        let seq = self.concurrency.spawn_seq;
        self.concurrency.spawn_seq = self.concurrency.spawn_seq.wrapping_add(1);
        let id = TaskId::new(self.concurrency.current_tick, seq);
        self.concurrency.calls.made(id);
        id
    }

    /// A task that no worker has.
    pub(super) fn plain_task(
        &mut self,
        name: String,
        combinator: Option<TaskCombinator>,
        status: TaskStatus,
    ) -> Result<(TaskId, Value)> {
        let id = self.next_task_id();
        let record = TaskRecord {
            id,
            name,
            descriptor: None,
            program: None,
            owner: self.concurrency.current_owner,
            cancel: Arc::default(),
            deliver_after_tick: self.concurrency.current_tick,
            deadline_tick: None,
            deadline_nanos: None,
            combinator: combinator.clone(),
            status,
            delivered: false,
            output: String::new(),
        };
        self.concurrency.tasks.insert(Arc::new(record));
        Ok((id, Value::Task(self.heap.alloc_task(TaskHandleData { id, combinator })?)))
    }

    /// The tasks that `race` or `all` puts together.
    fn parts_of(&self, args: &[Value], word: &str) -> Result<Vec<TaskId>> {
        let part = |arg: &Value| match arg {
            Value::Task(h) => Ok(self.heap.task(*h)?.id),
            other => Err(Reason::untasked(word, other)),
        };
        args.iter().map(part).collect()
    }

    /// Dispatch a `thread func` immediately to the worker isolate pool and return `Task<T>`.
    pub fn spawn_task_fn(&mut self, fn_id: FnId, args: &[Value]) -> Result<Value> {
        let task_id = self.next_task_id();
        let name = self
            .program
            .entry(fn_id)
            .map(|e| hidl_compiler::bytecode::readable(&e.name))
            .unwrap_or_else(|| format!("f{}", fn_id.0));
        let mut portable_args = Vec::with_capacity(args.len());
        for arg in args {
            let (pv, _implicit_freeze) = PortableValue::extract_for_worker(&mut self.heap, arg)?;
            portable_args.push(pv);
        }
        let cancel = Arc::<StopFlag>::default();
        let descriptor = TaskDescriptor {
            id: task_id,
            fn_id: fn_id.0,
            args: portable_args.clone(),
            random: self.random_for_work(),
            owner: self.concurrency.current_owner,
            deliver_after_tick: self.concurrency.current_tick,
            deadline_tick: None,
            deadline_nanos: None,
        };
        let record = TaskRecord {
            id: task_id,
            name,
            descriptor: Some(descriptor),
            program: Some(self.program.clone()),
            owner: self.concurrency.current_owner,
            cancel: cancel.clone(),
            deliver_after_tick: self.concurrency.current_tick,
            deadline_tick: None,
            deadline_nanos: None,
            combinator: None,
            status: TaskStatus::Running,
            delivered: false,
            output: String::new(),
        };
        // If we are in replay mode with a recorded entry for this task, skip spawning a real
        // worker if the entry already contains the inline result (still safe under 10× delay!).
        let has_replay_result = self
            .concurrency
            .replay_mode
            .as_ref()
            .is_some_and(|log| log.iter().any(|e| e.task_id == task_id));
        if !has_replay_result && !self.concurrency.known.knows(&record) {
            self.submit_task(&record, portable_args);
        }
        self.concurrency.tasks.insert(Arc::new(record));
        let handle = self.heap.alloc_task(TaskHandleData {
            id: task_id,
            combinator: None,
        })?;
        Ok(Value::Task(handle))
    }

    /// Give the work of `task` to the pool. A buffer among `args` is moved.
    pub(super) fn submit_task(&mut self, task: &TaskRecord, args: Vec<PortableValue>) {
        let (Some(work), Some(program)) = (&task.descriptor, &task.program) else {
            return;
        };
        let limits = self.limits;
        let count_hits = self.counters_enabled() || self.concurrency.count_worker_hits;
        self.concurrency.in_flight += 1;
        let pool = self.furnish_pool();
        pool.submit(
            task.id,
            program.clone(),
            FnId(work.fn_id),
            args,
            task.cancel.clone(),
            limits,
            count_hits,
            work.random,
        );
    }

    /// The pool, with all that a worker has of this machine.
    fn furnish_pool(&mut self) -> &WorkerPool {
        #[cfg(feature = "bindings")]
        let effects = self.bindings.stateless_effects();
        #[cfg(feature = "bindings")]
        let library = match self.concurrency.library_given {
            true => None,
            false => Some(self.bindings.library()),
        };
        self.concurrency.library_given = true;
        // A loop that only starts work makes no call that would look whether the code is there by now.
        self.poll_compiler();
        let tiers = self.native_tiers();
        let setup = self.worker_setup.clone();
        let pool = self.concurrency.ensure_pool();
        #[cfg(feature = "bindings")]
        pool.set_effects(effects);
        #[cfg(feature = "bindings")]
        if let Some(library) = library {
            pool.set_library(library.into());
        }
        pool.set_native(tiers);
        pool.set_setup(setup);
        pool
    }

    /// Where chance starts in work that this machine gives away. It takes one of the machine's own numbers, so the
    /// same seed gives the same ones again, whenever that is and whichever worker has the work.
    fn random_for_work(&mut self) -> i64 {
        let (seed, at) = self.heap.next_random_position();
        crate::task::par_random_u64(seed as u64, at as u64, 0) as i64
    }

    /// The task of `all(t1, t2, ...)`, which ends once all of them have.
    pub(super) fn task_all(&mut self, args: &[Value]) -> Result<Value> {
        let parts = self.parts_of(args, "all")?;
        let all = Some(TaskCombinator::All(parts.clone()));
        let (id, task) = self.plain_task("all".into(), all, TaskStatus::Running)?;
        self.holds_calls(id, &parts);
        Ok(task)
    }

    /// The task of `race(t1, t2, ...)`, which ends with the first of them and cancels the others.
    pub(super) fn task_race(&mut self, args: &[Value]) -> Result<Value> {
        let parts = self.parts_of(args, "race")?;
        let race = Some(TaskCombinator::Race(parts.clone()));
        let (id, task) = self.plain_task("race".into(), race, TaskStatus::Running)?;
        self.holds_calls(id, &parts);
        Ok(task)
    }

    /// The operand of an `await` whose type the compiler did not know. In a
    /// worker a task runs at once, so its result stands where the task would,
    /// and a duration there is a result and not a time to wait.
    #[inline(never)]
    pub(super) fn awaitable(&mut self, value: Value) -> Result<Value> {
        match value {
            Value::Frames(_) | Value::Seconds(_) | Value::Milliseconds(_)
                if !self.concurrency.is_worker_isolate =>
            {
                self.timer(value)
            }
            other => Ok(other),
        }
    }

    /// Attach a deadline (`await task within Nfr` or duration) to a `Task`.
    pub(super) fn attach_within(
        &mut self,
        task_val: &Value,
        deadline_val: &Value,
    ) -> Result<Value> {
        let Value::Task(h) = *task_val else {
            return Err(Reason::untasked("within", task_val));
        };
        let task_id = self.heap.task(h)?.id;
        let current_tick = self.concurrency.current_tick;
        let (deadline_tick, deadline_nanos) = match *deadline_val {
            Value::Frames(n) | Value::Int(n) if n >= 0 => {
                (Some(current_tick.saturating_add(n as u64)), None)
            }
            Value::Milliseconds(ms) if ms >= 0.0 => (
                None,
                Some(self.timer_nanos.saturating_add((ms * 1_000_000.0) as u64)),
            ),
            Value::Seconds(s) if s >= 0.0 => (
                None,
                Some(
                    self.timer_nanos
                        .saturating_add((s * 1_000_000_000.0) as u64),
                ),
            ),
            _ => return Err(Reason::Invalid),
        };
        if let Some(rec) = self.concurrency.task_mut(&task_id) {
            rec.deadline_tick = deadline_tick;
            rec.deadline_nanos = deadline_nanos;
            if let Some(d) = &mut rec.descriptor {
                d.deadline_tick = deadline_tick;
                d.deadline_nanos = deadline_nanos;
            }
        }
        Ok(Value::Task(h))
    }

    /// Whether a task has ended, however it did.
    pub fn task_is_done(&self, task_id: TaskId) -> bool {
        self.concurrency
            .tasks
            .get(&task_id)
            .is_some_and(|task| task.is_done())
    }

    /// `task.stop()`: ends a task, and what it puts together if it is a `race` or an `all`. Work on another core stops at
    /// its next step.
    pub fn cancel_task(&mut self, task_id: TaskId) -> bool {
        if self.concurrency.calls.has(task_id) {
            self.drop_call(task_id, TaskStatus::Cancelled);
            return true;
        }
        let Some(rec) = self.concurrency.task_mut(&task_id) else { return false };
        rec.cancel.cancel();
        if matches!(rec.status, TaskStatus::Running) {
            rec.status = TaskStatus::Cancelled;
            if let Some(TaskCombinator::All(parts) | TaskCombinator::Race(parts)) = rec.combinator.clone() {
                parts.into_iter().for_each(|part| _ = self.cancel_task(part));
            }
        }
        true
    }

    /// Makes an `all()` without any parts a task of the host, which goes on until [`Self::end_task`] or until a script
    /// cancels it, whatever becomes of the entity that asked for it. A script gets its `Task` from the prelude this way
    /// and the host needs no function that sees the VM. `false` if it isn't one, or has ended already.
    pub fn hold_task(&mut self, task_id: TaskId) -> bool {
        let Some(rec) = self.concurrency.task_mut(&task_id) else {
            return false;
        };
        let is_empty = matches!(&rec.combinator, Some(TaskCombinator::All(parts)) if parts.is_empty());
        if !is_empty || rec.is_done() {
            return false;
        }
        rec.name = "host".into();
        rec.combinator = None;
        rec.owner = None;
        true
    }

    /// Ends a task that [`Self::hold_task`] took, with this value. Who awaits it goes on when tasks are next delivered.
    pub fn end_task(&mut self, task_id: TaskId, value: PortableValue) {
        if let Some(rec) = self.concurrency.task_mut(&task_id)
            && matches!(rec.status, TaskStatus::Running)
        {
            rec.status = TaskStatus::Completed(value);
        }
    }

    /// Auto-cancel every task owned by `owner_id` (e.g. on entity destroy).
    /// Returns the number of cancelled tasks. Triggers `< 1 ms` safepoint cancellation!
    pub fn cancel_owner(&mut self, owner_id: u64) -> usize {
        let mut count = self.drop_calls_of(owner_id);
        self.concurrency.tasks.change_open(|rec| {
            if rec.owner == Some(owner_id) {
                let rec = Arc::make_mut(rec);
                rec.cancel.cancel();
                if matches!(rec.status, TaskStatus::Running) {
                    rec.status = TaskStatus::Cancelled;
                    count += 1;
                }
            }
        });
        count
    }

    /// Look up the completed result of `task_id` (if delivered or ready for inspection).
    pub fn task_status(&self, task_id: TaskId) -> Option<&TaskStatus> {
        self.concurrency.tasks.get(&task_id).map(|r| &r.status)
    }

    /// Pull completed task results **strictly at a tick boundary**, sorted by
    /// `TaskId = (spawn_tick, spawn_seq)`, enforcing
    /// `within Nfr` timeouts, `all(...)`, and `race(...)` (cancelling losers!).
    ///
    /// In replay mode, delivers results strictly from the recorded replay log on
    /// the exact recorded `completion_tick`, ignoring wall-clock worker timing!
    pub fn drain_completed_tasks(&mut self, current_tick: u64) -> Host<Vec<TaskId>> {
        Ok(self.drain_tasks(current_tick, None)?.0)
    }

    /// [`Self::drain_completed_tasks`] for a host that keeps an owner for every
    /// suspension. Several waits can finish in one tick, and each may suspend
    /// again, so each one is reported.
    ///
    /// `owner_of` names the owner of a suspension about to be resumed. It is the
    /// current owner while that script runs, so the tasks it spawns belong to it;
    /// the owner set before the call is back afterwards. `resumed` then gets the
    /// old handle and what resuming it returned, with
    /// `Err(Trap::Suspended(new))` for a script that waits again. Neither is
    /// called for a suspension that was cancelled.
    ///
    /// The drain stops after a script that faults, so that [`Self::fault`] still
    /// describes it. The waits left over are resumed by the next drain that
    /// finds the VM ready.
    pub fn drain_completed_tasks_with(
        &mut self,
        tick: u64,
        mut owner_of: impl FnMut(Handle<Coroutine>) -> Option<u64>,
        mut resumed: impl FnMut(Handle<Coroutine>, Host<Value>),
    ) -> Host<Vec<TaskId>> {
        let delivered = self.deliver_tasks(tick);
        let previous = self.concurrency.current_owner;
        let mut due = self.take_due_waiters().into_iter();
        while self.status == Status::Ready
            && let Some((waiter, task_id)) = due.next()
        {
            if self.suspension(waiter).is_none() {
                continue;
            }
            self.concurrency.current_owner = owner_of(waiter);
            let result = match self.value_of(task_id) {
                Ok(Some(value)) => self.resume(waiter, value),
                Ok(None) => self.complete(waiter, Err(self.failure_of(task_id, waiter))),
                Err(trap) => {
                    // The heap has no room for the result. The script cannot go
                    // on without it, but the other waits still have to be served.
                    resumed(waiter, self.cancel_suspension(waiter).and(Err(trap)));
                    continue;
                }
            };
            resumed(waiter, result);
            if self.fault.is_some() {
                break;
            }
        }
        self.concurrency.current_owner = previous;
        self.concurrency.task_waiters.extend(due);
        Ok(delivered)
    }

    /// The first half of [`Self::drain_completed_tasks_with`], for a host that
    /// resumes the waits itself: what finished is delivered, and
    /// [`Self::due_task`] names who waited for it.
    pub fn deliver_completed_tasks(&mut self, tick: u64) -> Vec<TaskId> {
        self.deliver_tasks(tick)
    }

    /// The next suspension whose task was delivered, for
    /// [`Self::resume_task`]. They come in the order of their tasks.
    pub fn due_task(&mut self) -> Option<Handle<Coroutine>> {
        loop {
            while let Some(&(waiter, _)) = self.concurrency.due.front() {
                let is_there = self.suspension(waiter).is_some();
                if is_there && !self.waits_paused(waiter) {
                    return Some(waiter);
                }
                let held = self.concurrency.due.pop_front().filter(|_| is_there);
                self.concurrency.task_waiters.extend(held);
            }
            if self.concurrency.task_waiters.is_empty() {
                return None;
            }
            let due = self.take_due_waiters();
            if due.is_empty() {
                return None;
            }
            self.concurrency.due = due.into();
        }
    }

    /// Resume a suspension [`Self::due_task`] named, with what its task gave.
    pub fn resume_task(&mut self, waiter: Handle<Coroutine>) -> Host<Value> {
        if self.status != Status::Ready {
            return Err(Trap::Busy);
        }
        let state = &mut self.concurrency;
        let task = match state.due.front() {
            Some(&(first, task)) if first == waiter => {
                state.due.pop_front();
                task
            }
            _ => {
                let at = state.task_waiters.iter().position(|&(h, _)| h == waiter);
                state.task_waiters.swap_remove(at.ok_or(Trap::StaleHandle)?).1
            }
        };
        match self.value_of(task) {
            Ok(Some(value)) => self.resume(waiter, value),
            Ok(None) => self.complete(waiter, Err(self.failure_of(task, waiter))),
            // The heap has no room for the result, and the script cannot go on
            // without it.
            Err(trap) => self.cancel_suspension(waiter).and(Err(trap)),
        }
    }

    /// Whether `waiter` is a suspension waiting on a task.
    pub fn awaits_task(&self, waiter: Handle<Coroutine>) -> bool {
        let state = &self.concurrency;
        state.due.iter().chain(&state.task_waiters).any(|(h, _)| *h == waiter)
    }

    /// Drain at the current tick on behalf of a suspension that awaits a task, or that waits for a time while calls run
    /// that were started beside it or something may come from outside. `None` means that what it waits for isn't there yet;
    /// otherwise it was resumed and this is what resuming it returned. An error with the machine paused is of a started
    /// call that stopped, and the suspension still waits.
    pub fn poll_task_waiter(&mut self, waiter: Handle<Coroutine>) -> Host<Option<Host<Value>>> {
        if !self.awaits_task(waiter) && !self.has_started() && !self.expects_outside() {
            return Err(Trap::StaleHandle);
        }
        let (_, resumed) = self.drain_tasks(self.concurrency.current_tick, Some(waiter))?;
        if resumed.is_none() && self.ready_timers().any(|ready| ready == waiter) {
            return Ok(Some(self.resume(waiter, Value::Null)));
        }
        Ok(resumed)
    }

    /// [`Self::poll_task_waiter`] for a run with no host frame loop: ticks and
    /// timers advance with real time, so `within` still means something. `since` is when the clocks last moved.
    pub fn poll_task_waiter_unhosted(
        &mut self,
        waiter: Handle<Coroutine>,
        since: &mut Instant,
    ) -> Host<Option<Host<Value>>> {
        self.pass_time(since)?;
        self.poll_task_waiter(waiter)
    }

    /// The same where nobody waits, as in a server that has nothing to do but to answer.
    pub fn go_on_unhosted(&mut self, since: &mut Instant) -> Host<()> {
        self.pass_time(since)?;
        self.drain_tasks(self.concurrency.current_tick, None).map(drop)
    }

    fn pass_time(&mut self, since: &mut Instant) -> Host<()> {
        // The computer may have stood still for longer, and then several waits are over. The clocks go from one to the next,
        // so that each goes on in its turn.
        let next = self.until_next_timer().unwrap_or(Duration::MAX).max(UNHOSTED_FRAME);
        let elapsed = since.elapsed().min(next);
        let frames = (elapsed.as_nanos() / UNHOSTED_FRAME.as_nanos()) as u64;
        if frames > 0 {
            *since += elapsed;
            self.set_current_tick(self.concurrency.current_tick.saturating_add(frames));
            self.advance_timers(frames, elapsed)?;
        }
        Ok(())
    }

    /// Drain, resuming every waiter of a delivered task. `watched` is resumed
    /// last and its result returned: a debugger stop or fault there leaves the
    /// VM paused, which would refuse any later resume.
    fn drain_tasks(
        &mut self,
        current_tick: u64,
        watched: Option<Handle<Coroutine>>,
    ) -> Host<(Vec<TaskId>, Option<Host<Value>>)> {
        let delivered = self.deliver_tasks(current_tick);
        let mut last = None;
        let mut begins = true;
        loop {
            while let Some(waiter) = self.due_task() {
                if watched == Some(waiter) {
                    last = self.concurrency.due.pop_front();
                    continue;
                }
                let resumed = self.resume_task(waiter);
                if self.status != Status::Ready && self.concurrency.calls.running().is_some() {
                    self.concurrency.due.extend(last);
                    return Err(resumed.err().unwrap_or(Trap::Fault));
                }
            }
            // What came from outside first, as whoever waits for it may have a limit that is over in this round.
            let came = match self.ask_outside(std::mem::take(&mut begins), watched) {
                Ok((_, resumed @ Some(_))) => return Ok((delivered, resumed)),
                Ok((came, None)) => Ok(came),
                Err(trap) => Err(trap),
            };
            match came.and_then(|came| Ok(self.drive_started()? || came)) {
                Ok(true) => {}
                Ok(false) => break,
                Err(trap) => {
                    self.concurrency.due.extend(last);
                    return Err(trap);
                }
            }
        }
        let outcome = last.map(|(waiter, task)| {
            self.concurrency.due.push_front((waiter, task));
            self.resume_task(waiter)
        });
        Ok((delivered, outcome))
    }

    /// Take the suspensions whose task was delivered, strictly in `TaskId` order.
    /// That includes the ones an earlier drain had to leave.
    fn take_due_waiters(&mut self) -> Vec<(Handle<Coroutine>, TaskId)> {
        let tasks = &self.concurrency.tasks;
        let (mut due, waiting): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.concurrency.due)
                .into_iter()
                .chain(std::mem::take(&mut self.concurrency.task_waiters))
                .partition(|(waiter, id)| tasks.get(id).is_some_and(|rec| rec.delivered) && !self.waits_paused(*waiter));
        self.concurrency.task_waiters = waiting;
        due.sort_by_key(|&(_, id)| id);
        for &(_, id) in &due {
            self.heard(id);
        }
        due
    }

    /// How whoever waited for a task without a value ends.
    fn failure_of(&self, id: TaskId, waiter: Handle<Coroutine>) -> Reason {
        match self.concurrency.calls.is_overtaken(id) && self.is_outdated(waiter) {
            true => Reason::Overtaken,
            false => Reason::FailedAwait(self.why_failed(id)),
        }
    }

    /// Why a task has no value, as a sentence for people.
    pub(super) fn why_failed(&self, id: TaskId) -> TaskFailure {
        let Some(task) = self.concurrency.tasks.get(&id) else {
            return TaskFailure::default();
        };
        match &task.status {
            TaskStatus::Failed(why) => why.clone(),
            TaskStatus::TimedOut => format!("Task '{}' timed out", task.name).into(),
            _ => format!("Task '{}' was stopped", task.name).into(),
        }
    }

    /// Mark the tasks that are due at `current_tick` as delivered, in `TaskId`
    /// order. Their waiters are not resumed yet.
    fn deliver_tasks(&mut self, current_tick: u64) -> Vec<TaskId> {
        self.concurrency.current_tick = current_tick;
        let mut delivered = Vec::new();

        // 1. Pull completions either from the replay log or from the live worker pool.
        if let Some(replay_log) = self.concurrency.replay_mode.clone() {
            // The log decides the results; live workers only add telemetry.
            self.collect_worker_telemetry();
            self.concurrency.pending.clear();
            let mut due: Vec<TaskReplayEntry> = replay_log
                .into_iter()
                .filter(|e| e.completion_tick == current_tick)
                .collect();
            due.sort_by_key(|e| e.task_id);
            for entry in due {
                let tasks = &mut self.concurrency.tasks;
                if !tasks.contains_key(&entry.task_id) {
                    let TaskId { spawn_tick, spawn_seq } = entry.task_id;
                    tasks.insert(Arc::new(TaskRecord {
                        id: entry.task_id,
                        name: format!("replay:{spawn_tick}:{spawn_seq}"),
                        descriptor: None,
                        program: None,
                        owner: None,
                        cancel: Arc::default(),
                        deliver_after_tick: entry.completion_tick,
                        deadline_tick: None,
                        deadline_nanos: None,
                        combinator: None,
                        status: TaskStatus::Running,
                        delivered: false,
                        output: String::new(),
                    }));
                }
                let Some(rec) = self.concurrency.task_mut(&entry.task_id) else { continue };
                if !rec.delivered {
                    rec.status = if entry.cancelled {
                        TaskStatus::Cancelled
                    } else if entry.timed_out {
                        TaskStatus::TimedOut
                    } else if let Some(err) = entry.failed {
                        TaskStatus::Failed(err)
                    } else if let Some(val) = entry.result {
                        TaskStatus::Completed(val)
                    } else {
                        TaskStatus::Completed(PortableValue::Null)
                    };
                    rec.delivered = true;
                    delivered.push(entry.task_id);
                }
            }
        } else {
            // Drain finished worker pool completions and merge worker telemetry.
            self.collect_worker_telemetry();
            self.wait_for_ends(current_tick);
            // After going back, a task ends in the tick it ended in before.
            let state = &mut self.concurrency;
            state.known.repeat(current_tick, &mut state.tasks);
            for c in std::mem::take(&mut self.concurrency.pending) {
                if self.concurrency.is_early(current_tick, c.task_id) {
                    self.concurrency.pending.push(c);
                    continue;
                }
                if let Some(rec) = self.concurrency.task_mut(&c.task_id) {
                    if matches!(rec.status, TaskStatus::Running) {
                        rec.output = c.output;
                        rec.status = if c.cancelled {
                            TaskStatus::Cancelled
                        } else {
                            match c.outcome {
                                Ok(v) => TaskStatus::Completed(v),
                                Err(why) => TaskStatus::Failed(TaskFailure {
                                    text: format!("Task '{}' {}", rec.name, why.text),
                                    ..why
                                }),
                            }
                        };
                    }
                }
            }

            // Enforce `within Nfr` / duration timeouts on still-running tasks.
            let timer_nanos = self.timer_nanos;
            let state = &mut self.concurrency;
            let calls = &state.calls;
            state.tasks.change_open(|rec| {
                if matches!(rec.status, TaskStatus::Running) && !calls.has(rec.id) && !calls.stands_with(rec.id) {
                    let timed_out = rec.deadline_tick.is_some_and(|d| current_tick >= d)
                        || rec.deadline_nanos.is_some_and(|d| timer_nanos >= d);
                    if timed_out {
                        let rec = Arc::make_mut(rec);
                        rec.cancel.cancel();
                        rec.status = TaskStatus::TimedOut;
                    }
                }
            });

            // Resolve `all(...)` and `race(...)` combinators in deterministic `TaskId` order.
            self.resolve_combinators();

            // Those that are through, in the order of their `TaskId`.
            let state = &self.concurrency;
            let is_ready = |rec: &&Arc<TaskRecord>| rec.is_done() && current_tick >= rec.deliver_after_tick && !state.calls.has(rec.id);
            let ready_ids: Vec<TaskId> = state.tasks.open().filter(is_ready).map(|rec| rec.id).collect();

            for id in ready_ids {
                let state = &mut self.concurrency;
                if let Some(record) = state.tasks.get_mut(&id) {
                    let rec = Arc::make_mut(record);
                    rec.delivered = true;
                    self.heap.write_output(&rec.output);
                    state.known.remember(current_tick, record);
                    let rec = &*record;
                    if state.recording {
                        let (result_hash, result, failed, cancelled, timed_out) = match &rec.status
                        {
                            TaskStatus::Completed(v) => {
                                let hash = v.hash_u64();
                                let inline = if v.approx_bytes() <= MAX_INLINE_REPLAY_BYTES {
                                    Some(v.clone())
                                } else {
                                    None
                                };
                                (hash, inline, None, false, false)
                            }
                            TaskStatus::Failed(msg) => (0, None, Some(msg.clone()), false, false),
                            TaskStatus::Cancelled => (0, None, None, true, false),
                            TaskStatus::TimedOut => (0, None, None, false, true),
                            TaskStatus::Running => continue,
                        };
                        if state.replay_log.len() >= 8192 {
                            state.replay_log.drain(..4096);
                        }
                        state.replay_log.push(TaskReplayEntry {
                            task_id: id,
                            completion_tick: current_tick,
                            result_hash,
                            result,
                            failed,
                            cancelled,
                            timed_out,
                        });
                    }
                    delivered.push(id);
                }
            }
        }

        for &id in &delivered {
            let state = &mut self.concurrency;
            if let Some(TaskStatus::Failed(why)) = state.tasks.get(&id).map(|task| &task.status) {
                state.unheard.add(id, current_tick, &why.text);
            }
        }
        self.concurrency.tasks.tidy();
        self.forget_tasks();
        delivered
    }

    fn resolve_combinators(&mut self) {
        let comb_ids: Vec<(TaskId, TaskCombinator)> = self
            .concurrency
            .tasks
            .open()
            .filter_map(|rec| {
                // One with a started call in it is put together with those.
                if matches!(rec.status, TaskStatus::Running) && !self.concurrency.calls.has(rec.id) {
                    rec.combinator.clone().map(|c| (rec.id, c))
                } else {
                    None
                }
            })
            .collect();

        for (comb_id, comb) in comb_ids {
            match comb {
                TaskCombinator::All(children) => {
                    let mut all_ok = true;
                    let mut failed_status: Option<TaskStatus> = None;
                    let mut values = Vec::with_capacity(children.len());
                    for &cid in &children {
                        match self.concurrency.tasks.get(&cid).map(|r| &r.status) {
                            Some(TaskStatus::Completed(v)) => values.push(v.clone()),
                            Some(TaskStatus::Failed(e)) => {
                                failed_status = Some(TaskStatus::Failed(e.clone()));
                                break;
                            }
                            Some(TaskStatus::Cancelled) => {
                                failed_status = Some(TaskStatus::Cancelled);
                                break;
                            }
                            Some(TaskStatus::TimedOut) => {
                                failed_status = Some(TaskStatus::TimedOut);
                                break;
                            }
                            _ => {
                                all_ok = false;
                            }
                        }
                    }
                    if let Some(fail) = failed_status {
                        for cid in children {
                            self.cancel_task(cid);
                        }
                        if let Some(rec) = self.concurrency.task_mut(&comb_id) {
                            rec.status = fail;
                        }
                    } else if all_ok {
                        if let Some(rec) = self.concurrency.task_mut(&comb_id) {
                            rec.status = TaskStatus::Completed(PortableValue::Tuple(values));
                        }
                    }
                }
                TaskCombinator::Race(children) => {
                    // Pick the winning child in deterministic `TaskId` order!
                    let mut winner: Option<(TaskId, TaskStatus)> = None;
                    for &cid in &children {
                        if let Some(rec) = self.concurrency.tasks.get(&cid)
                            && rec.is_done()
                        {
                            winner = Some((cid, rec.status.clone()));
                            break;
                        }
                    }
                    if let Some((win_id, win_status)) = winner {
                        // Cancel every losing task immediately (`< 1 ms` safepoint)!
                        for &cid in &children {
                            if cid != win_id {
                                self.cancel_task(cid);
                            }
                        }
                        if let Some(rec) = self.concurrency.task_mut(&comb_id) {
                            rec.status = win_status;
                        }
                    }
                }
            }
        }
    }

    /// Block briefly waiting for specific tasks (used by host tests/utilities).
    /// Returns when all listed tasks have been delivered or `timeout` elapses.
    pub fn wait_and_drain_tasks(
        &mut self,
        task_ids: &[TaskId],
        timeout: Duration,
    ) -> Host<Vec<TaskId>> {
        let start = Instant::now();
        let mut all_delivered = Vec::new();
        while start.elapsed() < timeout {
            let mut got = self.drain_completed_tasks(self.concurrency.current_tick)?;
            all_delivered.append(&mut got);
            if task_ids
                .iter()
                .all(|id| self.concurrency.tasks.get(id).is_some_and(|r| r.delivered))
            {
                break;
            }
            self.rest();
        }
        Ok(all_delivered)
    }

    /// Execute `par map(list_val, fn_val)` in fixed 256-element
    /// chunks independent of CPU core count, producing bit-identical results across
    /// `1`, `4`, and `16` worker threads (C5).
    pub(super) fn eval_par_map(
        &mut self,
        loop_id: u32,
        list_val: &Value,
        fn_val: &Value,
    ) -> Result<Value> {
        let fn_id = match *fn_val {
            Value::Closure(h) => {
                let data = self.heap.closure(h)?;
                self.program
                    .dispatch(data.function)
                    .ok_or(Reason::FunctionRemoved)?
            }
            _ => return Err(Reason::Invalid),
        };
        let items = match list_val {
            Value::List(h) | Value::Tuple(h) => {
                let raw = self.heap.list(*h)?.to_vec();
                let mut out = Vec::with_capacity(raw.len());
                for item in &raw {
                    let (pv, _) = PortableValue::extract_for_worker(&mut self.heap, item)?;
                    out.push(pv);
                }
                out
            }
            Value::Frozen(h) => {
                let fr = self.heap.frozen(*h)?.clone();
                let mut out = Vec::new();
                if let Some(len) = fr.len() {
                    for i in 0..len {
                        if let Some(elem) = fr.get(i) {
                            out.push(PortableValue::Frozen(elem));
                        }
                    }
                }
                out
            }
            _ => return Err(Reason::Invalid),
        };
        let tick_seed = self.random_for_work() as u64;
        let program = self.program.clone();
        let limits = self.limits;
        let mut output = String::new();
        let mapped = self
            .furnish_pool()
            .run_par_map(program, fn_id, items, tick_seed, u64::from(loop_id), limits, &mut output);
        self.heap.write_output(&output);
        let mapped = mapped.map_err(|e| e.unwrap_or(Reason::Invalid))?;
        let mut heap_out = Vec::with_capacity(mapped.len());
        for pv in mapped {
            heap_out.push(pv.into_heap(&mut self.heap)?);
        }
        Ok(Value::List(self.heap.list_from(heap_out)?))
    }

    /// Read a member from a `FrozenRef` inside workers or the simulation thread.
    /// Scalar fields return directly by value with zero `Arc::clone` (H5).
    pub(super) fn frozen_member(&mut self, h: Handle<crate::Frozen>, name: &str) -> Result<Value> {
        let nested = {
            let fr = self.heap.frozen(h)?;
            if name == "length"
                && let Some(len) = fr.len()
                && !matches!(
                    fr.segment.node(fr.root),
                    Some(FrozenNode::Object { .. } | FrozenNode::Map { .. })
                )
            {
                return Ok(Value::Int(len as i64));
            }
            let vi = fr
                .field_node(name)
                .ok_or_else(|| Reason::Member(name.into()))?;
            if let Some(scalar) = fr.scalar_value(vi) {
                return Ok(scalar);
            }
            crate::FrozenRef {
                segment: fr.segment.clone(),
                root: vi,
            }
        };
        Ok(Value::Frozen(self.heap.alloc_frozen(nested)?))
    }

    /// Index a `FrozenRef` list, tuple, object, or map.
    /// Scalar elements return directly by value with zero `Arc::clone` (H5).
    pub(super) fn frozen_index(&mut self, h: Handle<crate::Frozen>, key: &Value) -> Result<Value> {
        let nested = {
            let fr = self.heap.frozen(h)?;
            let child_idx =
                match key {
                    Value::Int(idx) => {
                        let len = fr.len().ok_or(Reason::Invalid)?;
                        let i = usize::try_from(*idx).ok().filter(|&j| j < len).ok_or(
                            Reason::Bounds {
                                index: *idx,
                                length: len,
                            },
                        )?;
                        fr.child_node(i).ok_or(Reason::Invalid)?
                    }
                    Value::Text(s) => fr
                        .field_node(s.as_str())
                        .ok_or_else(|| Reason::Member(s.to_string()))?,
                    _ => return Err(Reason::Invalid),
                };
            if let Some(scalar) = fr.scalar_value(child_idx) {
                return Ok(scalar);
            }
            crate::FrozenRef {
                segment: fr.segment.clone(),
                root: child_idx,
            }
        };
        Ok(Value::Frozen(self.heap.alloc_frozen(nested)?))
    }

    /// Allocate a new packed typed `Buffer<T>(len)`.
    pub(super) fn new_buffer(
        &mut self,
        elem: hidl_compiler::mir::BufferElem,
        len: i64,
    ) -> Result<Value> {
        if len < 0 {
            return Err(Reason::Invalid);
        }
        let data = BufferData::new(elem.into(), len as usize)?;
        Ok(Value::Buffer(self.heap.alloc_buffer_data(data)?))
    }

    /// `task.running` and `task.paused`.
    pub(super) fn task_member(&self, h: Handle<crate::Task>, name: &str) -> Result<Value> {
        let id = self.heap.task(h)?.id;
        match name {
            "running" => Ok(Value::Bool(self.concurrency.tasks.get(&id).is_some_and(|task| !task.is_done()))),
            "paused" => Ok(Value::Bool(self.is_paused(id))),
            _ => Err(Reason::Member(name.into())),
        }
    }
}
