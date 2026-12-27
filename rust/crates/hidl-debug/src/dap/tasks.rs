//! Driving `await` inside a debug session, and collecting what `thread func`
//! tasks executed on worker threads.
use super::*;
use hidl_runtime::{Coroutine, Handle, vm::TimerDelay};
use std::time::Duration;
use web_time::Instant;

/// How long a silent re-execution waits for one task before giving up.
const REPLAY_WAIT_LIMIT: Duration = Duration::from_secs(30);

/// An entry blocked on `await`.
#[derive(Clone, Copy)]
pub(super) struct Wait {
    handle: Handle<Coroutine>,
    /// Frame depth at the `await`, for stepping over it.
    pub(super) depth: usize,
    started: Instant,
    /// When the clocks of a standalone session last moved.
    since: Instant,
}

impl Adapter {
    /// Take over a suspended entry. False when only the host could resume it,
    /// which leaves the caller to report the suspension.
    pub(super) fn suspend_on(&mut self, handle: Handle<Coroutine>) -> bool {
        // A host-driven session owns its timers; tasks need no host.
        let timer = matches!(self.tick, Tick::Once)
            && matches!(self.vm().timer_delay(handle), Ok(Some(_)));
        if !timer && !self.vm().awaits_task(handle) && !self.vm().has_started() {
            return false;
        }
        self.waiting = Some(Wait {
            handle,
            depth: self.vm().suspended_depth(handle).unwrap_or(1),
            started: Instant::now(),
            since: Instant::now(),
        });
        true
    }

    /// Resume the awaiting entry if what it waits for is ready. The result is
    /// the next boundary.
    pub(super) fn poll_wait(&mut self) {
        let Some(mut wait) = self.waiting else {
            return;
        };
        let standalone = matches!(self.tick, Tick::Once);
        let skips = self.skips_waits;
        let vm = &mut self.target.vm;
        let resumed = if vm.awaits_task(wait.handle) || vm.has_started() {
            if standalone {
                vm.poll_task_waiter_unhosted(wait.handle, &mut wait.since).and_then(|resumed| {
                    if skips && resumed.is_none() && !vm.skip_to_started()? {
                        std::thread::sleep(Duration::from_micros(200));
                    }
                    Ok(resumed)
                })
            } else {
                vm.poll_task_waiter(wait.handle)
            }
        } else {
            vm.timer_delay(wait.handle).and_then(|delay| {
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
                Ok(Some(vm.resume(wait.handle, V::Null)))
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
                self.beside = (error == Trap::DebugStop).then_some(wait);
                self.waiting = None;
                self.boundary(Err(error));
            }
        }
    }

    /// Whether what ended was a call that was started beside an entry that still waits.
    pub(super) fn was_beside(&mut self, result: &std::result::Result<V, Trap>) -> bool {
        if matches!(result, Err(Trap::DebugStop | Trap::Fault)) {
            return false;
        }
        let Some(wait) = self.beside.take() else { return false };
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
        if let Some(wait) = self.waiting.take().or(self.beside.take()) {
            let _ = self.target.vm.cancel_suspension(wait.handle);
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
