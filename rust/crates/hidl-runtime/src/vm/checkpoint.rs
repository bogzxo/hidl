//! Owned, same-build tick checkpoints. The bytes describe the checkpoint
//! for canonical comparison. Only the typed state can be used for restoration.
use super::*;
use crate::{
    Object, Snapshot,
    bindings::{Export, Kind},
    snapshot::Encoder,
};
use std::collections::BTreeMap;

type Checked<T> = std::result::Result<T, Trap>;

/// Owned, immutable in-memory snapshot of a quiescent [`Vm`] at a tick boundary.
///
/// Holds no reference to any live mutable [`Vm`]. Restoring produces an
/// independent [`Vm`] on a fresh allocation branch while preserving handles
/// already live at the checkpoint.
#[derive(Clone)]
pub struct Checkpoint {
    heap: Snapshot,
    program: Arc<Program>,
    program_rc: Rc<Program>,
    limits: Limits,
    units: UnitContext,
    globals: Vec<Option<Value>>,
    functions: Vec<Option<Handle<Closure>>>,
    contracts: BTreeMap<u32, (Value, Type)>,
    suspended: Vec<Suspension>,
    timer_frames: u64,
    timer_nanos: u64,
    timer_deadlines: BTreeMap<u32, (u32, u64)>,
    frame_timers: BTreeMap<(u64, u64), Handle<Coroutine>>,
    duration_timers: BTreeMap<(u64, u64), Handle<Coroutine>>,
    timer_keys: BTreeMap<u32, (u32, u64, u64)>,
    timer_seq: u64,
    in_flight_tasks: Vec<crate::task::TaskDescriptor>,
    task_replay_log: Vec<crate::task::TaskReplayEntry>,
    spawn_seq: u32,
    current_tick: u64,
    exports: Vec<Export>,
    hosts: Vec<(&'static str, Kind, Handle<Closure>)>,
    core: Option<Handle<Object>>,
    logs: Vec<String>,
    collection: Option<crate::Collection>,
    initialized: usize,
    #[cfg(feature = "debugger")]
    fuel: Option<u8>,
    #[cfg(feature = "vm-stats")]
    stats: VmStats,
}

impl Vm {
    /// Capture an owned checkpoint at a clean tick boundary.
    ///
    /// A fresh VM whose module initializers have not all run is also a clean
    /// boundary: restoring it runs the remaining initializers on the next
    /// entry, exactly as the original would (WP-5.4 entry origins).
    /// Only clean boundaries and stateless core exports can be reconstructed.
    /// An unowned root or arbitrary stateful host callback requires an explicit codec.
    pub fn checkpoint(&self) -> Checked<Checkpoint> {
        if self.status != Status::Ready
            || self.steps != 0
            || !self.frames.is_empty()
            || !self.regs.is_empty()
            || !self.scratch.is_empty()
            || self.current.is_some()
            || self.migrating
            || self.fault.is_some()
            || self.deferred_entry.is_some()
            || self.patch.is_some()
            || self.cancel.load(Ordering::Relaxed)
            || self.initialized > self.program.mir().initializers.len()
        {
            return Err(Trap::Busy);
        }
        #[cfg(feature = "staging")]
        if self.staged_bytes.is_some() {
            return Err(Trap::Busy);
        }
        let exports = self
            .bindings
            .checkpoint_exports()
            .ok_or(Trap::InvalidProgram)?;
        if self.heap.root_count() != self.hosts.0.len() + usize::from(self.core.is_some()) {
            return Err(Trap::InvalidProgram);
        }
        let mut hosts = Vec::with_capacity(self.hosts.0.len());
        for &(name, kind, _export_id, ref root) in self.hosts.0.values() {
            if !exports.iter().any(|e| e.name() == name && e.kind() == kind) {
                return Err(Trap::InvalidProgram);
            }
            self.heap.closure(root.handle())?;
            hosts.push((name, kind, root.handle()));
        }
        let core = match &self.core {
            Some(root) => {
                self.heap.object(root.handle())?;
                Some(root.handle())
            }
            None => None,
        };
        Ok(Checkpoint {
            heap: self.heap.snapshot(),
            program: self.program.clone(),
            program_rc: Rc::new((*self.program).clone()),
            limits: self.limits,
            units: self.unit_context,
            globals: self.globals.clone(),
            functions: self.functions.clone(),
            contracts: self.contracts.borrow().clone(),
            suspended: self.suspended.clone(),
            timer_frames: self.timer_frames,
            timer_nanos: self.timer_nanos,
            timer_deadlines: self.timer_deadlines.clone(),
            frame_timers: self.frame_timers.clone(),
            duration_timers: self.duration_timers.clone(),
            timer_keys: self.timer_keys.clone(),
            timer_seq: self.timer_seq,
            in_flight_tasks: self.snapshot_in_flight_tasks(),
            task_replay_log: self.concurrency.replay_log.clone(),
            spawn_seq: self.concurrency.spawn_seq,
            current_tick: self.concurrency.current_tick,
            exports,
            hosts,
            core,
            logs: self.logs.clone(),
            collection: self.last_collection,
            initialized: self.initialized,
            #[cfg(feature = "debugger")]
            fuel: self.debug_fuel,
            #[cfg(feature = "vm-stats")]
            stats: self.stats,
        })
    }

