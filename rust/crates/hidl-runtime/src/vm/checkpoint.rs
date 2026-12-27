//! Owned, same-build tick checkpoints. The bytes describe the checkpoint
//! for canonical comparison. Only the typed state can be used for restoration.
use super::*;
use crate::{
    Object, Snapshot,
    bindings::{Export, Kind},
    snapshot::Encoder,
};
use std::any::Any;
use std::collections::BTreeMap;

type HostSide = (
    Vec<Export>,
    Vec<(&'static str, Kind, Handle<Closure>)>,
    Option<Handle<Object>>,
);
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
    limits: Limits,
    units: UnitContext,
    globals: Vec<Option<Value>>,
    functions: Rc<Vec<Option<Handle<Closure>>>>,
    contracts: BTreeMap<u32, (Value, Type)>,
    suspended: Vec<Suspension>,
    timer_frames: u64,
    timer_nanos: u64,
    frame_timers: timers::Queue,
    duration_timers: timers::Queue,
    timer_seq: u64,
    tasks: known_tasks::SavedTasks,
    spawn_seq: u32,
    current_tick: u64,
    exports: Vec<Export>,
    hosts: Vec<(&'static str, Kind, Handle<Closure>)>,
    core: Option<Handle<Object>>,
    logs: Vec<String>,
    collection: Option<crate::Collection>,
    /// What the scripts know of the outside, see [`Outside::keep`].
    outside: Option<Rc<dyn Any>>,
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
            || !self.late.is_empty()
            || self.migrating
            || self.fault.is_some()
            || self.deferred_entry.is_some()
            || self.patch.is_some()
            || self.cancel.is_cancelled()
            || self.initialized > self.program.mir().initializers.len()
        {
            return Err(Trap::Busy);
        }
        let (exports, hosts, core) = self.host_side()?;
        Ok(Checkpoint {
            heap: self.heap.snapshot(),
            program: self.program.clone(),
            limits: self.limits,
            units: self.unit_context,
            globals: self.globals.clone(),
            functions: self.functions.clone(),
            contracts: self.contracts.borrow().clone(),
            suspended: self.suspended.clone(),
            timer_frames: self.timer_frames,
            timer_nanos: self.timer_nanos,
            frame_timers: self.frame_timers.clone(),
            duration_timers: self.duration_timers.clone(),
            timer_seq: self.timer_seq,
            tasks: self.save_tasks(),
            spawn_seq: self.concurrency.spawn_seq,
            current_tick: self.concurrency.current_tick,
            exports,
            hosts,
            core,
            logs: self.logs.clone(),
            collection: self.last_collection,
            outside: self.outside.as_ref().map(|outside| (outside.keep)(self)),
            initialized: self.initialized,
            #[cfg(feature = "debugger")]
            fuel: self.debug_fuel,
            #[cfg(feature = "vm-stats")]
            stats: self.stats,
        })
    }

    /// What the host gave this machine, as far as another one can have it too.
    fn host_side(&self) -> Checked<HostSide> {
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
        Ok((exports, hosts, core))
    }

    /// A machine for a question about this one, which may be in the middle of a
    /// call. It has the same values and functions, and whatever it does with
    /// them stays with it. It has no frames, timers or tasks.
    #[cfg(feature = "debugger")]
    pub fn aside(&self, limits: Limits) -> Checked<Vm> {
        let (exports, hosts, core) = self.host_side()?;
        let mut vm = Vm::from_shared(self.newest_program().clone(), limits)?;
        self.heap.snapshot().install(&mut vm.heap);
        vm.unit_context = self.unit_context;
        vm.globals.clone_from(&self.globals);
        vm.functions.clone_from(&self.functions);
        vm.initialized = vm.program.mir().initializers.len();
        vm.heap.reach = Reach::Nowhere;
        // Whether a task still runs is known in there too. With a flag of its own a `stop()` doesn't reach the real one.
        vm.concurrency.tasks = self.concurrency.tasks.iter().map(|(&id, task)| {
            let task = crate::task::TaskRecord { cancel: Arc::default(), ..crate::task::TaskRecord::clone(task) };
            (id, Arc::new(task))
        }).collect();
        vm.concurrency.calls.paused.clone_from(&self.concurrency.calls.paused);
        vm.give_host_side(&exports, &hosts, core)?;
        Ok(vm)
    }

    fn give_host_side(
        &mut self,
        exports: &[Export],
        hosts: &[(&'static str, Kind, Handle<Closure>)],
        core: Option<Handle<Object>>,
    ) -> Checked<()> {
        for &export in exports {
            self.bindings
                .install(export)
                .map_err(|_| Trap::InvalidProgram)?;
        }
        for &(name, kind, h) in hosts {
            let export_id = self.bindings.resolve_id(name).ok_or(Trap::InvalidProgram)?;
            let root = self.heap.root(h)?;
            self.hosts
                .0
                .insert(h.key.slot, (name, kind, export_id, root));
        }
        self.core = core.map(|h| self.heap.root(h)).transpose()?;
        Ok(())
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
        let mut restored = checkpoint.machine()?;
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
        restored.concurrency.worker_threads = self.concurrency.worker_threads;
        restored.concurrency.artificial_delay = self.concurrency.artificial_delay;
        restored.inherit_known_tasks(self);
        restored.restart_tasks();
        restored.inherit_native(self);
        restored.heap.checks_collecting |= self.heap.checks_collecting;
        restored.heap.reach = self.heap.reach;
        restored.outside = self.outside.take();
        *self = restored;
        let back = self.outside.as_ref().map(|outside| outside.back);
        if let Some((back, kept)) = back.zip(checkpoint.outside.as_deref()) {
            back(self, kept);
        }
        Ok(())
    }
}

impl Checkpoint {
    /// Construct an independent active VM. Old handles remain valid only
    /// for the slots present in this checkpoint. New allocations diverge.
    pub fn restore(&self) -> Checked<Vm> {
        let mut vm = self.machine()?;
        // The other machine still has what it knows of the outside.
        vm.heap.reach = Reach::Nowhere;
        vm.restart_tasks();
        Ok(vm)
    }

    fn machine(&self) -> Checked<Vm> {
        let mut vm = Vm::from_shared(self.program.clone(), self.limits)?;
        self.heap.install(&mut vm.heap);
        vm.unit_context = self.units;
        vm.globals.clone_from(&self.globals);
        vm.functions.clone_from(&self.functions);
        vm.contracts.get_mut().clone_from(&self.contracts);
        vm.suspended.clone_from(&self.suspended);
        vm.suspensions_moved();
        vm.timer_frames = self.timer_frames;
        vm.timer_nanos = self.timer_nanos;
        vm.frame_timers.clone_from(&self.frame_timers);
        vm.duration_timers.clone_from(&self.duration_timers);
        vm.timer_seq = self.timer_seq;
        vm.concurrency.current_tick = self.current_tick;
        vm.concurrency.spawn_seq = self.spawn_seq;
        vm.load_tasks(&self.tasks);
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
        vm.give_host_side(&self.exports, &self.hosts, self.core)?;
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

    /// The program this checkpoint restores into. All checkpoints of a machine share it, as a
    /// history keeps hundreds of them and a game has thousands of functions.
    pub fn program(&self) -> &Arc<Program> {
        &self.program
    }

    /// Tasks that had not ended at this checkpoint.
    pub fn in_flight_tasks(&self) -> Vec<crate::task::TaskDescriptor> {
        self.tasks.in_flight()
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

    /// About how much memory this checkpoint takes that `before` doesn't take already. What the rows of a page refer to
    /// is only known for the whole heap, so each page gets its share of it.
    pub fn own_bytes(&self, before: Option<&Self>) -> usize {
        let mut known = std::collections::HashSet::new();
        if let Some(before) = before {
            before.visit_pages(&mut |page, _| {
                known.insert(page);
            });
        }
        let (mut all, mut own) = (0, 0);
        self.visit_pages(&mut |page, bytes| {
            all += bytes;
            own += if known.contains(&page) { 0 } else { bytes };
        });
        let referred = self.heap.used() as u128 * own as u128 / all.max(1) as u128;
        let functions = match before {
            Some(before) if Rc::ptr_eq(&before.functions, &self.functions) => size_of_val(self.functions.as_slice()),
            _ => 0,
        };
        own + referred as usize + self.private_bytes().saturating_sub(functions)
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
        out.len(self.globals.len());
        for value in &self.globals {
            out.tag(u8::from(value.is_some()));
            if let Some(v) = value {
                out.value(v);
            }
        }
        out.len(self.functions.len());
        for h in self.functions.iter() {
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
        // A game that starts none has the state it always had, so an old recording of it still replays.
        if self.tasks.calls.has_some() {
            self.tasks.calls.encode(&mut out);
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
