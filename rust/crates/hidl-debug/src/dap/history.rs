//! Snapshot timeline and reverse execution for DAP sessions (WP-5.3, WP-5.4).
//!
//! A position is (tick, step). Steps count debugger boundaries since the
//! current entry started, so they repeat exactly when the entry re-runs
//! from its origin checkpoint. Reverse step and reverse continue restore
//! the origin, re-execute silently to find the target, then re-execute
//! again to land on it with the same breakpoint, watch and variable state
//! a forward stop would have.
use super::*;
use crate::{
    Recorder,
    ring::{Retention, SnapshotRing},
};
use hidl_runtime::{Closure, Handle, vm::Checkpoint};
use web_time::Instant;

#[derive(Clone)]
pub(super) enum Call {
    Initialize,
    Function(FnId, Vec<V>),
    Closure(Handle<Closure>, Vec<V>),
}

/// How to get the VM back to the start of the current entry.
pub(super) enum Snapshot {
    Checkpoint(Box<Checkpoint>),
    /// The entry started on a pristine VM the launcher can rebuild: used
    /// when installed capabilities make the VM impossible to checkpoint.
    Fresh,
}

/// The VM state at the start of the current entry and how it was entered.
pub(super) struct Origin {
    snapshot: Snapshot,
    call: Call,
    hits: BTreeMap<usize, u64>,
}

pub(crate) struct Mark {
    pub(crate) step: u64,
    pub(crate) reason: String,
    /// Frame depth at the boundary, so a reverse step over skips callees.
    pub(crate) depth: usize,
    /// The file and line there.
    pub(crate) line: Option<(usize, usize)>,
}

/// A time-travel request the host performs at a safe point, because the
/// host owns state outside the VM (`Pump::take_travel`, WP-5.4, WP-5.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Travel {
    /// Reverse step from (tick, step) to the previous line boundary.
    StepBack { tick: u64, step: u64 },
    /// Reverse continue from (tick, step) to the previous breakpoint or data
    /// breakpoint stop, or the oldest retained boundary.
    ReverseContinue { tick: u64, step: u64 },
    /// Restore the retained boundary at this tick.
    Jump(u64),
    /// Recompile `path` with `source`, rewind to the start of the current
    /// tick, swap the code in and re-execute (fix-and-resume).
    Fix { path: String, source: String },
}

/// Something that can describe a snapshot timeline for `hidl/timeline`.
pub(crate) trait Describe {
    fn describe(&self, start: usize, count: usize) -> Json;
}

impl<S: crate::ring::Pages> Describe for std::cell::RefCell<SnapshotRing<S>> {
    fn describe(&self, start: usize, count: usize) -> Json {
        describe(&self.borrow(), start, count)
    }
}

/// Largest accepted `hidl/fixAndResume` source.
const SOURCE_LIMIT: usize = 4 << 20;

pub(super) struct Timeline {
    pub ring: SnapshotRing<Checkpoint>,
    pub recorder: Option<Recorder>,
}

/// Upper bound on boundaries re-executed by one reverse request.
pub(crate) const REPLAY_LIMIT: u64 = 50_000_000;
const PAGE: usize = 128;
/// Largest page of per-step line metadata in one `hidl/timeline` reply.
const STEP_PAGE: u64 = 4096;

impl Adapter {
    /// Called before every entry starts. A VM that cannot be checkpointed
    /// (stateful effects, an attached recorder) disables reverse execution
    /// for this entry and says why.
    pub(super) fn begin_entry(&mut self, call: Call) {
        self.waiting = None;
        self.beside = None;
        self.pending = None;
        self.worker_lines.clear();
        self.worker_costs.clear();
        self.target.vm.set_worker_hit_counting(true);
        self.step = 0;
        self.furthest = 0;
        self.forked = false;
        self.scratch = None;
        self.last = None;
        self.stops.begin();
        self.completed = None;
        self.fault_step = None;
        self.end_step = None;
        self.called = match &call {
            Call::Function(id, _) => Some(id.0),
            _ => None,
        };
        let hits = self
            .stops.breaks
            .values()
            .flatten()
            .map(|bp| (bp.id, bp.hits))
            .collect();
        self.origin = match self.target.vm.checkpoint() {
            Ok(checkpoint) => {
                self.origin_error = None;
                Some(Origin {
                    snapshot: Snapshot::Checkpoint(Box::new(checkpoint)),
                    call,
                    hits,
                })
            }
            // A standalone script runs one entry on a VM nothing has touched
            // yet, so the launcher can rebuild that exact state.
            Err(_) if self.launcher.is_some() && matches!(self.tick, Tick::Once) && self.vm().steps() == 0 => {
                self.origin_error = None;
                Some(Origin {
                    snapshot: Snapshot::Fresh,
                    call,
                    hits,
                })
            }
            Err(e) => {
                self.origin_error = Some(format!("the entry VM cannot be checkpointed: {e}"));
                None
            }
        };
        if self.origin.is_none() {
            self.stops.record = Some(record::Record::new(&self.target.vm));
        }
    }

