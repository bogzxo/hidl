use crate::{
    Handle, Heap, SharedCase, Trap, Value,
    arena::{Key, Location},
    value::Kind,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    rc::{Rc, Weak},
};

/// What a tick does of a collection at least, in objects looked at or freed. Never a time, or the same input would not
/// give the same heap (I13). It is some tenths of a millisecond.
const SLICE: usize = 4096;

/// What a tick does on top for each object made since the last one. A whole collection looks at each object that stays and
/// frees each one that doesn't, and the next begins after twice as many new ones as stayed, so this keeps up.
const PER_ALLOCATION: usize = 2;

/// How many ticks a collection may take beyond those that looking at each object once and freeing it takes. A script that
/// makes much anew in every tick has more to look at each time than a slice allows, so without an end to the patience
/// the search would have none either.
const PATIENCE: u32 = 8;

/// How far a collection is that goes on over several ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GcPhase {
    /// None is on its way.
    #[default]
    Idle,
    /// It looks for what is still in use. Scripts go on in between, see [`Heap::write_barrier`].
    Marking,
    /// It gives back what is not. No handle leads there any more.
    Freeing,
}

/// A bit for each slot, because a state in the history has them too. Those beyond the end aren't set.
#[derive(Clone, Default)]
struct Marks(Vec<u64>);
impl Marks {
    #[inline]
    fn has(&self, slot: u32) -> bool {
        self.0.get(slot as usize / 64).is_some_and(|part| part >> (slot % 64) & 1 == 1)
    }
    /// Says whether it was not set before.
    #[inline]
    fn set(&mut self, slot: u32) -> bool {
        let at = slot as usize / 64;
        if at >= self.0.len() {
            self.0.resize(at + 1, 0);
        }
        let before = self.0[at];
        self.0[at] |= 1 << (slot % 64);
        self.0[at] != before
    }
    #[inline]
    fn clear(&mut self, slot: u32) {
        if let Some(part) = self.0.get_mut(slot as usize / 64) {
            *part &= !(1 << (slot % 64));
        }
    }
}

/// A collection that is on its way. It belongs to the state, so that going back in time goes back in here too.
#[derive(Clone, Default)]
pub(crate) struct Collecting {
    pub phase: GcPhase,
    /// What was reached, and from then on what goes and is still there.
    marks: Marks,
    /// The slots of what was reached and not looked into. One that is free again has no mark.
    pending: Vec<u32>,
    /// How many parts of `marks` have nothing more that goes.
    freed: usize,
    /// How many ticks worked on it, and after how many each one does a slice more than the one before.
    ticks: u32,
    patience: u32,
    /// What there was to say about it so far.
    survivors: usize,
    reclaimed: usize,
    freed_bytes: usize,
}

impl Collecting {
    #[inline]
    fn reach(&mut self, slot: u32) {
        if self.marks.set(slot) {
            self.pending.push(slot);
        }
    }
    /// A slot is free, and what comes into it next was not reached yet.
    #[inline]
    pub fn forget(&mut self, slot: u32) {
        self.marks.clear(slot);
    }
    pub fn bytes(&self) -> usize {
        size_of_val(&*self.marks.0) + size_of_val(&*self.pending)
    }
    pub fn encode(&self, out: &mut crate::snapshot::Encoder) {
        out.tag(self.phase as u8);
        out.len(self.marks.0.len());
        for &part in &self.marks.0 {
            out.u64(part);
        }
        out.len(self.pending.len());
        for &slot in &self.pending {
            out.u32(slot);
        }
        out.len(self.freed);
        out.u32(self.ticks);
        out.u32(self.patience);
    }
}

/// With `HIDL_GC_CHECK` set, every heap is as after [`Heap::check_collecting`].
pub(crate) static CHECKED: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("HIDL_GC_CHECK").is_some());

/// Summary returned by slab compaction (WP-2.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CompactionReport {
    pub moved_rows: usize,
    pub objects_moved: usize,
    pub maps_moved: usize,
    pub lists_moved: usize,
    pub cells_moved: usize,
    pub closures_moved: usize,
    pub coroutines_moved: usize,
}

