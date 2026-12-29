//! What a debugger asks of the machine.
//!
//! [`Vm::debug_step`] runs one instruction at a time. An [`Observer`] is for
//! everything that need not see them all: it names the functions it wants to
//! look at, those are interpreted, and the rest runs as it does without a
//! debugger, compiled code included.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// Looks at the instructions of some functions before they run.
pub trait Observer: std::any::Any {
    /// The innermost frame of `vm` is at the instruction that runs next.
    /// Returns whether to pause there. Frames of compiled code further out are
    /// not among [`Vm::frames`], but [`Vm::depth`] counts them.
    fn before(&mut self, vm: &Vm) -> bool;
    /// The script wrote something, which [`Vm::take_output`] has.
    fn printed(&mut self, _vm: &mut Vm) {}
}
/// What an [`Observer`] wants to see.
#[derive(Clone)]
pub struct Sight {
    /// By function, whether it looks at the instructions.
    pub functions: Arc<[bool]>,
    /// It looks at every frame that has at most this many below and with it.
    pub depth: usize,
    /// Pause when this many instructions ran.
    pub until: u64,
    /// The program before [`Vm::prepare_symbols`], for what still runs in it.
    /// It looks at all of its instructions.
    pub before: Option<Arc<Program>>,
}
#[derive(Default)]
pub(super) struct Debug {
    observer: Option<Box<dyn Observer>>,
    sight: Option<Sight>,
    /// Whether the machine should pause where it can.
    attention: Arc<AtomicBool>,
    /// See [`Vm::hold_faults`].
    pub(super) holds: bool,
    /// See [`Vm::stop_at_caught`].
    pub(super) stops_at_caught: bool,
    /// See [`Vm::failing`].
    pub(super) failing: Option<(Reason, Site)>,
}

/// Who looks, while nobody should.
pub(super) struct PutAway(Debug);
impl Debug {
    pub(super) fn put_away(&mut self) -> PutAway {
        let attention = self.attention.clone();
        PutAway(std::mem::replace(self, Self { attention, ..Self::default() }))
    }
    pub(super) fn take_back(&mut self, PutAway(before): PutAway) {
        *self = Self { attention: self.attention.clone(), ..before };
    }
}

impl Vm {
    /// Only a program of Debug stands still where it fails, others end the call
    /// there. With this they do so too, and somebody can look at it before
    /// [`Self::abandon`]. It costs nothing until something fails.
    pub fn hold_faults(&mut self, on: bool) {
        self.debug.holds = on;
    }
    /// Pause also where something fails that a `try` takes, with
    /// [`Trap::DebugStop`] and all frames as they are there. Going on from
    /// there goes on in the `try`. It costs nothing until something fails.
    pub fn stop_at_caught(&mut self, on: bool) {
        self.debug.stops_at_caught = on;
    }
    /// Why and where something just failed, while the machine is paused for
    /// [`Self::stop_at_caught`].
    pub fn failing(&self) -> Option<(&Reason, Site)> {
        self.debug.failing.as_ref().map(|(reason, site)| (reason, *site))
    }
    /// Stop before the first instruction of the next entry, including
    /// initializers. Debug stops never consume or replenish the tick budget.
    pub fn debug_arm(&mut self) -> Host<()> {
        self.debuggable()?;
        self.debug_fuel = Some(0);
        Ok(())
    }
    fn debuggable(&self) -> Host<()> {
        match self.status != Status::Ready || self.program.profile() != Profile::Debug {
            true => Err(Trap::Busy),
            false => Ok(()),
        }
    }
    pub fn debug_step(&mut self) -> Host<Value> {
        if self.debug_fuel != Some(0) {
            return Err(Trap::Busy);
        }
        self.proceed(Some(1))
    }
    fn proceed(&mut self, fuel: Option<u8>) -> Host<Value> {
        if self.status != Status::Paused || self.fault.is_some() {
            return Err(Trap::Busy);
        }
        self.status = Status::Ready;
        self.debug_fuel = fuel;
        let program = self.program.clone();
        if let Some((reason, site)) = self.debug.failing.take() {
            self.take_failure(&program, reason, site);
        }
        let initializing = self.is_initializer(self.frames[0].function);
        let ended = self.run(&program);
        let value = self.concluded(ended)?;
        if initializing {
            self.initialized += 1;
            self.initialize()?;
            if let Some((id, args)) = self.deferred_entry.take() {
                return self.call(id, &args);
            }
        }
        Ok(value)
    }