    /// A VM at the start of the current entry, and the call that starts it.
    pub(super) fn restore_origin(&mut self) -> Result<(Vm, Call)> {
        let origin = self.origin.as_ref().or(self.last.as_ref());
        let origin = origin.ok_or("no entry snapshot")?;
        match &origin.snapshot {
            Snapshot::Checkpoint(c) => Ok((c.restore().map_err(|e| e.to_string())?, origin.call.clone())),
            Snapshot::Fresh => {
                let t = self
                    .launcher
                    .as_mut()
                    .ok_or("no launcher to rebuild the entry")?
                    .fresh()?;
                let call = match (&origin.call, t.entry) {
                    (Call::Function(..), Some(id)) => Call::Function(id, t.args),
                    (Call::Initialize, _) => Call::Initialize,
                    _ => return Err("the rebuilt program has a different entry".into()),
                };
                Ok((t.vm, call))
            }
        }
    }

    pub(super) fn reverse_unavailable(&self) -> Option<String> {
        if self.forked {
            return Some(
                "history forked by hidl/patch or setVariable in this entry; use hidl/fix to re-run it"
                    .into(),
            );
        }
        if self.origin.is_none() {
            return Some(
                self.origin_error
                    .clone()
                    .unwrap_or_else(|| "no entry snapshot".into()),
            );
        }
        None
    }

    /// The entry is over, or the machine is another one. What it did can
    /// still be told until the next one starts.
    pub(super) fn leave_entry(&mut self) {
        self.last = self.origin.take();
        self.pending = None;
        self.step = 0;
    }

    /// Restore the origin and re-execute until boundary `until`, with
    /// events suppressed, and be there as the forward run was.
    pub(super) fn replay_to(&mut self, until: u64) -> Result<()> {
        self.replay(until - 1, until, None).map(|_| ())
    }

    /// Re-execute until boundary `until`. Up to boundary `lead` this runs like a
    /// session that is not stopping anywhere, and tells the last breakpoint it
    /// came by. Behind that it goes line by line and tells every one. `probe`
    /// looks at each boundary, from the first on.
    fn replay(
        &mut self,
        lead: u64,
        until: u64,
        probe: Option<&mut dyn FnMut(&Adapter)>,
    ) -> Result<Vec<Mark>> {
        // Show what the forward run printed; a replay's reprints are dropped.
        self.drain_output();
        self.harvest_workers();
        let (mut vm, call) = self.restore_origin()?;
        let hits = self.origin.as_ref().map(|o| o.hits.clone()).unwrap_or_default();
        vm.take_native(&mut self.target.vm);
        self.target.vm = vm;
        self.target.vm.set_worker_hit_counting(true);
        // The replay runs the workers again; keeping the counts would double them.
        self.target.vm.reset_worker_telemetry();
        self.waiting = None;
        self.beside = None;
        self.pending = None;
        self.refs.clear();
        self.stops.literals.get_mut().clear();
        // It can run again, so there is no need to follow it.
        self.stops.record = None;
        for bp in self.stops.breaks.values_mut().flatten() {
            bp.hits = hits.get(&bp.id).copied().unwrap_or(0);
        }
        self.step = 0;
        self.stops.quiet = true;
        self.stops.passed.clear();
        let outcome = self.drive(&call, lead, until, probe);
        let _ = self.target.vm.take_output();
        self.stops.running = None;
        self.stops.quiet = false;
        let marks = std::mem::take(&mut self.stops.passed);
        outcome?;
        if self.step != until {
            return Err(format!(
                "re-execution diverged: reached step {} of {until}",
                self.step
            ));
        }
        Ok(marks)
    }

    /// Data breakpoints compare with what is there now.
    pub(super) fn refresh_watches(&mut self) {
        for w in &mut self.stops.watches {
            w.previous = inspect::fetch(&self.target.vm, &w.target);
        }
    }

    fn drive(
        &mut self,
        call: &Call,
        lead: u64,
        until: u64,
        probe: Option<&mut dyn FnMut(&Adapter)>,
    ) -> Result<()> {
        self.target.vm.debug_arm().map_err(|e| e.to_string())?;
        if lead == 0 {
            self.refresh_watches();
            self.stops.running = Some(Run::In);
            self.enter(call, Some(0));
        } else {
            // What they watch is compared again where it matters.
            let watches = std::mem::take(&mut self.stops.watches);
            self.stops.running = Some(Run::Continue);
            self.enter(call, Some(lead - 1));
            let reached = self.reach(lead, None);
            self.stops.watches = watches;
            reached?;
            self.refresh_watches();
            if self.stops.running.is_some() {
                self.stops.running = Some(Run::In);
            }
        }
        self.reach(until, probe)
    }
    /// Run on to boundary `until`, or the end.
    fn reach(&mut self, until: u64, mut probe: Option<&mut dyn FnMut(&Adapter)>) -> Result<()> {
        if let Some(probe) = &mut probe {
            probe(self);
        }
        while self.step < until && self.stops.running.is_some() {
            match &mut probe {
                None => self.go(Some(until - self.step)),
                Some(_) if self.step >= REPLAY_LIMIT => break,
                Some(probe) => {
                    self.go(Some(1));
                    probe(self);
                }
            }
            if self.waiting.is_some() && !self.wait_briefly() {
                return Err("re-execution is still waiting on a thread func task".into());
            }
        }
        Ok(())
    }

