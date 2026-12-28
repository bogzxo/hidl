//! Typed instructions of the register VM: fixed class slots, packed buffers,
//! vector lanes and integer-tagged variants. The native tiers implement the
//! same rules, so a change here needs its counterpart in `hidl-native`.
use super::*;
use crate::{Buffer, Object, SharedCase, buffer::BufferData};
use hidl_compiler::mir::{BufferElem, COMPONENT_KIND, Unit};

pub use crate::show::CLASS_TAG;

const fn elem(e: BufferElem) -> crate::buffer::BufferElem {
    match e {
        BufferElem::U8 => crate::buffer::BufferElem::U8,
        BufferElem::Int => crate::buffer::BufferElem::Int,
        BufferElem::F32 => crate::buffer::BufferElem::F32,
        BufferElem::F64 => crate::buffer::BufferElem::F64,
    }
}

/// Whether `v` needs no further check to be a `ty`. Only types that one tag
/// comparison decides; `false` means "ask [`Vm::guard`]".
#[inline]
pub(super) fn plainly(v: &Value, ty: Type) -> bool {
    matches!(
        (v, ty),
        (Value::Int(_), Type::Int)
            | (Value::F32(_), Type::F32)
            | (Value::F64(_), Type::F64)
            | (Value::Bool(_), Type::Bool)
            | (Value::Vec2(_), Type::Vec2)
            | (Value::Vec3(_), Type::Vec3)
            | (Value::Vec4(_), Type::Vec4)
            | (Value::Quat(_), Type::Quat)
            | (Value::Mat4(_), Type::Mat4)
            | (Value::Text(_), Type::Str)
    ) || ty == Type::Dynamic
}

/// Whether two values are of one kind that says all about them. What isn't plain is never.
#[inline]
pub(super) fn is_same_kind(a: &Value, b: &Value) -> bool {
    matches!(
        (a, b),
        (Value::Int(_), Value::Int(_))
            | (Value::F32(_), Value::F32(_))
            | (Value::F64(_), Value::F64(_))
            | (Value::Bool(_), Value::Bool(_))
            | (Value::Vec2(_), Value::Vec2(_))
            | (Value::Vec3(_), Value::Vec3(_))
            | (Value::Vec4(_), Value::Vec4(_))
            | (Value::Quat(_), Value::Quat(_))
            | (Value::Mat4(_), Value::Mat4(_))
            | (Value::Text(_), Value::Text(_))
    )
}

/// Any number as an `f32`, where that is what is needed.
#[inline]
pub(super) fn shortened(v: &Value, ty: Type) -> Option<Value> {
    match (v, ty) {
        (Value::Int(n), Type::F32) => Some(Value::F32(*n as f32)),
        (Value::F64(n), Type::F32) => Some(Value::F32(crate::value::narrow(*n))),
        _ => None,
    }
}

/// A whole number or an `f32` as a `float`, where that is what is needed. The rule of
/// the compiler for types it knows, for a value whose type shows only now.
#[inline]
pub(super) fn widened(v: &Value, ty: Type) -> Option<Value> {
    match (v, ty) {
        (Value::Int(n), Type::F64) => Some(Value::F64(*n as f64)),
        (Value::F32(n), Type::F64) => Some(Value::F64(crate::value::widen(*n))),
        // A `duration` holds milliseconds, whatever a host counts in.
        (Value::Seconds(n), Type::Measure(Unit::Ms)) => Some(Value::Milliseconds(crate::canonical_f64(*n * 1000.0))),
        _ => None,
    }
}

impl Vm {
    /// Allocate an instance with every declared slot of `class` present, null
    /// and in layout order, so a slot index never moves afterwards. A function from before a reload makes them as they
    /// are now, because compiled code finds a field by its place. It goes by the name itself.
    pub(super) fn alloc_instance(&mut self, class: u32) -> Result<Handle<Object>> {
        let program = self.current.as_ref().unwrap_or(&self.program).clone();
        let layout = program
            .classes()
            .get(class as usize)
            .ok_or(Reason::Invalid)?;
        let object = self.heap.alloc_class(
            layout.fields.iter().map(|(name, _)| name.as_str()),
            layout.methods.len(),
            CLASS_TAG | class,
        )?;
        if self.current.is_some() {
            self.note_late(object);
        }
        Ok(object)
    }

