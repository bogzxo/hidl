//! Thread-safe (`Send + Sync`) value transport across worker isolate boundaries (C2).
//!
//! - `Buffer<T>` moves ownership in `O(1)` (swaps the `Vec<u8>` header, zero byte copy).
//! - `FrozenRef` shares its single-`Arc` [`FrozenSegment`](crate::frozen::FrozenSegment) in `O(1)` (zero byte copy).
//! - Plain mutable shapes/lists/maps passed to a worker are implicitly frozen into a
//!   contiguous `FrozenSegment`.

use crate::{Closure, ClosureData, Handle, Heap, Trap, Value, buffer::BufferData, frozen::FrozenRef, task::TaskId};

/// Owned, `Send + Sync` value crossing between the simulation VM and worker isolates.
#[derive(Clone, Debug, PartialEq)]
pub enum PortableValue {
    Null,
    Bool(bool),
    Int(i64),
    F32(f32),
    F64(f64),
    Text(String),
    Motion(String),
    Frames(i64),
    Px(f64),
    Pt(f64),
    Em(f64),
    Percent(f64),
    Degrees(f64),
    Milliseconds(f64),
    Seconds(f64),
    Version([u32; 3]),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    List(Vec<PortableValue>),
    Tuple(Vec<PortableValue>),
    Object {
        shape: Option<String>,
        fields: Vec<(String, PortableValue)>,
    },
    Map(Vec<(String, PortableValue)>),
    Frozen(FrozenRef),
    Buffer(BufferData),
    Task(TaskId),
    Quat([f32; 4]),
    /// Boxed, so that the other values stay as small as they are.
    Mat4(Box<[f32; 16]>),
    /// A function of [`CARRIED`] that belongs to the object it is a field of.
    Method(&'static str),
}

/// The functions of an object of the library that only read the object itself, so it can go to another thread with them.
/// Others need what is open in their own one, a connection or a server.
const CARRIED: [&str; 1] = ["core.http.response_json"];

impl PortableValue {
    /// Extract a value from the simulation heap to send to a worker isolate.
    ///
    /// - `Value::Buffer(h)` is **moved out in `O(1)`** (zero byte copy!).
    /// - `Value::Frozen(h)` shares its single-`Arc` segment in `O(1)` (zero byte copy!).
    /// - Mutable `List` / `Tuple` / `Object` / `Map` are implicitly frozen into a
    ///   contiguous `FrozenSegment` (returns `implicitly_frozen = true`).
    pub fn extract_for_worker(heap: &mut Heap, val: &Value) -> Result<(Self, bool), Trap> {
        match val {
            Value::Buffer(h) => Ok((Self::Buffer(heap.take_buffer(*h)?), false)),
            Value::Frozen(h) => Ok((Self::Frozen(heap.frozen(*h)?.clone()), false)),
            Value::List(_) | Value::Tuple(_) | Value::Object(_) | Value::Map(_) => {
                let frozen = FrozenRef::freeze_value(heap, val)?;
                Ok((Self::Frozen(frozen), true))
            }
            _ => Ok((Self::from_heap_copy(heap, val, 0)?, false)),
        }
    }

    /// Extract a return value from a worker isolate heap to send back to the simulation VM.
    ///
    /// - `Value::Buffer(h)` is **moved out in `O(1)`** (zero byte copy!).
    /// - `Value::Frozen(h)` shares its single-`Arc` segment in `O(1)`.
    /// - Small lists/tuples/objects/maps are copied cleanly into plain `PortableValue`s
    ///   so the caller receives normal mutable values after `await`.
    pub fn extract_from_worker(heap: &mut Heap, val: &Value) -> Result<Self, Trap> {
        match val {
            Value::Buffer(h) => Ok(Self::Buffer(heap.take_buffer(*h)?)),
            Value::Frozen(h) => Ok(Self::Frozen(heap.frozen(*h)?.clone())),
            _ => Self::from_heap_copy(heap, val, 0),
        }
    }

