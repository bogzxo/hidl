//! GIL-free worker isolate pool with reusable `Vm` isolates, `< 1 ms` safepoint
//! cancellation, worker execution telemetry, and deterministic `par` chunking (C2, C5).

use crate::{
    StopFlag, Trap, Vm,
    portable::PortableValue,
    task::{PAR_CHUNK_SIZE, TaskFailure, TaskId, par_random_u64},
    vm::{Limits, Reason, native::NativeTier},
};
use hidl_compiler::{Program, mir::FnId};
use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// What a host has each worker thread do before anything runs there.
pub(crate) type WorkerSetup = Arc<dyn Fn() + Send + Sync>;

mod queue;
use queue::{Parts, Queue};

/// Default worker thread count: `(available_parallelism - 3).max(2)`. A browser has none, whatever this says.
pub fn default_worker_threads() -> usize {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    cpus.saturating_sub(3).max(2)
}

/// Result produced by a worker isolate for a single `thread func` task.
#[derive(Debug)]
pub struct WorkerCompletion {
    pub task_id: TaskId,
    pub outcome: Result<PortableValue, TaskFailure>,
    pub cancelled: bool,
    /// What it printed.
    pub output: String,
    /// Per-function, per-PC execution counts recorded inside the worker isolate.
    pub pc_hits: Option<Vec<Vec<u32>>>,
}

enum WorkItem {
    Task {
        task_id: TaskId,
        program: Arc<Program>,
        fn_id: FnId,
        args: Vec<PortableValue>,
        cancel: Arc<StopFlag>,
        limits: Limits,
        count_hits: bool,
        random: i64,
    },
    ParChunk {
        program: Arc<Program>,
        fn_id: FnId,
        items: Arc<[PortableValue]>,
        range: std::ops::Range<usize>,
        tick_seed: u64,
        loop_id: u64,
        limits: Limits,
        out: Arc<Mutex<Vec<(usize, Part)>>>,
        parts: Arc<Parts>,
    },
}

/// What a part of a `par map` gave, and what it printed.
type Part = (Result<Vec<PortableValue>, Option<Reason>>, String);

struct PoolShared {
    queue: Queue<WorkItem>,
    completions: Mutex<Vec<WorkerCompletion>>,
    /// Optional host/test artificial delay per task (nanoseconds) for verifying
    /// deterministic tick-boundary replay under 10× slower workers.
    artificial_delay_ns: AtomicU64,
    /// Active worker tasks for DAP `threads` reporting: `(task_key, label)`.
    active: Mutex<Vec<(u64, String)>>,
    /// The host's stateless effects, installed in every isolate.
    #[cfg(feature = "bindings")]
    effects: Mutex<Vec<crate::bindings::Export>>,
    /// The functions of the library.
    #[cfg(feature = "bindings")]
    library: Mutex<Arc<[crate::bindings::Export]>>,
    /// What a thread does before it runs anything.
    setup: Mutex<Option<WorkerSetup>>,
    /// The compiled code of the machine that gives the work.
    native: Mutex<Vec<Arc<dyn NativeTier>>>,
}

/// Fixed-size pool of worker threads, each reusing its own private [`Vm`] isolate.
///
/// Where there are no threads it has none. Then whoever collects the results does the work first, and gets the same.
pub struct WorkerPool {
    threads: usize,
    shared: Arc<PoolShared>,
    handles: Vec<JoinHandle<()>>,
    /// The machine of the thread that gives the work, for its part of it.
    own: RefCell<Option<Box<Vm>>>,
}

