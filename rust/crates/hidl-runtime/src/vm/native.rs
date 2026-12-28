//! The seam between the bytecode VM and a compiled tier (`hidl-native`,
//! `hidl-aot`). The VM hands a call over when the tier says it compiled the
//! function, and compiled code comes back through [`Vm::call_nested`].
//!
//! This side is safe code: a tier gets handles and slices, and the unsafe
//! part (raw pointers into them for the length of one call) stays in its crate.
use super::{
    hooks::{HookCalls, HookRows},
    *,
};
use crate::{Object, SharedCase};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

/// How a compiled call ended.
pub enum NativeOutcome {
    /// Not run and nothing changed: the VM interprets the call instead.
    Declined,
    Value(Value),
    /// The fault the interpreter would have raised, at the same site.
    Fault(Reason, Site),
    /// The interpreter goes on where compiled code stopped, with the frames it
    /// got from [`Vm::leave_frame`]. Only outside Release.
    Left,
}

/// Why the interpreter did not finish a call of compiled code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Broken {
    /// Before anything happened, so the call can be made again.
    Refused(Reason),
    /// On the way, by the call itself.
    Failed(Reason),
    /// In a function it called, at this site. Only in Release.
    Fault(Reason, Site),
    /// The frames of what it called are left behind, see [`Vm::leave_frame`].
    Left,
}

/// A frame compiled code hands over to the interpreter.
pub(super) struct LeftFrame {
    function: FnId,
    /// The instruction to go on with, or the call that is still running.
    pc: u32,
    regs: Vec<Value>,
    handlers: Vec<(u32, Reg)>,
    /// Whether it is the first of a call that is a task of its own.
    mark: Option<super::apart::Mark>,
}
/// What the interpreter does with the frames left behind.
pub(super) enum Next {
    /// Run the instruction the innermost frame is at.
    Run,
    /// Raise a fault there, which a `try` further out may take.
    Raise(Reason),
    /// Raise one that no `try` takes.
    Fail(Reason),
    /// Wait for this, and for a task if there is one.
    Suspend(Handle<Coroutine>, Option<crate::TaskId>),
    /// Wait for the debugger.
    #[cfg(feature = "debugger")]
    Stop,
}

/// Compiled code for one [`Program`]. Install it with [`Vm::install_native`].
pub trait NativeTier: Send + Sync {
    /// The program this code was compiled from.
    fn program(&self) -> &Program;
    /// Whether the interpreter should hand `id` over.
    fn runs(&self, id: FnId) -> bool;
    /// Run `id`. `closure` holds the captured cells when it has any.
    fn call(
        &self,
        vm: &mut Vm,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
    ) -> NativeOutcome;
    /// Whether it counts what runs, for [`Vm::enable_counters`]. Other code
    /// does not run while something counts.
    fn counts(&self) -> bool {
        false
    }
    /// The instructions this code does by itself where the interpreter
    /// allocates something, by function and instruction pointer, in order.
    fn makes(&self) -> &[(FnId, u32)] {
        &[]
    }
    /// The instructions this code can go on at in the middle of a function, for
    /// frames that were left to the interpreter.
    fn joins(&self) -> &[(FnId, u32)] {
        &[]
    }
    /// Make one of these calls after the other, as long as each simply returns.
    /// Gives how the one ended that did not, or nothing at one that is left to
    /// the VM. [`HookCalls::next`] says which it is.
    fn call_hooks(&self, _vm: &mut Vm, _calls: &mut HookCalls<'_>) -> Option<NativeOutcome> {
        None
    }
    /// Go on at one of [`Self::joins`], with the registers from `base` on. The
    /// result is that of the function.
    fn join(&self, _vm: &mut Vm, _join: usize, _base: usize) -> NativeOutcome {
        NativeOutcome::Declined
    }
}

