#![doc = include_str!("../../../../../docs/agent/runtime/vm.md")]
pub mod closed;
mod collections;
pub use collections::sum;
mod apart;
mod concurrency;
mod failures;
mod paused;
pub use concurrency::TaskEnds;
mod known_tasks;
mod outside;
pub use outside::{Came, Outside, Reach, Waiter};
mod counters;
#[cfg(feature = "debugger")]
pub mod debug;
pub use counters::{FunctionCount, HeldCounts, LineCount, block_offsets};
#[cfg(feature = "bindings")]
pub mod checkpoint;
#[cfg(feature = "bindings")]
pub use checkpoint::Checkpoint;
mod gameplay;
pub mod hooks;
mod math;
pub(crate) mod measures;
pub mod native;
mod reach;
pub use native::{Broken, NativeCompiler, NativeOutcome, NativeTier, Stop};
pub use measures::UnitContext;
mod ops;
mod sides;
pub mod routes;
pub mod spatial;
mod typed;
pub use typed::CLASS_TAG;
mod timers;
mod tasks;
mod unheard;
pub use timers::TimerDelay;
mod recovery;
mod reason;
pub mod reload;
pub use hidl_compiler::mir::Type as PatchType;
pub use recovery::{ActionError, FrameView};
#[cfg(feature = "bindings")]
mod host;
use crate::pool::WorkerSetup;
use crate::{Closure, ClosureData, Coroutine, CoroutineData, Handle, Heap, StopFlag, Text, Trap, Value};
use hidl_compiler::{
    Profile, Program, Site,
    bytecode::{Code, Edge, Entry, Reg},
    mir::{FnId, Global, Op, Source, TrapKind, Type},
};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
};

const VARIANT_KEY_NAMES: [&str; 16] = [
    "$hidl.0", "$hidl.1", "$hidl.2", "$hidl.3", "$hidl.4", "$hidl.5", "$hidl.6", "$hidl.7",
    "$hidl.8", "$hidl.9", "$hidl.10", "$hidl.11", "$hidl.12", "$hidl.13", "$hidl.14", "$hidl.15",
];

type Result<T> = std::result::Result<T, Reason>;

/// Every code that [`Reason::code`] gives.
pub const CODES: [&str; 13] = [
    "V001", "V002", "V003", "V004", "V005", "V006", "V007", "V008", "V009", "V010", "V011", GIVEN_WRONG, hidl_compiler::tests::NOT_SO,
];
/// The code for a value that a function doesn't take because of a rule. That is the mistake of whoever called it.
const GIVEN_WRONG: &str = "V012";

/// The one NaN of each width that arithmetic produces, whatever the CPU does.
mod canonical {
    pub use crate::{canonical_f32 as F32, canonical_f64 as F64};
}