impl WorkerPool {
    /// Create a worker pool with this many worker OS threads, or as many as the system gives.
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(PoolShared {
            queue: Queue::new(),
            completions: Mutex::new(Vec::new()),
            artificial_delay_ns: AtomicU64::new(0),
            active: Mutex::new(Vec::new()),
            #[cfg(feature = "bindings")]
            effects: Mutex::new(Vec::new()),
            #[cfg(feature = "bindings")]
            library: Mutex::new(Arc::new([])),
            setup: Mutex::new(None),
            native: Mutex::new(Vec::new()),
        });
        let mut pool = Self {
            threads: 0,
            shared,
            handles: Vec::with_capacity(threads),
            own: RefCell::default(),
        };
        for worker_idx in 0..threads {
            let shared = pool.shared.clone();
            let handle = thread::Builder::new()
                .name(format!("hidl-worker-{worker_idx}"))
                .spawn(move || worker_loop(worker_idx, shared));
            let Ok(handle) = handle else { break };
            pool.handles.push(handle);
        }
        pool.threads = pool.handles.len();
        pool
    }

    pub fn with_default_threads() -> Self {
        Self::new(default_worker_threads())
    }

    /// How many threads there are, 0 in a browser.
    pub fn thread_count(&self) -> usize {
        self.threads
    }

    /// Host/test hook: add a fixed delay per task (useful to verify tick-boundary replay).
    pub fn set_artificial_delay(&self, delay: Duration) {
        self.shared.artificial_delay_ns.store(
            delay.as_nanos().min(u64::MAX as u128) as u64,
            Ordering::Relaxed,
        );
    }

    /// Give work submitted from now on these stateless effects.
    #[cfg(feature = "bindings")]
    pub(crate) fn set_effects(&self, effects: Vec<crate::bindings::Export>) {
        *self
            .shared
            .effects
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = effects;
    }

    /// Give work submitted from now on this library.
    #[cfg(feature = "bindings")]
    pub(crate) fn set_library(&self, library: Arc<[crate::bindings::Export]>) {
        *self
            .shared
            .library
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = library;
    }

    pub(crate) fn set_setup(&self, setup: Option<WorkerSetup>) {
        *self.shared.setup.lock().unwrap_or_else(|e| e.into_inner()) = setup;
    }

    /// Run work submitted from now on in this code, as far as it is of the same
    /// program.
    pub(crate) fn set_native(&self, tiers: Vec<Arc<dyn NativeTier>>) {
        *self.shared.native.lock().unwrap_or_else(|e| e.into_inner()) = tiers;
    }

    /// Snapshot currently executing worker tasks for DAP `threads`.
    pub fn active_workers(&self) -> Vec<(u64, String)> {
        self.shared
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Enqueue a `thread func` task for immediate asynchronous execution.
    #[allow(clippy::too_many_arguments)]
    pub fn submit(
        &self,
        task_id: TaskId,
        program: Arc<Program>,
        fn_id: FnId,
        args: Vec<PortableValue>,
        cancel: Arc<StopFlag>,
        limits: Limits,
        count_hits: bool,
        random: i64,
    ) {
        self.shared.queue.give([WorkItem::Task {
            task_id,
            program,
            fn_id,
            args,
            cancel,
            limits,
            count_hits,
            random,
        }]);
    }

    /// Drain all completions finished since the last call (non-blocking). Without threads the tasks run now, in the
    /// order they were given.
    pub fn drain_completions(&self) -> Vec<WorkerCompletion> {
        if self.threads == 0 {
            let mut isolate = self.own.borrow_mut();
            while let Some(work) = self.shared.queue.next() {
                do_work(work, &self.shared, &mut isolate, 0);
            }
        }
        let mut c = self
            .shared
            .completions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *c)
    }

    /// Execute a `par map` over `items` in fixed [`PAR_CHUNK_SIZE`] (256)
    /// logical chunks independent of core count, reassembling results in exact
    /// element index order so 1, 4, and 16 threads yield bit-identical outputs (C5).
    pub fn run_par_map(
        &self,
        program: Arc<Program>,
        fn_id: FnId,
        items: Vec<PortableValue>,
        tick_seed: u64,
        loop_id: u64,
        limits: Limits,
        output: &mut String,
    ) -> Result<Vec<PortableValue>, Option<Reason>> {
        let total = items.len();
        if total == 0 {
            return Ok(Vec::new());
        }
        let shared_items: Arc<[PortableValue]> = Arc::from(items);
        let chunk_count = total.div_ceil(PAR_CHUNK_SIZE);

        // Single-thread or single-chunk fast path runs inline with identical chunk math.
        if self.threads <= 1 || chunk_count == 1 {
            let mut isolate = self.own.borrow_mut();
            let mut results = Vec::with_capacity(total);
            for chunk_idx in 0..chunk_count {
                let start = chunk_idx * PAR_CHUNK_SIZE;
                let end = (start + PAR_CHUNK_SIZE).min(total);
                let (out, printed) = run_par_chunk_on_isolate(
                    &self.shared,
                    &mut isolate,
                    &program,
                    fn_id,
                    &shared_items,
                    start..end,
                    tick_seed,
                    loop_id,
                    limits,
                );
                output.push_str(&printed);
                results.extend(out?);
            }
            return Ok(results);
        }

        let results_acc = Arc::new(Mutex::new(Vec::with_capacity(chunk_count)));
        let parts = Arc::new(Parts::new(chunk_count - 1));

        // Dispatch all chunks except the last to the pool; run the last on the caller thread.
        self.shared
            .queue
            .give((0..chunk_count - 1).map(|chunk_idx| {
                let start = chunk_idx * PAR_CHUNK_SIZE;
                let end = (start + PAR_CHUNK_SIZE).min(total);
                WorkItem::ParChunk {
                    program: program.clone(),
                    fn_id,
                    items: shared_items.clone(),
                    range: start..end,
                    tick_seed,
                    loop_id,
                    limits,
                    out: results_acc.clone(),
                    parts: parts.clone(),
                }
            }));

        let last_start = (chunk_count - 1) * PAR_CHUNK_SIZE;
        let last_res = run_par_chunk_on_isolate(
            &self.shared,
            &mut self.own.borrow_mut(),
            &program,
            fn_id,
            &shared_items,
            last_start..total,
            tick_seed,
            loop_id,
            limits,
        );
        parts.wait();

        // Reassemble strictly in ascending element index order (bit-identical across core counts!).
        let mut chunks = {
            let mut acc = results_acc.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *acc)
        };
        chunks.push((last_start, last_res));
        chunks.sort_by_key(|(start, _)| *start);
        let mut results = Vec::with_capacity(total);
        for (_, (res, printed)) in chunks {
            output.push_str(&printed);
            results.extend(res?);
        }
        Ok(results)
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.shared.queue.end();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