/// One step in a "who keeps this alive" retaining path query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetainStep {
    pub root_label: Option<String>,
    pub slot: u32,
    pub kind: &'static str,
    pub edge: String,
}

/// Read-only snapshot of heap utilization and GC telemetry for `hidl-debug`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeapStats {
    pub used_bytes: usize,
    pub limit_bytes: usize,
    pub total_slots: usize,
    pub live_objects: usize,
    pub live_maps: usize,
    pub live_lists: usize,
    pub live_cells: usize,
    pub live_closures: usize,
    pub live_coroutines: usize,
    pub free_rows: usize,
    pub fragmentation: f32,
    pub gc_phase: GcPhase,
    pub major_collections: u64,
    pub compactions: u64,
    pub compacted_rows: u64,
}

type Registry = RefCell<BTreeMap<u64, Value>>;

#[derive(Default)]
pub(crate) struct Roots {
    entries: Rc<Registry>,
    next: u64,
}

struct Registration {
    entries: Weak<Registry>,
    id: u64,
}
impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(entries) = self.entries.upgrade() {
            entries.borrow_mut().remove(&self.id);
        }
    }
}

/// A host-owned reference across tick boundaries, and across the end of a
/// function a script called: a long loop can lose what it no longer has
/// itself. The last drop unregisters it. Explicit host release, continuation consumption and rewind can still
/// invalidate the handle. All accesses retain their normal generation checks.
#[must_use]
#[derive(Clone)]
pub struct Root<T> {
    handle: Handle<T>,
    _registration: Rc<Registration>,
}
impl<T: Copy> Root<T> {
    pub fn handle(&self) -> Handle<T> {
        self.handle
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    pub survivors: usize,
    pub reclaimed: usize,
    pub freed_bytes: usize,
}

impl Heap {
    /// What stays alive without any script holding it.
    fn kept(&self) -> Vec<Value> {
        let roots = self.roots.entries.borrow();
        let cases = self.state.cases.iter().filter_map(SharedCase::value);
        roots.values().cloned().chain(cases).collect()
    }
    #[cfg(all(feature = "vm", feature = "bindings"))]
    pub(crate) fn root_count(&self) -> usize {
        self.roots.entries.borrow().len()
    }
    #[cfg(feature = "debugger")]
    pub(crate) fn reload_marks(&self, vm: impl Iterator<Item = Value>) -> Result<Vec<bool>, Trap> {
        self.trace(vm.chain(self.kept()), true)
    }
    pub fn root<T: Copy>(&mut self, handle: Handle<T>) -> Result<Root<T>, Trap>
    where
        Value: From<Handle<T>>,
    {
        let value = Value::from(handle);
        self.validate(&value)?;
        let id = self.roots.next;
        self.roots.next = id.checked_add(1).ok_or(Trap::IdentityExhausted)?;
        self.roots.entries.borrow_mut().insert(id, value);
        Ok(Root {
            handle,
            _registration: Rc::new(Registration {
                id,
                entries: Rc::downgrade(&self.roots.entries),
            }),
        })
    }

    /// Count successful arena allocations since the last completed sweep.
    /// Changing the interval never triggers collection mid-tick.
    pub fn set_gc_interval(&mut self, allocations: NonZeroU64) {
        self.state.gc_interval = allocations;
        self.state.fixed_interval = true;
    }
    pub fn gc_interval(&self) -> NonZeroU64 {
        self.state.gc_interval
    }

    /// For tests, and slow: collects all the time and in the smallest steps, and before anything is freed looks whether
    /// another search, in one go, finds none of it in use.
    ///
    /// # Panics
    ///
    /// [`Self::finish_tick`] and `Vm::finish_tick` do from then on, when something in use would be freed.
    pub fn check_collecting(&mut self) {
        self.checks_collecting = true;
    }

