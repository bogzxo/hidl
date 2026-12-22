//! Run-time support for compiled code: how HIDL values travel in registers,
//! the per-call context, and the helpers compiled code calls for anything it
//! does not do inline. The JIT and the `.hni` image loader share all of it.
//!
//! Compiled code reads and writes slots of live class instances, packed
//! buffers and globals in place. Three rules keep that sound:
//!
//! - Nothing is collected during a call. Collection needs `finish_tick`.
//! - Addresses come from the mutable accessors of the heap, so the page behind
//!   them is not shared with a snapshot, and heap pages never move.
//! - Interpreted code may grow an instance or move a buffer away, and `push`
//!   and `pop` move or shorten a list. Every entry into the interpreter and
//!   each of those two bumps [`JitContext::epoch`], and compiled code looks its
//!   addresses up again when the count changed.
//!
//! The host can write any value into a list a script typed, so compiled code
//! compares the tag of every element it touches and never trusts the type.

use crate::plan::{EnumPlan, Layouts, Recipe, RecordRecipe, Ty};
use hidl_compiler::mir::{BufferElem, Element, FnId, Global, TrapKind, Type as MirType};
use hidl_compiler::{Program, Site};
use hidl_runtime::{
    Closure, Handle, Object, Text, Value, Vm,
    vm::{CLASS_TAG, Fault, NativeOutcome, NativeTier, Reason},
};
use std::any::Any;
use std::collections::BTreeMap;
use std::mem::{offset_of, size_of};
use std::sync::Arc;

/// Longest argument or result list in words.
pub const WORDS: usize = 40;

/// Per-call state shared by every compiled frame of one entry.
#[repr(C)]
pub struct JitContext {
    /// Frames the VM would allow, counted like its own.
    pub max_depth: u64,
    /// The lowest stack address a new frame may start at.
    pub stack_limit: u64,
    /// Operands of the last fault: `Zero(l, r)` or `Bounds { index, length }`.
    pub operands: [i64; 2],
    /// The VM's cancellation flag, polled on every back edge.
    cancel: *const u8,
    /// First element of the VM's global table.
    globals: *mut u8,
    /// Slots of an instance that has none compiled code may touch.
    absent: *const u8,
    /// Times this call entered the interpreter or resized a list.
    epoch: u64,
    /// Words passed to and returned from helpers.
    words: [u64; WORDS],
    // Not read by compiled code.
    vm: *mut Vm,
    layouts: *const Layouts,
    raised: Option<(Reason, Option<Site>)>,
}
pub(crate) mod field {
    use super::{JitContext, offset_of};
    pub const MAX_DEPTH: i32 = offset_of!(JitContext, max_depth) as i32;
    pub const STACK_LIMIT: i32 = offset_of!(JitContext, stack_limit) as i32;
    pub const OPERANDS: i32 = offset_of!(JitContext, operands) as i32;
    pub const CANCEL: i32 = offset_of!(JitContext, cancel) as i32;
    pub const GLOBALS: i32 = offset_of!(JitContext, globals) as i32;
    pub const ABSENT: i32 = offset_of!(JitContext, absent) as i32;
    pub const EPOCH: i32 = offset_of!(JitContext, epoch) as i32;
    pub const WORDS: i32 = offset_of!(JitContext, words) as i32;
}

/// Bytes between two slots of an instance.
pub(crate) const SLOT: usize = size_of::<(Text, Value)>();
/// Where the value sits in a slot.
pub(crate) const SLOT_VALUE: usize = offset_of!((Text, Value), 1);
/// Bytes between two elements of a list.
pub(crate) const ITEM: usize = size_of::<Value>();
/// Bytes between two globals.
pub(crate) const GLOBAL: usize = size_of::<Option<Value>>();

/// Slots of [`ABSENT`]: no tag matches, so every inline access of an instance
/// that is null, stale or of a changed shape takes the helper instead.
const ABSENT_SLOTS: usize = 256;
static ABSENT: [u64; ABSENT_SLOTS * SLOT / 8] = [u64::MAX; ABSENT_SLOTS * SLOT / 8];
/// Classes with more fields than this are left to the interpreter.
pub(crate) const MAX_SLOT: u16 = ABSENT_SLOTS as u16 - 1;

/// The tag byte `Value` starts with (it is `repr(u8)`).
fn tag_of(v: &Value) -> u8 {
    // SAFETY: a `repr(u8)` enum starts with its `u8` discriminant.
    unsafe { *std::ptr::from_ref(v).cast::<u8>() }
}

/// Tag byte and payload offset of a value compiled code touches in place.
pub(crate) fn inline_layout(ty: Ty) -> Option<(u8, i32)> {
    Some(match ty {
        Ty::Bool => (tag_of(&Value::Bool(false)), 1),
        Ty::Int => (tag_of(&Value::Int(0)), 8),
        Ty::F32 => (tag_of(&Value::F32(0.0)), 4),
        Ty::F64 => (tag_of(&Value::F64(0.0)), 8),
        Ty::Vec(2) => (tag_of(&Value::Vec2([0.0; 2])), 4),
        Ty::Vec(3) => (tag_of(&Value::Vec3([0.0; 3])), 4),
        _ => return None,
    })
}

/// Version of the native ABI between compiled code and the runtime helpers it
/// calls. Change it when a helper changes its meaning without changing a layout.
pub const ABI_VERSION: u32 = 1;