    /// [`Op::Object`](hidl_compiler::mir::Op::Object) for compiled code.
    #[doc(hidden)]
    pub fn create_instance(&mut self, class: u32) -> std::result::Result<Handle<Object>, Reason> {
        self.alloc_instance(class)
    }
    /// Make the closure of a method and put it into a new instance.
    #[doc(hidden)]
    pub fn add_method(
        &mut self,
        instance: Handle<Object>,
        name: &str,
        method: hidl_compiler::mir::FnId,
        captures: Vec<Handle<crate::Cell>>,
    ) -> std::result::Result<(), Reason> {
        let function = self.program.function_slot(method);
        let closure = self
            .heap
            .alloc_closure(ClosureData { function, captures })?;
        self.heap
            .set_field(instance, name, Value::Closure(closure))?;
        Ok(())
    }

    /// Give an object something under a name.
    pub(super) fn set_member(&mut self, h: Handle<Object>, name: &str, value: Value) -> Result<()> {
        if let Some(why) = self.read_only(h, name) {
            return Err(why);
        }
        if self.heap.object(h)?.get(name).is_none() && self.is_closed(h, name, &value) && !self.had_field(h, name) {
            return Err(self.missing(h, name));
        }
        match value {
            Value::Closure(_) => self.replace_method(h, name, value)?,
            value => self.heap.set_field(h, name, value)?,
        }
        Ok(())
    }

    /// Whether a function from before a reload runs, and the class of this object had the field in its time. What such a
    /// function makes gets the fields of today, and keeps the ones that are gone behind them for the function itself.
    #[cold]
    fn had_field(&self, h: Handle<Object>, name: &str) -> bool {
        // While it runs, `program` is the one it comes from.
        let class = self.class_of(h).filter(|_| self.current.is_some());
        let class = class.and_then(|class| self.program.classes().get(class as usize));
        class.is_some_and(|class| class.fields.iter().any(|(field, _)| field == name))
    }

    /// An object with another function than its class has is no longer one of that class for compiled code. With the
    /// one it has, as when a class replaces what it has from the one below it, it still is.
    pub(super) fn replace_method(
        &mut self,
        h: Handle<Object>,
        name: &str,
        value: Value,
    ) -> std::result::Result<(), Trap> {
        let class = self.class_of(h);
        let function = match value {
            Value::Closure(closure) => {
                let closure = self.heap.closure(closure)?;
                let of_this =
                    |&cell: &Handle<crate::Cell>| self.heap.cell(cell) == Ok(&Value::Object(h));
                closure
                    .captures
                    .iter()
                    .any(of_this)
                    .then_some(closure.function)
            }
            _ => None,
        };
        self.heap.set_field(h, name, value)?;
        let Some(class) = class.filter(|_| self.heap.variant_tag(h).is_none()) else {
            return Ok(());
        };
        // While an object is made it gets the functions of the classes below its own first.
        let line = self
            .program
            .mir()
            .line(class)
            .flat_map(|id| &self.program.classes()[id as usize].methods);
        let mut own = line
            .filter(|(own, _)| own == name)
            .map(|&(_, id)| self.program.function_slot(id));
        if own.any(|own| Some(own) == function) {
            self.heap.set_variant_tag(h, CLASS_TAG | class)?;
        }
        Ok(())
    }

    /// The class of an object, if it has one.
    pub(super) fn class_of(&self, h: Handle<Object>) -> Option<u32> {
        let tag = self
            .heap
            .object(h)
            .ok()?
            .variant_tag()
            .filter(|tag| tag & CLASS_TAG != 0)?;
        Some(tag & !CLASS_TAG).filter(|&id| (id as usize) < self.program.classes().len())
    }

    /// What [`Op::MadeAs`](hidl_compiler::mir::Op::MadeAs) gives for an object.
    pub(super) fn made_as(&self, h: Handle<Object>) -> i64 {
        let component = || super::closed::component(self.heap.object(h).ok()?.closed()?);
        let class = self.class_of(h).map(i64::from);
        class.or_else(|| Some(COMPONENT_KIND + i64::from(component()?))).unwrap_or(-1)
    }

    /// An instance of the class or of one that builds on it, or any object that has all of its fields (a
    /// copy that crossed a thread boundary, or a row from before a reload).
    pub(super) fn is_instance(&self, h: Handle<Object>, class: u32) -> Result<bool> {
        let fields = self.heap.object(h)?;
        let tag = fields.variant_tag();
        if tag == Some(CLASS_TAG | class) {
            return Ok(true);
        }
        let mir = self.program.mir();
        let own = self.class_of(h);
        if let Some(own) = own {
            return Ok(mir.is_a(own, class));
        }
        let layout = self
            .program
            .classes()
            .get(class as usize)
            .ok_or(Reason::Invalid)?;
        Ok(fields.shape().is_none()
            && layout
                .fields
                .iter()
                .all(|(name, _)| fields.get(name).is_some()))
    }

