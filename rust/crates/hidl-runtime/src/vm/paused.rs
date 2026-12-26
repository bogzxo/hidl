//! `task.paused = true`: a task stands still until somebody sets it to false again.
//!
//! What it waits for is kept. A time it waits for has as much left afterwards as it had, and a task it waits for may end
//! meanwhile, which it hears of when it goes on. What it began itself stands still with it, and so do the limits in there.
//! A limit around it runs on, and so does work on another core, which nobody can hold.
use super::{timers::Place, *};
use crate::{
    task::{TaskCombinator, TaskId},
    vm::timers::TimerDelay,
};

/// Why a task stands still, and what it has left.
#[derive(Clone, Default)]
pub(super) struct Pause {
    /// Somebody set it.
    own: bool,
    /// The tick and the time at which what it belongs to began to stand still.
    around: Option<(u64, u64)>,
    /// What is left of the time it waits for.
    left: Option<TimerDelay>,
}
impl Pause {
    fn stands(&self) -> bool {
        self.own || self.around.is_some()
    }
    pub(super) fn is_around(&self) -> bool {
        self.around.is_some()
    }
    pub(super) fn encode(&self, out: &mut crate::snapshot::Encoder) {
        out.tag(u8::from(self.own));
        let (tick, time) = self.around.map_or((u64::MAX, u64::MAX), |since| since);
        out.u64(tick);
        out.u64(time);
        let (kind, left) = match self.left {
            None => (0, 0),
            Some(TimerDelay::Frames(frames)) => (1, frames),
            Some(TimerDelay::Time(time)) => (2, u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)),
        };
        out.tag(kind);
        out.u64(left);
    }
}

impl Vm {
    /// `task.paused = …`. One that has ended stays as it is.
    pub(super) fn set_paused(&mut self, id: TaskId, paused: bool) -> Result<()> {
        let Some(task) = self.concurrency.tasks.get(&id).filter(|task| !task.is_done()) else { return Ok(()) };
        if task.descriptor.is_some() {
            return Err(Reason::Unfit(
                "A `thread func` runs on another core and can't be paused. Pause the `async func` that waits for it.".into(),
            ));
        }
        let before = self.stands_still(id);
        self.concurrency.calls.paused.entry(id).or_default().own = paused;
        self.settle_pause(id, before);
        Ok(())
    }

    /// What a script reads as `task.paused`: whether somebody set it. One that only stands still with what it belongs to
    /// says no.
    pub(super) fn is_paused(&self, id: TaskId) -> bool {
        self.concurrency.calls.paused.get(&id).is_some_and(|pause| pause.own)
    }

    /// Whether a task stands still, by itself or with what it belongs to. A host that moves something for a task asks before
    /// each step.
    pub fn stands_still(&self, id: TaskId) -> bool {
        self.concurrency.calls.paused.get(&id).is_some_and(Pause::stands)
    }

    /// Whether `waiter` belongs to a task that stands still.
    pub(super) fn waits_paused(&self, waiter: Handle<Coroutine>) -> bool {
        if self.concurrency.calls.paused.is_empty() {
            return false;
        }
        let task = self.suspension(waiter).and_then(|at| self.suspended[at].apart);
        task.is_some_and(|task| self.stands_still(task))
    }

    /// The call that ran waits again. If it was paused meanwhile, it stands still from here on.
    pub(super) fn pause_what_waits(&mut self, id: TaskId) {
        if self.stands_still(id) {
            self.hold_time(id);
            self.settle_parts(id, true);
        }
    }

    /// Brings a task and all that belongs to it in line with its pause. `before` is whether it stood still.
    fn settle_pause(&mut self, id: TaskId, before: bool) {
        let now = self.stands_still(id);
        if now != before {
            if now {
                self.hold_time(id);
            } else {
                self.release_time(id);
            }
            self.settle_parts(id, now);
        }
        let paused = &mut self.concurrency.calls.paused;
        if paused.get(&id).is_some_and(|pause| !pause.stands()) {
            paused.remove(&id);
        }
    }

    fn settle_parts(&mut self, id: TaskId, now: bool) {
        for part in self.parts_that_stand(id) {
            // A part of a `race` belongs to that and to who began it.
            if !now && self.concurrency.calls.paused.iter().any(|(&other, pause)| {
                other != id && pause.stands() && self.parts_that_stand(other).contains(&part)
            }) {
                continue;
            }
            let before = self.stands_still(part);
            let since = (self.current_tick(), self.timer_nanos);
            let pause = self.concurrency.calls.paused.entry(part).or_default();
            match (pause.around, now) {
                (None, true) => pause.around = Some(since),
                (Some((tick, time)), false) => {
                    pause.around = None;
                    if let Some(task) = self.concurrency.task_mut(&part) {
                        task.deadline_tick = task.deadline_tick.map(|end| end.saturating_add(since.0 - tick));
                        task.deadline_nanos = task.deadline_nanos.map(|end| end.saturating_add(since.1 - time));
                    }
                }
                _ => {}
            }
            self.settle_pause(part, before);
        }
    }

    /// What a task began itself, and what a `race` or an `all` puts together. Nothing that has ended, and no work of another
    /// core.
    fn parts_that_stand(&self, id: TaskId) -> Vec<TaskId> {
        let state = &self.concurrency;
        let made = state.calls.made_by(id).iter();
        let parts = state.tasks.get(&id).and_then(|task| task.combinator.as_ref());
        let parts = match parts {
            Some(TaskCombinator::All(parts) | TaskCombinator::Race(parts)) => parts.as_slice(),
            None => &[],
        };
        let is_open = |part: &&TaskId| state.tasks.get(part).is_some_and(|task| !task.is_done() && task.descriptor.is_none());
        made.chain(parts).filter(is_open).copied().collect()
    }

    /// Takes the time that a task waits for out of the row of those that come.
    fn hold_time(&mut self, id: TaskId) {
        let Some(at) = self.suspended.iter().position(|one| one.apart == Some(id)) else { return };
        let Some(timer) = self.suspended[at].timer.take() else { return };
        let left = self.remaining_timer(self.suspended[at].waiting).ok().flatten();
        self.leave_timers(timer);
        if let Some(pause) = self.concurrency.calls.paused.get_mut(&id) {
            pause.left = left;
        }
    }

    /// Lets it wait for as long as was left.
    fn release_time(&mut self, id: TaskId) {
        let left = self.concurrency.calls.paused.get_mut(&id).and_then(|pause| pause.left.take());
        let Some(at) = self.suspended.iter().position(|one| one.apart == Some(id)) else { return };
        let handle = self.suspended[at].handle;
        let place: Option<Place> = left.and_then(|left| {
            let waiting = self.timer_for(left).ok()?;
            self.suspended[at].waiting = waiting;
            self.join_timers(handle, waiting)
        });
        self.suspended[at].timer = place;
    }
}