/// Everything compiled code assumes about this build of the runtime. An image
/// built against another layout must not run.
pub fn abi_fingerprint() -> u64 {
    let mut parts = vec![
        size_of::<Value>(),
        size_of::<JitContext>(),
        SLOT,
        SLOT_VALUE,
        GLOBAL,
        WORDS,
        CLASS_TAG as usize,
    ];
    for ty in [Ty::Bool, Ty::Int, Ty::F32, Ty::F64, Ty::Vec(2), Ty::Vec(3)] {
        let (tag, offset) = inline_layout(ty).expect("inline type");
        parts.extend([usize::from(tag), offset as usize]);
    }
    parts.push(ABI_VERSION as usize);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        h = (h ^ part as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Why a fault site faults, in the interpreter's terms.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// `Zero(operands)`.
    Zero,
    /// `Bounds` with the operands as index and length.
    Bounds,
    Boundary {
        expected: MirType,
        actual: MirType,
    },
    Member(String),
    Invalid,
    Depth,
    Cancelled,
    Explicit(TrapKind),
    /// A helper left the reason in the context.
    Raised,
}

/// A place where compiled code can fault.
#[derive(Clone, Debug, PartialEq)]
pub struct FaultSite {
    pub site: Site,
    pub why: Why,
}

const TYPES: [MirType; 10] = [
    MirType::Null,
    MirType::Bool,
    MirType::Int,
    MirType::F32,
    MirType::F64,
    MirType::Vec2,
    MirType::Vec3,
    MirType::Vec4,
    MirType::Str,
    MirType::Dynamic,
];
/// Elements a list in registers can have, with a number for those that name a
/// declaration.
fn element_code(e: Element) -> (u8, u32) {
    match e {
        Element::Int => (0, 0),
        Element::Bool => (1, 0),
        Element::F32 => (2, 0),
        Element::F64 => (3, 0),
        Element::Vec2 => (4, 0),
        Element::Vec3 => (5, 0),
        Element::Vec4 => (6, 0),
        Element::Class(n) => (7, n),
        Element::Enum(n) => (8, n),
        Element::Record(n) => (9, n),
        Element::U8 | Element::Text | Element::Motion | Element::Measure(_) => {
            unreachable!("not an element a plan holds")
        }
    }
}
fn element_of(code: u8, n: u32) -> Option<Element> {
    Some(match code {
        0 => Element::Int,
        1 => Element::Bool,
        2 => Element::F32,
        3 => Element::F64,
        4 => Element::Vec2,
        5 => Element::Vec3,
        6 => Element::Vec4,
        7 => Element::Class(n),
        8 => Element::Enum(n),
        9 => Element::Record(n),
        _ => return None,
    })
}
fn encode_type(ty: MirType) -> [u8; 5] {
    let (kind, n) = match ty {
        MirType::Record(n) => (0x83, n),
        // Only a type compiled code holds is ever expected.
        MirType::List(e) => {
            let (code, n) = element_code(e);
            (0x90 | code, n)
        }
        MirType::Class(n) => (0x80, n),
        MirType::Enum(n) => (0x81, n),
        MirType::Buffer(e) => (0x82, e.to_buffer_elem().map_or(0, |e| e as u32)),
        ty => (TYPES.iter().position(|&t| t == ty).unwrap_or(9) as u8, 0),
    };
    let n = n.to_le_bytes();
    [kind, n[0], n[1], n[2], n[3]]
}
fn decode_type(b: &[u8]) -> Option<MirType> {
    let n = u32::from_le_bytes(b.get(1..5)?.try_into().ok()?);
    Some(match b[0] {
        0x80 => MirType::Class(n),
        0x81 => MirType::Enum(n),
        0x82 => MirType::Buffer(
            *[Element::U8, Element::Int, Element::F32, Element::F64].get(n as usize)?,
        ),
        0x83 => MirType::Record(n),
        k @ 0x90..=0x9f => MirType::List(element_of(k & 0xf, n)?),
        k => *TYPES.get(k as usize)?,
    })
}

impl FaultSite {
    /// Append the image form: three `u32`, a kind byte and its operands.
    pub fn encode(&self, out: &mut Vec<u8>) {
        for n in [self.site.file, self.site.span.start, self.site.span.end] {
            out.extend((n as u32).to_le_bytes());
        }
        match &self.why {
            Why::Zero => out.push(0),
            Why::Bounds => out.push(1),
            Why::Boundary { expected, actual } => {
                out.push(2);
                out.extend(encode_type(*expected));
                out.extend(encode_type(*actual));
            }
            Why::Member(name) => {
                out.push(3);
                put_text(out, name);
            }
            Why::Invalid => out.push(4),
            Why::Depth => out.push(5),
            Why::Cancelled => out.push(6),
            Why::Explicit(kind) => out.push(match kind {
                TrapKind::ZeroDivisor => 7,
                TrapKind::TypeCheck => 8,
                TrapKind::Index => 9,
                TrapKind::Member => 10,
            }),
            Why::Raised => out.push(11),
        }
    }
    /// Read one site off the front of `input`.
    pub fn decode(input: &mut &[u8]) -> Option<Self> {
        let (file, start, end) = (take_u32(input)?, take_u32(input)?, take_u32(input)?);
        let why = match take(input, 1)?[0] {
            0 => Why::Zero,
            1 => Why::Bounds,
            2 => Why::Boundary {
                expected: decode_type(take(input, 5)?)?,
                actual: decode_type(take(input, 5)?)?,
            },
            3 => Why::Member(take_text(input)?),
            4 => Why::Invalid,
            5 => Why::Depth,
            6 => Why::Cancelled,
            7 => Why::Explicit(TrapKind::ZeroDivisor),
            8 => Why::Explicit(TrapKind::TypeCheck),
            9 => Why::Explicit(TrapKind::Index),
            10 => Why::Explicit(TrapKind::Member),
            11 => Why::Raised,
            _ => return None,
        };
        let span = hidl_syntax::Span { start, end };
        Some(Self {
            site: Site { file, span },
            why,
        })
    }
}

/// `extern "C" fn(context, arguments, results, depth) -> status`.
pub type Entry = unsafe extern "C" fn(*mut JitContext, *const u64, *mut u64, u64) -> u64;

/// Registers in and out of a compiled function.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signature {
    pub params: Vec<Ty>,
    /// Contents of the captured cells, after the parameters.
    pub captured: Vec<Ty>,
    pub result: Option<(Ty, bool)>,
}

/// What a caller needs besides the code. The JIT passes it on; an image
/// stores it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    pub signatures: BTreeMap<FnId, Signature>,
    /// Indexed by the site field of a status word.
    pub sites: BTreeMap<FnId, Vec<FaultSite>>,
    /// Indexed by the call number passed to [`hidl_rt_call`].
    pub calls: Vec<Recipe>,
    /// Indexed by the number passed to [`hidl_rt_record`].
    pub literals: Vec<RecordRecipe>,
    pub uses_core: bool,
}

fn put_u32(out: &mut Vec<u8>, n: usize) {
    out.extend((n as u32).to_le_bytes());
}
fn take<'a>(input: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, tail) = input.split_at_checked(n)?;
    *input = tail;
    Some(head)
}
fn take_u32(input: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(take(input, 4)?.try_into().ok()?) as usize)
}
fn put_text(out: &mut Vec<u8>, s: &str) {
    put_u32(out, s.len());
    out.extend(s.as_bytes());
}
fn take_text(input: &mut &[u8]) -> Option<String> {
    let n = take_u32(input)?;
    Some(std::str::from_utf8(take(input, n)?).ok()?.to_owned())
}
/// A count that cannot exceed the bytes left, whatever the input claims.
fn take_count(input: &mut &[u8]) -> Option<usize> {
    take_u32(input).filter(|&n| n <= input.len())
}
fn ty_code(ty: Ty) -> (u8, u32) {
    match ty {
        Ty::Int => (1, 0),
        Ty::Bool => (2, 0),
        Ty::F32 => (3, 0),
        Ty::F64 => (4, 0),
        Ty::Vec(n) => (5, u32::from(n)),
        Ty::Buf(e) => (6, e as u32),
        Ty::Class(c) => (7, c),
        Ty::Enum(e) => (8, e),
        Ty::Record(r) => (9, r),
        Ty::List(e) => {
            let (code, n) = element_code(e);
            (16 + code, n)
        }
    }
}
fn ty_of(code: u8, n: u32) -> Option<Ty> {
    Some(match code {
        1 => Ty::Int,
        2 => Ty::Bool,
        3 => Ty::F32,
        4 => Ty::F64,
        5 if (2..=4).contains(&n) => Ty::Vec(n as u8),
        6 => Ty::Buf(
            *[
                BufferElem::U8,
                BufferElem::Int,
                BufferElem::F32,
                BufferElem::F64,
            ]
            .get(n as usize)?,
        ),
        7 => Ty::Class(n),
        8 => Ty::Enum(n),
        9 => Ty::Record(n),
        16..=31 => Ty::List(element_of(code - 16, n)?),
        _ => return None,
    })
}
/// A type as one argument of a helper.
pub(crate) fn pack_ty(ty: Ty) -> i64 {
    let (code, n) = ty_code(ty);
    i64::from(code) | i64::from(n) << 8
}
fn unpack_ty(word: u64) -> Option<Ty> {
    ty_of(word as u8, (word >> 8) as u32)
}
/// `None` is null, the flag says "or null".
fn put_ty(out: &mut Vec<u8>, ty: Option<(Ty, bool)>) {
    let (code, n) = ty.map_or((0, 0), |t| ty_code(t.0));
    out.push(code | u8::from(ty.is_some_and(|t| t.1)) << 7);
    out.extend(n.to_le_bytes());
}
fn take_ty(input: &mut &[u8]) -> Option<Option<(Ty, bool)>> {
    let code = take(input, 1)?[0];
    let n = take_u32(input)? as u32;
    if code & 0x7f == 0 {
        return Some(None);
    }
    Some(Some((ty_of(code & 0x7f, n)?, code & 0x80 != 0)))
}
fn put_types(out: &mut Vec<u8>, types: impl ExactSizeIterator<Item = Option<(Ty, bool)>>) {
    put_u32(out, types.len());
    types.for_each(|t| put_ty(out, t));
}
fn take_types(input: &mut &[u8]) -> Option<Vec<Option<(Ty, bool)>>> {
    let n = take_count(input)?;
    (0..n).map(|_| take_ty(input)).collect()
}
fn plain(types: Vec<Option<(Ty, bool)>>) -> Option<Vec<Ty>> {
    types.into_iter().map(|t| t.map(|t| t.0)).collect()
}