    #[inline]
    pub(super) fn load_slot(&self, p: &Program, v: &Value, class: u32, slot: u16) -> Result<Value> {
        let (name, ty) = p
            .classes()
            .get(class as usize)
            .and_then(|c| c.fields.get(slot as usize))
            .ok_or(Reason::Invalid)?;
        let Value::Object(h) = v else {
            return Err(Reason::Member(name.clone()));
        };
        let fields = self.heap.object(*h)?;
        let value = match fields.slots().get(slot as usize) {
            Some((key, value)) if key.as_str() == name.as_str() => value,
            _ => fields
                .get(name)
                .ok_or_else(|| Reason::Member(name.clone()))?,
        };
        if !plainly(value, *ty) {
            self.guard(value, *ty)?;
        }
        Ok(scalar_clone(value))
    }

    pub(super) fn store_slot(
        &mut self,
        p: &Program,
        base: usize,
        [obj, val]: [Reg; 2],
        class: u32,
        slot: u16,
    ) -> Result<()> {
        let Value::Object(h) = self.regs[base + obj as usize] else {
            return Err(Reason::Invalid);
        };
        let value = scalar_clone(&self.regs[base + val as usize]);
        self.put_slot(p, &Value::Object(h), class, slot, value)
    }

    pub(super) fn put_slot(
        &mut self,
        p: &Program,
        v: &Value,
        class: u32,
        slot: u16,
        mut value: Value,
    ) -> Result<()> {
        let &Value::Object(h) = v else {
            return Err(Reason::Invalid);
        };
        let (name, _) = p
            .classes()
            .get(class as usize)
            .and_then(|c| c.fields.get(slot as usize))
            .ok_or(Reason::Invalid)?;
        // The code comes from before a reload, which may have changed the type.
        if self.current.is_some() {
            value = self.check_field(h, name, value)?;
        }
        let direct = self
            .heap
            .object(h)?
            .slots()
            .get(slot as usize)
            .is_some_and(|(key, _)| key.as_str() == name.as_str());
        if direct {
            self.heap.set_slot(h, slot as usize, value)?;
        } else {
            self.heap.set_field(h, name, value)?;
        }
        Ok(())
    }

    fn element(&self, h: Handle<Buffer>, e: BufferElem, i: i64) -> Result<(&BufferData, usize)> {
        let data = self.heap.buffer(h)?;
        if data.elem != elem(e) {
            return Err(Reason::Invalid);
        }
        let length = data.len();
        let index = usize::try_from(i)
            .ok()
            .filter(|&n| n < length)
            .ok_or(Reason::Bounds { index: i, length })?;
        Ok((data, index))
    }

    #[inline]
    pub(super) fn buf_load(&self, buf: &Value, index: &Value, e: BufferElem) -> Result<Value> {
        let (&Value::Buffer(h), &Value::Int(i)) = (buf, index) else {
            return Err(Reason::Invalid);
        };
        let (data, index) = self.element(h, e, i)?;
        Ok(match e {
            BufferElem::F32 => Value::F32(data.get_f32(index)?),
            BufferElem::F64 => Value::F64(data.get_f64(index)?),
            BufferElem::Int => Value::Int(data.get_i64(index)?),
            BufferElem::U8 => data.get(index)?,
        })
    }

    #[inline]
    pub(super) fn buf_store(&mut self, base: usize, regs: [Reg; 3], e: BufferElem) -> Result<()> {
        let [buf, index, val] = regs.map(|r| &self.regs[base + r as usize]);
        let (&Value::Buffer(h), &Value::Int(i)) = (buf, index) else {
            return Err(Reason::Invalid);
        };
        let value = scalar_clone(val);
        let (_, index) = self.element(h, e, i)?;
        self.heap.buffer_mut(h)?.set(index, &value)?;
        Ok(())
    }

    pub(super) fn make_variant(
        &mut self,
        p: &Program,
        base: usize,
        args: &[Reg],
        enum_id: u32,
        tag: u32,
    ) -> Result<Value> {
        if args.is_empty() {
            return self.bare_case(p, enum_id, tag).map(Value::Object);
        }
        // The registers are only read here, so lend them out of `self`.
        let regs = std::mem::take(&mut self.regs);
        let payload = args.iter().map(|&r| scalar_clone(&regs[base + r as usize]));
        let made = self.alloc_variant(Some(p), enum_id, tag, payload);
        self.regs = regs;
        made.map(Value::Object)
    }

