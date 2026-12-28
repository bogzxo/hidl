use crate::{
    Heap, Text, Trap, Value,
    arena::{Entry, Key, Location, Slab, fresh_branch},
    heap::{Fields, State},
};

/// Opaque, independent copy of one world. Shared text and vec4s are immutable.
#[derive(Clone)]
pub struct Snapshot {
    world: u32,
    state: State,
}

impl Heap {
    pub fn snapshot(&self) -> Snapshot {
        // The pages are shared from here on.
        self.known.forget_all();
        Snapshot {
            world: self.world,
            state: self.state.clone(),
        }
    }

    /// Restore all script and allocator state. References already present in
    /// the snapshot survive. New allocations belong to a fresh host timeline.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), Trap> {
        if self.world != snapshot.world {
            return Err(Trap::ForeignSnapshot);
        }
        self.branch = fresh_branch()?;
        self.era = self.branch;
        self.known.forget_all();
        self.state = snapshot.state.clone();
        self.set_soft_limit();
        Ok(())
    }
}

impl Snapshot {
    #[cfg(all(feature = "vm", feature = "bindings"))]
    pub(crate) fn world(&self) -> u32 {
        self.world
    }
    #[cfg(all(feature = "vm", feature = "bindings"))]
    pub(crate) fn install(&self, heap: &mut Heap) {
        // The fresh VM supplies a fresh allocation branch for this timeline.
        heap.world = self.world;
        heap.known.forget_all();
        heap.state = self.state.clone();
        heap.set_soft_limit();
    }
    /// Visit every slab page this snapshot holds, with a sharing identity
    /// and its shallow size in bytes. Pages unchanged since an earlier
    /// snapshot (or the live heap) report the same identity, so a snapshot
    /// ring can count retained memory once per distinct page (WP-5.3).
    pub fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        let slabs = &self.state.slabs;
        slabs.objects.visit_pages(visit);
        slabs.maps.visit_pages(visit);
        slabs.lists.visit_pages(visit);
        slabs.cells.visit_pages(visit);
        slabs.closures.visit_pages(visit);
        slabs.coroutines.visit_pages(visit);
        slabs.frozens.visit_pages(visit);
        slabs.buffers.visit_pages(visit);
        slabs.tasks.visit_pages(visit);
    }
    /// Shallow bytes owned by this snapshot alone: the handle table and the
    /// interned name set, which are copied rather than shared.
    pub fn private_bytes(&self) -> usize {
        let table = &self.state.table;
        size_of_val(table.slots.as_slice())
            + self.state.names.len() * size_of::<Text>()
            + size_of_val(self.state.nursery.as_slice())
            + self.state.collecting.bytes()
            + size_of::<State>()
    }
    /// What the heap counts for all that is alive in it, see [`Heap::used_bytes`].
    pub fn used(&self) -> usize {
        self.state.used
    }
    /// Slab rows ever allocated (live and free), for timeline summaries.
    pub fn rows(&self) -> usize {
        let s = &self.state.slabs;
        s.objects.len
            + s.maps.len
            + s.lists.len
            + s.cells.len
            + s.closures.len
            + s.coroutines.len
            + s.frozens.len
            + s.buffers.len
            + s.tasks.len
    }
    /// Canonical same-build replay comparison. Excludes host-only identity
    /// guards, pointers, capacities and padding. This is not a loading API.
    pub fn to_bytes(&self) -> Vec<u8> {
        let state = &self.state;
        let table = &state.table;
        let mut out = Encoder(b"HIDL\x03".to_vec());
        out.len(state.limit);
        out.len(state.used);
        out.u64(table.allocations);
        out.u64(state.gc_interval.get());
        out.tag(u8::from(state.fixed_interval));
        out.u64(state.last_gc);
        out.link(table.free);
        out.len(table.slots.len());
        for slot in &table.slots {
            out.u32(slot.generation);
            match slot.location {
                Location::Occupied(kind, row) => {
                    out.tag(0);
                    out.tag(kind as u8);
                    out.u32(row);
                }
                Location::Vacant(next) => {
                    out.tag(1);
                    out.link(next);
                }
                Location::Retired => out.tag(2),
            }
        }
        out.len(state.names.len());
        for name in state.names.iter() {
            out.text(name);
        }
        let slabs = &state.slabs;
        out.rows(&slabs.objects, Encoder::fields);
        out.rows(&slabs.maps, Encoder::fields);
        out.rows(&slabs.lists, |out, list| out.values(list));
        out.rows(&slabs.cells, Encoder::value);
        out.rows(&slabs.closures, |out, closure| {
            out.u32(closure.function);
            out.len(closure.captures.len());
            for cell in &closure.captures {
                out.key(cell.key);
            }
        });
        out.rows(&slabs.coroutines, |out, coroutine| {
            out.u32(coroutine.function);
            out.u32(coroutine.version);
            out.u32(coroutine.pc);
            out.values(&coroutine.stack);
        });
        out.rows(&slabs.frozens, |out, fr| {
            fr.encode(&mut out.0);
        });
        out.rows(&slabs.buffers, |out, slot| match slot {
            crate::buffer::BufferSlot::Live(data) => {
                out.tag(1);
                data.encode(&mut out.0);
            }
            crate::buffer::BufferSlot::Moved => out.tag(0),
        });
        out.rows(&slabs.tasks, |out, task| {
            out.u64(task.id.spawn_tick);
            out.u32(task.id.spawn_seq);
        });
        for (tag, case) in (0..).zip(&state.cases) {
            if case.key != 0 {
                out.u32(tag);
                out.key(case.handle().key);
            }
        }
        if state.random_stream != (0, 0) {
            out.tag(b'R');
            out.u64(state.random_stream.0 as u64);
            out.u64(state.random_stream.1 as u64);
        }
        if state.lines_read != 0 {
            out.tag(b'L');
            out.u64(state.lines_read as u64);
        }
        // Only while one is on its way, so that a small game has the state it had before there were steps.
        if state.collecting.phase != crate::GcPhase::Idle {
            out.tag(b'C');
            state.collecting.encode(&mut out);
        }
        out.0
    }
}