    /// Whether `checkpoint` belongs to this VM's world identity.
    pub fn same_world(&self, checkpoint: &Checkpoint) -> bool {
        self.heap.world == checkpoint.heap.world()
    }

    /// Atomically replace this VM's state from a same-world checkpoint.
    ///
    /// Rejects checkpoints from another world with [`Trap::ForeignSnapshot`].
    /// On any error, `self` is left unchanged.
    pub fn restore(&mut self, checkpoint: &Checkpoint) -> Checked<()> {
        if !self.same_world(checkpoint) {
            return Err(Trap::ForeignSnapshot);
        }
        let mut restored = checkpoint.restore()?;
        // Heatmaps and allocation counts are host telemetry: they keep
        // accumulating across a scrub of the same program.
        if let Some(c) = self.counters.take()
            && Arc::ptr_eq(&c.program, &restored.program)
        {
            restored.counters = Some(c);
        }
        // Preserve worker execution counts across scrubs of the same program.
        let worker_hits = std::mem::take(&mut self.concurrency.worker_hits);
        restored.concurrency.worker_hits = worker_hits;
        // Preserve the full recorded replay log across a rewind so replay delivers
        // every in-flight task on the exact same completion tick!
        if !self.concurrency.replay_log.is_empty() {
            restored.concurrency.replay_mode = Some(self.concurrency.replay_log.clone());
        } else if self.concurrency.replay_mode.is_some() {
            restored.concurrency.replay_mode = self.concurrency.replay_mode.clone();
        }
        restored.inherit_native(self);
        *self = restored;
        Ok(())
    }
}

impl Checkpoint {
    /// Construct an independent active VM. Old handles remain valid only
    /// for the slots present in this checkpoint. New allocations diverge.
    pub fn restore(&self) -> Checked<Vm> {
        let mut vm = Vm::from_shared_arc(self.program.clone(), self.limits)?;
        self.heap.install(&mut vm.heap);
        vm.unit_context = self.units;
        vm.globals.clone_from(&self.globals);
        vm.functions.clone_from(&self.functions);
        vm.contracts.get_mut().clone_from(&self.contracts);
        vm.suspended.clone_from(&self.suspended);
        vm.timer_frames = self.timer_frames;
        vm.timer_nanos = self.timer_nanos;
        vm.timer_deadlines.clone_from(&self.timer_deadlines);
        vm.frame_timers.clone_from(&self.frame_timers);
        vm.duration_timers.clone_from(&self.duration_timers);
        vm.timer_keys.clone_from(&self.timer_keys);
        vm.timer_seq = self.timer_seq;
        vm.concurrency.current_tick = self.current_tick;
        vm.concurrency.spawn_seq = self.spawn_seq;
        vm.concurrency.replay_log.clone_from(&self.task_replay_log);
        for desc in &self.in_flight_tasks {
            vm.concurrency.tasks.insert(
                desc.id,
                crate::task::TaskRecord {
                    id: desc.id,
                    name: format!("inflight:{}:{}", desc.id.spawn_tick, desc.id.spawn_seq),
                    descriptor: Some(desc.clone()),
                    owner: desc.owner,
                    cancel: Arc::new(AtomicBool::new(false)),
                    deliver_after_tick: desc.deliver_after_tick,
                    deadline_tick: desc.deadline_tick,
                    deadline_nanos: desc.deadline_nanos,
                    combinator: None,
                    status: crate::task::TaskStatus::Running,
                    delivered: false,
                },
            );
        }
        vm.initialized = self.initialized;
        vm.logs.clone_from(&self.logs);
        vm.last_collection = self.collection;
        #[cfg(feature = "debugger")]
        {
            vm.debug_fuel = self.fuel;
        }
        #[cfg(feature = "vm-stats")]
        {
            vm.stats = self.stats;
        }
        for &export in &self.exports {
            vm.bindings
                .install(export)
                .map_err(|_| Trap::InvalidProgram)?;
        }
        for &(name, kind, h) in &self.hosts {
            let export_id = vm.bindings.resolve_id(name).ok_or(Trap::InvalidProgram)?;
            vm.hosts
                .0
                .insert(h.key.slot, (name, kind, export_id, vm.heap.root(h)?));
        }
        vm.core = self.core.map(|h| vm.heap.root(h)).transpose()?;
        Ok(vm)
    }

    /// Canonical same-build byte representation for replay comparison.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.encode(true)
    }

    /// Canonical bytes of the mutable script state only. The program image
    /// is the same for every tick of one build, so per-tick replay checks
    /// (WP-5.2) compare this instead of re-encoding the program each tick.
    /// A suspension running a program other than the current one (after a
    /// hot reload) still encodes that program in full.
    pub fn to_state_bytes(&self) -> Vec<u8> {
        self.encode(false)
    }

    /// The heap snapshot inside this checkpoint.
    pub fn heap(&self) -> &Snapshot {
        &self.heap
    }

