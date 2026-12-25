use super::*;

pub(super) enum Tick {
    Once,
    Idle,
    Active,
    Returned(V),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Configuring,
    Idle,
    Running,
    Stopped,
    Returned,
    Ended,
}

/// A host-driven DAP session. This API does no I/O or waiting. The caller
/// controls the transport, tick inputs and scheduling of instruction slices.
/// Consume returned values before finish_tick permits heap collection.
pub struct Pump {
    adapter: Adapter,
    seq: u64,
}

impl Pump {
    pub fn new(vm: Vm) -> Self {
        let mut adapter = Adapter::new(Target {
            vm,
            entry: None,
            args: vec![],
        });
        adapter.tick = Tick::Idle;
        adapter.stops.chatty = true;
        Self { adapter, seq: 0 }
    }
    pub fn state(&self) -> State {
        let a = &self.adapter;
        if a.ended {
            return State::Ended;
        }
        if !a.started {
            return State::Configuring;
        }
        match a.tick {
            Tick::Idle => State::Idle,
            Tick::Active if a.stops.running.is_some() => State::Running,
            Tick::Active => State::Stopped,
            Tick::Returned(_) => State::Returned,
            Tick::Once => unreachable!(),
        }
    }
    pub fn vm(&self) -> &Vm {
        self.adapter.vm()
    }
    /// Keep the attached DAP session, line breakpoints and hit counts.
    /// Global data watches follow names through a declaration reorder.
    pub fn reload(
        &mut self,
        change: crate::reload::Prepared,
    ) -> std::result::Result<crate::reload::Report, crate::reload::Error> {
        if self.state() != State::Idle {
            return Err(crate::reload::Error::Busy);
        }
        let a = &mut self.adapter;
        let names = a.vm().program().global_names().clone();
        let before = a.vm().shared_program().clone();
        let mut report = a.target.vm.apply_reload(change)?;
        report.missed = a.target.vm.catch_up_all(&before)?;
        a.target.entry = None;
        a.relink(&names);
        Ok(report)
    }
    pub fn heap_mut(&mut self) -> std::result::Result<&mut hidl_runtime::Heap, Trap> {
        if self.state() != State::Idle {
            return Err(Trap::Busy);
        }
        Ok(self.adapter.target.vm.heap_mut())
    }
    /// Handle exactly one complete framed DAP message. Framing errors and
    /// trailing data are rejected before touching any session state.
    pub fn receive(&mut self, mut packet: &[u8]) -> io::Result<Vec<u8>> {
        if self.state() == State::Ended {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let request = wire::read_packet(&mut packet)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        if !packet.is_empty() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut out = vec![];
        let (response, over) = self.adapter.process(&request);
        wire::send(&mut out, &mut self.seq, response)?;
        if over {
            self.adapter.cancel_wait();
            self.adapter.target.vm.abandon();
            self.adapter.ended = true;
        }
        self.flush(&mut out)?;
        Ok(out)
    }
    /// Start an entry. Use poll to drain events even when this stops
    /// immediately on the first instruction.
    pub fn begin(&mut self, entry: FnId, args: &[V]) -> std::result::Result<(), Trap> {
        self.start(entry, history::Call::Function(entry, args.to_vec()))
    }
    /// Invoke a function value selected from an initialized script object.
    pub fn begin_closure(
        &mut self,
        h: hidl_runtime::Handle<hidl_runtime::Closure>,
        args: &[V],
    ) -> std::result::Result<(), Trap> {
        let entry = self
            .vm()
            .program()
            .dispatch(self.vm().heap().closure(h)?.function)
            .ok_or(Trap::FunctionRemoved)?;
        self.start(entry, history::Call::Closure(h, args.to_vec()))
    }
    fn start(&mut self, entry: FnId, call: history::Call) -> std::result::Result<(), Trap> {
        if self.state() != State::Idle {
            return Err(Trap::Busy);
        }
        let a = &mut self.adapter;
        a.begin_entry(call.clone());
        a.target.vm.debug_arm()?;
        a.target.entry = Some(entry);
        a.tick = Tick::Active;
        a.stops.running = Some(if a.stops.quiet {
            // Re-execution records every line boundary as a mark.
            Run::In
        } else if std::mem::take(&mut a.early) {
            Run::Entry
        } else {
            Run::Continue
        });
        a.start(call);
        Ok(())
    }
    /// Stop at the next outgoing event or after at most 4096 instructions.
    pub fn poll(&mut self, instructions: usize) -> io::Result<Vec<u8>> {
        let mut left = instructions.min(4096) as u64;
        while left > 0 && self.goes_on() {
            let a = &mut self.adapter;
            let (from, waited) = (a.step, a.waiting.is_some());
            a.go(Some(left));
            // A task still running: the host polls again later.
            if a.waiting.is_some() {
                break;
            }
            let ran = a.step.saturating_sub(from);
            left = left.saturating_sub(ran.max(waited.into()));
        }
        self.take_events()
    }
    /// Run on until the next outgoing event, however long that takes, unless
    /// something sets [`Self::attention`].
    pub fn run(&mut self) -> io::Result<Vec<u8>> {
        if self.goes_on() {
            self.adapter.go(None);
        }
        self.take_events()
    }
    /// Set this from any thread to get out of [`Self::run`] at the next
    /// boundary, and clear it before the next one.
    pub fn attention(&self) -> Arc<AtomicBool> {
        self.adapter.attention.clone()
    }
    fn goes_on(&self) -> bool {
        let a = &self.adapter;
        !a.ended && a.stops.running.is_some() && a.stops.events.is_empty()
    }
    fn take_events(&mut self) -> io::Result<Vec<u8>> {
        let mut out = vec![];
        self.flush(&mut out)?;
        Ok(out)
    }
    fn flush(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        for event in self.adapter.stops.events.drain(..) {
            wire::send(out, &mut self.seq, event)?;
        }
        Ok(())
    }
    pub fn result(&self) -> Option<&V> {
        if self.adapter.ended {
            return None;
        }
        match &self.adapter.tick {
            Tick::Returned(v) => Some(v),
            _ => None,
        }
    }
    pub fn finish_tick(&mut self) -> std::result::Result<(), Trap> {
        if self.state() != State::Returned {
            return Err(Trap::Busy);
        }
        let a = &mut self.adapter;
        a.target.vm.finish_tick()?;
        a.refs.clear();
        a.stops.literals.get_mut().clear();
        a.stops.previous = None;
        // Stack locations and fields of temporary arguments must not bind
        // to unrelated frames or recycled handles on a later tick.
        a.data.retain(|_, loc| matches!(loc, Location::Global(_)));
        a.stops.watches
            .retain(|w| matches!(w.target, Location::Global(_)));
        a.tick = Tick::Idle;
        a.leave_entry();
        a.ticks += 1;
        a.capture_tick();
        Ok(())
    }
    /// Tick boundaries finished in this session.
    pub fn ticks(&self) -> u64 {
        self.adapter.ticks
    }
    /// Keep a bounded ring of VM snapshots, one per finished tick under
    /// `retention` (WP-5.3). With `recorder`, each entry stores the effect
    /// position so a replay can start there. Boundaries the VM cannot
    /// checkpoint count as gaps instead of failing the tick.
    pub fn enable_timeline(
        &mut self,
        retention: crate::ring::Retention,
        recorder: Option<crate::Recorder>,
    ) -> std::result::Result<(), String> {
        if self.state() != State::Idle {
            return Err("enable the timeline at a tick boundary".into());
        }
        self.adapter.enable_timeline(retention, recorder)
    }
    pub fn timeline(&self) -> Option<&crate::ring::SnapshotRing<hidl_runtime::vm::Checkpoint>> {
        self.adapter.timeline.as_ref().map(|t| &t.ring)
    }
    /// The next time-travel request from the client (`stepBack` and
    /// `reverseContinue` under a host controller, `hidl/jumpToTick`,
    /// `hidl/fixAndResume`). The host performs it at a safe point, usually
    /// through [`crate::travel::TimeTravel::service`].
    pub fn take_travel(&mut self) -> Option<super::Travel> {
        self.adapter.travel.take()
    }
    /// Restore the VM to the retained boundary at or before `tick` from
    /// the pump's own ring, keeping breakpoints, hit counts and global
    /// watches. The next finished tick replaces the retained future.
    /// Returns the tick restored.
    pub fn rewind_to(&mut self, tick: u64) -> std::result::Result<u64, Trap> {
        let a = &self.adapter;
        let timeline = a.timeline.as_ref().ok_or(Trap::OutOfBounds)?;
        let entry = timeline.ring.at_or_before(tick).ok_or(Trap::OutOfBounds)?;
        let (restored, checkpoint) = (entry.tick, entry.snapshot.clone());
        self.restore_vm(&checkpoint)?;
        self.adapter.ticks = restored;
        Ok(restored)
    }
    /// Snapshot the idle VM at this tick boundary, for a host snapshot.
    pub fn vm_checkpoint(&self) -> std::result::Result<hidl_runtime::vm::Checkpoint, Trap> {
        if self.state() != State::Idle {
            return Err(Trap::Busy);
        }
        self.adapter.target.vm.checkpoint()
    }
    /// Replace the VM with a same-world checkpoint while keeping the DAP
    /// session: breakpoints, hit counts, global watches and sequence
    /// numbers. An entry in progress is abandoned first. Leaves the pump
    /// idle at that boundary.
    pub fn restore_vm(
        &mut self,
        checkpoint: &hidl_runtime::vm::Checkpoint,
    ) -> std::result::Result<(), Trap> {
        let a = &mut self.adapter;
        if a.ended || !a.started {
            return Err(Trap::Busy);
        }
        if !a.target.vm.same_world(checkpoint) {
            return Err(Trap::ForeignSnapshot);
        }
        let mut vm = checkpoint.restore()?;
        vm.take_native(&mut a.target.vm);
        a.target.vm = vm;
        a.waiting = None;
        a.beside = None;
        a.tick = Tick::Idle;
        a.stops.running = None;
        a.refs.clear();
        a.stops.literals.get_mut().clear();
        a.stops.previous = None;
        a.leave_entry();
        a.data.retain(|_, loc| matches!(loc, Location::Global(_)));
        a.stops.watches
            .retain(|w| matches!(w.target, Location::Global(_)));
        a.refresh_watches();
        Ok(())
    }
    /// Stop at the entry of the next tick, as after `stopOnEntry`.
    pub fn stop_on_next_entry(&mut self) {
        self.adapter.early = true;
    }
    /// Debugger boundaries since the current entry started.
    pub fn step(&self) -> u64 {
        self.adapter.step
    }
    pub(crate) fn hit_counts(&self) -> BTreeMap<usize, u64> {
        self.adapter
            .stops
            .breaks
            .values()
            .flatten()
            .map(|bp| (bp.id, bp.hits))
            .collect()
    }
    /// Reset the session position after a host restore.
    pub(crate) fn set_position(&mut self, ticks: u64, hits: &BTreeMap<usize, u64>) {
        let a = &mut self.adapter;
        a.ticks = ticks;
        for bp in a.stops.breaks.values_mut().flatten() {
            bp.hits = hits.get(&bp.id).copied().unwrap_or(0);
        }
    }
    /// Start or stop silent re-execution: no events, no stops, every line
    /// boundary, breakpoint and data change recorded as a mark.
    pub(crate) fn set_scan(&mut self, on: bool) -> Vec<super::history::Mark> {
        let a = &mut self.adapter;
        a.stops.quiet = on;
        std::mem::take(&mut a.stops.passed)
    }
    /// Advance a running entry until boundary `step`, the end of the entry
    /// or a fault. Returns the step reached.
    pub(crate) fn advance_until(&mut self, step: u64) -> u64 {
        let a = &mut self.adapter;
        while a.stops.running.is_some()
            && !a.ended
            && a.step < step
            && a.step < super::history::REPLAY_LIMIT
        {
            a.go(Some(step.min(super::history::REPLAY_LIMIT) - a.step));
            if a.waiting.is_some() && !a.wait_briefly() {
                break;
            }
        }
        a.step
    }
    /// Stop here as if a forward stop had happened, with `reason`.
    pub(crate) fn land(&mut self, reason: &str) {
        let a = &mut self.adapter;
        a.begin_pending();
        let detail = json!({"description":format!("tick {} step {}", a.ticks, a.step)});
        a.stop(reason, detail);
    }
    /// Queue a DAP event for the client.
    pub(crate) fn emit(&mut self, event: &str, body: Json) {
        self.adapter.event(event, body);
    }
    /// Let a host controller handle reverse execution across ticks.
    pub(crate) fn attach_travel(&mut self, source: std::rc::Rc<dyn super::history::Describe>) {
        self.adapter.host_travel = Some(source);
    }
    /// Capture an owned, immutable checkpoint of this idle DAP session and its VM.
    ///
    /// Preserves line/conditional/hit-count/logpoint breakpoints, hit counters,
    /// global data watches, and DAP sequence counters without retaining any live
    /// reference to `self`.
    pub fn checkpoint(&self) -> std::result::Result<PumpCheckpoint, Trap> {
        let a = &self.adapter;
        if self.state() != State::Idle
            || !a.stops.events.is_empty()
            || !a.target.args.is_empty()
            || !a.refs.is_empty()
            || a.stops.previous.is_some()
            || !a.stops.literals.borrow().is_empty()
            || a.data
                .values()
                .any(|loc| !matches!(loc, Location::Global(_)))
            || a.stops.watches
                .iter()
                .any(|w| !matches!(w.target, Location::Global(_)))
        {
            return Err(Trap::Busy);
        }
        let vm = a.target.vm.checkpoint()?;
        Ok(PumpCheckpoint {
            vm,
            ticks: a.ticks,
            entry: a.target.entry,
            seq: self.seq,
            next: a.next,
            early: a.early,
            breaks: a.stops.breaks.clone(),
            data: a.data.clone(),
            watches: a.stops.watches.clone(),
        })
    }
    /// Atomically replace this DAP session and VM from a same-world checkpoint.
    ///
    /// Rejects checkpoints from another VM world with [`Trap::ForeignSnapshot`].
    /// On any error, `self` is left unchanged.
    pub fn restore(&mut self, checkpoint: &PumpCheckpoint) -> std::result::Result<(), Trap> {
        if !self.adapter.target.vm.same_world(&checkpoint.vm) {
            return Err(Trap::ForeignSnapshot);
        }
        let mut restored = checkpoint.restore()?;
        // The snapshot ring describes this session's history, not the VM
        // state, so it survives a host rollback. The next finished tick
        // replaces any retained future.
        restored.adapter.timeline = self.adapter.timeline.take();
        *self = restored;
        Ok(())
    }
}

/// Owned, in-memory checkpoint of an idle [`Pump`] at a tick boundary.
///
/// The canonical byte image supports exact replay comparison; restoration always
/// uses the typed in-memory VM checkpoint.
#[derive(Clone)]
pub struct PumpCheckpoint {
    vm: hidl_runtime::vm::Checkpoint,
    ticks: u64,
    entry: Option<FnId>,
    seq: u64,
    next: usize,
    early: bool,
    breaks: BTreeMap<usize, Vec<Breakpoint>>,
    data: BTreeMap<String, Location>,
    watches: Vec<Watch>,
}

impl PumpCheckpoint {
    /// Access the underlying owned VM checkpoint.
    pub fn vm(&self) -> &hidl_runtime::vm::Checkpoint {
        &self.vm
    }
    /// Construct an independent idle [`Pump`] on a fresh heap allocation branch.
    pub fn restore(&self) -> std::result::Result<Pump, Trap> {
        let vm = self.vm.restore()?;
        let mut adapter = Adapter::new(Target {
            vm,
            entry: self.entry,
            args: vec![],
        });
        adapter.tick = Tick::Idle;
        adapter.stops.chatty = true;
        adapter.started = true;
        adapter.early = self.early;
        adapter.stops.breaks = self.breaks.clone();
        adapter.data = self.data.clone();
        adapter.stops.watches = self.watches.clone();
        adapter.next = self.next;
        adapter.ticks = self.ticks;
        Ok(Pump {
            adapter,
            seq: self.seq,
        })
    }
    /// Canonical same-build bytes of the idle DAP session and VM state.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = b"HIDL-DAP\x01".to_vec();
        let vm = self.vm.to_bytes();
        push_len(&mut out, vm.len());
        out.extend_from_slice(&vm);
        out.push(u8::from(self.entry.is_some()));
        if let Some(id) = self.entry {
            out.extend_from_slice(&id.0.to_le_bytes());
        }
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.ticks.to_le_bytes());
        push_len(&mut out, self.next);
        out.push(u8::from(self.early));
        push_len(&mut out, self.breaks.len());
        for (&file, list) in &self.breaks {
            push_len(&mut out, file);
            push_len(&mut out, list.len());
            for bp in list {
                push_len(&mut out, bp.id);
                push_len(&mut out, bp.line);
                out.extend_from_slice(&bp.function.map_or(u32::MAX, |id| id.0).to_le_bytes());
                out.extend_from_slice(&bp.hits.to_le_bytes());
                push_opt_str(&mut out, bp.rule.condition.as_deref());
                match bp.rule.count {
                    None => out.push(0),
                    Some(hit) => hit.encode(&mut out),
                }
                push_opt_str(&mut out, bp.rule.log.as_deref());
            }
        }
        push_len(&mut out, self.data.len());
        for (name, loc) in &self.data {
            push_str(&mut out, name);
            if let Location::Global(g) = loc {
                out.extend_from_slice(&g.0.to_le_bytes());
            }
        }
        push_len(&mut out, self.watches.len());
        for w in &self.watches {
            push_len(&mut out, w.id);
            if let Location::Global(g) = w.target {
                out.extend_from_slice(&g.0.to_le_bytes());
            }
            out.push(u8::from(w.previous.is_some()));
            if let Some(v) = &w.previous {
                hidl_runtime::vm::checkpoint::encode_value(v, &mut out);
            }
        }
        out
    }
}

fn push_len(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u64).to_le_bytes());
}
fn push_str(out: &mut Vec<u8>, s: &str) {
    push_len(out, s.len());
    out.extend_from_slice(s.as_bytes());
}
fn push_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    out.push(u8::from(s.is_some()));
    if let Some(text) = s {
        push_str(out, text);
    }
}
