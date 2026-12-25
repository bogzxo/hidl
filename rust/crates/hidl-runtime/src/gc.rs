use crate::{
    Handle, Heap, SharedCase, Trap, Value,
    arena::{Location, OLD_GEN, YOUNG_GEN},
    value::Kind,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    rc::{Rc, Weak},
};

/// Default deterministic work-unit budget per incremental old-space GC slice
/// at tick boundaries (approximates ~0.5 ms without ever reading wall-clock time, I13).
pub const DEFAULT_OLD_GC_BUDGET: usize = 2048;

/// Current phase of the incremental old-space mark-sweep collector (WP-2.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GcPhase {
    #[default]
    Idle,
    Marking,
    Sweeping,
}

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
    pub nursery_len: usize,
    pub old_gen_count: usize,
    pub remembered_len: usize,
    pub free_rows: usize,
    pub fragmentation: f32,
    pub gc_phase: GcPhase,
    pub gc_step_budget: usize,
    pub minor_collections: u64,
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

    /// Set the deterministic work-unit budget for incremental old-space GC slices.
    pub fn set_gc_step_budget(&mut self, budget: usize) {
        self.state.gc_step_budget = budget.max(1);
    }
    pub fn gc_step_budget(&self) -> usize {
        self.state.gc_step_budget
    }

    /// Set the dead-row fraction threshold above which [`Self::compact_if_fragmented`] runs.
    pub fn set_compact_threshold(&mut self, threshold: f32) {
        self.state.compact_threshold = threshold.clamp(0.05, 0.99);
    }

    /// Current incremental old-space collection phase.
    pub fn gc_phase(&self) -> GcPhase {
        self.state.gc_phase
    }

    /// Write barrier invoked on every reference store into a heap container.
    /// Tracks old-to-young edges in the remembered set and preserves incremental
    /// tri-color marking invariants when an old-space mark is active.
    #[inline]
    pub fn write_barrier(&mut self, container_slot: u32, stored: &Value) {
        if let Some((_kind, target_key)) = stored.reference() {
            self.stored_in(container_slot, target_key.slot);
        }
    }

    /// The write barrier by the slot of what was stored.
    #[inline]
    pub(crate) fn stored_in(&mut self, container_slot: u32, target_slot: u32) {
        let Some(container) = self.state.table.slots.get(container_slot as usize) else {
            return;
        };
        let Some(target) = self.state.table.slots.get(target_slot as usize) else {
            return;
        };
        if container.gen_age == OLD_GEN && target.gen_age == YOUNG_GEN {
            let slot = container_slot as usize;
            if slot >= self.state.remembered_bits.len() {
                self.state.remembered_bits.resize(slot + 1, false);
            }
            if !self.state.remembered_bits[slot] {
                self.state.remembered_bits[slot] = true;
                self.state.remembered.push(container_slot);
            }
        }
        // Incremental marking insertion barrier: shade white target gray.
        if self.state.gc_phase == GcPhase::Marking
            && (target_slot as usize) < self.state.gc_marks.len()
            && !self.state.gc_marks[target_slot as usize]
            && let Location::Occupied(tkind, trow) = target.location
        {
            self.state.gc_marks[target_slot as usize] = true;
            self.state.gc_worklist.push((tkind, trow as usize));
        }
    }

    /// End-of-tick minor collection over the per-tick nursery (WP-2.7).
    /// Surviving nursery objects are promoted to old space and dead nursery
    /// objects are reclaimed. Never uses wall-clock time (I13).
    pub fn minor_collect(&mut self, vm: impl Iterator<Item = Value>) -> Result<Collection, Trap> {
        if self.state.nursery.is_empty() {
            return Ok(Collection {
                survivors: 0,
                reclaimed: 0,
                freed_bytes: 0,
            });
        }
        let table = &self.state.table;
        let slabs = &self.state.slabs;
        let mut is_young = vec![false; table.slots.len()];
        for &slot in &self.state.nursery {
            if let Some(flag) = is_young.get_mut(slot as usize) {
                *flag = true;
            }
        }
        let mut marked = vec![false; table.slots.len()];
        let mut worklist: Vec<(Kind, usize)> = Vec::new();
        let mut enqueue = |work: &mut Vec<(Kind, usize)>, value: &Value| {
            if let Some((kind, key)) = value.reference()
                && let Ok(row) = table.lookup(kind, key)
                && is_young[key.slot as usize]
                && !marked[key.slot as usize]
            {
                marked[key.slot as usize] = true;
                work.push((kind, row));
            }
        };
        for root in vm.chain(self.kept()) {
            enqueue(&mut worklist, &root);
        }
        // Scan remembered old-space containers for young references.
        for &old_slot in &self.state.remembered {
            if let Some(slot) = table.slots.get(old_slot as usize)
                && let Location::Occupied(kind, row) = slot.location
            {
                let row = row as usize;
                match kind {
                    Kind::Object => slabs.objects[row]
                        .data
                        .iter()
                        .for_each(|(_, v)| enqueue(&mut worklist, v)),
                    Kind::Map => slabs.maps[row]
                        .data
                        .iter()
                        .for_each(|(_, v)| enqueue(&mut worklist, v)),
                    Kind::List => slabs.lists[row]
                        .data
                        .iter()
                        .for_each(|v| enqueue(&mut worklist, v)),
                    Kind::Cell => enqueue(&mut worklist, &slabs.cells[row].data),
                    Kind::Closure => slabs.closures[row]
                        .data
                        .captures
                        .iter()
                        .for_each(|&c| enqueue(&mut worklist, &Value::Cell(c))),
                    Kind::Coroutine => slabs.coroutines[row]
                        .data
                        .stack
                        .iter()
                        .for_each(|v| enqueue(&mut worklist, v)),
                    Kind::Frozen | Kind::Buffer | Kind::Task => {}
                }
            }
        }
        while let Some((kind, row)) = worklist.pop() {
            match kind {
                Kind::Object => slabs.objects[row]
                    .data
                    .iter()
                    .for_each(|(_, v)| enqueue(&mut worklist, v)),
                Kind::Map => slabs.maps[row]
                    .data
                    .iter()
                    .for_each(|(_, v)| enqueue(&mut worklist, v)),
                Kind::List => slabs.lists[row]
                    .data
                    .iter()
                    .for_each(|v| enqueue(&mut worklist, v)),
                Kind::Cell => enqueue(&mut worklist, &slabs.cells[row].data),
                Kind::Closure => slabs.closures[row]
                    .data
                    .captures
                    .iter()
                    .for_each(|&c| enqueue(&mut worklist, &Value::Cell(c))),
                Kind::Coroutine => slabs.coroutines[row]
                    .data
                    .stack
                    .iter()
                    .for_each(|v| enqueue(&mut worklist, v)),
                Kind::Frozen | Kind::Buffer | Kind::Task => {}
            }
        }
        let before = self.used_bytes();
        let nursery = std::mem::take(&mut self.state.nursery);
        for &slot in &self.state.remembered {
            if let Some(bit) = self.state.remembered_bits.get_mut(slot as usize) {
                *bit = false;
            }
        }
        self.state.remembered.clear();
        let mut survivors = 0usize;
        let mut reclaimed = 0usize;
        for slot_idx in nursery {
            let idx = slot_idx as usize;
            if idx >= self.state.table.slots.len() {
                continue;
            }
            if let Location::Occupied(kind, row) = self.state.table.slots[idx].location {
                if marked[idx] {
                    self.state.table.slots[idx].gen_age = OLD_GEN;
                    survivors += 1;
                } else {
                    self.remove_row(kind, row as usize)?;
                    reclaimed += 1;
                }
            }
        }
        self.minor_collections = self.minor_collections.saturating_add(1);
        Ok(Collection {
            survivors,
            reclaimed,
            freed_bytes: before.saturating_sub(self.used_bytes()),
        })
    }

    /// Advance the incremental old-space mark-sweep collector by at most `budget`
    /// deterministic work units (I13). Returns `Some(Collection)` when a cycle completes.
    pub fn step_incremental_gc(
        &mut self,
        vm: impl Iterator<Item = Value>,
        budget: usize,
    ) -> Result<Option<Collection>, Trap> {
        let mut remaining = budget.max(1);
        if self.state.gc_phase == GcPhase::Idle {
            if !self.collection_due() {
                return Ok(None);
            }
            let n = self.state.table.slots.len();
            self.state.gc_marks.clear();
            self.state.gc_marks.try_reserve_exact(n)?;
            self.state.gc_marks.resize(n, false);
            self.state.gc_worklist.clear();
            for root in vm.chain(self.kept()) {
                if let Some((kind, key)) = root.reference()
                    && let Ok(row) = self.state.table.lookup(kind, key)
                    && !self.state.gc_marks[key.slot as usize]
                {
                    self.state.gc_marks[key.slot as usize] = true;
                    self.state.gc_worklist.push((kind, row));
                }
            }
            self.state.gc_sweep_cursor = 0;
            self.state.gc_phase = GcPhase::Marking;
        }

        if self.state.gc_phase == GcPhase::Marking {
            let table = &self.state.table;
            let slabs = &self.state.slabs;
            let marks = &mut self.state.gc_marks;
            let worklist = &mut self.state.gc_worklist;
            let mut enqueue = |work: &mut Vec<(Kind, usize)>, value: &Value| {
                if let Some((kind, key)) = value.reference()
                    && let Ok(row) = table.lookup(kind, key)
                    && (key.slot as usize) < marks.len()
                    && !marks[key.slot as usize]
                {
                    marks[key.slot as usize] = true;
                    work.push((kind, row));
                }
            };
            while remaining > 0 {
                let Some((kind, row)) = worklist.pop() else {
                    self.state.gc_phase = GcPhase::Sweeping;
                    break;
                };
                remaining -= 1;
                match kind {
                    Kind::Object => slabs.objects[row]
                        .data
                        .iter()
                        .for_each(|(_, v)| enqueue(worklist, v)),
                    Kind::Map => slabs.maps[row]
                        .data
                        .iter()
                        .for_each(|(_, v)| enqueue(worklist, v)),
                    Kind::List => slabs.lists[row]
                        .data
                        .iter()
                        .for_each(|v| enqueue(worklist, v)),
                    Kind::Cell => enqueue(worklist, &slabs.cells[row].data),
                    Kind::Closure => slabs.closures[row]
                        .data
                        .captures
                        .iter()
                        .for_each(|&c| enqueue(worklist, &Value::Cell(c))),
                    Kind::Coroutine => slabs.coroutines[row]
                        .data
                        .stack
                        .iter()
                        .for_each(|v| enqueue(worklist, v)),
                    Kind::Frozen | Kind::Buffer | Kind::Task => {}
                }
            }
        }

        if self.state.gc_phase == GcPhase::Sweeping {
            let before = self.used_bytes();
            let mut survivors = 0usize;
            let mut reclaimed = 0usize;
            let limit = self.state.gc_marks.len().min(self.state.table.slots.len());
            while remaining > 0 && self.state.gc_sweep_cursor < limit {
                let idx = self.state.gc_sweep_cursor;
                self.state.gc_sweep_cursor += 1;
                remaining -= 1;
                if self.state.gc_marks[idx] {
                    self.state.table.slots[idx].gen_age = OLD_GEN;
                    survivors += 1;
                } else if let Location::Occupied(kind, row) = self.state.table.slots[idx].location {
                    self.remove_row(kind, row as usize)?;
                    reclaimed += 1;
                }
            }
            if self.state.gc_sweep_cursor >= limit {
                self.state.gc_marks.clear();
                self.state.gc_worklist.clear();
                self.state.gc_sweep_cursor = 0;
                self.state.gc_phase = GcPhase::Idle;
                self.state.last_gc = self.allocations();
                self.major_collections = self.major_collections.saturating_add(1);
                return Ok(Some(Collection {
                    survivors,
                    reclaimed,
                    freed_bytes: before.saturating_sub(self.used_bytes()),
                }));
            }
        }
        Ok(None)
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
        let old_gen_count = self
            .state
            .table
            .slots
            .iter()
            .filter(|s| matches!(s.location, Location::Occupied(..)) && s.gen_age == OLD_GEN)
            .count();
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
            nursery_len: self.state.nursery.len(),
            old_gen_count,
            remembered_len: self.state.remembered.len(),
            free_rows,
            fragmentation,
            gc_phase: self.state.gc_phase,
            gc_step_budget: self.state.gc_step_budget,
            minor_collections: self.minor_collections,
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
        self.collect_due(std::iter::empty())
    }

    #[inline]
    pub(crate) fn collection_due(&self) -> bool {
        self.allocations() - self.state.last_gc >= self.state.gc_interval.get() || self.is_full()
    }

    pub(crate) fn collect_due(
        &mut self,
        vm: impl Iterator<Item = Value>,
    ) -> Result<Option<Collection>, Trap> {
        let now = self.allocations();
        if !self.collection_due() {
            return Ok(None);
        }
        // Finish every fallible worklist reservation before reclaiming a row.
        let marks = self.trace(vm.chain(self.kept()), false)?;
        let before = self.used_bytes();
        let mut survivors = 0_usize;
        let mut reclaimed = 0;
        for (index, marked) in marks.into_iter().enumerate() {
            if marked {
                self.state.table.slots[index].gen_age = OLD_GEN;
                survivors += 1;
                continue;
            }
            if let Location::Occupied(kind, row) = self.state.table.slots[index].location {
                self.remove_row(kind, row as usize)?;
                reclaimed += 1;
            }
        }
        self.state.nursery.clear();
        for &slot in &self.state.remembered {
            if let Some(bit) = self.state.remembered_bits.get_mut(slot as usize) {
                *bit = false;
            }
        }
        self.state.remembered.clear();
        self.state.gc_phase = GcPhase::Idle;
        self.state.gc_worklist.clear();
        self.state.gc_marks.clear();
        self.state.gc_sweep_cursor = 0;
        self.state.last_gc = now;
        self.major_collections = self.major_collections.saturating_add(1);
        if !self.state.fixed_interval {
            // Amortize a full trace over twice the live set, capped at one
            // allocation per remaining KiB. A nearly full heap gets short
            // intervals even when most objects survived.
            let room = ((self.state.limit - self.used_bytes()) / 1024).max(1);
            let next = survivors.saturating_mul(2).max(8192).min(room);
            self.state.gc_interval = NonZeroU64::new(next as u64).unwrap();
        }
        Ok(Some(Collection {
            survivors,
            reclaimed,
            freed_bytes: before - self.used_bytes(),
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
        self.minor_collections = self.minor_collections.saturating_add(1);
        self.set_soft_limit();
        Ok(Collection {
            survivors,
            reclaimed,
            freed_bytes: before - self.used_bytes(),
        })
    }
}