    /// `stepBack` and `reverseContinue`.
    pub(super) fn reverse(&mut self, cmd: &str) -> Result<Json> {
        if self.host_travel.is_some() {
            let (tick, step) = (self.ticks, self.step);
            self.travel = Some(if cmd == "stepBack" {
                Travel::StepBack { tick, step }
            } else {
                Travel::ReverseContinue { tick, step }
            });
            return Ok(json!({}));
        }
        if let Some(why) = self.reverse_unavailable() {
            return Err(format!("reverse execution unavailable: {why}"));
        }
        let current = self.step;
        let target = if cmd == "stepBack" {
            self.line_before(current)?
        } else {
            let lead = match self.stops.watches.is_empty() {
                true => current - 1,
                false => 0,
            };
            let marks = self.replay(lead, current, None)?;
            let mut earlier = marks.iter().filter(|m| m.step < current);
            earlier
                .rfind(|m| matches!(m.reason.as_str(), "breakpoint" | "data breakpoint"))
                .map(|m| (m.step, m.reason.clone()))
        };
        let (step, reason) = target.unwrap_or((1, "entry".into()));
        self.replay_to(step.max(1))?;
        self.stop(
            &reason,
            json!({"description":format!("tick {} step {}", self.ticks, self.step)}),
        );
        Ok(json!({}))
    }

    /// Where a step back from boundary `current` goes: to the line before in
    /// this frame or a caller. It is looked for further and further back.
    fn line_before(&mut self, current: u64) -> Result<Option<(u64, String)>> {
        // Step back by source line: skip boundaries on the line (and
        // frame depth) already shown, which would look like a no-op.
        let here = self.position();
        // Reverse `next`: land in this frame or a caller, never in a
        // callee that returned before the current line.
        let depth = here.map_or(usize::MAX, |p| p.depth);
        let here = here.map(|p| (p.file, p.line));
        let mut window = 4096;
        loop {
            let lead = current.saturating_sub(window);
            let marks = self.replay(lead, current, None)?;
            let earlier = marks.iter().filter(|m| {
                m.step < current
                    && m.step > lead
                    && m.reason != "data breakpoint"
                    && m.depth <= depth
            });
            let mut earlier = earlier.rev();
            let last = earlier.clone().next();
            let other = earlier.find(|m| here.is_none() || m.line != here);
            if other.is_some() || lead == 0 {
                return Ok(other.or(last).map(|m| (m.step, "step".to_owned())));
            }
            window = window.saturating_mul(8);
        }
    }

    /// Refresh line tables and caches after the VM's program changed, and
    /// follow global data watches through a declaration reorder by name.
    pub(super) fn relink(&mut self, names: &BTreeMap<hidl_compiler::mir::Global, (usize, String)>) {
        self.stops.lines = Adapter::lines(&self.target.vm);
        self.watched = None;
        self.stops.literals.get_mut().clear();
        let ids = self
            .target
            .vm
            .program()
            .global_names()
            .iter()
            .map(|(&id, name)| (name.clone(), id))
            .collect::<BTreeMap<_, _>>();
        let update = |loc: &mut Location| {
            let Location::Global(id) = loc else {
                return false;
            };
            let Some(next) = names.get(id).and_then(|n| ids.get(n)) else {
                return false;
            };
            *id = *next;
            true
        };
        self.data.retain(|_, loc| update(loc));
        self.stops.watches.retain_mut(|w| update(&mut w.target));
        for bp in self.find_functions() {
            self.event("breakpoint", json!({"reason":"changed","breakpoint":bp}));
        }
        // A new script may be the one that breakpoints waited for.
        for (asked, ids) in std::mem::take(&mut self.unmet) {
            let body = self.set_breakpoints_with(&asked, Some(&ids)).unwrap_or_default();
            for bp in body["breakpoints"].as_array().into_iter().flatten() {
                if bp["verified"] == true {
                    self.event("breakpoint", json!({"reason":"changed","breakpoint":bp}));
                }
            }
        }
    }

