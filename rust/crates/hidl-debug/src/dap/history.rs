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
use std::time::Instant;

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
        self.worker_lines.clear();
        self.target.vm.set_worker_hit_counting(true);
        self.step = 0;
        self.forked = false;
        self.trace.clear();
        self.allocs.clear();
        self.marks.clear();
        self.completed = None;
        self.fault_step = None;
        self.end_step = None;
        self.alloc_mark = self.vm().heap().allocations();
        self.costs.begin(match &call {
            Call::Function(id, _) => Some(*id),
            _ => None,
        });
        let hits = self
            .breaks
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
    }

    /// A VM at the start of the current entry, and the call that starts it.
    fn restore_origin(&mut self) -> Result<(Vm, Call)> {
        let origin = self.origin.as_ref().ok_or("no entry snapshot")?;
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

    pub(super) fn record_mark(&mut self, reason: &str) -> bool {
        let step = self.step;
        let depth = self.previous.map_or(usize::MAX, |p| p.depth);
        match &mut self.scan {
            Some(marks) => {
                marks.push(Mark {
                    step,
                    reason: reason.to_owned(),
                    depth,
                });
                if matches!(reason, "end" | "exception") {
                    self.running = None;
                }
                true
            }
            None => false,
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

    /// Restore the origin and re-execute until boundary `until`, with
    /// events suppressed. Returns the stop marks seen on the way.
    pub(super) fn replay_to(&mut self, until: u64) -> Result<Vec<Mark>> {
        self.replay_probe(until, &mut |_| {})
    }

    /// [`Adapter::replay_to`], calling `probe` after every boundary.
    fn replay_probe(&mut self, until: u64, probe: &mut dyn FnMut(&Adapter)) -> Result<Vec<Mark>> {
        // Show what the forward run printed; a replay's reprints are dropped.
        self.drain_output();
        self.harvest_workers();
        let (vm, call) = self.restore_origin()?;
        let hits = self.origin.as_ref().map(|o| o.hits.clone()).unwrap_or_default();
        self.target.vm = vm;
        self.target.vm.set_worker_hit_counting(true);
        // The replay runs the workers again; keeping the counts would double them.
        self.target.vm.reset_worker_telemetry();
        self.waiting = None;
        self.alloc_mark = self.vm().heap().allocations();
        self.vars.clear();
        self.refs.clear();
        self.previous = None;
        self.literals.get_mut().clear();
        for bp in self.breaks.values_mut().flatten() {
            bp.hits = hits.get(&bp.id).copied().unwrap_or(0);
        }
        for i in 0..self.watches.len() {
            let value = self.fetch(&self.watches[i].target);
            self.watches[i].previous = value;
        }
        let events = self.events.len();
        self.step = 0;
        self.scan = Some(vec![]);
        self.running = Some(Run::In);
        let outcome = self.drive(call, until, probe);
        let _ = self.target.vm.take_output();
        self.running = None;
        self.events.truncate(events);
        let marks = self.scan.take().unwrap_or_default();
        outcome?;
        if self.step != until {
            return Err(format!(
                "re-execution diverged: reached step {} of {until}",
                self.step
            ));
        }
        Ok(marks)
    }

    fn drive(&mut self, call: Call, until: u64, probe: &mut dyn FnMut(&Adapter)) -> Result<()> {
        self.target.vm.debug_arm().map_err(|e| e.to_string())?;
        let vm = &mut self.target.vm;
        let result = match &call {
            Call::Initialize => vm.initialize(),
            Call::Function(id, args) => vm.call(*id, args),
            Call::Closure(h, args) => vm.call_closure(*h, args),
        };
        self.boundary(result);
        probe(self);
        while self.step < until {
            let done = self
                .scan
                .as_ref()
                .and_then(|m| m.last())
                .is_some_and(|m| matches!(m.reason.as_str(), "end" | "exception"));
            if done || self.running.is_none() || self.step >= REPLAY_LIMIT {
                break;
            }
            self.advance();
            if self.waiting.is_some() && !self.wait_briefly() {
                return Err("re-execution is still waiting on a thread func task".into());
            }
            probe(self);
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
        let marks = self.replay_to(current)?;
        let mut earlier = marks.iter().filter(|m| m.step < current);
        // Step back by source line: skip boundaries on the line (and
        // frame depth) already shown, which would look like a no-op.
        let here = (self.step as usize)
            .checked_sub(1)
            .and_then(|i| self.trace.get(i))
            .and_then(|&p| unpack(p))
            .map(|(f, l, _)| (f, l));
        let line_of = |step: u64| {
            (step as usize)
                .checked_sub(1)
                .and_then(|i| self.trace.get(i))
                .and_then(|&p| unpack(p))
                .map(|(f, l, _)| (f, l))
        };
        // Reverse `next`: land in this frame or a caller, never in a
        // callee that returned before the current line.
        let depth = self.previous.map_or(usize::MAX, |p| p.depth);
        let target = if cmd == "stepBack" {
            let steps: Vec<u64> = earlier
                .filter(|m| m.reason != "data breakpoint" && m.depth <= depth)
                .map(|m| m.step)
                .collect();
            steps
                .iter()
                .rev()
                .find(|&&s| here.is_none() || line_of(s) != here)
                .or(steps.last())
                .map(|&s| (s, "step".to_owned()))
        } else {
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

    /// Refresh line tables and caches after the VM's program changed, and
    /// follow global data watches through a declaration reorder by name.
    pub(super) fn relink(&mut self, names: &BTreeMap<hidl_compiler::mir::Global, (usize, String)>) {
        self.lines = Adapter::lines(&self.target.vm);
        self.literals.get_mut().clear();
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
        self.watches.retain_mut(|w| update(&mut w.target));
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
        for bp in self.breaks.values_mut().flatten() {
            bp.hits = hits.get(&bp.id).copied().unwrap_or(0);
        }
        self.vars.clear();
        self.refs.clear();
        self.previous = None;
        for i in 0..self.watches.len() {
            let value = self.fetch(&self.watches[i].target);
            self.watches[i].previous = value;
        }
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
        self.running = Some(Run::Continue);
        let vm = &mut self.target.vm;
        let result = match &call {
            Call::Initialize => vm.initialize(),
            Call::Function(id, args) => vm.call(*id, args),
            Call::Closure(h, args) => vm.call_closure(*h, args),
        };
        self.boundary(result);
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
        for bp in self.breaks.values_mut().flatten() {
            bp.hits = hits.get(&bp.id).copied().unwrap_or(0);
        }
        self.vars.clear();
        self.refs.clear();
        self.previous = None;
        for i in 0..self.watches.len() {
            let value = self.fetch(&self.watches[i].target);
            self.watches[i].previous = value;
        }
        self.begin_entry(call.clone());
        self.marks.insert((0, "fix".into()), format!("{path} recompiled at step {at}"));
        self.target.vm.debug_arm().map_err(|e| e.to_string())?;
        self.event(
            "output",
            json!({"category":"console","output":format!("Recompiled {path}; re-running from step 0 with the fix\n")}),
        );
        self.event(
            "continued",
            json!({"threadId":1,"allThreadsContinued":true}),
        );
        self.running = Some(Run::Continue);
        let vm = &mut self.target.vm;
        let result = match &call {
            Call::Initialize => vm.initialize(),
            Call::Function(id, args) => vm.call(*id, args),
            Call::Closure(h, args) => vm.call_closure(*h, args),
        };
        self.boundary(result);
        Ok(json!({"path":path,"recompiled":true,"pending":false}))
    }

    /// Whether this session addresses positions by step inside one entry
    /// (a standalone script) rather than by host tick.
    fn steps_only(&self) -> bool {
        self.host_travel.is_none() && matches!(self.tick, Tick::Once)
    }

    /// Re-execute to boundary `step` of the current entry and stop there.
    fn jump_to_step(&mut self, step: u64) -> Result<Json> {
        if self.running.is_some() || !matches!(self.tick, Tick::Once | Tick::Active) {
            return Err("debuggee is not stopped".into());
        }
        if let Some(why) = self.reverse_unavailable() {
            return Err(format!("time travel unavailable: {why}"));
        }
        let last = (self.trace.len() as u64).max(self.step).max(1);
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
            .ok_or_else(|| format!("unknown variable {root}"))?;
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
        self.replay_probe(current, &mut probe)?;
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
        for (i, &packed) in self.trace.iter().enumerate() {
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
        for (&step, &n) in &self.allocs {
            // Made by the statement at the previous boundary.
            let Some(&packed) = step.checked_sub(2).and_then(|i| self.trace.get(i as usize)) else { continue };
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
            "steps":self.trace.len(),
            "truncated":self.trace.len() >= TRACE_LIMIT,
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
        for &packed in self
            .trace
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
            .marks
            .iter()
            .map(|((step, kind), detail)| json!({"tick":self.ticks,"step":step,"kind":kind,"detail":detail}))
            .collect();
        let total_steps = self.trace.len().max(self.step as usize);
        body["totalSteps"] = json!(total_steps);
        body["currentStep"] = json!(self.step);
        body["totalTicks"] = json!(self.ticks + 1);
        body["currentTick"] = json!(self.ticks);
        body["marks"] = json!(marks);
        body["unit"] = json!(if self.steps_only() { "step" } else { "tick" });
        body["steps"] = json!({
            "first": 1,
            "last": self.trace.len(),
            "active": self.step,
            "fault": self.fault_step,
            "end": self.end_step,
            "truncated": self.trace.len() >= TRACE_LIMIT,
            "start": first,
            "lines": lines,
            "files": files,
            "lineEntries": entries,
            "paths": paths,
        });
        if self.steps_only() {
            body["range"] = json!({"first":1,"last":self.trace.len().max(self.step as usize)});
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
        let known = self
            .vm()
            .program()
            .mir()
            .files
            .values()
            .filter(|f| paths_match(&path, &f.path))
            .map(|f| f.path.clone())
            .collect::<Vec<_>>();
        let [path] = &known[..] else {
            return Err("unknown or ambiguous source".into());
        };
        if self.host_travel.is_none() {
            if self.running.is_some() || !matches!(self.tick, Tick::Active | Tick::Once) {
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