fn worker_loop(worker_idx: usize, shared: Arc<PoolShared>) {
    // Each worker OS thread lazily owns and reuses a private `Vm` isolate!
    let mut isolate: Option<Box<Vm>> = None;
    let mut furnished = false;
    while let Some(work) = shared.queue.take() {
        if !std::mem::replace(&mut furnished, true) {
            let setup = shared
                .setup
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(setup) = setup {
                setup();
            }
        }
        do_work(work, &shared, &mut isolate, worker_idx);
    }
}

/// Runs a task or a part of a loop on the machine of whoever took it.
fn do_work(work: WorkItem, shared: &PoolShared, isolate: &mut Option<Box<Vm>>, worker_idx: usize) {
    match work {
        WorkItem::Task {
            task_id,
            program,
            fn_id,
            args,
            cancel,
            limits,
            count_hits,
            random,
        } => {
            let key = (task_id.spawn_tick << 16) ^ u64::from(task_id.spawn_seq);
            let label = format!(
                "worker-{worker_idx} (task {}:{})",
                task_id.spawn_tick, task_id.spawn_seq
            );
            {
                let mut active = shared.active.lock().unwrap_or_else(|e| e.into_inner());
                active.push((key, label));
            }

            let delay_ns = shared.artificial_delay_ns.load(Ordering::Relaxed);
            if delay_ns > 0 {
                // Sleep in tiny slices so cancellation remains `< 1 ms` responsive!
                let mut remaining = delay_ns;
                while remaining > 0 && !cancel.is_cancelled() {
                    let step = remaining.min(500_000);
                    thread::sleep(Duration::from_nanos(step));
                    remaining = remaining.saturating_sub(step);
                }
            }

            let mut output = String::new();
            let (outcome, cancelled, pc_hits) = if cancel.is_cancelled() {
                (Err("cancelled".to_owned().into()), true, None)
            } else {
                // Whoever waits for the task has to hear of it, whatever happens in here.
                let run = AssertUnwindSafe(|| {
                    execute_task_on_isolate(
                        shared,
                        isolate,
                        &program,
                        fn_id,
                        args,
                        cancel,
                        limits,
                        count_hits,
                        random,
                        &mut output,
                    )
                });
                catch_unwind(run).unwrap_or_else(|_| {
                    *isolate = None;
                    (
                        Err("failed: HIDL itself broke down in it".to_owned().into()),
                        false,
                        None,
                    )
                })
            };

            {
                let mut active = shared.active.lock().unwrap_or_else(|e| e.into_inner());
                active.retain(|(k, _)| *k != key);
            }
            let mut completions = shared.completions.lock().unwrap_or_else(|e| e.into_inner());
            completions.push(WorkerCompletion {
                task_id,
                outcome,
                cancelled,
                output,
                pc_hits,
            });
        }
        WorkItem::ParChunk {
            program,
            fn_id,
            items,
            range,
            tick_seed,
            loop_id,
            limits,
            out,
            parts,
        } => {
            let start = range.start;
            let run = AssertUnwindSafe(|| {
                run_par_chunk_on_isolate(
                    shared, isolate, &program, fn_id, &items, range, tick_seed, loop_id, limits,
                )
            });
            // A part that is never counted would keep the loop waiting for ever.
            let res = catch_unwind(run).unwrap_or_else(|_| {
                *isolate = None;
                (Err(None), String::new())
            });
            {
                let mut acc = out.lock().unwrap_or_else(|e| e.into_inner());
                acc.push((start, res));
            }
            parts.done();
        }
    }
}