    /// The program this checkpoint restores into (backward-compatible `Rc` view).
    pub fn program(&self) -> &Rc<Program> {
        &self.program_rc
    }

    /// The thread-safe shared `Arc<Program>` this checkpoint restores into.
    pub fn program_arc(&self) -> &Arc<Program> {
        &self.program
    }

    /// In-flight worker task descriptors captured at this checkpoint.
    pub fn in_flight_tasks(&self) -> &[crate::task::TaskDescriptor] {
        &self.in_flight_tasks
    }

    /// Visit shared heap pages (see [`Snapshot::visit_pages`]).
    pub fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        self.heap.visit_pages(visit);
    }

    /// Shallow bytes copied (not shared) into this checkpoint.
    pub fn private_bytes(&self) -> usize {
        self.heap.private_bytes()
            + size_of_val(self.globals.as_slice())
            + size_of_val(self.functions.as_slice())
            + self.suspended.len() * size_of::<Suspension>()
            + self.logs.iter().map(String::len).sum::<usize>()
    }

    fn encode(&self, full: bool) -> Vec<u8> {
        let mut out = Encoder(if full {
            b"HIDL-VM\x01".to_vec()
        } else {
            b"HIDL-VS\x01".to_vec()
        });
        let heap = self.heap.to_bytes();
        out.len(heap.len());
        out.0.extend(heap);
        if full {
            program(&mut out, &self.program);
        }
        out.len(self.limits.depth);
        out.u64(self.limits.steps);
        out.len(self.limits.registers);
        out.len(self.limits.heap_bytes);
        for v in [
            self.units.dpi,
            self.units.em_px,
            self.units.extent_px,
            self.units.frames_per_second,
        ] {
            out.tag(u8::from(v.is_some()));
            if let Some(x) = v {
                out.u64(x.to_bits());
            }
        }
        out.u64(self.timer_frames);
        out.u64(self.timer_nanos);
        if !self.timer_deadlines.is_empty() {
            out.tag(b'T');
            out.len(self.timer_deadlines.len());
            for (&slot, &(kind, deadline)) in &self.timer_deadlines {
                out.u32(slot);
                out.u32(kind);
                out.u64(deadline);
            }
        }
        out.len(self.globals.len());
        for value in &self.globals {
            out.tag(u8::from(value.is_some()));
            if let Some(v) = value {
                out.value(v);
            }
        }
        out.len(self.functions.len());
        for h in &self.functions {
            out.tag(u8::from(h.is_some()));
            if let Some(h) = h {
                out.key(h.key);
            }
        }
        out.len(self.contracts.len());
        for (&slot, (v, ty)) in &self.contracts {
            out.u32(slot);
            out.value(v);
            text(&mut out, &format!("{ty:?}"));
        }
        out.len(self.suspended.len());
        for s in &self.suspended {
            if full {
                program(&mut out, &s.program);
            } else if Arc::ptr_eq(&s.program, &self.program) {
                out.tag(0);
            } else {
                out.tag(1);
                program(&mut out, &s.program);
            }
            out.key(s.handle.key);
            out.key(s.waiting.key);
            out.len(s.frames.len());
            for f in &s.frames {
                out.u32(f.function.0);
                out.u32(f.version);
                out.u32(f.pc);
                out.len(f.base);
            }
            out.len(s.handlers.len());
            for h in &s.handlers {
                out.u32(h.frame);
                out.u32(h.pc);
                out.u32(u32::from(h.dst));
            }
        }
        out.tag(u8::from(self.core.is_some()));
        if let Some(h) = self.core {
            out.key(h.key);
        }
        out.len(self.exports.len());
        for e in &self.exports {
            text(&mut out, e.name());
            text(&mut out, e.result());
            out.len(e.params().len());
            for (n, t) in e.params() {
                text(&mut out, n);
                text(&mut out, t);
            }
        }
        out.len(self.hosts.len());
        for &(name, kind, h) in &self.hosts {
            text(&mut out, name);
            out.tag(kind as u8);
            out.key(h.key);
        }
        out.len(self.logs.len());
        for s in &self.logs {
            text(&mut out, s);
        }
        text(&mut out, &format!("{:?}", self.collection));
        out.len(self.initialized);
        #[cfg(feature = "debugger")]
        text(&mut out, &format!("{:?}", self.fuel));
        #[cfg(feature = "vm-stats")]
        text(&mut out, &format!("{:?}", self.stats));
        out.0
    }
}

/// Append the canonical same-build encoding of one [`Value`] (excluding host
/// allocation-branch guards) for downstream checkpoint serializers.
pub fn encode_value(value: &Value, out: &mut Vec<u8>) {
    let mut enc = Encoder(std::mem::take(out));
    enc.value(value);
    *out = enc.0;
}

fn text(out: &mut Encoder, s: &str) {
    out.len(s.len());
    out.0.extend(s.as_bytes());
}

fn program(out: &mut Encoder, p: &Program) {
    // The compiler's program contains only owned, ordered data. Include the
    // complete image, debug symbols, slot maps and source even after reload.
    text(out, &format!("{p:?}"));
}
