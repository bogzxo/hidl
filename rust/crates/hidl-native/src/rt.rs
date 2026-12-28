//! Run-time support for compiled code: how HIDL values travel in registers,
//! the per-call context, and the helpers compiled code calls for anything it
//! does not do inline. The JIT and the `.hni` image loader share all of it.
//!
//! Compiled code reads and writes slots of live class instances, packed
//! buffers and globals in place. Three rules keep that sound:
//!
//! - Nothing is collected while compiled code runs. When memory fills up it
//!   hands over at the end of a loop, and the interpreter tidies.
//! - Addresses come from the mutable accessors of the heap, so the page behind
//!   them is not shared with a snapshot, and heap pages never move.
//! - Interpreted code may grow an instance or move a buffer away, and `push`
//!   and `pop` move or shorten a list. Every entry into the interpreter and
//!   each of those two bumps [`JitContext::epoch`], and compiled code looks its
//!   addresses up again when the count changed.
//!
//! The host can write any value into a list a script typed, so compiled code
//! compares the tag of every element it touches and never trusts the type.

mod ahead;
pub use ahead::fetch;
mod hooks;

use crate::getters::{Getter, getter};
use crate::making::Part;
use crate::plan::{
    Act, Check, Dynamic, EnumPlan, Exit, Kept, Layouts, Operand, Read, Recipe, RecordRecipe, Route,
    Ty,
};
use hidl_compiler::mir::{
    BufferElem, Element, FnId, Global, Inst, SpatialOp, TrapKind, Type as MirType,
};
use hidl_compiler::{
    Program, Site, bytecode::Reg, gameplay::schema::may_be_read_only,
};
use hidl_runtime::{
    Cell, Closure, Handle, Known, MAP_TAG, OWN_TAG, Object, RECORD_TAG, SharedCase, Text, Value, Vm,
    vm::{
        Broken, CLASS_TAG, Fault, NativeOutcome, NativeTier, Reason, routes::Hint,
        hooks::HookCalls, spatial::reference,
    },
};
use smallvec::SmallVec;
use std::any::Any;
use std::collections::BTreeMap;
use std::mem::{offset_of, size_of};
use std::rc::Rc;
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
    /// The byte of the VM's [`StopFlag`](hidl_runtime::StopFlag), polled on every back edge.
    cancel: *const u8,
    /// First element of the VM's global table.
    globals: *mut u8,
    /// Slots of an instance that has none compiled code may touch.
    absent: *const u8,
    /// Another number whenever this call entered the interpreter or resized a
    /// list, see [`Vm::next_epoch`].
    epoch: u64,
    /// The heap's table of [`Known`] slots and the mask of its byte offsets.
    known: *const Known,
    known_mask: u64,
    /// The heap's [`era`](hidl_runtime::Heap::era), or a number that fits no
    /// [`Hint`] when that says nothing.
    era: u64,
    /// By number, see [`Layouts::hints`].
    hints: *const Hint,
    /// The number of the last write to a field of any object.
    writes: *mut u64,
    /// The cases without payload by tag, see [`Vm::shared_cases`].
    cases: *const SharedCase,
    /// Instructions run so far, counted like the VM does, and how many may.
    /// Release has no limit and counts little.
    steps: u64,
    step_limit: u64,
    /// Frames below the function an outgoing call leads to.
    depth: u64,
    /// By function, whether compiled code may call it directly. What a debugger
    /// looks at is interpreted.
    ready: *const u8,
    /// Not zero when a debugger wants the machine to pause.
    attention: *const u8,
    /// Where an [`Exit`] writes its values.
    exit: *mut u64,
    /// The table of [`Bound`] methods.
    bound: *mut Bound,
    /// How often each block was entered, for code that counts that.
    counts: *mut u64,
    /// The instruction that enters the interpreter, for the same code: the
    /// function in the upper half and the number of the instruction.
    at: u64,
    /// Words passed to and returned from helpers.
    words: [u64; WORDS],
    // Not read by compiled code.
    vm: *mut Vm,
    code: *const NativeCode,
    raised: Option<(Reason, Option<Site>)>,
    /// The fault of an instruction that may not run again.
    failed: Option<Reason>,
    /// The value a route stopped with behind its act.
    passed: Option<Value>,
}
impl JitContext {
    /// Give the VM the step count before it runs something.
    fn lend(&mut self, vm: &mut Vm) {
        vm.set_steps(self.steps);
    }
    /// Catch up after the VM ran something.
    fn resume(&mut self, vm: &mut Vm, layouts: &Layouts) {
        self.steps = vm.steps();
        self.exit = vm.exit_words(layouts.exit_words).as_mut_ptr();
        self.find_known();
    }
    /// The instruction named last pays for what the VM allocates next.
    fn charge(&self, vm: &mut Vm) {
        vm.charge(FnId((self.at >> 32) as u32), Inst(self.at as u32));
    }
    /// Note where the table of known slots and that of the shared cases are.
    /// Both may be other ones whenever anything but compiled code and its
    /// helpers ran.
    fn find_known(&mut self) {
        // SAFETY: `vm` is the machine this call runs on, which nothing else
        // uses while compiled code or one of its helpers has control.
        let vm = unsafe { &mut *self.vm };
        self.cases = vm.shared_cases();
        let (known, mask) = vm.heap_mut().known_slots();
        self.known = known;
        self.known_mask = (mask * size_of::<Known>()) as u64;
        self.era = match vm.heap().era() {
            0 => u64::MAX,
            era => u64::from(era),
        };
    }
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
    pub const KNOWN: i32 = offset_of!(JitContext, known) as i32;
    pub const KNOWN_MASK: i32 = offset_of!(JitContext, known_mask) as i32;
    pub const ERA: i32 = offset_of!(JitContext, era) as i32;
    pub const HINTS: i32 = offset_of!(JitContext, hints) as i32;
    pub const WRITES: i32 = offset_of!(JitContext, writes) as i32;
    pub const CASES: i32 = offset_of!(JitContext, cases) as i32;
    pub const STEPS: i32 = offset_of!(JitContext, steps) as i32;
    pub const STEP_LIMIT: i32 = offset_of!(JitContext, step_limit) as i32;
    pub const DEPTH: i32 = offset_of!(JitContext, depth) as i32;
    pub const READY: i32 = offset_of!(JitContext, ready) as i32;
    pub const ATTENTION: i32 = offset_of!(JitContext, attention) as i32;
    pub const BOUND: i32 = offset_of!(JitContext, bound) as i32;
    pub const COUNTS: i32 = offset_of!(JitContext, counts) as i32;
    pub const AT: i32 = offset_of!(JitContext, at) as i32;
    pub const EXIT: i32 = offset_of!(JitContext, exit) as i32;
    pub const WORDS: i32 = offset_of!(JitContext, words) as i32;
}

/// Bytes between two slots of an instance.
pub(crate) const SLOT: usize = size_of::<(Text, Value)>();
/// Where the name sits in a slot.
pub(crate) const SLOT_NAME: usize = offset_of!((Text, Value), 0);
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
/// What such a slot has in place of the tag of a value.
pub(crate) const ABSENT_TAG: u8 = u8::MAX;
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
        Ty::Angle => (tag_of(&Value::Degrees(0.0)), 8),
        Ty::Vec(2) => (tag_of(&Value::Vec2([0.0; 2])), 4),
        Ty::Vec(3) => (tag_of(&Value::Vec3([0.0; 3])), 4),
        _ => return None,
    })
}

/// Where a handle sits in a [`Value`]: slot and generation, then the branch.
pub(crate) const HANDLE: usize = 4;
/// The tag byte of an instance.
pub(crate) fn object_tag() -> u8 {
    tag_of(&Value::Object(Handle::from_bits(0, 0)))
}

/// The tag byte of a map.
pub(crate) fn map_byte() -> u8 {
    tag_of(&Value::Map(Handle::from_bits(0, 0)))
}
/// How the table of [`Known`] ones calls a map with entries of a type that
/// compiled code reads in place.
pub(crate) fn map_tag(ty: Ty) -> Option<u32> {
    inline_layout(ty).map(|(tag, _)| MAP_TAG | u32::from(tag))
}

/// The tag byte of null.
pub(crate) fn null_tag() -> u8 {
    tag_of(&Value::Null)
}
/// How far the address a [`Hint`] has of a name is behind what a slot has in
/// place of that name.
pub(crate) fn name_offset() -> i64 {
    const { assert!(size_of::<Text>() == size_of::<u64>()) };
    let name = Text::from("");
    // SAFETY: a `Text` is one reference counted pointer, as large as a `u64`,
    // and has no byte that is not set. It is only looked at.
    let held = unsafe { std::mem::transmute_copy::<Text, u64>(&name) };
    name.address() as i64 - held as i64
}

/// Version of the native ABI between compiled code and the runtime helpers it
/// calls. Change it when a helper changes its meaning without changing a layout.
/// Version 2 passes `quat` and `mat4` in vector registers and knows them in
/// lists, tables and helpers. Version 3 adds values without a type, version 4
/// the table of known slots, version 5 the exits, version 6 the routes, version 7
/// the constructors, version 8 the math functions of the prelude,
/// version 9 the debugger, version 10 the counts, version 13 the shared cases,
/// version 14 the angles, version 15 fields found by their name,
/// version 16 the faults with a sentence of their own.
pub const ABI_VERSION: u32 = 16;

/// In place of the register of a value without a type: null.
pub(crate) const NO_REGISTER: i64 = -1;

/// Everything compiled code assumes about this build of the runtime. An image
/// built against another layout must not run.
pub fn abi_fingerprint() -> u64 {
    fingerprint(ABI_VERSION)
}
/// What [`abi_fingerprint`] is for a build of this layout with another version.
pub fn fingerprint(version: u32) -> u64 {
    let mut parts = vec![
        size_of::<Value>(),
        size_of::<JitContext>(),
        SLOT,
        SLOT_VALUE,
        GLOBAL,
        WORDS,
        CLASS_TAG as usize,
        size_of::<Known>(),
        offset_of!(Known, kind),
        offset_of!(Known, slots),
        offset_of!(Known, room),
        OWN_TAG as usize,
        size_of::<Hint>(),
        offset_of!(Hint, word),
        offset_of!(Hint, proof),
        SLOT_NAME,
        name_offset() as usize,
        HANDLE,
        usize::from(object_tag()),
        usize::from(null_tag()),
        usize::from(map_byte()),
    ];
    for ty in [Ty::Bool, Ty::Int, Ty::F32, Ty::F64, Ty::Angle, Ty::Vec(2), Ty::Vec(3)] {
        let (tag, offset) = inline_layout(ty).expect("inline type");
        parts.extend([usize::from(tag), offset as usize]);
    }
    // Compiled code names an operation by its number.
    for op in SpatialOp::ALL {
        parts.extend(op.name().bytes().map(usize::from));
    }
    parts.push(version as usize);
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
    /// A trap with a sentence of its own.
    Said(String),
    /// A helper left the reason in the context.
    Raised,
}

