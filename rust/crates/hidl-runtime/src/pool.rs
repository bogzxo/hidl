//! GIL-free worker isolate pool with reusable `Vm` isolates, `< 1 ms` safepoint
//! cancellation, worker execution telemetry, and deterministic `par` chunking (C2, C5).

use crate::{
    Vm,
    portable::PortableValue,
    task::{PAR_CHUNK_SIZE, TaskId, par_random_u64},
    vm::{Limits, Reason, native::NativeTier},
};
use hidl_compiler::{Program, mir::FnId};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// Default worker thread count: `(available_parallelism - 3).max(2)`.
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
    pub outcome: Result<PortableValue, String>,
    pub cancelled: bool,
    /// Per-function, per-PC execution counts recorded inside the worker isolate.
    pub pc_hits: Option<Vec<Vec<u32>>>,
}

enum WorkItem {
    Task {
        task_id: TaskId,
        program: Arc<Program>,
        fn_id: FnId,
        args: Vec<PortableValue>,
        cancel: Arc<AtomicBool>,
        limits: Limits,
        count_hits: bool,
    },
    ParChunk {
        program: Arc<Program>,
        fn_id: FnId,
        items: Arc<[PortableValue]>,
        range: std::ops::Range<usize>,
        tick_seed: u64,
        loop_id: u64,
        limits: Limits,
        out: Arc<Mutex<Vec<(usize, Result<Vec<PortableValue>, Option<Reason>>)>>>,
        done: Arc<(Mutex<usize>, Condvar)>,
    },
}

struct PoolShared {
    queue: Mutex<VecDeque<WorkItem>>,
    wake: Condvar,
    completions: Mutex<Vec<WorkerCompletion>>,
    shutdown: AtomicBool,
    /// Optional host/test artificial delay per task (nanoseconds) for verifying
    /// deterministic tick-boundary replay under 10× slower workers.
    artificial_delay_ns: AtomicU64,
    /// Active worker tasks for DAP `threads` reporting: `(task_key, label)`.
    active: Mutex<Vec<(u64, String)>>,
    /// The host's stateless effects, installed in every isolate.
    #[cfg(feature = "bindings")]
    effects: Mutex<Vec<crate::bindings::Export>>,
    /// The compiled code of the machine that gives the work.
    native: Mutex<Vec<Arc<dyn NativeTier>>>,
}

/// Fixed-size pool of worker threads, each reusing its own private [`Vm`] isolate.
pub struct WorkerPool {
    threads: usize,
    shared: Arc<PoolShared>,
    handles: Vec<JoinHandle<()>>,
    /// The machine of the thread that gives the work, for its part of it.
    own: RefCell<Option<Box<Vm>>>,
}

impl WorkerPool {
    /// Create a worker pool with `threads.max(1)` worker OS threads.
    pub fn new(threads: usize) -> Self {
        let count = threads.max(1);
        let shared = Arc::new(PoolShared {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            completions: Mutex::new(Vec::new()),
            shutdown: AtomicBool::new(false),
            artificial_delay_ns: AtomicU64::new(0),
            active: Mutex::new(Vec::new()),
            #[cfg(feature = "bindings")]
            effects: Mutex::new(Vec::new()),
            native: Mutex::new(Vec::new()),
        });
        let mut handles = Vec::with_capacity(count);
        for worker_idx in 0..count {
            let shared = shared.clone();
            let handle = thread::Builder::new()
                .name(format!("hidl-worker-{worker_idx}"))
                .spawn(move || worker_loop(worker_idx, shared))
                .expect("spawn hidl worker thread");
            handles.push(handle);
        }
        Self {
            threads: count,
            shared,
            handles,
            own: RefCell::default(),
        }
    }

    pub fn with_default_threads() -> Self {
        Self::new(default_worker_threads())
    }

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
        cancel: Arc<AtomicBool>,
        limits: Limits,
        count_hits: bool,
    ) {
        let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(WorkItem::Task {
            task_id,
            program,
            fn_id,
            args,
            cancel,
            limits,
            count_hits,
        });
        drop(q);
        self.shared.wake.notify_one();
    }

    /// Drain all completions finished since the last call (non-blocking).
    pub fn drain_completions(&self) -> Vec<WorkerCompletion> {
        let mut c = self
            .shared
            .completions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *c)
    }

    /// Execute a `par map` / `par for` over `items` in fixed [`PAR_CHUNK_SIZE`] (256)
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
                let out = run_par_chunk_on_isolate(
                    &self.shared,
                    &mut isolate,
                    &program,
                    fn_id,
                    &shared_items,
                    start..end,
                    tick_seed,
                    loop_id,
                    limits,
                )?;
                results.extend(out);
            }
            return Ok(results);
        }

        let results_acc = Arc::new(Mutex::new(Vec::with_capacity(chunk_count)));
        let done = Arc::new((Mutex::new(0usize), Condvar::new()));

        // Dispatch all chunks except the last to the pool; run the last on the caller thread.
        let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        for chunk_idx in 0..chunk_count - 1 {
            let start = chunk_idx * PAR_CHUNK_SIZE;
            let end = (start + PAR_CHUNK_SIZE).min(total);
            q.push_back(WorkItem::ParChunk {
                program: program.clone(),
                fn_id,
                items: shared_items.clone(),
                range: start..end,
                tick_seed,
                loop_id,
                limits,
                out: results_acc.clone(),
                done: done.clone(),
            });
        }
        drop(q);
        self.shared.wake.notify_all();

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
        {
            let mut acc = results_acc.lock().unwrap_or_else(|e| e.into_inner());
            acc.push((last_start, last_res));
            let (count_lock, cv) = &*done;
            let mut c = count_lock.lock().unwrap_or_else(|e| e.into_inner());
            *c += 1;
            cv.notify_all();
        }

        // Wait for all chunks to finish.
        {
            let (count_lock, cv) = &*done;
            let mut c = count_lock.lock().unwrap_or_else(|e| e.into_inner());
            while *c < chunk_count {
                c = cv.wait(c).unwrap_or_else(|e| e.into_inner());
            }
        }

        // Reassemble strictly in ascending element index order (bit-identical across core counts!).
        let mut chunks = {
            let mut acc = results_acc.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *acc)
        };
        chunks.sort_by_key(|(start, _)| *start);
        let mut output = Vec::with_capacity(total);
        for (_, res) in chunks {
            output.extend(res?);
        }
        Ok(output)
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        {
            // A worker that just looked at the flag still holds the queue. Without
            // this lock it would go to sleep after the call that wakes it.
            let _queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            self.shared.shutdown.store(true, Ordering::Release);
        }
        self.shared.wake.notify_all();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