fn ensure_isolate<'a>(
    shared: &PoolShared,
    slot: &'a mut Option<Box<Vm>>,
    program: &Arc<Program>,
    limits: Limits,
) -> Result<&'a mut Vm, String> {
    let matches = slot
        .as_ref()
        .is_some_and(|vm| Arc::ptr_eq(vm.shared_program(), program));
    if !matches {
        let mut vm = Vm::from_shared(program.clone(), limits).map_err(|e| e.to_string())?;
        vm.mark_worker_isolate();
        #[cfg(feature = "bindings")]
        {
            let library = shared
                .library
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            vm.lend_library(library).map_err(|e| format!("{e:?}"))?;
        }
        *slot = Some(Box::new(vm));
    } else {
        slot.as_mut().unwrap().reset_isolate_for_task();
    }
    let vm = slot.as_mut().unwrap();
    #[cfg(feature = "bindings")]
    for &effect in shared
        .effects
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
    {
        // A reused isolate has them already.
        let _ = vm.bindings_mut().install(effect);
    }
    let tiers = shared
        .native
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    vm.adopt_native(&tiers);
    Ok(vm)
}

#[allow(clippy::too_many_arguments)]
fn execute_task_on_isolate(
    shared: &PoolShared,
    slot: &mut Option<Box<Vm>>,
    program: &Arc<Program>,
    fn_id: FnId,
    args: Vec<PortableValue>,
    cancel: Arc<StopFlag>,
    limits: Limits,
    count_hits: bool,
    random: i64,
    output: &mut String,
) -> (Result<PortableValue, TaskFailure>, bool, Option<Vec<Vec<u32>>>) {
    let vm = match ensure_isolate(shared, slot, program, limits) {
        Ok(vm) => vm,
        Err(e) => return (Err(format!("failed: {e}").into()), false, None),
    };
    vm.set_cancel_token(cancel.clone());
    if count_hits {
        vm.enable_counters();
        vm.reset_counters();
    } else {
        vm.disable_counters();
    }
    let mut vm_args = Vec::with_capacity(args.len());
    for a in args {
        match a.into_heap(vm.heap_mut()) {
            Ok(v) => vm_args.push(v),
            Err(e) => return (Err(format!("failed: {e}").into()), false, None),
        }
    }
    vm.heap_mut().seed_random(random);
    let call_res = vm.call_worker_fn(fn_id, &vm_args);
    *output = vm.take_output();
    let was_cancelled = cancel.is_cancelled();
    let pc_hits = if count_hits {
        vm.snapshot_pc_hits()
    } else {
        None
    };
    let result = match call_res {
        Ok(val) => match PortableValue::extract_from_worker(vm.heap_mut(), &val) {
            Ok(pv) => (Ok(pv), false, pc_hits),
            Err(Trap::ExpectedReference) => {
                let why = "failed: its result holds a function or something open, such as a connection, and only values leave a thread";
                (Err(why.to_owned().into()), false, pc_hits)
            }
            Err(e) => (
                Err(format!("failed: its result can't be handed over, {e}").into()),
                false,
                pc_hits,
            ),
        },
        Err(_) if was_cancelled => (Err("cancelled".to_owned().into()), true, pc_hits),
        Err(e) => {
            let why = match vm.fault() {
                Some(fault) => {
                    let failure = vm.failure(&fault.reason, fault.site);
                    let text = format!("failed at {}:{}: {}", failure.file, failure.line, fault.reason);
                    TaskFailure { text, failure: Some(failure.into()) }
                }
                None => format!("failed: {e}").into(),
            };
            (Err(why), false, pc_hits)
        }
    };
    vm.reset_isolate_for_task();
    result
}