    /// Fix-and-resume inside the current entry (WP-5.5) for sessions
    /// without a host controller: compile the change, restore the entry
    /// origin, finish any module initializers, swap the code in at that
    /// boundary and re-run the entry with live breakpoints. The entry
    /// arguments were captured with the origin. Effects cannot occur here:
    /// a VM with effects has no origin.
    fn fix_in_entry(&mut self, path: &str, source: &str) -> Result<Json> {
        if self.launcher.is_some() && matches!(self.tick, Tick::Once) {
            return self.fix_fresh(path, source);
        }
        let origin = self.origin.as_ref().ok_or_else(|| {
            format!(
                "fix-and-resume unavailable: {}",
                self.origin_error.as_deref().unwrap_or("no entry snapshot")
            )
        })?;
        let Snapshot::Checkpoint(checkpoint) = &origin.snapshot else {
            return Err("fix-and-resume unavailable: no entry snapshot".into());
        };
        let prepared = crate::reload::prepare(self.vm(), path, source)
            .map_err(|e| format!("{path} does not compile: {}", crate::describe_reload_error(&e)))?;
        let mut vm = checkpoint.restore().map_err(|e| e.to_string())?;
        vm.take_native(&mut self.target.vm);
        let call = origin.call.clone();
        let hits = origin.hits.clone();
        vm.initialize().map_err(|e| e.to_string())?;
        if vm.fault().is_some() {
            return Err("a module initializer faults before the entry; fix it first".into());
        }
        vm.finish_tick().map_err(|e| e.to_string())?;
        let names = vm.program().global_names().clone();
        let report = vm
            .apply_reload(prepared)
            .map_err(|e| format!("{path} cannot be swapped in: {}", crate::describe_reload_error(&e)))?;
        self.cancel_wait();
        self.target.vm = vm;
        self.relink(&names);
        for bp in self.stops.breaks.values_mut().flatten() {
            bp.hits = hits.get(&bp.id).copied().unwrap_or(0);
        }
        self.refs.clear();
        self.refresh_watches();
        self.begin_entry(call.clone());
        self.target.vm.debug_arm().map_err(|e| e.to_string())?;
        self.event(
            "output",
            json!({"category":"console","output":format!("Reloaded {path}; re-running the entry\n")}),
        );
        self.event(
            "continued",
            json!({"threadId":1,"allThreadsContinued":true}),
        );
        self.stops.running = Some(Run::Continue);
        self.start(call);
        Ok(
            json!({"path":path,"migrated":report.migrated,"retained":report.retained,"pending":false}),
        )
    }

    /// Fix-and-resume for a launcher-built standalone session: recompile
    /// the program with the edited file, start the entry again on a fresh
    /// VM with the same arguments and run it with live breakpoints. The
    /// original program keeps running if the edit does not compile.
    fn fix_fresh(&mut self, path: &str, source: &str) -> Result<Json> {
        let at = self.step;
        let launcher = self.launcher.as_mut().ok_or("no launcher")?;
        let target = launcher.recompile(path, source)?;
        let names = self.vm().program().global_names().clone();
        let hits = self.origin.as_ref().map(|o| o.hits.clone()).unwrap_or_default();
        let call = match target.entry {
            Some(id) => Call::Function(id, target.args.clone()),
            None => Call::Initialize,
        };
        self.cancel_wait();
        self.target.vm.abandon();
        self.target = target;
        self.relink(&names);
        for bp in self.stops.breaks.values_mut().flatten() {
            bp.hits = hits.get(&bp.id).copied().unwrap_or(0);
        }
        self.refs.clear();
        self.refresh_watches();
        self.begin_entry(call.clone());
        self.stops.marks.insert((0, "fix".into()), format!("{path} recompiled at step {at}"));
        self.target.vm.debug_arm().map_err(|e| e.to_string())?;
        self.event(
            "output",
            json!({"category":"console","output":format!("Recompiled {path}; re-running from step 0 with the fix\n")}),
        );
        self.event(
            "continued",
            json!({"threadId":1,"allThreadsContinued":true}),
        );
        self.stops.running = Some(Run::Continue);
        self.start(call);
        Ok(json!({"path":path,"recompiled":true,"pending":false}))
    }

    /// Whether this session addresses positions by step inside one entry
    /// (a standalone script) rather than by host tick.
    fn steps_only(&self) -> bool {
        self.host_travel.is_none() && matches!(self.tick, Tick::Once)
    }

    /// Re-execute to boundary `step` of the current entry and stop there.
    fn jump_to_step(&mut self, step: u64) -> Result<Json> {
        if self.stops.running.is_some() || !matches!(self.tick, Tick::Once | Tick::Active) {
            return Err("debuggee is not stopped".into());
        }
        if let Some(why) = self.reverse_unavailable() {
            return Err(format!("time travel unavailable: {why}"));
        }
        let last = self.furthest.max(self.step).max(1);
        let target = step.clamp(1, last);
        self.replay_to(target)?;
        self.stop(
            "goto",
            json!({"description":format!("tick {} step {}", self.ticks, self.step)}),
        );
        Ok(json!({"tick":self.ticks,"step":self.step,"pending":false}))
    }

