//! Driving `await` inside a debug session, and collecting what `thread func`
//! tasks executed on worker threads.
use super::*;
use hidl_runtime::{Coroutine, Handle, vm::{Status, TimerDelay}};
use std::time::Duration;
use web_time::Instant;

/// How long a silent re-execution waits for one task before giving up.
const REPLAY_WAIT_LIMIT: Duration = Duration::from_secs(30);

/// What an entry waits for.
#[derive(Clone, Copy)]
enum For {
    /// What stands behind an `await`.
    Task(Handle<Coroutine>),
    /// `main` is through and gave this number, and the program goes on for as long as it has a server.
    Clients(i64),
}

/// An entry blocked on `await`, or one that is through and has a server.
#[derive(Clone, Copy)]
pub(super) struct Wait {
    what: For,
    /// Frame depth at the `await`, for stepping over it.
    pub(super) depth: usize,
    started: Instant,
    /// When the clocks of a standalone session last moved.
    since: Instant,
    /// Since when a call beside it stands still in the debugger. That time counts for nobody who waits.
    stood: Option<Instant>,
}

impl Adapter {
    /// Take over a suspended entry. False when only the host could resume it,
    /// which leaves the caller to report the suspension.
    pub(super) fn suspend_on(&mut self, handle: Handle<Coroutine>) -> bool {
        // A host-driven session owns its timers; tasks need no host.
        let timer = matches!(self.tick, Tick::Once)
            && matches!(self.vm().timer_delay(handle), Ok(Some(_)));
        if !timer && !self.vm().awaits_task(handle) && !self.vm().has_started() && !self.vm().expects_outside() {
            return false;
        }
        self.waiting = Some(Wait {
            what: For::Task(handle),
            depth: self.vm().suspended_depth(handle).unwrap_or(1),
            started: Instant::now(),
            since: Instant::now(),
            stood: None,
        });
        true
    }

    /// `main` is through and gave `code`. Whether the program goes on all the same, as with `hidl run`. A test doesn't.
    pub(super) fn goes_on_serving(&mut self, code: i64) -> bool {
        let goes_on = matches!(self.tick, Tick::Once) && !self.stops.quiet && !self.skips_waits && self.vm().serves();
        if goes_on {
            let now = Instant::now();
            self.waiting = Some(Wait { what: For::Clients(code), depth: 1, started: now, since: now, stood: None });
        }
        goes_on
    }

    /// Notes that a program has a connection or a server. What went over those can't be taken back, so nothing is run again.
    pub(super) fn note_outside(&mut self) {
        if self.origin.is_some() && matches!(self.tick, Tick::Once) && self.vm().expects_outside() {
            self.origin = None;
            self.origin_error = Some("The program has a connection or a server, and data sent over the network can't be undone".into());
        }
    }

    /// Resume the awaiting entry if what it waits for is ready. The result is
    /// the next boundary.
    pub(super) fn poll_wait(&mut self) {
        let Some(mut wait) = self.waiting else {
            return;
        };
        let standalone = matches!(self.tick, Tick::Once);
        let skips = self.skips_waits;
        self.note_outside();
        let handle = match wait.what {
            For::Task(handle) => handle,
            For::Clients(code) => return self.serve(wait, code),
        };
        let vm = &mut self.target.vm;
        let resumed = if vm.awaits_task(handle) || vm.has_started() || vm.expects_outside() {
            if standalone {
                vm.poll_task_waiter_unhosted(handle, &mut wait.since).and_then(|resumed| {
                    if skips && resumed.is_none() && !vm.skip_to_started()? {
                        std::thread::sleep(Duration::from_micros(200));
                    }
                    Ok(resumed)
                })
            } else {
                vm.poll_task_waiter(handle)
            }
        } else {
            vm.timer_delay(handle).and_then(|delay| {
                // Those of a standalone script take their time, as in `hidl run`.
                let time = match delay {
                    Some(TimerDelay::Frames(n)) => Duration::from_secs_f64(n as f64 / 60.0),
                    Some(TimerDelay::Time(d)) => d,
                    None => Duration::ZERO,
                };
                // The clocks may have moved a part of it already, for a call that was started beside this one.
                if standalone && !skips && wait.since.elapsed() < time {
                    return Ok(None);
                }
                match delay {
                    Some(TimerDelay::Frames(n)) => vm.advance_timers(n, Duration::ZERO)?,
                    Some(TimerDelay::Time(d)) => vm.advance_timers(0, d)?,
                    None => {}
                }
                Ok(Some(vm.resume(handle, V::Null)))
            })
        };
        match resumed {
            Ok(None) => self.waiting = Some(wait),
            Ok(Some(result)) => {
                self.waiting = None;
                self.harvest_workers();
                self.boundary(result);
            }
            Err(error) => {
                // A call that was started beside this one stands still. This one goes on waiting behind it.
                self.beside = matches!(error, Trap::DebugStop | Trap::Fault).then_some(Wait { stood: Some(Instant::now()), ..wait });
                self.waiting = None;
                self.boundary(Err(error));
            }
        }
    }

