//! Failures of tasks that nobody awaits. A script that awaits the task gets the
//! failure there. One that never does would leave it without a word.
use super::*;
use crate::task::{TaskCombinator, TaskId, TaskRecord, TaskStatus};

/// How many ticks a script may take until it awaits a task that failed.
const PATIENCE: u64 = 60;
/// More failures than this at once say nothing new.
const MOST: usize = 256;

#[derive(Default)]
pub(super) struct Unheard {
    failures: Vec<Failure>,
    /// Tasks whose failure somebody has heard of before it was delivered. It isn't noted any more then.
    heard: Vec<TaskId>,
}

struct Failure {
    task: TaskId,
    tick: u64,
    why: String,
}

impl Unheard {
    pub(super) fn add(&mut self, task: TaskId, tick: u64, why: &str) {
        if let Some(at) = self.heard.iter().position(|heard| *heard == task) {
            self.heard.swap_remove(at);
            return;
        }
        if self.failures.len() < MOST {
            let why = why.to_owned();
            self.failures.push(Failure { task, tick, why });
        }
    }
}

fn parts(task: &TaskRecord) -> &[TaskId] {
    match &task.combinator {
        Some(TaskCombinator::All(parts) | TaskCombinator::Race(parts)) => parts,
        _ => &[],
    }
}

impl Vm {
    /// A script awaits the finished `task`, and learns there what became of it. A host says so too, if it has told somebody why the
    /// task failed.
    pub fn heard(&mut self, task: TaskId) {
        let state = &mut self.concurrency;
        let (tasks, unheard) = (&state.tasks, &mut state.unheard);
        let Some(record) = tasks.get(&task) else {
            unheard.failures.retain(|failure| failure.task != task);
            return;
        };
        let parts = parts(record);
        if !unheard.failures.is_empty() {
            unheard.failures.retain(|failure| failure.task != task && !parts.contains(&failure.task));
        }
        // A call that fails before it waits is through at once, and is delivered with its tick.
        if matches!(record.status, TaskStatus::Failed(_)) {
            let is_open = |id: &TaskId| {
                tasks.get(id).is_some_and(|task| !task.delivered && matches!(task.status, TaskStatus::Failed(_)))
            };
            unheard.heard.retain(&is_open);
            for id in std::iter::once(&task).chain(parts).filter(|id| is_open(id)) {
                if !unheard.heard.contains(id) {
                    unheard.heard.push(*id);
                }
            }
        }
    }

    /// Why tasks failed that no script has awaited for a second, each once, for
    /// a host to print. At the end of a run, `all` names the newer ones too.
    pub fn unheard_failures(&mut self, all: bool) -> Vec<String> {
        let state = &mut self.concurrency;
        if state.unheard.failures.is_empty() {
            return Vec::new();
        }
        // What waits for several tasks fails with them, and is a task itself.
        let awaited: Vec<TaskId> = state
            .tasks
            .values()
            .flat_map(|task| parts(task))
            .copied()
            .collect();
        let tick = state.current_tick;
        let old = state.unheard.failures.extract_if(.., |failure| {
            all || tick >= failure.tick.saturating_add(PATIENCE)
        });
        old.filter(|failure| !awaited.contains(&failure.task))
            .map(|failure| failure.why)
            .collect()
    }
}