    /// `hidl/lastWrite { name, frameId?, jump?, beforeStep? }` (alias `hidl/provenance`):
    /// "why does `x` have this value?". Re-executes the current entry up
    /// to this stop and reports the last boundary whose statement changed
    /// `name` (a local, a global, or a member path such as `state.hits`).
    /// With `jump: true` the debugger then stops on that statement.
    ///
    /// The reply is `{ found, path, line, column, oldValue, newValue, step,
    /// tick, previousStep, statementText }`. To walk further back, ask again
    /// with `beforeStep` set to the returned `step`: only writes made before
    /// that step are considered. `previousStep` is the step of the next
    /// earlier write, or null when this one is the first.
    pub(super) fn last_write(&mut self, a: &Json) -> Result<Json> {
        if let Some(why) = self.reverse_unavailable() {
            return Err(format!("causality unavailable: {why}"));
        }
        let expr = a["name"]
            .as_str()
            .or_else(|| a["expression"].as_str())
            .or_else(|| a["expr"].as_str())
            .ok_or("expected name")?
            .trim()
            .to_owned();
        let mut parts = expr.split('.').map(str::trim);
        let root = parts.next().filter(|r| !r.is_empty()).ok_or("expected name")?;
        let members: Vec<String> = parts.map(str::to_owned).collect();
        if members.iter().any(|m| m.is_empty()) || members.len() > 16 {
            return Err("expected a name or a member path such as state.hits".into());
        }
        let frame = self.frame_index(a)?;
        let function = self.vm().frames()[frame].function;
        let file = self.vm().program().mir().functions[function].source.0 as usize;
        let location = self
            .visible(frame)
            .remove(root)
            .or_else(|| self.globals(file).remove(root))
            .ok_or_else(|| inspect::missing(self.vm(), frame, root))?;
        let local = matches!(location, Location::Local(..));
        let current = self.step;
        let before = a["beforeStep"].as_u64().unwrap_or(u64::MAX);
        let mut earlier: Option<u64> = None;
        let saved = self.refs.clone();
        // (step whose statement wrote, its position, old value, new value, step after)
        type Write = (u64, Point, Option<V>, Option<V>, u64);
        let mut last: Option<Write> = None;
        let mut previous: Option<V> = None;
        let mut writer: Option<(u64, Point)> = None;
        let mut probe = |ad: &Adapter| {
            let Some(here) = ad.position() else { return };
            let gone = local && ad.vm().frames().get(frame).is_none_or(|f| f.function != function);
            let value = if gone {
                None
            } else {
                ad.fetch(&location).and_then(|mut v| {
                    for m in &members {
                        v = eval::field(ad.vm(), &v, m)?;
                    }
                    Some(v)
                })
            };
            if !same(&previous, &value) {
                if value.is_some()
                    && let Some((step, at)) = writer
                    && step < before
                {
                    earlier = last.as_ref().map(|w| w.0);
                    last = Some((step, at, previous.clone(), value.clone(), ad.step));
                }
                previous = value;
            }
            if !local || here.depth == frame + 1 {
                writer = Some((ad.step, here));
            } else if gone {
                // An earlier call's statements did not write this frame. The
                // caller's call statement is what gives parameters a value.
                writer = (here.depth == frame).then_some((ad.step, here));
            }
        };
        self.replay(0, current, Some(&mut probe))?;
        self.refs = saved;
        let render = |v: &Option<V>| v.as_ref().map(|v| eval::render(self.vm(), v).0);
        let Some((step, at, old, new, after)) = last else {
            return Ok(json!({"found":false,"name":expr,"tick":self.ticks,"step":current,
                "reason":"no statement in this entry changed it before this stop"}));
        };
        let path = self.vm().program().mir().files[hidl_compiler::mir::Source(at.file as u32)]
            .path
            .clone();
        let column = self.line_column(at.file, at.start).1;
        let text = self.vm().program().mir().files[hidl_compiler::mir::Source(at.file as u32)]
            .text
            .lines()
            .nth(at.line.saturating_sub(1))
            .map(|l| l.trim().chars().take(200).collect::<String>());
        let mut body = json!({
            "found":true,"name":expr,"tick":self.ticks,"step":step,"afterStep":after,
            "path":path,"line":at.line,"column":column,
            "statement":text,"statementText":text,
            "previousStep":earlier,
            "old":render(&old),"new":render(&new),
            "oldValue":render(&old),"newValue":render(&new),
            "value":render(&new),
            "chain":[{"tick":self.ticks,"step":step,"path":path,"line":at.line,"old":render(&old),"new":render(&new)}],
        });
        if a["jump"].as_bool().unwrap_or(false) {
            self.replay_to(step)?;
            self.stop(
                "goto",
                json!({"description":format!("{expr} was written here (tick {} step {step})", self.ticks)}),
            );
            body["jumped"] = json!(true);
        }
        Ok(body)
    }