/// Clone a register, reading scalar variants field by field. A register was
/// usually just written as a tag byte and a payload word; a whole-value
/// 16-byte load of it cannot be store-forwarded and stalls the pipeline.
#[inline(always)]
fn scalar_clone(v: &Value) -> Value {
    match *v {
        Value::Int(x) => Value::Int(x),
        Value::Bool(b) => Value::Bool(b),
        Value::F32(x) => Value::F32(x),
        Value::F64(x) => Value::F64(x),
        Value::Vec2(v) => Value::Vec2(v),
        Value::Vec3(v) => Value::Vec3(v),
        Value::Null => Value::Null,
        ref other => other.clone(),
    }
}
type Host<T> = std::result::Result<T, Trap>;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub depth: usize,
    pub steps: u64,
    pub registers: usize,
    pub heap_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: 65_536,
            steps: 100_000_000,
            registers: 1 << 20,
            heap_bytes: 64 << 20,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    Zero(i64, i64),
    Boundary {
        expected: Type,
        actual: Type,
    },
    /// An object of one class where one of another is wanted.
    Object {
        wanted: String,
        given: String,
    },
    /// A value that can't become a struct, and why.
    Struct {
        wanted: String,
        why: String,
    },
    /// A value a field of an instance can not have.
    Field {
        class: String,
        field: String,
        /// The types as a script writes them.
        declared: String,
        given: String,
        expected: Type,
        actual: Type,
    },
    Invalid,
    /// The same, with a sentence that names the values.
    Unfit(String),
    Bounds {
        index: i64,
        length: usize,
    },
    Member(String),
    /// The same for an object it is known of what it has, or a name of it that can only be read.
    Missing {
        name: String,
        message: String,
    },
    Stale,
    Steps(u64),
    Depth(usize),
    Registers,
    Heap,
    Cancelled,
    Uninitialized,
    FunctionRemoved,
    /// A class, struct, enum or case went in a reload while the function waited, or a case holds something else.
    Overtaken,
    /// What the task did, if that is known.
    FailedAwait(crate::TaskFailure),
    /// A script said so with `throw`.
    Thrown(Box<crate::Failure>),
    #[cfg(feature = "bindings")]
    Host {
        name: &'static str,
        route: crate::bindings::Kind,
        error: crate::bindings::Error,
    },
    Explicit(TrapKind),
}
/// What a failure that a `try` takes means for the run.
enum Taken {
    /// It goes on in the `try`.
    Now,
    /// It pauses first, see [`Vm::stop_at_caught`].
    #[cfg(feature = "debugger")]
    AfterPause,
}
impl Reason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Zero(..) | Self::Explicit(TrapKind::ZeroDivisor) => "V001",
            Self::Invalid
            | Self::Unfit(_)
            | Self::Boundary { .. }
            | Self::Object { .. }
            | Self::Struct { .. }
            | Self::Field { .. }
            | Self::Explicit(TrapKind::TypeCheck | TrapKind::Said(_)) => "V002",
            Self::Bounds { .. } | Self::Explicit(TrapKind::Index) => "V003",
            Self::Member(_) | Self::Missing { .. } | Self::Explicit(TrapKind::Member) => "V004",
            Self::Stale => "V005",
            Self::Steps(_) | Self::Depth(_) | Self::Registers | Self::Heap | Self::Cancelled => {
                "V006"
            }
            Self::FailedAwait(_) => "V007",
            #[cfg(feature = "bindings")]
            Self::Host { .. } => "V007",
            Self::Uninitialized => "V008",
            Self::FunctionRemoved | Self::Overtaken => "V009",
            // One that was passed on keeps its own.
            Self::Thrown(failure) => {
                let own = CODES.iter().find(|code| **code == failure.code);
                own.copied().unwrap_or("V010")
            }
        }
    }
}
impl From<Trap> for Reason {
    fn from(err: Trap) -> Self {
        match err {
            Trap::StaleHandle => Self::Stale,
            Trap::HeapLimit | Trap::IdentityExhausted => Self::Heap,
            _ => Self::Invalid,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub function: FnId,
    pub version: u32,
    pub pc: u32,
    pub base: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub reason: Reason,
    pub site: Site,
    pub line: usize,
    /// Host entry first, original instruction last.
    pub trace: Vec<Frame>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ready,
    Paused,
    PendingTick,
}
#[derive(Clone)]
struct Suspension {
    program: Arc<Program>,
    handle: Handle<Coroutine>,
    waiting: Handle<Coroutine>,
    /// Where it stands among the timers, if it waits for a time.
    timer: Option<timers::Place>,
    /// The task it belongs to, if its call was started as one.
    apart: Option<crate::TaskId>,
    /// None if nothing but the time or the task itself is waited for.
    frames: Vec<Frame>,
    handlers: Vec<Handler>,
}
/// An active `try` handler: the frame that installed it, the `TryEnter`
/// instruction and its result register. Unwinding resumes at the branch
/// after `TryEnter` with the register set to false.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Handler {
    frame: u32,
    pc: u32,
    dst: Reg,
}
/// Optional operation counts. Compiled out of normal and timing builds.
#[cfg(feature = "vm-stats")]
#[derive(Default, Debug, Clone, Copy)]
pub struct VmStats {
    pub steps: u64,
    pub frames: u64,
    pub registers: u64,
    pub reads: u64,
    pub probes: u64,
    pub hint_hits: u64,
    pub branches: u64,
    pub direct_branches: u64,
    pub bool_checks: u64,
    pub integer_ops: u64,
    pub lists: u64,
    pub list_capacity: u64,
    pub sweeps: u64,
    pub survivors: u64,
    pub reclaimed: u64,
}
/// Inline field lookups now go through [`crate::IcSlot`].

pub struct Vm {
    #[cfg(feature = "debugger")]
    debug_fuel: Option<u8>,
    /// See [`Self::last_steps`].
    is_last: bool,
    #[cfg(feature = "debugger")]
    debug: debug::Debug,
    #[cfg(feature = "vm-stats")]
    stats: VmStats,
    last_collection: Option<crate::Collection>,
    program: Arc<Program>,
    current: Option<Arc<Program>>,
    /// A program from before a reload, and whether what has a number in it has the same one in `program`.
    numbered: Option<(Arc<Program>, bool)>,
    migrating: bool,
    limits: Limits,
    pub unit_context: UnitContext,
    heap: Heap,
    globals: Vec<Option<Value>>,
    /// Where instances have the table of their hooks.
    lifecycle: routes::Hint,
    contracts: std::cell::RefCell<std::collections::BTreeMap<u32, (Value, Type)>>,
    /// Some of `contracts`, by slot modulo the size. A collection that lives
    /// never gets another type, so only a change of all of them clears it.
    signed: [std::cell::Cell<Option<(crate::arena::Key, Type)>>; 32],
    /// Shared with the checkpoints until there is another one.
    functions: Rc<Vec<Option<Handle<Closure>>>>,
    initializer_bits: Box<[bool]>,
    variant_keys: [Text; 16],
    /// Interned identity of each enum case, by its tag.
    variant_names: Vec<Option<Text>>,
    native: native::NativeSlot,
    /// The texts that each function writes out, by the place in its code. None as long as it hasn't needed one.
    literals: Vec<Vec<Option<Text>>>,
    field_positions: Box<[usize]>,
    field_ic: Box<[crate::IcSlot]>,
    frames: Vec<Frame>,
    regs: Vec<Value>,
    scratch: Vec<Value>,
    suspended: Vec<Suspension>,
    /// Where a suspension was last, by the slot of its handle. Only a guess.
    suspended_at: Vec<u32>,
    timer_frames: u64,
    timer_nanos: u64,
    frame_timers: timers::Queue,
    duration_timers: timers::Queue,
    timer_seq: u64,
    initialized: usize,
    status: Status,
    steps: u64,
    cancel: Arc<StopFlag>,
    /// How many young slots the heap had when the call began that runs now.
    made_before: usize,
    /// How often something has run.
    runs: u64,
    fault: Option<Fault>,
    /// Fields that couldn't be given to the objects that were there.
    forgotten: hidl_compiler::bytecode::Forgotten,
    /// Objects made by functions from before a reload, until they get what their classes have gained since.
    late: Vec<reload::Late>,
    /// What those didn't get, for [`Self::take_missed`], and what was told since the last reload.
    missed: Vec<reload::Missed>,
    told: std::collections::BTreeSet<(String, Option<String>)>,
    patch: Option<(Reg, Type)>,
    deferred_entry: Option<(FnId, Vec<Value>)>,
    #[cfg(feature = "bindings")]
    pub bindings: crate::bindings::Bindings,
    #[cfg(feature = "bindings")]
    hosts: host::Functions,
    core: Option<crate::Root<crate::Object>>,
    /// What of the library is in the `core` of a worker.
    #[cfg(feature = "bindings")]
    library: Arc<[crate::bindings::Export]>,
    /// What a worker does before it runs anything of this machine.
    worker_setup: Option<WorkerSetup>,
    /// Who knows what came from outside.
    outside: Option<Outside>,
    logs: Vec<String>,
    counters: Option<Box<counters::Counters>>,
    handlers: Vec<Handler>,
    /// Where calls begin among the frames that are tasks of their own, the outermost first.
    marks: Vec<apart::Mark>,
    /// What the handler that runs next was given, until its `Caught` makes an object of it.
    caught: Option<(Reason, Site)>,
    concurrency: concurrency::ConcurrencyState,
}
/// Everything a machine gets to by itself.
macro_rules! roots {
    ($vm:expr) => {
        // A paused frame still owns all its registers, including caller
        // temporaries. Every suspended stack is a traced coroutine slab row.
        $vm.regs
            .iter()
            .chain(&$vm.scratch)
            .chain($vm.deferred_entry.iter().flat_map(|(_, args)| args))
            .cloned()
            .chain($vm.globals.iter().flatten().cloned())
            .chain($vm.functions.iter().flatten().copied().map(Value::Closure))
            .chain(
                $vm.suspended
                    .iter()
                    .flat_map(|s| [Value::Coroutine(s.handle), Value::Coroutine(s.waiting)]),
            )
            .chain($vm.late.iter().map(reload::Late::root))
            .chain($vm.concurrency.calls.roots())
            .chain($vm.marks.iter().map(apart::Mark::root))
    };
}
impl Vm {
    pub fn load(program: Program) -> Host<Self> {
        Self::with_limits(program, Limits::default())
    }
    pub fn with_limits(program: Program, limits: Limits) -> Host<Self> {
        Self::from_shared(Arc::new(program), limits)
    }
    /// Share verified bytecode across isolated worlds and worker threads.
    /// No heap, globals, capabilities, cancellation state or caches are shared.
    pub fn from_shared(program: Arc<Program>, limits: Limits) -> Host<Self> {
        let names = Arc::new(crate::TypeNames::of(&program));
        Self::with_names(program, names, limits)
    }
    /// `names` are the type names of `program`.
    fn with_names(program: Arc<Program>, names: Arc<crate::TypeNames>, limits: Limits) -> Host<Self> {
        if program.error().is_some() {
            return Err(Trap::InvalidProgram);
        }
        let literals = vec![vec![]; program.bytecode().len()];
        let initializer_bits = Self::initializer_bits(&program);
        let variant_keys = std::array::from_fn(|i| Text::from(VARIANT_KEY_NAMES[i]));
        let mut heap = Heap::with_limit(limits.heap_bytes)?;
        heap.managed = true;
        let mut vm = Self {
            #[cfg(feature = "debugger")]
            debug_fuel: None,
            is_last: false,
            #[cfg(feature = "debugger")]
            debug: Default::default(),
            #[cfg(feature = "vm-stats")]
            stats: VmStats::default(),
            last_collection: None,
            lifecycle: Default::default(),
            contracts: Default::default(),
            signed: Default::default(),
            globals: vec![None; program.global_count()],
            functions: Rc::new(vec![None; program.function_count()]),
            initializer_bits,
            variant_keys,
            variant_names: Vec::new(),
            native: Default::default(),
            current: None,
            numbered: None,
            migrating: false,
            field_positions: vec![0; program.member_sites()].into_boxed_slice(),
            field_ic: vec![crate::IcSlot::new(); program.member_sites()].into_boxed_slice(),
            heap,
            limits,
            unit_context: UnitContext::default(),
            program,
            literals,
            frames: vec![],
            regs: vec![],
            scratch: vec![],
            suspended: vec![],
            suspended_at: vec![],
            timer_frames: 0,
            timer_nanos: 0,
            frame_timers: timers::Queue::default(),
            duration_timers: timers::Queue::default(),
            timer_seq: 0,
            initialized: 0,
            status: Status::Ready,
            steps: 0,
            cancel: Arc::default(),
            made_before: 0,
            runs: 0,
            fault: None,
            forgotten: Default::default(),
            late: vec![],
            missed: vec![],
            told: Default::default(),
            patch: None,
            deferred_entry: None,
            #[cfg(feature = "bindings")]
            bindings: Default::default(),
            #[cfg(feature = "bindings")]
            hosts: Default::default(),
            core: None,
            #[cfg(feature = "bindings")]
            library: Arc::new([]),
            worker_setup: None,
            outside: None,
            logs: vec![],
            counters: None,
            handlers: vec![],
            marks: vec![],
            caught: None,
            concurrency: concurrency::ConcurrencyState::default(),
        };
        vm.heap.set_flag(vm.cancel.clone());
        vm.heap.set_type_names(names);
        Ok(vm)
    }
    fn initializer_bits(program: &Program) -> Box<[bool]> {
        let mut bits = vec![false; program.mir().functions.len()];
        for &id in &program.mir().initializers {
            if let Some(slot) = bits.get_mut(id.0 as usize) {
                *slot = true;
            }
        }
        bits.into_boxed_slice()
    }
    #[inline]
    pub(super) fn is_initializer(&self, id: FnId) -> bool {
        self.initializer_bits
            .get(id.0 as usize)
            .copied()
            .unwrap_or(false)
    }
    /// Makes the texts that `id` writes out.
    #[cold]
    fn write_out(&mut self, id: FnId) {
        let texts = self.program.bytecode()[id.0 as usize].code.iter().map(|code| match code {
            Code::Text(_, s) => Some(Text::from(s.as_str())),
            _ => None,
        });
        self.literals[id.0 as usize] = texts.collect();
    }
    fn switch(&mut self, program: Arc<Program>) {
        self.literals = vec![vec![]; program.bytecode().len()];
        self.initializer_bits = Self::initializer_bits(&program);
        self.variant_names.clear();
        self.heap.state.cases.clear();
        self.field_positions = vec![0; program.member_sites()].into_boxed_slice();
        self.field_ic = vec![crate::IcSlot::new(); program.member_sites()].into_boxed_slice();
        self.program = program;
        #[cfg(feature = "bindings")]
        self.hosts.renumber();
    }
    fn return_current(&mut self) {
        if let Some(current) = self.current.take() {
            self.switch(current);
        }
    }
    pub fn program(&self) -> &Program {
        &self.program
    }
    /// Shared `Arc<Program>` handle used by worker isolates and checkpoints.
    pub fn shared_program(&self) -> &Arc<Program> {
        &self.program
    }
    /// Aggregate inline cache hit/miss statistics across dynamic member sites.
    pub fn ic_stats(&self) -> crate::IcStats {
        crate::IcStats::from_slots(&self.field_ic)
    }
    #[cfg(feature = "vm-stats")]
    pub fn take_stats(&mut self) -> VmStats {
        std::mem::take(&mut self.stats)
    }
    #[inline]
    pub fn heap(&self) -> &Heap {
        &self.heap
    }
    #[inline]
    pub fn heap_mut(&mut self) -> &mut Heap {
        &mut self.heap
    }
    #[cfg(feature = "bindings")]
    pub fn bindings(&self) -> &crate::bindings::Bindings {
        &self.bindings
    }
    #[cfg(feature = "bindings")]
    pub fn bindings_mut(&mut self) -> &mut crate::bindings::Bindings {
        &mut self.bindings
    }
    pub fn global(&self, id: Global) -> Host<&Value> {
        self.program
            .mir()
            .globals
            .get(id)
            .ok_or(Trap::OutOfBounds)?;
        let v = self
            .globals
            .get(self.program.global_slot(id))
            .and_then(Option::as_ref)
            .ok_or(Trap::OutOfBounds)?;
        self.heap.validate(v)?;
        Ok(v)
    }
    /// Replaces the value of a module global slot (used by DAP `setVariable`).
    pub fn set_global(&mut self, id: Global, value: Value) -> Host<()> {
        let globals = &self.program.mir().globals;
        let mutable = globals.get(id).ok_or(Trap::OutOfBounds)?.mutable;
        self.heap.validate(&value)?;
        let slot = self
            .globals
            .get_mut(self.program.global_slot(id))
            .ok_or(Trap::OutOfBounds)?;
        *slot = Some(value);
        if !mutable {
            // Compiled code took its first value for the only one.
            self.remove_native();
        }
        Ok(())
    }
    #[inline]
    pub fn steps(&self) -> u64 {
        self.steps
    }
    /// What ends the script from another thread.
    pub fn cancellation(&self) -> Arc<StopFlag> {
        self.cancel.clone()
    }
    pub fn status(&self) -> Status {
        self.status
    }
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }
    pub fn registers(&self, index: usize) -> Option<&[Value]> {
        let f = self.frames.get(index)?;
        self.regs
            .get(f.base..f.base + self.program.entry(f.function)?.registers)
    }
    /// Replaces the value of an active frame register (used by DAP `setVariable`).
    pub fn set_frame_register(&mut self, index: usize, reg: usize, value: Value) -> Host<()> {
        let f = self.frames.get(index).ok_or(Trap::OutOfBounds)?;
        let count = self
            .program
            .entry(f.function)
            .ok_or(Trap::OutOfBounds)?
            .registers;
        if reg >= count {
            return Err(Trap::OutOfBounds);
        }
        self.heap.validate(&value)?;
        let slot = self.regs.get_mut(f.base + reg).ok_or(Trap::OutOfBounds)?;
        *slot = value;
        Ok(())
    }
    pub fn fault(&self) -> Option<&Fault> {
        self.fault.as_ref()
    }
    pub fn logs(&self) -> &[String] {
        &self.logs
    }
    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }
    /// Drain what scripts printed (`core.print`, `core.println`,
    /// `core.log.*`). The VM never writes to stdout itself.
    pub fn take_output(&mut self) -> String {
        self.heap.take_output()
    }
    pub fn last_collection(&self) -> Option<crate::Collection> {
        self.last_collection
    }
    /// The program ends soon. All that is called from now on together runs `steps` instructions at the most, also in
    /// Release, where nothing else has a limit.
    pub fn last_steps(&mut self, steps: u64) {
        self.remove_native();
        self.is_last = true;
        self.steps = 0;
        self.limits.steps = steps;
    }
    #[inline]
    pub fn finish_tick(&mut self) -> Host<()> {
        if !self.late.is_empty() && self.status == Status::Ready {
            self.renew_late()?;
        }
        if self.heap.collection_due() {
            self.collect()?;
        } else {
            self.heap.state.nursery.clear();
            self.last_collection = None;
        }
        // In every tick, or going back in time would end up with another one.
        self.heap.set_soft_limit();
        if self.status == Status::PendingTick {
            self.status = Status::Paused;
        }
        if self.status == Status::Paused {
            return Err(Trap::Fault);
        }
        self.steps = 0;
        Ok(())
    }
    /// In the middle of a call, at the end of a loop: lets go of what the call has made and has no more. Only where no
    /// compiled code is below, as every value is in a register then.
    #[cold]
    #[inline(never)]
    fn tidy(&mut self) -> Host<()> {
        self.heap.collect_since(self.made_before, roots!(self))?;
        let heap = &self.heap;
        self.contracts.get_mut().retain(|_, (value, _)| heap.validate(value).is_ok());
        Ok(())
    }
    fn collect(&mut self) -> Host<()> {
        let mut pruned = Vec::new();
        let before = self.suspended.len();
        self.suspended.retain(|s| {
            let live =
                self.heap.coroutine(s.handle).is_ok() && self.heap.coroutine(s.waiting).is_ok();
            if !live {
                pruned.extend(s.timer);
            }
            live
        });
        if self.suspended.len() < before {
            self.suspensions_moved();
        }
        for timer in pruned {
            self.leave_timers(timer);
        }
        // In the same steps, as a large game has as many contracts as it has lists.
        let contracts = self.contracts.get_mut();
        self.last_collection = self.heap.collect_due(|| roots!(self), |slot| drop(contracts.remove(&slot)))?;
        if self.last_collection.is_some() {
            self.forget_results();
        }
        #[cfg(feature = "vm-stats")]
        if let Some(gc) = self.last_collection {
            self.stats.sweeps += 1;
            self.stats.survivors += gc.survivors as u64;
            self.stats.reclaimed += gc.reclaimed as u64;
        }
        Ok(())
    }
    /// The host may discard an entry while a Dev pause is pending.
    /// Debugger actions require a fully paused session.
    pub fn abandon(&mut self) {
        if self.status == Status::Ready {
            return;
        }
        self.log_fault();
        self.give_up_marks();
        self.give_up_call();
        self.clear_entry();
    }
    fn clear_entry(&mut self) {
        self.give_up_marks();
        self.return_current();
        self.patch = None;
        self.deferred_entry = None;
        self.frames.clear();
        self.handlers.clear();
        self.caught = None;
        #[cfg(feature = "debugger")]
        {
            self.debug.failing = None;
        }
        self.regs.clear();
        self.status = Status::Ready;
    }
    /// Go on after a call that failed and does not matter.
    pub fn forget_fault(&mut self) {
        self.clear_entry();
        self.fault = None;
    }
    fn ready(&mut self) -> Host<()> {
        if self.status != Status::Ready {
            return Err(Trap::Busy);
        }
        self.fault = None;
        if !self.late.is_empty() {
            self.renew_late()?;
        }
        self.made_before = self.heap.state.nursery.len();
        self.runs = self.runs.wrapping_add(1);
        Ok(())
    }
    /// Another number whenever something of the program has run, a call as well as what went on after a wait. Whoever shows values
    /// of the program looks at them again then.
    pub fn runs(&self) -> u64 {
        self.runs
    }
    fn use_flag(&mut self, flag: Arc<StopFlag>) {
        self.heap.set_flag(flag.clone());
        self.cancel = flag;
    }
    /// Runs each module initializer once in dependency order. Faults are
    /// observable even when an entry returns null under the profile policy.
    pub fn initialize(&mut self) -> Host<Value> {
        self.ready()?;
        while let Some(&id) = self.program.mir().initializers.get(self.initialized) {
            // Nobody goes on with what stands outside of a function.
            let could = self.set_can_wait(false);
            let value = self.enter(id, &[], None);
            self.set_can_wait(could);
            let value = value?;
            if self.fault.is_some() {
                return Ok(value);
            }
            self.initialized += 1;
        }
        Ok(Value::Null)
    }
    pub fn call(&mut self, id: FnId, args: &[Value]) -> Host<Value> {
        if self.initialized < self.program.mir().initializers.len() {
            if self.status != Status::Ready {
                return Err(Trap::Busy);
            }
            let result = self.initialize();
            if self.status != Status::Ready {
                self.deferred_entry = Some((id, args.to_vec()));
            }
            if self.fault.is_some() || result.is_err() {
                return result;
            }
        }
        self.ready()?;
        if self.is_initializer(id)
            || self
                .program
                .mir()
                .functions
                .get(id)
                .is_none_or(|f| f.parent.is_some())
        {
            return Err(Trap::OutOfBounds);
        }
        self.enter(id, args, None)
    }
    /// [`call`](Self::call) for a function that stands alone, such as a test. A module whose values can't be made
    /// here, as those that come from a running game, only counts if the function needs them.
    pub fn call_alone(&mut self, id: FnId, args: &[Value]) -> Host<Value> {
        self.initialize_alone(id)?;
        self.call(id, args)
    }
    /// Makes the values of the modules as [`call_alone`](Self::call_alone) does, without the call.
    pub fn initialize_alone(&mut self, id: FnId) -> Host<Value> {
        let program = self.program.clone();
        let needed = reach::initializers(program.mir(), id);
        loop {
            let result = self.initialize();
            let Some(own) = program.mir().initializers.get(self.initialized) else { return result };
            if self.fault.is_none() || needed.contains(own) {
                return result;
            }
            self.forget_fault();
            self.initialized += 1;
        }
    }
    /// Invoke an initialized script closure, including its captured cells.
    /// Hosts may retain a closure in a global object or an explicit heap root.
    pub fn call_closure(&mut self, h: Handle<Closure>, args: &[Value]) -> Host<Value> {
        self.ready()?;
        if self.initialized != self.program.mir().initializers.len() {
            return Err(Trap::Busy);
        }
        let closure = self.heap.closure(h)?;
        if closure.function == ClosureData::BOUND_HOST {
            return self.call_bound_entry(h, args);
        }
        let id = self
            .program
            .dispatch(closure.function)
            .ok_or(Trap::FunctionRemoved)?;
        let program = self.program.mir();
        if self.is_initializer(id)
            || program
                .functions
                .get(id)
                .is_none_or(|f| f.captures.len() != closure.captures.len())
        {
            return Err(Trap::OutOfBounds);
        }
        self.enter(id, args, Some(h))
    }
    fn enter(&mut self, id: FnId, args: &[Value], closure: Option<Handle<Closure>>) -> Host<Value> {
        let id = self.program.called_with(id, args.len());
        let done = match self.native_ready(id) {
            true => self.call_native(id, args, closure),
            false => None,
        };
        if let Some(native::Entered::Value(v)) = done {
            return Ok(v);
        }
        let program = self.program.clone();
        let entry = program.entry(id).ok_or(Trap::OutOfBounds)?;
        if let Some(done) = done {
            return match done {
                native::Entered::Value(v) => Ok(v),
                native::Entered::Fault(reason) => {
                    let site = self.native.site.take().unwrap_or(entry.debug_info[0]);
                    self.record(reason, site)
                }
                native::Entered::Left => self.go_on_left(),
                native::Entered::Frame => unreachable!("the tier pushes no frame"),
            };
        }
        if let Err(e) = self.push(id, entry) {
            return self.fail_at_entry(id, e);
        }
        if args.len() != entry.params.len() {
            return self.record(Reason::Invalid, entry.debug_info[0]);
        }
        for ((value, &ty), &r) in args.iter().zip(&entry.params).zip(&entry.inputs) {
            let wider = typed::widened(value, ty);
            if wider.is_none()
                && let Err(e) = self.guard(value, ty)
            {
                return self.record(e, entry.debug_info[0]);
            }
            self.regs[r as usize] = wider.unwrap_or_else(|| value.clone());
        }
        if let Some(h) = closure {
            let cells = &self.heap.closure(h)?.captures;
            for ((&cell, &expected), &reg) in cells
                .iter()
                .zip(&program.mir().functions[id].captures)
                .zip(&entry.inputs[entry.params.len()..])
            {
                let ty = program.mir().cells[expected].ty;
                if let Err(e) = self
                    .heap
                    .cell(cell)
                    .map_err(Reason::from)
                    .and_then(|v| self.guard(v, ty))
                {
                    return self.record(e, entry.debug_info[0]);
                }
                self.regs[reg as usize] = Value::Cell(cell);
            }
        }
        self.run(&program)
    }
    /// Go on with the frames that compiled code left behind at the end of a call.
    fn go_on_left(&mut self) -> Host<Value> {
        let program = self.program.clone();
        match self.take_over(&program) {
            Some(end) => end,
            None => self.run(&program),
        }
    }
    /// [`Self::call_closure`] for a bound host method: no script frame exists,
    /// so a failure is recorded at the start of the program.
    fn call_bound_entry(&mut self, h: Handle<Closure>, args: &[Value]) -> Host<Value> {
        match self.call_bound(h, args) {
            Ok(value) => Ok(value),
            Err(reason) => {
                let Some(function) = self.program.mir().functions.values().next() else {
                    return Err(Trap::InvalidProgram);
                };
                let site = Site {
                    file: function.source.0 as usize,
                    span: function.span,
                };
                self.record(reason, site)
            }
        }
    }
    fn push(&mut self, id: FnId, entry: &Entry) -> Result<()> {
        if self.depth() >= self.limits.depth {
            return Err(Reason::Depth(self.limits.depth));
        }
        let base = self.regs.len();
        let next = base
            .checked_add(entry.registers)
            .filter(|&n| n <= self.limits.registers)
            .ok_or(Reason::Registers)?;
        self.frames.try_reserve(1).map_err(|_| Reason::Registers)?;
        self.regs
            .try_reserve(entry.registers)
            .map_err(|_| Reason::Registers)?;
        // Not `resize`, which clones the value for every register: that call is a
        // quarter of the cost of a small function.
        self.regs.resize_with(next, || Value::Null);
        #[cfg(feature = "vm-stats")]
        {
            self.stats.frames += 1;
            self.stats.registers += entry.registers as u64;
        }
        self.frames.push(Frame {
            function: id,
            version: entry.version,
            pc: 0,
            base,
        });
        Ok(())
    }
    fn fail_at_entry(&mut self, id: FnId, err: Reason) -> Host<Value> {
        let function = &self.program.mir().functions[id];
        self.record(
            err,
            Site {
                file: function.source.0 as usize,
                span: function.span,
            },
        )
    }
    fn fail(&mut self, err: Reason) -> Host<Value> {
        if self.native.nested > 0 {
            return self.leave_run(native::Next::Fail(err));
        }
        let site = self.failed_at(&self.program.clone(), &err);
        let here = self.frames.last().unwrap();
        if self.program.profile() != Profile::Release
            && !matches!(err, Reason::Steps(_) | Reason::Cancelled | Reason::Overtaken)
        {
            self.patch = self.expression_result(here);
        }
        self.record(err, site)
    }
    fn record(&mut self, reason: Reason, site: Site) -> Host<Value> {
        if self.native.nested > 0 {
            // Refused at the entry: the caller reports it, as for any call.
            self.frames.clear();
            self.regs.clear();
            return self.leave_run(native::Next::Fail(reason));
        }
        let (site, line) = self.placed(&reason, site);
        self.fault = Some(Fault {
            reason,
            site,
            line,
            trace: self.frames.clone(),
        });
        self.give_up_marks();
        if self.native.nested > 0 {
            // Compiled code called this; it unwinds and hands the fault on.
            self.patch = None;
            return Ok(Value::Null);
        }
        match self.program.profile() {
            #[cfg(feature = "debugger")]
            _ if self.debug.holds => {
                self.status = Status::Paused;
                Err(Trap::Fault)
            }
            Profile::Debug => {
                self.status = Status::Paused;
                Err(Trap::Fault)
            }
            Profile::Dev => {
                self.status = Status::PendingTick;
                Ok(Value::Null)
            }
            Profile::Release => {
                self.log_fault();
                self.clear_entry();
                Ok(Value::Null)
            }
        }
    }
    /// The host supplies this token to a script as an unresolved awaitable.
    pub fn pending(&mut self) -> Host<Value> {
        self.heap.alloc_token().map(Value::Coroutine)
    }
    pub fn waiting_on(&self, h: Handle<Coroutine>) -> Option<Handle<Coroutine>> {
        Some(self.suspended[self.suspension(h)?].waiting)
    }
    /// The place of a suspension. A game may have thousands of them.
    fn suspension(&self, h: Handle<Coroutine>) -> Option<usize> {
        self.suspension_with(h, |s| s.handle == h)
    }
    /// The place of the suspension that `h` belongs to, as its own handle or as what it waits for.
    fn suspension_with(&self, h: Handle<Coroutine>, is: impl Fn(&Suspension) -> bool) -> Option<usize> {
        let guess = self.suspended_at.get(h.key.slot as usize);
        let guess = guess.map(|&n| n as usize).filter(|&n| self.suspended.get(n).is_some_and(&is));
        guess.or_else(|| self.suspended.iter().position(is))
    }
    /// Whether a routine that waits comes from before a reload.
    pub fn is_outdated(&self, h: Handle<Coroutine>) -> bool {
        let suspension = self.suspension(h).map(|n| &self.suspended[n]);
        suspension.is_some_and(|s| !Arc::ptr_eq(&s.program, &self.program))
    }
    fn suspension_moved(&mut self, to: usize) {
        let Some(moved) = self.suspended.get(to) else {
            return;
        };
        // Its own handle comes last, as that is asked for most often if something waits for another coroutine.
        for slot in [moved.waiting, moved.handle].map(|handle| handle.key.slot as usize) {
            if self.suspended_at.len() <= slot {
                self.suspended_at.resize(slot + 1, 0);
            }
            self.suspended_at[slot] = to as u32;
        }
    }
    /// Many of them have another place.
    fn suspensions_moved(&mut self) {
        for at in 0..self.suspended.len() {
            self.suspension_moved(at);
        }
    }
    /// How many frames wait with an entry that suspended.
    pub fn suspended_depth(&self, h: Handle<Coroutine>) -> Option<usize> {
        Some(self.suspended[self.suspension(h)?].frames.len())
    }
    /// Puts the run aside until there is what it waits for. If a call waits that is a task of its own, only that one is put
    /// aside, and `None` says that the function that made it goes on.
    fn suspend(&mut self, waiting: Handle<Coroutine>, task: Option<crate::TaskId>) -> Option<Host<Value>> {
        if !self.marks.is_empty() {
            if self.concurrency.is_worker_isolate {
                let why = "Nothing goes on beside a `thread func`, so what `on change` does can't wait in there.";
                return Some(self.fail(Reason::Unfit(why.into())));
            }
            return match self.set_apart(waiting, task) {
                Ok(()) => None,
                Err(trap) => Some(self.fail(trap.into())),
            };
        }
        Some(self.suspend_all(waiting, task))
    }
    fn suspend_all(&mut self, waiting: Handle<Coroutine>, task: Option<crate::TaskId>) -> Host<Value> {
        if self.native.nested > 0 {
            self.charged();
            return self.leave_run(native::Next::Suspend(waiting, task));
        }
        let top = self.frames.last().unwrap();
        if self
            .frames
            .first()
            .is_some_and(|f| self.is_initializer(f.function))
        {
            let why = "This waits, and it was called from outside of a function, where nothing can wait. Call it in `func main() { … }`.";
            return self.fail(Reason::Unfit(why.into()));
        }
        let (function, version, pc) = (top.function.0, top.version, top.pc);
        match self
            .heap
            .alloc_coroutine_take(function, version, pc, &mut self.regs)
        {
            Err(e) => self.fail(e.into()),
            Ok(handle) => {
                let frames = std::mem::take(&mut self.frames);
                let handlers = std::mem::take(&mut self.handlers);
                self.park(handle, waiting, task, frames, handlers)
            }
        }
    }
    /// Puts a call aside until there is what it waits for.
    fn park(
        &mut self,
        handle: Handle<Coroutine>,
        waiting: Handle<Coroutine>,
        task: Option<crate::TaskId>,
        frames: Vec<Frame>,
        handlers: Vec<Handler>,
    ) -> Host<Value> {
        let timer = self.join_timers(handle, waiting);
        self.suspended.push(Suspension {
            program: self.program.clone(),
            handle,
            waiting,
            timer,
            apart: self.concurrency.calls.running(),
            frames,
            handlers,
        });
        self.suspension_moved(self.suspended.len() - 1);
        if let Some(task) = task {
            self.concurrency.task_waiters.push((handle, task));
        }
        Err(Trap::Suspended(handle))
    }
    pub fn resume(&mut self, h: Handle<Coroutine>, value: Value) -> Host<Value> {
        self.complete(h, Ok(value))
    }
    pub fn resume_failed(&mut self, h: Handle<Coroutine>) -> Host<Value> {
        self.complete(h, Err(Reason::FailedAwait(crate::TaskFailure::default())))
    }
    /// Goes on with the value of what the script waited for, or says why there
    /// is none.
    fn complete(&mut self, h: Handle<Coroutine>, value: Result<Value>) -> Host<Value> {
        let ended = self.go_on_with(h, value);
        self.concluded(ended)
    }
    fn go_on_with(&mut self, h: Handle<Coroutine>, value: Result<Value>) -> Host<Value> {
        self.ready()?;
        let n = self.suspension(h).ok_or(Trap::StaleHandle)?;
        // Another one paused it in the same round.
        if self.waits_paused(h) {
            return Err(Trap::Suspended(h));
        }
        let data = self.heap.coroutine(h)?;
        let waiting = self.suspended[n].waiting;
        self.heap.coroutine(waiting)?;
        if value.is_ok()
            && self
                .remaining_timer(waiting)?
                .is_some_and(|delay| !delay.elapsed())
        {
            return Err(Trap::Busy);
        }
        let apart = self.suspended[n].apart;
        let Some(top) = self.suspended[n].frames.last() else {
            self.cancel_suspension(h)?;
            self.concurrency.calls.goes_on(apart);
            return self.arrived(value);
        };
        if (data.function, data.version, data.pc) != (top.function.0, top.version, top.pc) {
            return Err(Trap::StaleHandle);
        }
        let program = self.suspended[n].program.clone();
        let Code::Eval { dst, op: Op::Yield, .. } = &program.entry(top.function).unwrap().code[top.pc as usize]
        else {
            return Err(Trap::StaleHandle);
        };
        let output = top.base + *dst as usize;
        self.regs = self.heap.take_coroutine(h)?;
        let suspension = self.suspended.swap_remove(n);
        self.suspension_moved(n);
        if let Some(timer) = suspension.timer {
            self.leave_timers(timer);
        }
        self.frames = suspension.frames;
        self.handlers = suspension.handlers;
        self.concurrency.calls.goes_on(apart);
        if !Arc::ptr_eq(&self.program, &program) {
            let known = self.numbered.take().filter(|(of, _)| Arc::ptr_eq(of, &program));
            let (_, stays) = self.numbered.insert(known.unwrap_or_else(|| {
                let stays = program.is_numbered_as(&self.program);
                (program.clone(), stays)
            }));
            let stays = *stays;
            self.current = Some(self.program.clone());
            self.switch(program.clone());
            // What it makes and asks for has the old numbers, and everything else goes by the new ones.
            if !stays {
                return self.fail(Reason::Overtaken);
            }
        }
        let value = value.and_then(|value| match self.heap.validate(&value) {
            Ok(()) => Ok(value),
            Err(_) => Err(Reason::Stale),
        });
        match value {
            Ok(value) => {
                self.regs[output] = value;
                self.frames.last_mut().unwrap().pc += 1;
            }
            // A `try` around the `await` takes it, in this function or in one that called it.
            Err(reason) => {
                match self.unwind(&program, reason) {
                    Ok(Taken::Now) => {}
                    #[cfg(feature = "debugger")]
                    Ok(Taken::AfterPause) => return self.pause(),
                    Err(reason) => return self.fail(reason),
                }
            }
        }
        self.native.resumed = true;
        self.run(&program)
    }
    /// Unwind a recoverable fault to the innermost `try` handler: drop the
    /// frames above it and resume at its branch with the entry result false.
    /// Exhausted budgets and cancellation are not recoverable. Gives the
    /// reason back if nothing takes it.
    #[cold]
    fn unwind(&mut self, p: &Program, reason: Reason) -> std::result::Result<Taken, Reason> {
        if matches!(
            reason,
            Reason::Steps(_)
                | Reason::Depth(_)
                | Reason::Registers
                | Reason::Heap
                | Reason::Cancelled
        ) {
            return Err(reason);
        }
        let Some(h) = self.handler() else {
            // Whoever waits for the task of such a call hears of it, and who made the call goes on.
            if self.marks.is_empty() {
                return Err(reason);
            }
            let site = self.failed_at(p, &reason);
            #[cfg(feature = "debugger")]
            if self.debug.stops_at_caught || self.debug.holds {
                self.debug.failing = Some((reason, site));
                return Ok(Taken::AfterPause);
            }
            self.failed_apart(&reason, site);
            return Ok(Taken::Now);
        };
        let Some(frame) = self.frames.get(h.frame as usize) else {
            self.handlers.clear();
            return Err(reason);
        };
        let Some(entry) = p.entry(frame.function) else {
            return Err(reason);
        };
        if self.regs.len() < frame.base + entry.registers || h.pc as usize + 1 >= entry.code.len() {
            return Err(reason);
        }
        let site = self.failed_at(p, &reason);
        #[cfg(feature = "debugger")]
        if self.debug.stops_at_caught {
            self.debug.failing = Some((reason, site));
            return Ok(Taken::AfterPause);
        }
        self.take_failure(p, reason, site);
        Ok(Taken::Now)
    }
    /// The innermost `try` that takes a mistake of the function on top. One around a call that is a task of its own doesn't.
    fn handler(&self) -> Option<&Handler> {
        let from = self.marks.last().map_or(0, |mark| mark.frame);
        self.handlers.last().filter(|handler| handler.frame as usize >= from)
    }
    /// Go on in the innermost `try`, or behind a call that is a task of its own. [`Self::unwind`] found one to be there.
    fn take_failure(&mut self, p: &Program, reason: Reason, site: Site) {
        if self.handler().is_none() {
            return self.failed_apart(&reason, site);
        }
        let h = self.handlers.pop().unwrap();
        let depth = h.frame as usize;
        let (function, base) = (self.frames[depth].function, self.frames[depth].base);
        self.caught = Some((reason, site));
        self.frames.truncate(depth + 1);
        self.regs.truncate(base + p.entry(function).unwrap().registers);
        self.regs[base + h.dst as usize] = Value::Bool(false);
        self.frames[depth].pc = h.pc + 1;
    }
    /// Where the innermost frame is, or compiled code was that failed.
    fn failed_at(&mut self, p: &Program, reason: &Reason) -> Site {
        let native = self.native.site.take();
        let is_of_caller = |failure: &crate::Failure| failure.file.is_empty() && (failure.code == GIVEN_WRONG || failure.line > 0);
        let is_of_caller = matches!(reason, Reason::Thrown(failure) if is_of_caller(failure));
        if let Some(site) = self.called_at(p).filter(|_| is_of_caller) {
            return site;
        }
        native.unwrap_or_else(|| {
            let here = self.frames.last().unwrap();
            p.entry(here.function).unwrap().debug_info[here.pc as usize]
        })
    }
    /// Where the innermost function was called, if a script did that.
    fn called_at(&self, p: &Program) -> Option<Site> {
        let (_, around) = self.frames.split_last()?;
        let caller = around.iter().rev().find(|frame| !p.mir().only_leads(frame.function))?;
        p.entry(caller.function)?.debug_info.get(caller.pc as usize).copied()
    }
    /// The closure of a function that captures nothing, made once.
    fn function_value(&mut self, p: &Program, f: FnId) -> Result<Value> {
        let slot = p.function_slot(f);
        if let Some(h) = self.functions[slot as usize] {
            return Ok(Value::Closure(h));
        }
        let h = self.heap.name_function(slot)?;
        Rc::make_mut(&mut self.functions)[slot as usize] = Some(h);
        Ok(Value::Closure(h))
    }
    /// Every operand pair the integer fast paths do not cover.
    fn binary_slow(&self, op: hidl_compiler::mir::Binary, a: &Value, b: &Value) -> Result<Value> {
        use hidl_compiler::mir::Binary::{Eq, Ne};
        if matches!(
            (a, b),
            (Value::Object(_), Value::Object(_)) | (Value::Tuple(_), Value::Tuple(_))
        ) && matches!(op, Eq | Ne)
        {
            let equal = self.equal_structural(a, b)?;
            return Ok(Value::Bool(equal == (op == Eq)));
        }
        self.heap.validate(a)?;
        self.heap.validate(b)?;
        if let (Value::Tuple(tuple), vector) | (vector, Value::Tuple(tuple)) = (a, b)
            && let Some(lanes) = vector.lanes()
        {
            // `(1, 2)` beside a vector is a vector.
            let items = self.heap.list(*tuple)?;
            if items.len() == lanes.len() {
                let mut lanes = [0.0; 4];
                let lanes = lanes.get_mut(..items.len()).ok_or(Reason::Invalid)?;
                for (lane, item) in lanes.iter_mut().zip(items) {
                    *lane = math::lane(item)?;
                }
                let items = math::vector(lanes)?;
                let left = matches!(a, Value::Tuple(_));
                return self.binary(op, if left { &items } else { a }, if left { b } else { &items });
            }
        }
        self.binary(op, a, b).map_err(|why| match why {
            Reason::Invalid => reason::apart(op, a, b),
            why => why,
        })
    }
    // The emitter orders the copies (see `bytecode::Edge`), so no staging.
    #[inline]
    fn copy_edge(&mut self, base: usize, edge: &Edge) {
        let regs = &mut self.regs[base..];
        for &(src, dst) in &edge.copies {
            regs[dst as usize] = scalar_clone(&regs[src as usize]);
        }
    }
    // The caller PC stays on Call until the callee returns. Publish the
    // local instruction pointer before any fault, suspension or stack change.
    fn run(&mut self, p: &Program) -> Host<Value> {
        let counting = self.counters.as_ref().is_some_and(|c| {
            Arc::ptr_eq(&c.program, &self.program) && std::ptr::eq(&*c.program, p)
        });
        let result = match (p.profile() == Profile::Release && !self.is_last, counting) {
            (true, false) => self.dispatch::<false, false>(p),
            (false, false) => self.dispatch::<true, false>(p),
            (true, true) => self.counted::<false>(p),
            (false, true) => self.counted::<true>(p),
        };
        if self.frames.is_empty() {
            self.return_current();
        }
        result
    }
    #[inline(never)]
    fn counted<const BOUNDED: bool>(&mut self, p: &Program) -> Host<Value> {
        let allocations = self.heap.allocations();
        if let Some(c) = &mut self.counters {
            c.last = None;
            c.baseline = allocations;
        }
        let result = self.dispatch::<BOUNDED, true>(p);
        let allocations = self.heap.allocations();
        if let Some(c) = &mut self.counters {
            c.settle(allocations);
            c.last = None;
        }
        result
    }
    fn dispatch<const BOUNDED: bool, const COUNT: bool>(&mut self, p: &Program) -> Host<Value> {
        let table = p.bytecode();
        'frames: loop {
            let frame = self.frames.last().unwrap();
            let (id, base) = (frame.function, frame.base);
            let code = &table[id.0 as usize].code;
            let mut pc = frame.pc;
            macro_rules! stop {
                ($reason:expr) => {{
                    let reason = $reason;
                    self.frames.last_mut().unwrap().pc = pc;
                    if self.handlers.is_empty() && self.marks.is_empty() {
                        return self.raise(reason);
                    }
                    match self.unwind(p, reason) {
                        Ok(Taken::Now) => continue 'frames,
                        #[cfg(feature = "debugger")]
                        Ok(Taken::AfterPause) => return self.pause(),
                        Err(reason) => return self.raise(reason),
                    }
                }};
            }
            macro_rules! checked {
                ($expr:expr) => {
                    match $expr {
                        Ok(v) => v,
                        Err(e) => stop!(Reason::from(e)),
                    }
                };
            }
            // Cancellation is polled on every frame change and every backward
            // edge: each loop has one and each recursion changes frames, so a
            // cancelled script stops before it runs another iteration.
            if self.cancel.is_raised() && self.cancel.is_cancelled() {
                stop!(Reason::Cancelled)
            }
            // Where a script can be cancelled a debugger can pause it.
            macro_rules! attend {
                () => {
                    #[cfg(feature = "debugger")]
                    if self.attended() {
                        self.frames.last_mut().unwrap().pc = pc;
                        return self.pause();
                    }
                };
            }
            attend!();
            // Compiled code took over the frame, up to its end or up to here.
            macro_rules! joined {
                ($done:expr) => {
                    match $done {
                        native::Entered::Value(result) => {
                            if self.marks.last().is_some_and(|mark| mark.frame == self.frames.len()) {
                                self.ended_apart(Ok(result));
                                continue 'frames;
                            }
                            let Some(caller) = self.frames.last_mut() else {
                                return Ok(result);
                            };
                            let (Code::Eval { dst, .. } | Code::CallStatic { dst, .. }) =
                                table[caller.function.0 as usize].code[caller.pc as usize]
                            else {
                                unreachable!()
                            };
                            self.regs[caller.base + dst as usize] = result;
                            caller.pc += 1;
                            continue 'frames;
                        }
                        _ => match self.take_over(p) {
                            Some(end) => return end,
                            None => continue 'frames,
                        },
                    }
                };
            }
            macro_rules! backedge {
                ($from:expr) => {
                    if pc <= $from {
                        if self.cancel.is_raised() {
                            if self.cancel.is_cancelled() {
                                stop!(Reason::Cancelled)
                            }
                            self.frames.last_mut().unwrap().pc = pc;
                            if self.native.nested > 0 {
                                // What compiled code below holds nobody can see. It hands over too, and the
                                // next round tidies.
                                return self.leave_run(native::Next::Run);
                            }
                            checked!(self.tidy());
                        }
                        attend!();
                        if self.native.joins && let Some(done) = self.join_native(pc) {
                            joined!(done);
                        }
                    }
                };
            }
            if std::mem::take(&mut self.native.resumed) && self.native.joins {
                if let Some(done) = self.join_native(pc) {
                    joined!(done);
                }
            }
            #[cfg(feature = "debugger")]
            let looks = self.looks(id);
            loop {
                #[cfg(feature = "debugger")]
                if looks {
                    self.frames.last_mut().unwrap().pc = pc;
                    if let Some(end) = self.look() {
                        return end;
                    }
                }
                if BOUNDED && self.steps >= self.limits.steps {
                    stop!(Reason::Steps(self.steps))
                }
                self.steps = self.steps.saturating_add(1);
                if COUNT && let Some(c) = &mut self.counters {
                    c.step(id, pc, self.heap.allocations());
                }
                #[cfg(feature = "vm-stats")]
                {
                    self.stats.steps += 1;
                }
                let reg = |r: &Reg| &self.regs[base + *r as usize];
                // Two inline integers never fault; anything else (a value a
                // debugger wrote, say) takes the generic operator.
                macro_rules! int_op {
                    ($d:ident, $l:ident, $r:ident, $op:ident, |$a:ident, $b:ident| $e:expr) => {{
                        if let (&Value::Int($a), &Value::Int($b)) = (reg($l), reg($r)) {
                            #[cfg(feature = "vm-stats")]
                            {
                                self.stats.integer_ops += 1;
                            }
                            self.regs[base + *$d as usize] = $e;
                            pc += 1;
                            continue;
                        }
                        let (a, b) = (reg($l), reg($r));
                        (
                            *$d,
                            checked!(self.binary_slow(hidl_compiler::mir::Binary::$op, a, b)),
                        )
                    }};
                }
                // The same shape for two inline floats of one width.
                macro_rules! float_op {
                    ($ty:ident, $d:ident, $l:ident, $r:ident, $op:ident, |$a:ident, $b:ident| $e:expr) => {{
                        if let (&Value::$ty($a), &Value::$ty($b)) = (reg($l), reg($r)) {
                            let v = $e;
                            // Hardware NaN payloads differ; scripts see one.
                            self.regs[base + *$d as usize] = Value::$ty(canonical::$ty(v));
                            pc += 1;
                            continue;
                        }
                        let (a, b) = (reg($l), reg($r));
                        (
                            *$d,
                            checked!(self.binary_slow(hidl_compiler::mir::Binary::$op, a, b)),
                        )
                    }};
                }
                let (dst, value) = match &code[pc as usize] {
                    Code::Jump(edge) => {
                        if !edge.copies.is_empty() {
                            self.copy_edge(base, edge);
                        }
                        let from = pc;
                        pc = edge.pc;
                        backedge!(from);
                        continue;
                    }
                    Code::BranchDirect(r, targets) => {
                        #[cfg(feature = "vm-stats")]
                        {
                            self.stats.branches += 1;
                            self.stats.direct_branches += 1;
                        }
                        let Value::Bool(b) = reg(r) else {
                            stop!(Reason::Invalid)
                        };
                        let from = pc;
                        pc = targets[usize::from(!b)];
                        backedge!(from);
                        continue;
                    }
                    Code::Branch(r, edges) => {
                        #[cfg(feature = "vm-stats")]
                        {
                            self.stats.branches += 1;
                        }
                        let Value::Bool(b) = reg(r) else {
                            stop!(Reason::Invalid)
                        };
                        let edge = &edges[usize::from(!b)];
                        if !edge.copies.is_empty() {
                            self.copy_edge(base, edge);
                        }
                        let from = pc;
                        pc = edge.pc;
                        backedge!(from);
                        continue;
                    }
                    Code::Trap(TrapKind::Said(at)) => {
                        let sentence = self.program.mir().sentences.get(*at as usize);
                        stop!(Reason::Unfit(sentence.cloned().unwrap_or_default()))
                    }
                    Code::Trap(reason) => stop!(Reason::Explicit(*reason)),
                    Code::Return(r) => {
                        let result = if let Some(r) = r {
                            checked!(self.heap.validate(reg(r)));
                            std::mem::replace(&mut self.regs[base + *r as usize], Value::Null)
                        } else {
                            Value::Null
                        };
                        self.regs.truncate(base);
                        self.frames.pop();
                        while self
                            .handlers
                            .last()
                            .is_some_and(|h| h.frame as usize >= self.frames.len())
                        {
                            self.handlers.pop();
                        }
                        if self.marks.last().is_some_and(|mark| mark.frame == self.frames.len()) {
                            self.ended_apart(Ok(result));
                            continue 'frames;
                        }
                        let Some(caller) = self.frames.last_mut() else {
                            return Ok(result);
                        };
                        let (Code::Eval { dst, .. } | Code::CallStatic { dst, .. }) =
                            table[caller.function.0 as usize].code[caller.pc as usize]
                        else {
                            unreachable!()
                        };
                        self.regs[caller.base + dst as usize] = result;
                        caller.pc += 1;
                        continue 'frames;
                    }
                    Code::Eval {
                        op: _op @ (Op::Call | Op::CallDyn),
                        args,
                        dst: _dst,
                        ..
                    } => {
                        self.frames.last_mut().unwrap().pc = pc;
                        #[cfg(feature = "bindings")]
                        if matches!(_op, Op::CallDyn)
                            && let Some((name, route, export_id)) = self.hosts.get(reg(&args[0]))
                        {
                            let value =
                                checked!(self.call_host(base, args, name, route, export_id));
                            self.regs[base + *_dst as usize] = value;
                            pc += 1;
                            continue;
                        }
                        // Dispatch `thread func` / `thread` lambda calls immediately to the worker pool
                        // when invoked from the simulation thread (never re-spawns inside a worker isolate).
                        if !self.concurrency.is_worker_isolate
                            && let Value::Closure(ch) = *reg(&args[0])
                            && let Ok(data) = self.heap.closure(ch)
                            && let Some(target) = p.dispatch(data.function)
                            && let target = p.called_with(target, args.len() - 1)
                            && p.is_thread_function(target)
                        {
                            let params = p.entry(target).map_or(&[][..], |f| &f.params);
                            let call_args = self.given_to_work(p, base, args, params);
                            let task = checked!(self.spawn_task_fn(target, &call_args));
                            self.regs[base + *_dst as usize] = task;
                            pc += 1;
                            continue;
                        }
                        match self.invoke(p, base, args) {
                            Ok(native::Entered::Frame) => continue 'frames,
                            Ok(native::Entered::Value(v)) => {
                                self.regs[base + *_dst as usize] = v;
                                pc += 1;
                                continue;
                            }
                            Ok(native::Entered::Left) => match self.take_over(p) {
                                Some(end) => return end,
                                None => continue 'frames,
                            },
                            // The callee's own fault: a `try` here may take it.
                            Ok(native::Entered::Fault(e)) => stop!(e),
                            Err(e) => return self.fail(e),
                        }
                    }
                    Code::Eval { op: Op::Begin, args, dst, .. } => {
                        self.frames.last_mut().unwrap().pc = pc;
                        match checked!(self.begin(p, base, args, *dst)) {
                            Some(end) => return end,
                            None => continue 'frames,
                        }
                    }
                    Code::Int(d, v) => {
                        self.regs[base + *d as usize] = Value::Int(*v);
                        pc += 1;
                        continue;
                    }
                    Code::Bool(d, v) => {
                        self.regs[base + *d as usize] = Value::Bool(*v);
                        pc += 1;
                        continue;
                    }
                    Code::Text(d, _) => {
                        if self.literals[id.0 as usize].is_empty() {
                            self.write_out(id);
                        }
                        let text = self.literals[id.0 as usize][pc as usize].as_ref();
                        (*d, Value::Text(text.unwrap().clone()))
                    }
                    Code::Copy(d, r) => {
                        let v = scalar_clone(reg(r));
                        self.regs[base + *d as usize] = v;
                        pc += 1;
                        continue;
                    }
                    Code::GuardType(d, r, ty) => {
                        checked!(self.guard(reg(r), *ty));
                        (*d, reg(r).clone())
                    }
                    Code::CheckBool(d, r) => {
                        #[cfg(feature = "vm-stats")]
                        {
                            self.stats.bool_checks += 1;
                        }
                        match reg(r) {
                            Value::Bool(b) => (*d, Value::Bool(*b)),
                            v => {
                                checked!(self.guard(v, Type::Bool));
                                (*d, v.clone())
                            }
                        }
                    }
                    Code::Not(d, r) => {
                        let Value::Bool(b) = reg(r) else {
                            stop!(Reason::Invalid)
                        };
                        (*d, Value::Bool(!b))
                    }
                    Code::Global(d, g) => {
                        let Some(v) = &self.globals[p.global_slot(*g)] else {
                            stop!(Reason::Uninitialized)
                        };
                        (*d, v.clone())
                    }
                    Code::Member(d, r, name, site) => {
                        let value = match reg(r) {
                            Value::Object(h) => {
                                let fields = checked!(self.heap.object(*h));
                                let ic = &mut self.field_ic[*site as usize];
                                let prev_hits = ic.hits;
                                let result = ic.lookup_field(fields, name);
                                self.field_positions[*site as usize] = ic.slot_index as usize;
                                #[cfg(feature = "vm-stats")]
                                {
                                    self.stats.reads += 1;
                                    self.stats.probes += 1;
                                    if ic.hits > prev_hits {
                                        self.stats.hint_hits += 1;
                                    }
                                }
                                let _ = prev_hits;
                                match result {
                                    Some(v) => v.clone(),
                                    None => {
                                        let h = *h;
                                        stop!(self.missing(h, name))
                                    }
                                }
                            }
                            Value::Frozen(h) => {
                                let h = *h;
                                checked!(self.frozen_member(h, name))
                            }
                            other => {
                                let other = other.clone();
                                match self.list_method(&other, name) {
                                    Some(bound) => checked!(bound),
                                    None => checked!(self.member(&other, name)),
                                }
                            }
                        };
                        (*d, value)
                    }
                    Code::Function(d, f) => (*d, checked!(self.function_value(p, *f))),
                    Code::AddInt(d, l, r) => {
                        int_op!(d, l, r, Add, |a, b| Value::Int(a.wrapping_add(b)))
                    }
                    Code::SubInt(d, l, r) => {
                        int_op!(d, l, r, Sub, |a, b| Value::Int(a.wrapping_sub(b)))
                    }
                    Code::MulInt(d, l, r) => {
                        int_op!(d, l, r, Mul, |a, b| Value::Int(a.wrapping_mul(b)))
                    }
                    Code::EqInt(d, l, r) => int_op!(d, l, r, Eq, |a, b| Value::Bool(a == b)),
                    Code::NeInt(d, l, r) => int_op!(d, l, r, Ne, |a, b| Value::Bool(a != b)),
                    Code::LtInt(d, l, r) => int_op!(d, l, r, Lt, |a, b| Value::Bool(a < b)),
                    Code::LeInt(d, l, r) => int_op!(d, l, r, Le, |a, b| Value::Bool(a <= b)),
                    Code::GtInt(d, l, r) => int_op!(d, l, r, Gt, |a, b| Value::Bool(a > b)),
                    Code::GeInt(d, l, r) => int_op!(d, l, r, Ge, |a, b| Value::Bool(a >= b)),
                    Code::AddF32(d, l, r) => float_op!(F32, d, l, r, Add, |a, b| a + b),
                    Code::SubF32(d, l, r) => float_op!(F32, d, l, r, Sub, |a, b| a - b),
                    Code::MulF32(d, l, r) => float_op!(F32, d, l, r, Mul, |a, b| a * b),
                    Code::DivF32(d, l, r) => float_op!(F32, d, l, r, Div, |a, b| a / b),
                    Code::AddF64(d, l, r) => float_op!(F64, d, l, r, Add, |a, b| a + b),
                    Code::SubF64(d, l, r) => float_op!(F64, d, l, r, Sub, |a, b| a - b),
                    Code::MulF64(d, l, r) => float_op!(F64, d, l, r, Mul, |a, b| a * b),
                    Code::DivF64(d, l, r) => float_op!(F64, d, l, r, Div, |a, b| a / b),
                    Code::LoadSlot(d, obj, class, slot) => {
                        (*d, checked!(self.load_slot(p, reg(obj), *class, *slot)))
                    }
                    Code::StoreSlot(obj, val, class, slot) => {
                        checked!(self.store_slot(p, base, [*obj, *val], *class, *slot));
                        pc += 1;
                        continue;
                    }
                    Code::CallStatic { target, args, dst } => {
                        self.frames.last_mut().unwrap().pc = pc;
                        if self.native_ready(*target) {
                            match self.call_native_regs(*target, base, args, None) {
                                Some(native::Entered::Value(v)) => {
                                    self.regs[base + *dst as usize] = v;
                                    pc += 1;
                                    continue;
                                }
                                Some(native::Entered::Fault(e)) => stop!(e),
                                Some(native::Entered::Left) => match self.take_over(p) {
                                    Some(end) => return end,
                                    None => continue 'frames,
                                },
                                _ => {}
                            }
                        }
                        checked!(self.call_static(p, base, *target, args));
                        continue 'frames;
                    }
                    Code::BufLoad(d, buf, index, elem, _) => {
                        let value = checked!(self.buf_load(reg(buf), reg(index), *elem));
                        self.regs[base + *d as usize] = value;
                        pc += 1;
                        continue;
                    }
                    Code::BufStore(buf, index, val, elem, _) => {
                        checked!(self.buf_store(base, [*buf, *index, *val], *elem));
                        pc += 1;
                        continue;
                    }
                    Code::BufLen(d, buf) => {
                        let Value::Buffer(h) = reg(buf) else {
                            stop!(Reason::Invalid)
                        };
                        let length = checked!(self.heap.buffer(*h)).len();
                        (*d, Value::Int(length as i64))
                    }
                    Code::Vec2(d, x, y) => {
                        let (&Value::F32(x), &Value::F32(y)) = (reg(x), reg(y)) else {
                            stop!(Reason::Invalid)
                        };
                        (*d, Value::Vec2([x, y]))
                    }
                    Code::Vec3(d, x, y, z) => {
                        let (&Value::F32(x), &Value::F32(y), &Value::F32(z)) =
                            (reg(x), reg(y), reg(z))
                        else {
                            stop!(Reason::Invalid)
                        };
                        (*d, Value::Vec3([x, y, z]))
                    }
                    Code::Vec4(d, x, y, z, w) => {
                        let (&Value::F32(x), &Value::F32(y), &Value::F32(z), &Value::F32(w)) =
                            (reg(x), reg(y), reg(z), reg(w))
                        else {
                            stop!(Reason::Invalid)
                        };
                        (*d, Value::Vec4([x, y, z, w].into()))
                    }
                    Code::VecLane(d, v, lane) => {
                        let lanes = match reg(v) {
                            Value::Quat(q) => Some(q.as_slice()),
                            vector => vector.lanes(),
                        };
                        match lanes.and_then(|l| l.get(*lane as usize)) {
                            Some(&x) => (*d, Value::F32(x)),
                            None => stop!(Reason::Invalid),
                        }
                    }
                    Code::MakeVariantTag {
                        dst,
                        enum_id,
                        tag,
                        args,
                    } => (
                        *dst,
                        checked!(self.make_variant(p, base, args, *enum_id, *tag)),
                    ),
                    Code::VariantTagEq(d, v, tag) => {
                        (*d, Value::Bool(checked!(self.variant_is(p, reg(v), *tag))))
                    }
                    Code::VariantPayload(d, v, index) => {
                        (*d, checked!(self.variant_payload(reg(v), *index)))
                    }
                    Code::Binary(d, l, r, op) => {
                        let (a, b) = (reg(l), reg(r));
                        use hidl_compiler::mir::Binary::*;
                        match (a, b) {
                            (Value::Int(a), Value::Int(b)) => {
                                #[cfg(feature = "vm-stats")]
                                {
                                    self.stats.integer_ops += 1;
                                }
                                self.regs[base + *d as usize] = match op {
                                    Lt => Value::Bool(a < b),
                                    Gt => Value::Bool(a > b),
                                    Eq => Value::Bool(a == b),
                                    Ne => Value::Bool(a != b),
                                    Le => Value::Bool(a <= b),
                                    Ge => Value::Bool(a >= b),
                                    _ => match op.integer(*a, *b) {
                                        Ok(v) => Value::Int(v),
                                        Err(_) => stop!(Reason::Zero(*a, *b)),
                                    },
                                };
                                pc += 1;
                                continue;
                            }
                            (Value::F64(a), Value::F64(b)) => {
                                self.regs[base + *d as usize] = match op {
                                    Add => {
                                        let v = *a + *b;
                                        Value::F64(crate::canonical_f64(v))
                                    }
                                    Sub => {
                                        let v = *a - *b;
                                        Value::F64(crate::canonical_f64(v))
                                    }
                                    Mul => {
                                        let v = *a * *b;
                                        Value::F64(crate::canonical_f64(v))
                                    }
                                    Div => {
                                        let v = *a / *b;
                                        Value::F64(crate::canonical_f64(v))
                                    }
                                    Rem => {
                                        let v = *a % *b;
                                        Value::F64(crate::canonical_f64(v))
                                    }
                                    Lt => Value::Bool(*a < *b),
                                    Gt => Value::Bool(*a > *b),
                                    Le => Value::Bool(*a <= *b),
                                    Ge => Value::Bool(*a >= *b),
                                    Eq => Value::Bool(*a == *b),
                                    Ne => Value::Bool(*a != *b),
                                };
                                pc += 1;
                                continue;
                            }
                            (Value::F32(a), Value::F32(b)) => {
                                self.regs[base + *d as usize] = match op {
                                    Add => {
                                        let v = *a + *b;
                                        Value::F32(crate::canonical_f32(v))
                                    }
                                    Sub => {
                                        let v = *a - *b;
                                        Value::F32(crate::canonical_f32(v))
                                    }
                                    Mul => {
                                        let v = *a * *b;
                                        Value::F32(crate::canonical_f32(v))
                                    }
                                    Div => {
                                        let v = *a / *b;
                                        Value::F32(crate::canonical_f32(v))
                                    }
                                    Rem => {
                                        let v = *a % *b;
                                        Value::F32(crate::canonical_f32(v))
                                    }
                                    Lt => Value::Bool(*a < *b),
                                    Gt => Value::Bool(*a > *b),
                                    Le => Value::Bool(*a <= *b),
                                    Ge => Value::Bool(*a >= *b),
                                    Eq => Value::Bool(*a == *b),
                                    Ne => Value::Bool(*a != *b),
                                };
                                pc += 1;
                                continue;
                            }
                            (Value::Vec2(a), Value::Vec2(b)) if matches!(op, Add | Sub) => {
                                let (x, y) = if *op == Add {
                                    (a[0] + b[0], a[1] + b[1])
                                } else {
                                    (a[0] - b[0], a[1] - b[1])
                                };
                                let cx = crate::canonical_f32(x);
                                let cy = crate::canonical_f32(y);
                                self.regs[base + *d as usize] = Value::Vec2([cx, cy]);
                                pc += 1;
                                continue;
                            }
                            (Value::Vec2(a), Value::F32(s)) if matches!(op, Mul | Div) => {
                                let (x, y) = if *op == Mul {
                                    (a[0] * *s, a[1] * *s)
                                } else {
                                    (a[0] / *s, a[1] / *s)
                                };
                                let cx = crate::canonical_f32(x);
                                let cy = crate::canonical_f32(y);
                                self.regs[base + *d as usize] = Value::Vec2([cx, cy]);
                                pc += 1;
                                continue;
                            }
                            (Value::Vec3(a), Value::Vec3(b)) if matches!(op, Add | Sub) => {
                                let (x, y, z) = if *op == Add {
                                    (a[0] + b[0], a[1] + b[1], a[2] + b[2])
                                } else {
                                    (a[0] - b[0], a[1] - b[1], a[2] - b[2])
                                };
                                let cx = crate::canonical_f32(x);
                                let cy = crate::canonical_f32(y);
                                let cz = crate::canonical_f32(z);
                                self.regs[base + *d as usize] = Value::Vec3([cx, cy, cz]);
                                pc += 1;
                                continue;
                            }
                            (Value::Vec3(a), Value::F32(s)) if matches!(op, Mul | Div) => {
                                let (x, y, z) = if *op == Mul {
                                    (a[0] * *s, a[1] * *s, a[2] * *s)
                                } else {
                                    (a[0] / *s, a[1] / *s, a[2] / *s)
                                };
                                let cx = crate::canonical_f32(x);
                                let cy = crate::canonical_f32(y);
                                let cz = crate::canonical_f32(z);
                                self.regs[base + *d as usize] = Value::Vec3([cx, cy, cz]);
                                pc += 1;
                                continue;
                            }
                            _ => (*d, checked!(self.binary_slow(*op, a, b))),
                        }
                    }
                    Code::Eval {
                        op: Op::List,
                        dst,
                        args,
                        ..
                    } => {
                        let items = args.iter().map(|&r| self.regs[base + r as usize].clone());
                        let list = checked!(self.heap.list_literal(items));
                        #[cfg(feature = "vm-stats")]
                        {
                            self.stats.lists += 1;
                            self.stats.list_capacity += self.heap.list_capacity(list) as u64;
                        }
                        self.regs[base + *dst as usize] = Value::List(list);
                        pc += 1;
                        continue;
                    }
                    Code::Eval {
                        op: Op::Put,
                        dst,
                        args,
                        ..
                    } => {
                        let [target, key, value] = [0, 1, 2].map(|i| reg(&args[i]).clone());
                        self.frames.last_mut().unwrap().pc = pc;
                        let written = self.numbers_at(p).first();
                        let written = written.map(|l| (l.f32, l.f64));
                        checked!(self.put_given(target, key, value, written));
                        self.regs[base + *dst as usize] = Value::Null;
                        pc += 1;
                        continue;
                    }
                    Code::Eval {
                        op: Op::TryEnter,
                        dst,
                        ..
                    } => {
                        if self.handlers.try_reserve(1).is_err() {
                            stop!(Reason::Heap)
                        }
                        self.handlers.push(Handler {
                            frame: (self.frames.len() - 1) as u32,
                            pc,
                            dst: *dst,
                        });
                        self.regs[base + *dst as usize] = Value::Bool(true);
                        pc += 1;
                        continue;
                    }
                    Code::Eval {
                        op: Op::TryLeave,
                        dst,
                        ..
                    } => {
                        let depth = (self.frames.len() - 1) as u32;
                        match self.handlers.last() {
                            Some(h) if h.frame == depth => {
                                self.handlers.pop();
                            }
                            _ => stop!(Reason::Invalid),
                        }
                        self.regs[base + *dst as usize] = Value::Null;
                        pc += 1;
                        continue;
                    }
                    Code::Eval { op, ty, dst, args } => {
                        if matches!(op, Op::Yield)
                            && let Value::Task(th) = *reg(&args[0])
                        {
                            let tid = checked!(self.heap.task(th)).id;
                            match self.concurrency.tasks.get(&tid).map(|r| &r.status) {
                                Some(crate::task::TaskStatus::Completed(_)) => {
                                    (*dst, checked!(self.value_of(tid)).unwrap_or(Value::Null))
                                }
                                Some(
                                    crate::task::TaskStatus::Failed(_)
                                    | crate::task::TaskStatus::Cancelled
                                    | crate::task::TaskStatus::TimedOut,
                                ) => {
                                    self.heard(tid);
                                    stop!(Reason::FailedAwait(self.why_failed(tid)))
                                }
                                Some(crate::task::TaskStatus::Running) | None => {
                                    let wait_token = checked!(self.pending());
                                    let Value::Coroutine(wh) = wait_token else {
                                        unreachable!()
                                    };
                                    self.frames.last_mut().unwrap().pc = pc;
                                    match self.suspend(wh, Some(tid)) {
                                        Some(end) => return end,
                                        None => continue 'frames,
                                    }
                                }
                            }
                        } else if matches!(op, Op::Yield)
                            && let Value::Coroutine(h) = *reg(&args[0])
                        {
                            if checked!(self.heap.coroutine(h)).version != 0 {
                                stop!(Reason::Invalid)
                            }
                            let timer = checked!(self.remaining_timer(h));
                            if !timer.is_some_and(TimerDelay::elapsed) {
                                self.frames.last_mut().unwrap().pc = pc;
                                match self.suspend(h, None) {
                                    Some(end) => return end,
                                    None => continue 'frames,
                                }
                            }
                            (*dst, Value::Null)
                        } else {
                            (*dst, checked!(self.eval(op, *ty, base, args)))
                        }
                    }
                };
                if value.is_reference() {
                    checked!(self.heap.validate(&value));
                }
                self.regs[base + dst as usize] = value;
                pc += 1;
            }
        }
    }
}
