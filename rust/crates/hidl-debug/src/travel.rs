//! Host-driven time travel for DAP sessions (WP-5.4) and fix-and-resume
//! (WP-5.5, R2, R4, D7, D8, I2, I3, I10, I11).
//!
//! A host that runs one [`Pump`] entry per tick implements [`PumpHost`].
//! [`TimeTravel`] snapshots the host at every tick boundary into a bounded
//! ring, keeps the effect log, and services the client's time-travel
//! requests ([`Travel`]) by restoring a snapshot and re-executing ticks
//! with recorded effects. Engine state is part of the host snapshot, so
//! engine calls run for real on re-execution; only effects replay (I3).
//!
//! Host loop, one pump per session:
//!
//! ```text
//! match pump.state() {
//!     Idle     => travel.begin(&mut host)?,   // snapshot, then begin_tick
//!     Returned => travel.end(&mut host)?,     // end_tick, mark divergence
//!     Running  => forward(pump.poll(4096)?),
//!     Stopped  => {}                          // wait for the client
//!     _        => break,
//! }
//! // For every client packet: forward(pump.receive(packet)?), then
//! // if let Some(t) = pump.take_travel() { travel.service(&mut host, t)?; }
//! // and forward(pump.poll(0)?) to flush the resulting events.
//! ```
use crate::{
    dap::{Pump, State, Travel},
    recorder::{Recorder, Recording},
    reload,
    replay::mark_forks,
    ring::{Marker, MarkerKind, Pages, Retention, RingError, SnapshotRing},
};
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
use web_time::Instant;

/// A host that drives one DAP [`Pump`] entry per tick.
pub trait PumpHost {
    /// Host state at a tick boundary, including the pump's VM
    /// ([`Pump::vm_checkpoint`]) and any engine world.
    type Snapshot: Clone + Pages;
    fn pump(&mut self) -> &mut Pump;
    /// Snapshot the host at the current tick boundary (the pump is idle).
    fn capture(&mut self) -> Result<Self::Snapshot, String>;
    /// Restore the host. Restore the VM with [`Pump::restore_vm`] so the
    /// DAP session keeps its breakpoints.
    fn restore(&mut self, snapshot: &Self::Snapshot) -> Result<(), String>;
    /// Prepare the tick's arguments and call [`Pump::begin`] or
    /// [`Pump::begin_closure`]. Every external input goes through
    /// `recorder`. Do not poll here.
    fn begin_tick(&mut self, tick: u64, recorder: &Recorder) -> Result<(), String>;
    /// Consume [`Pump::result`], apply it to the host, then call
    /// [`Pump::finish_tick`].
    fn end_tick(&mut self, tick: u64, recorder: &Recorder) -> Result<(), String>;
    /// Called after fix-and-resume swapped code in, before the tick
    /// re-executes: re-resolve entry functions by name if the host keeps
    /// function ids.
    fn reloaded(&mut self, _report: &reload::Report) -> Result<(), String> {
        Ok(())
    }
}

/// A host snapshot plus the DAP hit counts at that boundary.
#[derive(Clone)]
pub struct Saved<S> {
    pub host: S,
    pub hits: BTreeMap<usize, u64>,
}

impl<S: Pages> Pages for Saved<S> {
    fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        self.host.visit_pages(visit)
    }
    fn private_bytes(&self) -> usize {
        self.host.private_bytes() + self.hits.len() * 2 * size_of::<u64>()
    }
}

/// Snapshot ring, effect log and time-travel service for one session.
pub struct TimeTravel<S> {
    ring: Rc<RefCell<SnapshotRing<Saved<S>>>>,
    recorder: Recorder,
}

const ALL: u64 = u64::MAX;

