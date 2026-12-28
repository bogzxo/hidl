//! What comes from outside of the program when it wants to, such as a message over the network.
//!
//! A function of the host gives a script a token to wait for, [`Heap::alloc_token`]. Whoever knows what came is asked at the
//! start of each round in which the machine looks after its tasks, and goes on with those that wait. So nothing from outside is
//! ever there in the middle of a tick.
//!
//! A game can go back in time. What its scripts know of the outside goes back with them, and what came since then comes once more
//! while the ticks are played again. The outside itself doesn't go back. So nothing reaches it meanwhile, see [`Reach`].
use super::*;
use crate::{TaskFailure, TaskId, TaskStatus};
use std::any::Any;
use std::time::Duration;

/// A script that waits for something from outside, and what it gets for that or why there is nothing, see [`Vm::give`].
pub type Came = (Handle<Coroutine>, std::result::Result<Value, String>);

/// Whoever knows what came from outside.
#[derive(Clone)]
pub struct Outside {
    /// Who goes on next, if something came for anybody. The `bool` says that a round begins: what comes later than that waits for
    /// the next one.
    pub next: fn(&mut Vm, bool) -> Option<Came>,
    /// Starts what comes without anybody waiting for it, as the handler of a server, and gives whether there was something.
    pub starts: fn(&mut Vm) -> Host<bool>,
    /// Whether something may come that the program has asked for, as with a connection or a server.
    pub expects: fn(&Vm) -> bool,
    /// Whether the program goes on though its `main` is through, as one with a server does.
    pub serves: fn(&Vm) -> bool,
    /// What the scripts know of it now, for a [`Checkpoint`].
    pub keep: fn(&Vm) -> Rc<dyn Any>,
    /// The machine is back where [`Self::keep`] gave this.
    pub back: fn(&mut Vm, &dyn Any),
    /// Is dropped with the machine.
    pub guard: Rc<dyn Any>,
}

/// How far what a script does goes. A function of the host with an effect asks for it, see [`Heap::reach`]. Whoever plays a tick
/// again says so with [`Vm::set_reach`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// To the world outside, as always.
    #[default]
    Outside,
    /// Only to what the machine knows. It plays a tick again whose effects have reached the outside the first time.
    Machine,
    /// Nowhere. The machine only answers a question about another one, which stays as it is.
    Nowhere,
}

/// Who waits for a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiter {
    /// Nobody any more. The task that waited was stopped, or its time was over.
    Gone,
    /// It is paused. What it waits for has to be kept.
    Paused,
    There(Handle<Coroutine>),
}

impl Heap {
    pub fn how_far(&self) -> Reach {
        self.reach
    }
    /// Whether a function of the host may give a token in place of what it gives. Where nobody would go on with the script, as in
    /// a `thread func` and outside of every function, it has to be through when it comes back.
    pub fn can_wait(&self) -> bool {
        self.can_wait && self.reach == Reach::Outside
    }
    /// Something that a script can wait for until [`Vm::give`].
    pub fn alloc_token(&mut self) -> Host<Handle<Coroutine>> {
        self.alloc_coroutine(CoroutineData { function: u32::MAX, version: 0, pc: 0, stack: vec![] })
    }
}

impl Vm {
    /// Has `outside` asked from now on. There is one for each machine.
    pub fn set_outside(&mut self, outside: Outside) {
        self.outside = Some(outside);
        self.heap.reach = Reach::Outside;
        self.heap.can_wait = true;
    }

    /// Says whether a script can wait for something from outside now, and gives what was so before. Whoever calls one and needs
    /// what it gives at once says no, see [`Heap::can_wait`].
    pub fn set_can_wait(&mut self, can: bool) -> bool {
        std::mem::replace(&mut self.heap.can_wait, can)
    }

    /// Gives how far it went before. Going back in time changes nothing about it.
    pub fn set_reach(&mut self, reach: Reach) -> Reach {
        std::mem::replace(&mut self.heap.reach, reach)
    }

    /// Whether somebody waits for this token.
    pub fn waiter_of(&self, token: Handle<Coroutine>) -> Waiter {
        let waits = self.suspension_with(token, |one| one.waiting == token);
        match waits.map(|at| &self.suspended[at]) {
            None => Waiter::Gone,
            Some(one) if self.waits_paused(one.handle) => Waiter::Paused,
            Some(one) => Waiter::There(one.handle),
        }
    }