/// A place where compiled code can fault.
#[derive(Clone, Debug, PartialEq)]
pub struct FaultSite {
    pub site: Site,
    pub why: Why,
}

const TYPES: [MirType; 12] = [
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
    MirType::Quat,
    MirType::Mat4,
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
        Element::Quat => (10, 0),
        Element::Mat4 => (11, 0),
        Element::U8 | Element::Text | Element::Motion | Element::Measure(_) | Element::Any => {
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
        10 => Element::Quat,
        11 => Element::Mat4,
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
            Why::Said(sentence) => {
                out.push(12);
                put_text(out, sentence);
            }
            Why::Explicit(kind) => out.push(match kind {
                TrapKind::ZeroDivisor => 7,
                TrapKind::TypeCheck => 8,
                TrapKind::Index => 9,
                TrapKind::Member => 10,
                TrapKind::Said(_) => unreachable!("it is a `Why::Said`"),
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
            12 => Why::Said(take_text(input)?),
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
    /// Steps the function may run without looking at the budget, if it does
    /// not look at all.
    pub steps: u32,
    /// Whether it needs a host with the math functions of the prelude.
    pub math: bool,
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
    /// Indexed by the number passed to [`hidl_rt_make`].
    pub makings: Vec<crate::making::Recipe>,
    /// Indexed by the number passed to [`hidl_rt_dynamic`].
    pub dynamics: Vec<Dynamic>,
    /// Indexed by the number passed to [`hidl_rt_route`].
    pub routes: Vec<Route>,
    /// Indexed by the number passed to [`hidl_rt_exit`].
    pub exits: Vec<Exit>,
    pub exit_words: usize,
    pub uses_core: bool,
    /// Whether the code counts the blocks it enters. An image never does.
    pub counts: bool,
    /// See [`NativeTier::makes`].
    pub makes: Vec<(FnId, u32)>,
    /// See [`NativeTier::joins`].
    pub joins: Vec<JoinEntry>,
}

/// A way into the middle of a function.
#[derive(Clone, Debug, PartialEq)]
pub struct JoinEntry {
    pub function: FnId,
    /// The instruction it starts with.
    pub pc: u32,
    /// Its number among the signatures.
    pub id: FnId,
    /// The registers its parameters are in.
    pub takes: Vec<Reg>,
    /// How many of the last ones hold a cell with the parameter in it.
    pub cells: usize,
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
        Ty::Quat => (10, 0),
        Ty::Mat4 => (11, 0),
        Ty::Any => (12, 0),
        Ty::Angle => (13, 0),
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
        10 => Ty::Quat,
        11 => Ty::Mat4,
        12 => Ty::Any,
        13 => Ty::Angle,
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

fn put_operand(out: &mut Vec<u8>, operand: &Operand) {
    match operand {
        Operand::Value(ty, nullable) => {
            out.push(0);
            put_ty(out, Some((*ty, *nullable)));
        }
        Operand::Null => out.push(1),
        Operand::Text(text) => {
            out.push(2);
            put_text(out, text);
        }
        Operand::Func(id) => {
            out.push(3);
            put_u32(out, id.0 as usize);
        }
        Operand::Core(path) => {
            out.push(4);
            put_text(out, path);
        }
    }
}
fn take_operand(input: &mut &[u8], code: u8) -> Option<Operand> {
    Some(match code {
        0 => {
            let (ty, nullable) = take_ty(input)??;
            Operand::Value(ty, nullable)
        }
        1 => Operand::Null,
        2 => Operand::Text(take_text(input)?),
        3 => Operand::Func(FnId(take_u32(input)? as u32)),
        4 => Operand::Core(take_text(input)?),
        _ => return None,
    })
}

fn put_operands(out: &mut Vec<u8>, operands: &[Operand]) {
    put_u32(out, operands.len());
    operands
        .iter()
        .for_each(|operand| put_operand(out, operand));
}
fn take_operands(input: &mut &[u8]) -> Option<Vec<Operand>> {
    let n = take_count(input)?;
    (0..n)
        .map(|_| {
            let code = take(input, 1)?[0];
            take_operand(input, code)
        })
        .collect()
}
fn put_part(out: &mut Vec<u8>, part: &Part<Operand>) {
    match part {
        Part::Cell(None) => out.push(0),
        Part::Cell(Some(v)) => {
            out.push(1);
            put_operand(out, v);
        }
        Part::Field(slot, v) => {
            out.push(2);
            put_u32(out, usize::from(*slot));
            put_operand(out, v);
        }
        Part::Method(name, id, cells) => {
            out.push(3);
            put_text(out, name);
            put_u32(out, id.0 as usize);
            put_u32(out, cells.len());
            cells.iter().for_each(|&cell| put_u32(out, cell as usize));
        }
    }
}
fn take_part(input: &mut &[u8]) -> Option<Part<Operand>> {
    let operand = |input: &mut &[u8]| {
        let code = take(input, 1)?[0];
        take_operand(input, code)
    };
    Some(match take(input, 1)?[0] {
        0 => Part::Cell(None),
        1 => Part::Cell(Some(operand(input)?)),
        2 => Part::Field(take_u32(input)? as u16, operand(input)?),
        3 => {
            let name = take_text(input)?;
            let id = FnId(take_u32(input)? as u32);
            let n = take_count(input)?;
            let cells = (0..n).map(|_| Some(take_u32(input)? as u32));
            Part::Method(name, id, cells.collect::<Option<_>>()?)
        }
        _ => return None,
    })
}
fn put_route(out: &mut Vec<u8>, route: &Route) {
    put_u32(out, route.function.0 as usize);
    put_operands(out, route.start.as_slice());
    put_u32(out, route.reads.len());
    for read in &route.reads {
        put_u32(out, read.inst as usize);
        put_text(out, &read.name);
        // No number is no class.
        let (class, slot) = read.slot.map_or((0, 0), |(class, slot)| (class + 1, slot));
        put_u32(out, class as usize);
        put_u32(out, usize::from(slot));
    }
    match &route.act {
        None => out.push(0),
        Some((inst, act)) => {
            out.push(match act {
                Act::Put { .. } => 1,
                Act::Index { .. } => 2,
                Act::Call { .. } => 3,
                Act::Host { .. } => 4,
            });
            put_u32(out, *inst as usize);
            match act {
                Act::Put { name, value, .. } => {
                    put_text(out, name);
                    put_operand(out, value);
                }
                Act::Index { key, .. } => put_operand(out, key),
                Act::Call { args, .. } => put_operands(out, args),
                Act::Host { host, args } => {
                    put_u32(out, *host as usize);
                    put_operands(out, args);
                }
            }
        }
    }
    match route.check {
        None => out.push(0),
        Some((inst, check)) => {
            out.push(match check {
                Check::Guard(_) => 1,
                Check::Cast(_) => 2,
                Check::Null => 3,
            });
            put_u32(out, inst as usize);
            match check {
                Check::Guard(ty) => put_ty(out, ty.map(|ty| (ty, false))),
                Check::Cast(ty) => put_ty(out, Some((ty, false))),
                Check::Null => {}
            }
        }
    }
    put_ty(out, route.result);
}
/// The hints of all routes follow each other, `hints` were there before.
fn take_route(input: &mut &[u8], hints: &mut u32) -> Option<Route> {
    let function = FnId(take_u32(input)? as u32);
    let start = take_operands(input)?.pop();
    let n = take_count(input)?;
    let reads = (0..n).map(|_| {
        let inst = take_u32(input)? as u32;
        let name = take_text(input)?;
        let class = (take_u32(input)? as u32).checked_sub(1);
        let slot = take_u32(input)? as u16;
        Some(Read {
            inst,
            name,
            slot: class.map(|class| (class, slot)),
        })
    });
    let reads = reads.collect::<Option<_>>()?;
    let act = match take(input, 1)?[0] {
        0 => None,
        kind => {
            let inst = take_u32(input)? as u32;
            let operand = |input: &mut &[u8]| {
                let code = take(input, 1)?[0];
                take_operand(input, code)
            };
            let act = match kind {
                1 => {
                    let name = take_text(input)?;
                    Act::Put {
                        value: operand(input)?,
                        shown: may_be_read_only(&name),
                        name,
                    }
                }
                2 => Act::Index {
                    key: operand(input)?,
                },
                3 => Act::Call {
                    args: take_operands(input)?,
                },
                4 => Act::Host {
                    host: take_u32(input)? as u32,
                    args: take_operands(input)?,
                },
                _ => return None,
            };
            Some((inst, act))
        }
    };
    let check = match take(input, 1)?[0] {
        0 => None,
        kind => {
            let inst = take_u32(input)? as u32;
            let check = match kind {
                1 => Check::Guard(take_ty(input)?.map(|(ty, _)| ty)),
                2 => Check::Cast(take_ty(input)??.0),
                3 => Check::Null,
                _ => return None,
            };
            Some((inst, check))
        }
    };
    let route = Route {
        function,
        start,
        reads,
        hints: *hints,
        act,
        check,
        result: take_ty(input)?,
    };
    *hints += route.hinted() as u32;
    Some(route)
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
            put_u32(out, s.steps as usize);
            out.push(u8::from(s.math));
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
            out.push(u8::from(call.is_awaited));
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
        put_u32(out, self.makings.len());
        for (class, parts) in &self.makings {
            put_u32(out, *class as usize);
            put_u32(out, parts.len());
            parts.iter().for_each(|part| put_part(out, part));
        }
        put_u32(out, self.dynamics.len());
        for dynamic in &self.dynamics {
            put_u32(out, dynamic.function.0 as usize);
            // No number is none, which only passes a value on.
            put_u32(out, dynamic.inst.map_or(0, |i| i as usize + 1));
            put_u32(out, dynamic.args.len());
            for arg in &dynamic.args {
                put_operand(out, arg);
            }
            put_ty(out, dynamic.result);
            out.push(u8::from(dynamic.moves));
        }
        put_u32(out, self.routes.len());
        self.routes.iter().for_each(|route| put_route(out, route));
        put_u32(out, self.joins.len());
        for join in &self.joins {
            put_u32(out, join.function.0 as usize);
            put_u32(out, join.pc as usize);
            put_u32(out, join.id.0 as usize);
            put_u32(out, join.cells);
            put_u32(out, join.takes.len());
            join.takes.iter().for_each(|&r| put_u32(out, r as usize));
        }
        put_u32(out, self.exit_words);
        put_u32(out, self.exits.len());
        for exit in &self.exits {
            put_u32(out, exit.function.0 as usize);
            put_u32(out, exit.pc as usize);
            put_u32(out, exit.values.len());
            for (register, kept, loose) in &exit.values {
                put_u32(out, *register as usize);
                out.push(u8::from(*loose));
                match kept {
                    Kept::Plain(operand) => put_operand(out, operand),
                    Kept::Cell(ty) => {
                        out.push(5);
                        put_ty(out, Some((*ty, false)));
                    }
                    Kept::Method(ty, nullable, name) => {
                        out.push(6);
                        put_ty(out, Some((*ty, *nullable)));
                        put_text(out, name);
                    }
                    Kept::Passed => out.push(8),
                    Kept::Literal(ty, bits) => {
                        out.push(7);
                        put_ty(out, Some((*ty, false)));
                        out.extend(bits.to_le_bytes());
                    }
                }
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
                steps: take_u32(input)? as u32,
                math: take(input, 1)?[0] != 0,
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
                is_awaited: take(input, 1)?[0] != 0,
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
        for _ in 0..take_count(input)? {
            let class = take_u32(input)? as u32;
            let n = take_count(input)?;
            let parts = (0..n).map(|_| take_part(input)).collect::<Option<_>>()?;
            out.makings.push((class, parts));
        }
        for _ in 0..take_count(input)? {
            let function = FnId(take_u32(input)? as u32);
            let inst = (take_u32(input)? as u32).checked_sub(1);
            let n = take_count(input)?;
            let args = (0..n).map(|_| {
                let code = take(input, 1)?[0];
                take_operand(input, code)
            });
            out.dynamics.push(Dynamic {
                function,
                inst,
                args: args.collect::<Option<_>>()?,
                result: take_ty(input)?,
                moves: take(input, 1)?[0] != 0,
            });
        }
        let mut hints = 0;
        for _ in 0..take_count(input)? {
            out.routes.push(take_route(input, &mut hints)?);
        }
        for _ in 0..take_count(input)? {
            let function = FnId(take_u32(input)? as u32);
            let pc = take_u32(input)? as u32;
            let id = FnId(take_u32(input)? as u32);
            let cells = take_u32(input)?;
            let takes = (0..take_count(input)?).map(|_| Some(take_u32(input)? as Reg));
            out.joins.push(JoinEntry {
                function,
                pc,
                id,
                takes: takes.collect::<Option<_>>()?,
                cells,
            });
        }
        out.exit_words = take_u32(input)?;
        for _ in 0..take_count(input)? {
            let function = FnId(take_u32(input)? as u32);
            let pc = take_u32(input)? as u32;
            let n = take_count(input)?;
            let values = (0..n).map(|_| {
                let register = take_u32(input)? as u32;
                let loose = take(input, 1)?[0] != 0;
                let kept = match take(input, 1)?[0] {
                    5 => Kept::Cell(take_ty(input)??.0),
                    6 => {
                        let (ty, nullable) = take_ty(input)??;
                        Kept::Method(ty, nullable, take_text(input)?)
                    }
                    7 => {
                        let ty = take_ty(input)??.0;
                        Kept::Literal(ty, u64::from_le_bytes(take(input, 8)?.try_into().ok()?))
                    }
                    8 => Kept::Passed,
                    code => Kept::Plain(take_operand(input, code)?),
                };
                Some((register, kept, loose))
            });
            let values = values.collect::<Option<_>>()?;
            out.exits.push(Exit {
                function,
                pc,
                values,
            });
        }
        Some(out)
    }
}

/// Everything needed to call the compiled functions of one program.
pub struct NativeCode {
    layouts: Layouts,
    entries: Vec<Option<(Entry, Signature)>>,
    /// The functions among them that a call need not enter.
    getters: Vec<Option<Getter>>,
    /// By function, the routes that lead away from the instance of a hook.
    trails: Vec<Box<[u32]>>,
    sites: BTreeMap<FnId, Vec<FaultSite>>,
    uses_core: bool,
    counts: bool,
    makes: Vec<(FnId, u32)>,
    joins: Vec<JoinEntry>,
    /// The places of those.
    places: Vec<(FnId, u32)>,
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
        // Those of the ways into functions are behind them.
        let own = program.mir().functions.len();
        entries.resize_with(own + tables.signatures.len(), || None);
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
        layouts.dynamics = tables.dynamics;
        layouts.makings = tables.makings;
        let hints = tables.routes.iter().map(Route::hinted).sum();
        layouts.hints = std::iter::repeat_with(Hint::default).take(hints).collect();
        layouts.routes = tables.routes;
        layouts.exits = tables.exits;
        layouts.exit_words = tables.exit_words;
        let getters = program.mir().functions.values().zip(&entries);
        let getters = getters.map(|(f, entry)| entry.as_ref().and_then(|_| getter(&layouts, f)));
        // Their blocks, counted through the whole program.
        let offsets = hidl_runtime::vm::block_offsets(program);
        let getters = getters.zip(offsets).map(|(getter, offset)| {
            let mut getter = getter?;
            let blocks = getter.blocks.iter_mut().flatten();
            blocks.for_each(|block| *block += offset);
            Some(getter)
        });
        Self {
            getters: getters.collect(),
            trails: ahead::trails(program.mir(), &layouts),
            layouts,
            entries,
            sites: tables.sites,
            uses_core: tables.uses_core,
            counts: tables.counts,
            makes: tables.makes,
            places: tables.joins.iter().map(|join| (join.function, join.pc)).collect(),
            joins: tables.joins,
            _memory: memory,
        }
    }

    /// Whether the budget may end within a function that does not look at it.
    pub fn out_of_steps(&self, vm: &Vm, id: FnId) -> bool {
        let entry = self.entries.get(id.0 as usize).and_then(Option::as_ref);
        let steps = entry.map_or(0, |(_, entry)| u64::from(entry.steps));
        steps != 0 && vm.steps().saturating_add(steps) > vm.step_limit()
    }

    pub(crate) fn joins_of(&self, id: FnId) -> usize {
        self.joins.iter().filter(|join| join.function == id).count()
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
        if self.out_of_steps(vm, id) {
            return NativeOutcome::Declined;
        }
        // Kept until the end, whatever becomes of the counters on the way.
        let counts = self.counts.then(|| vm.block_counts());
        let counts = match &counts {
            Some(None) => return NativeOutcome::Declined,
            Some(Some(counts)) => counts.as_ptr().cast_mut().cast(),
            None => std::ptr::null_mut(),
        };
        // Compiled code folds literal globals, so they must have been set.
        // A function that works default values out hands its own cells on, behind the arguments.
        let cells = if closure.is_none() { entry.captured.len() } else { 0 };
        if args.len() != entry.params.len() + cells
            || !vm.is_initialized()
            || self.uses_core && !vm.has_core()
            || entry.math && !vm.has_math()
        {
            return NativeOutcome::Declined;
        }
        // Values without a type go into registers behind those in use.
        let registers = vm.open_registers();
        let outcome = self.run(vm, *code, entry, args, closure, counts);
        vm.close_registers(registers);
        outcome
    }

    /// Go on in the middle of a function, whose registers start at `base`.
    /// Declines like [`Self::call`].
    fn join(&self, vm: &mut Vm, join: usize, base: usize) -> NativeOutcome {
        let join = &self.joins[join];
        let mut args: SmallVec<[Value; 8]> = SmallVec::new();
        for (n, &register) in join.takes.iter().enumerate() {
            let value = vm.register(base + register as usize).clone();
            args.push(match value {
                Value::Cell(h) if n + join.cells >= join.takes.len() => match vm.heap().cell(h) {
                    Ok(content) => content.clone(),
                    Err(_) => return NativeOutcome::Declined,
                },
                value => value,
            });
        }
        self.call(vm, join.id, &args, None)
    }

    fn run(
        &self,
        vm: &mut Vm,
        code: Entry,
        entry: &Signature,
        args: &[Value],
        closure: Option<Handle<Closure>>,
        counts: *mut u64,
    ) -> NativeOutcome {
        let mut words = [0u64; WORDS];
        let mut at = 0;
        for (v, &ty) in args.iter().zip(&entry.params) {
            if !self.layouts.write(vm, v, ty, &mut words, &mut at) {
                return NativeOutcome::Declined;
            }
        }
        if !entry.captured.is_empty() {
            for (i, &ty) in entry.captured.iter().enumerate() {
                let cell = match (closure, args.get(entry.params.len() + i)) {
                    (Some(h), _) => vm.heap().closure(h).ok().and_then(|c| c.captures.get(i).copied()),
                    (None, Some(&Value::Cell(cell))) => Some(cell),
                    _ => None,
                };
                let content = cell
                    .and_then(|cell| vm.heap().cell(cell).ok())
                    .map(|v| match *v {
                        Value::Object(h) => Value::Object(h),
                        ref v => v.clone(),
                    });
                let Some(v) = content else {
                    return NativeOutcome::Declined;
                };
                if !self.layouts.write(vm, &v, ty, &mut words, &mut at) {
                    return NativeOutcome::Declined;
                }
            }
        }
        let Some((mut context, outermost)) = self.context(vm, counts) else {
            return NativeOutcome::Declined;
        };
        let depth = context.depth;
        let buffer = words.as_mut_ptr();
        // SAFETY: `code` is the wrapper `backend::lower_entry` emitted with this
        // signature. It reads the words of the parameters written above, writes
        // at most the words of the result once it is done with those, and
        // everything the context points to outlives the call. `vm` is not used
        // here until it returns.
        let status = unsafe { code(&mut context, buffer, buffer, depth) };
        if outermost {
            *vm.native_stack_limit() = 0;
        }
        if vm.leaving() {
            return NativeOutcome::Left;
        }
        vm.set_steps(context.steps);
        if status != 0 {
            let (reason, site) = self.fault(status, &mut context);
            return NativeOutcome::Fault(reason, site);
        }
        let Some((ty, nullable)) = entry.result else {
            return NativeOutcome::Value(Value::Null);
        };
        let mut at = 0;
        if nullable && words[0] != 0 {
            return NativeOutcome::Value(Value::Null);
        }
        at += usize::from(nullable);
        match self.layouts.read(vm, ty, &words, &mut at) {
            Ok(v) => NativeOutcome::Value(v),
            Err(reason) => NativeOutcome::Fault(reason, NOWHERE),
        }
    }

    /// What compiled code gets to know about the machine, and whether nothing of
    /// it runs yet. Then `Vm::native_stack_limit` has to become 0 again in the
    /// end. Nothing if the call is too deep.
    #[inline(always)]
    fn context(&self, vm: &mut Vm, counts: *mut u64) -> Option<(JitContext, bool)> {
        let marker = 0u8;
        let here = std::ptr::addr_of!(marker) as u64;
        let depth = vm.depth() as u64;
        let max_depth = vm.limits().depth as u64;
        if depth >= max_depth {
            return None;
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
            cancel: vm.cancel_flag(),
            globals: vm.global_slots().as_mut_ptr().cast(),
            absent: ABSENT.as_ptr().cast(),
            epoch: vm.next_epoch(),
            known: std::ptr::null(),
            known_mask: 0,
            era: u64::MAX,
            hints: self.layouts.hints.as_ptr(),
            writes: vm.heap_mut().write_count(),
            cases: std::ptr::null(),
            steps: vm.steps(),
            step_limit: vm.step_limit(),
            ready: vm.ready_flags().as_ptr().cast(),
            attention: vm.pause_flag(),
            depth,
            exit: vm.exit_words(self.layouts.exit_words).as_mut_ptr(),
            bound: vm.method_words(BOUND * size_of::<Bound>() / 8).cast(),
            counts,
            at: 0,
            words: [0; WORDS],
            vm: std::ptr::from_mut(vm),
            code: self,
            raised: None,
            failed: None,
            passed: None,
        };
        context.find_known();
        Some((context, outermost))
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
            Why::Said(sentence) => Reason::Unfit(sentence.clone()),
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
        if ty.plain() {
            return write_plain(v, ty, out, at);
        }
        let mut put = |w: u64| {
            out[*at] = w;
            *at += 1;
        };
        match (ty, v) {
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
            (Ty::Any, v) => {
                let register = vm.claim_registers(1);
                *vm.register(register) = v.clone();
                put(register as u64);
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

    /// Have compiled code find a value of this type itself the next time, if it
    /// is a case of an enum. Its words were just read, so it holds what the
    /// case declares.
    fn learn(&self, vm: &Vm, v: &Value, ty: Ty) {
        if let (Ty::Enum(_), &Value::Object(h)) = (ty, v)
            && let Ok(fields) = vm.heap().object(h)
            && let Some(tag) = fields.variant_tag()
        {
            vm.heap().learn_sealed(h, tag);
        }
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
            Ty::Angle => Value::Degrees(f64::from_bits(take())),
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
            Ty::Quat => {
                let ((x, y), (z, w)) = (split(take()), split(take()));
                Value::Quat([x, y, z, w].into())
            }
            Ty::Mat4 => {
                let mut lanes = [0.0; 16];
                for [a, b] in lanes.as_chunks_mut().0 {
                    (*a, *b) = split(take());
                }
                Value::Mat4(lanes.into())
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
            Ty::Any => match take() as i64 {
                NO_REGISTER => Value::Null,
                at => vm.register(at as usize).clone(),
            },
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
    #[inline]
    fn slots(&self, vm: &mut Vm, h: Handle<Object>, class: u32) -> u64 {
        let count = self.classes[class as usize].slots;
        if let Some(slots) = vm.heap_mut().learn_slots(h, CLASS_TAG | class, count, CLASS_TAG | class) {
            return slots as u64;
        }
        self.slots_above(vm, h, class).unwrap_or(ABSENT.as_ptr() as u64)
    }

    /// The same for an instance of a class that builds on `class`, whose slots begin with those of it.
    fn slots_above(&self, vm: &mut Vm, h: Handle<Object>, class: u32) -> Option<u64> {
        let tag = vm.heap().object(h).ok()?.variant_tag()?;
        let own = self.classes.get((tag ^ CLASS_TAG) as usize)?;
        let builds_on = own.line.iter().skip(1).any(|&below| below == class);
        let learn = || vm.heap_mut().learn_slots(h, tag, own.slots, CLASS_TAG | class);
        Some(builds_on.then(learn)?? as u64)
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
                vm.heap().learn_sealed(h, RECORD_TAG | shape);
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
            (Ty::F64, Value::F64(x)) | (Ty::Angle, Value::Degrees(x)) => word[0] = x.to_bits(),
            (Ty::Vec(2), Value::Vec2([x, y])) => word[0] = pack(*x, *y),
            (Ty::Vec(3), Value::Vec3([x, y, z])) => {
                word[0] = pack(*x, *y);
                word[1] = pack(*z, 0.0);
            }
            (Ty::Vec(4), Value::Vec4(v)) | (Ty::Quat, Value::Quat(v)) => {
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
            Ty::Angle => Value::Degrees(f64::from_bits(w)),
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
            Ty::Quat => {
                let ((x, y), (z, w)) = (split(w), split(words[2 + o]));
                Value::Quat([x, y, z, w].into())
            }
            Ty::Mat4
            | Ty::Buf(_)
            | Ty::Class(_)
            | Ty::Enum(_)
            | Ty::Record(_)
            | Ty::List(_)
            | Ty::Any => {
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
        (&mut *cx.vm, &(*cx.code).layouts, cx)
    }
}
fn raise(cx: &mut JitContext, reason: Reason) -> u64 {
    cx.raised = Some((reason, None));
    1
}

/// Report why the VM did not finish something it ran for compiled code.
fn broken(cx: &mut JitContext, why: Broken) -> u64 {
    match why {
        Broken::Refused(reason) => raise(cx, reason),
        Broken::Failed(reason) => {
            cx.failed = Some(reason.clone());
            raise(cx, reason)
        }
        Broken::Fault(reason, site) => {
            cx.raised = Some((reason, Some(site)));
            1
        }
        Broken::Left => 1,
    }
}

/// Hand the frame of an [`Exit`] to the interpreter. `steps` counts the
/// instructions before it. What the first of several frames does next is the
/// interpreter's business: it runs the instruction the frame is at, with
/// whatever fault that brings, unless a part of it happened already.
pub(crate) unsafe extern "C" fn hidl_rt_exit(cx: *mut JitContext, exit: u32, steps: u64) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let exit = &layouts.exits[exit as usize];
    cx.raised = None;
    let failed = cx.failed.take();
    if !vm.leaving() {
        match failed {
            Some(reason) => {
                vm.set_steps(cx.steps);
                vm.leave_with(reason);
            }
            // The interpreter goes on with what came of a call.
            None if cx.passed.is_some() => vm.set_steps(cx.steps),
            None => vm.set_steps(steps),
        }
    }
    let passed = cx.passed.take();
    // SAFETY: the code of the running call.
    if unsafe { &*cx.code }.counts {
        vm.leave_block(exit.function, exit.pc);
    }
    vm.leave_frame(exit.function, exit.pc, |vm, words, registers| {
        let mut at = 0;
        for (register, kept, loose) in &exit.values {
            let v = if *kept == Kept::Passed {
                let Some(v) = passed.clone() else { continue };
                v
            } else {
                let v = kept_value(vm, layouts, kept, words, &mut at);
                // Only a full heap gets there.
                v.unwrap_or_else(|reason| {
                    vm.leave_with(reason);
                    Value::Null
                })
            };
            registers[*register as usize] = if *loose { one_nan(v) } else { v };
        }
    });
    1
}
/// The value with every NaN as the interpreter has it.
fn one_nan(v: Value) -> Value {
    use hidl_runtime::{canonical_f32 as f, canonical_f64};
    match v {
        Value::F32(x) => Value::F32(f(x)),
        Value::F64(x) => Value::F64(canonical_f64(x)),
        Value::Vec2(v) => Value::Vec2(v.map(f)),
        Value::Vec3(v) => Value::Vec3(v.map(f)),
        Value::Vec4(v) => Value::Vec4(v.map(f).into()),
        Value::Quat(v) => Value::Quat(v.map(f).into()),
        Value::Mat4(v) => Value::Mat4(v.map(f).into()),
        v => v,
    }
}
fn kept_value(
    vm: &mut Vm,
    layouts: &Layouts,
    kept: &Kept,
    words: &[u64],
    at: &mut usize,
) -> Result<Value, Reason> {
    let mut typed = |vm: &mut Vm, ty, nullable| {
        let null = nullable && words[*at] != 0;
        *at += usize::from(nullable);
        let start = *at;
        if null {
            *at += layouts.words(ty);
            return Ok(Value::Null);
        }
        let v = layouts.read(vm, ty, words, at)?;
        debug_assert_eq!(*at - start, layouts.words(ty));
        Ok(v)
    };
    match kept {
        Kept::Plain(Operand::Value(ty, nullable)) => typed(vm, *ty, *nullable),
        Kept::Literal(ty, bits) => layouts.read(vm, *ty, &[*bits], &mut 0),
        Kept::Plain(Operand::Null) | Kept::Passed => Ok(Value::Null),
        Kept::Plain(Operand::Text(text)) => vm.create_text(text),
        Kept::Plain(Operand::Func(id)) => vm.create_function(*id),
        Kept::Plain(Operand::Core(path)) => vm.core_member(path),
        Kept::Cell(ty) => {
            let content = typed(vm, *ty, false)?;
            Ok(Value::Cell(vm.heap_mut().alloc_cell(content)?))
        }
        Kept::Method(ty, nullable, name) => Ok(match typed(vm, *ty, *nullable)? {
            Value::Object(h) => vm
                .heap()
                .object(h)?
                .get(name)
                .cloned()
                .unwrap_or(Value::Null),
            _ => Value::Null,
        }),
    }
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

/// What a method of an instance captures, in words. Compiled code looks here
/// before it asks [`hidl_rt_captured`].
#[repr(C)]
pub(crate) struct Bound {
    /// The addresses among the words hold as long as this is the current one.
    pub epoch: u64,
    /// Slot and generation of the instance.
    pub key: u64,
    /// Its branch, and the function in the high half.
    pub kind: u64,
    pub words: [u64; BOUND_WORDS],
}
/// More than this and the method is called through the interpreter.
pub(crate) const BOUND_WORDS: usize = 29;
/// How many of them there are, a power of two.
pub(crate) const BOUND: usize = 16;

/// Find out what the method in a slot of an instance captures, and return where
/// it is noted. 0 if something else than `target` is there, or the captured
/// values are not what it was compiled for.
pub(crate) unsafe extern "C" fn hidl_rt_captured(
    cx: *mut JitContext,
    slots: *const (Text, Value),
    slot: u32,
    entry: *mut Bound,
    key: u64,
    kind: u64,
) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    // SAFETY: compiled code asks only for instances that have all the slots of
    // their class, and nothing has moved them since it found out. The entry is
    // one of those `run` made room for.
    let (method, entry) = unsafe { (&(*slots.add(slot as usize)).1, &mut *entry) };
    let target = FnId((kind >> 32) as u32);
    let &Value::Closure(h) = method else {
        return 0;
    };
    if vm.target(h) != Some(target) {
        return 0;
    }
    let code = unsafe { &*cx.code };
    let Some(Some((_, signature))) = code.entries.get(target.0 as usize) else {
        return 0;
    };
    // Nothing until all of it is there.
    entry.key = 0;
    let mut at = 0;
    for (i, &ty) in signature.captured.iter().enumerate() {
        let heap = vm.heap();
        let cell = heap
            .closure(h)
            .ok()
            .and_then(|c| c.captures.get(i).copied());
        let content = cell.and_then(|cell| heap.cell(cell).ok()).cloned();
        if !content.is_some_and(|v| layouts.write(vm, &v, ty, &mut entry.words, &mut at)) {
            return 0;
        }
    }
    (entry.epoch, entry.key, entry.kind) = (cx.epoch, key, kind);
    std::ptr::from_mut(entry) as u64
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
    give_at(vm, layouts, cx, v, ty, 0)
}
/// [`give`] for a value that may be null, which the first word says.
fn give_or_null(
    vm: &mut Vm,
    layouts: &Layouts,
    cx: &mut JitContext,
    v: &Value,
    (ty, nullable): (Ty, bool),
) -> u64 {
    if !nullable {
        return give(vm, layouts, cx, v, ty);
    }
    let null = matches!(v, Value::Null);
    cx.words[0] = u64::from(null);
    if null {
        return 0;
    }
    give_at(vm, layouts, cx, v, ty, 1)
}
fn give_at(
    vm: &mut Vm,
    layouts: &Layouts,
    cx: &mut JitContext,
    v: &Value,
    ty: Ty,
    mut at: usize,
) -> u64 {
    if layouts.write(vm, v, ty, &mut cx.words, &mut at) {
        layouts.learn(vm, v, ty);
        return 0;
    }
    let reason = vm.check_type(v, ty.mir()).err();
    raise(cx, reason.unwrap_or(Reason::Invalid))
}

/// [`give`] for the result of something that must not run again.
fn given(vm: &mut Vm, layouts: &Layouts, cx: &mut JitContext, v: &Value, ty: Ty) -> u64 {
    let status = give(vm, layouts, cx, v, ty);
    if status != 0 {
        cx.failed = cx.raised.as_ref().map(|(reason, _)| reason.clone());
    }
    status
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
    cx.epoch = vm.next_epoch();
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
    cx.epoch = vm.next_epoch();
    match vm.pop_list(&list(key, branch.into()), ty.mir()) {
        Ok(v) => given(vm, layouts, cx, &v, ty),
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

/// Make the instance that constructor `making` describes from the word buffer,
/// in the order the constructor would.
pub(crate) unsafe extern "C" fn hidl_rt_make(cx: *mut JitContext, making: u32) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let (class, parts) = &layouts.makings[making as usize];
    match make(vm, layouts, &cx.words, *class, parts) {
        Ok(v) => {
            let status = give(vm, layouts, cx, &v, Ty::Class(*class));
            cx.find_known();
            status
        }
        Err(reason) => raise(cx, reason),
    }
}
fn make(
    vm: &mut Vm,
    layouts: &Layouts,
    words: &[u64],
    class: u32,
    parts: &[Part<Operand>],
) -> Result<Value, Reason> {
    let instance = vm.create_instance(class)?;
    let mut cells: SmallVec<[Handle<Cell>; 4]> = SmallVec::new();
    let mut at = 0;
    for part in parts {
        match part {
            Part::Cell(v) => {
                let v = match v {
                    Some(v) => operand(vm, layouts, v, words, &mut at)?,
                    None => Value::Object(instance),
                };
                cells.push(vm.heap_mut().alloc_cell(v)?);
            }
            Part::Field(slot, v) => {
                let v = operand(vm, layouts, v, words, &mut at)?;
                vm.heap_mut().set_slot(instance, usize::from(*slot), v)?;
            }
            Part::Method(name, id, captures) => {
                let captures = captures.iter().map(|&cell| cells[cell as usize]);
                vm.add_method(instance, name, *id, captures.collect())?;
            }
        }
    }
    Ok(Value::Object(instance))
}

/// Types whose lanes a [`Value`] keeps in a box of its own.
fn in_box(ty: Ty) -> bool {
    matches!(ty, Ty::Vec(4) | Ty::Quat | Ty::Mat4)
}
/// Write the words of a `ty` over a value of that type that nothing else
/// holds, which compiled code does in place for the smaller types. It saves
/// the box a new value would need. False when there is no such value.
fn overwrite(old: &mut Value, ty: Ty, words: &[u64]) -> bool {
    let lanes: Option<&mut [f32]> = match (ty, old) {
        (Ty::Vec(4), Value::Vec4(v)) | (Ty::Quat, Value::Quat(v)) => {
            Rc::get_mut(v).map(|v| v.as_mut_slice())
        }
        (Ty::Mat4, Value::Mat4(m)) => Rc::get_mut(m).map(|m| m.as_mut_slice()),
        _ => None,
    };
    let Some(lanes) = lanes else {
        return false;
    };
    for (i, lane) in lanes.iter_mut().enumerate() {
        *lane = f32::from_bits((words[i / 2] >> (32 * (i % 2))) as u32);
    }
    true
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
    // The slots of an instance with its class tag are the declared ones, and
    // what has the words of the type passes its check.
    if key != 0
        && let Some(ty) = ty
        && let Ok(fields) = vm.heap().object(Handle::from_bits(key, branch))
        && fields.variant_tag() == Some(CLASS_TAG | class)
        && let Some((_, v)) = fields.slots().get(slot as usize)
    {
        let v = v.clone();
        if layouts.write(vm, &v, ty, &mut cx.words, &mut 0) {
            layouts.learn(vm, &v, ty);
            return 0;
        }
    }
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
    if let &Value::Object(h) = &target
        && in_box(ty)
        && let Some(slots) =
            vm.heap_mut()
                .tagged_slots(h, CLASS_TAG | class, layouts.classes[class as usize].slots)
        && overwrite(&mut slots[slot as usize].1, ty, &cx.words)
    {
        return 0;
    }
    let words = cx.words;
    let count = layouts.classes[class as usize].slots;
    let stored = layouts.read(vm, ty, &words, &mut 0).and_then(|v| {
        let put = match target {
            Value::Object(h) => vm.replace_slot(h, CLASS_TAG | class, count, slot as u16, v),
            _ => Err(v),
        };
        put.or_else(|v| vm.write_slot(&target, class, slot as u16, v))
    });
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
    let slot = vm.program().global_slot(Global(global));
    if let Some(old) = &mut vm.global_slots()[slot]
        && overwrite(old, ty, &cx.words)
    {
        return 0;
    }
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
                    Some(value) => Reason::uncalled(&value),
                    None => vm.missing(h, name),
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
    let id = match bound {
        Some(_) => id,
        None => vm.program().called_with(id, args.len()),
    };
    if bound.is_none() {
        for (i, v) in args.iter_mut().enumerate() {
            match vm.admit(id, i, v) {
                Ok(None) => {}
                Ok(Some(taken)) => *v = taken,
                Err(reason) => return raise(cx, reason),
            }
        }
    }
    cx.epoch = vm.next_epoch();
    cx.lend(vm);
    let outcome = match bound {
        Some(c) => {
            cx.charge(vm);
            let done = vm.call_bound(c, &args).map_err(Broken::Failed);
            vm.charged();
            done
        }
        None => vm.call_nested(id, &args, closure, cx.depth as usize, recipe.is_awaited),
    };
    cx.resume(vm, layouts);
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
            let word = at;
            if !layouts.write(vm, &v, ty, &mut cx.words, &mut at) {
                return broken(cx, Broken::Failed(Reason::Invalid));
            }
            if ty == Ty::Any {
                // The caller moves it before it claims anything.
                vm.release_registers(cx.words[word] as usize);
            }
            0
        }
        Err(why) => broken(cx, why),
    }
}

/// Registers for the values without a type of one compiled frame.
pub(crate) unsafe extern "C" fn hidl_rt_window(cx: *mut JitContext, count: u64) -> u64 {
    let (vm, _, _) = unsafe { parts(cx) };
    vm.claim_registers(count as usize) as u64
}
/// Give the registers of a frame back. A result among them stays readable
/// until something claims registers again.
pub(crate) unsafe extern "C" fn hidl_rt_release(cx: *mut JitContext, start: u64) -> u64 {
    let (vm, _, _) = unsafe { parts(cx) };
    vm.release_registers(start as usize);
    0
}
pub(crate) unsafe extern "C" fn hidl_rt_move(cx: *mut JitContext, to: u64, from: u64) -> u64 {
    let (vm, _, _) = unsafe { parts(cx) };
    *vm.register(to as usize) = match from as i64 {
        NO_REGISTER => Value::Null,
        from => vm.register(from as usize).clone(),
    };
    0
}

/// Whether an `await` of the value in a register needs the interpreter, because
/// it is something to wait for. Nearly every other value is there already.
pub(crate) unsafe extern "C" fn hidl_rt_waits(cx: *mut JitContext, register: u64) -> u64 {
    let (vm, _, _) = unsafe { parts(cx) };
    if register as i64 == NO_REGISTER {
        return 0;
    }
    let value = vm.register(register as usize).clone();
    let waits = matches!(value, Value::Task(_) | Value::Coroutine(_));
    u64::from(waits || value.is_reference() && vm.heap().validate(&value).is_err())
}

/// Run an instruction by the interpreter's rules, as recipe `dynamic` says.
/// The word buffer holds the operands compiled code has, and gets the result if
/// it has a type. One without goes to the register `to`.
pub(crate) unsafe extern "C" fn hidl_rt_dynamic(cx: *mut JitContext, dynamic: u32, to: u64) -> u64 {
    let (vm, layouts, cx) = unsafe { parts(cx) };
    let recipe = &layouts.dynamics[dynamic as usize];
    if recipe.moves {
        cx.epoch = vm.next_epoch();
    }
    let scratch = vm.claim_registers(recipe.args.len());
    cx.lend(vm);
    let done = dynamic_inst(vm, layouts, cx, recipe, scratch);
    vm.release_registers(scratch);
    cx.resume(vm, layouts);
    let v = match done {
        Ok(v) => v,
        // It only looked at something, so it may run again.
        Err(Broken::Failed(reason)) if !recipe.moves => return raise(cx, reason),
        Err(why) => return broken(cx, why),
    };
    match recipe.result {
        None => 0,
        Some((Ty::Any, _)) => {
            *vm.register(to as usize) = v;
            0
        }
        Some(ty) => {
            let status = give_or_null(vm, layouts, cx, &v, ty);
            if status != 0 && recipe.moves {
                cx.failed = cx.raised.as_ref().map(|(reason, _)| reason.clone());
            }
            status
        }
    }
}
/// Write the words of a value whose type is [`Ty::plain`], if it is of that type.
#[inline]
fn write_plain(v: &Value, ty: Ty, out: &mut [u64], at: &mut usize) -> bool {
    let mut put = |w: u64| {
        out[*at] = w;
        *at += 1;
    };
    let pack = |a: f32, b: f32| u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32;
    match (ty, v) {
        (Ty::Int, Value::Int(n)) => put(*n as u64),
        (Ty::Bool, Value::Bool(b)) => put(u64::from(*b)),
        (Ty::F32, Value::F32(x)) => put(u64::from(x.to_bits())),
        (Ty::F64, Value::F64(x)) | (Ty::Angle, Value::Degrees(x)) => put(x.to_bits()),
        (Ty::Vec(2), Value::Vec2([x, y])) => put(pack(*x, *y)),
        (Ty::Vec(3), Value::Vec3([x, y, z])) => {
            put(pack(*x, *y));
            put(pack(*z, 0.0));
        }
        (Ty::Vec(4), Value::Vec4(v)) | (Ty::Quat, Value::Quat(v)) => {
            put(pack(v[0], v[1]));
            put(pack(v[2], v[3]));
        }
        (Ty::Mat4, Value::Mat4(m)) => {
            for &[a, b] in m.as_chunks().0 {
                put(pack(a, b));
            }
        }
        _ => return false,
    }
    true
}

/// The value of an operand, whose words begin at `at`.
fn operand(
    vm: &mut Vm,
    layouts: &Layouts,
    operand: &Operand,
    words: &[u64],
    at: &mut usize,
) -> Result<Value, Reason> {
    match operand {
        Operand::Value(ty, nullable) => {
            let null = *nullable && words[*at] != 0;
            *at += usize::from(*nullable);
            let v = layouts.read(vm, *ty, words, at)?;
            Ok(if null { Value::Null } else { v })
        }
        Operand::Null => Ok(Value::Null),
        Operand::Text(text) => vm.literal(text),
        Operand::Func(id) => vm.create_function(*id),
        Operand::Core(path) => vm.core_member(path),
    }
}
fn dynamic_inst(
    vm: &mut Vm,
    layouts: &Layouts,
    cx: &JitContext,
    recipe: &Dynamic,
    scratch: usize,
) -> Result<Value, Broken> {
    let here = Broken::Refused;
    let count = recipe.args.len();
    // The names of a struct's fields are operands without words, so it may have more of them than words.
    let (mut few, mut many) = ([0; WORDS], vec![]);
    let registers = if count <= WORDS {
        &mut few[..count]
    } else {
        many.resize(count, 0);
        &mut many[..]
    };
    let mut at = 0;
    for (i, arg) in recipe.args.iter().enumerate() {
        let register = scratch + i;
        registers[i] = register as u32;
        // It is in a register already.
        if matches!(arg, Operand::Value(Ty::Any, _)) && cx.words[at] as i64 != NO_REGISTER {
            registers[i] = cx.words[at] as u32;
            at += 1;
            continue;
        }
        let v = operand(vm, layouts, arg, &cx.words, &mut at).map_err(here)?;
        *vm.register(register) = v;
    }
    match recipe.inst {
        Some(inst) => {
            vm.run_dynamic(recipe.function, Inst(inst), registers, cx.depth as usize)
        }
        None => Ok(vm.register(registers[0] as usize).clone()),
    }
}

/// What a [`Route`] could not do. The number is what [`hidl_rt_route`] returns.
#[repr(u64)]
enum Stop {
    /// Nothing happened yet, so it can start again.
    Before = 1,
    /// In the call or by it.
    During = 2,
    /// The call is done, and its result is not what it has to be.
    After = 3,
}
/// Keep the reason and the place of an instruction that failed.
fn stop(vm: &Vm, cx: &mut JitContext, route: &Route, inst: u32, reason: Reason, how: Stop) -> Stop {
    if !matches!(how, Stop::Before) {
        cx.failed = Some(reason.clone());
    }
    let f = &vm.program().mir().functions[route.function];
    let site = Site {
        file: f.source.0 as usize,
        span: f.insts[Inst(inst)].span,
    };
    cx.raised = Some((reason, Some(site)));
    how
}
/// Run one instruction of a route by the interpreter's rules.
fn plainly(
    vm: &mut Vm,
    layouts: &Layouts,
    cx: &mut JitContext,
    route: &Route,
    inst: u32,
    args: &[Value],
) -> Result<Value, Broken> {
    let mut registers = [0; WORDS];
    let scratch = vm.claim_registers(args.len());
    for (i, arg) in args.iter().enumerate() {
        registers[i] = (scratch + i) as u32;
        *vm.register(scratch + i) = arg.clone();
    }
    cx.lend(vm);
    let depth = cx.depth as usize;
    let done = vm.run_dynamic(route.function, Inst(inst), &registers[..args.len()], depth);
    vm.release_registers(scratch);
    cx.resume(vm, layouts);
    done
}

/// Go a [`Route`]. The word buffer holds its operands and gets its result if
/// that has a type. One without goes to the register `to`. Returns zero or a
/// [`Stop`].
pub(crate) unsafe extern "C" fn hidl_rt_route(cx: *mut JitContext, route: u32, to: u64) -> u64 {
    let (vm, layouts, _) = unsafe { parts(cx) };
    let route = &layouts.routes[route as usize];
    // SAFETY: the context of the running call.
    let found = match unsafe { follow(cx, route) } {
        Ok(Some(v)) => v,
        // It is in the word buffer already.
        Ok(None) => return 0,
        Err(how) => return how as u64,
    };
    let (_, _, cx) = unsafe { parts(cx) };
    match route.result {
        None => 0,
        Some((Ty::Any, _)) => {
            *vm.register(to as usize) = found;
            0
        }
        Some(ty) => match give_or_null(vm, layouts, cx, &found, ty) {
            0 => 0,
            _ if matches!(&route.act, Some((_, Act::Call { .. } | Act::Host { .. }))) => {
                cx.failed = cx.raised.as_ref().map(|(reason, _)| reason.clone());
                Stop::During as u64
            }
            _ => Stop::Before as u64,
        },
    }
}

/// Compiled code writes to a field of an object that the host watches.
pub(crate) unsafe extern "C" fn hidl_rt_touch(cx: *mut JitContext, key: u64) -> u64 {
    let (vm, _, _) = unsafe { parts(cx) };
    vm.heap_mut().touch_slot(key as u32);
    0
}

/// The [`operand`] a route begins with, most often an object.
#[inline(always)]
fn begin(
    vm: &mut Vm,
    layouts: &Layouts,
    start: &Operand,
    words: &[u64; WORDS],
    at: &mut usize,
) -> Result<Value, Reason> {
    match start {
        Operand::Value(Ty::Class(_), false) => {
            *at = 3;
            Ok(object(words[0], words[1] as u32))
        }
        Operand::Value(Ty::Any, false) if words[0] as i64 != NO_REGISTER => {
            *at = 1;
            Ok(match vm.register(words[0] as usize) {
                &mut Value::Object(h) => Value::Object(h),
                v => v.clone(),
            })
        }
        _ => operand(vm, layouts, start, words, at),
    }
}

/// How many items a list has. Nothing for what is up to the interpreter's rules.
fn length(vm: &Vm, v: &Value) -> Option<Value> {
    let count = match *v {
        Value::List(h) | Value::Tuple(h) => vm.heap().list(h).ok()?.len(),
        Value::Buffer(h) => vm.heap().buffer(h).ok()?.len(),
        _ => return None,
    };
    Some(Value::Int(count as i64))
}
/// `v[n]` if there is such an item. Anything else, like an index past the end or
/// an object that was freed, is up to the interpreter's rules, which name it.
fn item(vm: &Vm, v: &Value, n: i64) -> Option<Value> {
    let n = usize::try_from(n).ok()?;
    let item = match *v {
        Value::List(h) | Value::Tuple(h) => match vm.heap().list(h).ok()?.get(n)? {
            &Value::Object(h) => Value::Object(h),
            item => item.clone(),
        },
        Value::Buffer(h) => vm.heap().buffer(h).ok()?.get(n).ok()?,
        _ => return None,
    };
    let live = !item.is_reference() || vm.heap().validate(&item).is_ok();
    live.then_some(item)
}

/// Arguments a host function gets without a list on the heap of the program.
const PLAIN_ARGS: usize = 4;
/// Whether an operand is only words, so nothing can go wrong with it.
fn is_plain(operand: &Operand) -> bool {
    matches!(operand, Operand::Value(ty, false) if ty.plain())
}

/// The value at the end of a route, or nothing if its words are in the buffer.
///
/// # Safety
///
/// `cx` is the context of the running call. Nothing else borrows it.
unsafe fn follow(cx: *mut JitContext, route: &Route) -> Result<Option<Value>, Stop> {
    let context = cx;
    let (vm, layouts, cx) = unsafe { parts(context) };
    let mut at = 0;
    let first = route.start.as_ref();
    let mut v = match first.map(|start| begin(vm, layouts, start, &cx.words, &mut at)) {
        None => Value::Null,
        Some(Ok(v)) => v,
        // Only a full heap gets here.
        Some(Err(reason)) => {
            cx.raised = Some((reason, None));
            return Err(Stop::Before);
        }
    };
    // The type of the value read last, if that is all there is to it.
    let looks = matches!(route.act, None | Some((_, Act::Index { .. } | Act::Host { .. })));
    let end = match (looks, route.check, route.result) {
        (true, None, Some((ty, false))) if ty.plain() => Some(ty),
        (true, Some((_, Check::Cast(to) | Check::Guard(Some(to)))), Some((ty, false)))
            if to == ty =>
        {
            Some(ty)
        }
        _ => None,
    };
    let hints = &layouts.hints[route.hints as usize..][..route.hinted()];
    let mut done = 0;
    if let Value::Object(mut h) = v {
        // From object to object by their handles.
        v = loop {
            let Some(read) = route.reads.get(done).filter(|read| read.slot.is_none()) else {
                break Value::Object(h);
            };
            vm.heap_mut().learn_open(h);
            match vm.heap().hinted_field(h, &read.name, &hints[done]) {
                None => break Value::Object(h),
                Some(&Value::Object(next)) => h = next,
                Some(next) => {
                    done += 1;
                    if done == route.reads.len()
                        && route.act.is_none()
                        && let Some(ty) = end
                        && write_plain(next, ty, &mut cx.words, &mut 0)
                    {
                        return Ok(None);
                    }
                    break next.clone();
                }
            }
            done += 1;
        };
    }
    for (read, hint) in route.reads.iter().zip(hints).skip(done) {
        let next = match (&v, read.slot) {
            (&Value::Object(h), None) => {
                vm.heap_mut().learn_open(h);
                vm.heap().hinted_field(h, &read.name, hint).cloned()
            }
            (_, Some((class, slot))) => {
                if let Value::Object(h) = v
                    && !vm.heap().knows(h, CLASS_TAG | class)
                {
                    layouts.slots(vm, h, class);
                }
                vm.read_slot(&v, class, slot).ok()
            }
            (v, None) if &*read.name == "length" => length(vm, v),
            _ => None,
        };
        v = match next {
            Some(next) => next,
            None => match plainly(vm, layouts, cx, route, read.inst, &[v]) {
                Ok(next) => next,
                Err(Broken::Refused(why) | Broken::Failed(why) | Broken::Fault(why, _)) => {
                    return Err(stop(vm, cx, route, read.inst, why, Stop::Before));
                }
                Err(Broken::Left) => return Err(Stop::Before),
            },
        };
    }
    let mut glanced = None;
    let mut found = None;
    // The acts that are most often plain.
    match (&route.act, &v) {
        (
            Some((
                _,
                Act::Index {
                    key: Operand::Value(Ty::Int, false),
                },
            )),
            Value::List(_) | Value::Tuple(_) | Value::Buffer(_),
        ) => {
            if let Some(item) = item(vm, &v, cx.words[at] as i64) {
                if let Some(ty) = end
                    && write_plain(&item, ty, &mut cx.words, &mut 0)
                {
                    return Ok(None);
                }
                found = Some(item);
            }
        }
        (Some((inst, Act::Put { name, value, shown })), &Value::Object(h))
            if !(*shown && vm.read_only(h, name).is_some()) =>
        {
            vm.heap_mut().learn_open(h);
            let from = at;
            match operand(vm, layouts, value, &cx.words, &mut at) {
                Ok(value) => match vm.hinted_set(h, name, &hints[route.reads.len()], value) {
                    Ok(()) => return Ok(None),
                    Err(_) => at = from,
                },
                Err(why) => return Err(stop(vm, cx, route, *inst, why, Stop::Before)),
            }
        }
        (
            Some((
                _,
                Act::Index {
                    key: Operand::Text(key),
                },
            )),
            &Value::Map(h),
        ) if route.check.is_none()
            && let Some((ty, true)) = route.result =>
        {
            match vm.heap().hinted_entry(h, key, &hints[route.reads.len()]) {
                Some(Value::Null) => {
                    cx.words[0] = 1;
                    return Ok(None);
                }
                Some(entry) if write_plain(entry, ty, &mut cx.words, &mut 1) => {
                    cx.words[0] = 0;
                    return Ok(None);
                }
                _ => {}
            }
        }
        (Some((inst, Act::Host { host, args })), _) if args.len() <= PLAIN_ARGS && args.iter().all(is_plain) => {
            let mut given = [const { Value::Null }; PLAIN_ARGS];
            let mut from = at;
            for (to, arg) in given.iter_mut().zip(args) {
                *to = operand(vm, layouts, arg, &cx.words, &mut from).unwrap_or(Value::Null);
            }
            match vm.ask_host(*host, &given[..args.len()]) {
                None => {}
                Some(Ok(answer)) => {
                    // The check is a step of its own, as below.
                    if let Some(ty) = end
                        && !(route.check.is_some() && spent(cx))
                        && write_plain(&answer, ty, &mut cx.words, &mut 0)
                    {
                        return Ok(None);
                    }
                    glanced = Some(answer);
                }
                Some(Err(why)) => return Err(stop(vm, cx, route, *inst, why, Stop::During)),
            }
        }
        (Some((_, Act::Call { args })), &Value::Closure(h)) => {
            // SAFETY: the code of the running call.
            let code = unsafe { &*cx.code };
            match glance(vm, code, cx, route, h, (args, at), &hints[route.reads.len()]) {
                Some(None) => return Ok(None),
                found => glanced = found.flatten(),
            }
        }
        _ => {}
    }
    let mut acted = glanced.is_some();
    if let Some(found) = glanced.or(found) {
        v = found;
    } else if let Some((inst, act)) = &route.act {
        let mut args: SmallVec<[Value; 6]> = SmallVec::new();
        let operands = match act {
            Act::Put { value, .. } => std::slice::from_ref(value),
            Act::Index { key, .. } => std::slice::from_ref(key),
            Act::Call { args, .. } | Act::Host { args, .. } => args,
        };
        // A name that is only compared needs no text on the heap.
        let entry = match (act, &v) {
            (
                Act::Index {
                    key: Operand::Text(key),
                },
                &Value::Map(h),
            ) => vm.heap().hinted_entry(h, key, &hints[route.reads.len()]).cloned(),
            _ => None,
        };
        if entry.is_none() {
            for arg in operands {
                match operand(vm, layouts, arg, &cx.words, &mut at) {
                    Ok(arg) => args.push(arg),
                    Err(why) => return Err(stop(vm, cx, route, *inst, why, Stop::Before)),
                }
            }
        }
        v = match act {
            Act::Index { .. } => {
                let hint = &hints[route.reads.len()];
                let entry = match (entry, &v, args.first()) {
                    (None, &Value::Map(h), Some(Value::Text(key))) => {
                        vm.heap().entry_near(h, key.as_str(), hint).cloned()
                    }
                    (entry, ..) => entry,
                };
                match entry {
                    Some(entry) => entry,
                    None => {
                        args.insert(0, v);
                        match plainly(vm, layouts, cx, route, *inst, &args) {
                            Ok(entry) => entry,
                            Err(why) => {
                                let why = reason_of(why);
                                return Err(stop(vm, cx, route, *inst, why, Stop::Before));
                            }
                        }
                    }
                }
            }
            Act::Put { name, shown, .. } => {
                let hint = &hints[route.reads.len()];
                let value = args.pop().expect("its one operand");
                if matches!(value, Value::Closure(_)) {
                    // It may take the place of a method.
                    cx.epoch = vm.next_epoch();
                }
                let left = match v {
                    Value::Object(h) if *shown && vm.read_only(h, name).is_some() => Some(value),
                    Value::Object(h) => vm.hinted_set(h, name, hint, value).err(),
                    _ => Some(value),
                };
                if let Some(value) = left {
                    // It may get a new field, which moves the others.
                    cx.epoch = vm.next_epoch();
                    let put = vm
                        .literal(name)
                        .map_err(Broken::Refused)
                        .and_then(|name| plainly(vm, layouts, cx, route, *inst, &[v, name, value]));
                    if let Err(why) = put {
                        let why = reason_of(why);
                        return Err(stop(vm, cx, route, *inst, why, Stop::Before));
                    }
                }
                return Ok(Some(Value::Null));
            }
            Act::Host { host, .. } => {
                cx.lend(vm);
                vm.charge(route.function, Inst(*inst));
                let done = vm.call_host_with(*host, &args);
                vm.charged();
                if !matches!(done, Ok((_, false))) {
                    cx.resume(vm, layouts);
                }
                match done {
                    Ok((v, moves)) => {
                        if moves {
                            cx.epoch = vm.next_epoch();
                        }
                        acted = true;
                        v
                    }
                    Err(why) => return Err(stop(vm, cx, route, *inst, why, Stop::During)),
                }
            }
            Act::Call { .. } => {
                acted = true;
                // SAFETY: as promised for this function. The borrows of the
                // context end here and are taken again.
                match unsafe { enter(context, route, &v, &args) } {
                    Some(Ok(None)) => return Ok(None),
                    Some(Ok(Some(v))) => v,
                    Some(Err(how)) => return Err(how),
                    None => {
                        let (vm, layouts, cx) = unsafe { parts(context) };
                        args.insert(0, v);
                        cx.epoch = vm.next_epoch();
                        match plainly(vm, layouts, cx, route, *inst, &args) {
                            Ok(v) => v,
                            Err(Broken::Refused(why)) => {
                                return Err(stop(vm, cx, route, *inst, why, Stop::Before));
                            }
                            Err(Broken::Failed(why)) => {
                                return Err(stop(vm, cx, route, *inst, why, Stop::During));
                            }
                            Err(why) => {
                                broken(cx, why);
                                return Err(Stop::During);
                            }
                        }
                    }
                }
            }
        };
    }
    let (vm, layouts, cx) = unsafe { parts(context) };
    let Some((inst, check)) = route.check else {
        return Ok(Some(v));
    };
    // The check is a step of its own, which there may be no budget for.
    if acted && spent(cx) {
        cx.passed = Some(v);
        return Err(Stop::After);
    }
    let plain = match (check, &v) {
        (Check::Null, v) => return Ok(Some(Value::Bool(matches!(v, Value::Null)))),
        (Check::Cast(ty) | Check::Guard(Some(ty)), v) => match ty {
            Ty::Int => matches!(v, Value::Int(_)),
            Ty::Bool => matches!(v, Value::Bool(_)),
            Ty::F32 => matches!(v, Value::F32(_)),
            Ty::F64 => matches!(v, Value::F64(_)),
            Ty::Angle => matches!(v, Value::Degrees(_)),
            Ty::Vec(2) => matches!(v, Value::Vec2(_)),
            Ty::Vec(3) => matches!(v, Value::Vec3(_)),
            Ty::Vec(_) => matches!(v, Value::Vec4(_)),
            Ty::Quat => matches!(v, Value::Quat(_)),
            Ty::Mat4 => matches!(v, Value::Mat4(_)),
            _ => false,
        },
        (Check::Guard(None), _) => false,
    };
    if plain {
        return Ok(Some(v));
    }
    match plainly(vm, layouts, cx, route, inst, std::slice::from_ref(&v)) {
        Ok(v) => Ok(Some(v)),
        Err(why) => {
            let how = if acted { Stop::After } else { Stop::Before };
            cx.passed = acted.then_some(v);
            // The step of the check itself, which is the next one.
            cx.steps += u64::from(acted);
            Err(stop(vm, cx, route, inst, reason_of(why), how))
        }
    }
}
/// Whether the budget is used up.
#[inline]
fn spent(cx: &JitContext) -> bool {
    cx.steps >= cx.step_limit
}
fn reason_of(why: Broken) -> Reason {
    match why {
        Broken::Refused(why) | Broken::Failed(why) | Broken::Fault(why, _) => why,
        Broken::Left => Reason::Invalid,
    }
}

/// Whether the result of a route is a value of type `ty` as it is.
#[inline]
fn takes(route: &Route, ty: Ty) -> bool {
    let wanted = match route.check {
        None => true,
        Some((_, Check::Cast(to))) => to == ty,
        Some((_, Check::Guard(to))) => to == Some(ty),
        Some((_, Check::Null)) => false,
    };
    wanted && route.result == Some((ty, false)) && !matches!(ty, Ty::Any)
}

/// Do what a call of a [`Getter`] does, without the call. `None` when it is any
/// other function, or not the plain case. Then nothing happened.
fn glance(
    vm: &mut Vm,
    code: &NativeCode,
    cx: &mut JitContext,
    route: &Route,
    callee: Handle<Closure>,
    (args, at): (&[Operand], usize),
    hint: &Hint,
) -> Option<Option<Value>> {
    let id = vm.target(callee).filter(|&id| vm.runs_native(id))?;
    let getter = code.getters.get(id.0 as usize)?.as_ref()?;
    vm.set_steps(cx.steps);
    // With what is checked behind it.
    let most = getter.steps[0].max(getter.steps[1]) + 1;
    if args.len() != usize::from(getter.map.is_some())
        || cx.steps.saturating_add(most) > cx.step_limit
    {
        return None;
    }
    let name;
    let key = match args {
        [] => "",
        [Operand::Text(text)] => text,
        [Operand::Value(Ty::Any, _)] if cx.words[at] as i64 != NO_REGISTER => {
            let Value::Text(text) = vm.register(cx.words[at] as usize) else {
                return None;
            };
            name = text.clone();
            name.as_str()
        }
        _ => return None,
    };
    let heap = vm.heap();
    let cell = *heap.closure(callee).ok()?.captures.get(getter.cell)?;
    let &Value::Object(this) = heap.cell(cell).ok()? else {
        return None;
    };
    let fields = heap.object(this).ok()?;
    if fields.variant_tag() != Some(CLASS_TAG | getter.class) || fields.shape().is_some() {
        return None;
    }
    let mut found = &fields.slots().get(getter.slot as usize)?.1;
    let mut way = 0;
    if let Some(ty) = getter.map {
        let &Value::Map(map) = found else {
            return None;
        };
        if !vm.is_signed(found, ty) {
            return None;
        }
        // What it promises holds for as long as it lives.
        if let Some(tag) = map_tag(getter.ty) {
            heap.learn_map(map, tag);
        }
        found = match args {
            [Operand::Text(_)] => heap.hinted_entry(map, key, hint)?,
            _ => heap.entry_near(map, key, hint)?,
        };
        if matches!(found, Value::Null) {
            way = 1;
        }
    }
    let mut words = [0; 16];
    let v = match (found, getter.missing) {
        (Value::Null, None) => Some(Value::Null),
        (Value::Null, Some(word)) => {
            words[0] = word;
            None
        }
        (found, _) if write_plain(found, getter.ty, &mut words, &mut 0) => None,
        _ => return None,
    };
    let v = match v {
        Some(null) => Some(null),
        None if takes(route, getter.ty) => {
            let count = code.layouts.words(getter.ty);
            cx.words[..count].copy_from_slice(&words[..count]);
            None
        }
        None => Some(code.layouts.read(vm, getter.ty, &words, &mut 0).ok()?),
    };
    cx.steps += getter.steps[way];
    if code.counts {
        for &block in &getter.blocks[way] {
            // SAFETY: the counts of all blocks of this program, which `call`
            // keeps while this runs.
            unsafe { *cx.counts.add(block as usize) += 1 };
        }
    }
    Some(v)
}

/// Call a closure whose function is compiled as well, without leaving compiled
/// code. `None` when it is anything else, before anything happened.
///
/// # Safety
///
/// As for [`follow`].
unsafe fn enter(
    context: *mut JitContext,
    route: &Route,
    callee: &Value,
    args: &[Value],
) -> Option<Result<Option<Value>, Stop>> {
    let (vm, layouts, cx) = unsafe { parts(context) };
    let code = unsafe { &*cx.code };
    let &Value::Closure(h) = callee else {
        return None;
    };
    let id = vm.program().called_with(vm.target(h)?, args.len());
    let id = Some(id).filter(|&id| vm.runs_native(id))?;
    let (entry, signature) = code.entries.get(id.0 as usize)?.as_ref()?;
    vm.set_steps(cx.steps);
    if signature.params.len() != args.len()
        || code.out_of_steps(vm, id)
        || signature.math && !vm.has_math()
    {
        return None;
    }
    // Registers take any value, the function may not.
    for (i, arg) in args.iter().enumerate() {
        if signature.params[i] == Ty::Any && vm.admit(id, i, arg).is_err() {
            return None;
        }
    }
    let mut words = [0u64; WORDS];
    let mut at = 0;
    // Values without a type go into registers behind those in use.
    let registers = vm.claim_registers(0);
    let given = args
        .iter()
        .zip(&signature.params)
        .all(|(v, &ty)| layouts.write(vm, v, ty, &mut words, &mut at))
        && signature.captured.iter().enumerate().all(|(i, &ty)| {
            let heap = vm.heap();
            let cell = heap
                .closure(h)
                .ok()
                .and_then(|c| c.captures.get(i).copied());
            match cell.and_then(|cell| heap.cell(cell).ok().cloned()) {
                Some(v) => layouts.write(vm, &v, ty, &mut words, &mut at),
                None => false,
            }
        });
    if !given {
        vm.release_registers(registers);
        return None;
    }
    let depth = cx.depth;
    let mut out = [0u64; WORDS];
    // SAFETY: the entry of a function of this code, given the words of its
    // parameters and room for its result. It has the context to itself.
    let status = unsafe { entry(context, words.as_ptr(), out.as_mut_ptr(), depth) };
    let (vm, layouts, cx) = unsafe { parts(context) };
    vm.release_registers(registers);
    if status != 0 {
        if !vm.leaving() {
            let (reason, site) = code.fault(status, cx);
            cx.raised = Some((reason, Some(site)));
        }
        return Some(Err(Stop::During));
    }
    let Some((ty, nullable)) = signature.result else {
        return Some(Ok(Some(Value::Null)));
    };
    if nullable && out[0] != 0 {
        return Some(Ok(Some(Value::Null)));
    }
    let words = &out[usize::from(nullable)..];
    // Most often it is just what the caller wants.
    if takes(route, ty) && !(route.check.is_some() && spent(cx)) {
        let count = layouts.words(ty);
        cx.words[..count].copy_from_slice(&words[..count]);
        return Some(Ok(None));
    }
    Some(match layouts.read(vm, ty, words, &mut 0) {
        Ok(v) => Ok(Some(v)),
        Err(reason) => {
            cx.failed = Some(reason.clone());
            Err(stop(
                vm,
                cx,
                route,
                route.act.as_ref().map_or(0, |a| a.0),
                reason,
                Stop::During,
            ))
        }
    })
}

/// Whether a function takes what a register holds as its parameter `i`.
pub(crate) unsafe extern "C" fn hidl_rt_admit(
    cx: *mut JitContext,
    target: u32,
    i: u32,
    register: u64,
) -> u64 {
    let (vm, _, cx) = unsafe { parts(cx) };
    let v = match register as i64 {
        NO_REGISTER => Value::Null,
        at => vm.register(at as usize).clone(),
    };
    match vm.admit(FnId(target), i as usize, &v) {
        // One that would be taken as something else has a word of its own.
        Ok(_) => 0,
        Err(reason) => raise(cx, reason),
    }
}

/// Name a host function that is called next.
pub(crate) unsafe extern "C" fn hidl_rt_host(cx: *mut JitContext, host: u32) -> u64 {
    let (vm, _, cx) = unsafe { parts(cx) };
    match vm.name_host(host) {
        Ok(()) => 0,
        Err(reason) => raise(cx, reason),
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
macro_rules! turn {
    ($($name:ident $of:ident($($x:ident),*);)*) => {
        $(
            /// An angle in degrees, as the prelude gives it.
            pub extern "C" fn $name($($x: f64),*) -> f64 {
                hidl_runtime::canonical_f64(libm::$of($($x),*).to_degrees())
            }
        )*
    };
}
turn! {
    hidl_rt_asin asin(x);
    hidl_rt_acos acos(x);
    hidl_rt_atan atan(x);
    hidl_rt_atan2 atan2(y, x);
}
// The same pinned software implementations `core.math` uses.
unary! {
    hidl_rt_sin sin hidl_rt_sinf sinf;
    hidl_rt_cos cos hidl_rt_cosf cosf;
    hidl_rt_tan tan hidl_rt_tanf tanf;
    hidl_rt_exp exp hidl_rt_expf expf;
    hidl_rt_exp2 exp2 hidl_rt_exp2f exp2f;
    hidl_rt_log log hidl_rt_logf logf;
    hidl_rt_log2 log2 hidl_rt_log2f log2f;
    hidl_rt_log10 log10 hidl_rt_log10f log10f;
    hidl_rt_cbrt cbrt hidl_rt_cbrtf cbrtf;
    hidl_rt_round round hidl_rt_roundf roundf;
}
binary! {
    hidl_rt_pow pow hidl_rt_powf powf;
    hidl_rt_hypot hypot hidl_rt_hypotf hypotf;
}
/// The operations on rotations that are mostly trigonometry and branches, by the
/// reference the VM runs. The operands are in the word buffer, one after the
/// other, and the result takes their place.
pub(crate) unsafe extern "C" fn hidl_rt_spatial(cx: *mut JitContext, op: u32) -> u64 {
    // SAFETY: compiled code passes the context of the running call, and this
    // reads and writes nothing else.
    let words = unsafe { &mut (*cx).words };
    let mut at = 0;
    // The lanes of the next operand, which starts at a whole word.
    let mut lanes = |n: usize| {
        let start = at;
        at += n.div_ceil(2);
        let lane = |i: usize| f32::from_bits((words[start + i / 2] >> (32 * (i % 2))) as u32);
        std::array::from_fn::<f32, 4, _>(|i| if i < n { lane(i) } else { 0.0 })
    };
    let xyz = |[x, y, z, _]: [f32; 4]| [x, y, z];
    let xyz0 = |[x, y, z]: [f32; 3]| [x, y, z, 0.0];
    let mut out = [0.0; 16];
    let first = match SpatialOp::ALL[op as usize] {
        SpatialOp::Slerp => reference::slerp(lanes(4), lanes(4), lanes(1)[0]),
        SpatialOp::RotateToward => reference::rotate_toward(lanes(4), lanes(4), lanes(1)[0]),
        SpatialOp::AxisAngle => reference::quat_axis_angle(xyz(lanes(3)), lanes(1)[0]),
        SpatialOp::LookAt => reference::quat_look_at(xyz(lanes(3)), xyz(lanes(3)), xyz(lanes(3))),
        SpatialOp::FromEuler => reference::quat_from_euler(xyz(lanes(3))),
        SpatialOp::ToEuler => xyz0(reference::quat_to_euler(lanes(4))),
        SpatialOp::Perspective => {
            out = reference::mat4_perspective(lanes(1)[0], lanes(1)[0], lanes(1)[0]);
            [out[0], out[1], out[2], out[3]]
        }
        op => unreachable!("{} has code of its own", op.name()),
    };
    out[..4].copy_from_slice(&first);
    for (word, [a, b]) in words.iter_mut().zip(out.as_chunks().0) {
        *word = u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32;
    }
    0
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
        hidl_rt_slots hidl_rt_captured hidl_rt_buffer hidl_rt_buffer_fault hidl_rt_buffer_new
        hidl_rt_load_slot hidl_rt_store_slot hidl_rt_load_global hidl_rt_store_global
        hidl_rt_list hidl_rt_list_get hidl_rt_list_set hidl_rt_list_push hidl_rt_list_pop
        hidl_rt_list_new hidl_rt_list_copy hidl_rt_load_field hidl_rt_record
        hidl_rt_make
        hidl_rt_exit
        hidl_rt_window hidl_rt_release hidl_rt_move hidl_rt_waits hidl_rt_dynamic
        hidl_rt_route hidl_rt_touch hidl_rt_host hidl_rt_admit
        hidl_rt_call hidl_rt_rem hidl_rt_remf hidl_rt_cmp_int hidl_rt_spatial
        hidl_rt_sin hidl_rt_sinf hidl_rt_cos hidl_rt_cosf hidl_rt_tan hidl_rt_tanf
        hidl_rt_asin hidl_rt_acos hidl_rt_atan
        hidl_rt_exp hidl_rt_expf hidl_rt_exp2 hidl_rt_exp2f hidl_rt_log hidl_rt_logf
        hidl_rt_log2 hidl_rt_log2f hidl_rt_log10 hidl_rt_log10f hidl_rt_cbrt hidl_rt_cbrtf
        hidl_rt_round hidl_rt_roundf hidl_rt_atan2 hidl_rt_pow hidl_rt_powf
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
    fn counts(&self) -> bool {
        self.code.counts
    }
    fn makes(&self) -> &[(FnId, u32)] {
        &self.code.makes
    }
    fn joins(&self) -> &[(FnId, u32)] {
        &self.code.places
    }
    fn join(&self, vm: &mut Vm, join: usize, base: usize) -> NativeOutcome {
        self.code.join(vm, join, base)
    }
    fn call_hooks(&self, vm: &mut Vm, calls: &mut HookCalls<'_>) -> Option<NativeOutcome> {
        self.code.call_hooks(vm, calls)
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
