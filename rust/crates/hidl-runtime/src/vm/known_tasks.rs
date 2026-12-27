//! What a VM remembers of finished `thread func` tasks. After it goes back to
//! a [`Checkpoint`](super::Checkpoint), a task ends in the tick it ended in
//! the first time, however fast the workers are now, and its work is not done
//! again. A task that was started otherwise this time is a new one.
use super::*;
use crate::portable::PortableValue;
#[cfg(feature = "bindings")]
use crate::task::TaskDescriptor;
use crate::task::{TaskId, TaskRecord, TaskStatus};
use std::{cell::Cell, collections::BTreeMap};

/// For how many ticks a finished task is remembered.
const REMEMBERED: u64 = 1024;
/// How much memory their values may take. One that is forgotten is done again.
const REMEMBERED_BYTES: usize = 64 << 20;
/// Finished tasks nothing refers to are forgotten above this many.
const FEW: usize = 64;

/// The tasks a tick ended with, and who waits for them.
#[cfg(feature = "bindings")]
#[derive(Clone, Default)]
pub(super) struct SavedTasks {
    tasks: BTreeMap<TaskId, Arc<TaskRecord>>,
    waiters: Vec<(Handle<Coroutine>, TaskId)>,
    pub(super) calls: apart::Calls,
}

#[cfg(feature = "bindings")]
impl SavedTasks {
    pub(super) fn in_flight(&self) -> Vec<TaskDescriptor> {
        let tasks = self.tasks.values().filter(|task| !task.delivered);
        tasks.filter_map(|task| task.descriptor.clone()).collect()
    }
}

/// A task that ended, and the tick that brought its result.
type Ended = (u64, Arc<TaskRecord>);

#[derive(Default)]
pub(super) struct KnownTasks {
    /// Whether anybody can go back at all.
    wanted: Cell<bool>,
    past: BTreeMap<TaskId, Ended>,
    /// What the values of `past` and `future` take.
    bytes: usize,
    /// What had not ended yet where the VM went back to.
    future: BTreeMap<TaskId, Ended>,
    /// How many tasks there may be before the next look at what is left.
    room: usize,
}

fn computed(record: &TaskRecord) -> bool {
    matches!(
        record.status,
        TaskStatus::Completed(_) | TaskStatus::Failed(_)
    )
}
fn bytes((_, record): &Ended) -> usize {
    let args = record.descriptor.iter().flat_map(|work| &work.args);
    let result = match &record.status {
        TaskStatus::Completed(value) => Some(value),
        _ => None,
    };
    args.chain(result).map(PortableValue::approx_bytes).sum()
}
fn same_program(a: &Program, b: &Program) -> bool {
    let mut files = a.mir().files.values().zip(b.mir().files.values());
    std::ptr::eq(a, b)
        || (a.mir().files.len() == b.mir().files.len()
            && files.all(|(a, b)| a.path == b.path && a.text == b.text))
}

impl KnownTasks {
    pub(super) fn remember(&mut self, tick: u64, record: &Arc<TaskRecord>) {
        self.forget(record.id);
        if !self.wanted.get() || record.descriptor.is_none() {
            return;
        }
        let ended = (tick, record.clone());
        self.bytes += bytes(&ended);
        self.past.insert(record.id, ended);
        loop {
            let first = |known: &BTreeMap<TaskId, Ended>| {
                let first = known.first_key_value();
                first.map(|(&id, &(then, _))| (then, id))
            };
            let oldest = first(&self.past)
                .into_iter()
                .chain(first(&self.future))
                .min();
            match oldest {
                Some((then, id))
                    if then.saturating_add(REMEMBERED) < tick || self.bytes > REMEMBERED_BYTES =>
                {
                    self.forget(id)
                }
                _ => return,
            }
        }
    }
    fn forget(&mut self, id: TaskId) {
        for known in [&mut self.past, &mut self.future] {
            if let Some(ended) = known.remove(&id) {
                self.bytes -= bytes(&ended);
            }
        }
    }

    /// Whether `record`, which starts now, already has its result.
    pub(super) fn knows(&mut self, record: &TaskRecord) -> bool {
        let Some((_, then)) = self.future.get(&record.id) else {
            return false;
        };
        let (a, b) = (record.descriptor.as_ref(), then.descriptor.as_ref());
        let same = a.zip(b).is_some_and(|(a, b)| {
            let programs = record.program.as_deref().zip(then.program.as_deref());
            a.fn_id == b.fn_id
                && a.args == b.args
                && a.random == b.random
                && programs.is_some_and(|(a, b)| same_program(a, b))
        });
        if !same {
            self.forget(record.id);
            return false;
        }
        computed(then)
    }

    /// Whether [`Self::repeat`] gives this task its result, so that nobody works on it.
    pub(super) fn has_result(&self, id: &TaskId) -> bool {
        self.future.get(id).is_some_and(|(_, then)| computed(then))
    }

