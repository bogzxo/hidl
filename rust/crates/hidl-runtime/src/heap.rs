use crate::{
    Buffer, Cell, Closure, Coroutine, Frozen, Handle, List, Map, Object, Task, Text, Trap, Value,
    arena::{Key, Location, Row, Slab, Slot, Table, fresh_branch},
    buffer::{BufferData, BufferSlot},
    frozen::FrozenRef,
    known::{Known, KnownSlots},
    task::TaskHandleData,
    value::Kind,
};
use std::{collections::BTreeSet, rc::Rc};

/// Insertion order is authoritative. Replacing a value keeps its position.
#[derive(Clone, Default)]
pub struct Fields(
    pub(crate) Vec<(Text, Value)>,
    pub(crate) Option<Text>,
    /// Of a record how many of its fields were written, of another object what it is to its host, see
    /// [`Heap::close_object`].
    pub(crate) Option<u32>,
    pub(crate) OwnTag,
    /// See [`Heap::written`]. Zero says nothing. With [`WATCHED`] the next write
    /// is noted. Not part of a snapshot's bytes.
    pub(crate) u64,
);

/// The tag of a class or a case, or none. Compiled code reads it, so it is one
/// number.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct OwnTag(u32);
impl OwnTag {
    pub const NONE: Self = Self(crate::OPEN_TAG);
    pub fn get(self) -> Option<u32> {
        Some(self.0).filter(|_| self != Self::NONE)
    }
}
impl Default for OwnTag {
    fn default() -> Self {
        Self::NONE
    }
}
impl From<u32> for OwnTag {
    fn from(tag: u32) -> Self {
        Self(tag)
    }
}
/// How far the tag of an object is behind the number of the last write to it,
/// which [`Known::room`] has the address of. The tag is
/// [`OPEN_TAG`](crate::OPEN_TAG) without a class.
#[doc(hidden)]
pub const OWN_TAG: i32 =
    std::mem::offset_of!(Fields, 3) as i32 - std::mem::offset_of!(Fields, 4) as i32;

/// See [`Heap::watch`].
const WATCHED: u64 = 1 << 63;