    /// Has the windows of the program the thread while it waits. What is called from there stops at a breakpoint as any other call
    /// beside the one that waits. False if there is no window.
    pub(super) fn rest(&mut self) -> bool {
        let Some(mut launcher) = self.launcher.take() else { return false };
        let had = self.looking(None, |vm| launcher.rest(vm));
        self.launcher = Some(launcher);
        if had && self.vm().status() == Status::Paused {
            let stopped = if self.vm().fault().is_some() { Trap::Fault } else { Trap::DebugStop };
            self.beside = self.waiting.take().map(|wait| Wait { stood: Some(Instant::now()), ..wait });
            self.boundary(Err(stopped));
        } else if had {
            // As after a tick of a game: what nobody needs any more goes, and the budget of instructions begins again.
            let _ = self.target.vm.finish_tick();
            (self.stops.seen, self.stops.previous) = (None, None);
        }
        had
    }

    /// Has the servers answer what came, until there is none any more.
    fn serve(&mut self, mut wait: Wait, code: i64) {
        self.waiting = None;
        let vm = &mut self.target.vm;
        if !vm.serves() {
            return self.complete(code);
        }
        match vm.go_on_unhosted(&mut wait.since).and_then(|()| vm.finish_tick()) {
            Ok(_) => self.waiting = Some(wait),
            Err(error) => {
                self.beside = matches!(error, Trap::DebugStop | Trap::Fault).then_some(Wait { stood: Some(Instant::now()), ..wait });
                self.boundary(Err(error));
            }
        }
    }

    /// Whether what ended was a call that was started beside an entry that still waits.
    pub(super) fn was_beside(&mut self, result: &std::result::Result<V, Trap>) -> bool {
        match result {
            Err(Trap::DebugStop) => return false,
            // Where nobody wants to stop at a mistake it is only that call's, as without a debugger.
            Err(Trap::Fault) if self.errors.uncaught || self.beside.is_none() || !self.target.vm.fail_started() => return false,
            _ => {}
        }
        let Some(mut wait) = self.beside.take() else { return false };
        wait.since += wait.stood.take().map_or(Duration::ZERO, |stood| stood.elapsed());
        self.waiting = Some(wait);
        true
    }

    /// For silent re-execution, which has to finish the wait it is in: sleep a
    /// moment. False once the wait has lasted too long.
    pub(super) fn wait_briefly(&mut self) -> bool {
        let Some(wait) = self.waiting else {
            return true;
        };
        std::thread::sleep(Duration::from_micros(200));
        wait.started.elapsed() < REPLAY_WAIT_LIMIT
    }

    /// Drop the suspended entry, when the session abandons or replaces it.
    pub(super) fn cancel_wait(&mut self) {
        if let Some(Wait { what: For::Task(handle), .. }) = self.waiting.take().or(self.beside.take()) {
            let _ = self.target.vm.cancel_suspension(handle);
        }
    }

    /// Merge the lines worker tasks have run into the entry's totals.
    pub(super) fn harvest_workers(&mut self) {
        self.target.vm.collect_worker_telemetry();
        for line in self.target.vm.worker_line_execution_counts() {
            let total = self
                .worker_lines
                .entry((line.file, line.line as usize))
                .or_default();
            *total = (*total).max(line.executions);
        }
        for (function, calls, steps) in self.target.vm.worker_function_counts() {
            let row = self.worker_costs.entry(function.0).or_default();
            *row = (row.0.max(calls), row.1.max(steps));
        }
    }
}