impl<S: Clone + Pages + 'static> TimeTravel<S> {
    /// `recorder` records the session's effects; usually
    /// `Recorder::recording(header)`.
    pub fn new(retention: Retention, recorder: Recorder) -> Result<Self, RingError> {
        Ok(Self {
            ring: Rc::new(RefCell::new(SnapshotRing::new(retention)?)),
            recorder,
        })
    }

    /// The recorder the host must route this tick's effects through. It is
    /// replaced after a rewind (it then replays the recorded future).
    pub fn recorder(&self) -> &Recorder {
        &self.recorder
    }

    pub fn ring(&self) -> std::cell::Ref<'_, SnapshotRing<Saved<S>>> {
        self.ring.borrow()
    }

    /// Let the pump delegate `stepBack`, `reverseContinue`,
    /// `hidl/jumpToTick` and `hidl/fixAndResume` to this controller, and
    /// answer `hidl/timeline` from its ring.
    pub fn attach(&self, pump: &mut Pump) {
        pump.attach_travel(self.ring.clone());
    }

    /// At an idle boundary: snapshot the host, then begin the tick.
    pub fn begin<H: PumpHost<Snapshot = S>>(&mut self, host: &mut H) -> Result<(), String> {
        if host.pump().state() != State::Idle {
            return Err("begin a tick only at an idle boundary".into());
        }
        let tick = host.pump().ticks();
        let started = Instant::now();
        let snapshot = host.capture()?;
        let hits = host.pump().hit_counts();
        let cost = started.elapsed();
        self.ring.borrow_mut().push(
            tick,
            self.recorder.position(),
            Saved {
                host: snapshot,
                hits,
            },
            cost,
        );
        self.recorder.set_tick(tick);
        self.recorder.set_step(0);
        host.begin_tick(tick, &self.recorder)
    }

    /// After the entry returned: end the tick and mark any divergence.
    pub fn end<H: PumpHost<Snapshot = S>>(&mut self, host: &mut H) -> Result<(), String> {
        if host.pump().state() != State::Returned {
            return Err("end a tick only after its entry returned".into());
        }
        let tick = host.pump().ticks();
        host.end_tick(tick, &self.recorder)?;
        if host.pump().state() != State::Idle || host.pump().ticks() != tick + 1 {
            return Err("end_tick must call Pump::finish_tick".into());
        }
        if let Some(e) = self.recorder.last_error() {
            return Err(e.to_string());
        }
        mark_forks(&self.recorder, &mut self.ring.borrow_mut());
        Ok(())
    }

    /// Perform one client request. Events (`stopped`, `continued`,
    /// `output`) are queued on the pump; flush them with `pump.poll(0)`.
    ///
    /// When a reverse request fails, the controller tries to return to the
    /// position it started from and reports the failure as an output event.
    pub fn service<H: PumpHost<Snapshot = S>>(
        &mut self,
        host: &mut H,
        travel: Travel,
    ) -> Result<(), String> {
        let timeline = Rc::new(self.recorder.timeline());
        let pump = host.pump();
        let origin = (pump.ticks(), pump.step(), pump.state());
        let faulted = pump.vm().fault().is_some();
        let result = match &travel {
            Travel::StepBack { tick, step } => self.reverse(host, &timeline, *tick, *step, false),
            Travel::ReverseContinue { tick, step } => {
                self.reverse(host, &timeline, *tick, *step, true)
            }
            Travel::Jump(tick) => self.jump(host, &timeline, *tick),
            Travel::Fix { path, source } => self.fix(host, &timeline, path, source),
        };
        if let Err(e) = &result {
            host.pump().emit(
                "output",
                json!({"category":"stderr","output":format!("Time travel failed: {e}\n")}),
            );
            let (tick, step, state) = origin;
            let pump = host.pump();
            let now = (pump.ticks(), pump.step(), pump.state());
            if state == State::Stopped && now != origin {
                let reason = if faulted { "exception" } else { "pause" };
                self.land(host, &timeline, tick, step, reason)?;
            }
        }
        result
    }

    /// Restore the retained boundary at or before `tick` and return a
    /// recorder that continues the timeline from there.
    fn restore_to<H: PumpHost<Snapshot = S>>(
        &mut self,
        host: &mut H,
        timeline: &Rc<Recording>,
        tick: u64,
    ) -> Result<(u64, Recorder), String> {
        let (from, effects, saved) = {
            let ring = self.ring.borrow();
            let entry = ring
                .at_or_before(tick)
                .ok_or_else(|| format!("no retained snapshot at or before tick {tick}"))?;
            (entry.tick, entry.effects, entry.snapshot.clone())
        };
        host.restore(&saved.host)?;
        if host.pump().state() != State::Idle {
            return Err("PumpHost::restore must restore the VM with Pump::restore_vm".into());
        }
        host.pump().set_position(from, &saved.hits);
        let recorder =
            Recorder::fork_from(timeline.clone(), effects, from).map_err(|e| e.to_string())?;
        Ok((from, recorder))
    }

    /// Re-execute tick `tick` silently until boundary `limit` (or the end
    /// of the entry with [`ALL`]). Returns the marks seen. A whole tick is
    /// also ended through the host.
    fn scan<H: PumpHost<Snapshot = S>>(
        host: &mut H,
        recorder: &Recorder,
        tick: u64,
        limit: u64,
    ) -> Result<Vec<crate::dap::Mark>, String> {
        recorder.set_tick(tick);
        recorder.set_step(0);
        host.pump().set_scan(true);
        let begun = host.begin_tick(tick, recorder);
        if begun.is_ok() {
            host.pump().advance_until(limit);
        }
        let marks = host.pump().set_scan(false);
        begun?;
        if let Some(e) = recorder.last_error() {
            return Err(format!("tick {tick}: {e}"));
        }
        if limit == ALL {
            match host.pump().state() {
                State::Returned => host.end_tick(tick, recorder)?,
                _ => return Err(format!("tick {tick} did not finish when re-executed")),
            }
        }
        Ok(marks)
    }

    fn replay_ticks<H: PumpHost<Snapshot = S>>(
        host: &mut H,
        recorder: &Recorder,
        ticks: std::ops::Range<u64>,
    ) -> Result<(), String> {
        for t in ticks {
            Self::scan(host, recorder, t, ALL)?;
        }
        Ok(())
    }

    /// Re-execute to (tick, step) and stop there with `reason`. The fork
    /// recorder becomes the session's recorder.
    fn land<H: PumpHost<Snapshot = S>>(
        &mut self,
        host: &mut H,
        timeline: &Rc<Recording>,
        tick: u64,
        step: u64,
        reason: &str,
    ) -> Result<(), String> {
        let (from, recorder) = self.restore_to(host, timeline, tick)?;
        Self::replay_ticks(host, &recorder, from..tick)?;
        Self::scan(host, &recorder, tick, step.max(1))?;
        let reached = host.pump().step();
        if reached != step.max(1) {
            return Err(format!(
                "re-execution diverged: tick {tick} reached step {reached} of {step}"
            ));
        }
        host.pump().land(reason);
        mark_forks(&recorder, &mut self.ring.borrow_mut());
        self.recorder = recorder;
        Ok(())
    }

    /// Search backwards from (tick, step), tick by tick, for the previous
    /// line boundary (`stepBack`) or breakpoint stop (`reverseContinue`).
    fn reverse<H: PumpHost<Snapshot = S>>(
        &mut self,
        host: &mut H,
        timeline: &Rc<Recording>,
        tick: u64,
        step: u64,
        to_breakpoint: bool,
    ) -> Result<(), String> {
        let oldest = self
            .ring
            .borrow()
            .oldest_tick()
            .ok_or("no retained snapshots")?;
        let wanted = |reason: &str| {
            if to_breakpoint {
                matches!(reason, "breakpoint" | "data breakpoint")
            } else {
                !matches!(reason, "end" | "data breakpoint")
            }
        };
        let mut k = tick;
        loop {
            let limit = if k == tick { step } else { ALL };
            let (from, recorder) = self.restore_to(host, timeline, k)?;
            Self::replay_ticks(host, &recorder, from..k)?;
            let marks = Self::scan(host, &recorder, k, if limit == ALL { ALL } else { limit })?;
            let found = marks
                .iter()
                .filter(|m| m.step < limit && wanted(&m.reason))
                .next_back()
                .map(|m| (m.step, m.reason.clone()));
            if let Some((at, reason)) = found {
                let reason = if to_breakpoint { reason } else { "step".into() };
                return self.land(host, timeline, k, at, &reason);
            }
            if k <= oldest {
                return self.land(host, timeline, oldest, 1, "entry");
            }
            k -= 1;
        }
    }

    /// Restore the boundary at `tick` (re-executing from an earlier
    /// snapshot if needed) and stop at the entry of that tick.
    fn jump<H: PumpHost<Snapshot = S>>(
        &mut self,
        host: &mut H,
        timeline: &Rc<Recording>,
        tick: u64,
    ) -> Result<(), String> {
        let (from, recorder) = self.restore_to(host, timeline, tick)?;
        Self::replay_ticks(host, &recorder, from..tick)?;
        host.pump().stop_on_next_entry();
        host.pump().emit(
            "output",
            json!({"category":"console","output":format!("Rewound to tick {tick}\n")}),
        );
        mark_forks(&recorder, &mut self.ring.borrow_mut());
        self.recorder = recorder;
        Ok(())
    }

    /// Drop the retained future after `tick` and mark the code swap there.
    fn mark_reload(&mut self, tick: u64, path: &str, report: &reload::Report) {
        let sequence = self.recorder.position();
        let mut ring = self.ring.borrow_mut();
        ring.truncate_after(tick);
        ring.clear_markers_from(tick);
        ring.mark(Marker {
            tick,
            step: 0,
            sequence,
            kind: MarkerKind::Reload(format!(
                "{path}: {} migrated, {} retained{}",
                report.migrated,
                report.retained,
                if report.hook { ", on_reload ran" } else { "" }
            )),
        });
    }

    /// Fix-and-resume (WP-5.5): compile the change, rewind to the start of
    /// the current tick, swap the code in at that boundary and leave the
    /// pump idle there so the next [`TimeTravel::begin`] re-executes the
    /// tick under I3. A compile error or a refused swap leaves the session
    /// where it was (at the fault, with the old code).
    fn fix<H: PumpHost<Snapshot = S>>(
        &mut self,
        host: &mut H,
        timeline: &Rc<Recording>,
        path: &str,
        source: &str,
    ) -> Result<(), String> {
        let tick = host.pump().ticks();
        if host.pump().state() == State::Idle {
            // Already at a tick boundary: swap in place, nothing to rewind.
            let prepared = reload::prepare(host.pump().vm(), path, source)
                .map_err(|e| format!("{path} does not compile: {e:?}"))?;
            let report = host
                .pump()
                .reload(prepared)
                .map_err(|e| format!("{path} cannot be swapped in: {e:?}"))?;
            host.reloaded(&report)?;
            self.mark_reload(tick, path, &report);
            return Ok(());
        }
        let (effects, saved) = {
            let ring = self.ring.borrow();
            let entry = ring.get(tick).ok_or_else(|| {
                format!("no snapshot at the start of tick {tick}; fix-and-resume needs one (D8)")
            })?;
            (entry.effects, entry.snapshot.clone())
        };
        let prepared = reload::prepare(host.pump().vm(), path, source)
            .map_err(|e| format!("{path} does not compile: {e:?}"))?;
        let (step, faulted) = (host.pump().step(), host.pump().vm().fault().is_some());
        host.restore(&saved.host)?;
        host.pump().set_position(tick, &saved.hits);
        let report = match host.pump().reload(prepared) {
            Ok(report) => report,
            Err(e) => {
                let reason = if faulted { "exception" } else { "pause" };
                self.land(host, timeline, tick, step, reason)?;
                return Err(format!("{path} cannot be swapped in: {e:?}"));
            }
        };
        host.reloaded(&report)?;
        let recorder =
            Recorder::fork_from(timeline.clone(), effects, tick).map_err(|e| e.to_string())?;
        recorder.soften_state_digests();
        self.recorder = recorder;
        self.mark_reload(tick, path, &report);
        let pump = host.pump();
        pump.emit(
            "output",
            json!({"category":"console","output":format!("Reloaded {path}; re-running tick {tick}\n")}),
        );
        pump.emit(
            "continued",
            json!({"threadId":1,"allThreadsContinued":true}),
        );
        Ok(())
    }
}