// Walk flat storage once. Encoding edges as keys preserves aliasing and
// cycles without a recursive visitor or a fixup pass.
pub(crate) struct Encoder(pub(crate) Vec<u8>);

impl Encoder {
    pub(crate) fn tag(&mut self, n: u8) {
        self.0.push(n);
    }
    pub(crate) fn u32(&mut self, n: u32) {
        self.0.extend(n.to_le_bytes());
    }
    pub(crate) fn u64(&mut self, n: u64) {
        self.0.extend(n.to_le_bytes());
    }
    pub(crate) fn len(&mut self, n: usize) {
        self.u64(n as u64);
    }

    fn link(&mut self, index: Option<u32>) {
        self.tag(u8::from(index.is_some()));
        if let Some(n) = index {
            self.u32(n);
        }
    }

    pub(crate) fn key(&mut self, key: Key) {
        self.u32(key.slot);
        self.u32(key.generation);
    }

    fn rows<T>(&mut self, rows: &Slab<T>, encode: fn(&mut Self, &T)) {
        self.link(rows.free);
        self.len(rows.len);
        for i in 0..rows.len {
            match rows.entry(i) {
                Entry::Free(next) => {
                    self.tag(0);
                    self.link(*next);
                }
                Entry::Live(row) => {
                    self.tag(1);
                    self.u32(row.slot);
                    encode(self, &row.data);
                }
            }
        }
    }

    fn text(&mut self, text: &Text) {
        let bytes = text.as_str().as_bytes();
        self.len(bytes.len());
        self.0.extend(bytes);
    }

    fn fields(&mut self, fields: &Fields) {
        self.tag(if fields.2.is_some() {
            2
        } else {
            u8::from(fields.1.is_some())
        });
        if let Some(n) = fields.2 {
            self.len(n as usize);
        }
        if let Some(name) = &fields.1 {
            self.text(name);
        }
        self.len(fields.0.len());
        for (name, value) in fields.iter() {
            self.text(name);
            self.value(value);
        }
    }

    fn values(&mut self, values: &[Value]) {
        self.len(values.len());
        for value in values {
            self.value(value);
        }
    }

    fn lanes(&mut self, lanes: &[f32]) {
        for lane in lanes {
            self.u32(lane.to_bits());
        }
    }

    pub(crate) fn value(&mut self, value: &Value) {
        match value {
            Value::Null => self.tag(0),
            Value::Bool(v) => {
                self.tag(1);
                self.tag(u8::from(*v));
            }
            Value::Int(v) => {
                self.tag(2);
                self.0.extend(v.to_le_bytes());
            }
            Value::F32(v) => {
                self.tag(3);
                self.u32(v.to_bits());
            }
            Value::F64(v) => {
                self.tag(4);
                self.u64(v.to_bits());
            }
            Value::Text(v) => {
                self.tag(5);
                self.text(v);
            }
            Value::Vec2(v) => {
                self.tag(6);
                self.lanes(v);
            }
            Value::Vec3(v) => {
                self.tag(7);
                self.lanes(v);
            }
            Value::Vec4(v) => {
                self.tag(8);
                self.lanes(v.as_ref());
            }
            Value::Object(h) => {
                self.tag(9);
                self.key(h.key);
            }
            Value::Map(h) => {
                self.tag(10);
                self.key(h.key);
            }
            Value::List(h) => {
                self.tag(11);
                self.key(h.key);
            }
            Value::Cell(h) => {
                self.tag(12);
                self.key(h.key);
            }
            Value::Closure(h) => {
                self.tag(13);
                self.key(h.key);
            }
            Value::Coroutine(h) => {
                self.tag(14);
                self.key(h.key);
            }
            Value::Version(parts) => {
                self.tag(15);
                for &part in parts {
                    self.u32(part);
                }
            }
            Value::Motion(t) => {
                self.tag(16);
                self.text(t);
            }
            Value::Tuple(h) => {
                self.tag(17);
                self.key(h.key);
            }
            Value::Frames(n) => {
                self.tag(18);
                self.u64(*n as u64);
            }
            Value::Px(v) => {
                self.tag(19);
                self.u64(v.to_bits());
            }
            Value::Pt(v) => {
                self.tag(20);
                self.u64(v.to_bits());
            }
            Value::Em(v) => {
                self.tag(21);
                self.u64(v.to_bits());
            }
            Value::Percent(v) => {
                self.tag(22);
                self.u64(v.to_bits());
            }
            Value::Degrees(v) => {
                self.tag(23);
                self.u64(v.to_bits());
            }
            Value::Milliseconds(v) => {
                self.tag(24);
                self.u64(v.to_bits());
            }
            Value::Seconds(v) => {
                self.tag(25);
                self.u64(v.to_bits());
            }
            Value::Frozen(h) => {
                self.tag(26);
                self.key(h.key);
            }
            Value::Buffer(h) => {
                self.tag(27);
                self.key(h.key);
            }
            Value::Task(h) => {
                self.tag(28);
                self.key(h.key);
            }
            Value::Quat(v) => {
                self.tag(29);
                self.lanes(v.as_ref());
            }
            Value::Mat4(v) => {
                self.tag(30);
                self.lanes(v.as_ref());
            }
        }
    }
}