    fn from_heap_copy(heap: &Heap, val: &Value, depth: usize) -> Result<Self, Trap> {
        if depth > 256 {
            return Err(Trap::HeapLimit);
        }
        Ok(match val {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Int(i) => Self::Int(*i),
            Value::F32(f) => Self::F32(*f),
            Value::F64(f) => Self::F64(*f),
            Value::Text(t) => Self::Text(t.as_str().to_owned()),
            Value::Motion(m) => Self::Motion(m.as_str().to_owned()),
            Value::Frames(f) => Self::Frames(*f),
            Value::Px(f) => Self::Px(*f),
            Value::Pt(f) => Self::Pt(*f),
            Value::Em(f) => Self::Em(*f),
            Value::Percent(f) => Self::Percent(*f),
            Value::Degrees(f) => Self::Degrees(*f),
            Value::Milliseconds(f) => Self::Milliseconds(*f),
            Value::Seconds(f) => Self::Seconds(*f),
            Value::Version(v) => Self::Version(*v),
            Value::Vec2(v) => Self::Vec2(*v),
            Value::Vec3(v) => Self::Vec3(*v),
            Value::Vec4(v) => Self::Vec4(**v),
            Value::Quat(v) => Self::Quat(**v),
            Value::Mat4(v) => Self::Mat4(Box::new(**v)),
            Value::List(h) => {
                let mut out = Vec::new();
                for item in heap.list(*h)? {
                    out.push(Self::from_heap_copy(heap, item, depth + 1)?);
                }
                Self::List(out)
            }
            Value::Tuple(h) => {
                let mut out = Vec::new();
                for item in heap.list(*h)? {
                    out.push(Self::from_heap_copy(heap, item, depth + 1)?);
                }
                Self::Tuple(out)
            }
            Value::Object(h) => {
                let fields = heap.object(*h)?;
                let mut out = Vec::with_capacity(fields.iter().len());
                for (k, v) in fields.iter() {
                    let carried = match v {
                        Value::Closure(method) => Self::method(heap, *method, val)?,
                        v => Self::from_heap_copy(heap, v, depth + 1)?,
                    };
                    out.push((k.as_str().to_owned(), carried));
                }
                Self::Object {
                    shape: fields.shape().map(str::to_owned),
                    fields: out,
                }
            }
            Value::Map(h) => {
                let fields = heap.map(*h)?;
                let mut out = Vec::with_capacity(fields.iter().len());
                for (k, v) in fields.iter() {
                    out.push((
                        k.as_str().to_owned(),
                        Self::from_heap_copy(heap, v, depth + 1)?,
                    ));
                }
                Self::Map(out)
            }
            Value::Frozen(h) => Self::Frozen(heap.frozen(*h)?.clone()),
            Value::Buffer(h) => Self::Buffer(heap.buffer(*h)?.clone()),
            Value::Task(h) => Self::Task(heap.task(*h)?.id),
            Value::Cell(_) | Value::Closure(_) | Value::Coroutine(_) => {
                return Err(Trap::ExpectedReference);
            }
        })
    }

    /// The function `method`, if it is one of [`CARRIED`] and bound to `owner`.
    fn method(heap: &Heap, method: Handle<Closure>, owner: &Value) -> Result<Self, Trap> {
        let bound = heap.closure(method)?;
        if let (ClosureData::BOUND_HOST, [receiver, name]) = (bound.function, &bound.captures[..])
            && heap.cell(*receiver)? == owner
            && let Value::Text(name) = heap.cell(*name)?
            && let Some(name) = CARRIED.into_iter().find(|carried| *carried == name.as_str())
        {
            return Ok(Self::Method(name));
        }
        Err(Trap::ExpectedReference)
    }