    /// Room for the shared case of every tag of a program.
    pub(super) fn case_table(p: &Program) -> Vec<SharedCase> {
        let variants = p.enums().iter().flat_map(|e| &e.variants);
        let tags = variants.map(|v| v.tag as usize + 1);
        vec![SharedCase::default(); tags.max().unwrap_or(0)]
    }
    /// The object of a case without payload. There is one for all, because
    /// nothing changes a case and cases are equal by what they hold.
    pub(super) fn bare_case(
        &mut self,
        p: &Program,
        enum_id: u32,
        tag: u32,
    ) -> Result<Handle<Object>> {
        if self.heap.state.cases.is_empty() {
            self.heap.state.cases = Self::case_table(p);
        }
        let known = self
            .heap
            .state
            .cases
            .get(tag as usize)
            .ok_or(Reason::Invalid)?;
        if known.key != 0 {
            return Ok(known.handle());
        }
        let case = self.alloc_variant(Some(p), enum_id, tag, std::iter::empty())?;
        // It belongs to no line, because which one comes first says nothing.
        if let Some(counters) = &mut self.counters {
            counters.baseline += 1;
        }
        self.heap.share_case(tag, case);
        Ok(case)
    }

    /// Make a case. It is one of `p`, or of the
    /// program that runs.
    pub(super) fn alloc_variant(
        &mut self,
        p: Option<&Program>,
        enum_id: u32,
        tag: u32,
        payload: impl ExactSizeIterator<Item = Value>,
    ) -> Result<Handle<Object>> {
        let index = tag as usize;
        if self.variant_names.len() <= index {
            self.variant_names.resize(index + 1, None);
        }
        let identity = match &self.variant_names[index] {
            Some(name) => name.clone(),
            None => {
                let own;
                let p = match p {
                    Some(p) => p,
                    None => {
                        own = self.program.clone();
                        &own
                    }
                };
                let variant = p
                    .enums()
                    .get(enum_id as usize)
                    .and_then(|e| e.variants.iter().find(|v| v.tag == tag))
                    .ok_or(Reason::Invalid)?;
                let name = self.heap.intern(&variant.identity)?;
                self.variant_names[index] = Some(name.clone());
                name
            }
        };
        let mut entries = self.heap.spare_case(payload.len()).unwrap_or_default();
        entries
            .try_reserve_exact(payload.len() - entries.len())
            .map_err(|_| Reason::Heap)?;
        for (index, value) in payload.enumerate() {
            let key = match self.variant_keys.get(index) {
                Some(key) => match entries.get_mut(index) {
                    Some(entry) if entry.0.shares_storage(key) => {
                        entry.1 = value;
                        continue;
                    }
                    _ => key.clone(),
                },
                None => self.heap.intern(&format!("$hidl.{index}"))?,
            };
            match entries.get_mut(index) {
                Some(entry) => *entry = (key, value),
                None => entries.push((key, value)),
            }
        }
        Ok(self.heap.alloc_sealed(entries, identity, tag)?)
    }

    /// Integer comparison for a row this program tagged. A row without a tag
    /// (decoded from another isolate) still carries its nominal identity.
    #[inline]
    pub(super) fn variant_is(&self, p: &Program, v: &Value, tag: u32) -> Result<bool> {
        let Value::Object(h) = v else {
            return Ok(false);
        };
        let fields = self.heap.object(*h)?;
        if let Some(own) = fields.variant_tag() {
            return Ok(own == tag);
        }
        Ok(fields.shape().is_some_and(|shape| {
            p.enums()
                .iter()
                .flat_map(|e| &e.variants)
                .any(|v| v.tag == tag && v.identity == shape)
        }))
    }

    #[inline]
    pub(super) fn variant_payload(&self, v: &Value, index: u16) -> Result<Value> {
        let missing = || Reason::Member(format!("$hidl.{index}"));
        let Value::Object(h) = v else {
            return Err(missing());
        };
        let (_, value) = self
            .heap
            .object(*h)?
            .slots()
            .get(index as usize)
            .ok_or_else(missing)?;
        Ok(scalar_clone(value))
    }

    /// Push the callee's frame. The verifier matched every argument type with
    /// its parameter, and a typed register only holds a value of its type.
    pub(super) fn call_static(
        &mut self,
        p: &Program,
        base: usize,
        target: FnId,
        args: &[Reg],
    ) -> Result<()> {
        let f = p.entry(target).ok_or(Reason::Invalid)?;
        if args.len() != f.inputs.len() || self.is_initializer(target) {
            return Err(Reason::Invalid);
        }
        let dest = self.regs.len();
        self.push(target, f)?;
        for (&arg, &r) in args.iter().zip(&f.inputs) {
            self.regs[dest + r as usize] = scalar_clone(&self.regs[base + arg as usize]);
        }
        Ok(())
    }
}
