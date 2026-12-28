//! Failures of tasks that nobody awaits. A script that awaits the task gets the
//! failure there. One that never does would leave it without a word.
use super::*;
use crate::task::{TaskCombinator, TaskId, TaskRecord};

/// How many ticks a script may take until it awaits a task that failed.
const PATIENCE: u64 = 60;
/// More failures than this at once say nothing new.
const MOST: usize = 256;

#[derive(Default)]
pub(super) struct Unheard(Vec<Failure>);

struct Failure {
    task: TaskId,
    tick: u64,
    why: String,
}

impl Unheard {
    pub(super) fn add(&mut self, task: TaskId, tick: u64, why: &str) {
        if self.0.len() < MOST {
            let why = why.to_owned();
            self.0.push(Failure { task, tick, why });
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
        if !state.unheard.0.is_empty() {
            let parts = state.tasks.get(&task).map_or(&[][..], |task| parts(task));
            let told = |id: &TaskId| *id == task || parts.contains(id);
            state.unheard.0.retain(|failure| !told(&failure.task));
        }
    }

    /// Why tasks failed that no script has awaited for a second, each once, for
    /// a host to print. At the end of a run, `all` names the newer ones too.
    pub fn unheard_failures(&mut self, all: bool) -> Vec<String> {
        let state = &mut self.concurrency;
        if state.unheard.0.is_empty() {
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
        let old = state.unheard.0.extract_if(.., |failure| {
            all || tick >= failure.tick.saturating_add(PATIENCE)
        });
        old.filter(|failure| !awaited.contains(&failure.task))
            .map(|failure| failure.why)
            .collect()
    }
}