impl Tables {
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.push(u8::from(self.uses_core));
        put_u32(out, self.signatures.len());
        for (id, s) in &self.signatures {
            put_u32(out, id.0 as usize);
            put_types(out, s.params.iter().map(|&t| Some((t, false))));
            put_types(out, s.captured.iter().map(|&t| Some((t, false))));
            put_ty(out, s.result);
        }
        put_u32(out, self.sites.len());
        for (id, sites) in &self.sites {
            put_u32(out, id.0 as usize);
            put_u32(out, sites.len());
            sites.iter().for_each(|s| s.encode(out));
        }
        put_u32(out, self.calls.len());
        for call in &self.calls {
            put_u32(out, call.target.0 as usize);
            put_text(out, call.method.as_deref().unwrap_or(""));
            put_types(out, call.args.iter().copied());
            put_ty(out, call.result);
        }
        put_u32(out, self.literals.len());
        for literal in &self.literals {
            put_u32(out, literal.shape as usize);
            // No count is every field, which a partial record never has.
            put_u32(out, literal.supplied.map_or(0, |n| n as usize + 1));
            put_u32(out, literal.fields.len());
            for (name, ty) in &literal.fields {
                put_text(out, name);
                put_ty(out, *ty);
            }
        }
    }
    /// Read the tables off the front of `input`.
    pub fn decode(input: &mut &[u8]) -> Option<Self> {
        let mut out = Self {
            uses_core: take(input, 1)?[0] != 0,
            ..Self::default()
        };
        for _ in 0..take_count(input)? {
            let id = FnId(take_u32(input)? as u32);
            let signature = Signature {
                params: plain(take_types(input)?)?,
                captured: plain(take_types(input)?)?,
                result: take_ty(input)?,
            };
            out.signatures.insert(id, signature);
        }
        for _ in 0..take_count(input)? {
            let id = FnId(take_u32(input)? as u32);
            let n = take_count(input)?;
            let sites = (0..n)
                .map(|_| FaultSite::decode(input))
                .collect::<Option<_>>()?;
            out.sites.insert(id, sites);
        }
        for _ in 0..take_count(input)? {
            out.calls.push(Recipe {
                target: FnId(take_u32(input)? as u32),
                method: Some(take_text(input)?).filter(|m| !m.is_empty()),
                args: take_types(input)?,
                result: take_ty(input)?,
            });
        }
        for _ in 0..take_count(input)? {
            let shape = take_u32(input)? as u32;
            let supplied = (take_u32(input)? as u32).checked_sub(1);
            let n = take_count(input)?;
            let fields = (0..n).map(|_| Some((take_text(input)?, take_ty(input)?)));
            out.literals.push(RecordRecipe {
                shape,
                supplied,
                fields: fields.collect::<Option<_>>()?,
            });
        }
        Some(out)
    }
}

/// Everything needed to call the compiled functions of one program.
pub struct NativeCode {
    layouts: Layouts,
    entries: Vec<Option<(Entry, Signature)>>,
    sites: BTreeMap<FnId, Vec<FaultSite>>,
    uses_core: bool,
    /// Whatever keeps the machine code mapped.
    _memory: Box<dyn Any + Send + Sync>,
}

// SAFETY: the entry pointers are immutable code, the rest is plain data.
unsafe impl Send for NativeCode {}
unsafe impl Sync for NativeCode {}

const NOWHERE: Site = Site {
    file: 0,
    span: hidl_syntax::Span { start: 0, end: 0 },
};

/// Stack a native call may use below its entry before faulting with `Depth`,
/// well inside the 1 MiB default thread stack on Windows.
const STACK_BUDGET: u64 = 512 * 1024;

impl NativeCode {
    /// # Safety
    ///
    /// Every address in `code` must be the entry wrapper `backend` emitted for
    /// that function of `program` together with `tables`, and must stay mapped
    /// while `memory` lives.
    pub unsafe fn new(
        program: &Program,
        tables: Tables,
        code: &BTreeMap<FnId, *const u8>,
        memory: Box<dyn Any + Send + Sync>,
    ) -> Self {
        let mut entries: Vec<Option<(Entry, Signature)>> = Vec::new();
        entries.resize_with(program.mir().functions.len(), || None);
        for (id, signature) in tables.signatures {
            if let (Some(&ptr), Some(slot)) = (code.get(&id), entries.get_mut(id.0 as usize)) {
                // SAFETY: promised by the caller.
                let entry = unsafe { std::mem::transmute::<*const u8, Entry>(ptr) };
                *slot = Some((entry, signature));
            }
        }
        let mut layouts = Layouts::new(program);
        layouts.calls = tables.calls;
        layouts.literals = tables.literals;
        Self {
            layouts,
            entries,
            sites: tables.sites,
            uses_core: tables.uses_core,
            _memory: memory,
        }
    }

    pub fn compiled(&self, id: FnId) -> bool {
        self.entries.get(id.0 as usize).is_some_and(Option::is_some)
    }

