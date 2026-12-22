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
    /// First register no compiled frame uses.
    top: usize,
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
    pub fn release_registers(&mut self, start: usize) {
        self.native.top = start;
    }
    #[doc(hidden)]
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
            at = self.member(&at, name)?;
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
    ) -> std::result::Result<Value, (Reason, Option<Site>)> {
        let program = self.program.clone();
        let f = program.mir().functions.get(function);
        let Some((f, inst)) = f.and_then(|f| Some((f, f.insts.get(inst)?))) else {
            return Err((Reason::Invalid, None));
        };
        if args.len() != inst.args.len() {
            return Err((Reason::Invalid, None));
        }
        let value = match &inst.op {
            Op::Call | Op::CallDyn => self.call_dynamic(&program, f, inst, args)?,
            op => {
                let ty = f.values[inst.result].ty;
                self.eval_dynamic(&program, op, ty, args).map_err(|reason| (reason, None))?
            }
        };
        if value.is_reference() {
            self.heap.validate(&value).map_err(|e| (e.into(), None))?;
        }
        Ok(value)
    }

    fn eval_dynamic(&mut self, p: &Program, op: &Op, ty: Type, args: &[Reg]) -> Result<Value> {
        let reg = |i: usize| &self.regs[args[i] as usize];
        Ok(match op {
            Op::Box | Op::Copy => reg(0).clone(),
            Op::Int(n) => Value::Int(*n),
            Op::Bool(v) => Value::Bool(*v),
            Op::Str(text) => Value::Text(self.heap.intern(text)?),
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
                    None => return Err(Reason::Member(name.clone())),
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
    ) -> std::result::Result<Value, (Reason, Option<Site>)> {
        let here = |reason| (reason, None);
        #[cfg(feature = "bindings")]
        if matches!(inst.op, Op::CallDyn)
            && let Some((name, route, export)) = self.hosts.get(&self.regs[args[0] as usize])
        {
            return self.call_host(0, args, name, route, export).map_err(here);
        }
        let callee = match self.regs[args[0] as usize] {
            Value::Closure(h) => h,
            // `xs.len()`: the member already is the number.
            Value::Int(n)
                if args.len() == 1
                    && matches!(f.values[inst.args[0]].def, hidl_compiler::mir::Def::Inst(def)
                        if matches!(&f.insts[def].op, Op::Member(name)
                            if matches!(name.as_str(), "len" | "length"))) =>
            {
                return Ok(Value::Int(n));
            }
            _ => return Err(here(Reason::Invalid)),
        };
        let function = self.heap.closure(callee).map_err(|e| here(e.into()))?.function;
        let Some(id) = p.dispatch(function) else {
            // A host method or a list method bound to its receiver, which
            // pushes no frame.
            return match self.invoke(p, 0, args) {
                Ok(Entered::Value(value)) => Ok(value),
                Ok(Entered::Fault(reason)) | Err(reason) => Err(here(reason)),
                Ok(Entered::Frame) => unreachable!("only script functions have frames"),
            };
        };
        let mut values = [const { Value::Null }; NATIVE_ARGS];
        let Some(values) = values.get_mut(..args.len() - 1) else {
            return Err(here(Reason::Invalid));
        };
        // Checked here, because the interpreter reports them at the call.
        let entry = p.entry(id).ok_or(here(Reason::Invalid))?;
        if entry.params.len() != values.len() || self.is_initializer(id) {
            return Err(here(Reason::Invalid));
        }
        for ((value, &r), &ty) in values.iter_mut().zip(&args[1..]).zip(&entry.params) {
            *value = scalar_clone(&self.regs[r as usize]);
            self.guard(value, ty).map_err(here)?;
        }
        if !self.concurrency.is_worker_isolate && p.is_thread_function(id) {
            return self.spawn_task_fn(id, values).map_err(here);
        }
        self.call_nested(id, values, Some(callee)).map_err(|(reason, site)| (reason, Some(site)))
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
