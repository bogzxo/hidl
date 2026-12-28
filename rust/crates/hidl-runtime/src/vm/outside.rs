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

/// Whoever knows what came from outside.
#[derive(Clone)]
pub struct Outside {
    /// Goes on with those that wait, and gives whether there was one. The `bool` says that a round begins: what comes later than
    /// that waits for the next one.
    pub deliver: fn(&mut Vm, bool) -> Host<bool>,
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

    /// Goes on with one that waited, or says why nothing came. Fails only where the machine stands still, as in a debugger.
    pub fn give(&mut self, waiter: Handle<Coroutine>, given: std::result::Result<Value, String>) -> Host<()> {
        let ended = match given {
            Ok(value) => self.resume(waiter, value),
            Err(why) => self.complete(waiter, Err(Reason::FailedAwait(why.into()))),
        };
        match ended {
            Err(trap) if self.status != Status::Ready => Err(trap),
            _ => Ok(()),
        }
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

    pub(super) fn ask_outside(&mut self, begins: bool) -> Host<bool> {
        let deliver = self.outside.as_ref().map(|outside| outside.deliver);
        deliver.map_or(Ok(false), |deliver| deliver(self, begins))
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