    /// Goes on with one that waited, or says why nothing came.
    pub fn give(&mut self, (waiter, given): Came) -> Host<Value> {
        match given {
            Ok(value) => self.resume(waiter, value),
            Err(why) => self.complete(waiter, Err(Reason::FailedAwait(why.into()))),
        }
    }

    /// Who goes on next with something from outside, for a host that goes on with its scripts itself and knows whose they are. It
    /// asks where it looks after its tasks, with `begins` once in each tick, and calls [`Self::give`] until there is none.
    ///
    /// Such a host has no server. Only [`Self::drain_completed_tasks`] starts the handlers of one.
    pub fn next_from_outside(&mut self, begins: bool) -> Option<Came> {
        let next = self.outside.as_ref()?.next;
        next(self, begins)
    }

    /// Calls a function beside everything else, as the call of an `async func` is. It may wait. What it gives is in
    /// [`Self::take_started`] once it is through.
    pub fn start(&mut self, name: &str, function: Handle<Closure>, args: &[Value]) -> std::result::Result<TaskId, String> {
        let (task, _) = self.apart(name, apart::State::Runs).map_err(|why| why.to_string())?;
        self.concurrency.calls.kept.insert(task);
        let around = std::mem::replace(&mut self.concurrency.calls.now, Some(task));
        let out = self.call_closure(function, args);
        let _ = self.concluded(out);
        if self.status == Status::Ready {
            self.concurrency.calls.now = around;
        }
        Ok(task)
    }

    /// What a call of [`Self::start`] gave, or why it gave nothing. `None` while it goes on. It can be asked for once. A failure
    /// is still among the [`Self::unheard_failures`], as no script has heard of it.
    pub fn take_started(&mut self, task: TaskId) -> Option<std::result::Result<Value, TaskFailure>> {
        if self.concurrency.tasks.get(&task).is_some_and(|task| matches!(task.status, TaskStatus::Running)) {
            return None;
        }
        self.concurrency.calls.kept.remove(&task);
        Some(match self.value_of(task) {
            Ok(Some(value)) => Ok(value),
            Ok(None) => Err(self.why_failed(task)),
            Err(trap) => Err(trap.to_string().into()),
        })
    }

    /// Whether somebody waits for something that has no time and is no task.
    pub(super) fn waits_for_outside(&self) -> bool {
        self.expects_outside() && self.suspended.iter().any(|one| one.timer.is_none() && !self.awaits_task(one.handle))
    }

    /// Goes on with everybody for whom something came, and gives whether there was one. What `watched` gave comes with it, and
    /// nobody goes on after that one until the next time. Fails only where the machine stands still, as in a debugger.
    pub(super) fn ask_outside(&mut self, mut begins: bool, watched: Option<Handle<Coroutine>>) -> Host<(bool, Option<Host<Value>>)> {
        let mut any = false;
        while let Some(came) = self.next_from_outside(std::mem::take(&mut begins)) {
            any = true;
            let is_watched = watched == Some(came.0);
            match self.give(came) {
                given if is_watched => return Ok((true, Some(given))),
                Err(trap) if self.status != Status::Ready => return Err(trap),
                _ => {}
            }
        }
        let starts = self.outside.as_ref().map(|outside| outside.starts);
        Ok((starts.map_or(Ok(false), |starts| starts(self))? || any, None))
    }

    /// Whether something may come from outside that the program has asked for. Whoever runs it looks after its tasks as long as
    /// this is so.
    pub fn expects_outside(&self) -> bool {
        self.outside.as_ref().is_some_and(|outside| (outside.expects)(self))
    }

    /// Whether the program goes on though its `main` is through.
    pub fn serves(&self) -> bool {
        self.outside.as_ref().is_some_and(|outside| (outside.serves)(self))
    }

    /// Fails if the machine stands still, with the reason. For whoever has started something that didn't get through.
    pub fn is_ready(&self) -> Host<()> {
        match self.status {
            Status::Ready => Ok(()),
            _ if self.fault.is_some() => Err(Trap::Fault),
            #[cfg(feature = "debugger")]
            _ => Err(Trap::DebugStop),
            #[cfg(not(feature = "debugger"))]
            _ => Err(Trap::Busy),
        }
    }

    /// How long nothing happens in here by itself. `None` while a worker is at work, as nobody knows when it is through.
    pub fn quiet_for(&self) -> Option<Duration> {
        match self.concurrency.in_flight {
            0 => Some(self.next_time().map_or(Duration::MAX, |(nanos, _)| Duration::from_nanos(nanos))),
            _ => None,
        }
    }
}