    /// Per-line execution counts for the current entry from the step
    /// trace: `total` over every boundary recorded so far (the furthest
    /// forward run or replay), `current` up to the active step, and heap
    /// allocations made by statements on the line.
    pub(super) fn heatmap(&self, only: Option<usize>) -> Json {
        #[derive(Default, Clone, Copy)]
        struct Row {
            total: u64,
            current: u64,
            allocs: u64,
            allocs_current: u64,
        }
        let mut rows: BTreeMap<(usize, usize), Row> = BTreeMap::new();
        let active = self.step as usize;
        let record = self.record();
        for (i, &packed) in record.trace.iter().enumerate() {
            let Some((file, line, crossed)) = unpack(packed) else { continue };
            if !crossed || only.is_some_and(|f| f != file) {
                continue;
            }
            let row = rows.entry((file, line)).or_default();
            row.total += 1;
            if i < active {
                row.current += 1;
            }
        }
        for (&step, &n) in &record.allocs {
            // Made by the statement at the previous boundary.
            let Some(&packed) = step.checked_sub(2).and_then(|i| record.trace.get(i as usize)) else { continue };
            let Some((file, line, _)) = unpack(packed) else { continue };
            if only.is_some_and(|f| f != file) {
                continue;
            }
            let row = rows.entry((file, line)).or_default();
            row.allocs += n;
            if step as usize <= active {
                row.allocs_current += n;
            }
        }
        let files = &self.vm().program().mir().files;
        // Merge per-line worker execution counts (6th heatmap tuple element `workerHits`, C4).
        let mut worker_hits: BTreeMap<(usize, usize), u64> = BTreeMap::new();
        for (&(file, line), &executions) in &self.worker_lines {
            if only.is_some_and(|f| f != file) {
                continue;
            }
            worker_hits.insert((file, line), executions);
            rows.entry((file, line)).or_default();
        }
        let mut out = serde_json::Map::new();
        for ((file, line), r) in rows {
            let Some(f) = files.get(hidl_compiler::mir::Source(file as u32)) else { continue };
            let list = out
                .entry(f.path.clone())
                .or_insert_with(|| Json::Array(vec![]));
            if let Json::Array(items) = list {
                let wh = worker_hits.get(&(file, line)).copied().unwrap_or(0);
                // Keep first 5 elements `[line, total, upToCurrent, allocs, allocsUpToCurrent]` intact!
                items.push(json!([line, r.total, r.current, r.allocs, r.allocs_current, wh]));
            }
        }
        Json::Object(out)
    }

    /// `hidl/heatmap { path?, format? }`: F7 gutter counts. Each file maps
    /// to `[line, total, upToCurrent, allocations, allocationsUpToCurrent]`
    /// rows. `format: "lineHits"` returns `{ path: { line: total } }`, the
    /// `hidl/liveValues` `lineHits` payload.
    pub(super) fn heatmap_request(&self, a: &Json) -> Result<Json> {
        let only = match a["path"].as_str().or_else(|| a["source"]["path"].as_str()) {
            Some(_) => {
                let files = self.source_files(&json!({"source":{"path":a["path"].as_str().or_else(|| a["source"]["path"].as_str())}}))?;
                match files[..] {
                    [f] => Some(f),
                    _ => return Ok(json!({"files":{},"tick":self.ticks,"step":self.step})),
                }
            }
            None => None,
        };
        let map = self.heatmap(only);
        let trace = &self.record().trace;
        if a["format"] == "lineHits" {
            let mut hits = serde_json::Map::new();
            if let Json::Object(files) = &map {
                for (path, rows) in files {
                    let mut lines = serde_json::Map::new();
                    for r in rows.as_array().into_iter().flatten() {
                        lines.insert(r[0].to_string(), r[1].clone());
                    }
                    hits.insert(path.clone(), Json::Object(lines));
                }
            }
            return Ok(json!({"lineHits":hits,"tick":self.ticks,"step":self.step}));
        }
        let mut worker_lines = serde_json::Map::new();
        let files = &self.vm().program().mir().files;
        for (&(file, line), &executions) in &self.worker_lines {
            if only.is_some_and(|f| f != file) {
                continue;
            }
            let Some(f) = files.get(hidl_compiler::mir::Source(file as u32)) else { continue };
            let entry = worker_lines
                .entry(f.path.clone())
                .or_insert_with(|| Json::Object(serde_json::Map::new()));
            if let Json::Object(m) = entry {
                m.insert(line.to_string(), json!(executions));
            }
        }
        Ok(json!({
            "functions":self.function_costs(only),
            "columns":["line","total","current","allocations","allocationsCurrent","workerHits"],
            "files":map,
            "workerLines":worker_lines,
            "tick":self.ticks,
            "step":self.step,
            "steps":trace.len(),
            "truncated":trace.len() >= TRACE_LIMIT,
        }))
    }

