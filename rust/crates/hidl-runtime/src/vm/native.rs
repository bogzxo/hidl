//! The seam between the bytecode VM and a compiled tier (`hidl-native`,
//! `hidl-aot`). The VM hands a call over when the tier says it compiled the
//! function, and compiled code comes back through [`Vm::call_nested`].
//!
//! This side is safe code: a tier gets handles and slices, and the unsafe
//! part (raw pointers into them for the length of one call) stays in its crate.
use super::*;
use crate::Object;

/// How a compiled call ended.
pub enum NativeOutcome {
    /// Not run and nothing changed: the VM interprets the call instead.
    Declined,
    Value(Value),
    /// The fault the interpreter would have raised, at the same site.
    Fault(Reason, Site),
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
}

/// Most parameters a call may have to be handed over.
pub const NATIVE_ARGS: usize = 8;

#[derive(Default)]
pub(super) struct NativeSlot {
    tier: Option<Arc<dyn NativeTier>>,
    ready: Box<[bool]>,
    /// Site of the fault a compiled call just raised, until it is recorded.
    pub(super) site: Option<Site>,
    /// VM calls made by compiled code that are still running.
    pub(super) nested: u32,
    /// Lowest stack address compiled frames may reach; 0 outside native code.
    pub(super) stack_limit: u64,
}

pub(super) enum Entered {
    /// A frame was pushed; keep interpreting.
    Frame,
    /// The compiled tier already produced the result.
    Value(Value),
    Fault(Reason),
}

impl Vm {
    /// Run compiled functions natively from now on. Only Release does: the
    /// other profiles stop, step, count and patch, which needs bytecode frames.
    /// Returns whether the tier was accepted; code of another program is not.
    pub fn install_native(&mut self, tier: Arc<dyn NativeTier>) -> bool {
        if self.program.profile() != Profile::Release
            || self.current.is_some()
            || !(std::ptr::eq(tier.program(), &*self.program)
                || tier.program().mir() == self.program.mir())
        {
            return false;
        }
        let mir = self.program.mir();
        self.native.ready = mir
            .functions
            .iter()
            .map(|(id, f)| {
                f.params.len() <= NATIVE_ARGS
                    && !self.is_initializer(id)
                    && !self.program.is_thread_function(id)
                    && tier.runs(id)
            })
            .collect();
        self.native.tier = Some(tier);
        true
    }
    /// Interpret everything again.
    pub fn remove_native(&mut self) {
        self.native = NativeSlot::default();
    }
    pub fn has_native(&self) -> bool {
        self.native.tier.is_some()
    }

    #[inline(always)]
    pub(super) fn native_ready(&self, id: FnId) -> bool {
        self.native.ready.get(id.0 as usize) == Some(&true)
            && self.current.is_none()
            && self.counters.is_none()
    }

    /// Hand a call over. `None` means the VM has to interpret it.
    pub(super) fn call_native(
        &mut self,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
    ) -> Option<Entered> {
        let tier = self.native.tier.clone()?;
        match tier.call(self, id, args, closure) {
            NativeOutcome::Declined => None,
            NativeOutcome::Value(v) => Some(Entered::Value(v)),
            NativeOutcome::Fault(reason, site) => {
                self.native.site = Some(site);
                Some(Entered::Fault(reason))
            }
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
        for (value, &r) in values.iter_mut().zip(args) {
            *value = scalar_clone(&self.regs[base + r as usize]);
        }
        self.call_native(id, &values[..args.len()], closure)
    }

    /// Interpret `id` on behalf of compiled code. The interrupted frames wait
    /// untouched, and a fault is returned instead of logged or paused on: the
    /// compiled caller unwinds first, then the outer VM reports it.
    #[doc(hidden)]
    pub fn call_nested(
        &mut self,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
    ) -> std::result::Result<Value, (Reason, Site)> {
        let frames = std::mem::take(&mut self.frames);
        let handlers = std::mem::take(&mut self.handlers);
        let regs = std::mem::take(&mut self.regs);
        let before = self.fault.take();
        self.native.nested += 1;
        let result = self.enter(id, args, closure);
        self.native.nested -= 1;
        self.frames = frames;
        self.handlers = handlers;
        self.regs = regs;
        let fault = std::mem::replace(&mut self.fault, before);
        match (fault, result) {
            (Some(f), _) => Err((f.reason, f.site)),
            (None, Ok(v)) => Ok(v),
            // A tier only calls functions that cannot suspend.
            (None, Err(_)) => {
                let f = &self.program.mir().functions[id];
                let site = Site {
                    file: f.source.0 as usize,
                    span: f.span,
                };
                Err((Reason::Invalid, site))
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

    /// Lowest stack address compiled code may use, kept across nested calls.
    #[doc(hidden)]
    pub fn native_stack_limit(&mut self) -> &mut u64 {
        &mut self.native.stack_limit
    }
    #[doc(hidden)]
    pub fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel
    }
    #[doc(hidden)]
    pub fn global_slots(&mut self) -> &mut [Option<Value>] {
        &mut self.globals
    }
    #[doc(hidden)]
    pub fn limits(&self) -> Limits {
        self.limits
    }
    /// Whether every module initialiser has run.
    pub fn is_initialized(&self) -> bool {
        self.initialized >= self.program.mir().initializers.len()
    }
    #[doc(hidden)]
    pub fn has_core(&self) -> bool {
        self.core.is_some()
    }
    /// The slot rules of `LoadSlot`, for a receiver compiled code cannot
    /// read directly.
    #[doc(hidden)]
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
        let program = self.program.clone();
        self.alloc_variant(&program, enum_id, tag, payload)
    }
}
