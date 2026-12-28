use super::*;

/// About how many characters of a value are shown on a line.
const WRITTEN: usize = 400;

impl Vm {
    #[cfg(feature = "debugger")]
    pub fn debug_member(&self, v: &Value, name: &str) -> Result<Value> {
        self.member(v, name)
    }
    #[cfg(feature = "debugger")]
    pub fn debug_index(&self, v: &Value, key: &Value) -> Result<Value> {
        self.index(v, key, false)
    }
    #[cfg(feature = "debugger")]
    pub fn debug_binary(
        &self,
        op: hidl_compiler::mir::Binary,
        a: &Value,
        b: &Value,
    ) -> Result<Value> {
        self.binary(op, a, b)
    }
    pub(super) fn member(&self, v: &Value, name: &str) -> Result<Value> {
        if let Some(lanes) = v.lanes() {
            if !(1..=4).contains(&name.len()) {
                return Err(Reason::Member(name.into()));
            }
            let mut out = [0.0; 4];
            for (i, c) in name.bytes().enumerate() {
                out[i] = *b"xyzw"
                    .iter()
                    .position(|&letter| letter == c)
                    .and_then(|j| lanes.get(j))
                    .ok_or_else(|| Reason::Member(name.into()))?;
            }
            return if name.len() == 1 {
                Ok(Value::F32(out[0]))
            } else {
                math::vector(&out[..name.len()])
            };
        }
        match v {
            Value::Quat(q) => spatial::quat_member(q, name),
            Value::Frozen(h) => {
                let fr = self.heap.frozen(*h)?;
                if name == "length"
                    && let Some(len) = fr.len()
                    && !matches!(
                        fr.segment.node(fr.root),
                        Some(
                            crate::frozen::FrozenNode::Object { .. }
                                | crate::frozen::FrozenNode::Map { .. }
                        )
                    )
                {
                    return Ok(Value::Int(len as i64));
                }
                Err(Reason::Member(name.into()))
            }
            Value::Buffer(h) if name == "length" => {
                Ok(Value::Int(self.heap.buffer(*h)?.len() as i64))
            }
            Value::Task(h) => self.task_member(*h, name),
            Value::Map(h) => {
                let entries = self.heap.map(*h)?;
                match entries.get(name) {
                    Some(value) => Ok(value.clone()),
                    // Something that stands at this key goes first.
                    None if name == "length" => Ok(Value::Int(entries.iter().len() as i64)),
                    None => Err(super::closed::without(v, name)),
                }
            }
            Value::List(h) | Value::Tuple(h) if name == "length" => {
                Ok(Value::Int(self.heap.list(*h)?.len() as i64))
            }
            Value::Tuple(h) if (1..=4).contains(&name.len()) => {
                let items = self.heap.list(*h)?;
                if !(2..=4).contains(&items.len()) {
                    return Err(Reason::Member(name.into()));
                }
                let idx = match name {
                    "x" => Some(0),
                    "y" => Some(1),
                    "z" => Some(2),
                    "w" => Some(3),
                    _ => None,
                };
                if let Some(i) = idx {
                    items
                        .get(i)
                        .cloned()
                        .ok_or_else(|| Reason::Member(name.into()))
                } else {
                    let mut out = [0.0f32; 4];
                    for (slot, c) in out.iter_mut().zip(name.bytes()) {
                        let i = b"xyzw"
                            .iter()
                            .position(|&letter| letter == c)
                            .ok_or_else(|| Reason::Member(name.into()))?;
                        *slot =
                            math::lane(items.get(i).ok_or_else(|| Reason::Member(name.into()))?)?;
                    }
                    math::vector(&out[..name.len()])
                }
            }
            Value::Text(s) if name == "length" => {
                Ok(Value::Int(s.as_str().chars().count() as i64))
            }
            _ => Err(super::closed::without(v, name)),
        }
    }
    fn is_record(&self, value: &Value, record: u32) -> Result<bool> {
        let Value::Object(object) = value else { return Ok(false) };
        let name = self.program.mir().records.get(record as usize);
        Ok(self.heap.object(*object)?.shape().is_some_and(|shape| name.is_some_and(|name| name == shape)))
    }
    pub(super) fn guard(&self, v: &Value, expected: Type) -> Result<()> {
        self.heap.validate(v)?;
        if matches!(expected, Type::Map(_) | Type::List(_)) {
            return self.check_collection(v, expected);
        }
        if expected == Type::Dynamic && !matches!(v, Value::Cell(_)) {
            return Ok(());
        }
        if expected == Type::Measure(hidl_compiler::mir::Unit::Length)
            && v.unit().is_some_and(|u| u.length())
        {
            return Ok(());
        }
        let actual = match v {
            Value::Tuple(h) if matches!(expected, Type::Product(_)) => {
                let Type::Product(id) = expected else {
                    unreachable!()
                };
                let fields = self
                    .program
                    .mir()
                    .products
                    .get(id as usize)
                    .ok_or(Reason::Invalid)?;
                let items = self.heap.list(*h)?;
                if items.len() != fields.len() {
                    return Err(Reason::Boundary {
                        expected,
                        actual: Type::Tuple,
                    });
                }
                for (item, &ty) in items.iter().zip(fields) {
                    self.guard(item, ty)?;
                }
                return Ok(());
            }
            Value::Tuple(_) => Type::Tuple,
            Value::Motion(t) => {
                if self.program.mir().invalid_motion(t.as_str()).is_some() {
                    return Err(Reason::Invalid);
                }
                Type::Motion
            }
            _ if v.unit().is_some() => Type::Measure(v.unit().unwrap()),
            Value::Object(h) if matches!(expected, Type::Record(_)) => {
                let Type::Record(id) = expected else {
                    unreachable!()
                };
                if self.heap.object(*h)?.shape()
                    == Some(
                        self.program
                            .mir()
                            .records
                            .get(id as usize)
                            .ok_or(Reason::Invalid)?
                            .as_str(),
                    )
                {
                    return Ok(());
                }
                Type::Dynamic
            }
            Value::Object(h) if matches!(expected, Type::Class(_)) => {
                let Type::Class(id) = expected else {
                    unreachable!()
                };
                if self.is_instance(*h, id)? {
                    return Ok(());
                }
                if let Some(own) = self.class_of(*h) {
                    let name = |id: u32| self.program.mir().spelled(Type::Class(id));
                    return Err(Reason::Object { wanted: name(id), given: name(own) });
                }
                Type::Dynamic
            }
            Value::Object(h) if matches!(expected, Type::Enum(_)) => {
                let Type::Enum(id) = expected else {
                    unreachable!()
                };
                let variants = &self
                    .program
                    .enums()
                    .get(id as usize)
                    .ok_or(Reason::Invalid)?
                    .variants;
                let fields = self.heap.object(*h)?;
                if match fields.variant_tag() {
                    Some(tag) => variants.iter().any(|v| v.tag == tag),
                    None => fields
                        .shape()
                        .is_some_and(|shape| variants.iter().any(|v| v.identity == shape)),
                } {
                    return Ok(());
                }
                Type::Dynamic
            }
            Value::Buffer(h) => {
                use crate::buffer::BufferElem;
                Type::Buffer(match self.heap.buffer(*h)?.elem {
                    BufferElem::U8 => hidl_compiler::mir::Element::U8,
                    BufferElem::Int => hidl_compiler::mir::Element::Int,
                    BufferElem::F32 => hidl_compiler::mir::Element::F32,
                    BufferElem::F64 => hidl_compiler::mir::Element::F64,
                })
            }
            Value::Vec2(_) => Type::Vec2,
            Value::Vec3(_) => Type::Vec3,
            Value::Vec4(_) => Type::Vec4,
            Value::Quat(_) => Type::Quat,
            Value::Mat4(_) => Type::Mat4,
            Value::Task(_) => Type::Task,
            Value::Frozen(_) => Type::Frozen,
            Value::Version(_) => Type::Version,
            Value::Int(_) => Type::Int,
            Value::F64(_) => Type::F64,
            Value::F32(_) => Type::F32,
            Value::Bool(_) => Type::Bool,
            // A class or enum reference may be null; using it faults later.
            Value::Null if matches!(expected, Type::Class(_) | Type::Enum(_)) => return Ok(()),
            Value::Null => Type::Null,
            Value::Text(_) => Type::Str,
            Value::Closure(h) => Type::Func(
                self.program
                    .dispatch(self.heap.closure(*h)?.function)
                    .ok_or(Reason::FunctionRemoved)?,
            ),
            Value::Cell(_) => return Err(Reason::Invalid),
            _ => Type::Dynamic,
        };
        if actual == expected {
            Ok(())
        } else {
            Err(Reason::Boundary { expected, actual })
        }
    }
    /// Call the closure in the first of `args` from the running frame.
    pub(super) fn invoke(
        &mut self,
        p: &Program,
        base: usize,
        args: &[Reg],
    ) -> Result<native::Entered> {
        match self.invoke_with(p, base, args) {
            // Nothing happened yet, only the parameters were looked at.
            Err(why @ Reason::Boundary { .. }) => self.invoke_literal(p, base, args, why),
            done => done,
        }
    }
    /// The call again, with every number written out in the source as the float
    /// its parameter is. `why` is what stops the call if there is none.
    #[cold]
    fn invoke_literal(
        &mut self,
        p: &Program,
        base: usize,
        args: &[Reg],
        why: Reason,
    ) -> Result<native::Entered> {
        let Value::Closure(h) = self.regs[base + args[0] as usize] else {
            return Err(why);
        };
        let callee = p.dispatch(self.heap.closure(h)?.function);
        let Some(params) = callee.and_then(|id| p.entry(id)).map(|f| &f.params) else {
            return Err(why);
        };
        // The registers hold the numbers as they are again after the call has
        // taken them, for whoever else reads them.
        let mut before = Vec::new();
        for literal in self.numbers_at(p) {
            let at = literal.argument as usize;
            let r = base + args[1 + at] as usize;
            if let Some(&ty) = params.get(at)
                && let Some(value) = float(ty, literal.f32, literal.f64)
                && matches!(self.regs[r], Value::Int(_) | Value::F64(_))
            {
                before.push((r, std::mem::replace(&mut self.regs[r], value)));
            }
        }
        if before.is_empty() {
            return Err(why);
        }
        let done = self.invoke_with(p, base, args);
        for (r, value) in before.into_iter().rev() {
            self.regs[r] = value;
        }
        done
    }
    /// The numbers written out as arguments of the call the running frame is at.
    pub(super) fn numbers_at<'p>(&self, p: &'p Program) -> &'p [hidl_compiler::bytecode::Literal] {
        let frame = self.frames.last();
        let Some((f, pc)) = frame.and_then(|frame| Some((p.entry(frame.function)?, frame.pc)))
        else {
            return &[];
        };
        let from = f.literals.partition_point(|l| l.pc < pc);
        let of = f.literals[from..].iter().take_while(|l| l.pc == pc);
        &f.literals[from..from + of.count()]
    }
    fn invoke_with(
        &mut self,
        p: &Program,
        base: usize,
        args: &[Reg],
    ) -> Result<native::Entered> {
        let h = match &self.regs[base + args[0] as usize] {
            Value::Closure(h) => *h,
            value => return Err(Reason::uncalled(value)),
        };
        let closure = self.heap.closure(h)?;
        let id = match p.dispatch(closure.function) {
            Some(id) => id,
            // Not a script function: a host method bound to its receiver. The
            // fault is returned as such, so a `try` in the caller can take it.
            None if closure.function == ClosureData::BOUND_HOST => {
                let call_args: Vec<Value> = args[1..]
                    .iter()
                    .map(|&r| self.regs[base + r as usize].clone())
                    .collect();
                return Ok(match self.call_bound(h, &call_args) {
                    Ok(value) => native::Entered::Value(value),
                    Err(reason) => native::Entered::Fault(reason),
                });
            }
            None if closure.function == ClosureData::BOUND_LIST => {
                let call_args: Vec<Value> = args[1..]
                    .iter()
                    .map(|&r| self.regs[base + r as usize].clone())
                    .collect();
                let written = self.numbers_at(p).first();
                let written = written.map(|l| (l.f32, l.f64));
                return Ok(match self.call_bound_list(h, &call_args, written) {
                    Ok(value) => native::Entered::Value(value),
                    Err(reason) => native::Entered::Fault(reason),
                });
            }
            None => return Err(Reason::FunctionRemoved),
        };
        let id = p.called_with(id, args.len() - 1);
        let f = p.entry(id).ok_or(Reason::Invalid)?;
        if args.len() != 1 + f.params.len() {
            return Err(super::reason::miscounted(f.params.len(), args.len() - 1));
        }
        if f.inputs.len() != f.params.len() + closure.captures.len()
            || self.is_initializer(id)
        {
            return Err(Reason::Invalid);
        }
        let mut wider = false;
        for (&arg, &ty) in args[1..].iter().zip(&f.params) {
            let value = &self.regs[base + arg as usize];
            match super::typed::widened(value, ty) {
                Some(_) => wider = true,
                None => self.guard(value, ty)?,
            }
        }
        for (&cell, &expected) in closure.captures.iter().zip(&p.mir().functions[id].captures) {
            self.guard(self.heap.cell(cell)?, p.mir().cells[expected].ty)?;
        }
        let captures = !closure.captures.is_empty();
        if self.native_ready(id)
            && let Some(done) = self.call_native_regs(id, base, &args[1..], captures.then_some(h))
        {
            return Ok(done);
        }
        let dest = self.regs.len();
        self.push(id, f)?;
        for (&arg, &r) in args[1..].iter().zip(&f.inputs) {
            self.regs[dest + r as usize] = self.regs[base + arg as usize].clone();
        }
        if wider {
            for (&ty, &r) in f.params.iter().zip(&f.inputs) {
                let register = &mut self.regs[dest + r as usize];
                if let Some(value) = super::typed::widened(register, ty) {
                    *register = value;
                }
            }
        }
        // No second lookup needed for a closure with no captures.
        if !captures {
            return Ok(native::Entered::Frame);
        }
        for (&h, &r) in self
            .heap
            .closure(h)?
            .captures
            .iter()
            .zip(&f.inputs[f.params.len()..])
        {
            self.regs[dest + r as usize] = Value::Cell(h);
        }
        Ok(native::Entered::Frame)
    }
    fn index(&self, v: &Value, key: &Value, reverse: bool) -> Result<Value> {
        if !reverse && let (Value::Map(h), Value::Text(name)) = (v, key) {
            return Ok(self
                .heap
                .map(*h)?
                .get(name.as_str())
                .cloned()
                .unwrap_or(Value::Null));
        }
        // `object["name"] = 1` can be written, so it can be read as well.
        if !reverse && let (Value::Object(h), Value::Text(name)) = (v, key) {
            return Ok(self.heap.object(*h)?.get(name.as_str()).cloned().unwrap_or(Value::Null));
        }
        let Value::Int(i) = *key else {
            return Err(super::reason::unindexed(v, key));
        };
        let length = match v {
            Value::Buffer(h) => self.heap.buffer(*h)?.len(),
            Value::Frozen(h) => self.heap.frozen(*h)?.len().ok_or(Reason::Invalid)?,
            Value::List(h) | Value::Tuple(h) => self.heap.list(*h)?.len(),
            Value::Text(s) => s.as_str().chars().count(),
            _ => return Err(super::reason::unindexed(v, key)),
        };
        let idx = if reverse && i >= 0 {
            length as i64 - i
        } else {
            i
        };
        let n = usize::try_from(idx)
            .ok()
            .filter(|&j| j < length)
            .ok_or(Reason::Bounds { index: idx, length })?;
        match v {
            Value::Buffer(h) => Ok(self.heap.buffer(*h)?.get(n)?),
            Value::List(h) | Value::Tuple(h) => Ok(self.heap.list(*h)?[n].clone()),
            Value::Text(s) => Ok(Value::Text(
                s.as_str().chars().nth(n).unwrap().to_string().into(),
            )),
            _ => Err(Reason::Invalid),
        }
    }
    pub(super) fn eval(&mut self, op: &Op, ty: Type, base: usize, args: &[Reg]) -> Result<Value> {
        let get = |i: usize| &self.regs[base + args[i] as usize];
        use Value::*;
        Ok(match op {
            Op::Null => Null,
            Op::Vector => {
                let mut lanes = [0.; 4];
                for (i, lane) in lanes.iter_mut().take(args.len()).enumerate() {
                    *lane = math::lane(get(i))?
                }
                math::vector(&lanes[..args.len()])?
            }
            Op::Measure(bits) => measures::literal(ty, *bits)?,
            Op::ConvertUnit => {
                let Type::Measure(u) = ty else {
                    return Err(Reason::Invalid);
                };
                self.unit_context.convert(get(0), u)?
            }
            Op::Quat | Op::Mat4 => spatial::construct(op, args.len(), get)?,
            Op::Spatial(op) => spatial::eval(*op, args.len(), get)?,
            Op::Motion(t) => Motion(t.as_str().into()),
            Op::Tuple => {
                let items = args.iter().map(|&r| self.regs[base + r as usize].clone());
                Tuple(self.heap.list_literal(items)?)
            }
            Op::Version(v) => Version(*v),
            Op::F32(b) => F32(f32::from_bits(*b)),
            Op::F64(b) => F64(f64::from_bits(*b)),
            Op::Neg => match get(0) {
                Int(v) => Int(v.wrapping_neg()),
                F32(v) => F32(-v),
                F64(v) => F64(-v),
                Frames(v) => Frames(v.wrapping_neg()),
                Vec2([x, y]) => Vec2([-x, -y]),
                Vec3([x, y, z]) => Vec3([-x, -y, -z]),
                Vec4(v) => Vec4(v.map(|lane| -lane).into()),
                v if v.unit().is_some() => measures::neg(v)?,
                v => return Err(super::reason::unsigned(v)),
            },
            Op::Widen => match get(0) {
                Int(v) => F64(*v as f64),
                F32(v) => F64(crate::value::widen(*v)),
                F64(v) => F64(*v),
                _ => return Err(Reason::Invalid),
            },
            Op::CastNum => match (get(0), ty) {
                (Int(v), Type::Int) => Int(*v),
                (Int(v), Type::F32) => F32(*v as f32),
                (Int(v), Type::F64) => F64(*v as f64),
                (F32(v), Type::Int) => Int(*v as i64),
                (F32(v), Type::F32) => F32(*v),
                (F32(v), Type::F64) => F64(crate::value::widen(*v)),
                (F64(v), Type::Int) => Int(*v as i64),
                (F64(v), Type::F32) => F32(crate::value::narrow(*v)),
                (F64(v), Type::F64) => F64(*v),
                (v, _) => {
                    self.guard(v, ty)?;
                    return Err(Reason::Invalid);
                }
            },
            Op::IsA(class) => match get(0) {
                Object(h) => Bool(self.is_instance(*h, *class)?),
                _ => Bool(false),
            },
            Op::IsRecord(record) => Bool(self.is_record(get(0), *record)?),
            Op::IsFinished(record) => Bool(self.current.is_none() && self.is_record(get(0), *record)?),
            Op::In => {
                let (item, all) = (get(0).clone(), get(1).clone());
                Bool(self.holds(&all, &item)?)
            }
            Op::Same => Bool(self.unchanged(get(0), get(1))?),
            Op::Inside(takes_last) => Bool(self.is_inside(get(0), [get(1), get(2)], *takes_last)),
            Op::MadeAs => Int(match get(0) {
                Object(h) => self.made_as(*h),
                _ => -1,
            }),
            Op::IsNull => Bool(matches!(get(0), Null)),
            Op::Wait => self.timer(get(0).clone())?,
            Op::Awaitable => self.awaitable(get(0).clone())?,
            Op::WaitWithin => {
                let task = get(0).clone();
                let deadline = get(1).clone();
                self.attach_within(&task, &deadline)?
            }
            Op::SpawnThread(target) => {
                let call_args: Vec<Value> = args
                    .iter()
                    .map(|&r| self.regs[base + r as usize].clone())
                    .collect();
                if self.concurrency.is_worker_isolate {
                    self.call_worker_fn(*target, &call_args)
                        .map_err(|_| Reason::Invalid)?
                } else {
                    self.spawn_task_fn(*target, &call_args)?
                }
            }
            Op::SpawnThreadDyn => {
                let callee = get(0).clone();
                let call_args: Vec<Value> = args[1..]
                    .iter()
                    .map(|&r| self.regs[base + r as usize].clone())
                    .collect();
                let Value::Closure(ch) = callee else {
                    return Err(Reason::Invalid);
                };
                let fn_id = {
                    let data = self.heap.closure(ch)?;
                    self.program
                        .dispatch(data.function)
                        .ok_or(Reason::FunctionRemoved)?
                };
                if self.concurrency.is_worker_isolate {
                    self.call_worker_fn(fn_id, &call_args)
                        .map_err(|_| Reason::Invalid)?
                } else {
                    self.spawn_task_fn(fn_id, &call_args)?
                }
            }
            Op::Freeze => {
                let fr = crate::frozen::FrozenRef::freeze_value(&self.heap, get(0))?;
                Value::Frozen(self.heap.alloc_frozen(fr)?)
            }
            Op::BufferNew(elem) => {
                let Int(len) = *get(0) else {
                    return Err(Reason::Invalid);
                };
                self.new_buffer(*elem, len)?
            }
            Op::TaskAll => {
                let tasks: Vec<Value> = args
                    .iter()
                    .map(|&r| self.regs[base + r as usize].clone())
                    .collect();
                self.task_all(&tasks)?
            }
            Op::TaskRace => {
                let tasks: Vec<Value> = args
                    .iter()
                    .map(|&r| self.regs[base + r as usize].clone())
                    .collect();
                self.task_race(&tasks)?
            }
            Op::ParMap(loop_id) => {
                let list_val = get(0).clone();
                let fn_val = get(1).clone();
                self.eval_par_map(*loop_id, &list_val, &fn_val)?
            }
            Op::Yield => get(0).clone(),
            // The dispatch loop owns the handler stack.
            Op::TryEnter | Op::TryLeave => return Err(Reason::Invalid),
            Op::Rare => Value::Null,
            Op::Caught => self.caught_object()?,
            Op::Throw => return Err(self.thrown(get(0))),
            #[cfg(feature = "bindings")]
            Op::Effect(name) => self.effect(name)?,
            #[cfg(not(feature = "bindings"))]
            Op::Effect(_) => return Err(Reason::Invalid),
            Op::Guard => {
                self.guard(get(0), ty)?;
                get(0).clone()
            }
            Op::GuardType(expected) => {
                self.guard(get(0), *expected)?;
                get(0).clone()
            }
            Op::GetFieldDyn { name, ic } => {
                let target = get(0);
                match target {
                    Object(h) => {
                        let fields = self.heap.object(*h)?;
                        let idx = *ic as usize;
                        if idx < self.field_ic.len() {
                            let slot = &mut self.field_ic[idx];
                            let prev_hits = slot.hits;
                            let found = slot.lookup_field(fields, name);
                            #[cfg(feature = "vm-stats")]
                            {
                                self.stats.reads += 1;
                                self.stats.probes += 1;
                                if slot.hits > prev_hits {
                                    self.stats.hint_hits += 1;
                                }
                            }
                            let _ = prev_hits;
                            match found {
                                Some(v) => v.clone(),
                                None => return Err(self.missing(*h, name)),
                            }
                        } else {
                            fields
                                .get(name)
                                .cloned()
                                .ok_or_else(|| self.missing(*h, name))?
                        }
                    }
                    Value::Frozen(h) => {
                        let h = *h;
                        self.frozen_member(h, name)?
                    }
                    other => {
                        let other = other.clone();
                        match self.list_method(&other, name) {
                            Some(bound) => bound?,
                            None => self.member(&other, name)?,
                        }
                    }
                }
            }
            Op::LoadField { shape, offset } => {
                let Object(h) = get(0) else {
                    return Err(Reason::Invalid);
                };
                let name = &self
                    .program
                    .shapes()
                    .get(*shape as usize)
                    .and_then(|s| s.fields.get(*offset as usize))
                    .ok_or(Reason::Invalid)?
                    .name;
                let fields = self.heap.object(*h)?;
                // The offset is the field's declared position, which is where
                // it usually sits; a record built with defaults or by `with`
                // stores its supplied fields first, so check the key.
                match fields.0.get(*offset as usize) {
                    Some((key, v)) if key.as_str() == name.as_str() => v.clone(),
                    _ => fields
                        .get(name)
                        .cloned()
                        .ok_or_else(|| Reason::Member(name.clone()))?,
                }
            }
            #[cfg(feature = "bindings")]
            Op::CallHost(host_id) => {
                let (export_name, route, export_id) = self.host_export(*host_id)?;
                self.call_host_by_id(base, args, export_name, route, export_id)?
            }
            #[cfg(not(feature = "bindings"))]
            Op::CallHost(_) => return Err(Reason::Invalid),
            Op::Format => math::format(&self.heap, get(0))?,
            Op::Written => Text(self.heap.show_line(get(0), WRITTEN).into()),
            Op::Sides(contents) => Text(self.sides(get(0), get(1), *contents).into()),
            Op::Init(g) | Op::Store(g) => {
                let slot = &mut self.globals[self.program.global_slot(*g)];
                if self.migrating && matches!(op, Op::Init(_)) && slot.is_some() {
                    return Ok(Null);
                }
                if slot.is_some() != matches!(op, Op::Store(_)) {
                    return Err(Reason::Uninitialized);
                }
                self.heap.validate(get(0))?;
                *slot = Some(get(0).clone());
                Null
            }
            Op::NewCell(_) => Cell(self.heap.alloc_cell(get(0).clone())?),
            Op::ReadCell => {
                let Cell(h) = get(0) else {
                    return Err(Reason::Invalid);
                };
                self.heap.cell(*h)?.clone()
            }
            Op::WriteCell => {
                let Cell(h) = get(0) else {
                    return Err(Reason::Invalid);
                };
                self.heap.write_cell(*h, get(1).clone())?;
                Null
            }
            Op::Closure(f) => {
                let captures = (0..args.len())
                    .map(|i| match get(i) {
                        Cell(h) => Ok(*h),
                        _ => Err(Reason::Invalid),
                    })
                    .collect::<Result<_>>()?;
                Closure(self.heap.alloc_closure(ClosureData {
                    function: self.program.function_slot(*f),
                    captures,
                })?)
            }
            Op::Beside(f) => {
                let Closure(h) = get(0) else {
                    return Err(Reason::Invalid);
                };
                let captures = self.heap.closure(*h)?.captures.clone();
                Closure(self.heap.alloc_closure(ClosureData {
                    function: self.program.function_slot(*f),
                    captures,
                })?)
            }
            Op::Index | Op::IndexFromEnd => {
                if let Frozen(h) = *get(0) {
                    let key = get(1).clone();
                    if *op == Op::IndexFromEnd
                        && let Int(i) = key
                        && i >= 0
                        && let Some(len) = self.heap.frozen(h)?.len()
                    {
                        self.frozen_index(h, &Int(len as i64 - i))?
                    } else {
                        self.frozen_index(h, &key)?
                    }
                } else {
                    self.index(get(0), get(1), *op == Op::IndexFromEnd)?
                }
            }
            Op::Slice {
                lower_end,
                upper_end,
            } => self.slice(
                get(0).clone(),
                get(1).clone(),
                get(2).clone(),
                *lower_end,
                *upper_end,
            )?,
            Op::Object => Object(match ty {
                Type::Class(class) => self.alloc_instance(class)?,
                _ => self.heap.alloc_object()?,
            }),
            Op::Variant(tag) => {
                let object = self.heap.alloc_object()?;
                for (index, &reg) in args.iter().enumerate() {
                    let value = self.regs[base + reg as usize].clone();
                    if let Some(key) = self.variant_keys.get(index) {
                        self.heap.set_field(object, key.as_str(), value)?;
                    } else {
                        self.heap
                            .set_field(object, &format!("$hidl.{index}"), value)?;
                    }
                }
                self.heap.seal_record(object, tag)?;
                Object(object)
            }
            Op::VariantIs(tag) => Bool(match get(0) {
                Object(handle) => self.heap.object(*handle)?.shape() == Some(tag.as_str()),
                _ => false,
            }),
            Op::Has(name) => {
                // Only an object can have it.
                match get(0) {
                    Object(h) => Bool(self.heap.object(*h)?.get(name).is_some()),
                    _ => Bool(false),
                }
            }
            Op::RecordInput(id) => {
                let wanted = &self.program.mir().records[*id as usize];
                let known = self.program.mir();
                let spelled = |id: usize| known.spelled(Type::Record(id as u32));
                let refuse = |why: String| Err(Reason::Struct { wanted: spelled(*id as usize), why });
                let h = match get(0) {
                    Object(h) => h,
                    Map(_) => {
                        let wanted = spelled(*id as usize);
                        return refuse(format!(
                            "got a map. Read the data with a type to get a {wanted}, for example `let one: {wanted} = json.parse(text)`"
                        ));
                    }
                    Null => return refuse("got null".into()),
                    _ => return refuse("got another value".into()),
                };
                let input = self.heap.object(*h)?;
                let shape = &self.program.shapes()[*id as usize];
                if let Some(name) = input.shape() {
                    if wanted != name {
                        let own = known.records.iter().position(|known| known == name);
                        return refuse(format!("got {}", own.map_or("another struct".into(), spelled)));
                    }
                    Bool(true)
                } else {
                    if let Some((name, _)) = input.iter().find(|(k, _)| !shape.takes(k.as_str())) {
                        return refuse(format!("which has no field '{}'", name.as_str()));
                    }
                    Bool(false)
                }
            }
            Op::Layer(id) => {
                let name = &self.program.mir().records[*id as usize];
                let object = self.heap.alloc_object()?;
                for i in 0..args.len() {
                    let Object(h) = get(i) else {
                        return Err(Reason::Invalid);
                    };
                    let fields = self.heap.object(*h)?.clone();
                    if fields.shape() != Some(name) {
                        return Err(Reason::Invalid);
                    }
                    for (key, value) in fields.iter().take(fields.supplied()) {
                        self.heap.set_field(object, key.as_str(), value.clone())?;
                    }
                }
                Object(object)
            }
            Op::Materialize(id) => {
                let Object(h) = get(0) else {
                    return Err(Reason::Invalid);
                };
                let shape = &self.program.shapes()[*id as usize];
                if args.len() != shape.fields.len() + 1 {
                    return Err(Reason::Invalid);
                }
                let input = self.heap.object(*h)?.clone();
                let object = self.heap.alloc_object()?;
                for (key, v) in input.iter() {
                    let value = match shape.offset(key.as_str()) {
                        Some(offset) => get(offset + 1),
                        None if shape.takes(key.as_str()) => v,
                        None => return Err(Reason::Invalid),
                    };
                    self.heap.set_field(object, key.as_str(), value.clone())?;
                }
                for (i, f) in shape.fields.iter().enumerate() {
                    if input.get(&f.name).is_none() {
                        self.heap.set_field(object, &f.name, get(i + 1).clone())?;
                    }
                }
                self.heap
                    .seal_record(object, &self.program.mir().records[*id as usize])?;
                self.heap.mark_supplied(object, input.iter().len())?;
                if self.current.is_some() {
                    self.note_late(object);
                }
                Object(object)
            }
            Op::Record(id) | Op::PartialRecord(id, _) => {
                let name = self
                    .program
                    .mir()
                    .records
                    .get(*id as usize)
                    .ok_or(Reason::Invalid)?;
                let object = self.heap.alloc_object()?;
                for pair in args.as_chunks::<2>().0 {
                    let Text(key) = &self.regs[base + pair[0] as usize] else {
                        return Err(Reason::Invalid);
                    };
                    self.heap.set_field(
                        object,
                        key.as_str(),
                        self.regs[base + pair[1] as usize].clone(),
                    )?;
                }
                self.heap.seal_record(object, name)?;
                if let Op::PartialRecord(_, count) = op {
                    self.heap.mark_supplied(object, *count as usize)?;
                }
                if self.current.is_some() {
                    self.note_late(object);
                }
                Object(object)
            }
            Op::Core => {
                #[cfg(feature = "bindings")]
                if self.core.is_none() {
                    self.worker_core().map_err(|_| Reason::Invalid)?;
                }
                let handle = self.core.as_ref().ok_or(Reason::Invalid)?.handle();
                self.heap.object(handle)?;
                Object(handle)
            }
            Op::Map => Map(self.heap.alloc_map()?),
            Op::Spread => {
                self.spread(get(0).clone(), get(1).clone())?;
                Null
            }
            Op::Push => {
                let List(h) = get(0) else {
                    return Err(Reason::Invalid);
                };
                let value = self.check_write(get(0), get(1).clone())?;
                self.heap.push(*h, value)?;
                Null
            }
            Op::Entries => self.entries(get(0).clone())?,
            Op::ListNew => {
                let Type::List(el) = ty else {
                    return Err(Reason::Invalid);
                };
                let regs = std::mem::take(&mut self.regs);
                let items = args.iter().map(|&r| scalar_clone(&regs[base + r as usize]));
                let made = self.list_new(el, items);
                self.regs = regs;
                made?
            }
            Op::ListCopy => {
                let Type::List(el) = ty else {
                    return Err(Reason::Invalid);
                };
                let list = get(0).clone();
                self.list_copy(&list, el)?
            }
            Op::ListLen => Int(self.list_len(get(0))?),
            Op::ListGet { .. } => {
                let Int(index) = *get(1) else {
                    return Err(Reason::Invalid);
                };
                self.list_get(get(0), index, ty)?
            }
            Op::ListSet { .. } => {
                let (list, Int(index), value) = (get(0).clone(), get(1).clone(), get(2).clone())
                else {
                    return Err(Reason::Invalid);
                };
                self.list_put(&list, index, value)?;
                Null
            }
            Op::ListPush => {
                let (list, value) = (get(0).clone(), get(1).clone());
                self.list_push(&list, value)?;
                Null
            }
            Op::ListPop => {
                let list = get(0).clone();
                self.list_pop(&list, ty)?
            }
            Op::List
            | Op::Int(_)
            | Op::Bool(_)
            | Op::Str(_)
            | Op::Box
            | Op::Literal(..)
            | Op::Copy
            | Op::CallStatic { .. }
            | Op::LoadSlot { .. }
            | Op::StoreSlot { .. }
            | Op::Vec2
            | Op::Vec3
            | Op::Vec4
            | Op::VecLane(_)
            | Op::BufLoad { .. }
            | Op::BufStore { .. }
            | Op::BufLen
            | Op::MakeVariantTag { .. }
            | Op::VariantTagEq { .. }
            | Op::VariantPayload { .. }
            | Op::Not
            | Op::Load(_)
            | Op::Member(_)
            | Op::Function(_)
            | Op::Binary(_)
            | Op::Put
            | Op::Call
            | Op::Begin
            | Op::CallDyn => unreachable!(),
        })
    }
}

/// A number written out in the source, for a parameter of the type `ty` if that
/// is a float.
pub(super) fn float(ty: Type, short: u32, long: u64) -> Option<Value> {
    match ty {
        Type::F32 => Some(Value::F32(f32::from_bits(short))),
        Type::F64 => Some(Value::F64(f64::from_bits(long))),
        _ => None,
    }
}