    pub(super) fn enable_timeline(
        &mut self,
        retention: Retention,
        recorder: Option<Recorder>,
    ) -> std::result::Result<(), String> {
        let ring = SnapshotRing::new(retention).map_err(|e| e.to_string())?;
        self.timeline = Some(Timeline { ring, recorder });
        self.capture_tick();
        Ok(())
    }

    /// Snapshot the idle VM at the current tick boundary into the ring.
    pub(super) fn capture_tick(&mut self) {
        let Some(timeline) = &mut self.timeline else {
            return;
        };
        let started = Instant::now();
        match self.target.vm.checkpoint() {
            Ok(checkpoint) => {
                let effects = timeline.recorder.as_ref().map_or(0, Recorder::position);
                timeline
                    .ring
                    .push(self.ticks, effects, checkpoint, started.elapsed());
            }
            Err(_) => timeline.ring.note_gap(),
        }
    }

    /// Whether an answer to `hidl/timeline` tells what single steps did. Without
    /// that it needs nothing but what the session knows.
    pub(super) fn timeline_in_detail(a: &Json) -> bool {
        a["heatmap"].as_bool().unwrap_or(true) || a["stepCount"].as_u64() != Some(0)
    }

    /// `hidl/timeline`: position, reverse availability and, when a ring
    /// exists, its policy, footprint, markers and a page of ticks.
    pub(super) fn timeline_request(&self, a: &Json) -> Result<Json> {
        let reverse = if self.host_travel.is_some() {
            json!({"available":true,"acrossTicks":true})
        } else {
            match self.reverse_unavailable() {
                None => json!({"available":true,"acrossTicks":false}),
                Some(why) => json!({"available":false,"reason":why}),
            }
        };
        let start = a["start"].as_u64().unwrap_or(0) as usize;
        let count = a["count"].as_u64().map_or(PAGE, |n| (n as usize).min(PAGE));
        let ring = match (&self.host_travel, &self.timeline) {
            (Some(source), _) => Some(source.describe(start, count)),
            (None, Some(t)) => Some(describe(&t.ring, start, count)),
            (None, None) => None,
        };
        let line = self.position().map(|p| p.line);
        let fault = self.vm().fault().map(|f| f.reason.code());
        let mut body = json!({
            "enabled": ring.is_some(),
            "tick": self.ticks,
            "step": self.step,
            "line": line,
            "fault": fault,
            "reverse": reverse,
        });
        if let Some(Json::Object(fields)) = ring {
            for (k, v) in fields {
                body[k] = v;
            }
        }
        // Step-level history of the current entry: what a standalone
        // script's scrubber moves along, and line metadata per boundary.
        let first = a["stepStart"].as_u64().unwrap_or(1).max(1);
        let count = a["stepCount"].as_u64().map_or(STEP_PAGE, |n| n.min(STEP_PAGE));
        let mut lines = vec![];
        let mut files = vec![];
        let mut entries = vec![];
        let trace = &self.record().trace;
        for &packed in trace
            .iter()
            .skip(first as usize - 1)
            .take(count as usize)
        {
            let (file, line, crossed) = unpack(packed).unwrap_or((usize::MAX, 0, false));
            lines.push(json!(line));
            files.push(if file == usize::MAX { json!(null) } else { json!(file) });
            entries.push(json!(crossed));
        }
        let paths: BTreeMap<String, String> = self
            .vm()
            .program()
            .mir()
            .files
            .iter()
            .map(|(id, f)| (id.0.to_string(), f.path.clone()))
            .collect();
        let marks: Vec<Json> = self
            .stops
            .marks
            .iter()
            .map(|((step, kind), detail)| json!({"tick":self.ticks,"step":step,"kind":kind,"detail":detail}))
            .collect();
        let last = (self.furthest as usize).min(TRACE_LIMIT);
        let total_steps = last.max(self.step as usize);
        body["totalSteps"] = json!(total_steps);
        body["currentStep"] = json!(self.step);
        body["totalTicks"] = json!(self.ticks + 1);
        body["currentTick"] = json!(self.ticks);
        body["marks"] = json!(marks);
        body["unit"] = json!(if self.steps_only() { "step" } else { "tick" });
        body["steps"] = json!({
            "first": 1,
            "last": last,
            "active": self.step,
            "fault": self.fault_step,
            "end": self.end_step,
            "truncated": last >= TRACE_LIMIT,
            "start": first,
            "lines": lines,
            "files": files,
            "lineEntries": entries,
            "paths": paths,
        });
        if self.steps_only() {
            body["range"] = json!({"first":1,"last":total_steps});
            body["active"] = json!(self.step);
            body["faultAt"] = json!(self.fault_step);
        } else {
            body["active"] = json!(self.ticks);
        }
        if a["heatmap"].as_bool().unwrap_or(true) {
            body["heatmap"] = self.heatmap(None);
        }
        Ok(body)
    }