    /// Run `id`. Arguments the function was not compiled for are declined
    /// before anything happens, so the interpreter can take the call.
    pub fn call(
        &self,
        vm: &mut Vm,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
    ) -> NativeOutcome {
        let Some(Some((code, entry))) = self.entries.get(id.0 as usize) else {
            return NativeOutcome::Declined;
        };
        // Compiled code folds literal globals, so they must have been set.
        if args.len() != entry.params.len()
            || !vm.is_initialized()
            || self.uses_core && !vm.has_core()
        {
            return NativeOutcome::Declined;
        }
        let mut words = [0u64; WORDS];
        let mut at = 0;
        for (v, &ty) in args.iter().zip(&entry.params) {
            if !self.layouts.write(vm, v, ty, &mut words, &mut at) {
                return NativeOutcome::Declined;
            }
        }
        if !entry.captured.is_empty() {
            let Some(h) = closure else {
                return NativeOutcome::Declined;
            };
            for (i, &ty) in entry.captured.iter().enumerate() {
                let content = vm
                    .heap()
                    .closure(h)
                    .ok()
                    .and_then(|c| c.captures.get(i).copied())
                    .and_then(|cell| vm.heap().cell(cell).ok().cloned());
                let Some(v) = content else {
                    return NativeOutcome::Declined;
                };
                if !self.layouts.write(vm, &v, ty, &mut words, &mut at) {
                    return NativeOutcome::Declined;
                }
            }
        }
        let marker = 0u8;
        let here = std::ptr::addr_of!(marker) as u64;
        let depth = vm.frames().len() as u64;
        let max_depth = vm.limits().depth as u64;
        if depth >= max_depth {
            return NativeOutcome::Declined;
        }
        let outermost = *vm.native_stack_limit() == 0;
        if outermost {
            *vm.native_stack_limit() = here.saturating_sub(STACK_BUDGET);
        }
        let stack_limit = *vm.native_stack_limit();
        let mut context = JitContext {
            max_depth,
            stack_limit,
            operands: [0; 2],
            cancel: std::ptr::from_ref(vm.cancel_flag()).cast(),
            globals: vm.global_slots().as_mut_ptr().cast(),
            absent: ABSENT.as_ptr().cast(),
            epoch: 0,
            words: [0; WORDS],
            vm: std::ptr::from_mut(vm),
            layouts: &self.layouts,
            raised: None,
        };
        let mut out = [0u64; WORDS];
        // SAFETY: `code` is the wrapper `backend::lower_entry` emitted with this
        // signature. It reads the words of the parameters written above, writes
        // at most the words of the result, and everything the context points
        // to outlives the call. `vm` is not used here until it returns.
        let status = unsafe { code(&mut context, words.as_ptr(), out.as_mut_ptr(), depth) };
        if outermost {
            *vm.native_stack_limit() = 0;
        }
        if status != 0 {
            let (reason, site) = self.fault(status, &mut context);
            return NativeOutcome::Fault(reason, site);
        }
        let Some((ty, nullable)) = entry.result else {
            return NativeOutcome::Value(Value::Null);
        };
        let mut at = 0;
        if nullable && out[0] != 0 {
            return NativeOutcome::Value(Value::Null);
        }
        at += usize::from(nullable);
        match self.layouts.read(vm, ty, &out, &mut at) {
            Ok(v) => NativeOutcome::Value(v),
            Err(reason) => NativeOutcome::Fault(reason, NOWHERE),
        }
    }

    fn fault(&self, status: u64, context: &mut JitContext) -> (Reason, Site) {
        let function = FnId(((status >> 8) & 0xff_ffff) as u32);
        let index = (status >> 32) as usize;
        let Some(at) = self.sites.get(&function).and_then(|s| s.get(index)) else {
            return (Reason::Invalid, NOWHERE);
        };
        let [a, b] = context.operands;
        let mut site = at.site;
        let reason = match &at.why {
            Why::Zero => Reason::Zero(a, b),
            Why::Bounds => Reason::Bounds {
                index: a,
                length: b as usize,
            },
            Why::Boundary { expected, actual } => Reason::Boundary {
                expected: *expected,
                actual: *actual,
            },
            Why::Member(name) => Reason::Member(name.clone()),
            Why::Invalid => Reason::Invalid,
            Why::Depth => Reason::Depth(context.max_depth as usize),
            Why::Cancelled => Reason::Cancelled,
            Why::Explicit(kind) => Reason::Explicit(*kind),
            Why::Raised => match context.raised.take() {
                Some((reason, inner)) => {
                    site = inner.unwrap_or(site);
                    reason
                }
                None => Reason::Invalid,
            },
        };
        (reason, site)
    }
}

impl Layouts {
    /// Write `v` as the words of a `ty`. False when it is not one, which the
    /// caller leaves to the interpreter to report.
    pub(crate) fn write(
        &self,
        vm: &mut Vm,
        v: &Value,
        ty: Ty,
        out: &mut [u64],
        at: &mut usize,
    ) -> bool {
        let mut put = |w: u64| {
            out[*at] = w;
            *at += 1;
        };
        let pack = |a: f32, b: f32| u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32;
        match (ty, v) {
            (Ty::Int, Value::Int(n)) => put(*n as u64),
            (Ty::Bool, Value::Bool(b)) => put(u64::from(*b)),
            (Ty::F32, Value::F32(x)) => put(u64::from(x.to_bits())),
            (Ty::F64, Value::F64(x)) => put(x.to_bits()),
            (Ty::Vec(2), Value::Vec2([x, y])) => put(pack(*x, *y)),
            (Ty::Vec(3), Value::Vec3([x, y, z])) => {
                put(pack(*x, *y));
                put(pack(*z, 0.0));
            }
            (Ty::Vec(4), Value::Vec4(v)) => {
                put(pack(v[0], v[1]));
                put(pack(v[2], v[3]));
            }
            (Ty::Buf(elem), Value::Buffer(h)) => {
                let Ok((actual, ptr, len)) = vm.heap_mut().buffer_raw_mut(*h) else {
                    return false;
                };
                if actual != elem.into() {
                    return false;
                }
                let (key, branch) = h.to_bits();
                put(key);
                put(u64::from(branch));
                put(ptr as u64);
                put(len as u64);
            }
            (Ty::Class(_), Value::Null) => {
                put(0);
                put(0);
                put(ABSENT.as_ptr() as u64);
            }
            (Ty::Class(class), Value::Object(h)) => {
                let ptr = self.slots(vm, *h, class);
                if ptr == ABSENT.as_ptr() as u64 && vm.check_type(v, MirType::Class(class)).is_err()
                {
                    return false;
                }
                let (key, branch) = h.to_bits();
                put(key);
                put(u64::from(branch));
                put(ptr);
            }
            (Ty::Record(id), Value::Object(h)) => {
                if vm.check_type(v, MirType::Record(id)).is_err() {
                    return false;
                }
                let (key, branch) = h.to_bits();
                put(key);
                put(u64::from(branch));
                put(self.fields(vm, *h, id));
            }
            (Ty::List(el), Value::List(h)) => {
                // Scans the elements the first time only.
                if vm.check_type(v, MirType::List(el)).is_err() {
                    return false;
                }
                let Ok(items) = vm.heap_mut().list_slice_mut(*h) else {
                    return false;
                };
                let (ptr, len) = (items.as_mut_ptr() as u64, items.len() as u64);
                let (key, branch) = h.to_bits();
                put(key);
                put(u64::from(branch));
                put(ptr);
                put(len);
            }
            (Ty::Enum(id), v) => {
                let Some(plan) = self.enums.get(id as usize).and_then(Option::as_ref) else {
                    return false;
                };
                let start = *at;
                *at += 1 + plan.words;
                out[start..*at].fill(0);
                return read_variant(vm, plan, v, &mut out[start..*at]);
            }
            _ => return false,
        }
        true
    }

