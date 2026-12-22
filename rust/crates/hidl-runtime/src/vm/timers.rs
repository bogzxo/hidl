use super::*;
use std::time::Duration;

const FRAME_TIMER: u32 = 1;
const DURATION_TIMER: u32 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimerDelay {
    Frames(u64),
    Time(Duration),
}

impl TimerDelay {
    pub(super) fn elapsed(self) -> bool {
        match self {
            Self::Frames(frames) => frames == 0,
            Self::Time(duration) => duration.is_zero(),
        }
    }
}

impl Vm {
    pub(super) fn timer(&mut self, delay: Value) -> Result<Value> {
        let (kind, deadline) = match delay {
            Value::Frames(n) | Value::Int(n) if n >= 0 => {
                (FRAME_TIMER, self.timer_frames.checked_add(n as u64))
            }
            Value::Seconds(n) | Value::Milliseconds(n) => {
                let seconds = if matches!(delay, Value::Milliseconds(_)) {
                    n / 1000.0
                } else {
                    n
                };
                let duration = Duration::try_from_secs_f64(seconds).map_err(|_| Reason::Invalid)?;
                let nanos = u64::try_from(duration.as_nanos()).map_err(|_| Reason::Invalid)?;
                (DURATION_TIMER, self.timer_nanos.checked_add(nanos))
            }
            _ => return Err(Reason::Invalid),
        };
        // Version zero identifies an awaitable. Its PC distinguishes host tokens
        // from timers, and the 64-bit deadline is tracked in `timer_deadlines`
        // so creating a timer never allocates a `Vec` on the heap.
        let deadline = deadline.ok_or(Reason::Invalid)?;
        let handle = self.heap.alloc_coroutine(CoroutineData {
            function: u32::MAX,
            version: 0,
            pc: kind,
            stack: Vec::new(),
        })?;
        self.timer_deadlines
            .insert(handle.key.slot, (kind, deadline));
        Ok(Value::Coroutine(handle))
    }

    pub(super) fn timer_deadline_of(&self, waiting: Handle<Coroutine>) -> Host<Option<(u32, u64)>> {
        let token = self.heap.coroutine(waiting)?;
        if token.version != 0 || !matches!(token.pc, FRAME_TIMER | DURATION_TIMER) {
            return Ok(None);
        }
        if let Some(&(kind, deadline)) = self.timer_deadlines.get(&waiting.key.slot)
            && kind == token.pc
        {
            return Ok(Some((kind, deadline)));
        }
        let [Value::Int(deadline)] = token.stack.as_slice() else {
            return Err(Trap::StaleHandle);
        };
        Ok(Some((token.pc, *deadline as u64)))
    }

    pub(super) fn register_timer_waiter(
        &mut self,
        handle: Handle<Coroutine>,
        waiting: Handle<Coroutine>,
    ) {
        let Ok(Some((kind, deadline))) = self.timer_deadline_of(waiting) else {
            return;
        };
        let seq = self.timer_seq;
        self.timer_seq = seq.wrapping_add(1);
        if kind == FRAME_TIMER {
            self.frame_timers.insert((deadline, seq), handle);
        } else {
            self.duration_timers.insert((deadline, seq), handle);
        }
        self.timer_keys
            .insert(handle.key.slot, (kind, deadline, seq));
    }

    pub(super) fn unregister_timer_waiter(&mut self, handle: Handle<Coroutine>) {
        let Some((kind, deadline, seq)) = self.timer_keys.remove(&handle.key.slot) else {
            return;
        };
        if kind == FRAME_TIMER {
            self.frame_timers.remove(&(deadline, seq));
        } else {
            self.duration_timers.remove(&(deadline, seq));
        }
    }

    pub(super) fn remaining_timer(&self, waiting: Handle<Coroutine>) -> Host<Option<TimerDelay>> {
        let Some((kind, deadline)) = self.timer_deadline_of(waiting)? else {
            return Ok(None);
        };
        Ok(Some(if kind == FRAME_TIMER {
            TimerDelay::Frames(deadline.saturating_sub(self.timer_frames))
        } else {
            TimerDelay::Time(Duration::from_nanos(
                deadline.saturating_sub(self.timer_nanos),
            ))
        }))
    }

    /// Advance the simulation clock without consulting wall-clock time.
    pub fn advance_timers(&mut self, frames: u64, elapsed: Duration) -> Host<()> {
        self.ready()?;
        self.timer_frames = self.timer_frames.saturating_add(frames);
        self.timer_nanos = self
            .timer_nanos
            .saturating_add(u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX));
        Ok(())
    }

    /// Returns the remaining delay for a suspension waiting on a built-in timer.
    /// Host awaitables have no VM clock deadline.
    pub fn timer_delay(&self, suspension: Handle<Coroutine>) -> Host<Option<TimerDelay>> {
        let waiting = self.waiting_on(suspension).ok_or(Trap::StaleHandle)?;
        self.remaining_timer(waiting)
    }

    /// Finds timer waits ready for the host to resume with `Value::Null`.
    /// Runs in `O(1)` when no timer is due and `O(ready)` otherwise.
    pub fn ready_timers(&self) -> impl Iterator<Item = Handle<Coroutine>> + '_ {
        let frames = if self
            .frame_timers
            .first_key_value()
            .is_some_and(|(&(deadline, _), _)| deadline <= self.timer_frames)
        {
            Some(
                self.frame_timers
                    .range(..=(self.timer_frames, u64::MAX))
                    .map(|(_, &h)| h),
            )
        } else {
            None
        };
        let durations = if self
            .duration_timers
            .first_key_value()
            .is_some_and(|(&(deadline, _), _)| deadline <= self.timer_nanos)
        {
            Some(
                self.duration_timers
                    .range(..=(self.timer_nanos, u64::MAX))
                    .map(|(_, &h)| h),
            )
        } else {
            None
        };
        frames
            .into_iter()
            .flatten()
            .chain(durations.into_iter().flatten())
    }

    /// Discard a suspended stack. Its awaitable can still be shared with other waiters.
    pub fn cancel_suspension(&mut self, handle: Handle<Coroutine>) -> Host<()> {
        let index = self
            .suspended
            .iter()
            .position(|s| s.handle == handle)
            .ok_or(Trap::StaleHandle)?;
        self.heap.release(&Value::Coroutine(handle))?;
        self.suspended.remove(index);
        self.unregister_timer_waiter(handle);
        Ok(())
    }
}
