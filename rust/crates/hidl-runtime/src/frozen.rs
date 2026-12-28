//! Hybrid Segmented Heap (`FrozenSegment`): a contiguous read-only arena holding
//! deep-immutable graphs, lists, tuples, maps, objects, and strings guarded by a
//! **single `Arc`** (`AtomicUsize`) for the entire segment (C2).
//!
//! Workers read frozen inputs directly with zero copying and zero per-object
//! atomic reference-count traffic (`LOCK XADD` cache-line ping-pong).

use crate::{Heap, Trap, Value, portable::PortableValue};
use std::{collections::BTreeMap, sync::Arc};

/// Contiguous node inside a [`FrozenSegment`].
#[derive(Clone, Debug, PartialEq)]
pub enum FrozenNode {
    Null,
    Bool(bool),
    Int(i64),
    F32(f32),
    F64(f64),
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
    Text {
        start: u32,
        len: u32,
    },
    Motion {
        start: u32,
        len: u32,
    },
    List {
        start: u32,
        len: u32,
    },
    Tuple {
        start: u32,
        len: u32,
    },
    Object {
        shape: Option<(u32, u32)>,
        start: u32,
        len: u32,
    },
    Map {
        start: u32,
        len: u32,
    },
    Quat([f32; 4]),
    /// Four `Vec4` children, the columns.
    Mat4 {
        start: u32,
    },
}

/// Immutable contiguous arena backing one frozen graph.
#[derive(Debug, Default)]
pub struct FrozenSegmentInner {
    pub nodes: Vec<FrozenNode>,
    /// Key-value entries for objects and maps: `(key_start, key_len, node_idx)`.
    pub entries: Vec<(u32, u32, u32)>,
    /// Child node indices for lists and tuples.
    pub children: Vec<u32>,
    /// Single contiguous UTF-8 buffer for all interned keys, texts, and motions.
    pub strings: String,
}

/// Single-`Arc` handle to a contiguous read-only [`FrozenSegmentInner`].
#[derive(Clone, Debug)]
pub struct FrozenSegment(Arc<FrozenSegmentInner>);