    /// Rebuild a value from its words.
    pub(crate) fn read(
        &self,
        vm: &mut Vm,
        ty: Ty,
        words: &[u64],
        at: &mut usize,
    ) -> Result<Value, Reason> {
        let mut take = || {
            *at += 1;
            words[*at - 1]
        };
        let split = |w: u64| (f32::from_bits(w as u32), f32::from_bits((w >> 32) as u32));
        Ok(match ty {
            Ty::Int => Value::Int(take() as i64),
            Ty::Bool => Value::Bool(take() & 0xff != 0),
            Ty::F32 => Value::F32(f32::from_bits(take() as u32)),
            Ty::F64 => Value::F64(f64::from_bits(take())),
            Ty::Vec(2) => {
                let (x, y) = split(take());
                Value::Vec2([x, y])
            }
            Ty::Vec(n) => {
                let ((x, y), (z, w)) = (split(take()), split(take()));
                if n == 3 {
                    Value::Vec3([x, y, z])
                } else {
                    Value::Vec4([x, y, z, w].into())
                }
            }
            Ty::Buf(_) => {
                let (key, branch) = (take(), take());
                *at += 2;
                Value::Buffer(Handle::from_bits(key, branch as u32))
            }
            Ty::Class(_) | Ty::Record(_) => {
                let (key, branch) = (take(), take());
                *at += 1;
                object(key, branch as u32)
            }
            Ty::List(_) => {
                let (key, branch) = (take(), take());
                *at += 2;
                Value::List(Handle::from_bits(key, branch as u32))
            }
            Ty::Enum(id) => {
                let plan = self
                    .enums
                    .get(id as usize)
                    .and_then(Option::as_ref)
                    .ok_or(Reason::Invalid)?;
                let start = *at;
                *at += 1 + plan.words;
                make_variant(vm, id, plan, &words[start..*at])?
            }
        })
    }

    /// Address of the first slot of an instance whose shape is exactly as
    /// declared, or of [`ABSENT`].
    fn slots(&self, vm: &mut Vm, h: Handle<Object>, class: u32) -> u64 {
        let count = self.classes[class as usize].slots;
        vm.heap_mut()
            .tagged_slots(h, CLASS_TAG | class, count)
            .map_or(ABSENT.as_ptr() as u64, |s| s.as_mut_ptr() as u64)
    }

    /// Address of the first field of a record that has them in declared order,
    /// or of [`ABSENT`]. Nothing writes to a record, so it stays valid for the
    /// whole call.
    fn fields(&self, vm: &Vm, h: Handle<Object>, shape: u32) -> u64 {
        let plan = &self.records[shape as usize].fields;
        match vm.heap().object(h).map(|f| f.slots()) {
            Ok(slots)
                if slots.len() >= plan.len()
                    && slots
                        .iter()
                        .zip(plan)
                        .all(|((key, _), (name, _))| key.as_str() == name) =>
            {
                slots.as_ptr() as u64
            }
            _ => ABSENT.as_ptr() as u64,
        }
    }
}

fn object(key: u64, branch: u32) -> Value {
    if key == 0 {
        Value::Null
    } else {
        Value::Object(Handle::from_bits(key, branch))
    }
}

/// `[tag, payload words]` of an enum value; tag −1 is null.
fn read_variant(vm: &Vm, plan: &EnumPlan, v: &Value, out: &mut [u64]) -> bool {
    let h = match v {
        Value::Null => {
            out[0] = u64::MAX;
            return true;
        }
        Value::Object(h) => *h,
        _ => return false,
    };
    let Ok(fields) = vm.heap().object(h) else {
        return false;
    };
    let Some(variant) = (match fields.variant_tag() {
        Some(tag) => plan.variants.iter().find(|v| v.tag == tag),
        // Decoded from another isolate: only the nominal identity remains.
        None => fields
            .shape()
            .and_then(|shape| plan.variants.iter().find(|v| v.identity == shape)),
    }) else {
        return false;
    };
    out[0] = u64::from(variant.tag);
    let slots = fields.slots();
    if slots.len() != variant.payload.len() {
        return false;
    }
    for ((&ty, &offset), (_, v)) in variant.payload.iter().zip(&plan.offsets).zip(slots) {
        let word = &mut out[1 + offset..];
        let pack = |a: f32, b: f32| u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32;
        match (ty, v) {
            (Ty::Int, Value::Int(n)) => word[0] = *n as u64,
            (Ty::Bool, Value::Bool(b)) => word[0] = u64::from(*b),
            (Ty::F32, Value::F32(x)) => word[0] = u64::from(x.to_bits()),
            (Ty::F64, Value::F64(x)) => word[0] = x.to_bits(),
            (Ty::Vec(2), Value::Vec2([x, y])) => word[0] = pack(*x, *y),
            (Ty::Vec(3), Value::Vec3([x, y, z])) => {
                word[0] = pack(*x, *y);
                word[1] = pack(*z, 0.0);
            }
            (Ty::Vec(4), Value::Vec4(v)) => {
                word[0] = pack(v[0], v[1]);
                word[1] = pack(v[2], v[3]);
            }
            _ => return false,
        }
    }
    true
}

fn make_variant(vm: &mut Vm, id: u32, plan: &EnumPlan, words: &[u64]) -> Result<Value, Reason> {
    if words[0] as i64 == -1 {
        return Ok(Value::Null);
    }
    let variant = plan
        .variants
        .iter()
        .find(|v| u64::from(v.tag) == words[0])
        .ok_or(Reason::Invalid)?;
    let split = |w: u64| (f32::from_bits(w as u32), f32::from_bits((w >> 32) as u32));
    let payload = variant.payload.iter().zip(&plan.offsets).map(|(&ty, &o)| {
        let w = words[1 + o];
        match ty {
            Ty::Int => Value::Int(w as i64),
            Ty::Bool => Value::Bool(w & 0xff != 0),
            Ty::F32 => Value::F32(f32::from_bits(w as u32)),
            Ty::F64 => Value::F64(f64::from_bits(w)),
            Ty::Vec(2) => {
                let (x, y) = split(w);
                Value::Vec2([x, y])
            }
            Ty::Vec(n) => {
                let ((x, y), (z, w)) = (split(w), split(words[2 + o]));
                if n == 3 {
                    Value::Vec3([x, y, z])
                } else {
                    Value::Vec4([x, y, z, w].into())
                }
            }
            Ty::Buf(_) | Ty::Class(_) | Ty::Enum(_) | Ty::Record(_) | Ty::List(_) => {
                unreachable!("not a payload plan holds")
            }
        }
    });
    vm.create_variant(id, variant.tag, payload)
        .map(Value::Object)
}

// ---------------------------------------------------------------------------
// Helpers called by compiled code. Each returns 0, or 1 after leaving a reason
// in the context. A panic in one aborts the process (`extern "C"`).