    /// Set the dead-row fraction threshold above which [`Self::compact_if_fragmented`] runs.
    pub fn set_compact_threshold(&mut self, threshold: f32) {
        self.state.compact_threshold = threshold.clamp(0.05, 0.99);
    }

    /// How far the collection is that goes on over several ticks.
    pub fn gc_phase(&self) -> GcPhase {
        self.state.collecting.phase
    }

    /// Has to be called for every reference that is stored in something on the heap. While a collection looks for what is
    /// still in use, an object it is through with may get the last reference to one it has not seen.
    #[inline]
    pub fn write_barrier(&mut self, stored: &Value) {
        if self.gc_phase() == GcPhase::Marking
            && let Some((kind, key)) = stored.reference()
        {
            self.reach(kind, key);
        }
    }
    #[cold]
    fn reach(&mut self, kind: Kind, key: Key) {
        if self.state.table.lookup(kind, key).is_ok() {
            self.state.collecting.reach(key.slot);
        }
    }

    /// For whoever writes to objects without telling: a collection that looks for what is in use begins again.
    #[cfg(feature = "vm")]
    pub(crate) fn mark_again(&mut self) {
        if self.gc_phase() == GcPhase::Marking {
            self.state.collecting = Collecting::default();
        }
    }

    /// Compact all slabs, relocating live rows down and updating handle-table entries
    /// without invalidating any live handles (WP-2.7).
    pub fn compact_slabs(&mut self) -> Result<CompactionReport, Trap> {
        let mut report = CompactionReport::default();
        // Rows move, and an entry has an address in one.
        self.known.forget_all();
        let table = &mut self.state.table;
        let slabs = &mut self.state.slabs;
        report.objects_moved = slabs.objects.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Object, row);
        });
        report.maps_moved = slabs.maps.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Map, row);
        });
        report.lists_moved = slabs.lists.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::List, row);
        });
        report.cells_moved = slabs.cells.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Cell, row);
        });
        report.closures_moved = slabs.closures.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Closure, row);
        });
        report.coroutines_moved = slabs.coroutines.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Coroutine, row);
        });
        let frozens_moved = slabs.frozens.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Frozen, row);
        });
        let buffers_moved = slabs.buffers.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Buffer, row);
        });
        let tasks_moved = slabs.tasks.compact_with(|slot, row| {
            table.slots[slot as usize].location = Location::Occupied(Kind::Task, row);
        });
        report.moved_rows = report.objects_moved
            + report.maps_moved
            + report.lists_moved
            + report.cells_moved
            + report.closures_moved
            + report.coroutines_moved
            + frozens_moved
            + buffers_moved
            + tasks_moved;
        if report.moved_rows > 0 {
            self.compactions = self.compactions.saturating_add(1);
            self.compacted_rows = self.compacted_rows.saturating_add(report.moved_rows as u64);
        }
        Ok(report)
    }

    /// Compact slabs only if total slab fragmentation exceeds `compact_threshold`
    /// and at least 64 rows exist.
    pub fn compact_if_fragmented(&mut self) -> Result<Option<CompactionReport>, Trap> {
        let s = self.stats();
        let total_rows = s.live_objects
            + s.live_maps
            + s.live_lists
            + s.live_cells
            + s.live_closures
            + s.live_coroutines
            + s.free_rows;
        if total_rows >= 64 && s.fragmentation >= self.state.compact_threshold {
            Ok(Some(self.compact_slabs()?))
        } else {
            Ok(None)
        }
    }

    /// Set the active source line for per-line allocation counting (0 disables).
    pub fn set_alloc_site(&mut self, line: u32) {
        self.alloc_site_line = line;
    }

    /// Per-line allocation counts collected by the heap inspector.
    pub fn alloc_counts_by_line(&self) -> &BTreeMap<u32, u64> {
        &self.alloc_counts_by_line
    }

    /// Clear per-line allocation counts.
    pub fn clear_alloc_counts(&mut self) {
        self.alloc_counts_by_line.clear();
    }

    /// Collect a read-only summary of heap usage, generations, and fragmentation.
    pub fn stats(&self) -> HeapStats {
        let slabs = &self.state.slabs;
        let (lo, fo) = slabs.objects.counts();
        let (lm, fm) = slabs.maps.counts();
        let (ll, fl) = slabs.lists.counts();
        let (lc, fc) = slabs.cells.counts();
        let (lcl, fcl) = slabs.closures.counts();
        let (lco, fco) = slabs.coroutines.counts();
        let live_total = lo + lm + ll + lc + lcl + lco;
        let free_rows = fo + fm + fl + fc + fcl + fco;
        let total_rows = live_total + free_rows;
        let fragmentation = if total_rows == 0 {
            0.0
        } else {
            free_rows as f32 / total_rows as f32
        };
        HeapStats {
            used_bytes: self.state.used,
            limit_bytes: self.state.limit,
            total_slots: self.state.table.slots.len(),
            live_objects: lo,
            live_maps: lm,
            live_lists: ll,
            live_cells: lc,
            live_closures: lcl,
            live_coroutines: lco,
            free_rows,
            fragmentation,
            gc_phase: self.gc_phase(),
            major_collections: self.major_collections,
            compactions: self.compactions,
            compacted_rows: self.compacted_rows,
        }
    }

    /// Breadth-first "who keeps this alive" query from named roots to `target`.
    /// Returns `Ok(None)` if `target` is unreachable from the supplied roots.
    pub fn retaining_path(
        &self,
        roots: impl Iterator<Item = (String, Value)>,
        target: &Value,
    ) -> Result<Option<Vec<RetainStep>>, Trap> {
        let Some((_tkind, target_key)) = target.reference() else {
            return Ok(None);
        };
        self.validate(target)?;
        let table = &self.state.table;
        let slabs = &self.state.slabs;
        let n = table.slots.len();
        let mut parent: Vec<Option<(Option<u32>, Option<String>, &'static str, String)>> =
            vec![None; n];
        let mut queue: VecDeque<(u32, Kind, usize)> = VecDeque::new();
        let kind_name = |k: Kind| match k {
            Kind::Object => "object",
            Kind::Map => "map",
            Kind::List => "list",
            Kind::Cell => "cell",
            Kind::Closure => "closure",
            Kind::Coroutine => "coroutine",
            Kind::Frozen => "frozen",
            Kind::Buffer => "buffer",
            Kind::Task => "task",
        };
        let host_roots = self.roots.entries.borrow();
        let all_roots = roots.chain(
            host_roots
                .iter()
                .map(|(id, v)| (format!("host_root:{id}"), v.clone())),
        );
        for (label, value) in all_roots {
            if let Some((kind, key)) = value.reference()
                && let Ok(row) = table.lookup(kind, key)
            {
                let idx = key.slot as usize;
                if parent[idx].is_none() {
                    parent[idx] = Some((None, Some(label), kind_name(kind), String::from("root")));
                    queue.push_back((key.slot, kind, row));
                }
            }
        }
        let mut found = false;
        while let Some((slot, kind, row)) = queue.pop_front() {
            if slot == target_key.slot {
                found = true;
                break;
            }
            let mut visit = |edge: String, value: &Value| {
                if let Some((ckind, ckey)) = value.reference()
                    && let Ok(crow) = table.lookup(ckind, ckey)
                {
                    let cidx = ckey.slot as usize;
                    if parent[cidx].is_none() {
                        parent[cidx] = Some((Some(slot), None, kind_name(ckind), edge));
                        queue.push_back((ckey.slot, ckind, crow));
                    }
                }
            };
            match kind {
                Kind::Object => slabs.objects[row]
                    .data
                    .iter()
                    .for_each(|(k, v)| visit(format!(".{}", k.as_str()), v)),
                Kind::Map => slabs.maps[row]
                    .data
                    .iter()
                    .for_each(|(k, v)| visit(format!("[{:?}]", k.as_str()), v)),
                Kind::List => slabs.lists[row]
                    .data
                    .iter()
                    .enumerate()
                    .for_each(|(i, v)| visit(format!("[{i}]"), v)),
                Kind::Cell => visit(String::from("*cell"), &slabs.cells[row].data),
                Kind::Closure => slabs.closures[row]
                    .data
                    .captures
                    .iter()
                    .enumerate()
                    .for_each(|(i, &c)| visit(format!("capture[{i}]"), &Value::Cell(c))),
                Kind::Coroutine => slabs.coroutines[row]
                    .data
                    .stack
                    .iter()
                    .enumerate()
                    .for_each(|(i, v)| visit(format!("stack[{i}]"), v)),
                Kind::Frozen | Kind::Buffer | Kind::Task => {}
            }
        }
        if !found {
            return Ok(None);
        }
        let mut path = Vec::new();
        let mut cursor = Some(target_key.slot);
        while let Some(slot) = cursor {
            if let Some((prev, root_label, kind, edge)) = parent[slot as usize].clone() {
                path.push(RetainStep {
                    root_label,
                    slot,
                    kind,
                    edge,
                });
                cursor = prev;
            } else {
                break;
            }
        }
        path.reverse();
        Ok(Some(path))
    }

    /// Tick boundary for an independent heap. VM heaps must enumerate their
    /// registers and other internal roots through Vm::finish_tick.
    pub fn finish_tick(&mut self) -> Result<Option<Collection>, Trap> {
        if self.managed {
            return Err(Trap::ManagedHeap);
        }
        self.collect_due(std::iter::empty, |_| {})
    }

    /// Whether a collection should begin, or is on its way.
    #[inline]
    pub(crate) fn collection_due(&self) -> bool {
        self.gc_phase() != GcPhase::Idle
            || self.allocations() - self.state.last_gc >= self.state.gc_interval.get()
            || self.is_full()
            || self.checks_collecting
    }

    /// Does a part of a collection at the end of a tick, and says what the whole of it did when that was the last part.
    /// The one for whom `roots` are all it gets to by itself calls this in every tick while [`Self::collection_due`].
    ///
    /// `gone` is told the slot of each list and map that is freed.
    ///
    /// A small heap is done in one go, and so is one with an interval of its own, or with little room left. When
    /// it filled up in the tick, all goes that nobody has any more.
    pub(crate) fn collect_due<I: Iterator<Item = Value>>(
        &mut self,
        roots: impl Fn() -> I,
        mut gone: impl FnMut(u32),
    ) -> Result<Option<Collection>, Trap> {
        let made = self.state.nursery.len();
        self.state.nursery.clear();
        if !self.collection_due() {
            return Ok(None);
        }
        let now = self.allocations();
        let at_once = self.state.fixed_interval || self.is_full() || self.is_nearly_full();
        let mut before = Collecting::default();
        if at_once {
            match self.gc_phase() {
                GcPhase::Idle => {}
                // A search that was begun may have reached what is dead by now, and there is no room to keep that. The new
                // one ends in this tick.
                GcPhase::Marking => self.state.collecting = Collecting::default(),
                // What is given back already is only what was dead when the search ended. There has to be more.
                GcPhase::Freeing => {
                    let mut all = usize::MAX;
                    self.free_dead(&mut all, &mut gone)?;
                    before = std::mem::take(&mut self.state.collecting);
                }
            }
        }
        let slice = if self.checks_collecting { 16 } else { SLICE };
        if self.gc_phase() == GcPhase::Idle {
            let mut marks = Marks::default();
            let parts = self.state.table.slots.len().div_ceil(64);
            marks.0.try_reserve_exact(parts)?;
            marks.0.resize(parts, 0);
            self.state.collecting = Collecting {
                phase: GcPhase::Marking,
                marks,
                patience: PATIENCE.saturating_add((self.state.table.slots.len() / slice * 2) as u32),
                ..Collecting::default()
            };
        }
        let collecting = &mut self.state.collecting;
        let late = collecting.ticks.saturating_sub(collecting.patience);
        collecting.ticks = collecting.ticks.saturating_add(1);
        let mut budget = if at_once {
            usize::MAX
        } else {
            let made = if self.checks_collecting { 0 } else { made.saturating_mul(PER_ALLOCATION) };
            slice.saturating_add(made).saturating_mul(late as usize + 1)
        };
        if self.gc_phase() == GcPhase::Marking {
            if !self.mark(&roots, &mut budget) {
                return Ok(None);
            }
            if self.checks_collecting {
                self.check_marks(&roots)?;
            }
            self.give_up_dead();
        }
        if !self.free_dead(&mut budget, &mut gone)? {
            return Ok(None);
        }
        let done = std::mem::take(&mut self.state.collecting);
        self.state.last_gc = now;
        self.major_collections = self.major_collections.saturating_add(1);
        if !self.state.fixed_interval {
            // Amortize a full trace over twice the live set, capped at one
            // allocation per remaining KiB. A nearly full heap gets short
            // intervals even when most objects survived.
            let room = ((self.state.limit - self.used_bytes()) / 1024).max(1);
            let next = done.survivors.saturating_mul(2).max(8192).min(room);
            self.state.gc_interval = NonZeroU64::new(next as u64).unwrap();
        }
        Ok(Some(Collection {
            survivors: done.survivors,
            reclaimed: before.reclaimed + done.reclaimed,
            freed_bytes: before.freed_bytes + done.freed_bytes,
        }))
    }

    /// Reclaims in the middle of a call what it has made and nothing leads to any more. `since` is how long the list of
    /// young slots was when the call began. What was there before stays, because the host may hold on to it until the tick
    /// is over, and so does all that leads from there.
    #[cfg(feature = "vm")]
    pub(crate) fn collect_since(
        &mut self,
        since: usize,
        vm: impl Iterator<Item = Value>,
    ) -> Result<Collection, Trap> {
        let young = self.state.nursery.get(since..).unwrap_or_default();
        let marks = self.trace_with(vm.chain(self.kept()), Some(young), false)?;
        let before = self.used_bytes();
        let young = self
            .state
            .nursery
            .split_off(since.min(self.state.nursery.len()));
        let (mut survivors, mut reclaimed) = (0, 0);
        for slot in young {
            // A slot is in there twice if what had it first was released.
            let Location::Occupied(kind, row) = self.state.table.slots[slot as usize].location
            else {
                continue;
            };
            if marks[slot as usize] {
                self.state.nursery.push(slot);
                survivors += 1;
            } else {
                self.remove_row(kind, row as usize)?;
                reclaimed += 1;
            }
        }
        self.set_soft_limit();
        Ok(Collection {
            survivors,
            reclaimed,
            freed_bytes: before - self.used_bytes(),
        })
    }

    /// An eighth of the room is left. What is dead has to go now.
    fn is_nearly_full(&self) -> bool {
        self.state.limit - self.state.used < self.state.limit / 8
    }

    /// Looks into objects that were reached, until none is left or the budget is used up. Says whether none is left.
    ///
    /// What has no object around it, such as registers, is changed without a barrier. So the roots are looked at last too,
    /// in the same tick in which the search ends.
    fn mark<I: Iterator<Item = Value>>(&mut self, roots: &impl Fn() -> I, budget: &mut usize) -> bool {
        let mut roots_seen = false;
        loop {
            let table = &self.state.table;
            let slabs = &self.state.slabs;
            let collecting = &mut self.state.collecting;
            let Some(slot) = collecting.pending.pop() else {
                if roots_seen {
                    return true;
                }
                roots_seen = true;
                for (kind, key) in roots().chain(self.kept()).filter_map(|root| root.reference()) {
                    self.reach(kind, key);
                }
                continue;
            };
            if *budget == 0 {
                collecting.pending.push(slot);
                return false;
            }
            // It may have been freed since, by the host or because a script went on.
            let Location::Occupied(kind, row) = table.slots[slot as usize].location else {
                continue;
            };
            if !collecting.marks.has(slot) {
                continue;
            }
            let row = row as usize;
            // A host release or restore can leave stale edges. They cannot
            // retain a newer allocation even if its slot is already marked.
            let mut reach = |value: &Value| {
                if let Some((kind, key)) = value.reference()
                    && table.lookup(kind, key).is_ok()
                {
                    collecting.reach(key.slot);
                }
            };
            let held = match kind {
                Kind::Object => {
                    let fields = &slabs.objects[row].data;
                    fields.iter().for_each(|(_, v)| reach(v));
                    fields.0.len()
                }
                Kind::Map => {
                    let fields = &slabs.maps[row].data;
                    fields.iter().for_each(|(_, v)| reach(v));
                    fields.0.len()
                }
                Kind::List => {
                    let values = &slabs.lists[row].data;
                    values.iter().for_each(reach);
                    values.len()
                }
                Kind::Cell => {
                    reach(&slabs.cells[row].data);
                    1
                }
                Kind::Closure => {
                    let captures = &slabs.closures[row].data.captures;
                    captures.iter().for_each(|&cell| reach(&Value::Cell(cell)));
                    captures.len()
                }
                Kind::Coroutine => {
                    let stack = &slabs.coroutines[row].data.stack;
                    stack.iter().for_each(reach);
                    stack.len()
                }
                Kind::Frozen | Kind::Buffer | Kind::Task => 0,
            };
            *budget = budget.saturating_sub(1 + held / 8);
        }
    }

    /// Whether everything in use was reached, by a search in one go.
    fn check_marks<I: Iterator<Item = Value>>(&self, roots: &impl Fn() -> I) -> Result<(), Trap> {
        let marks = &self.state.collecting.marks;
        for (slot, used) in self.trace(roots().chain(self.kept()), false)?.into_iter().enumerate() {
            assert!(
                !used || marks.has(slot as u32),
                "a collection would free slot {slot}, which is in use: {:?}",
                self.state.table.slots[slot].location,
            );
        }
        Ok(())
    }

    /// From here on no handle leads to what was not reached, as if it was gone already.
    fn give_up_dead(&mut self) {
        let collecting = &mut self.state.collecting;
        let slots = &mut self.state.table.slots;
        for (index, slot) in (0..).zip(slots.iter_mut()) {
            if !matches!(slot.location, Location::Occupied(..)) {
                continue;
            }
            if collecting.marks.has(index) {
                collecting.marks.clear(index);
                collecting.survivors += 1;
                continue;
            }
            collecting.marks.set(index);
            // Compiled code would find it by its address.
            self.known.forget(index);
            // The last one is never used again when it is freed.
            slot.generation = slot.generation.saturating_add(1);
        }
        collecting.phase = GcPhase::Freeing;
    }

    /// Gives back what was given up, the lowest first and as far as the budget goes. Says whether that was all.
    fn free_dead(&mut self, budget: &mut usize, mut gone: impl FnMut(u32)) -> Result<bool, Trap> {
        let before = self.used_bytes();
        let done = loop {
            let collecting = &mut self.state.collecting;
            let Some(&part) = collecting.marks.0.get(collecting.freed) else {
                break true;
            };
            if part == 0 {
                collecting.freed += 1;
                continue;
            }
            if *budget == 0 {
                break false;
            }
            *budget -= 1;
            let slot = collecting.freed as u32 * 64 + part.trailing_zeros();
            let Location::Occupied(kind, row) = self.state.table.slots[slot as usize].location else {
                unreachable!("a mark goes with what it is for");
            };
            // This takes the mark away.
            self.remove_row(kind, row as usize)?;
            if matches!(kind, Kind::List | Kind::Map) {
                gone(slot);
            }
            self.state.collecting.reclaimed += 1;
        };
        self.state.collecting.freed_bytes += before - self.used_bytes();
        Ok(done)
    }
}