    /// Run with an observer from the next entry on, or from where the machine
    /// is paused when [`Self::debug_go`] is called. It pauses with
    /// [`Trap::DebugStop`].
    pub fn debug_observe(&mut self, observer: Box<dyn Observer>, sight: Sight) {
        self.debug_fuel = None;
        self.native.watch(&sight.functions);
        self.debug.sight = Some(sight);
        self.debug.observer = Some(observer);
    }
    /// End what [`Self::debug_observe`] began. The machine is ready for
    /// [`Self::debug_step`] afterwards, where it is paused.
    pub fn debug_release(&mut self) -> Option<Box<dyn Observer>> {
        self.debug.sight = None;
        self.debug_fuel = Some(0);
        self.debug.observer.take()
    }
    /// The same for a machine that others go on to use as if nobody had looked.
    pub fn debug_detach(&mut self) -> Option<Box<dyn Observer>> {
        let observer = self.debug_release();
        self.debug_fuel = None;
        observer
    }
    /// Runs `f` as if nobody looked, for a call that can't stand still. Its breakpoints are passed over.
    pub fn debug_unseen<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let watched = (self.debug_fuel.take(), self.debug.put_away());
        let given = f(self);
        self.debug_fuel = watched.0;
        self.debug.take_back(watched.1);
        given
    }
    /// The program new calls run in, also while an older one still runs.
    pub fn newest_program(&self) -> &Arc<Program> {
        self.current.as_ref().unwrap_or(&self.program)
    }
    pub fn debug_go(&mut self) -> Host<Value> {
        if self.debug.sight.is_none() {
            return Err(Trap::Busy);
        }
        self.proceed(None)
    }
    /// Setting it makes a machine with an observer pause at the next turn of a
    /// loop or the next call, also from another thread. Whoever set it clears
    /// it.
    pub fn attention(&self) -> Arc<AtomicBool> {
        self.debug.attention.clone()
    }
    /// Listen to a flag another machine listened to before.
    pub fn share_attention(&mut self, attention: Arc<AtomicBool>) {
        self.debug.attention = attention;
    }
    /// Take over the compiled code of a machine that runs the same program, and whether its collections are checked.
    pub fn take_native(&mut self, from: &mut Vm) {
        self.inherit_native(from);
        self.heap.checks_collecting |= from.heap.checks_collecting;
    }

    /// Whether anything looks at the instructions of the innermost frame.
    pub(super) fn looks(&self, function: FnId) -> bool {
        self.debug_fuel.is_some()
            || self.debug.sight.as_ref().is_some_and(|sight| {
                sight.until != u64::MAX
                    || self.depth() <= sight.depth
                    || self.looks_in(sight, function)
            })
    }
    fn looks_in(&self, sight: &Sight, function: FnId) -> bool {
        match (&self.current, &sight.before) {
            (None, _) => sight.functions.get(function.0 as usize) == Some(&true),
            (Some(_), Some(before)) => Arc::ptr_eq(before, &self.program),
            (Some(_), None) => false,
        }
    }
    /// Whether a frame on top of the current ones would be looked at whatever
    /// it runs.
    #[inline]
    pub(super) fn looks_above(&self) -> bool {
        self.debug_fuel.is_some()
            || self
                .debug
                .sight
                .as_ref()
                .is_some_and(|s| self.depth() < s.depth)
    }
    /// Whether the innermost frame is looked at whatever it runs.
    pub(super) fn looks_here(&self) -> bool {
        let sight = self.debug.sight.as_ref();
        self.debug_fuel.is_some() || sight.is_some_and(|s| self.depth() <= s.depth)
    }
    /// Look at the instruction the innermost frame is at. Returns how the run
    /// ends if it pauses there.
    #[cold]
    #[inline(never)]
    pub(super) fn look(&mut self) -> Option<Host<Value>> {
        if let Some(fuel) = &mut self.debug_fuel {
            if *fuel == 0 {
                return Some(self.pause());
            }
            *fuel -= 1;
            return None;
        }
        let sight = self.debug.sight.as_ref()?;
        if self.steps >= sight.until {
            return Some(self.pause());
        }
        let function = self.frames.last()?.function;
        if self.depth() > sight.depth && !self.looks_in(sight, function) {
            return None;
        }
        let mut observer = self.debug.observer.take()?;
        let stop = observer.before(self);
        self.debug.observer = Some(observer);
        stop.then(|| self.pause())
    }
    /// Tell the observer what a function of the host wrote.
    #[inline]
    pub(super) fn show_output(&mut self) {
        if self.debug.observer.is_some() && self.heap.has_output() {
            self.show_new_output();
        }
    }
    #[cold]
    fn show_new_output(&mut self) {
        if let Some(mut observer) = self.debug.observer.take() {
            observer.printed(self);
            self.debug.observer = Some(observer);
        }
    }
    #[inline]
    pub(super) fn attended(&self) -> bool {
        self.debug.sight.is_some() && self.debug.attention.load(Ordering::Relaxed)
    }
    /// Hand all frames to whoever asked for the pause.
    #[cold]
    pub(super) fn pause(&mut self) -> Host<Value> {
        if self.native.nested > 0 {
            return self.leave_run(native::Next::Stop);
        }
        self.status = Status::Paused;
        Err(Trap::DebugStop)
    }
    pub(super) fn attention_flag(&self) -> &AtomicBool {
        &self.debug.attention
    }
    /// Compiled code may not run more instructions than this.
    pub(super) fn sight_end(&self) -> u64 {
        self.debug.sight.as_ref().map_or(u64::MAX, |s| s.until)
    }
}