    /// `hidl/jumpToTick`: queue a host-mediated restore of a retained tick.
    /// The host owns world state outside the VM, so it performs the jump at
    /// a safe point with `Pump::take_travel`.
    pub(super) fn jump_request(&mut self, a: &Json) -> Result<Json> {
        // Inside one entry: a standalone script's steps, or `step` within
        // the tick a host session is stopped in.
        if self.steps_only() {
            let step = a["step"].as_u64().or_else(|| a["tick"].as_u64()).ok_or("expected step")?;
            return self.jump_to_step(step);
        }
        if let Some(step) = a["step"].as_u64()
            && a["tick"].as_u64().is_none_or(|t| t == self.ticks)
            && matches!(self.tick, Tick::Active)
            && self.host_travel.is_none()
        {
            return self.jump_to_step(step);
        }
        let wanted = a["tick"].as_u64().ok_or("expected tick")?;
        let resolved = match (&self.host_travel, &self.timeline) {
            (Some(_), _) => wanted,
            (None, Some(t)) => {
                t.ring
                    .at_or_before(wanted)
                    .ok_or("no retained snapshot at or before that tick")?
                    .tick
            }
            (None, None) => return Err("timeline not enabled".into()),
        };
        self.travel = Some(Travel::Jump(resolved));
        Ok(json!({"tick":resolved,"pending":true}))
    }

    /// `hidl/fixAndResume { path, source }`: queue fix-and-resume (WP-5.5).
    pub(super) fn fix_request(&mut self, a: &Json) -> Result<Json> {
        let source = a["source"].as_str().ok_or("expected source")?;
        // Default to the file of the fault or the top frame.
        let default = || {
            let vm = self.vm();
            let file = vm
                .fault()
                .map(|f| f.site.file)
                .or_else(|| {
                    vm.frames()
                        .last()
                        .map(|f| vm.program().mir().functions[f.function].source.0 as usize)
                })?;
            vm.program()
                .mir()
                .files
                .get(hidl_compiler::mir::Source(file as u32))
                .map(|f| f.path.clone())
        };
        let path = match a["path"].as_str().or_else(|| a["source"]["path"].as_str()) {
            Some(p) => p.replace('\\', "/"),
            None => default().ok_or("expected path")?,
        };
        if source.len() > SOURCE_LIMIT {
            return Err("source too large".into());
        }
        let files: Vec<String> = self.vm().program().mir().files.values().map(|f| f.path.clone()).collect();
        let [file] = paths::find(&path, files.iter().map(String::as_str))[..] else {
            return Err("unknown or ambiguous source".into());
        };
        let path = &files[file];
        if self.host_travel.is_none() {
            if self.stops.running.is_some() || !matches!(self.tick, Tick::Active | Tick::Once) {
                return Err("stop the entry before fix-and-resume".into());
            }
            let path = path.clone();
            return self.fix_in_entry(&path, source);
        }
        self.travel = Some(Travel::Fix {
            path: path.clone(),
            source: source.to_owned(),
        });
        Ok(json!({"path":path,"pending":true}))
    }
}

/// Ring summary for `hidl/timeline`.
pub(crate) fn describe<S: crate::ring::Pages>(
    ring: &SnapshotRing<S>,
    start: usize,
    count: usize,
) -> Json {
    use crate::ring::MarkerKind;
    let r = ring.retention();
    let f = ring.footprint();
    let s = ring.stats();
    let ticks: Vec<_> = ring
        .iter()
        .skip(start)
        .take(count)
        .map(|e| json!({"tick":e.tick,"effects":e.effects}))
        .collect();
    let markers: Vec<_> = ring
        .markers()
        .iter()
        .map(|m| {
            let (kind, detail) = match &m.kind {
                MarkerKind::Diverged(why) => ("diverged", why.clone()),
                MarkerKind::Reload(why) => ("reload", why.clone()),
            };
            json!({"tick":m.tick,"step":m.step,"sequence":m.sequence,"kind":kind,"detail":detail})
        })
        .collect();
    json!({
        "retention": {
            "tiers": r.tiers.iter().map(|t| json!({"every":t.every,"span":t.span})).collect::<Vec<_>>(),
            "maxEntries": r.max_entries,
            "maxBytes": r.max_bytes,
        },
        "ring": {
            "entries": f.entries,
            "oldest": ring.oldest_tick(),
            "newest": ring.newest_tick(),
            "pages": f.pages,
            "uniquePages": f.unique_pages,
            "sharedPages": f.shared_pages,
            "retainedBytes": f.retained_bytes,
            "copiedBytes": f.copied_bytes,
            "captures": s.captures,
            "evicted": s.evicted,
            "forks": s.forks,
            "gaps": s.gaps,
            "captureMicros": s.capture_time.as_micros() as u64,
            "lastCaptureMicros": s.last_capture.as_micros() as u64,
        },
        "markers": markers,
        "ticks": ticks,
        "start": start,
    })
}