    /// Install this portable value into a destination VM heap.
    ///
    /// - `Buffer(data)` is **moved directly** into the slab in `O(1)` (zero byte copy!).
    /// - `Frozen(fr)` shares its single-`Arc` segment in `O(1)` (zero byte copy!).
    pub fn into_heap(self, heap: &mut Heap) -> Result<Value, Trap> {
        Ok(match self {
            Self::Null => Value::Null,
            Self::Bool(b) => Value::Bool(b),
            Self::Int(i) => Value::Int(i),
            Self::F32(f) => Value::F32(f),
            Self::F64(f) => Value::F64(f),
            Self::Text(s) => Value::Text(s.into()),
            Self::Motion(s) => Value::Motion(s.into()),
            Self::Frames(f) => Value::Frames(f),
            Self::Px(f) => Value::Px(f),
            Self::Pt(f) => Value::Pt(f),
            Self::Em(f) => Value::Em(f),
            Self::Percent(f) => Value::Percent(f),
            Self::Degrees(f) => Value::Degrees(f),
            Self::Milliseconds(f) => Value::Milliseconds(f),
            Self::Seconds(f) => Value::Seconds(f),
            Self::Version(v) => Value::Version(v),
            Self::Vec2(v) => Value::Vec2(v),
            Self::Vec3(v) => Value::Vec3(v),
            Self::Vec4(v) => Value::Vec4(std::rc::Rc::new(v)),
            Self::Quat(v) => Value::Quat(std::rc::Rc::new(v)),
            Self::Mat4(v) => Value::Mat4(v.into()),
            Self::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(item.into_heap(heap)?);
                }
                Value::List(heap.list_from(out)?)
            }
            Self::Tuple(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(item.into_heap(heap)?);
                }
                Value::Tuple(heap.list_from(out)?)
            }
            Self::Object { shape, fields } => {
                let h = heap.alloc_object()?;
                for (k, v) in fields {
                    let val = match v {
                        Self::Method(name) => Value::Closure(heap.alloc_bound_host(Value::Object(h), name)?),
                        v => v.into_heap(heap)?,
                    };
                    heap.set_field(h, &k, val)?;
                }
                if let Some(s) = shape {
                    heap.seal_object(h, &s, None)?;
                }
                Value::Object(h)
            }
            Self::Map(fields) => {
                let h = heap.alloc_map()?;
                for (k, v) in fields {
                    let val = v.into_heap(heap)?;
                    heap.map_insert(h, &k, val)?;
                }
                Value::Map(h)
            }
            Self::Frozen(fr) => Value::Frozen(heap.alloc_frozen(fr)?),
            Self::Buffer(buf) => Value::Buffer(heap.alloc_buffer_data(buf)?),
            Self::Task(id) => Value::Task(heap.alloc_task(crate::task::TaskHandleData {
                id,
                combinator: None,
            })?),
            // It is nothing without its object.
            Self::Method(_) => return Err(Trap::ExpectedReference),
        })
    }

    /// Canonical deterministic encoding for replay logs and result hashing.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Null => out.push(0),
            Self::Bool(b) => {
                out.push(1);
                out.push(u8::from(*b));
            }
            Self::Int(i) => {
                out.push(2);
                out.extend(i.to_le_bytes());
            }
            Self::F32(f) => {
                out.push(3);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::F64(f) => {
                out.push(4);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Text(s) => {
                out.push(5);
                out.extend((s.len() as u64).to_le_bytes());
                out.extend(s.as_bytes());
            }
            Self::Motion(s) => {
                out.push(6);
                out.extend((s.len() as u64).to_le_bytes());
                out.extend(s.as_bytes());
            }
            Self::Frames(f) => {
                out.push(7);
                out.extend(f.to_le_bytes());
            }
            Self::Px(f) => {
                out.push(8);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Pt(f) => {
                out.push(9);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Em(f) => {
                out.push(10);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Percent(f) => {
                out.push(11);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Degrees(f) => {
                out.push(12);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Milliseconds(f) => {
                out.push(13);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Seconds(f) => {
                out.push(14);
                out.extend(f.to_bits().to_le_bytes());
            }
            Self::Version(v) => {
                out.push(15);
                for x in v {
                    out.extend(x.to_le_bytes());
                }
            }
            Self::Vec2(v) => {
                out.push(16);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            Self::Vec3(v) => {
                out.push(17);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            Self::Vec4(v) => {
                out.push(18);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            Self::List(items) => {
                out.push(19);
                out.extend((items.len() as u64).to_le_bytes());
                for item in items {
                    item.encode(out);
                }
            }
            Self::Tuple(items) => {
                out.push(20);
                out.extend((items.len() as u64).to_le_bytes());
                for item in items {
                    item.encode(out);
                }
            }
            Self::Object { shape, fields } => {
                out.push(21);
                match shape {
                    Some(s) => {
                        out.push(1);
                        out.extend((s.len() as u64).to_le_bytes());
                        out.extend(s.as_bytes());
                    }
                    None => out.push(0),
                }
                out.extend((fields.len() as u64).to_le_bytes());
                for (k, v) in fields {
                    out.extend((k.len() as u64).to_le_bytes());
                    out.extend(k.as_bytes());
                    v.encode(out);
                }
            }
            Self::Map(fields) => {
                out.push(22);
                out.extend((fields.len() as u64).to_le_bytes());
                for (k, v) in fields {
                    out.extend((k.len() as u64).to_le_bytes());
                    out.extend(k.as_bytes());
                    v.encode(out);
                }
            }
            Self::Frozen(fr) => {
                out.push(23);
                fr.encode(out);
            }
            Self::Buffer(buf) => {
                out.push(24);
                buf.encode(out);
            }
            Self::Task(id) => {
                out.push(25);
                out.extend(id.spawn_tick.to_le_bytes());
                out.extend(id.spawn_seq.to_le_bytes());
            }
            Self::Quat(v) => {
                out.push(26);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            Self::Mat4(v) => {
                out.push(27);
                for x in v.iter() {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            Self::Method(name) => {
                out.push(28);
                out.extend((name.len() as u64).to_le_bytes());
                out.extend(name.as_bytes());
            }
        }
    }

    /// Approximate byte size for deciding whether to inline a result in the replay log.
    pub fn approx_bytes(&self) -> usize {
        match self {
            Self::Buffer(b) => b.bytes.len(),
            Self::Text(s) | Self::Motion(s) => s.len(),
            Self::List(items) | Self::Tuple(items) => {
                items.iter().map(Self::approx_bytes).sum::<usize>() + items.len() * 16
            }
            Self::Object { fields, .. } | Self::Map(fields) => {
                fields
                    .iter()
                    .map(|(k, v)| k.len() + v.approx_bytes())
                    .sum::<usize>()
                    + fields.len() * 16
            }
            Self::Frozen(fr) => fr.segment.byte_size(),
            Self::Mat4(_) => size_of::<[f32; 16]>(),
            _ => 16,
        }
    }

    /// Deterministic 64-bit FNV-1a hash of the canonical encoding.
    pub fn hash_u64(&self) -> u64 {
        let mut buf = Vec::new();
        self.encode(&mut buf);
        fnv1a_64(&buf)
    }
}

/// Deterministic FNV-1a 64-bit hash (pure safe Rust, zero external crates).
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