/// Says to a compiler that nobody waits for its code any more, because the
/// program was replaced or the machine is gone.
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);
impl Stop {
    pub fn set(&self) {
        // It guards no other data.
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
/// A compiler at work. It hears when nobody waits any more, because this is gone.
struct AtWork {
    done: Receiver<Option<Arc<dyn NativeTier>>>,
    stop: Stop,
}
impl Drop for AtWork {
    fn drop(&mut self) {
        self.stop.set();
    }
}

/// Makes a [`NativeTier`] for [`Vm::compile_with`].
pub trait NativeCompiler: Send + Sync {
    /// Called on a thread of its own. `None` leaves the program to the
    /// interpreter. Once `stop` is set nobody takes the code, so it should end
    /// soon then.
    fn compile(&self, program: Arc<Program>, stop: &Stop) -> Option<Arc<dyn NativeTier>>;
    /// The same for code that counts, see [`NativeTier::counts`].
    fn compile_counting(&self, _program: Arc<Program>, _stop: &Stop) -> Option<Arc<dyn NativeTier>> {
        None
    }
}
/// A tier that is not there yet.
enum Pending {
    /// Nothing ran since the program changed.
    Wanted,
    Running(AtWork),
}
/// A way into the middle of a function.
struct Way {
    pc: u32,
    /// Its number in [`NativeTier::joins`].
    join: usize,
    /// How often in a row the code behind it handed the frame back before it
    /// ran [`STEPS`] instructions.
    short: u32,
}
/// What going there and back is worth at least.
const STEPS: u64 = 20;
/// A way that was short this often is left out, and tried again after `LATER`
/// more times.
const SHORT: u32 = 32;
const LATER: u32 = 64;

/// The compiled code of a program, or what is to become it.
#[derive(Default)]
struct Compiled {
    tier: Option<Arc<dyn NativeTier>>,
    /// The functions the tier has code for.
    runs: Box<[bool]>,
    /// The ways into the middle of a function.
    joins: BTreeMap<FnId, Vec<Way>>,
    pending: Option<Pending>,
    /// Whether the compiler was asked for it.
    asked: bool,
}

/// Most parameters a call may have to be handed over.
pub const NATIVE_ARGS: usize = 8;
/// The most registers the lists have room for that are kept from call to call,
/// see [`NativeSlot::rooms`].
const ROOM: usize = 1024;

impl NativeSlot {
    #[inline]
    pub(super) fn ready(&self, id: FnId) -> bool {
        self.ready.get(id.0 as usize) == Some(&true)
    }
    /// Leave these functions to the interpreter, by function.
    #[cfg(feature = "debugger")]
    pub(super) fn watch(&mut self, functions: &Arc<[bool]>) {
        if !self.watched.as_ref().is_some_and(|w| Arc::ptr_eq(w, functions)) {
            self.watched = Some(functions.clone());
            self.settle();
        }
    }
    /// Work out which functions to hand over.
    fn settle(&mut self) {
        self.changes += 1;
        let watched = |i: usize| self.watched.as_ref().and_then(|w| w.get(i)) == Some(&true);
        let runs = self.now.runs.iter().enumerate();
        let able = !self.barred;
        self.ready = runs.map(|(i, &runs)| able && runs && !watched(i)).collect();
        self.joins = able && !self.now.joins.is_empty();
    }
    /// Run code that counts, or code that does not. The other one stays for
    /// when it is wanted again.
    fn choose(&mut self, counting: bool, barred: bool) {
        if self.counting != counting {
            std::mem::swap(&mut self.now, &mut self.other);
            self.counting = counting;
        }
        self.barred = barred;
        self.ask();
        self.settle();
    }
    /// Want the code from the compiler, unless it was asked before.
    fn ask(&mut self) {
        if self.compiler.is_some() && !self.now.asked && self.now.tier.is_none() {
            self.now.pending = Some(Pending::Wanted);
            self.now.asked = true;
        }
    }
}
#[derive(Default)]
pub(super) struct NativeSlot {
    now: Compiled,
    /// The code that counts while `now` does not, and the other way round.
    other: Compiled,
    /// Whether `now` is the code that counts.
    counting: bool,
    /// Whether something counts another program, which leaves everything to the
    /// interpreter.
    barred: bool,
    /// The functions a debugger looks at.
    watched: Option<Arc<[bool]>>,
    /// Which functions to hand over, from what is above. Compiled code reads it.
    ready: Box<[bool]>,
    compiler: Option<Arc<dyn NativeCompiler>>,
    /// Whether the code has ways into the middle of functions.
    pub(super) joins: bool,
    /// Whether the innermost frame goes on behind something it waited for.
    pub(super) resumed: bool,
    /// How often a frame went on in compiled code.
    joined: u64,
    /// Site of the fault a compiled call just raised, until it is recorded.
    pub(super) site: Option<Site>,
    /// VM calls made by compiled code that are still running.
    pub(super) nested: u32,
    /// Lowest stack address compiled frames may reach; 0 outside native code.
    pub(super) stack_limit: u64,
    /// First register no compiled frame uses.
    top: usize,
    /// Frames below the ones of the innermost run, compiled ones included.
    pub(super) below: usize,
    /// Whether compiled code waits for what the innermost run gives, see [`Vm::call_nested`].
    pub(super) is_waited_for: bool,
    /// Frames on their way to the interpreter, the innermost one first.
    left: Vec<LeftFrame>,
    next: Option<Next>,
    /// Where an exit writes what it hands over.
    exit: Vec<u64>,
    /// Memory for the registers of the next frame that is left, empty.
    spare: Vec<Value>,
    /// Empty lists for the frames and the registers of the next calls out of
    /// compiled code, so that a call does not ask for memory each time.
    rooms: Vec<(Vec<Frame>, Vec<Value>)>,
    /// See [`Vm::next_epoch`].
    epoch: u64,
    /// How often it changed what compiled code runs.
    pub(super) changes: u64,
    pub(super) hooks: HookRows,
    /// What compiled code found out about methods, for one epoch.
    methods: Vec<u64>,
}

pub(super) enum Entered {
    /// A frame was pushed; keep interpreting.
    Frame,
    /// The compiled tier already produced the result.
    Value(Value),
    Fault(Reason),
    /// See [`Vm::take_over`].
    Left,
}

impl Vm {
    /// Run compiled functions natively from now on. Returns whether the tier
    /// was accepted; code of another program is not.
    pub fn install_native(&mut self, tier: Arc<dyn NativeTier>) -> bool {
        if self.current.is_some()
            || !(std::ptr::eq(tier.program(), &*self.program)
                // Debug symbols come with registers of their own.
                || tier.program().symbols().is_some() == self.program.symbols().is_some()
                    && tier.program().mir() == self.program.mir())
        {
            return false;
        }
        let mir = self.program.mir();
        // Anywhere else a call of a thread function starts a task.
        let worker = self.concurrency.is_worker_isolate;
        let runs = mir.functions.iter().map(|(id, f)| {
            f.params.len() <= NATIVE_ARGS
                && !self.is_initializer(id)
                && (worker || !self.program.is_thread_function(id))
                && tier.runs(id)
        });
        let mut joins: BTreeMap<FnId, Vec<Way>> = BTreeMap::new();
        for (join, &(function, pc)) in tier.joins().iter().enumerate() {
            let short = 0;
            joins.entry(function).or_default().push(Way { pc, join, short });
        }
        let made = Compiled {
            runs: runs.collect(),
            joins,
            pending: None,
            asked: true,
            tier: Some(tier.clone()),
        };
        match tier.counts() == self.native.counting {
            true => self.native.now = made,
            false => self.native.other = made,
        }
        self.choose_native();
        self.heap.forget_known();
        true
    }
    /// The code this machine has, that which counts and that which does not.
    pub(crate) fn native_tiers(&self) -> Vec<Arc<dyn NativeTier>> {
        let both = [&self.native.now, &self.native.other];
        both.into_iter().filter_map(|c| c.tier.clone()).collect()
    }
    /// Run in the code another machine has, and in no other.
    pub(crate) fn adopt_native(&mut self, tiers: &[Arc<dyn NativeTier>]) {
        let own = self.native_tiers();
        let same = |a: &Arc<dyn NativeTier>| tiers.iter().any(|b| Arc::ptr_eq(a, b));
        if !own.iter().all(same) {
            self.remove_native();
        }
        for tier in tiers {
            if !self.native_tiers().iter().any(|own| Arc::ptr_eq(own, tier)) {
                self.install_native(tier.clone());
            }
        }
    }
    /// Take the code that goes with whether something counts.
    pub(super) fn choose_native(&mut self) {
        let counts = self.counters.as_ref();
        let barred = counts.is_some_and(|c| !Arc::ptr_eq(&c.program, &self.program));
        self.native.choose(counts.is_some(), barred);
        if let (Some(c), Some(tier)) = (&mut self.counters, &self.native.now.tier) {
            c.makes = tier.makes().to_vec();
        }
    }
    /// Have the program compiled while it already runs, and the ones that
    /// replace it in a reload too. Calls run natively from the moment their
    /// code is there. Which call is the first makes no difference to results,
    /// step counts or faults.
    pub fn compile_with(&mut self, compiler: Arc<dyn NativeCompiler>) {
        self.remove_native();
        self.native.compiler = Some(compiler);
        self.native.ask();
    }
    /// Wait for the compiler, but not longer than `at_most`. Returns whether
    /// there is compiled code.
    pub fn await_native(&mut self, at_most: Duration) -> bool {
        self.start_compiler();
        if self.current.is_none()
            && let Some(Pending::Running(at_work)) = &self.native.now.pending
            && let Ok(tier) = at_work.done.recv_timeout(at_most)
        {
            self.take_compiled(tier);
        }
        self.has_native()
    }
    fn start_compiler(&mut self) {
        if let (Some(Pending::Wanted), Some(compiler)) =
            (&self.native.now.pending, self.native.compiler.clone())
        {
            let counting = self.native.counting;
            let (give, done) = channel();
            let program = self.program.clone();
            let stop = Stop::default();
            let at_work = AtWork { done, stop: stop.clone() };
            let thread = std::thread::Builder::new().name("hidl compiler".into());
            let started = thread.spawn(move || {
                // Nobody waits if the program changed in the meantime.
                let _ = give.send(hidl_compiler::phases::timed("machine code", || match counting {
                    true => compiler.compile_counting(program, &stop),
                    false => compiler.compile(program, &stop),
                }));
            });
            self.native.now.pending = started.is_ok().then_some(Pending::Running(at_work));
        }
    }
    fn take_compiled(&mut self, tier: Option<Arc<dyn NativeTier>>) {
        self.native.now.pending = None;
        if let Some(tier) = tier {
            self.install_native(tier);
        }
    }
    #[cold]
    pub(super) fn poll_compiler(&mut self) {
        self.start_compiler();
        // A coroutine of a replaced program is running.
        if self.current.is_some() {
            return;
        }
        if let Some(Pending::Running(at_work)) = &self.native.now.pending {
            match at_work.done.try_recv() {
                Ok(tier) => hidl_compiler::phases::timed("machine code taken", || self.take_compiled(tier)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.native.now.pending = None,
            }
        }
    }
    /// Compile again, because the program is another one.
    // Only some features replace a program or a machine.
    #[allow(dead_code)]
    pub(super) fn recompile(&mut self) {
        match self.native.compiler.take() {
            Some(compiler) => self.compile_with(compiler),
            None => self.remove_native(),
        }
    }
    /// Go on with the compiled code of the machine this one takes the place of.
    #[allow(dead_code)]
    pub(super) fn inherit_native(&mut self, from: &mut Vm) {
        let before = std::mem::take(&mut from.native);
        self.native.compiler = before.compiler;
        if Arc::ptr_eq(&self.program, &from.program) {
            self.native.now = before.now;
            self.native.other = before.other;
            self.native.counting = before.counting;
            self.choose_native();
        } else {
            self.recompile();
        }
    }
    /// Interpret everything again.
    pub fn remove_native(&mut self) {
        self.native = NativeSlot {
            counting: self.native.counting,
            barred: self.native.barred,
            changes: self.native.changes + 1,
            ..NativeSlot::default()
        };
    }
    pub fn has_native(&self) -> bool {
        self.native.now.tier.is_some()
    }

    #[inline(always)]
    pub(super) fn native_ready(&mut self, id: FnId) -> bool {
        if self.native.now.pending.is_some() {
            self.poll_compiler();
        }
        self.native.ready.get(id.0 as usize) == Some(&true)
            && self.current.is_none()
            && !self.stepping()
    }
    /// Whether compiled code may run without a look at each call.
    pub(super) fn native_runs(&mut self) -> bool {
        if self.native.now.pending.is_some() {
            self.poll_compiler();
        }
        self.native.now.tier.is_some()
            && self.current.is_none()
            && self.counters.is_none()
            && !self.stepping()
    }
    pub(super) fn call_native_hooks(&mut self, calls: &mut HookCalls<'_>) -> Option<NativeOutcome> {
        let tier = self.native.now.tier.clone()?;
        tier.call_hooks(self, calls)
    }
    /// What becomes of a call that compiled code did not finish by itself.
    pub(super) fn settle_native(&mut self, outcome: NativeOutcome) -> Host<Value> {
        match outcome {
            NativeOutcome::Value(v) => Ok(v),
            NativeOutcome::Fault(reason, site) => self.record(reason, site),
            NativeOutcome::Left => self.go_on_left(),
            NativeOutcome::Declined => unreachable!("the VM makes that call"),
        }
    }
    /// Whether a debugger wants to see every instruction of the next frame.
    #[inline(always)]
    fn stepping(&self) -> bool {
        #[cfg(feature = "debugger")]
        return self.looks_above();
        #[cfg(not(feature = "debugger"))]
        false
    }

    /// Hand a call over. `None` means the VM has to interpret it.
    pub(super) fn call_native(
        &mut self,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
    ) -> Option<Entered> {
        let tier = self.native.now.tier.clone()?;
        self.charged();
        let outcome = tier.call(self, id, args, closure);
        if let Some(c) = &mut self.counters {
            // What compiled code made on the way is no business of the caller.
            c.last = None;
        }
        match outcome {
            NativeOutcome::Declined => None,
            NativeOutcome::Value(v) => Some(Entered::Value(v)),
            NativeOutcome::Fault(reason, site) => {
                self.native.site = Some(site);
                Some(Entered::Fault(reason))
            }
            NativeOutcome::Left => Some(Entered::Left),
        }
    }

    /// How often a frame of the interpreter went on in compiled code.
    #[doc(hidden)]
    pub fn joined(&self) -> u64 {
        self.native.joined
    }

    /// Go on with the innermost frame in compiled code, if there is a way in at
    /// `pc`. Its frame is gone then.
    #[cold]
    pub(super) fn join_native(&mut self, pc: u32) -> Option<Entered> {
        let frame = self.frames.last()?;
        let (function, base) = (frame.function, frame.base);
        let at = |way: &&mut Way| way.pc == pc;
        let way = self.native.now.joins.get_mut(&function)?.iter_mut().find(at)?;
        if way.short >= SHORT {
            way.short += 1;
            if way.short < SHORT + LATER {
                return None;
            }
            way.short = SHORT - 1;
        }
        let join = way.join;
        let watched = self.native.watched.as_ref();
        let watched = watched.and_then(|w| w.get(function.0 as usize)) == Some(&true);
        #[cfg(feature = "debugger")]
        let looked_at = self.looks_here();
        #[cfg(not(feature = "debugger"))]
        let looked_at = false;
        let depth = self.frames.len() as u32 - 1;
        if watched
            || self.current.is_some()
            || looked_at
            || self.handlers.last().is_some_and(|h| h.frame == depth)
        {
            return None;
        }
        let tier = self.native.now.tier.clone()?;
        self.charged();
        let frame = self.frames.pop()?;
        let before = self.steps;
        let outcome = tier.join(self, join, base);
        if let Some(c) = &mut self.counters {
            c.last = None;
        }
        if matches!(outcome, NativeOutcome::Declined) {
            self.frames.push(frame);
            return None;
        }
        self.native.joined += 1;
        // Compiled code of Release does not count its steps, so there every way
        // stays open. What it hands the frame over for costs far more there.
        let far = self.steps.saturating_sub(before) >= STEPS
            || self.program.profile() == Profile::Release
            || !matches!(outcome, NativeOutcome::Left);
        let ways = self.native.now.joins.get_mut(&function);
        if let Some(way) = ways.into_iter().flatten().find(|way| way.pc == pc) {
            way.short = if far { 0 } else { way.short + 1 };
        }
        self.join_block(function, pc);
        self.regs.truncate(base);
        Some(match outcome {
            NativeOutcome::Value(v) => Entered::Value(v),
            _ => Entered::Left,
        })
    }

    /// Hand a frame over, the innermost one first. `pc` is the instruction the
    /// frame is at, and `fill` writes its registers. It gets what
    /// [`Self::exit_words`] holds as well.
    #[doc(hidden)]
    pub fn leave_frame(
        &mut self,
        function: FnId,
        pc: u32,
        fill: impl FnOnce(&mut Self, &[u64], &mut [Value]),
    ) {
        let count = self.program.entry(function).map_or(0, |e| e.registers);
        // A routine that waits in every tick would allocate these each time.
        let mut regs = std::mem::take(&mut self.native.spare);
        regs.resize(count, Value::Null);
        // Compiled code knows where the words are, so they come back in place.
        let words = std::mem::take(&mut self.native.exit);
        fill(self, &words, &mut regs);
        self.native.exit = words;
        self.native.next.get_or_insert(Next::Run);
        self.native.left.push(LeftFrame {
            function,
            pc,
            regs,
            handlers: Vec::new(),
            mark: None,
        });
    }
    /// Whether frames are on their way to the interpreter.
    #[doc(hidden)]
    #[inline]
    pub fn leaving(&self) -> bool {
        self.native.next.is_some()
    }
    /// Raise `reason` at the innermost frame left, instead of running the
    /// instruction it is at.
    #[doc(hidden)]
    pub fn leave_with(&mut self, reason: Reason) {
        self.native.next = Some(Next::Raise(reason));
    }
    /// Room for the values of one exit, `words` long.
    #[doc(hidden)]
    #[inline]
    pub fn exit_words(&mut self, words: usize) -> &mut [u64] {
        if self.native.exit.len() < words {
            self.native.exit.resize(words, 0);
        }
        &mut self.native.exit
    }
    /// A number for the time until script values may be elsewhere. No two calls
    /// of compiled code have one in common.
    #[doc(hidden)]
    #[inline]
    pub fn next_epoch(&mut self) -> u64 {
        self.native.epoch += 1;
        self.native.epoch
    }
    /// Memory compiled code keeps from call to call, `words` long and zero at
    /// first.
    #[doc(hidden)]
    #[inline]
    pub fn method_words(&mut self, words: usize) -> *mut u64 {
        if self.native.methods.len() < words {
            self.native.methods = vec![0; words];
        }
        self.native.methods.as_mut_ptr()
    }
    #[doc(hidden)]
    #[inline]
    pub fn set_steps(&mut self, steps: u64) {
        self.steps = steps;
    }
    /// Frames below the next one, counting those of compiled code.
    #[doc(hidden)]
    pub fn depth(&self) -> usize {
        self.native.below + self.frames.len()
    }

    /// Leave the frames of this run to whoever runs below compiled code.
    pub(super) fn leave_run(&mut self, next: Next) -> Host<Value> {
        let mut regs = std::mem::take(&mut self.regs);
        let handlers = std::mem::take(&mut self.handlers);
        let mut marks = std::mem::take(&mut self.marks);
        for (i, frame) in std::mem::take(&mut self.frames).iter().enumerate().rev() {
            self.native.left.push(LeftFrame {
                function: frame.function,
                pc: frame.pc,
                regs: regs.split_off(frame.base),
                handlers: handlers
                    .iter()
                    .filter(|h| h.frame as usize == i)
                    .map(|h| (h.pc, h.dst))
                    .collect(),
                mark: marks.pop_if(|mark| mark.frame == i),
            });
        }
        self.native.next = Some(next);
        Err(Trap::Busy)
    }

    /// [`Self::fail`] where no `try` of this run took the fault. One of the
    /// frames below compiled code still may.
    #[cold]
    pub(super) fn raise(&mut self, reason: Reason) -> Host<Value> {
        if self.native.nested > 0 {
            return self.leave_run(Next::Raise(reason));
        }
        self.fail(reason)
    }

    /// Put the frames compiled code left on top of those of this run. The run
    /// goes on with them, unless this returns how it ends.
    #[cold]
    pub(super) fn take_over(&mut self, p: &Program) -> Option<Host<Value>> {
        let mut all = std::mem::take(&mut self.native.left);
        for mut left in all.drain(..).rev() {
            let frame = self.frames.len() as u32;
            self.marks.extend(left.mark.map(|mark| mark.moved(frame as usize)));
            let handlers = left.handlers.into_iter();
            self.handlers.extend(handlers.map(|(pc, dst)| Handler { frame, pc, dst }));
            self.frames.push(Frame {
                function: left.function,
                version: p.entry(left.function).map_or(0, |e| e.version),
                pc: left.pc,
                base: self.regs.len(),
            });
            if self.regs.is_empty() {
                std::mem::swap(&mut self.regs, &mut left.regs);
            } else {
                self.regs.append(&mut left.regs);
            }
            if left.regs.capacity() > self.native.spare.capacity() {
                self.native.spare = left.regs;
            }
        }
        self.native.left = all;
        match self.native.next.take()? {
            // Where a loop is interpreted this was done before it went on, and both have to leave the same heap.
            Next::Run if self.native.nested == 0 && self.cancel.is_full() => self.tidy().err().map(Err),
            Next::Run => None,
            Next::Raise(reason) => {
                match self.unwind(p, reason) {
                    Ok(Taken::Now) => None,
                    #[cfg(feature = "debugger")]
                    Ok(Taken::AfterPause) => Some(self.pause()),
                    Err(reason) => Some(self.fail(reason)),
                }
            }
            Next::Fail(reason) => Some(self.fail(reason)),
            Next::Suspend(waiting, task) => {
                // Putting the frames aside is part of the `await`.
                if let Some(top) = self.frames.last() {
                    self.charge_place(top.function, top.pc);
                }
                let end = self.suspend(waiting, task);
                self.charged();
                end
            }
            #[cfg(feature = "debugger")]
            Next::Stop => Some(self.pause()),
        }
    }
    /// Finish a call that a tier answered with [`NativeOutcome::Left`], for a
    /// host that called the tier itself.
    #[doc(hidden)]
    pub fn finish_left(&mut self) -> Host<Value> {
        // Such a host didn't say when it began, so all that is there now counts as its own.
        self.made_before = self.heap.state.nursery.len();
        let program = self.program.clone();
        match self.take_over(&program) {
            Some(end) => end,
            None => self.run(&program),
        }
    }

    /// [`Self::call_native`] with the arguments in registers of the caller.
    pub(super) fn call_native_regs(
        &mut self,
        id: FnId,
        base: usize,
        args: &[Reg],
        closure: Option<Handle<Closure>>,
    ) -> Option<Entered> {
        let mut values = [const { Value::Null }; NATIVE_ARGS];
        if args.len() > values.len() {
            return None;
        }
        for (value, &r) in values.iter_mut().zip(args) {
            *value = scalar_clone(&self.regs[base + r as usize]);
        }
        self.call_native(id, &values[..args.len()], closure)
    }

    /// Interpret `id` on behalf of compiled code, with `below` frames under it. `is_waited_for` says that the next thing it does
    /// is to wait for what comes of it, as in `await load()`.
    /// The interrupted frames wait untouched. In Release a fault is returned
    /// instead of logged: the compiled caller unwinds first, then the outer VM
    /// reports it. The other profiles keep the frames for the outer VM.
    #[doc(hidden)]
    pub fn call_nested(
        &mut self,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
        below: usize,
        is_waited_for: bool,
    ) -> std::result::Result<Value, Broken> {
        let (room, registers) = self.native.rooms.pop().unwrap_or_default();
        let frames = std::mem::replace(&mut self.frames, room);
        let handlers = std::mem::take(&mut self.handlers);
        let marks = std::mem::take(&mut self.marks);
        let regs = std::mem::replace(&mut self.regs, registers);
        let before = self.fault.take();
        let below = std::mem::replace(&mut self.native.below, below);
        let is_waited_for = std::mem::replace(&mut self.native.is_waited_for, is_waited_for);
        self.native.nested += 1;
        let result = self.enter(id, args, closure);
        self.native.nested -= 1;
        self.native.below = below;
        self.native.is_waited_for = is_waited_for;
        let mut room = std::mem::replace(&mut self.frames, frames);
        self.handlers = handlers;
        self.marks = marks;
        let mut registers = std::mem::replace(&mut self.regs, regs);
        // What one deep call needed is not kept for ever.
        if registers.capacity() <= ROOM {
            room.clear();
            registers.clear();
            self.native.rooms.push((room, registers));
        }
        let fault = std::mem::replace(&mut self.fault, before);
        match (fault, result) {
            // Without a frame it was refused at the entry.
            _ if self.native.next.is_some() => Err(match self.native.left.is_empty() {
                true => match self.native.next.take() {
                    Some(Next::Fail(reason)) => Broken::Refused(reason),
                    _ => Broken::Refused(Reason::Invalid),
                },
                false => Broken::Left,
            }),
            (Some(f), _) => Err(Broken::Fault(f.reason, f.site)),
            (None, Ok(v)) => Ok(v),
            // Release only calls functions that cannot suspend.
            (None, Err(_)) => {
                let f = &self.program.mir().functions[id];
                let site = Site {
                    file: f.source.0 as usize,
                    span: f.span,
                };
                Err(Broken::Fault(Reason::Invalid, site))
            }
        }
    }

    /// Call a host method bound to its receiver (see
    /// [`ClosureData::BOUND_HOST`]). Compiled code uses this for the method
    /// slot of an object, which the interpreter reaches through `CallDyn`.
    #[doc(hidden)]
    pub fn call_bound(
        &mut self,
        h: Handle<Closure>,
        args: &[Value],
    ) -> std::result::Result<Value, Reason> {
        #[cfg(feature = "bindings")]
        {
            self.call_bound_host(h, args)
        }
        #[cfg(not(feature = "bindings"))]
        {
            let _ = (h, args);
            Err(Reason::FunctionRemoved)
        }
    }

    /// Start handing out registers for dynamic values of compiled code, behind
    /// those in use. Returns what [`Self::close_registers`] wants back.
    #[doc(hidden)]
    pub fn open_registers(&mut self) -> [usize; 2] {
        let before = std::mem::replace(&mut self.native.top, self.regs.len());
        [self.regs.len(), before]
    }
    #[doc(hidden)]
    pub fn close_registers(&mut self, [length, before]: [usize; 2]) {
        self.regs.truncate(length);
        self.native.top = before;
    }
    /// The first of `count` registers for a compiled frame. They hold whatever
    /// an earlier frame left there.
    #[doc(hidden)]
    #[inline]
    pub fn claim_registers(&mut self, count: usize) -> usize {
        let start = self.native.top;
        self.native.top += count;
        if self.regs.len() < self.native.top {
            self.regs.resize(self.native.top, Value::Null);
        }
        start
    }
    /// Give back the registers from `start` on. Their values stay readable
    /// until the next claim.
    #[doc(hidden)]
    #[inline]
    pub fn release_registers(&mut self, start: usize) {
        self.native.top = start;
    }
    #[doc(hidden)]
    #[inline]
    pub fn register(&mut self, at: usize) -> &mut Value {
        &mut self.regs[at]
    }

    #[doc(hidden)]
    pub fn create_text(&mut self, text: &str) -> std::result::Result<Value, Reason> {
        Ok(Value::Text(self.heap.intern(text)?))
    }
    /// A script function that captures nothing.
    #[doc(hidden)]
    pub fn create_function(&mut self, id: FnId) -> std::result::Result<Value, Reason> {
        let program = self.program.clone();
        self.function_value(&program, id)
    }
    /// A member of the `core` tree, by the names on the way to it.
    #[doc(hidden)]
    pub fn core_member(&mut self, path: &str) -> std::result::Result<Value, Reason> {
        let mut at = self.eval(&Op::Core, Type::Dynamic, 0, &[])?;
        for name in path.split('.').filter(|name| !name.is_empty()) {
            let Value::Object(h) = at else {
                return Err(Reason::Member(name.into()));
            };
            let found = self.heap.object(h)?.get(name).cloned();
            at = found.ok_or_else(|| Reason::Member(name.into()))?;
        }
        Ok(at)
    }

    /// Run an instruction whose operands compiled code cannot hold, by the
    /// interpreter's rules. `args` are registers, one an operand. A call runs to
    /// its end, so compiled code has none that may suspend.
    #[doc(hidden)]
    pub fn run_dynamic(
        &mut self,
        function: FnId,
        inst: hidl_compiler::mir::Inst,
        args: &[Reg],
        below: usize,
    ) -> std::result::Result<Value, Broken> {
        self.charge(function, inst);
        let done = self.dynamic(function, inst, args, below);
        self.charged();
        done
    }
    fn dynamic(
        &mut self,
        function: FnId,
        inst: hidl_compiler::mir::Inst,
        args: &[Reg],
        below: usize,
    ) -> std::result::Result<Value, Broken> {
        let program = self.program.clone();
        let f = program.mir().functions.get(function);
        let Some((f, inst)) = f.and_then(|f| Some((f, f.insts.get(inst)?))) else {
            return Err(Broken::Refused(Reason::Invalid));
        };
        if args.len() != inst.args.len() {
            return Err(Broken::Refused(Reason::Invalid));
        }
        let value = match &inst.op {
            Op::Call | Op::CallDyn => self.call_dynamic(&program, f, inst, args, below)?,
            Op::Put => {
                let [target, key, value] = [0, 1, 2].map(|i| self.regs[args[i] as usize].clone());
                let written = written(f, inst.args[2]);
                let put = self.put_given(target, key, value, written);
                put.map_err(Broken::Refused)?;
                Value::Null
            }
            op => {
                let ty = f.values[inst.result].ty;
                self.eval_dynamic(&program, op, ty, args).map_err(Broken::Refused)?
            }
        };
        if value.is_reference() {
            self.heap.validate(&value).map_err(|e| Broken::Failed(e.into()))?;
        }
        Ok(value)
    }

    fn eval_dynamic(&mut self, p: &Program, op: &Op, ty: Type, args: &[Reg]) -> Result<Value> {
        let reg = |i: usize| &self.regs[args[i] as usize];
        Ok(match op {
            Op::Box | Op::Literal(..) | Op::Copy => reg(0).clone(),
            Op::Int(n) => Value::Int(*n),
            Op::Bool(v) => Value::Bool(*v),
            Op::Str(text) => Value::Text(self.heap.literal(text)?),
            Op::Function(id) => self.function_value(p, *id)?,
            Op::Not => match reg(0) {
                Value::Bool(v) => Value::Bool(!v),
                _ => return Err(Reason::Invalid),
            },
            Op::Load(g) => {
                self.globals[p.global_slot(*g)].clone().ok_or(Reason::Uninitialized)?
            }
            Op::Member(name) => match reg(0) {
                Value::Object(h) => match self.heap.object(*h)?.get(name) {
                    Some(value) => value.clone(),
                    None => return Err(self.missing(*h, name)),
                },
                &Value::Frozen(h) => self.frozen_member(h, name)?,
                other => {
                    let other = other.clone();
                    match self.list_method(&other, name) {
                        Some(bound) => bound?,
                        None => self.member(&other, name)?,
                    }
                }
            },
            Op::Binary(op) => self.binary_slow(*op, reg(0), reg(1))?,
            Op::LoadSlot { class_id, slot } => self.load_slot(p, reg(0), *class_id, *slot)?,
            Op::StoreSlot { class_id, slot } => {
                self.store_slot(p, 0, [args[0], args[1]], *class_id, *slot)?;
                Value::Null
            }
            Op::VariantTagEq { tag } => Value::Bool(self.variant_is(p, reg(0), *tag)?),
            Op::VariantPayload { index } => self.variant_payload(reg(0), *index)?,
            Op::MakeVariantTag { enum_id, tag } => self.make_variant(p, 0, args, *enum_id, *tag)?,
            Op::List => {
                let items = args.iter().map(|&r| self.regs[r as usize].clone());
                Value::List(self.heap.list_literal(items)?)
            }
            op => self.eval(op, ty, 0, args)?,
        })
    }

    fn call_dynamic(
        &mut self,
        p: &Program,
        f: &hidl_compiler::mir::Function,
        inst: &hidl_compiler::mir::InstData,
        args: &[Reg],
        below: usize,
    ) -> std::result::Result<Value, Broken> {
        let here = Broken::Refused;
        #[cfg(feature = "bindings")]
        if matches!(inst.op, Op::CallDyn)
            && let Some((name, route, export)) = self.hosts.get(&self.regs[args[0] as usize])
        {
            return self.call_host(0, args, name, route, export).map_err(Broken::Failed);
        }
        let callee = match &self.regs[args[0] as usize] {
            Value::Closure(h) => *h,
            value => return Err(here(Reason::uncalled(value))),
        };
        let function = self.heap.closure(callee).map_err(|e| here(e.into()))?.function;
        let Some(id) = p.dispatch(function) else {
            // A host method or a list method bound to its receiver, which
            // pushes no frame.
            if function == crate::ClosureData::BOUND_LIST {
                let values = args[1..].iter().map(|&r| self.regs[r as usize].clone());
                let values: Vec<Value> = values.collect();
                let written = inst.args.get(1).and_then(|&v| written(f, v));
                return self.call_bound_list(callee, &values, written).map_err(Broken::Failed);
            }
            return match self.invoke(p, 0, args) {
                Ok(Entered::Value(value)) => Ok(value),
                Ok(Entered::Fault(reason)) => Err(Broken::Failed(reason)),
                Err(reason) => Err(here(reason)),
                Ok(Entered::Frame | Entered::Left) => unreachable!("only script functions have frames"),
            };
        };
        let mut values = [const { Value::Null }; NATIVE_ARGS];
        let Some(values) = values.get_mut(..args.len() - 1) else {
            return Err(here(Reason::Invalid));
        };
        let id = p.called_with(id, values.len());
        // Checked here, because the interpreter reports them at the call.
        let entry = p.entry(id).ok_or(here(Reason::Invalid))?;
        if entry.params.len() != values.len() {
            return Err(here(super::reason::miscounted(entry.params.len(), values.len())));
        }
        if self.is_initializer(id) {
            return Err(here(Reason::Invalid));
        }
        let given = args[1..].iter().zip(&inst.args[1..]);
        for ((value, (&r, &v)), &ty) in values.iter_mut().zip(given).zip(&entry.params) {
            *value = scalar_clone(&self.regs[r as usize]);
            if let Some((short, long)) = written(f, v)
                && let Some(float) = super::ops::float(ty, short, long)
            {
                *value = float;
            }
            match super::typed::widened(value, ty) {
                Some(wider) => *value = wider,
                None => self.guard(value, ty).map_err(here)?,
            }
        }
        if !self.concurrency.is_worker_isolate && p.is_thread_function(id) {
            return self.spawn_task_fn(id, values).map_err(here);
        }
        let is_waited_for = !p.mir().in_place.is_empty() && f.is_awaited(inst.result);
        self.call_nested(id, values, Some(callee), below, is_waited_for)
    }

    /// Lowest stack address compiled code may use, kept across nested calls.
    #[doc(hidden)]
    pub fn native_stack_limit(&mut self) -> &mut u64 {
        &mut self.native.stack_limit
    }
    #[doc(hidden)]
    pub fn cancel_flag(&self) -> *const u8 {
        self.cancel.byte()
    }
    #[doc(hidden)]
    pub fn global_slots(&mut self) -> &mut [Option<Value>] {
        &mut self.globals
    }
    #[doc(hidden)]
    #[inline]
    pub fn limits(&self) -> Limits {
        self.limits
    }
    /// How many instructions may have run when compiled code hands over. Release
    /// has no budget.
    #[doc(hidden)]
    #[inline]
    pub fn step_limit(&self) -> u64 {
        if self.program.profile() == Profile::Release {
            return u64::MAX;
        }
        #[cfg(feature = "debugger")]
        return self.limits.steps.min(self.sight_end());
        #[cfg(not(feature = "debugger"))]
        self.limits.steps
    }
    /// What makes a program for a debugger pause, see `Vm::attention`.
    #[doc(hidden)]
    pub fn pause_flag(&self) -> *const u8 {
        #[cfg(feature = "debugger")]
        return std::ptr::from_ref(self.attention_flag()).cast();
        #[cfg(not(feature = "debugger"))]
        self.cancel.byte()
    }
    /// By function, whether compiled code may call it directly.
    #[doc(hidden)]
    #[inline]
    pub fn ready_flags(&self) -> &[bool] {
        &self.native.ready
    }
    /// Whether every module initialiser has run.
    #[inline]
    pub fn is_initialized(&self) -> bool {
        self.initialized >= self.program.mir().initializers.len()
    }
    /// Whether there is a `core`, or one that [`Self::core_member`] makes when compiled code first asks for it, as in a worker.
    #[doc(hidden)]
    #[inline]
    pub fn has_core(&self) -> bool {
        #[cfg(feature = "bindings")]
        return self.core.is_some() || !self.library.is_empty();
        #[cfg(not(feature = "bindings"))]
        self.core.is_some()
    }
    /// Whether the host's math functions are those of [`crate::prelude`].
    #[inline]
    pub fn has_math(&self) -> bool {
        #[cfg(feature = "bindings")]
        return self.bindings.has_math();
        #[cfg(not(feature = "bindings"))]
        false
    }
    /// The slot rules of `LoadSlot`, for a receiver compiled code cannot
    /// read directly.
    #[doc(hidden)]
    #[inline]
    pub fn read_slot(
        &self,
        v: &Value,
        class: u32,
        slot: u16,
    ) -> std::result::Result<Value, Reason> {
        self.load_slot(&self.program, v, class, slot)
    }
    #[doc(hidden)]
    pub fn write_slot(
        &mut self,
        v: &Value,
        class: u32,
        slot: u16,
        value: Value,
    ) -> std::result::Result<(), Reason> {
        let program = self.program.clone();
        self.put_slot(&program, v, class, slot, value)
    }
    #[doc(hidden)]
    pub fn write_global(&mut self, g: Global, value: Value) -> std::result::Result<(), Reason> {
        let slot = &mut self.globals[self.program.global_slot(g)];
        if slot.is_none() {
            return Err(Reason::Uninitialized);
        }
        self.heap.validate(&value)?;
        *slot = Some(value);
        Ok(())
    }
    #[doc(hidden)]
    pub fn check_type(&self, v: &Value, ty: Type) -> std::result::Result<(), Reason> {
        self.guard(v, ty)
    }
    #[doc(hidden)]
    pub fn create_buffer(
        &mut self,
        elem: hidl_compiler::mir::BufferElem,
        len: i64,
    ) -> std::result::Result<Value, Reason> {
        self.new_buffer(elem, len)
    }
    /// `[a, b, c]` as a `list<el>`. The items must be `el` values.
    #[doc(hidden)]
    pub fn create_list(
        &mut self,
        el: hidl_compiler::mir::Element,
        items: Vec<Value>,
    ) -> std::result::Result<Value, Reason> {
        self.list_new(el, items.into_iter())
    }
    /// The list a `for` loop walks while its body changes the original.
    #[doc(hidden)]
    pub fn copy_list(
        &mut self,
        list: &Value,
        el: hidl_compiler::mir::Element,
    ) -> std::result::Result<Value, Reason> {
        self.list_copy(list, el)
    }
    /// The rules of `ListPop` for a list whose elements are `ty`.
    #[doc(hidden)]
    pub fn pop_list(&mut self, list: &Value, ty: Type) -> std::result::Result<Value, Reason> {
        self.list_pop(list, ty)
    }
    /// A record of shape `id` with its fields in the order given, of which the
    /// source spelled out the first `supplied`, or all.
    #[doc(hidden)]
    pub fn create_record<'a>(
        &mut self,
        id: u32,
        fields: impl Iterator<Item = (&'a str, Value)>,
        supplied: Option<u32>,
    ) -> std::result::Result<Value, Reason> {
        let program = self.program.clone();
        let name = program.mir().records.get(id as usize);
        let name = name.ok_or(Reason::Invalid)?;
        let object = self.heap.alloc_object()?;
        for (key, value) in fields {
            self.heap.set_field(object, key, value)?;
        }
        self.heap.seal_record(object, name)?;
        if let Some(count) = supplied {
            self.heap.mark_supplied(object, count as usize)?;
        }
        Ok(Value::Object(object))
    }
    /// Allocate the immutable case `tag` of an enum.
    #[doc(hidden)]
    pub fn create_variant(
        &mut self,
        enum_id: u32,
        tag: u32,
        payload: impl ExactSizeIterator<Item = Value>,
    ) -> std::result::Result<Handle<Object>, Reason> {
        if payload.len() == 0 {
            let program = self.program.clone();
            return self.bare_case(&program, enum_id, tag);
        }
        let case = self.alloc_variant(None, enum_id, tag, payload)?;
        self.heap.learn_sealed(case, tag);
        Ok(case)
    }
    /// By tag, the cases without payload that exist already. The table is
    /// another one after the program changed.
    #[doc(hidden)]
    #[inline]
    pub fn shared_cases(&mut self) -> *const SharedCase {
        if self.heap.state.cases.is_empty() {
            self.heap.state.cases = Self::case_table(&self.program);
        }
        self.heap.state.cases.as_ptr()
    }
    /// [`Self::write_slot`] for an instance that has its class tag and the
    /// declared slots, or else the value back.
    #[doc(hidden)]
    #[inline]
    pub fn replace_slot(
        &mut self,
        h: Handle<Object>,
        tag: u32,
        count: usize,
        slot: u16,
        value: Value,
    ) -> std::result::Result<(), Value> {
        if self.heap.tagged_slots(h, tag, count).is_none() {
            return Err(value);
        }
        self.heap.replace_value(h, usize::from(slot), value)
    }
}

/// The bits of a value that is a number written out in the source.
fn written(f: &hidl_compiler::mir::Function, v: hidl_compiler::mir::Value) -> Option<(u32, u64)> {
    let hidl_compiler::mir::Def::Inst(def) = f.values[v].def else {
        return None;
    };
    match f.insts[def].op {
        Op::Literal(short, long) => Some((short, long)),
        _ => None,
    }
}