#[allow(clippy::too_many_arguments)]
fn run_par_chunk_on_isolate(
    shared: &PoolShared,
    slot: &mut Option<Box<Vm>>,
    program: &Arc<Program>,
    fn_id: FnId,
    items: &[PortableValue],
    range: std::ops::Range<usize>,
    tick_seed: u64,
    loop_id: u64,
    limits: Limits,
) -> Part {
    let Ok(vm) = ensure_isolate(shared, slot, program, limits) else {
        return (Err(None), String::new());
    };
    let results = run_par_chunk(vm, fn_id, items, range, tick_seed, loop_id);
    let output = vm.take_output();
    vm.reset_isolate_for_task();
    (results, output)
}

fn run_par_chunk(
    vm: &mut Vm,
    fn_id: FnId,
    items: &[PortableValue],
    range: std::ops::Range<usize>,
    tick_seed: u64,
    loop_id: u64,
) -> Result<Vec<PortableValue>, Option<Reason>> {
    let mut results = Vec::with_capacity(range.len());
    for idx in range {
        // Counter-based deterministic per-element RNG seed (bit-identical across 1/4/16 threads!).
        let elem_seed = par_random_u64(tick_seed, loop_id, idx as u64);
        vm.heap_mut().seed_random(elem_seed as i64);
        let arg = items[idx]
            .clone()
            .into_heap(vm.heap_mut())
            .map_err(|_| None)?;
        let val = vm
            .call_worker_fn(fn_id, &[arg])
            .map_err(|_| vm.fault().map(|f| f.reason.clone()))?;
        let out = PortableValue::extract_from_worker(vm.heap_mut(), &val).map_err(|_| None)?;
        results.push(out);
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_that_ends_at_once_wakes_its_workers() {
        // The orders they can meet in are all in `tests/waiting.rs`. Here they are real threads.
        for _ in 0..50 {
            drop(WorkerPool::new(2));
        }
    }

    #[test]
    fn a_task_that_breaks_its_worker_is_reported() {
        let source = "func main() { }";
        let module = hidl_compiler::Module {
            path: "a.hor",
            source,
        };
        let program = hidl_compiler::try_compile(&[module], hidl_compiler::Profile::Dev).unwrap();
        let (program, pool) = (Arc::new(program), WorkerPool::new(1));
        // There is no such function, and the machine relies on its caller for that.
        for spawn_seq in 0..2 {
            let id = TaskId {
                spawn_tick: 1,
                spawn_seq,
            };
            pool.submit(
                id,
                program.clone(),
                FnId(u32::MAX),
                vec![],
                Arc::default(),
                Limits::default(),
                false,
                0,
            );
        }
        let mut heard = 0;
        let started = std::time::Instant::now();
        while heard < 2 {
            for completion in pool.drain_completions() {
                assert_eq!(
                    completion.outcome.unwrap_err().text,
                    "failed: HIDL itself broke down in it"
                );
                heard += 1;
            }
            assert!(started.elapsed().as_secs() < 30, "nobody heard of it");
            thread::sleep(Duration::from_millis(1));
        }
    }
}