impl FrozenSegment {
    /// Raw allocation identity for host/test assertions proving zero-copy sharing.
    /// Never exposed to scripts (I13).
    pub fn arc_ptr(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    /// Current `Arc` strong reference count for host/test verification of
    /// zero-atomic-contention scalar reads (H5). Never exposed to scripts (I13).
    pub fn strong_count(&self) -> usize {
        Arc::strong_count(&self.0)
    }

    /// Number of nodes stored in this segment.
    pub fn node_count(&self) -> usize {
        self.0.nodes.len()
    }

    /// Approximate bytes owned by this segment.
    pub fn byte_size(&self) -> usize {
        self.0.nodes.len() * size_of::<FrozenNode>()
            + self.0.entries.len() * size_of::<(u32, u32, u32)>()
            + self.0.children.len() * size_of::<u32>()
            + self.0.strings.len()
    }

    pub fn node(&self, index: u32) -> Option<&FrozenNode> {
        self.0.nodes.get(index as usize)
    }

    pub fn str_slice(&self, start: u32, len: u32) -> &str {
        let s = start as usize;
        let e = s + len as usize;
        self.0.strings.get(s..e).unwrap_or("")
    }

    pub fn child_indices(&self, start: u32, len: u32) -> &[u32] {
        let s = start as usize;
        let e = s + len as usize;
        self.0.children.get(s..e).unwrap_or(&[])
    }

    pub fn entry_slice(&self, start: u32, len: u32) -> &[(u32, u32, u32)] {
        let s = start as usize;
        let e = s + len as usize;
        self.0.entries.get(s..e).unwrap_or(&[])
    }

    /// The lanes of a [`FrozenNode::Mat4`].
    pub fn matrix(&self, start: u32) -> Option<[f32; 16]> {
        let mut lanes = [0.0; 16];
        let columns = self.child_indices(start, 4);
        for (i, column) in lanes.chunks_exact_mut(4).enumerate() {
            let FrozenNode::Vec4(v) = self.node(*columns.get(i)?)? else {
                return None;
            };
            column.copy_from_slice(v);
        }
        Some(lanes)
    }

    /// Deep-equal structural comparison of two nodes (used by replay / tests).
    pub fn nodes_eq(a: &FrozenRef, b: &FrozenRef) -> bool {
        if a.segment.arc_ptr() == b.segment.arc_ptr() && a.root == b.root {
            return true;
        }
        let mut stack = vec![(a.root, b.root)];
        while let Some((ia, ib)) = stack.pop() {
            let (Some(na), Some(nb)) = (a.segment.node(ia), b.segment.node(ib)) else {
                return false;
            };
            match (na, nb) {
                (FrozenNode::Null, FrozenNode::Null) => {}
                (FrozenNode::Bool(x), FrozenNode::Bool(y)) if x == y => {}
                (FrozenNode::Int(x), FrozenNode::Int(y)) if x == y => {}
                (FrozenNode::F32(x), FrozenNode::F32(y)) if x.to_bits() == y.to_bits() => {}
                (FrozenNode::F64(x), FrozenNode::F64(y)) if x.to_bits() == y.to_bits() => {}
                (FrozenNode::Frames(x), FrozenNode::Frames(y)) if x == y => {}
                (FrozenNode::Px(x), FrozenNode::Px(y))
                | (FrozenNode::Pt(x), FrozenNode::Pt(y))
                | (FrozenNode::Em(x), FrozenNode::Em(y))
                | (FrozenNode::Percent(x), FrozenNode::Percent(y))
                | (FrozenNode::Degrees(x), FrozenNode::Degrees(y))
                | (FrozenNode::Milliseconds(x), FrozenNode::Milliseconds(y))
                | (FrozenNode::Seconds(x), FrozenNode::Seconds(y))
                    if x.to_bits() == y.to_bits() => {}
                (FrozenNode::Version(x), FrozenNode::Version(y)) if x == y => {}
                (FrozenNode::Vec2(x), FrozenNode::Vec2(y))
                    if x[0].to_bits() == y[0].to_bits() && x[1].to_bits() == y[1].to_bits() => {}
                (FrozenNode::Vec3(x), FrozenNode::Vec3(y))
                    if x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits()) => {}
                (FrozenNode::Vec4(x), FrozenNode::Vec4(y))
                | (FrozenNode::Quat(x), FrozenNode::Quat(y))
                    if x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits()) => {}
                (FrozenNode::Mat4 { start: s1 }, FrozenNode::Mat4 { start: s2 }) => {
                    let columns = a.segment.child_indices(*s1, 4).iter();
                    let others = b.segment.child_indices(*s2, 4).iter();
                    stack.extend(columns.copied().zip(others.copied()));
                }
                (
                    FrozenNode::Text { start: s1, len: l1 },
                    FrozenNode::Text { start: s2, len: l2 },
                )
                | (
                    FrozenNode::Motion { start: s1, len: l1 },
                    FrozenNode::Motion { start: s2, len: l2 },
                ) if a.segment.str_slice(*s1, *l1) == b.segment.str_slice(*s2, *l2) => {}
                (
                    FrozenNode::List { start: s1, len: l1 },
                    FrozenNode::List { start: s2, len: l2 },
                )
                | (
                    FrozenNode::Tuple { start: s1, len: l1 },
                    FrozenNode::Tuple { start: s2, len: l2 },
                ) if l1 == l2 => {
                    for (&ca, &cb) in a
                        .segment
                        .child_indices(*s1, *l1)
                        .iter()
                        .zip(b.segment.child_indices(*s2, *l2))
                    {
                        stack.push((ca, cb));
                    }
                }
                (
                    FrozenNode::Object {
                        shape: sh1,
                        start: s1,
                        len: l1,
                    },
                    FrozenNode::Object {
                        shape: sh2,
                        start: s2,
                        len: l2,
                    },
                ) if l1 == l2
                    && sh1.map(|(s, l)| a.segment.str_slice(s, l))
                        == sh2.map(|(s, l)| b.segment.str_slice(s, l)) =>
                {
                    for (&(k1, kl1, v1), &(k2, kl2, v2)) in a
                        .segment
                        .entry_slice(*s1, *l1)
                        .iter()
                        .zip(b.segment.entry_slice(*s2, *l2))
                    {
                        if a.segment.str_slice(k1, kl1) != b.segment.str_slice(k2, kl2) {
                            return false;
                        }
                        stack.push((v1, v2));
                    }
                }
                (
                    FrozenNode::Map { start: s1, len: l1 },
                    FrozenNode::Map { start: s2, len: l2 },
                ) if l1 == l2 => {
                    for (&(k1, kl1, v1), &(k2, kl2, v2)) in a
                        .segment
                        .entry_slice(*s1, *l1)
                        .iter()
                        .zip(b.segment.entry_slice(*s2, *l2))
                    {
                        if a.segment.str_slice(k1, kl1) != b.segment.str_slice(k2, kl2) {
                            return false;
                        }
                        stack.push((v1, v2));
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

/// Lightweight handle pointing to a root node inside a single-`Arc` [`FrozenSegment`].
#[derive(Clone, Debug)]
pub struct FrozenRef {
    pub segment: FrozenSegment,
    pub root: u32,
}

impl PartialEq for FrozenRef {
    fn eq(&self, other: &Self) -> bool {
        FrozenSegment::nodes_eq(self, other)
    }
}

struct Builder {
    inner: FrozenSegmentInner,
    strings: BTreeMap<String, (u32, u32)>,
}

impl Builder {
    fn new() -> Self {
        Self {
            inner: FrozenSegmentInner::default(),
            strings: BTreeMap::new(),
        }
    }

    fn intern(&mut self, s: &str) -> Result<(u32, u32), Trap> {
        if let Some(&span) = self.strings.get(s) {
            return Ok(span);
        }
        let start = u32::try_from(self.inner.strings.len()).map_err(|_| Trap::HeapLimit)?;
        let len = u32::try_from(s.len()).map_err(|_| Trap::HeapLimit)?;
        self.inner.strings.push_str(s);
        self.strings.insert(s.to_owned(), (start, len));
        Ok((start, len))
    }

    fn push_node(&mut self, node: FrozenNode) -> Result<u32, Trap> {
        let idx = u32::try_from(self.inner.nodes.len()).map_err(|_| Trap::HeapLimit)?;
        self.inner.nodes.push(node);
        Ok(idx)
    }

    fn matrix(&mut self, lanes: &[f32; 16]) -> Result<FrozenNode, Trap> {
        let mut columns = [0; 4];
        for (i, column) in columns.iter_mut().enumerate() {
            let lane = |j: usize| lanes[4 * i + j];
            *column = self.push_node(FrozenNode::Vec4(std::array::from_fn(lane)))?;
        }
        let start = u32::try_from(self.inner.children.len()).map_err(|_| Trap::HeapLimit)?;
        self.inner.children.extend(columns);
        Ok(FrozenNode::Mat4 { start })
    }

    fn from_heap(&mut self, heap: &Heap, val: &Value, depth: usize) -> Result<u32, Trap> {
        if depth > 512 {
            return Err(Trap::HeapLimit);
        }
        let node = match val {
            Value::Null => FrozenNode::Null,
            Value::Bool(b) => FrozenNode::Bool(*b),
            Value::Int(i) => FrozenNode::Int(*i),
            Value::F32(f) => FrozenNode::F32(*f),
            Value::F64(f) => FrozenNode::F64(*f),
            Value::Frames(f) => FrozenNode::Frames(*f),
            Value::Px(f) => FrozenNode::Px(*f),
            Value::Pt(f) => FrozenNode::Pt(*f),
            Value::Em(f) => FrozenNode::Em(*f),
            Value::Percent(f) => FrozenNode::Percent(*f),
            Value::Degrees(f) => FrozenNode::Degrees(*f),
            Value::Milliseconds(f) => FrozenNode::Milliseconds(*f),
            Value::Seconds(f) => FrozenNode::Seconds(*f),
            Value::Version(v) => FrozenNode::Version(*v),
            Value::Vec2(v) => FrozenNode::Vec2(*v),
            Value::Vec3(v) => FrozenNode::Vec3(*v),
            Value::Vec4(v) => FrozenNode::Vec4(**v),
            Value::Quat(v) => FrozenNode::Quat(**v),
            Value::Mat4(v) => self.matrix(v)?,
            Value::Text(t) => {
                let (start, len) = self.intern(t.as_str())?;
                FrozenNode::Text { start, len }
            }
            Value::Motion(m) => {
                let (start, len) = self.intern(m.as_str())?;
                FrozenNode::Motion { start, len }
            }
            Value::List(h) => {
                let items = heap.list(*h)?.to_vec();
                let mut child_ids = Vec::with_capacity(items.len());
                for item in &items {
                    child_ids.push(self.from_heap(heap, item, depth + 1)?);
                }
                let start =
                    u32::try_from(self.inner.children.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(child_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.children.extend(child_ids);
                FrozenNode::List { start, len }
            }
            Value::Tuple(h) => {
                let items = heap.list(*h)?.to_vec();
                let mut child_ids = Vec::with_capacity(items.len());
                for item in &items {
                    child_ids.push(self.from_heap(heap, item, depth + 1)?);
                }
                let start =
                    u32::try_from(self.inner.children.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(child_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.children.extend(child_ids);
                FrozenNode::Tuple { start, len }
            }
            Value::Object(h) => {
                let fields = heap.object(*h)?;
                let shape = match fields.shape() {
                    Some(s) => Some(self.intern(s)?),
                    None => None,
                };
                let pairs: Vec<(String, Value)> = fields
                    .iter()
                    .map(|(k, v)| (k.as_str().to_owned(), v.clone()))
                    .collect();
                let mut entry_ids = Vec::with_capacity(pairs.len());
                for (k, v) in &pairs {
                    let (ks, kl) = self.intern(k)?;
                    let vi = self.from_heap(heap, v, depth + 1)?;
                    entry_ids.push((ks, kl, vi));
                }
                let start = u32::try_from(self.inner.entries.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(entry_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.entries.extend(entry_ids);
                FrozenNode::Object { shape, start, len }
            }
            Value::Map(h) => {
                let fields = heap.map(*h)?;
                let pairs: Vec<(String, Value)> = fields
                    .iter()
                    .map(|(k, v)| (k.as_str().to_owned(), v.clone()))
                    .collect();
                let mut entry_ids = Vec::with_capacity(pairs.len());
                for (k, v) in &pairs {
                    let (ks, kl) = self.intern(k)?;
                    let vi = self.from_heap(heap, v, depth + 1)?;
                    entry_ids.push((ks, kl, vi));
                }
                let start = u32::try_from(self.inner.entries.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(entry_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.entries.extend(entry_ids);
                FrozenNode::Map { start, len }
            }
            Value::Frozen(h) => {
                let existing = heap.frozen(*h)?;
                return self.copy_from_frozen(&existing.segment, existing.root, depth + 1);
            }
            Value::Cell(_)
            | Value::Closure(_)
            | Value::Coroutine(_)
            | Value::Task(_)
            | Value::Buffer(_) => {
                return Err(Trap::ExpectedReference);
            }
        };
        self.push_node(node)
    }

    fn copy_from_frozen(
        &mut self,
        seg: &FrozenSegment,
        root: u32,
        depth: usize,
    ) -> Result<u32, Trap> {
        if depth > 512 {
            return Err(Trap::HeapLimit);
        }
        let n = seg.node(root).ok_or(Trap::StaleHandle)?.clone();
        let node = match n {
            FrozenNode::Text { start, len } => {
                let (s, l) = self.intern(seg.str_slice(start, len))?;
                FrozenNode::Text { start: s, len: l }
            }
            FrozenNode::Motion { start, len } => {
                let (s, l) = self.intern(seg.str_slice(start, len))?;
                FrozenNode::Motion { start: s, len: l }
            }
            FrozenNode::List { start, len } => {
                let ids: Vec<u32> = seg.child_indices(start, len).to_vec();
                let mut child_ids = Vec::with_capacity(ids.len());
                for cid in ids {
                    child_ids.push(self.copy_from_frozen(seg, cid, depth + 1)?);
                }
                let s = u32::try_from(self.inner.children.len()).map_err(|_| Trap::HeapLimit)?;
                let l = u32::try_from(child_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.children.extend(child_ids);
                FrozenNode::List { start: s, len: l }
            }
            FrozenNode::Tuple { start, len } => {
                let ids: Vec<u32> = seg.child_indices(start, len).to_vec();
                let mut child_ids = Vec::with_capacity(ids.len());
                for cid in ids {
                    child_ids.push(self.copy_from_frozen(seg, cid, depth + 1)?);
                }
                let s = u32::try_from(self.inner.children.len()).map_err(|_| Trap::HeapLimit)?;
                let l = u32::try_from(child_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.children.extend(child_ids);
                FrozenNode::Tuple { start: s, len: l }
            }
            FrozenNode::Object { shape, start, len } => {
                let sh = match shape {
                    Some((ss, sl)) => Some(self.intern(seg.str_slice(ss, sl))?),
                    None => None,
                };
                let ents: Vec<(u32, u32, u32)> = seg.entry_slice(start, len).to_vec();
                let mut out_ents = Vec::with_capacity(ents.len());
                for (ks, kl, vi) in ents {
                    let (nks, nkl) = self.intern(seg.str_slice(ks, kl))?;
                    let nvi = self.copy_from_frozen(seg, vi, depth + 1)?;
                    out_ents.push((nks, nkl, nvi));
                }
                let s = u32::try_from(self.inner.entries.len()).map_err(|_| Trap::HeapLimit)?;
                let l = u32::try_from(out_ents.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.entries.extend(out_ents);
                FrozenNode::Object {
                    shape: sh,
                    start: s,
                    len: l,
                }
            }
            FrozenNode::Map { start, len } => {
                let ents: Vec<(u32, u32, u32)> = seg.entry_slice(start, len).to_vec();
                let mut out_ents = Vec::with_capacity(ents.len());
                for (ks, kl, vi) in ents {
                    let (nks, nkl) = self.intern(seg.str_slice(ks, kl))?;
                    let nvi = self.copy_from_frozen(seg, vi, depth + 1)?;
                    out_ents.push((nks, nkl, nvi));
                }
                let s = u32::try_from(self.inner.entries.len()).map_err(|_| Trap::HeapLimit)?;
                let l = u32::try_from(out_ents.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.entries.extend(out_ents);
                FrozenNode::Map { start: s, len: l }
            }
            other => other,
        };
        self.push_node(node)
    }

    fn from_portable(&mut self, val: &PortableValue, depth: usize) -> Result<u32, Trap> {
        if depth > 512 {
            return Err(Trap::HeapLimit);
        }
        let node = match val {
            PortableValue::Null => FrozenNode::Null,
            PortableValue::Bool(b) => FrozenNode::Bool(*b),
            PortableValue::Int(i) => FrozenNode::Int(*i),
            PortableValue::F32(f) => FrozenNode::F32(*f),
            PortableValue::F64(f) => FrozenNode::F64(*f),
            PortableValue::Frames(f) => FrozenNode::Frames(*f),
            PortableValue::Px(f) => FrozenNode::Px(*f),
            PortableValue::Pt(f) => FrozenNode::Pt(*f),
            PortableValue::Em(f) => FrozenNode::Em(*f),
            PortableValue::Percent(f) => FrozenNode::Percent(*f),
            PortableValue::Degrees(f) => FrozenNode::Degrees(*f),
            PortableValue::Milliseconds(f) => FrozenNode::Milliseconds(*f),
            PortableValue::Seconds(f) => FrozenNode::Seconds(*f),
            PortableValue::Version(v) => FrozenNode::Version(*v),
            PortableValue::Vec2(v) => FrozenNode::Vec2(*v),
            PortableValue::Vec3(v) => FrozenNode::Vec3(*v),
            PortableValue::Vec4(v) => FrozenNode::Vec4(*v),
            PortableValue::Quat(v) => FrozenNode::Quat(*v),
            PortableValue::Mat4(v) => self.matrix(v)?,
            PortableValue::Method(_) => return Err(Trap::ExpectedReference),
            PortableValue::Text(s) => {
                let (start, len) = self.intern(s)?;
                FrozenNode::Text { start, len }
            }
            PortableValue::Motion(s) => {
                let (start, len) = self.intern(s)?;
                FrozenNode::Motion { start, len }
            }
            PortableValue::List(items) => {
                let mut child_ids = Vec::with_capacity(items.len());
                for item in items {
                    child_ids.push(self.from_portable(item, depth + 1)?);
                }
                let start =
                    u32::try_from(self.inner.children.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(child_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.children.extend(child_ids);
                FrozenNode::List { start, len }
            }
            PortableValue::Tuple(items) => {
                let mut child_ids = Vec::with_capacity(items.len());
                for item in items {
                    child_ids.push(self.from_portable(item, depth + 1)?);
                }
                let start =
                    u32::try_from(self.inner.children.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(child_ids.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.children.extend(child_ids);
                FrozenNode::Tuple { start, len }
            }
            PortableValue::Object { shape, fields } => {
                let sh = match shape {
                    Some(s) => Some(self.intern(s)?),
                    None => None,
                };
                let mut ents = Vec::with_capacity(fields.len());
                for (k, v) in fields {
                    let (ks, kl) = self.intern(k)?;
                    let vi = self.from_portable(v, depth + 1)?;
                    ents.push((ks, kl, vi));
                }
                let start = u32::try_from(self.inner.entries.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(ents.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.entries.extend(ents);
                FrozenNode::Object {
                    shape: sh,
                    start,
                    len,
                }
            }
            PortableValue::Map(fields) => {
                let mut ents = Vec::with_capacity(fields.len());
                for (k, v) in fields {
                    let (ks, kl) = self.intern(k)?;
                    let vi = self.from_portable(v, depth + 1)?;
                    ents.push((ks, kl, vi));
                }
                let start = u32::try_from(self.inner.entries.len()).map_err(|_| Trap::HeapLimit)?;
                let len = u32::try_from(ents.len()).map_err(|_| Trap::HeapLimit)?;
                self.inner.entries.extend(ents);
                FrozenNode::Map { start, len }
            }
            PortableValue::Frozen(fr) => {
                return self.copy_from_frozen(&fr.segment, fr.root, depth + 1);
            }
            PortableValue::Buffer(_) | PortableValue::Task(_) => {
                return Err(Trap::ExpectedReference);
            }
        };
        self.push_node(node)
    }
}

impl FrozenRef {
    /// Freeze a live heap value graph into a contiguous single-`Arc` [`FrozenSegment`].
    /// Already-frozen values share their existing `Arc` in `O(1)` with zero copying!
    pub fn freeze_value(heap: &Heap, val: &Value) -> Result<Self, Trap> {
        if let Value::Frozen(h) = val {
            return Ok(heap.frozen(*h)?.clone());
        }
        let mut builder = Builder::new();
        let root = builder.from_heap(heap, val, 0)?;
        Ok(Self {
            segment: FrozenSegment(Arc::new(builder.inner)),
            root,
        })
    }

    /// Freeze a [`PortableValue`] into a contiguous single-`Arc` [`FrozenSegment`].
    /// Already-frozen values share their existing `Arc` in `O(1)` with zero copying!
    pub fn freeze_portable(val: &PortableValue) -> Result<Self, Trap> {
        if let PortableValue::Frozen(existing) = val {
            return Ok(existing.clone());
        }
        let mut builder = Builder::new();
        let root = builder.from_portable(val, 0)?;
        Ok(Self {
            segment: FrozenSegment(Arc::new(builder.inner)),
            root,
        })
    }

    /// Raw `Arc` pointer identity (host/test verification of zero-copy sharing).
    pub fn segment_ptr(&self) -> usize {
        self.segment.arc_ptr()
    }

    /// Current `Arc` strong reference count of the backing [`FrozenSegment`] (H5).
    pub fn segment_strong_count(&self) -> usize {
        self.segment.strong_count()
    }

    /// Resolve a field's child node index without cloning the backing `Arc` (H5).
    #[inline]
    pub fn field_node(&self, name: &str) -> Option<u32> {
        let (start, len) = match self.segment.node(self.root)? {
            FrozenNode::Object { start, len, .. } | FrozenNode::Map { start, len } => {
                (*start, *len)
            }
            _ => return None,
        };
        for &(ks, kl, vi) in self.segment.entry_slice(start, len) {
            if self.segment.str_slice(ks, kl) == name {
                return Some(vi);
            }
        }
        None
    }

    /// Resolve a list or tuple element's child node index without cloning the backing `Arc` (H5).
    #[inline]
    pub fn child_node(&self, index: usize) -> Option<u32> {
        let (start, len) = match self.segment.node(self.root)? {
            FrozenNode::List { start, len } | FrozenNode::Tuple { start, len } => (*start, *len),
            _ => return None,
        };
        self.segment.child_indices(start, len).get(index).copied()
    }

    /// Convert a non-aggregate node at `node_idx` directly into a [`Value`] with
    /// zero `Arc::clone` and zero heap allocation (H5). Returns `None` for nested
    /// aggregates (`List`, `Tuple`, `Object`, `Map`) or invalid indices.
    #[inline]
    pub fn scalar_value(&self, node_idx: u32) -> Option<Value> {
        Some(match self.segment.node(node_idx)? {
            FrozenNode::Null => Value::Null,
            FrozenNode::Bool(b) => Value::Bool(*b),
            FrozenNode::Int(i) => Value::Int(*i),
            FrozenNode::F32(f) => Value::F32(*f),
            FrozenNode::F64(f) => Value::F64(*f),
            FrozenNode::Frames(f) => Value::Frames(*f),
            FrozenNode::Px(f) => Value::Px(*f),
            FrozenNode::Pt(f) => Value::Pt(*f),
            FrozenNode::Em(f) => Value::Em(*f),
            FrozenNode::Percent(f) => Value::Percent(*f),
            FrozenNode::Degrees(f) => Value::Degrees(*f),
            FrozenNode::Milliseconds(f) => Value::Milliseconds(*f),
            FrozenNode::Seconds(f) => Value::Seconds(*f),
            FrozenNode::Version(v) => Value::Version(*v),
            FrozenNode::Vec2(v) => Value::Vec2(*v),
            FrozenNode::Vec3(v) => Value::Vec3(*v),
            FrozenNode::Vec4(v) => Value::Vec4(std::rc::Rc::new(*v)),
            FrozenNode::Quat(v) => Value::Quat(std::rc::Rc::new(*v)),
            FrozenNode::Mat4 { start } => {
                Value::Mat4(std::rc::Rc::new(self.segment.matrix(*start)?))
            }
            FrozenNode::Text { start, len } => {
                Value::Text(self.segment.str_slice(*start, *len).into())
            }
            FrozenNode::Motion { start, len } => {
                Value::Motion(self.segment.str_slice(*start, *len).into())
            }
            FrozenNode::List { .. }
            | FrozenNode::Tuple { .. }
            | FrozenNode::Object { .. }
            | FrozenNode::Map { .. } => return None,
        })
    }

    /// Copy the whole graph into ordinary, mutable values.
    pub fn thaw(&self, heap: &mut Heap) -> Result<Value, Trap> {
        self.thaw_node(self.root, heap, 0)
    }
    fn thaw_node(&self, node: u32, heap: &mut Heap, depth: usize) -> Result<Value, Trap> {
        if depth > 512 {
            return Err(Trap::HeapLimit);
        }
        if let Some(scalar) = self.scalar_value(node) {
            return Ok(scalar);
        }
        Ok(match *self.segment.node(node).ok_or(Trap::OutOfBounds)? {
            FrozenNode::Object { shape, start, len } => {
                let h = heap.alloc_object()?;
                for &(key, n, child) in self.segment.entry_slice(start, len) {
                    let value = self.thaw_node(child, heap, depth + 1)?;
                    heap.set_field(h, self.segment.str_slice(key, n), value)?;
                }
                if let Some((name, n)) = shape {
                    heap.seal_object(h, self.segment.str_slice(name, n), None)?;
                }
                Value::Object(h)
            }
            FrozenNode::Map { start, len } => {
                let h = heap.alloc_map()?;
                for &(key, n, child) in self.segment.entry_slice(start, len) {
                    let value = self.thaw_node(child, heap, depth + 1)?;
                    heap.map_insert(h, self.segment.str_slice(key, n), value)?;
                }
                Value::Map(h)
            }
            ref list @ (FrozenNode::List { start, len } | FrozenNode::Tuple { start, len }) => {
                let children = self.segment.child_indices(start, len).iter();
                let items = children
                    .map(|&child| self.thaw_node(child, heap, depth + 1))
                    .collect::<Result<_, _>>()?;
                let h = heap.list_from(items)?;
                match list {
                    FrozenNode::Tuple { .. } => Value::Tuple(h),
                    _ => Value::List(h),
                }
            }
            _ => return Err(Trap::OutOfBounds),
        })
    }

    /// Read a field directly as a VM [`Value`]: returns scalars inline with zero
    /// `Arc::clone`, only cloning the segment `Arc` for nested aggregates (H5).
    #[inline]
    pub fn field_value(&self, name: &str, heap: &mut Heap) -> Result<Option<Value>, Trap> {
        let Some(vi) = self.field_node(name) else {
            return Ok(None);
        };
        if let Some(val) = self.scalar_value(vi) {
            return Ok(Some(val));
        }
        let child = FrozenRef {
            segment: self.segment.clone(),
            root: vi,
        };
        Ok(Some(Value::Frozen(heap.alloc_frozen(child)?)))
    }

    /// Read a list/tuple element directly as a VM [`Value`]: returns scalars inline
    /// with zero `Arc::clone`, only cloning the segment `Arc` for nested aggregates (H5).
    #[inline]
    pub fn get_value(&self, index: usize, heap: &mut Heap) -> Result<Option<Value>, Trap> {
        let Some(child_idx) = self.child_node(index) else {
            return Ok(None);
        };
        if let Some(val) = self.scalar_value(child_idx) {
            return Ok(Some(val));
        }
        let child = FrozenRef {
            segment: self.segment.clone(),
            root: child_idx,
        };
        Ok(Some(Value::Frozen(heap.alloc_frozen(child)?)))
    }

    /// Element count for frozen lists, tuples, objects, maps, and texts.
    pub fn len(&self) -> Option<usize> {
        match self.segment.node(self.root)? {
            FrozenNode::List { len, .. }
            | FrozenNode::Tuple { len, .. }
            | FrozenNode::Object { len, .. }
            | FrozenNode::Map { len, .. } => Some(*len as usize),
            FrozenNode::Text { start, len } => {
                Some(self.segment.str_slice(*start, *len).chars().count())
            }
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == Some(0)
    }

    /// Read a field from a frozen object or map with zero allocation for scalars.
    pub fn field(&self, name: &str) -> Option<FrozenRef> {
        let (start, len) = match self.segment.node(self.root)? {
            FrozenNode::Object { start, len, .. } | FrozenNode::Map { start, len } => {
                (*start, *len)
            }
            _ => return None,
        };
        for &(ks, kl, vi) in self.segment.entry_slice(start, len) {
            if self.segment.str_slice(ks, kl) == name {
                return Some(FrozenRef {
                    segment: self.segment.clone(),
                    root: vi,
                });
            }
        }
        None
    }

    /// Read an element from a frozen list or tuple by index.
    pub fn get(&self, index: usize) -> Option<FrozenRef> {
        let (start, len) = match self.segment.node(self.root)? {
            FrozenNode::List { start, len } | FrozenNode::Tuple { start, len } => (*start, *len),
            _ => return None,
        };
        let &child = self.segment.child_indices(start, len).get(index)?;
        Some(FrozenRef {
            segment: self.segment.clone(),
            root: child,
        })
    }

    /// Materialize this node view into a VM [`Value`]: scalars stay inline,
    /// nested containers wrap the **same single `Arc`** with zero copying!
    pub fn to_vm_value(&self, heap: &mut Heap) -> Result<Value, Trap> {
        Ok(
            match self.segment.node(self.root).ok_or(Trap::StaleHandle)? {
                FrozenNode::Null => Value::Null,
                FrozenNode::Bool(b) => Value::Bool(*b),
                FrozenNode::Int(i) => Value::Int(*i),
                FrozenNode::F32(f) => Value::F32(*f),
                FrozenNode::F64(f) => Value::F64(*f),
                FrozenNode::Frames(f) => Value::Frames(*f),
                FrozenNode::Px(f) => Value::Px(*f),
                FrozenNode::Pt(f) => Value::Pt(*f),
                FrozenNode::Em(f) => Value::Em(*f),
                FrozenNode::Percent(f) => Value::Percent(*f),
                FrozenNode::Degrees(f) => Value::Degrees(*f),
                FrozenNode::Milliseconds(f) => Value::Milliseconds(*f),
                FrozenNode::Seconds(f) => Value::Seconds(*f),
                FrozenNode::Version(v) => Value::Version(*v),
                FrozenNode::Vec2(v) => Value::Vec2(*v),
                FrozenNode::Vec3(v) => Value::Vec3(*v),
                FrozenNode::Vec4(v) => Value::Vec4(std::rc::Rc::new(*v)),
                FrozenNode::Quat(v) => Value::Quat(std::rc::Rc::new(*v)),
                FrozenNode::Mat4 { start } => Value::Mat4(std::rc::Rc::new(
                    self.segment.matrix(*start).ok_or(Trap::StaleHandle)?,
                )),
                FrozenNode::Text { start, len } => {
                    Value::Text(self.segment.str_slice(*start, *len).into())
                }
                FrozenNode::Motion { start, len } => {
                    Value::Motion(self.segment.str_slice(*start, *len).into())
                }
                FrozenNode::List { .. }
                | FrozenNode::Tuple { .. }
                | FrozenNode::Object { .. }
                | FrozenNode::Map { .. } => Value::Frozen(heap.alloc_frozen(self.clone())?),
            },
        )
    }

    /// Deterministic canonical encoding for snapshot bytes and replay hashing.
    pub fn encode(&self, out: &mut Vec<u8>) {
        self.encode_node(self.root, out);
    }

    fn encode_node(&self, id: u32, out: &mut Vec<u8>) {
        let Some(node) = self.segment.node(id) else {
            out.push(0);
            return;
        };
        match node {
            FrozenNode::Null => out.push(0),
            FrozenNode::Bool(b) => {
                out.push(1);
                out.push(u8::from(*b));
            }
            FrozenNode::Int(i) => {
                out.push(2);
                out.extend(i.to_le_bytes());
            }
            FrozenNode::F32(f) => {
                out.push(3);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::F64(f) => {
                out.push(4);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Frames(f) => {
                out.push(5);
                out.extend(f.to_le_bytes());
            }
            FrozenNode::Px(f) => {
                out.push(6);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Pt(f) => {
                out.push(7);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Em(f) => {
                out.push(8);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Percent(f) => {
                out.push(9);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Degrees(f) => {
                out.push(10);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Milliseconds(f) => {
                out.push(11);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Seconds(f) => {
                out.push(12);
                out.extend(f.to_bits().to_le_bytes());
            }
            FrozenNode::Version(v) => {
                out.push(13);
                for x in v {
                    out.extend(x.to_le_bytes());
                }
            }
            FrozenNode::Vec2(v) => {
                out.push(14);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            FrozenNode::Vec3(v) => {
                out.push(15);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            FrozenNode::Vec4(v) => {
                out.push(16);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            FrozenNode::Text { start, len } => {
                out.push(17);
                let s = self.segment.str_slice(*start, *len);
                out.extend((s.len() as u64).to_le_bytes());
                out.extend(s.as_bytes());
            }
            FrozenNode::Motion { start, len } => {
                out.push(18);
                let s = self.segment.str_slice(*start, *len);
                out.extend((s.len() as u64).to_le_bytes());
                out.extend(s.as_bytes());
            }
            FrozenNode::List { start, len } => {
                out.push(19);
                out.extend((*len as u64).to_le_bytes());
                for &cid in self.segment.child_indices(*start, *len) {
                    self.encode_node(cid, out);
                }
            }
            FrozenNode::Tuple { start, len } => {
                out.push(20);
                out.extend((*len as u64).to_le_bytes());
                for &cid in self.segment.child_indices(*start, *len) {
                    self.encode_node(cid, out);
                }
            }
            FrozenNode::Object { shape, start, len } => {
                out.push(21);
                match shape {
                    Some((ss, sl)) => {
                        out.push(1);
                        let s = self.segment.str_slice(*ss, *sl);
                        out.extend((s.len() as u64).to_le_bytes());
                        out.extend(s.as_bytes());
                    }
                    None => out.push(0),
                }
                out.extend((*len as u64).to_le_bytes());
                for &(ks, kl, vi) in self.segment.entry_slice(*start, *len) {
                    let k = self.segment.str_slice(ks, kl);
                    out.extend((k.len() as u64).to_le_bytes());
                    out.extend(k.as_bytes());
                    self.encode_node(vi, out);
                }
            }
            FrozenNode::Quat(v) => {
                out.push(23);
                for x in v {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            FrozenNode::Mat4 { start } => {
                out.push(24);
                for x in self.segment.matrix(*start).unwrap_or_default() {
                    out.extend(x.to_bits().to_le_bytes());
                }
            }
            FrozenNode::Map { start, len } => {
                out.push(22);
                out.extend((*len as u64).to_le_bytes());
                for &(ks, kl, vi) in self.segment.entry_slice(*start, *len) {
                    let k = self.segment.str_slice(ks, kl);
                    out.extend((k.len() as u64).to_le_bytes());
                    out.extend(k.as_bytes());
                    self.encode_node(vi, out);
                }
            }
        }
    }
}