    /// Gives the tasks that ended up to this tick the first time what came of
    /// them.
    pub(super) fn repeat(&mut self, tick: u64, tasks: &mut BTreeMap<TaskId, Arc<TaskRecord>>) {
        if self.future.is_empty() {
            return;
        }
        for (id, record) in tasks {
            if let Some((at, then)) = self.future.get(id)
                && *at <= tick
                && computed(then)
                && matches!(record.status, TaskStatus::Running)
            {
                Arc::make_mut(record).status = then.status.clone();
            }
        }
    }

    /// Whether a result comes before the tick in which the task ended the first
    /// time. A task that did not get so far was stopped before its result.
    pub(super) fn is_early(&self, tick: u64, id: TaskId) -> bool {
        let then = self.future.get(&id);
        then.is_some_and(|(at, then)| tick < *at || (tick == *at && !computed(then)))
    }
}

impl Vm {
    #[cfg(feature = "bindings")]
    pub(super) fn save_tasks(&self) -> SavedTasks {
        self.concurrency.known.wanted.set(true);
        SavedTasks {
            tasks: self.concurrency.tasks.clone(),
            waiters: self.concurrency.due.iter().chain(&self.concurrency.task_waiters).copied().collect(),
            calls: self.concurrency.calls.clone(),
        }
    }

    #[cfg(feature = "bindings")]
    pub(super) fn load_tasks(&mut self, saved: &SavedTasks) {
        self.concurrency.tasks = saved.tasks.clone();
        self.concurrency.task_waiters = saved.waiters.clone();
        self.concurrency.calls = saved.calls.clone();
        for record in self.concurrency.tasks.values_mut() {
            if !record.delivered {
                // The machine it comes from stops its own work with the old one.
                Arc::make_mut(record).cancel = Arc::default();
            }
        }
    }

    /// Takes over what `from` knows of the time after this machine's.
    #[cfg(feature = "bindings")]
    pub(super) fn inherit_known_tasks(&mut self, from: &mut Vm) {
        let from = &mut from.concurrency;
        let known = std::mem::take(&mut from.known);
        let tasks = &self.concurrency.tasks;
        let (past, future) = known
            .past
            .into_iter()
            .chain(known.future)
            .partition(|(id, _)| tasks.get(id).is_some_and(|task| task.delivered));
        self.concurrency.known = KnownTasks {
            past,
            future,
            ..known
        };
        let tick = self.concurrency.current_tick;
        self.concurrency.recording = from.recording;
        self.concurrency.replay_log = std::mem::take(&mut from.replay_log);
        self.concurrency
            .replay_log
            .retain(|entry| entry.completion_tick <= tick);
        self.concurrency.replay_mode = from.replay_mode.take();
    }

    /// Does the work again of tasks that were under way, where nobody knows
    /// what came of it.
    #[cfg(feature = "bindings")]
    pub(super) fn restart_tasks(&mut self) {
        let tasks = self.concurrency.tasks.values();
        let running: Vec<_> = tasks
            .filter(|task| matches!(task.status, TaskStatus::Running))
            .filter(|task| task.descriptor.is_some())
            .cloned()
            .collect();
        for task in running {
            if !self.concurrency.known.knows(&task) {
                let args = task.descriptor.as_ref().map(|work| work.args.clone());
                self.submit_task(&task, args.unwrap_or_default());
            }
        }
    }

    /// Forgets the finished tasks that no script can ask about any more.
    pub(super) fn forget_tasks(&mut self) {
        let state = &mut self.concurrency;
        if state.tasks.len() <= state.known.room.max(FEW) {
            return;
        }
        let named = named_tasks(state, &self.heap);
        state
            .tasks
            .retain(|id, task| !task.delivered || named.contains(id));
        state.calls.forget(|id| state.tasks.contains_key(id));
        state.known.room = state.tasks.len() * 2;
    }

    /// Lets go of what finished calls gave, where no script can ask for it any more. The next collection takes it, so that
    /// a connection for example ends although its record is still here.
    pub(super) fn forget_results(&mut self) {
        let state = &mut self.concurrency;
        if state.calls.has_results() {
            let named = named_tasks(state, &self.heap);
            state.calls.forget_results(|id| named.contains(id));
        }
    }
}

/// The tasks that somebody can still ask about.
fn named_tasks(state: &super::concurrency::ConcurrencyState, heap: &crate::Heap) -> std::collections::BTreeSet<TaskId> {
    let waits = state.due.iter().chain(&state.task_waiters).map(|&(_, id)| id);
    let of_scripts = heap.tasks().map(|task| task.id);
    let mut named: std::collections::BTreeSet<TaskId> = waits.chain(of_scripts).chain(state.calls.kept.iter().copied()).collect();
    for task in state.tasks.values() {
        if let Some(crate::TaskCombinator::All(parts) | crate::TaskCombinator::Race(parts)) = &task.combinator {
            named.extend(parts);
        }
    }
    named
}
