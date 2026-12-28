use super::*;
use std::{collections::VecDeque, time::Duration};

const FRAME_TIMER: u32 = 1;
const DURATION_TIMER: u32 = 2;
/// How much of the `pc` of a timer tells its kind. Zero is a token of the host.
const KIND_BITS: u32 = 2;

/// The kind and the key of a timer somebody waits for.
pub(super) type Place = (u32, u64, u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimerDelay {
    Frames(u64),
    Time(Duration),
}

/// Who waits for which moment, in the order of the moments and then of the waits.
/// Routines that wait for the same frame are next to each other, so coming and
/// going is at an end of a queue, however many there are.
#[derive(Clone, Default)]
pub(super) struct Queue(BTreeMap<u64, VecDeque<(u64, Handle<Coroutine>)>>);
impl Queue {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
    /// `seq` is above every one before.
    fn insert(&mut self, deadline: u64, seq: u64, handle: Handle<Coroutine>) {
        self.0.entry(deadline).or_default().push_back((seq, handle));
    }
    fn remove(&mut self, deadline: u64, seq: u64) {
        let Some(waiting) = self.0.get_mut(&deadline) else {
            return;
        };
        if let Ok(at) = waiting.binary_search_by_key(&seq, |w| w.0) {
            waiting.remove(at);
        }
        if waiting.is_empty() {
            self.0.remove(&deadline);
        }
    }
    fn due(&self, now: u64) -> impl Iterator<Item = Handle<Coroutine>> + '_ {
        self.0
            .range(..=now)
            .flat_map(|(_, waiting)| waiting.iter().map(|w| w.1))
    }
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
        self.timer_at(kind, deadline.ok_or(Reason::Invalid)?).map(Value::Coroutine)
    }

    /// A time that is over when this much of it has passed.
    pub(super) fn timer_for(&mut self, left: TimerDelay) -> Result<Handle<Coroutine>> {
        match left {
            TimerDelay::Frames(frames) => self.timer_at(FRAME_TIMER, self.timer_frames.saturating_add(frames)),
            TimerDelay::Time(time) => {
                let nanos = u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
                self.timer_at(DURATION_TIMER, self.timer_nanos.saturating_add(nanos))
            }
        }
    }

    fn timer_at(&mut self, kind: u32, deadline: u64) -> Result<Handle<Coroutine>> {
        // Version zero identifies an awaitable. The deadline is in the numbers a
        // timer has no other use for, so that it needs no storage of its own and
        // nobody has to look it up. The last one is 146 years away.
        let deadline = deadline.min(u64::MAX >> KIND_BITS);
        Ok(self.heap.alloc_coroutine(CoroutineData {
            function: deadline as u32,
            version: 0,
            pc: (deadline >> 32 << KIND_BITS) as u32 | kind,
            stack: Vec::new(),
        })?)
    }

    /// The kind and the deadline, if this is a timer.
    fn deadline(&self, waiting: Handle<Coroutine>) -> Host<Option<(u32, u64)>> {
        let token = self.heap.coroutine(waiting)?;
        let kind = token.pc & ((1 << KIND_BITS) - 1);
        if token.version != 0 || kind == 0 {
            return Ok(None);
        }
        let high = u64::from(token.pc >> KIND_BITS);
        Ok(Some((kind, high << 32 | u64::from(token.function))))
    }

    pub(super) fn join_timers(
        &mut self,
        handle: Handle<Coroutine>,
        waiting: Handle<Coroutine>,
    ) -> Option<Place> {
        let (kind, deadline) = self.deadline(waiting).ok()??;
        let seq = self.timer_seq;
        self.timer_seq = seq + 1;
        self.timers(kind).insert(deadline, seq, handle);
        Some((kind, deadline, seq))
    }

    pub(super) fn leave_timers(&mut self, (kind, deadline, seq): Place) {
        self.timers(kind).remove(deadline, seq);
    }

    fn timers(&mut self, kind: u32) -> &mut Queue {
        if kind == FRAME_TIMER {
            &mut self.frame_timers
        } else {
            &mut self.duration_timers
        }
    }

    pub(super) fn remaining_timer(&self, waiting: Handle<Coroutine>) -> Host<Option<TimerDelay>> {
        let Some((kind, deadline)) = self.deadline(waiting)? else {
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
        // The scripts wait, so none of them starts calls without an end. A program on its own may stay in one tick for long.
        self.concurrency.calls.time_goes_on();
        self.timer_frames = self.timer_frames.saturating_add(frames);
        self.timer_nanos = self
            .timer_nanos
            .saturating_add(u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX));
        Ok(())
    }

    /// How long until the first time is over that somebody waits for.
    pub(super) fn until_next_timer(&self) -> Option<Duration> {
        let first = self.duration_timers.0.keys().next()?;
        Some(Duration::from_nanos(first.saturating_sub(self.timer_nanos)))
    }

    /// How far the clock of the simulation is, by its time or by its frames of a sixtieth of a second, whichever is more.
    pub fn clock(&self) -> Duration {
        const FRAME: u64 = 16_666_667;
        Duration::from_nanos(self.timer_nanos.max(self.timer_frames.saturating_mul(FRAME)))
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
        self.frame_timers
            .due(self.timer_frames)
            .chain(self.duration_timers.due(self.timer_nanos))
    }

    /// Discard a suspended stack. Its awaitable can still be shared with other waiters.
    pub fn cancel_suspension(&mut self, handle: Handle<Coroutine>) -> Host<()> {
        let index = self.suspension(handle).ok_or(Trap::StaleHandle)?;
        self.heap.release(&Value::Coroutine(handle))?;
        let timer = self.suspended.swap_remove(index).timer;
        self.suspension_moved(index);
        if let Some(timer) = timer {
            self.leave_timers(timer);
        }
        Ok(())
    }
}