/// The live VM, the layouts and the word buffer behind a context pointer.
///
/// SAFETY of every caller below: compiled code passes the context of the
/// running [`NativeCode::call`], whose VM borrow is parked until it returns.
unsafe fn parts<'a>(cx: *mut JitContext) -> (&'a mut Vm, &'a Layouts, &'a mut JitContext) {
    unsafe {
        let cx = &mut *cx;
        (&mut *cx.vm, &*cx.layouts, cx)
    }
}
fn raise(cx: &mut JitContext, reason: Reason) -> u64 {
    cx.raised = Some((reason, None));
    1
}

/// Slots of an instance, looked up again after the interpreter ran.
pub(crate) unsafe extern "C" fn hidl_rt_slots(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    class: u32,
) -> u64 {
    let (vm, layouts, _) = unsafe { parts(cx) };
    if key == 0 {
        return ABSENT.as_ptr() as u64;
    }
    layouts.slots(vm, Handle::from_bits(key, branch), class)
}

/// Address (returned) and length (first word) of a buffer, looked up again.
/// One that was moved away reads as empty; its next access reports why.
pub(crate) unsafe extern "C" fn hidl_rt_buffer(cx: *mut JitContext, key: u64, branch: u32) -> u64 {
    let (vm, _, cx) = unsafe { parts(cx) };
    match vm.heap_mut().buffer_raw_mut(Handle::from_bits(key, branch)) {
        Ok((_, ptr, len)) => {
            cx.words[0] = len as u64;
            ptr as u64
        }
        Err(_) => {
            cx.words[0] = 0;
            0
        }
    }
}

/// Describe a failed buffer access: out of bounds, or no longer owned.
pub(crate) unsafe extern "C" fn hidl_rt_buffer_fault(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    index: i64,
) -> u64 {
    let (vm, _, cx) = unsafe { parts(cx) };
    let reason = match vm.heap().buffer(Handle::from_bits(key, branch)) {
        Ok(data) => Reason::Bounds {
            index,
            length: data.len(),
        },
        Err(e) => e.into(),
    };
    raise(cx, reason)
}

/// `Buffer<T>(len)`: leaves handle, address and length in the words.
pub(crate) unsafe extern "C" fn hidl_rt_buffer_new(
    cx: *mut JitContext,
    elem: u32,
    len: i64,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let elem = [
        BufferElem::U8,
        BufferElem::Int,
        BufferElem::F32,
        BufferElem::F64,
    ][elem as usize & 3];
    match vm.create_buffer(elem, len) {
        Ok(v) => {
            layouts.write(vm, &v, Ty::Buf(elem), &mut cx.words, &mut 0);
            0
        }
        Err(reason) => raise(cx, reason),
    }
}

fn list(key: u64, branch: u64) -> Value {
    Value::List(Handle::from_bits(key, branch as u32))
}
/// Leave the words of a value that has to be a `ty`.
fn give(vm: &mut Vm, layouts: &Layouts, cx: &mut JitContext, v: &Value, ty: Ty) -> u64 {
    if layouts.write(vm, v, ty, &mut cx.words, &mut 0) {
        return 0;
    }
    let reason = vm.check_type(v, ty.mir()).err();
    raise(cx, reason.unwrap_or(Reason::Invalid))
}

/// Address (returned) and length (first word) of a list, looked up again.
pub(crate) unsafe extern "C" fn hidl_rt_list(cx: *mut JitContext, key: u64, branch: u32) -> u64 {
    let (vm, _, cx) = unsafe { parts(cx) };
    match vm.heap_mut().list_slice_mut(Handle::from_bits(key, branch)) {
        Ok(items) => {
            cx.words[0] = items.len() as u64;
            items.as_mut_ptr() as u64
        }
        Err(_) => {
            cx.words[0] = 0;
            0
        }
    }
}

/// Leave the words of the list element at `item`, or the reason it is none of
/// the type the list was declared with.
///
/// SAFETY: `item` is inside the elements of a live list, which compiled code
/// just checked against the length it read with the address.
pub(crate) unsafe extern "C" fn hidl_rt_list_get(
    cx: *mut JitContext,
    item: *const Value,
    ty: u64,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let v = unsafe { (*item).clone() };
    match unpack_ty(ty) {
        Some(ty) => give(vm, layouts, cx, &v, ty),
        None => raise(cx, Reason::Invalid),
    }
}

/// The usual case of [`hidl_rt_list_get`] for a class: leave the handle of the
/// instance at `item` and return the address of its slots, or 0 for anything
/// but an instance with exactly the declared members.
///
/// SAFETY: as for [`hidl_rt_list_get`].
pub(crate) unsafe extern "C" fn hidl_rt_list_slots(
    cx: *mut JitContext,
    item: *const Value,
    class: u32,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let &Value::Object(h) = (unsafe { &*item }) else {
        return 0;
    };
    let count = layouts.classes[class as usize].slots;
    match vm.heap_mut().tagged_slots(h, CLASS_TAG | class, count) {
        Some(slots) => {
            let (key, branch) = h.to_bits();
            cx.words[0] = key;
            cx.words[1] = u64::from(branch);
            slots.as_mut_ptr() as u64
        }
        None => 0,
    }
}

/// Store the words of a `ty` at an index inside the list.
pub(crate) unsafe extern "C" fn hidl_rt_list_set(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    index: u64,
    ty: u64,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let words = cx.words;
    let stored = unpack_ty(ty)
        .ok_or(Reason::Invalid)
        .and_then(|ty| layouts.read(vm, ty, &words, &mut 0))
        .and_then(|v| {
            let h = Handle::from_bits(key, branch);
            Ok(vm.heap_mut().list_set(h, index as usize, v)?)
        });
    match stored {
        Ok(()) => 0,
        Err(reason) => raise(cx, reason),
    }
}

/// Append the words of a `ty`.
pub(crate) unsafe extern "C" fn hidl_rt_list_push(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    ty: u64,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let words = cx.words;
    cx.epoch += 1;
    let stored = unpack_ty(ty)
        .ok_or(Reason::Invalid)
        .and_then(|ty| layouts.read(vm, ty, &words, &mut 0))
        .and_then(|v| Ok(vm.heap_mut().push(Handle::from_bits(key, branch), v)?));
    match stored {
        Ok(()) => 0,
        Err(reason) => raise(cx, reason),
    }
}

/// Take the last element off and leave its words.
pub(crate) unsafe extern "C" fn hidl_rt_list_pop(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    ty: u64,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let Some(ty) = unpack_ty(ty) else {
        return raise(cx, Reason::Invalid);
    };
    cx.epoch += 1;
    match vm.pop_list(&list(key, branch.into()), ty.mir()) {
        Ok(v) => give(vm, layouts, cx, &v, ty),
        Err(reason) => raise(cx, reason),
    }
}

/// A list of type `ty` with the `count` elements in the word buffer.
pub(crate) unsafe extern "C" fn hidl_rt_list_new(cx: *mut JitContext, ty: u64, count: u32) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let Some(ty @ Ty::List(el)) = unpack_ty(ty) else {
        return raise(cx, Reason::Invalid);
    };
    let Some(item) = layouts.element(el) else {
        return raise(cx, Reason::Invalid);
    };
    let words = cx.words;
    let mut at = 0;
    let items = (0..count).map(|_| layouts.read(vm, item, &words, &mut at));
    let made = items
        .collect::<Result<Vec<_>, _>>()
        .and_then(|items| vm.create_list(el, items));
    match made {
        Ok(v) => give(vm, layouts, cx, &v, ty),
        Err(reason) => raise(cx, reason),
    }
}