fn worker_loop(worker_idx: usize, shared: Arc<PoolShared>) {
    // Each worker OS thread lazily owns and reuses a private `Vm` isolate!
    let mut isolate: Option<Box<Vm>> = None;
    loop {
        let item = {
            let mut q = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(work) = q.pop_front() {
                    break Some(work);
                }
                if shared.shutdown.load(Ordering::Acquire) {
                    break None;
                }
                q = shared.wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(work) = item else {
            break;
        };
        match work {
            WorkItem::Task {
                task_id,
                program,
                fn_id,
                args,
                cancel,
                limits,
                count_hits,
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
                    while remaining > 0 && !cancel.load(Ordering::Relaxed) {
                        let step = remaining.min(500_000);
                        thread::sleep(Duration::from_nanos(step));
                        remaining = remaining.saturating_sub(step);
                    }
                }

                let (outcome, cancelled, pc_hits) = if cancel.load(Ordering::Relaxed) {
                    (Err("cancelled".into()), true, None)
                } else {
                    execute_task_on_isolate(
                        &shared,
                        &mut isolate,
                        &program,
                        fn_id,
                        args,
                        cancel,
                        limits,
                        count_hits,
                    )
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
                done,
            } => {
                let start = range.start;
                let res = run_par_chunk_on_isolate(
                    &shared,
                    &mut isolate,
                    &program,
                    fn_id,
                    &items,
                    range,
                    tick_seed,
                    loop_id,
                    limits,
                );
                {
                    let mut acc = out.lock().unwrap_or_else(|e| e.into_inner());
                    acc.push((start, res));
                }
                let (count_lock, cv) = &*done;
                let mut c = count_lock.lock().unwrap_or_else(|e| e.into_inner());
                *c += 1;
                cv.notify_all();
            }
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
        let mut vm = Vm::from_shared_arc(program.clone(), limits).map_err(|e| e.to_string())?;
        vm.mark_worker_isolate();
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
    cancel: Arc<AtomicBool>,
    limits: Limits,
    count_hits: bool,
) -> (Result<PortableValue, String>, bool, Option<Vec<Vec<u32>>>) {
    let vm = match ensure_isolate(shared, slot, program, limits) {
        Ok(vm) => vm,
        Err(e) => return (Err(format!("failed: {e}")), false, None),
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
            Err(e) => return (Err(format!("failed: {e}")), false, None),
        }
    }
    let call_res = vm.call_worker_fn(fn_id, &vm_args);
    let was_cancelled = cancel.load(Ordering::Relaxed);
    let pc_hits = if count_hits {
        vm.snapshot_pc_hits()
    } else {
        None
    };
    let result = match call_res {
        Ok(val) => match PortableValue::extract_from_worker(vm.heap_mut(), &val) {
            Ok(pv) => (Ok(pv), false, pc_hits),
            Err(e) => (
                Err(format!("failed: its result can't be handed over, {e}")),
                false,
                pc_hits,
            ),
        },
        Err(_) if was_cancelled => (Err("cancelled".into()), true, pc_hits),
        Err(e) => {
            let msg = vm
                .fault()
                .and_then(|f| {
                    let file = vm.program().mir().files.values().nth(f.site.file)?;
                    Some(format!("failed at {}:{}: {}", file.path, f.line, f.reason))
                })
                .unwrap_or_else(|| format!("failed: {e}"));
            (Err(msg), false, pc_hits)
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
) -> Result<Vec<PortableValue>, Option<Reason>> {
    let vm = ensure_isolate(shared, slot, program, limits).map_err(|_| None)?;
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
    vm.reset_isolate_for_task();
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_that_ends_at_once_wakes_its_workers() {
        for _ in 0..2000 {
            drop(WorkerPool::new(2));
        }
    }
}