/// Whether writing the one over the other changes nothing, not even the bits of
/// a number. Says no where that is not quickly known.
#[inline]
fn same_bits(old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::F32(a), Value::F32(b)) => a.to_bits() == b.to_bits(),
        (Value::F64(a), Value::F64(b)) => a.to_bits() == b.to_bits(),
        (Value::Vec2(a), Value::Vec2(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
        (Value::Vec3(a), Value::Vec3(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
        (Value::Text(a), Value::Text(b)) => a.shares_storage(b),
        _ => false,
    }
}

/// How many names [`Heap::recent`] has room for.
const RECENT: usize = 256;

/// Where a name is in [`Heap::recent`]. A long one isn't worth it.
fn place_of(name: &str) -> Option<usize> {
    let mix = |sum: u32, &byte: &u8| (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    (name.len() <= 32).then(|| name.as_bytes().iter().fold(0x811c_9dc5, mix) as usize % RECENT)
}

impl Fields {
    pub fn supplied(&self) -> usize {
        self.2.filter(|_| self.1.is_some()).map_or(self.0.len(), |n| n as usize)
    }
    /// What [`Heap::close_object`] said of this object.
    pub fn closed(&self) -> Option<u32> {
        self.2.filter(|_| self.1.is_none())
    }
    pub fn shape(&self) -> Option<&str> {
        self.1.as_ref().map(Text::as_str)
    }
    /// Integer discriminant tag for compiled enum/union variants (`O(1)` `u32 == u32`).
    #[inline]
    pub fn variant_tag(&self) -> Option<u32> {
        self.3.get()
    }
    /// Direct slice of positional `(key, value)` slots.
    #[inline]
    pub fn slots(&self) -> &[(Text, Value)] {
        &self.0
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&Text, &Value)> + DoubleEndedIterator {
        self.0.iter().map(|(key, value)| (key, value))
    }

    #[inline]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.iter()
            .find(|(name, _)| name.as_str() == key)
            .map(|(_, value)| value)
    }

    fn index(&self, key: &str) -> Option<usize> {
        self.0.iter().position(|(name, _)| name.as_str() == key)
    }

    fn bytes(&self) -> usize {
        self.0.len() * size_of::<(Text, Value)>()
            + self.0.iter().map(|(_, v)| v.extra()).sum::<usize>()
    }
}

#[derive(Clone)]
pub struct ClosureData {
    pub function: u32,
    pub captures: Vec<Handle<Cell>>,
}

impl ClosureData {
    /// `function` of a host method bound to its receiver. The captures are two
    /// cells: the receiver, then the export name as text.
    pub const BOUND_HOST: u32 = u32::MAX - 1;
    /// `function` of `push`, `pop` or `remove` bound to a list, for a receiver
    /// whose type is only known at run time. The captures are two cells: the
    /// list, then the method name as text.
    pub const BOUND_LIST: u32 = u32::MAX - 2;
}

#[derive(Clone)]
pub struct CoroutineData {
    pub function: u32,
    pub version: u32,
    pub pc: u32,
    pub stack: Vec<Value>,
}

#[derive(Clone, Default)]
pub(crate) struct Slabs {
    pub objects: Slab<Fields>,
    pub maps: Slab<Fields>,
    pub lists: Slab<Vec<Value>>,
    pub cells: Slab<Value>,
    pub closures: Slab<ClosureData>,
    pub coroutines: Slab<CoroutineData>,
    pub frozens: Slab<FrozenRef>,
    pub buffers: Slab<BufferSlot>,
    pub tasks: Slab<TaskHandleData>,
}

/// The object that stands for a case without payload wherever a script uses it.
/// Compiled code reads this.
#[doc(hidden)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SharedCase {
    /// Slot and generation of its handle, or zero before the first use.
    pub key: u64,
    /// The branch of the handle.
    pub branch: u64,
}
impl SharedCase {
    #[inline]
    pub(crate) fn handle(&self) -> Handle<Object> {
        Handle::from_bits(self.key, self.branch as u32)
    }
    pub(crate) fn value(&self) -> Option<Value> {
        (self.key != 0).then(|| Value::Object(self.handle()))
    }
}

#[derive(Clone)]
pub(crate) struct State {
    pub table: Table,
    pub slabs: Slabs,
    /// Shared with the snapshots until there is another one.
    pub names: Rc<BTreeSet<Text>>,
    pub used: usize,
    pub limit: usize,
    pub gc_interval: std::num::NonZeroU64,
    pub fixed_interval: bool,
    pub last_gc: u64,
    pub random_stream: (i64, i64),
    /// What `read_line` gives, if the host said so before, and how much of it was read. The place goes back with the state.
    pub input: Option<Rc<[Box<str>]>>,
    pub lines_read: usize,
    /// The slots of what was made since the tick began.
    pub nursery: Vec<u32>,
    pub collecting: crate::gc::Collecting,
    pub compact_threshold: f32,
    /// By tag, the one object of each case without payload. They are kept for as
    /// long as the program runs, so compiled code may write one anywhere.
    pub cases: Vec<SharedCase>,
}

/// Single-threaded script world. All reference stores pass through this API.
pub struct Heap {
    // Empty allocation only. No values, semantic state, or snapshot data.
    #[cfg(feature = "vm")]
    spare_lists: Vec<Vec<Value>>,
    /// The same for a few longer ones, which loops over lists ask for.
    #[cfg(feature = "vm")]
    spare_long: Vec<Vec<Value>>,
    /// What cases of enums held, by how much, with its names.
    #[cfg(feature = "vm")]
    spare_cases: [Vec<Vec<(Text, Value)>>; CASE],
    // Host-only addresses for compiled code, rebuilt on demand.
    pub(crate) known: KnownSlots,
    /// Names of literals in the script, by where the literal is, with the branch
    /// they were interned in. Only saves the way through all names.
    #[cfg(feature = "vm")]
    literals: Vec<Option<(u32, Text)>>,
    /// Names that were asked for lately, by [`place_of`] their text, with the branch they were interned in. Data from outside
    /// brings the same few again and again, and this saves the way through all names for them.
    recent: Vec<Option<(u32, Text)>>,
    /// Tells for how long a name stays where it is. Another number means that
    /// names may have gone, and that others may have their addresses. Zero says
    /// nothing.
    pub(crate) era: u32,
    /// The number of the last write to a field. It never goes back, not even
    /// when the state does.
    writes: u64,
    touched: Vec<Key>,
    pub(crate) roots: crate::gc::Roots,
    pub(crate) managed: bool,
    /// From here on the script is asked to tidy at the next end of a loop, up to the limit of the state. Tidying in time
    /// is only for a machine, which has a flag for it.
    soft: std::cell::Cell<usize>,
    flag: Option<std::sync::Arc<crate::StopFlag>>,
    pub(crate) checks_collecting: bool,
    /// How far what the script does goes.
    #[cfg(feature = "vm")]
    pub(crate) reach: crate::vm::Reach,
    /// Whether somebody goes on with a script that waits for something from outside, see [`Self::can_wait`].
    pub(crate) can_wait: bool,
    pub(crate) world: u32,
    pub(crate) branch: u32,
    cells_set: u64,
    pub(crate) state: State,
    // Host-only heap inspector telemetry (excluded from snapshot bytes).
    pub(crate) alloc_site_line: u32,
    pub(crate) alloc_counts_by_line: std::collections::BTreeMap<u32, u64>,
    pub(crate) major_collections: u64,
    pub(crate) compactions: u64,
    pub(crate) compacted_rows: u64,
    // Host-only script output (`core.print`, `core.log.*`), never written to
    // stdout by the library: the host drains it to its own sink (a terminal,
    // a DAP `output` event, a recorder). Excluded from snapshots.
    output: String,
    output_dropped: u64,
    // Names of the loaded program's nominal types, for host callbacks that only
    // see the heap. Derived from the program, so excluded from snapshots.
    type_names: Option<std::sync::Arc<crate::TypeNames>>,
}

/// Pending script output a host has not drained yet, at most.
pub const OUTPUT_LIMIT: usize = 1 << 20;

/// Up to this capacity the buffer of a list is kept for the next one.
#[cfg(feature = "vm")]
const SHORT_LIST: usize = 8;
/// How many longer buffers are kept, and up to which capacity.
#[cfg(feature = "vm")]
const LONG_LISTS: (usize, usize) = (4, 4096);
/// The most values a case holds whose memory is used again.
#[cfg(feature = "vm")]
const CASE: usize = 4;

fn values_bytes(values: &[Value]) -> Result<usize, Trap> {
    values.iter().try_fold(size_of_val(values), |size, value| {
        size.checked_add(value.extra()).ok_or(Trap::HeapLimit)
    })
}

fn name_bytes(name: &str) -> usize {
    size_of::<Text>() + size_of::<String>() + 2 * size_of::<usize>() + name.len()
}

// Objects and text-keyed maps have distinct handle types and slabs,
// but share the same key interning, store checks and ordering rules.
macro_rules! fields_api {
    ($kind:ident, $slab:ident, $alloc:ident, $read:ident, $set:ident, $remove:ident) => {
        pub fn $alloc(&mut self) -> Result<Handle<$kind>, Trap> {
            self.allocate(Kind::$kind, |s| &mut s.$slab, Fields::default(), 0)
        }

        #[inline]
        pub fn $read(&self, handle: Handle<$kind>) -> Result<&Fields, Trap> {
            let row = self.state.table.lookup(Kind::$kind, handle.key)?;
            Ok(&self.state.slabs.$slab[row].data)
        }

        pub fn $set(
            &mut self,
            handle: Handle<$kind>,
            name: &str,
            value: Value,
        ) -> Result<(), Trap> {
            let row = self.state.table.lookup(Kind::$kind, handle.key)?;
            self.validate(&value)?;
            let fields = &self.state.slabs.$slab[row].data;
            if fields.1.is_some() {
                return Err(Trap::ReadOnlyRecord);
            }
            if let Some(index) = fields.index(name) {
                if same_bits(&fields.0[index].1, &value) {
                    return Ok(());
                }
                let used = self.adjust(fields.0[index].1.extra(), value.extra())?;
                // A replaced method: calls through the class tag assume the
                // declared ones, so this instance is looked up by name now.
                if matches!(fields.0[index].1, Value::Closure(_)) {
                    self.state.slabs.$slab[row].data.3 = OwnTag::NONE;
                    self.known.forget(handle.key.slot);
                }
                self.state.slabs.$slab[row].data.0[index].1 = value.clone();
                self.state.used = used;
            } else {
                let bytes = size_of::<(Text, Value)>() + value.extra();
                let (used, existing) = self.plan_intern(name, bytes)?;
                self.state.slabs.$slab[row].data.0.try_reserve(1)?;
                // The slots may move to make room.
                self.known.forget(handle.key.slot);
                // No fallible steps after the key becomes visible.
                let key = self.commit_intern(name, existing);
                self.state.slabs.$slab[row]
                    .data
                    .0
                    .push((key, value.clone()));
                self.state.used = used;
            }
            self.write_barrier(&value);
            let write = self.next_write();
            let before = std::mem::replace(&mut self.state.slabs.$slab[row].data.4, write);
            self.touch(before, handle.key);
            Ok(())
        }

        pub fn $remove(
            &mut self,
            handle: Handle<$kind>,
            name: &str,
        ) -> Result<Option<Value>, Trap> {
            let row = self.state.table.lookup(Kind::$kind, handle.key)?;
            let fields = &mut self.state.slabs.$slab[row].data;
            if fields.1.is_some() {
                return Err(Trap::ReadOnlyRecord);
            }
            let Some(index) = fields.index(name) else {
                return Ok(None);
            };
            let (_, value) = fields.0.remove(index);
            // The slots moved.
            fields.3 = OwnTag::NONE;
            let before = std::mem::take(&mut fields.4);
            self.touch(before, handle.key);
            self.known.forget(handle.key.slot);
            self.state.used -= size_of::<(Text, Value)>() + value.extra();
            Ok(Some(value))
        }
    };
}

impl Heap {
    /// A number that no other heap of this process has. Going back in time doesn't change it.
    pub fn world(&self) -> u32 {
        self.world
    }
    /// The seed belongs to the VM world. Any external seed source must be
    /// recorded by its host before calling this method.
    pub fn seed_random(&mut self, seed: i64) {
        self.state.random_stream = (seed, 0)
    }
    pub fn next_random_position(&mut self) -> (i64, i64) {
        let current = self.state.random_stream;
        self.state.random_stream.1 = current.1.wrapping_add(1);
        current
    }
    #[cfg(feature = "vm")]
    pub(crate) fn mark_supplied(&mut self, h: Handle<Object>, count: usize) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Object, h.key)?;
        let fields = &mut self.state.slabs.objects[row].data;
        if count > fields.0.len() {
            return Err(Trap::InvalidProgram);
        }
        fields.2 = if count == fields.0.len() {
            None
        } else {
            Some(count.try_into().map_err(|_| Trap::InvalidProgram)?)
        };
        Ok(())
    }
    #[cfg(feature = "vm")]
    pub(crate) fn seal_record(&mut self, h: Handle<Object>, name: &str) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Object, h.key)?;
        let identity = self.intern(name)?;
        self.state.slabs.objects[row].data.1 = Some(identity);
        self.known.forget(h.key.slot);
        Ok(())
    }
    /// Seal a newly populated object with a shape identity and optional supplied-field count.
    pub fn seal_object(
        &mut self,
        h: Handle<Object>,
        shape: &str,
        supplied: Option<u32>,
    ) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Object, h.key)?;
        if self.state.slabs.objects[row].data.1.is_some() {
            return Err(Trap::ReadOnlyRecord);
        }
        if supplied.is_some_and(|n| n as usize > self.state.slabs.objects[row].data.0.len()) {
            return Err(Trap::OutOfBounds);
        }
        let identity = self.intern(shape)?;
        let fields = &mut self.state.slabs.objects[row].data;
        fields.1 = Some(identity);
        fields.2 = supplied;
        self.known.forget(h.key.slot);
        Ok(())
    }
    /// Notes that a script gives this object no new names. `kind` is up to the host.
    pub fn close_object(&mut self, h: Handle<Object>, kind: u32) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Object, h.key)?;
        let fields = &mut self.state.slabs.objects[row].data;
        if fields.1.is_some() {
            return Err(Trap::ReadOnlyRecord);
        }
        fields.2 = Some(kind);
        let before = std::mem::take(&mut fields.4);
        self.touch(before, h.key);
        Ok(())
    }
    /// A logical cap on table slots, live rows, entries and string/vector storage.
    /// Snapshots are owned by the host and outside this budget.
    pub fn with_limit(bytes: usize) -> Result<Self, Trap> {
        let world = fresh_branch()?;
        Ok(Self {
            world,
            known: Default::default(),
            #[cfg(feature = "vm")]
            literals: vec![],
            recent: vec![],
            era: world,
            // Room for a day of writes before the numbers of the next heap.
            writes: (u64::from(world) << 36) & !WATCHED,
            touched: vec![],
            roots: Default::default(),
            managed: false,
            soft: std::cell::Cell::new(bytes),
            flag: None,
            checks_collecting: *crate::gc::CHECKED,
            #[cfg(feature = "vm")]
            reach: Default::default(),
            can_wait: false,
            #[cfg(feature = "vm")]
            spare_lists: vec![],
            #[cfg(feature = "vm")]
            spare_long: vec![],
            #[cfg(feature = "vm")]
            spare_cases: Default::default(),
            branch: world,
            cells_set: 0,
            state: State {
                table: Table::default(),
                slabs: Slabs::default(),
                names: Rc::default(),
                used: 0,
                limit: bytes,
                last_gc: 0,
                random_stream: (0, 0),
                input: None,
                lines_read: 0,
                fixed_interval: false,
                gc_interval: std::num::NonZeroU64::new((bytes / 1024).clamp(1, 8192) as u64)
                    .unwrap(),
                nursery: Vec::new(),
                collecting: Default::default(),
                cases: Vec::new(),
                compact_threshold: 0.5,
            },
            alloc_site_line: 0,
            alloc_counts_by_line: std::collections::BTreeMap::new(),
            major_collections: 0,
            compactions: 0,
            compacted_rows: 0,
            output: String::new(),
            output_dropped: 0,
            type_names: None,
        })
    }

    /// Everything that somebody types into this program, line by line. Without it the program asks the terminal of its process,
    /// if that has one.
    pub fn set_input(&mut self, text: &str) {
        self.state.input = Some(text.lines().map(Box::from).collect());
        self.state.lines_read = 0;
    }
    /// The next line of [`Self::set_input`], `Some(None)` behind the last one, and `None` if nobody said what there is.
    pub fn next_line(&mut self) -> Option<Option<Box<str>>> {
        let line = self.state.input.as_ref()?.get(self.state.lines_read).cloned();
        self.state.lines_read += usize::from(line.is_some());
        Some(line)
    }

    /// Append script output for the host. Past [`OUTPUT_LIMIT`] undrained
    /// bytes, writes are counted in [`Self::output_dropped`] instead.
    pub fn write_output(&mut self, text: &str) {
        if self.output.len().saturating_add(text.len()) > OUTPUT_LIMIT {
            self.output_dropped = self.output_dropped.saturating_add(1);
            return;
        }
        self.output.push_str(text);
    }

    /// Names of the program's classes, shape records and enum variants, when a
    /// VM has published them.
    pub fn type_names(&self) -> Option<&crate::TypeNames> {
        self.type_names.as_deref()
    }

    /// Publish the nominal type names of the program that uses this heap.
    pub fn set_type_names(&mut self, names: std::sync::Arc<crate::TypeNames>) {
        self.type_names = Some(names);
    }

    /// A function value that calls the host export `export` with `receiver` as
    /// its first argument.
    pub fn alloc_bound_host(
        &mut self,
        receiver: Value,
        export: &'static str,
    ) -> Result<Handle<Closure>, Trap> {
        let receiver = self.alloc_cell(receiver)?;
        let name = self.alloc_cell(Value::Text(export.into()))?;
        self.alloc_closure(ClosureData {
            function: ClosureData::BOUND_HOST,
            captures: vec![receiver, name],
        })
    }

    /// The function value of `list.name`, see [`ClosureData::BOUND_LIST`].
    #[cfg(feature = "vm")]
    pub(crate) fn alloc_bound_list(
        &mut self,
        list: Value,
        name: &str,
    ) -> Result<Handle<Closure>, Trap> {
        let list = self.alloc_cell(list)?;
        let name = self.alloc_cell(Value::Text(name.into()))?;
        self.alloc_closure(ClosureData {
            function: ClosureData::BOUND_LIST,
            captures: vec![list, name],
        })
    }

    /// Takes everything out of a list or a map. It keeps its room, so what is filled again doesn't ask for it again.
    pub fn clear(&mut self, of: &Value) -> Result<(), Trap> {
        match *of {
            Value::List(handle) => {
                let row = self.state.table.lookup(Kind::List, handle.key)?;
                let list = self.list_at(row, handle);
                let bytes = list.iter().map(|value| size_of::<Value>() + value.extra()).sum();
                list.clear();
                self.state.used = self.adjust(bytes, 0)?;
            }
            Value::Map(handle) => {
                let row = self.state.table.lookup(Kind::Map, handle.key)?;
                let fields = &mut self.state.slabs.maps[row].data;
                if fields.1.is_some() {
                    return Err(Trap::ReadOnlyRecord);
                }
                let bytes = fields.bytes();
                fields.0.clear();
                fields.3 = OwnTag::NONE;
                let before = std::mem::take(&mut fields.4);
                self.touch(before, handle.key);
                self.known.forget(handle.key.slot);
                self.state.used = self.adjust(bytes, 0)?;
            }
            _ => return Err(Trap::ExpectedReference),
        }
        Ok(())
    }

    /// Puts a value in front of the one at `index`, or at the end if that is the length.
    pub fn insert(&mut self, handle: Handle<List>, index: usize, value: Value) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        self.validate(&value)?;
        if index > self.state.slabs.lists[row].data.len() {
            return Err(Trap::OutOfBounds);
        }
        let used = self.adjust(0, size_of::<Value>() + value.extra())?;
        let list = self.list_at(row, handle);
        list.try_reserve(1)?;
        list.insert(index, value.clone());
        self.state.used = used;
        self.write_barrier(&value);
        Ok(())
    }

    /// Remove and return the element at `index`, `None` when out of bounds.
    pub fn remove_at(&mut self, handle: Handle<List>, index: usize) -> Result<Option<Value>, Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        if index >= self.state.slabs.lists[row].data.len() {
            return Ok(None);
        }
        let value = self.list_at(row, handle).remove(index);
        self.state.used = self.adjust(size_of::<Value>() + value.extra(), 0)?;
        Ok(Some(value))
    }

    pub fn has_output(&self) -> bool {
        !self.output.is_empty()
    }
    /// Drain everything scripts wrote since the last call.
    pub fn take_output(&mut self) -> String {
        std::mem::take(&mut self.output)
    }

    /// Writes refused because the host did not drain the output.
    pub fn output_dropped(&self) -> u64 {
        self.output_dropped
    }

    pub fn used_bytes(&self) -> usize {
        self.state.used
    }

    pub fn allocations(&self) -> u64 {
        self.state.table.allocations
    }

    #[inline]
    fn adjust(&self, removed: usize, added: usize) -> Result<usize, Trap> {
        self.state
            .used
            .checked_sub(removed)
            .and_then(|used| used.checked_add(added))
            .filter(|&n| n <= self.soft.get() || self.fills_up(n))
            .ok_or(Trap::HeapLimit)
    }
    /// Whether there is room for that much after all. The script tidies as soon as it can.
    #[cold]
    fn fills_up(&self, used: usize) -> bool {
        self.soft.set(self.state.limit);
        if let Some(flag) = &self.flag {
            flag.ask_to_tidy();
        }
        used <= self.state.limit
    }
    /// The flag to raise when the heap fills up, which is half of the limit at first.
    #[cfg(feature = "vm")]
    pub(crate) fn set_flag(&mut self, flag: std::sync::Arc<crate::StopFlag>) {
        self.flag = Some(flag);
        self.set_soft_limit();
    }
    /// After tidying: lets half of the room that is left fill up before the next time, and where the limit is high no more
    /// than what is in use, or garbage would have to fill gigabytes first. When next to nothing is left the script goes on
    /// up to the limit, or it would do nothing but tidy.
    pub(crate) fn set_soft_limit(&mut self) {
        let Some(flag) = &self.flag else { return };
        if flag.is_full() {
            flag.tidied();
        }
        let room = self.state.limit.saturating_sub(self.state.used);
        self.soft.set(match room > self.state.limit / 16 {
            true => self.state.used + (room / 2).min(self.state.used.max(32 << 20)),
            false => self.state.limit,
        });
    }
    /// Whether it filled up and nobody has tidied since.
    pub(crate) fn is_full(&self) -> bool {
        self.flag.as_ref().is_some_and(|flag| flag.is_full())
    }

    fn allocate<T, D: Clone>(
        &mut self,
        kind: Kind,
        slab: fn(&mut Slabs) -> &mut Slab<D>,
        data: D,
        extra: usize,
    ) -> Result<Handle<T>, Trap> {
        let slot = if self.state.table.free.is_none() {
            size_of::<Slot>()
        } else {
            0
        };
        let bytes = (slot + size_of::<Row<D>>())
            .checked_add(extra)
            .ok_or(Trap::HeapLimit)?;
        let used = self.adjust(0, bytes)?;
        let h = self
            .state
            .table
            .insert(self.branch, kind, slab(&mut self.state.slabs), data)?;
        self.state.used = used;
        self.state.nursery.push(h.key.slot);
        if self.alloc_site_line != 0 {
            *self
                .alloc_counts_by_line
                .entry(self.alloc_site_line)
                .or_insert(0) += 1;
        }
        Ok(h)
    }

    /// Intern identifiers and keys for the lifetime of this world's state.
    /// Ordinary text values need no entry in the name pool.
    pub fn intern(&mut self, name: &str) -> Result<Text, Trap> {
        let (used, existing) = self.plan_intern(name, 0)?;
        let text = self.commit_intern(name, existing);
        self.state.used = used;
        Ok(text)
    }

    /// [`Self::intern`] for a text that stays where it is.
    #[cfg(feature = "vm")]
    #[inline]
    pub(crate) fn literal(&mut self, text: &str) -> Result<Text, Trap> {
        const PLACES: usize = 128;
        let place = (text.as_ptr() as usize >> 3) % PLACES;
        if let Some(Some((branch, name))) = self.literals.get(place)
            && *branch == self.branch
            && name.as_str() == text
        {
            return Ok(name.clone());
        }
        let name = self.intern(text)?;
        self.literals.resize(PLACES, None);
        self.literals[place] = Some((self.branch, name.clone()));
        Ok(name)
    }

    /// Put another value into a slot of an object, as long as that is all there
    /// is to do.
    #[cfg(feature = "vm")]
    #[inline]
    pub(crate) fn replace_value(
        &mut self,
        h: Handle<Object>,
        slot: usize,
        value: Value,
    ) -> Result<(), Value> {
        let Ok(row) = self.state.table.lookup(Kind::Object, h.key) else {
            return Err(value);
        };
        if self.validate(&value).is_err() {
            return Err(value);
        }
        let old = &self.state.slabs.objects[row].data.0[slot].1;
        if matches!(old, Value::Closure(_)) {
            return Err(value);
        }
        if same_bits(old, &value) {
            return Ok(());
        }
        let Ok(used) = self.adjust(old.extra(), value.extra()) else {
            return Err(value);
        };
        self.write_barrier(&value);
        let write = self.next_write();
        let fields = &mut self.state.slabs.objects[row].data;
        fields.0[slot].1 = value;
        let before = std::mem::replace(&mut fields.4, write);
        self.touch(before, h.key);
        self.state.used = used;
        Ok(())
    }

    // Charge a new name and its first use together. A failed reservation
    // must leave both the intern pool and the destination unchanged.
    fn plan_intern(&self, name: &str, entry: usize) -> Result<(usize, Option<Text>), Trap> {
        let existing = self.known_name(name);
        let total = if existing.is_some() {
            entry
        } else {
            entry.checked_add(name_bytes(name)).ok_or(Trap::HeapLimit)?
        };
        Ok((self.adjust(0, total)?, existing.cloned()))
    }

    fn commit_intern(&mut self, name: &str, existing: Option<Text>) -> Text {
        let text = existing.unwrap_or_else(|| {
            let text = Text::from(name);
            Rc::make_mut(&mut self.state.names).insert(text.clone());
            text
        });
        if let Some(place) = place_of(name) {
            self.recent.resize(RECENT, None);
            if !self.recent[place].as_ref().is_some_and(|(branch, known)| *branch == self.branch && known.shares_storage(&text)) {
                self.recent[place] = Some((self.branch, text.clone()));
            }
        }
        text
    }

    fn known_name(&self, name: &str) -> Option<&Text> {
        match place_of(name).and_then(|place| self.recent.get(place)) {
            Some(Some((branch, known))) if *branch == self.branch && known.as_str() == name => Some(known),
            _ => self.state.names.get(name),
        }
    }

    /// Check just this value, as on a reference store or dereference.
    /// Use [Self::validate_graph] to inspect all reachable edges.
    #[inline]
    pub fn validate(&self, value: &Value) -> Result<(), Trap> {
        if let Some((kind, key)) = value.reference() {
            self.state.table.lookup(kind, key)?;
        }
        Ok(())
    }

    /// Check a host-supplied graph without recursion or changes to heap state.
    /// A released target may still be mentioned by a live container.
    /// Check every edge before deduplicating live slots, including when a
    /// stale edge and a valid edge refer to the same reused slot.
    /// Uses temporary host storage proportional to the table size.
    ///
    /// ```
    /// use hidl_runtime::{Heap, Trap, Value};
    /// let mut heap = Heap::with_limit(4096)?;
    /// let parent = heap.alloc_list()?;
    /// let child = heap.alloc_cell(Value::List(parent))?;
    /// heap.push(parent, Value::Cell(child))?;
    /// let root = Value::List(parent);
    /// heap.validate_graph(&root)?;
    /// heap.release(&Value::Cell(child))?;
    /// heap.validate(&root)?;
    /// assert_eq!(heap.validate_graph(&root), Err(Trap::StaleHandle));
    /// # Ok::<(), Trap>(())
    /// ```
    pub fn validate_graph(&self, root: &Value) -> Result<(), Trap> {
        if root.reference().is_none() {
            return Ok(());
        }
        self.trace(std::iter::once(root.clone()), true).map(|_| ())
    }

    pub(crate) fn trace(
        &self,
        roots: impl Iterator<Item = Value>,
        strict: bool,
    ) -> Result<Vec<bool>, Trap> {
        self.trace_with(roots, None, strict)
    }
    /// [`Self::trace`], where everything that is not among the slots `young` stays, with all it leads to.
    pub(crate) fn trace_with(
        &self,
        roots: impl Iterator<Item = Value>,
        young: Option<&[u32]>,
        strict: bool,
    ) -> Result<Vec<bool>, Trap> {
        let table = &self.state.table;
        let mut visited = Vec::new();
        visited.try_reserve_exact(table.slots.len())?;
        visited.resize(table.slots.len(), false);
        let mut pending = Vec::new();
        // Bound the initial work list by the number of distinct slots.
        pending.try_reserve_exact(roots.size_hint().0.min(table.slots.len()))?;
        if let Some(young) = young {
            visited.fill(true);
            for &slot in young {
                visited[slot as usize] = false;
            }
            for (slot, stays) in table.slots.iter().zip(&visited) {
                if let (Location::Occupied(kind, row), true) = (slot.location, *stays) {
                    pending.try_reserve(1)?;
                    pending.push((kind, row as usize));
                }
            }
        }
        let mut enqueue = |pending: &mut Vec<(Kind, usize)>, value: &Value| -> Result<(), Trap> {
            if let Some((kind, key)) = value.reference() {
                // A host release or restore can leave stale edges. They cannot
                // retain a newer allocation even if its slot is already marked.
                let row = match table.lookup(kind, key) {
                    Err(Trap::StaleHandle) if !strict => return Ok(()),
                    result => result?,
                };
                if !visited[key.slot as usize] {
                    pending.try_reserve(1)?;
                    pending.push((kind, row));
                    visited[key.slot as usize] = true;
                }
            }
            Ok(())
        };
        for root in roots {
            enqueue(&mut pending, &root)?;
        }
        let slabs = &self.state.slabs;
        while let Some((kind, row)) = pending.pop() {
            let mut check = |value: &Value| enqueue(&mut pending, value);
            match kind {
                Kind::Object => slabs.objects[row]
                    .data
                    .iter()
                    .try_for_each(|(_, v)| check(v))?,
                Kind::Map => slabs.maps[row]
                    .data
                    .iter()
                    .try_for_each(|(_, v)| check(v))?,
                Kind::List => slabs.lists[row].data.iter().try_for_each(check)?,
                Kind::Cell => check(&slabs.cells[row].data)?,
                Kind::Closure => {
                    for &cell in &slabs.closures[row].data.captures {
                        check(&Value::Cell(cell))?;
                    }
                }
                Kind::Coroutine => slabs.coroutines[row]
                    .data
                    .stack
                    .iter()
                    .try_for_each(check)?,
                Kind::Frozen | Kind::Buffer | Kind::Task => {}
            }
        }
        Ok(visited)
    }

    fields_api!(
        Object,
        objects,
        alloc_object,
        object,
        set_field,
        remove_field
    );
    fields_api!(Map, maps, alloc_map, map, map_insert, map_remove);

    /// The number of the next write. No other heap of this process has it, and
    /// none gives it twice.
    #[inline]
    fn next_write(&mut self) -> u64 {
        self.writes += 1;
        self.writes
    }

    /// Note a write to an object whose number was `before`.
    #[inline]
    fn touch(&mut self, before: u64, key: Key) {
        if before & WATCHED != 0 {
            self.touched.push(key);
        }
    }

    /// A number that is another one after every change to a field of `obj`, so a
    /// host that remembers it knows whether a script wrote there. A write of the
    /// value a field has may leave it. It says nothing about objects the fields refer to. `None` for instances of
    /// classes and for records, which compiled code writes without a trace.
    pub fn written(&mut self, obj: Handle<Object>) -> Option<u64> {
        let row = self.state.table.lookup(Kind::Object, obj.key).ok()?;
        let fields = &self.state.slabs.objects[row].data;
        if fields.1.is_some() || fields.3 != OwnTag::NONE {
            return None;
        }
        if fields.4 == 0 {
            let write = self.next_write();
            self.state.slabs.objects[row].data.4 = write;
            return Some(write);
        }
        Some(fields.4 & !WATCHED)
    }

    /// [`Self::written`], and the next change to a field of `obj` is told by
    /// [`Self::take_touched`], so a host with many objects needs to look only at
    /// those. `None` for what has no number, which nothing is told about. A
    /// restored heap tells nothing about what it was before.
    pub fn watch(&mut self, obj: Handle<Object>) -> Option<u64> {
        let row = self.state.table.lookup(Kind::Object, obj.key).ok()?;
        let fields = &self.state.slabs.objects[row].data;
        if fields.1.is_some() || fields.3 != OwnTag::NONE {
            return None;
        }
        let write = match fields.4 & !WATCHED {
            0 => self.next_write(),
            // Without copying a page that a snapshot shares.
            write if fields.4 & WATCHED != 0 => return Some(write),
            write => write,
        };
        self.state.slabs.objects[row].data.4 = write | WATCHED;
        Some(write)
    }

    /// Whether the next change to a field of `obj` will be told.
    pub fn is_watched(&self, obj: Handle<Object>) -> bool {
        let row = self.state.table.lookup(Kind::Object, obj.key);
        row.is_ok_and(|row| self.state.slabs.objects[row].data.4 & WATCHED != 0)
    }

    /// The next change to the elements of `list` is told by
    /// [`Self::take_touched`], as [`Self::watch`] does for the fields of an
    /// object. It says nothing about what the elements refer to.
    pub fn watch_list(&mut self, list: Handle<List>) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::List, list.key)?;
        if self.state.slabs.lists[row].watched != self.branch {
            self.state.slabs.lists[row].watched = self.branch;
        }
        Ok(())
    }

    /// Whether `list` is as it was when it was last watched. A restored heap
    /// doesn't know.
    pub fn is_list_watched(&self, list: Handle<List>) -> bool {
        let row = self.state.table.lookup(Kind::List, list.key);
        row.is_ok_and(|row| self.state.slabs.lists[row].watched == self.branch)
    }

    /// The elements of a list that is about to change.
    #[inline]
    fn list_at(&mut self, row: usize, list: Handle<List>) -> &mut Vec<Value> {
        let row = &mut self.state.slabs.lists[row];
        if row.watched != 0 {
            row.watched = 0;
            self.touched.push(list.key);
        }
        &mut row.data
    }

    /// The handle slots of the objects and lists that changed since they were last watched,
    /// some of them maybe more than once.
    pub fn take_touched(&mut self, mut tell: impl FnMut(u32)) {
        let mut touched = std::mem::take(&mut self.touched);
        for key in touched.drain(..) {
            let table = &self.state.table;
            let slabs = &self.state.slabs;
            let object = table.lookup(Kind::Object, key);
            let list = table.lookup(Kind::List, key);
            // Whoever watches it again has seen the change.
            if !object.is_ok_and(|row| slabs.objects[row].data.4 & WATCHED != 0)
                && !list.is_ok_and(|row| slabs.lists[row].watched == self.branch)
            {
                tell(key.slot);
            }
        }
        self.touched = touched;
    }

    /// Which timeline this is. Another one after every [`Self::restore`].
    pub fn timeline(&self) -> u32 {
        self.branch
    }

    /// Resolve a field's positional slot index on an object so subsequent
    /// [`Self::get_slot`] / [`Self::set_slot`] calls bypass linear name scans.
    #[inline]
    pub fn resolve_slot(&self, obj: Handle<Object>, name: &str) -> Option<usize> {
        let row = self.state.table.lookup(Kind::Object, obj.key).ok()?;
        self.state.slabs.objects[row].data.index(name)
    }

    /// Read an object field directly by positional slot index (O(1), no string scan).
    #[inline]
    pub fn get_slot(&self, obj: Handle<Object>, slot: usize) -> Option<&Value> {
        let row = self.state.table.lookup(Kind::Object, obj.key).ok()?;
        self.state.slabs.objects[row]
            .data
            .0
            .get(slot)
            .map(|(_, value)| value)
    }

    /// Write an object field directly by positional slot index (O(1), no string scan).
    #[inline]
    pub fn set_slot(&mut self, obj: Handle<Object>, slot: usize, value: Value) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Object, obj.key)?;
        if value.is_reference() {
            self.validate(&value)?;
        }
        let fields = &self.state.slabs.objects[row].data;
        if fields.1.is_some() {
            return Err(Trap::ReadOnlyRecord);
        }
        let old = fields.0.get(slot).ok_or(Trap::OutOfBounds)?;
        if same_bits(&old.1, &value) {
            return Ok(());
        }
        let used = self.adjust(old.1.extra(), value.extra())?;
        let is_ref = value.is_reference();
        let write = self.next_write();
        let fields = &mut self.state.slabs.objects[row].data;
        fields.0[slot].1 = value.clone();
        let before = std::mem::replace(&mut fields.4, write);
        self.touch(before, obj.key);
        self.state.used = used;
        if is_ref {
            self.write_barrier(&value);
        }
        Ok(())
    }

    /// [`Self::set_slot`] if the field there has this name, or else the value
    /// back.
    #[inline]
    pub fn set_slot_named(
        &mut self,
        obj: Handle<Object>,
        slot: usize,
        name: &str,
        value: Value,
    ) -> Result<Option<Value>, Trap> {
        let row = self.state.table.lookup(Kind::Object, obj.key)?;
        match self.state.slabs.objects[row].data.0.get(slot) {
            Some((key, old)) if key.as_str() == name => {
                if same_bits(old, &value) {
                    return Ok(None);
                }
            }
            _ => return Ok(Some(value)),
        }
        self.set_slot(obj, slot, value).map(|()| None)
    }

    /// Pre-allocate an object with `count` positional slots initialized to `Value::Null`.
    pub fn alloc_slots(&mut self, count: usize) -> Result<Handle<Object>, Trap> {
        let mut entries = Vec::new();
        entries.try_reserve_exact(count)?;
        let empty = Text::from("");
        for _ in 0..count {
            entries.push((empty.clone(), Value::Null));
        }
        let extra = count
            .checked_mul(size_of::<(Text, Value)>())
            .ok_or(Trap::HeapLimit)?;
        self.allocate(
            Kind::Object,
            |s| &mut s.objects,
            Fields(entries, None, None, OwnTag::NONE, 0),
            extra,
        )
    }

    /// Allocate a class instance: every named slot present and null, the class
    /// tag stamped, and room for its methods so construction does not regrow.
    #[cfg(feature = "vm")]
    pub(crate) fn alloc_class<'a>(
        &mut self,
        names: impl ExactSizeIterator<Item = &'a str>,
        methods: usize,
        tag: u32,
    ) -> Result<Handle<Object>, Trap> {
        let mut entries = Vec::new();
        entries.try_reserve_exact(names.len() + methods)?;
        for name in names {
            entries.push((self.intern(name)?, Value::Null));
        }
        let extra = entries.len() * size_of::<(Text, Value)>();
        self.allocate(
            Kind::Object,
            |s| &mut s.objects,
            Fields(entries, None, None, tag.into(), 0),
            extra,
        )
    }

    /// Another object of the same class with the same fields, of which the class
    /// declares so many, but without its methods.
    pub(crate) fn copy_object(
        &mut self,
        object: Handle<Object>,
        declared: usize,
    ) -> Result<Handle<Object>, Trap> {
        let mut fields = self.object(object)?.clone();
        fields.4 = 0;
        // The copy is the script's own.
        fields.2 = fields.2.filter(|_| fields.1.is_some());
        let mut place = 0..;
        let mut field = |value: &Value| {
            place.next().is_some_and(|n| n < declared) || !matches!(value, Value::Closure(_))
        };
        fields.0.retain(|(_, value)| field(value));
        let extra = fields.bytes();
        self.allocate(Kind::Object, |s| &mut s.objects, fields, extra)
    }

    /// Every slot of an instance whose tag is exactly `tag`, declared fields
    /// first, or `None` for anything else. At least `count` slots exist.
    #[doc(hidden)]
    #[inline]
    pub fn tagged_slots(
        &mut self,
        obj: Handle<Object>,
        tag: u32,
        count: usize,
    ) -> Option<&mut [(Text, Value)]> {
        let row = self.state.table.lookup(Kind::Object, obj.key).ok()?;
        let fields = &self.state.slabs.objects[row].data;
        if fields.3 != OwnTag::from(tag) || fields.0.len() < count || fields.1.is_some() {
            return None;
        }
        Some(&mut self.state.slabs.objects[row].data.0)
    }

    #[doc(hidden)]
    #[inline]
    pub fn is_object(&self, handle: Handle<Object>) -> bool {
        self.state.table.lookup(Kind::Object, handle.key).is_ok()
    }

    /// The slots of an instance whose tag is exactly `tag`, which compiled code
    /// finds in the table of [`Self::known_slots`] from now on, as those of one
    /// with the tag `shown`. At least `count` slots exist.
    #[doc(hidden)]
    pub fn learn_slots(
        &mut self,
        obj: Handle<Object>,
        tag: u32,
        count: usize,
        shown: u32,
    ) -> Option<*mut (Text, Value)> {
        self.tagged_slots(obj, tag, count)?;
        let row = self.state.table.lookup(Kind::Object, obj.key).ok()?;
        Some(self.learn_row(obj, row, shown))
    }
    /// The page of the row belongs to this heap alone from here on, so nothing
    /// but the heap itself moves what is noted.
    fn learn_row(&mut self, obj: Handle<Object>, row: usize, tag: u32) -> *mut (Text, Value) {
        let fields = &mut self.state.slabs.objects[row].data;
        let written = match fields.1 {
            Some(_) => std::ptr::null_mut(),
            None => &raw mut fields.4,
        };
        let slots = fields.0.as_mut_ptr();
        self.known.learn(obj, tag, (slots, fields.0.len()), written);
        slots
    }

    /// Whether compiled code finds the slots of an object with this tag already.
    #[doc(hidden)]
    #[inline]
    pub fn knows(&self, obj: Handle<Object>, tag: u32) -> bool {
        self.known.tag(obj) == Some(tag)
    }

    /// Have compiled code find the slots of any object in that table, with
    /// [`OPEN_TAG`](crate::OPEN_TAG) if nothing else was noted about it. As with
    /// [`Self::learn_sealed`] not while a snapshot has the page as well.
    #[doc(hidden)]
    #[inline]
    pub fn learn_open(&mut self, obj: Handle<Object>) {
        if self.known.tag(obj).is_some() {
            return;
        }
        if let Ok(row) = self.state.table.lookup(Kind::Object, obj.key)
            && !self.state.slabs.objects.is_shared(row)
        {
            self.learn_row(obj, row, crate::OPEN_TAG);
        }
    }

    /// Have compiled code find a case of an enum or a record in the table of
    /// [`Self::known_slots`] from now on. Neither changes. Nothing is noted while
    /// a snapshot has the page as well: the next write to a row beside it copies
    /// the page, and the slots noted would be gone with the snapshot.
    #[doc(hidden)]
    #[inline]
    pub fn learn_sealed(&self, obj: Handle<Object>, tag: u32) {
        let row = self.state.table.lookup(Kind::Object, obj.key);
        if let Ok(row) = row
            && !self.state.slabs.objects.is_shared(row)
        {
            let slots = &self.state.slabs.objects[row].data.0;
            let slots = (slots.as_ptr().cast_mut(), slots.len());
            self.known.learn(obj, tag, slots, std::ptr::null_mut());
        }
    }
    /// Have compiled code find the entries of a map in that table, with a tag that
    /// says what all of them are. Not while a snapshot has the page as well, as
    /// with [`Self::learn_sealed`].
    #[doc(hidden)]
    #[inline]
    pub fn learn_map(&self, map: Handle<Map>, tag: u32) {
        if self.known.tag(map) != Some(tag)
            && let Ok(row) = self.state.table.lookup(Kind::Map, map.key)
            && !self.state.slabs.maps.is_shared(row)
        {
            let slots = &self.state.slabs.maps[row].data.0;
            let slots = (slots.as_ptr().cast_mut(), slots.len());
            self.known.learn(map, tag, slots, std::ptr::null_mut());
        }
    }
    /// For how long a name stays where it is, see [`Hint`](crate::vm::routes::Hint).
    /// Zero says nothing.
    #[doc(hidden)]
    pub fn era(&self) -> u32 {
        self.era
    }
    /// The number of the last write to a field of any object. Compiled code
    /// counts on when it writes one.
    #[doc(hidden)]
    pub fn write_count(&mut self) -> *mut u64 {
        &raw mut self.writes
    }
    /// Where an object keeps the number of the last write to it. Its tag is
    /// beside it.
    #[doc(hidden)]
    pub fn write_mark(&self, obj: Handle<Object>) -> Option<&u64> {
        Some(&self.object(obj).ok()?.4)
    }
    /// Compiled code changes a field of a watched object, see [`Self::watch`].
    #[doc(hidden)]
    pub fn touch_slot(&mut self, slot: u32) {
        let key = self.state.table.handle::<Object>(slot).key;
        self.touched.push(key);
    }
    /// Empty that table, because the program and with it all tags are others.
    #[cfg(feature = "vm")]
    pub(crate) fn forget_known(&self) {
        self.known.forget_all();
    }

    /// Address and index mask of the table compiled code looks instances up in.
    /// Both change when this is called again with more objects alive.
    #[doc(hidden)]
    pub fn known_slots(&mut self) -> (*const Known, usize) {
        self.known.table(self.state.table.slots.len())
    }

    /// Use this object for its case from now on, and keep it.
    #[cfg(feature = "vm")]
    pub(crate) fn share_case(&mut self, tag: u32, case: Handle<Object>) {
        let (key, branch) = case.to_bits();
        self.state.cases[tag as usize] = SharedCase {
            key,
            branch: branch.into(),
        };
        // Compiled code stores one without telling, and the interpreter tells. Both leave the same state this way.
        self.write_barrier(&Value::Object(case));
    }

    /// Memory for a case that holds `count` values, with what another one held.
    #[cfg(feature = "vm")]
    #[inline]
    pub(crate) fn spare_case(&mut self, count: usize) -> Option<Vec<(Text, Value)>> {
        self.spare_cases.get_mut(count.wrapping_sub(1))?.pop()
    }

    /// Allocate a sealed record in one step.
    #[cfg(feature = "vm")]
    pub(crate) fn alloc_sealed(
        &mut self,
        entries: Vec<(Text, Value)>,
        identity: Text,
        tag: u32,
    ) -> Result<Handle<Object>, Trap> {
        for (_, value) in &entries {
            self.validate(value)?;
        }
        let fields = Fields(entries, Some(identity), None, tag.into(), 0);
        let extra = fields.bytes();
        self.allocate(Kind::Object, |s| &mut s.objects, fields, extra)
    }

    /// Read a positional slot with minimal overhead (alias for [`Self::get_slot`]).
    #[inline]
    pub fn get_slot_fast(&self, obj: Handle<Object>, slot: usize) -> Option<&Value> {
        self.get_slot(obj, slot)
    }

    /// Write a positional slot with minimal overhead (alias for [`Self::set_slot`]).
    #[inline]
    pub fn set_slot_fast(
        &mut self,
        obj: Handle<Object>,
        slot: usize,
        value: Value,
    ) -> Result<(), Trap> {
        self.set_slot(obj, slot, value)
    }

    /// Read the integer variant discriminant tag on an object (`O(1)` `u32` compare).
    #[inline]
    pub fn variant_tag(&self, obj: Handle<Object>) -> Option<u32> {
        let row = self.state.table.lookup(Kind::Object, obj.key).ok()?;
        self.state.slabs.objects[row].data.3.get()
    }

    /// Stamp an integer variant discriminant tag onto an object.
    #[inline]
    pub fn set_variant_tag(&mut self, obj: Handle<Object>, tag: u32) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Object, obj.key)?;
        let fields = &mut self.state.slabs.objects[row].data;
        fields.3 = tag.into();
        let before = std::mem::take(&mut fields.4);
        self.touch(before, obj.key);
        self.known.forget(obj.key.slot);
        Ok(())
    }

    /// Fast typed `f32` read from a `Buffer<f32>` handle without `Value` boxing.
    #[inline]
    pub fn buffer_get_f32(&self, handle: Handle<Buffer>, index: usize) -> Result<f32, Trap> {
        self.buffer(handle)?.get_f32(index)
    }

    /// Fast typed `f32` write to a `Buffer<f32>` handle without `Value` boxing.
    #[inline]
    pub fn buffer_set_f32(
        &mut self,
        handle: Handle<Buffer>,
        index: usize,
        value: f32,
    ) -> Result<(), Trap> {
        self.buffer_mut(handle)?.set_f32(index, value)
    }

    /// Fast typed `i64` read from a `Buffer<int>` handle without `Value` boxing.
    #[inline]
    pub fn buffer_get_i64(&self, handle: Handle<Buffer>, index: usize) -> Result<i64, Trap> {
        self.buffer(handle)?.get_i64(index)
    }

    /// Fast typed `i64` write to a `Buffer<int>` handle without `Value` boxing.
    #[inline]
    pub fn buffer_set_i64(
        &mut self,
        handle: Handle<Buffer>,
        index: usize,
        value: i64,
    ) -> Result<(), Trap> {
        self.buffer_mut(handle)?.set_i64(index, value)
    }

    /// Raw read-only `(elem, ptr, len)` accessor for native Cranelift JIT/AOT kernels.
    #[inline]
    pub fn buffer_raw(
        &self,
        handle: Handle<Buffer>,
    ) -> Result<(crate::buffer::BufferElem, *const u8, usize), Trap> {
        let buf = self.buffer(handle)?;
        let (ptr, len) = buf.raw_ptr_len();
        Ok((buf.elem, ptr, len))
    }

    /// Raw mutable `(elem, ptr, len)` accessor for native Cranelift JIT/AOT kernels.
    #[inline]
    pub fn buffer_raw_mut(
        &mut self,
        handle: Handle<Buffer>,
    ) -> Result<(crate::buffer::BufferElem, *mut u8, usize), Trap> {
        let buf = self.buffer_mut(handle)?;
        let elem = buf.elem;
        let (ptr, len) = buf.raw_mut_ptr_len();
        Ok((elem, ptr, len))
    }

    pub fn alloc_list(&mut self) -> Result<Handle<List>, Trap> {
        self.allocate(Kind::List, |s| &mut s.lists, vec![], 0)
    }

    /// Whether so many more values like `each` have room. Whoever makes many at once asks before it does.
    pub fn has_room_for(&self, count: usize, each: &Value) -> Result<(), Trap> {
        let bytes = count.checked_mul(size_of::<Value>() + each.extra()).ok_or(Trap::HeapLimit)?;
        self.adjust(0, bytes).map(drop)
    }

    /// A map with entries of another one or of an object of this heap, each key once.
    pub fn map_from(&mut self, entries: Vec<(Text, Value)>) -> Result<Handle<Map>, Trap> {
        for (_, value) in &entries {
            self.validate(value)?;
        }
        let fields = Fields(entries, None, None, OwnTag::NONE, 0);
        let extra = fields.bytes();
        self.allocate(Kind::Map, |s| &mut s.maps, fields, extra)
    }

    pub fn list_from(&mut self, values: Vec<Value>) -> Result<Handle<List>, Trap> {
        for v in &values {
            self.validate(v)?;
        }
        let bytes = values_bytes(&values)?;
        self.allocate(Kind::List, |s| &mut s.lists, values, bytes)
    }

    #[cfg(feature = "vm")]
    pub(crate) fn list_literal(
        &mut self,
        items: impl ExactSizeIterator<Item = Value>,
    ) -> Result<Handle<List>, Trap> {
        let mut values = self.spare_lists.pop().unwrap_or_default();
        // The complete length is known before writing the first element.
        values.try_reserve_exact(items.len())?;
        let mut bytes = items
            .len()
            .checked_mul(size_of::<Value>())
            .ok_or(Trap::HeapLimit)?;
        for item in items {
            self.validate(&item)?;
            bytes = bytes.checked_add(item.extra()).ok_or(Trap::HeapLimit)?;
            values.push(item);
        }
        self.allocate(Kind::List, |s| &mut s.lists, values, bytes)
    }

    /// A list with the elements another one has now.
    #[cfg(feature = "vm")]
    pub(crate) fn list_copy(&mut self, handle: Handle<List>) -> Result<Handle<List>, Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        let items = &self.state.slabs.lists[row].data;
        let spare = if items.len() > SHORT_LIST {
            &mut self.spare_long
        } else {
            &mut self.spare_lists
        };
        let mut values = spare.pop().unwrap_or_default();
        values.try_reserve_exact(items.len())?;
        // One walk for all three, with a short way for what lists mostly hold.
        let table = &self.state.table;
        let (mut stale, mut extra) = (false, 0usize);
        values.extend(items.iter().map(|item| match item {
            Value::Object(h) => {
                stale |= table.lookup(Kind::Object, h.key).is_err();
                Value::Object(*h)
            }
            Value::Int(v) => Value::Int(*v),
            Value::F32(v) => Value::F32(*v),
            _ => {
                stale |= self.validate(item).is_err();
                extra = extra.saturating_add(item.extra());
                item.clone()
            }
        }));
        if stale {
            return Err(Trap::StaleHandle);
        }
        let bytes = size_of_val(items.as_slice())
            .checked_add(extra)
            .ok_or(Trap::HeapLimit)?;
        self.allocate(Kind::List, |s| &mut s.lists, values, bytes)
    }

    #[cfg(feature = "vm-stats")]
    pub(crate) fn list_capacity(&self, handle: Handle<List>) -> usize {
        let row = self
            .state
            .table
            .lookup(Kind::List, handle.key)
            .expect("new list");
        self.state.slabs.lists[row].data.capacity()
    }
    #[inline]
    pub fn list(&self, handle: Handle<List>) -> Result<&[Value], Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        Ok(&self.state.slabs.lists[row].data)
    }

    pub fn push(&mut self, handle: Handle<List>, value: Value) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        self.validate(&value)?;
        let used = self.adjust(0, size_of::<Value>() + value.extra())?;
        let list = self.list_at(row, handle);
        list.try_reserve(1)?;
        list.push(value.clone());
        self.state.used = used;
        self.write_barrier(&value);
        Ok(())
    }

    /// Remove and return the last element, `None` when there is none.
    pub fn pop(&mut self, handle: Handle<List>) -> Result<Option<Value>, Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        let Some(value) = self.list_at(row, handle).pop() else {
            return Ok(None);
        };
        self.state.used = self.adjust(size_of::<Value>() + value.extra(), 0)?;
        Ok(Some(value))
    }

    /// The elements in place, for compiled code that overwrites one with
    /// another value of the same kind (see `hidl-native`).
    #[doc(hidden)]
    #[inline]
    pub fn list_slice_mut(&mut self, handle: Handle<List>) -> Result<&mut [Value], Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        Ok(self.list_at(row, handle))
    }

    pub fn list_set(
        &mut self,
        handle: Handle<List>,
        index: usize,
        value: Value,
    ) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::List, handle.key)?;
        self.validate(&value)?;
        let old = self.state.slabs.lists[row]
            .data
            .get(index)
            .ok_or(Trap::OutOfBounds)?;
        self.state.used = self.adjust(old.extra(), value.extra())?;
        self.list_at(row, handle)[index] = value.clone();
        self.write_barrier(&value);
        Ok(())
    }

    pub fn alloc_cell(&mut self, value: Value) -> Result<Handle<Cell>, Trap> {
        self.validate(&value)?;
        let extra = value.extra();
        self.allocate(Kind::Cell, |s| &mut s.cells, value, extra)
    }

    #[inline]
    pub fn cell(&self, handle: Handle<Cell>) -> Result<&Value, Trap> {
        let row = self.state.table.lookup(Kind::Cell, handle.key)?;
        Ok(&self.state.slabs.cells[row].data)
    }

    /// Change the content of a cell from outside.
    pub fn set_cell(&mut self, handle: Handle<Cell>, value: Value) -> Result<(), Trap> {
        self.cells_set += 1;
        self.write_cell(handle, value)
    }
    /// How often something else than a script changed a cell.
    #[cfg(feature = "vm")]
    pub(crate) fn cells_set(&self) -> u64 {
        self.cells_set
    }

    pub(crate) fn write_cell(&mut self, handle: Handle<Cell>, value: Value) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Cell, handle.key)?;
        self.validate(&value)?;
        self.state.used = self.adjust(self.state.slabs.cells[row].data.extra(), value.extra())?;
        self.state.slabs.cells[row].data = value.clone();
        self.write_barrier(&value);
        Ok(())
    }

    pub fn alloc_closure(&mut self, data: ClosureData) -> Result<Handle<Closure>, Trap> {
        for &cell in &data.captures {
            self.cell(cell)?;
        }
        let extra = size_of_val(data.captures.as_slice());
        self.allocate(Kind::Closure, |s| &mut s.closures, data, extra)
    }
    /// Make a function another one. Whoever has it calls that from now on.
    #[cfg(feature = "vm")]
    pub(crate) fn set_closure(&mut self, handle: Handle<Closure>, data: ClosureData) -> Result<(), Trap> {
        let row = self.state.table.lookup(Kind::Closure, handle.key)?;
        let extra = |data: &ClosureData| size_of_val(data.captures.as_slice());
        self.state.used = self.adjust(extra(&self.state.slabs.closures[row].data), extra(&data))?;
        for &cell in &data.captures {
            self.write_barrier(&Value::Cell(cell));
        }
        self.state.slabs.closures[row].data = data;
        self.cells_set += 1;
        Ok(())
    }
    /// The value a function has when the script names it, one of the host too. The machine makes it
    /// when it first needs it, and compiled code often does not, so no
    /// instruction of the script counts as having allocated it.
    #[cfg(feature = "vm")]
    pub(crate) fn name_function(&mut self, function: u32) -> Result<Handle<Closure>, Trap> {
        let captures = vec![];
        let handle = self.alloc_closure(ClosureData { function, captures })?;
        self.state.table.allocations -= 1;
        Ok(handle)
    }

    #[inline]
    pub fn closure(&self, handle: Handle<Closure>) -> Result<&ClosureData, Trap> {
        let row = self.state.table.lookup(Kind::Closure, handle.key)?;
        Ok(&self.state.slabs.closures[row].data)
    }

    pub fn alloc_coroutine(&mut self, data: CoroutineData) -> Result<Handle<Coroutine>, Trap> {
        for value in &data.stack {
            self.validate(value)?;
        }
        let extra = values_bytes(&data.stack)?;
        self.allocate(Kind::Coroutine, |s| &mut s.coroutines, data, extra)
    }

    /// Allocate a coroutine by moving `stack` out only after validation and
    /// heap-limit checks succeed, avoiding a full register-file clone on suspend.
    #[cfg(feature = "vm")]
    pub(crate) fn alloc_coroutine_take(
        &mut self,
        function: u32,
        version: u32,
        pc: u32,
        stack: &mut Vec<Value>,
    ) -> Result<Handle<Coroutine>, Trap> {
        for value in stack.iter() {
            self.validate(value)?;
        }
        let extra = values_bytes(stack)?;
        let slot = if self.state.table.free.is_none() {
            size_of::<Slot>()
        } else {
            0
        };
        let bytes = (slot + size_of::<Row<CoroutineData>>())
            .checked_add(extra)
            .ok_or(Trap::HeapLimit)?;
        self.adjust(0, bytes)?;
        let data = CoroutineData {
            function,
            version,
            pc,
            stack: std::mem::take(stack),
        };
        self.allocate(Kind::Coroutine, |s| &mut s.coroutines, data, extra)
    }

    /// End a coroutine and give its stack.
    #[cfg(feature = "vm")]
    pub(crate) fn take_coroutine(
        &mut self,
        handle: Handle<Coroutine>,
    ) -> Result<Vec<Value>, Trap> {
        let row = self.state.table.lookup(Kind::Coroutine, handle.key)?;
        let stack = &self.state.slabs.coroutines[row].data.stack;
        let used = self.adjust(values_bytes(stack)?, 0)?;
        let stack = std::mem::take(&mut self.state.slabs.coroutines[row].data.stack);
        self.state.used = used;
        self.remove_row(Kind::Coroutine, row)?;
        Ok(stack)
    }

    pub fn coroutine(&self, handle: Handle<Coroutine>) -> Result<&CoroutineData, Trap> {
        let row = self.state.table.lookup(Kind::Coroutine, handle.key)?;
        Ok(&self.state.slabs.coroutines[row].data)
    }

    pub fn alloc_frozen(&mut self, data: FrozenRef) -> Result<Handle<Frozen>, Trap> {
        self.allocate(Kind::Frozen, |s| &mut s.frozens, data, 0)
    }

    #[inline]
    pub fn frozen(&self, handle: Handle<Frozen>) -> Result<&FrozenRef, Trap> {
        let row = self.state.table.lookup(Kind::Frozen, handle.key)?;
        Ok(&self.state.slabs.frozens[row].data)
    }

    pub fn alloc_buffer_data(&mut self, data: BufferData) -> Result<Handle<Buffer>, Trap> {
        let extra = data.bytes.len();
        self.allocate(
            Kind::Buffer,
            |s| &mut s.buffers,
            BufferSlot::Live(data),
            extra,
        )
    }

    #[inline]
    pub fn buffer(&self, handle: Handle<Buffer>) -> Result<&BufferData, Trap> {
        let row = self.state.table.lookup(Kind::Buffer, handle.key)?;
        self.state.slabs.buffers[row].data.live()
    }

    #[inline]
    pub fn buffer_mut(&mut self, handle: Handle<Buffer>) -> Result<&mut BufferData, Trap> {
        let row = self.state.table.lookup(Kind::Buffer, handle.key)?;
        self.state.slabs.buffers[row].data.live_mut()
    }

    /// Move ownership of a `Buffer<T>` out of the heap in `O(1)` time (zero bytes copied!).
    pub fn take_buffer(&mut self, handle: Handle<Buffer>) -> Result<BufferData, Trap> {
        let row = self.state.table.lookup(Kind::Buffer, handle.key)?;
        let data = self.state.slabs.buffers[row].data.take()?;
        self.state.used = self.state.used.saturating_sub(data.bytes.len());
        Ok(data)
    }

    pub fn alloc_task(&mut self, data: TaskHandleData) -> Result<Handle<Task>, Trap> {
        self.allocate(Kind::Task, |s| &mut s.tasks, data, 0)
    }

    #[inline]
    pub fn task(&self, handle: Handle<Task>) -> Result<&TaskHandleData, Trap> {
        let row = self.state.table.lookup(Kind::Task, handle.key)?;
        Ok(&self.state.slabs.tasks[row].data)
    }

    /// Every task a script may still hold.
    pub(crate) fn tasks(&self) -> impl Iterator<Item = &TaskHandleData> {
        self.state.slabs.tasks.live()
    }

    /// Reset this worker isolate's local heap cleanly for the next task (C2).
    #[cfg(feature = "vm")]
    pub(crate) fn reset_for_task(&mut self) {
        self.known.forget_all();
        self.state.table = Table::default();
        self.state.slabs = Slabs::default();
        self.state.names = Rc::default();
        #[cfg(feature = "vm")]
        self.literals.clear();
        self.recent.clear();
        self.era = fresh_branch().unwrap_or(0);
        self.state.used = 0;
        self.state.last_gc = 0;
        self.state.nursery.clear();
        self.state.collecting = Default::default();
        self.state.cases.clear();
        self.output.clear();
        self.output_dropped = 0;
        self.alloc_counts_by_line.clear();
        #[cfg(feature = "vm")]
        {
            self.spare_lists.clear();
            self.spare_long.clear();
            self.spare_cases = Default::default();
        }
    }

    /// Reclaim a row without tracing. Only a host or collector may do this.
    /// References left in other rows trap when resolved.
    pub fn release(&mut self, value: &Value) -> Result<(), Trap> {
        let (kind, key) = value.reference().ok_or(Trap::ExpectedReference)?;
        let row = self.state.table.lookup(kind, key)?;
        self.remove_row(kind, row)
    }

    pub(crate) fn remove_row(&mut self, kind: Kind, row: usize) -> Result<(), Trap> {
        let slabs = &self.state.slabs;
        let bytes = match kind {
            Kind::Object => size_of::<Row<Fields>>() + slabs.objects[row].data.bytes(),
            Kind::Map => size_of::<Row<Fields>>() + slabs.maps[row].data.bytes(),
            Kind::List => size_of::<Row<Vec<Value>>>() + values_bytes(&slabs.lists[row].data)?,
            Kind::Cell => size_of::<Row<Value>>() + slabs.cells[row].data.extra(),
            Kind::Closure => {
                size_of::<Row<ClosureData>>()
                    + size_of_val(slabs.closures[row].data.captures.as_slice())
            }
            Kind::Coroutine => {
                size_of::<Row<CoroutineData>>() + values_bytes(&slabs.coroutines[row].data.stack)?
            }
            Kind::Frozen => size_of::<Row<FrozenRef>>(),
            Kind::Buffer => {
                let extra = match &slabs.buffers[row].data {
                    BufferSlot::Live(d) => d.bytes.len(),
                    BufferSlot::Moved => 0,
                };
                size_of::<Row<BufferSlot>>() + extra
            }
            Kind::Task => size_of::<Row<TaskHandleData>>(),
        };
        let used = self.adjust(bytes, 0)?;
        let table = &mut self.state.table;
        let slabs = &mut self.state.slabs;
        let slot = match kind {
            Kind::Object => {
                self.known.forget(slabs.objects[row].slot);
                #[cfg(feature = "vm")]
                {
                    let Fields(held, sealed, _, tag, _) = &mut slabs.objects[row].data;
                    let plain = size_of::<Row<Fields>>() + size_of_val(held.as_slice());
                    if sealed.is_some()
                        && bytes == plain
                        && tag.get().is_some_and(|tag| tag < crate::RECORD_TAG)
                        && let Some(spare) = self.spare_cases.get_mut(held.len().wrapping_sub(1))
                        && spare.len() < (self.state.limit / 8192).min(32768)
                    {
                        spare.push(std::mem::take(held));
                    }
                }
                table.remove(&mut slabs.objects, row)
            }
            Kind::Map => {
                self.known.forget(slabs.maps[row].slot);
                table.remove(&mut slabs.maps, row)
            }
            Kind::List => {
                let values = &mut slabs.lists[row].data;
                if bytes == size_of::<Row<Vec<Value>>>() + size_of_val(values.as_slice()) {
                    // No element owns anything, so there is nothing to drop.
                    values.drain(..).for_each(std::mem::forget);
                }
                // Reuse a bounded batch of short literal buffers between
                // sweeps. The largest batch holds at most 1/16 of the cap
                // in element storage, even right after a high-survival pass.
                #[cfg(feature = "vm")]
                {
                    let capacity = values.capacity();
                    let (spare, most) = if capacity <= SHORT_LIST {
                        let most = (self.state.limit / 2048).min(32768);
                        (&mut self.spare_lists, most)
                    } else {
                        (&mut self.spare_long, LONG_LISTS.0)
                    };
                    if (1..=LONG_LISTS.1).contains(&capacity)
                        && spare.len() < most
                        && spare.try_reserve(1).is_ok()
                    {
                        values.clear();
                        spare.push(std::mem::take(values));
                    }
                }
                table.remove(&mut slabs.lists, row)
            }
            Kind::Cell => table.remove(&mut slabs.cells, row),
            Kind::Closure => table.remove(&mut slabs.closures, row),
            Kind::Coroutine => table.remove(&mut slabs.coroutines, row),
            Kind::Frozen => table.remove(&mut slabs.frozens, row),
            Kind::Buffer => table.remove(&mut slabs.buffers, row),
            Kind::Task => table.remove(&mut slabs.tasks, row),
        };
        self.state.collecting.forget(slot);
        self.state.used = used;
        Ok(())
    }
}