/// A copy of a list of type `ty`.
pub(crate) unsafe extern "C" fn hidl_rt_list_copy(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    ty: u64,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let Some(ty @ Ty::List(el)) = unpack_ty(ty) else {
        return raise(cx, Reason::Invalid);
    };
    match vm.copy_list(&list(key, branch.into()), el) {
        Ok(v) => give(vm, layouts, cx, &v, ty),
        Err(reason) => raise(cx, reason),
    }
}

/// Read a field of a record by name and leave its words.
pub(crate) unsafe extern "C" fn hidl_rt_load_field(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    shape: u32,
    field: u32,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let (name, ty) = &layouts.records[shape as usize].fields[field as usize];
    let found = match vm.heap().object(Handle::from_bits(key, branch)) {
        Ok(fields) => fields.get(name).cloned(),
        Err(e) => return raise(cx, e.into()),
    };
    match (found, ty) {
        (Some(v), Some(ty)) => give(vm, layouts, cx, &v, *ty),
        (Some(_), None) => raise(cx, Reason::Invalid),
        (None, _) => raise(cx, Reason::Member(name.clone())),
    }
}

/// Make the record that recipe `literal` describes from the word buffer.
pub(crate) unsafe extern "C" fn hidl_rt_record(cx: *mut JitContext, literal: u32) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let recipe = &layouts.literals[literal as usize];
    let words = cx.words;
    let mut at = 0;
    let mut fields = Vec::with_capacity(recipe.fields.len());
    for (name, ty) in &recipe.fields {
        let value = match *ty {
            None => Value::Null,
            Some((ty, nullable)) => {
                let null = nullable && words[at] != 0;
                at += usize::from(nullable);
                match layouts.read(vm, ty, &words, &mut at) {
                    Ok(_) if null => Value::Null,
                    Ok(v) => v,
                    Err(reason) => return raise(cx, reason),
                }
            }
        };
        fields.push((name.as_str(), value));
    }
    match vm.create_record(recipe.shape, fields.into_iter(), recipe.supplied) {
        Ok(v) => give(vm, layouts, cx, &v, Ty::Record(recipe.shape)),
        Err(reason) => raise(cx, reason),
    }
}

/// Load a slot by the interpreter's rules and leave its words.
pub(crate) unsafe extern "C" fn hidl_rt_load_slot(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    class: u32,
    slot: u32,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let ty = layouts.classes[class as usize].fields[slot as usize];
    match vm.read_slot(&object(key, branch), class, slot as u16) {
        Ok(v) => match ty {
            Some(ty) if layouts.write(vm, &v, ty, &mut cx.words, &mut 0) => 0,
            _ => raise(cx, Reason::Invalid),
        },
        Err(reason) => raise(cx, reason),
    }
}

/// Store the words of the slot's type by the interpreter's rules.
pub(crate) unsafe extern "C" fn hidl_rt_store_slot(
    cx: *mut JitContext,
    key: u64,
    branch: u32,
    class: u32,
    slot: u32,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let target = object(key, branch);
    let Some(ty) = layouts.classes[class as usize].fields[slot as usize] else {
        return raise(cx, Reason::Invalid);
    };
    // Cases are immutable and compare by content, so storing the payload-less
    // case a slot already holds changes nothing a script can see.
    if let (Ty::Enum(id), &Value::Object(h)) = (ty, &target)
        && let Some(plan) = layouts.enums[id as usize].as_ref()
        && plan
            .variants
            .iter()
            .any(|v| u64::from(v.tag) == cx.words[0] && v.payload.is_empty())
        && let Ok(fields) = vm.heap().object(h)
        && let Some((_, Value::Object(old))) = fields.slots().get(slot as usize)
        && fields.variant_tag() == Some(CLASS_TAG | class)
        && vm.heap().variant_tag(*old).map(u64::from) == Some(cx.words[0])
    {
        return 0;
    }
    let words = cx.words;
    let stored = layouts
        .read(vm, ty, &words, &mut 0)
        .and_then(|v| vm.write_slot(&target, class, slot as u16, v));
    match stored {
        Ok(()) => 0,
        Err(reason) => raise(cx, reason),
    }
}

pub(crate) unsafe extern "C" fn hidl_rt_load_global(cx: *mut JitContext, global: u32) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let slot = vm.program().global_slot(Global(global));
    let Some(v) = vm.global_slots()[slot].clone() else {
        return raise(cx, Reason::Uninitialized);
    };
    if let Err(e) = vm.heap().validate(&v) {
        return raise(cx, e.into());
    }
    match layouts.globals[global as usize] {
        Some(ty) if layouts.write(vm, &v, ty, &mut cx.words, &mut 0) => 0,
        _ => raise(cx, Reason::Invalid),
    }
}

pub(crate) unsafe extern "C" fn hidl_rt_store_global(cx: *mut JitContext, global: u32) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let Some(ty) = layouts.globals[global as usize] else {
        return raise(cx, Reason::Invalid);
    };
    let words = cx.words;
    let stored = layouts
        .read(vm, ty, &words, &mut 0)
        .and_then(|v| vm.write_global(Global(global), v));
    match stored {
        Ok(()) => 0,
        Err(reason) => raise(cx, reason),
    }
}

/// Call an interpreted function, or a method looked up by name. The word
/// buffer holds the arguments (`null` flags included) and gets the result;
/// `call` names the recipe planned for the call site.
pub(crate) unsafe extern "C" fn hidl_rt_call(
    cx: *mut JitContext,
    call: u32,
    key: u64,
    branch: u32,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let recipe = &layouts.calls[call as usize];
    let words = cx.words;
    let mut at = 0;
    let mut args = Vec::with_capacity(recipe.args.len());
    for arg in &recipe.args {
        let Some((ty, nullable)) = *arg else {
            args.push(Value::Null);
            continue;
        };
        let null = nullable && words[at] != 0;
        at += usize::from(nullable);
        match layouts.read(vm, ty, &words, &mut at) {
            Ok(_) if null => args.push(Value::Null),
            Ok(v) => args.push(v),
            Err(reason) => return raise(cx, reason),
        }
    }
    let mut bound = None;
    let (id, closure) = match &recipe.method {
        None => (recipe.target, None),
        Some(name) => {
            let Value::Object(h) = object(key, branch) else {
                return raise(cx, Reason::Member(name.clone()));
            };
            let found = match vm.heap().object(h) {
                Ok(fields) => fields.get(name).cloned(),
                Err(e) => return raise(cx, e.into()),
            };
            let Some(Value::Closure(c)) = found else {
                let reason = match found {
                    Some(_) => Reason::Invalid,
                    None => Reason::Member(name.clone()),
                };
                return raise(cx, reason);
            };
            let target = vm.heap().closure(c).map(|data| data.function);
            match target.map(|f| (f, vm.program().dispatch(f))) {
                Ok((_, Some(id))) => (id, Some(c)),
                // A host method bound to its receiver, not a script function.
                Ok((f, None)) if f == hidl_runtime::ClosureData::BOUND_HOST => {
                    bound = Some(c);
                    (recipe.target, None)
                }
                Ok((_, None)) => return raise(cx, Reason::FunctionRemoved),
                Err(e) => return raise(cx, e.into()),
            }
        }
    };
    cx.epoch += 1;
    let outcome = match bound {
        Some(c) => match vm.call_bound(c, &args) {
            Ok(v) => Ok(v),
            Err(reason) => return raise(cx, reason),
        },
        None => vm.call_nested(id, &args, closure),
    };
    match outcome {
        Ok(v) => {
            let Some((ty, nullable)) = recipe.result else {
                return 0;
            };
            let mut at = 0;
            if nullable {
                cx.words[0] = u64::from(v == Value::Null);
                at = 1;
                if v == Value::Null {
                    return 0;
                }
            }
            if layouts.write(vm, &v, ty, &mut cx.words, &mut at) {
                0
            } else {
                raise(cx, Reason::Invalid)
            }
        }
        Err((reason, site)) => {
            cx.raised = Some((reason, Some(site)));
            1
        }
    }
}

macro_rules! unary {
    ($($name:ident $wide:ident $narrow_name:ident $narrow:ident;)*) => {
        $(
            pub extern "C" fn $name(x: f64) -> f64 {
                hidl_runtime::canonical_f64(libm::$wide(x))
            }
            pub extern "C" fn $narrow_name(x: f32) -> f32 {
                hidl_runtime::canonical_f32(libm::$narrow(x))
            }
        )*
    };
}
macro_rules! binary {
    ($($name:ident $wide:ident $narrow_name:ident $narrow:ident;)*) => {
        $(
            pub extern "C" fn $name(x: f64, y: f64) -> f64 {
                hidl_runtime::canonical_f64(libm::$wide(x, y))
            }
            pub extern "C" fn $narrow_name(x: f32, y: f32) -> f32 {
                hidl_runtime::canonical_f32(libm::$narrow(x, y))
            }
        )*
    };
}
// The same pinned software implementations `core.math` uses.
unary! {
    hidl_rt_sin sin hidl_rt_sinf sinf;
    hidl_rt_cos cos hidl_rt_cosf cosf;
    hidl_rt_tan tan hidl_rt_tanf tanf;
    hidl_rt_asin asin hidl_rt_asinf asinf;
    hidl_rt_acos acos hidl_rt_acosf acosf;
    hidl_rt_atan atan hidl_rt_atanf atanf;
    hidl_rt_exp exp hidl_rt_expf expf;
    hidl_rt_exp2 exp2 hidl_rt_exp2f exp2f;
    hidl_rt_log log hidl_rt_logf logf;
    hidl_rt_log2 log2 hidl_rt_log2f log2f;
    hidl_rt_log10 log10 hidl_rt_log10f log10f;
    hidl_rt_cbrt cbrt hidl_rt_cbrtf cbrtf;
    hidl_rt_round round hidl_rt_roundf roundf;
}
binary! {
    hidl_rt_atan2 atan2 hidl_rt_atan2f atan2f;
    hidl_rt_pow pow hidl_rt_powf powf;
    hidl_rt_hypot hypot hidl_rt_hypotf hypotf;
}
/// IEEE remainder with the canonical NaN, which has no machine instruction.
pub extern "C" fn hidl_rt_rem(a: f64, b: f64) -> f64 {
    hidl_runtime::canonical_f64(a % b)
}
pub extern "C" fn hidl_rt_remf(a: f32, b: f32) -> f32 {
    hidl_runtime::canonical_f32(a % b)
}
/// Exact order of an integer and a float: −1, 0, 1, or 2 when unordered.
/// Rounding the integer first would call `i64::MAX` and `2^63` equal.
pub extern "C" fn hidl_rt_cmp_int(i: i64, f: f64) -> i32 {
    if f.is_nan() {
        return 2;
    }
    if f >= 9223372036854775808.0 {
        return -1;
    }
    if f < -9223372036854775808.0 {
        return 1;
    }
    let integral = f as i64;
    match i.cmp(&integral) {
        std::cmp::Ordering::Equal => (integral as f64)
            .partial_cmp(&f)
            .map_or(2, |order| order as i32),
        order => order as i32,
    }
}

/// Every symbol compiled code may import, for both loaders.
pub fn runtime_symbol_table() -> Vec<(&'static str, *const u8)> {
    macro_rules! table {
        ($($name:ident)*) => { vec![$((stringify!($name), $name as *const u8)),*] };
    }
    table! {
        hidl_rt_slots hidl_rt_buffer hidl_rt_buffer_fault hidl_rt_buffer_new
        hidl_rt_load_slot hidl_rt_store_slot hidl_rt_load_global hidl_rt_store_global
        hidl_rt_list hidl_rt_list_get hidl_rt_list_slots hidl_rt_list_set hidl_rt_list_push hidl_rt_list_pop
        hidl_rt_list_new hidl_rt_list_copy hidl_rt_load_field hidl_rt_record
        hidl_rt_call hidl_rt_rem hidl_rt_remf hidl_rt_cmp_int
        hidl_rt_sin hidl_rt_sinf hidl_rt_cos hidl_rt_cosf hidl_rt_tan hidl_rt_tanf
        hidl_rt_asin hidl_rt_asinf hidl_rt_acos hidl_rt_acosf hidl_rt_atan hidl_rt_atanf
        hidl_rt_exp hidl_rt_expf hidl_rt_exp2 hidl_rt_exp2f hidl_rt_log hidl_rt_logf
        hidl_rt_log2 hidl_rt_log2f hidl_rt_log10 hidl_rt_log10f hidl_rt_cbrt hidl_rt_cbrtf
        hidl_rt_round hidl_rt_roundf hidl_rt_atan2 hidl_rt_atan2f hidl_rt_pow hidl_rt_powf
        hidl_rt_hypot hidl_rt_hypotf
    }
}

/// What the VM would report for a fault compiled code raised.
pub fn fault(program: &Program, reason: Reason, site: Site) -> Fault {
    let source = program.mir().files.values().nth(site.file);
    Fault {
        reason,
        site,
        line: source.map_or(0, |f| {
            1 + f.text[..site.span.start.min(f.text.len())]
                .matches('\n')
                .count()
        }),
        trace: Vec::new(),
    }
}

/// Compiled code of a program, ready for [`Vm::install_native`].
pub struct Tier {
    program: Arc<Program>,
    code: Arc<NativeCode>,
}
impl Tier {
    pub fn new(program: Arc<Program>, code: Arc<NativeCode>) -> Self {
        Self { program, code }
    }
}
impl NativeTier for Tier {
    fn program(&self) -> &Program {
        &self.program
    }
    fn runs(&self, id: FnId) -> bool {
        self.code.compiled(id)
    }
    fn call(
        &self,
        vm: &mut Vm,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
    ) -> NativeOutcome {
        self.code.call(vm, id, args, closure)
    }
}
