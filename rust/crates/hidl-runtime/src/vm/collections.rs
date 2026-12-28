use super::*;
use crate::{Fields, List};
use hidl_compiler::bytecode::WORLD;
use hidl_compiler::mir::{Binary, COMPONENT_KIND, Element};

/// The numbers of a list added together, and of the type of `zero`. For `null` it is an int if all of them are.
pub fn sum(items: &[Value], zero: &Value) -> std::result::Result<Value, &'static str> {
    let (mut whole, mut all) = (Some(0i64), 0.0);
    for item in items {
        all += match item {
            Value::Int(n) => *n as f64,
            Value::F32(n) => f64::from(*n),
            Value::F64(n) => *n,
            _ => return Err("only numbers can be summed"),
        };
        whole = match (whole, item) {
            (Some(sum), Value::Int(n)) => Some(sum.checked_add(*n).ok_or("the sum is too large for an int")?),
            _ => None,
        };
    }
    Ok(match (zero, whole) {
        (Value::F32(_), _) => Value::F32(crate::canonical_f32(all as f32)),
        (Value::Null | Value::Int(_), Some(whole)) => Value::Int(whole),
        _ => Value::F64(crate::canonical_f64(all)),
    })
}

/// Whether two values are the same for `==`. With `contents` two lists count by their items and two maps by what stands at
/// their keys, wherever they are. Without it they are only the same as themselves. `alike` compares what holds nothing.
fn same(heap: &Heap, l: &Value, r: &Value, contents: bool, alike: impl Fn(&Value, &Value) -> Result<bool>) -> Result<bool> {
    let mut todo = vec![(l, r)];
    // What holds itself is compared once.
    let mut compared = std::collections::BTreeSet::new();
    // An object of a class and an entity are only the same as themselves.
    let is_plain = |fields: &Fields| {
        fields.shape().is_none()
            && fields.closed().is_none()
            && fields.variant_tag().is_none_or(|tag| tag & crate::show::CLASS_TAG == 0)
    };
    while let Some((a, b)) = todo.pop() {
        heap.validate(a)?;
        heap.validate(b)?;
        let (x, y) = match (a, b) {
            (Value::Tuple(l), Value::Tuple(r)) => {
                let (x, y) = (heap.list(*l)?, heap.list(*r)?);
                if x.len() != y.len() {
                    return Ok(false);
                }
                if compared.insert((l.key.slot, r.key.slot)) {
                    todo.extend(x.iter().zip(y).rev());
                }
                continue;
            }
            (Value::List(l), Value::List(r)) if contents => {
                let (x, y) = (heap.list(*l)?, heap.list(*r)?);
                if x.len() != y.len() {
                    return Ok(false);
                }
                if l == r || !compared.insert((l.key.slot, r.key.slot)) {
                    continue;
                }
                // Most lists hold numbers or texts, and those don't have to wait.
                for (l, r) in x.iter().zip(y) {
                    if l.reference().is_some() && r.reference().is_some() {
                        todo.push((l, r));
                    } else if !alike(l, r)? {
                        return Ok(false);
                    }
                }
                continue;
            }
            (Value::Object(l), Value::Object(r)) => (heap.object(*l)?, heap.object(*r)?),
            (Value::Map(l), Value::Map(r)) if contents => (heap.map(*l)?, heap.map(*r)?),
            (Value::Map(l), Value::Object(r)) if contents => (heap.map(*l)?, heap.object(*r)?),
            (Value::Object(l), Value::Map(r)) if contents => (heap.object(*l)?, heap.map(*r)?),
            _ => {
                if !alike(a, b)? {
                    return Ok(false);
                }
                continue;
            }
        };
        if x.shape().is_none() && a == b {
            continue;
        }
        let is_same_kind = match (x.shape(), y.shape()) {
            (Some(x), Some(y)) => x == y,
            (None, None) => contents && is_plain(x) && is_plain(y),
            _ => false,
        };
        if !is_same_kind || x.iter().len() != y.iter().len() {
            return Ok(false);
        }
        let slots = a.reference().zip(b.reference());
        if !slots.is_some_and(|((_, a), (_, b))| compared.insert((a.slot, b.slot))) {
            continue;
        }
        // Mostly the keys stand in the same order. Those that don't are looked up.
        let is_in_order = x.iter().zip(y.iter()).all(|((x, _), (y, _))| x.as_str() == y.as_str());
        if is_in_order {
            todo.extend(x.iter().zip(y.iter()).map(|((_, x), (_, y))| (x, y)).rev());
            continue;
        }
        let at: BTreeMap<&str, &Value> = y.iter().map(|(key, value)| (key.as_str(), value)).collect();
        for (key, l) in x.iter() {
            let Some(&r) = at.get(key.as_str()) else {
                return Ok(false);
            };
            todo.push((l, r));
        }
    }
    Ok(true)
}

impl Heap {
    /// Whether two values are the same, for the library: as `==` has it, or with `contents` as [`same`] says. Two lengths
    /// of different units aren't the same here, since only the VM knows how large a `pt` is.
    pub fn same(&self, l: &Value, r: &Value, contents: bool) -> std::result::Result<bool, Trap> {
        let time = |value: &Value| match value {
            Value::Seconds(n) => Some(n * 1000.),
            Value::Milliseconds(n) => Some(*n),
            _ => None,
        };
        let alike = |a: &Value, b: &Value| match (time(a), time(b)) {
            (Some(a), Some(b)) => Ok(a == b),
            _ => Ok(math::binary(Binary::Eq, a, b, 0)? == Value::Bool(true)),
        };
        // Comparing whether two values are equal always gives an answer, so only a handle can be wrong.
        same(self, l, r, contents, alike).map_err(|_| Trap::StaleHandle)
    }
}

/// Whether both are the same number, or none at all.
fn same_number(a: impl Into<f64>, b: impl Into<f64>) -> bool {
    let (a, b) = (a.into(), b.into());
    a == b || a.is_nan() && b.is_nan()
}

impl Vm {
    /// Whether a variable that held the one value and got the other one holds no other one than before. A list, a map and an
    /// object are only the same as themselves, whatever is in them.
    pub fn unchanged(&self, before: &Value, now: &Value) -> Result<bool> {
        same(&self.heap, before, now, false, |a, b| {
            if self.binary(Binary::Eq, a, b)? == Value::Bool(true) {
                return Ok(true);
            }
            let lanes = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| same_number(a, b));
            Ok(match (a, b) {
                (Value::F32(a), Value::F32(b)) => same_number(*a, *b),
                (Value::F64(a), Value::F64(b)) => same_number(*a, *b),
                (Value::Quat(a), Value::Quat(b)) => lanes(&a[..], &b[..]),
                (Value::Mat4(a), Value::Mat4(b)) => lanes(&a[..], &b[..]),
                _ => a.lanes().zip(b.lanes()).is_some_and(|(a, b)| lanes(a, b)),
            })
        })
    }

    pub(super) fn equal_structural(&self, l: &Value, r: &Value) -> Result<bool> {
        same(&self.heap, l, r, false, |a, b| Ok(self.binary(Binary::Eq, a, b)? == Value::Bool(true)))
    }
    /// What `item in all` says.
    pub(super) fn holds(&mut self, all: &Value, item: &Value) -> Result<bool> {
        let same = |vm: &Self, one: &Value| {
            Ok::<_, Reason>(vm.binary_slow(hidl_compiler::mir::Binary::Eq, one, item)? == Value::Bool(true))
        };
        let refused = |message: String| Reason::Missing { name: "in".into(), message };
        let key = || match item {
            Value::Text(name) => Ok(name.as_str()),
            _ => Err(refused("`in` requires text on the left for a map or text.".into())),
        };
        match all {
            Value::List(list) | Value::Tuple(list) => {
                for one in self.heap.list(*list)? {
                    if same(self, one)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Value::Map(map) => Ok(self.heap.map(*map)?.get(key()?).is_some()),
            Value::Object(object) if self.heap.object(*object)?.shape().is_none() && self.class_of(*object).is_none() => {
                Ok(self.heap.object(*object)?.get(key()?).is_some())
            }
            Value::Text(text) => Ok(text.as_str().contains(key()?)),
            Value::Frozen(frozen) => {
                let frozen = self.heap.frozen(*frozen)?.clone();
                // Only a list gives something for a place, and an empty one of either kind holds nothing.
                if frozen.get(0).is_none() && !frozen.is_empty() {
                    return Ok(frozen.field(key()?).is_some());
                }
                for at in 0..frozen.len().unwrap_or(0) {
                    let Some(one) = frozen.get(at) else { continue };
                    let one = one.to_vm_value(&mut self.heap)?;
                    if same(self, &one)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            _ => {
                let what = if *all == Value::Null { "null" } else { "another value" };
                Err(refused(format!("`in` requires a list, a map, text or a range, found {what}.")))
            }
        }
    }
    // Retain the typed boundary across dynamic aliases. A recycled slot
    // only inherits a contract if the full generational handle agrees.
    pub(super) fn check_collection(&self, v: &Value, expected: Type) -> Result<()> {
        // Every write since the contract was made went through `check_write` or
        // a typed instruction, so the elements need no second look.
        if self.has_contract(v, expected) {
            return Ok(());
        }
        // Every map is one of anything, and keeps what else it promised.
        if expected == Type::Map(Element::Any) && matches!(v, Value::Map(_)) {
            return Ok(());
        }
        match (v, expected) {
            (Value::Map(h), Type::Map(e)) => {
                for (_, item) in self.heap.map(*h)?.iter() {
                    self.guard(item, e.ty())?;
                }
            }
            (Value::List(h), Type::List(e)) => {
                for item in self.heap.list(*h)? {
                    self.guard(item, e.ty())?;
                }
            }
            _ => {
                return Err(Reason::Boundary {
                    expected,
                    actual: Type::Dynamic,
                });
            }
        }
        let slot = v.reference().unwrap().1.slot;
        let mut types = self.contracts.borrow_mut();
        if let Some((handle, old)) = types.get(&slot)
            && handle == v
            && *old != expected
        {
            return Err(Reason::Boundary {
                expected,
                actual: *old,
            });
        }
        types.insert(slot, (v.clone(), expected));
        Ok(())
    }
    #[inline]
    pub(super) fn has_contract(&self, v: &Value, expected: Type) -> bool {
        let Some((_, key)) = v.reference() else {
            return false;
        };
        let recent = &self.signed[key.slot as usize % self.signed.len()];
        if let Some((known, ty)) = recent.get()
            && known == key
        {
            return ty == expected;
        }
        let contracts = self.contracts.borrow();
        let Some((_, ty)) = contracts.get(&key.slot).filter(|(handle, _)| handle == v) else {
            return false;
        };
        recent.set(Some((key, *ty)));
        *ty == expected
    }
    /// Record the element type of a list that was just made from elements
    /// whose types are known.
    fn sign(&mut self, h: Handle<List>, el: Element) -> Value {
        let list = Value::List(h);
        let entry = (list.clone(), Type::List(el));
        self.contracts.get_mut().insert(h.key.slot, entry);
        list
    }
    pub(super) fn list_new(
        &mut self,
        el: Element,
        items: impl ExactSizeIterator<Item = Value>,
    ) -> Result<Value> {
        let h = self.heap.list_literal(items)?;
        Ok(self.sign(h, el))
    }
    pub(super) fn list_copy(&mut self, list: &Value, el: Element) -> Result<Value> {
        let &Value::List(h) = list else {
            return Err(Reason::Invalid);
        };
        let h = self.heap.list_copy(h)?;
        Ok(self.sign(h, el))
    }
    pub(super) fn list_len(&self, list: &Value) -> Result<i64> {
        let &Value::List(h) = list else {
            return Err(Reason::Invalid);
        };
        Ok(self.heap.list(h)?.len() as i64)
    }
    /// The host may have written anything into the list, so the element is
    /// checked against the type the reader was compiled for.
    pub(super) fn list_get(&self, list: &Value, index: i64, ty: Type) -> Result<Value> {
        let &Value::List(h) = list else {
            return Err(Reason::Invalid);
        };
        let items = self.heap.list(h)?;
        let length = items.len();
        let value = usize::try_from(index)
            .ok()
            .and_then(|i| items.get(i))
            .ok_or(Reason::Bounds { index, length })?;
        if !typed::plainly(value, ty) {
            self.guard(value, ty)?;
        }
        Ok(scalar_clone(value))
    }
    pub(super) fn list_put(&mut self, list: &Value, index: i64, value: Value) -> Result<()> {
        let &Value::List(h) = list else {
            return Err(Reason::Invalid);
        };
        let length = self.heap.list(h)?.len();
        let i = usize::try_from(index)
            .ok()
            .filter(|&i| i < length)
            .ok_or(Reason::Bounds { index, length })?;
        Ok(self.heap.list_set(h, i, value)?)
    }
    pub(super) fn list_push(&mut self, list: &Value, value: Value) -> Result<()> {
        let &Value::List(h) = list else {
            return Err(Reason::Invalid);
        };
        Ok(self.heap.push(h, value)?)
    }
    /// The bound method for `name` on a value only known to be a list at run
    /// time, or `None` when this is not such a method.
    pub(super) fn list_method(&mut self, v: &Value, name: &str) -> Option<Result<Value>> {
        let known = match v {
            Value::List(_) => matches!(name, "push" | "pop" | "insert" | "remove" | "clear" | "sum"),
            // Something that stands at this key goes first, since `data.clear` reads it.
            Value::Map(h) => matches!(name, "remove" | "clear") && self.heap.map(*h).is_ok_and(|fields| fields.get(name).is_none()),
            Value::Task(_) => name == "stop",
            _ => false,
        };
        if !known {
            return None;
        }
        Some(
            self.heap
                .alloc_bound_list(v.clone(), name)
                .map(Value::Closure)
                .map_err(Reason::from),
        )
    }
    /// Call a method made by [`Vm::list_method`].
    pub(super) fn call_bound_list(
        &mut self,
        h: Handle<Closure>,
        args: &[Value],
        written: Option<(u32, u64)>,
    ) -> Result<Value> {
        let [list, name] = self.heap.closure(h)?.captures[..] else {
            return Err(Reason::Invalid);
        };
        let list = self.heap.cell(list)?.clone();
        let Value::Text(name) = self.heap.cell(name)?.clone() else {
            return Err(Reason::Invalid);
        };
        if let Value::Task(task) = list {
            let id = self.heap.task(task)?.id;
            if !args.is_empty() {
                return Err(super::reason::miscounted(0, args.len()));
            }
            self.cancel_task(id);
            return Ok(Value::Null);
        }
        if let ("clear", []) = (name.as_str(), args) {
            self.heap.clear(&list)?;
            return Ok(Value::Null);
        }
        if let Value::Map(entries) = list {
            return match (name.as_str(), args) {
                ("remove", [Value::Text(key)]) => Ok(self.heap.map_remove(entries, key.as_str())?.unwrap_or(Value::Null)),
                _ => Err(Reason::Invalid),
            };
        }
        let Value::List(items) = list else {
            return Err(Reason::Invalid);
        };
        match (name.as_str(), args) {
            ("insert", [Value::Int(index), value]) => {
                let length = self.heap.list(items)?.len();
                let at = usize::try_from(*index).ok().filter(|&at| at <= length);
                let at = at.ok_or(Reason::Bounds { index: *index, length })?;
                let value = match (self.check_write(&list, value.clone()), written) {
                    (Err(why), Some(written)) => fitting(why, written)?,
                    (checked, _) => checked?,
                };
                self.heap.insert(items, at, value)?;
                Ok(Value::Null)
            }
            ("push", [value]) => {
                let value = match (self.check_write(&list, value.clone()), written) {
                    (Err(why), Some(written)) => fitting(why, written)?,
                    (checked, _) => checked?,
                };
                self.heap.push(items, value)?;
                Ok(Value::Null)
            }
            ("sum", []) => sum(self.heap.list(items)?, &Value::Null).map_err(|why| Reason::Unfit(format!("sum doesn't support this: {why}"))),
            // `None` and a bad index fault like reading past the end.
            ("pop", []) => {
                let length = self.heap.list(items)?.len();
                self.heap.pop(items)?.ok_or(Reason::Bounds { index: -1, length })
            }
            ("remove", &[Value::Int(index)]) => {
                let length = self.heap.list(items)?.len();
                let removed = match usize::try_from(index) {
                    Ok(i) => self.heap.remove_at(items, i)?,
                    Err(_) => None,
                };
                removed.ok_or(Reason::Bounds { index, length })
            }
            _ => Err(Reason::Invalid),
        }
    }
    /// Faults like reading `xs[^1]` when the list is empty.
    pub(super) fn list_pop(&mut self, list: &Value, ty: Type) -> Result<Value> {
        let last = self.list_len(list)? - 1;
        let value = self.list_get(list, last, ty)?;
        let &Value::List(h) = list else {
            return Err(Reason::Invalid);
        };
        self.heap.pop(h)?;
        Ok(value)
    }
    /// `value` as a list or map with a type for its values has it.
    pub(super) fn check_write(&self, target: &Value, value: Value) -> Result<Value> {
        self.heap.validate(target)?;
        if let Some((_, key)) = target.reference()
            && let Some((handle, Type::Map(el) | Type::List(el))) =
                self.contracts.borrow().get(&key.slot)
            && handle == target
        {
            if let Some(wider) = typed::widened(&value, el.ty()) {
                return Ok(wider);
            }
            self.guard(&value, el.ty())?;
        }
        Ok(value)
    }
    /// [`Self::put`], with the bits of a number written out in the source.
    pub(super) fn put_given(
        &mut self,
        target: Value,
        key: Value,
        value: Value,
        written: Option<(u32, u64)>,
    ) -> Result<()> {
        let Some(written) = written else {
            return self.put(target, key, value);
        };
        match self.put(target.clone(), key.clone(), value) {
            Err(why) => self.put(target, key, fitting(why, written)?),
            done => done,
        }
    }
    /// Writes an element or a field as a script does, checks included. A number
    /// counts as one written out in the source.
    #[cfg(feature = "debugger")]
    pub fn debug_put(&mut self, target: Value, key: Value, value: Value) -> Result<()> {
        let written = written(&value);
        self.put_given(target, key, value, written)
    }
    /// `value` as a variable of the module can have it.
    #[cfg(feature = "debugger")]
    pub fn debug_fit(&self, global: hidl_compiler::mir::Global, value: Value) -> Result<Value> {
        let ty = self.program.mir().globals.get(global).ok_or(Reason::Invalid)?.ty;
        if let Some(wider) = typed::widened(&value, ty) {
            return Ok(wider);
        }
        let Err(why) = self.guard(&value, ty) else {
            return Ok(value);
        };
        match written(&value) {
            Some(bits) => fitting(why, bits),
            None => Err(why),
        }
    }
    /// `value` as a field of an instance or of a component has it, or why it can not, if it is declared
    /// with a type that says so. A routine from before a reload is held to the types
    /// of today, as the objects are.
    pub(super) fn check_field(&self, h: Handle<crate::Object>, name: &str, value: Value) -> Result<Value> {
        let object = self.heap.object(h)?;
        let program = self.current.as_ref().unwrap_or(&self.program);
        let class = object.variant_tag().filter(|tag| tag & super::CLASS_TAG != 0);
        let class = class.and_then(|tag| program.classes().get((tag & !super::CLASS_TAG) as usize));
        let (kind, whose) = if let Some(class) = class {
            let Some((_, ty)) = class.fields.iter().find(|f| f.0 == name) else {
                return Ok(value);
            };
            if *ty != Type::Dynamic {
                // Any number fits a behaviour, as it does when the host sets one.
                let any = class.fields.iter().any(|(name, _)| name == WORLD);
                return self.as_declared(value, *ty, false, any, (&class.name, name));
            }
            (i64::from(class.id), class.name.as_str())
        } else {
            let Some(kind) = object.closed() else {
                return Ok(value);
            };
            // What is there fits, so another one of its kind does.
            let now = object.get(name);
            if now.is_some_and(|now| typed::is_same_kind(now, &value)) {
                return Ok(value);
            }
            let is_short = matches!(now, Some(Value::F32(_)));
            let Some(record) = super::closed::component(kind) else {
                return Ok(self.as_kept(kind, name, value, is_short));
            };
            let whose = program.mir().records.get(record as usize).map_or("", |name| name.rsplit("::").next().unwrap_or(name));
            (COMPONENT_KIND + i64::from(record), whose)
        };
        match program.mir().declared_field(kind, name) {
            Some(field) => {
                let any = class.is_none_or(|class| class.fields.iter().any(|(name, _)| name == WORLD));
                self.as_declared(value, field.ty, field.or_null, any, (whose, name))
            }
            None => Ok(value),
        }
    }

    /// `value` as a `ty`, or why it is none. `any` says that every number fits a float. The names of whatever has the field and
    /// of the field itself are for the message.
    fn as_declared(&self, value: Value, ty: Type, or_null: bool, any: bool, (whose, name): (&str, &str)) -> Result<Value> {
        if typed::plainly(&value, ty) || or_null && matches!(value, Value::Null) {
            return Ok(value);
        }
        if let Some(wider) = typed::widened(&value, ty) {
            return Ok(wider);
        }
        if any && let Some(number) = typed::shortened(&value, ty) {
            return Ok(number);
        }
        if let Some(vector) = self.as_vector(&value, ty) {
            return Ok(vector);
        }
        let program = self.current.as_ref().unwrap_or(&self.program);
        let mark = if or_null { "?" } else { "" };
        let checked = self.guard(&value, ty).map_err(|why| match why {
            Reason::Boundary { expected, actual } => Reason::Field {
                class: whose.into(),
                field: name.into(),
                declared: program.mir().spelled(ty) + mark,
                given: match expected == ty {
                    true => self.spelled(&value),
                    false => format!("one with {}", program.mir().spelled(actual)),
                },
                expected,
                actual,
            },
            Reason::Object { given, .. } => Reason::Field {
                class: whose.into(),
                field: name.into(),
                declared: program.mir().spelled(ty) + mark,
                given,
                expected: ty,
                actual: Type::Dynamic,
            },
            why => why,
        });
        checked.map(|()| value)
    }

    /// A tuple of as many numbers as the vector `ty` has is one.
    pub(super) fn as_vector(&self, value: &Value, ty: Type) -> Option<Value> {
        let &Value::Tuple(h) = value else { return None };
        let parts = self.heap.list(h).ok().filter(|parts| Some(parts.len()) == ty.vec_lanes().map(usize::from))?;
        let part = |at: usize| match typed::shortened(&parts[at], Type::F32).unwrap_or_else(|| parts[at].clone()) {
            Value::F32(number) => Some(number),
            _ => None,
        };
        Some(match ty {
            Type::Vec2 => Value::Vec2([part(0)?, part(1)?].into()),
            Type::Vec3 => Value::Vec3([part(0)?, part(1)?, part(2)?].into()),
            _ => Value::Vec4([part(0)?, part(1)?, part(2)?, part(3)?].into()),
        })
    }

    /// What a value is, for messages.
    fn spelled(&self, value: &Value) -> String {
        let tag = match value {
            Value::Object(h) => self.heap.object(*h).ok().and_then(|of| of.variant_tag()),
            _ => None,
        };
        let id = tag.filter(|tag| tag & super::CLASS_TAG != 0);
        let program = self.current.as_ref().unwrap_or(&self.program);
        let class = id.and_then(|id| program.classes().get((id & !super::CLASS_TAG) as usize));
        match (class, self.guard(value, Type::Unit)) {
            (Some(class), _) => class.name.clone(),
            (None, Err(Reason::Boundary { actual, .. })) if actual != Type::Dynamic => {
                self.program.mir().spelled(actual)
            }
            _ => "a value of another type".into(),
        }
    }
    pub(super) fn put(&mut self, target: Value, key: Value, value: Value) -> Result<()> {
        let value = self.check_write(&target, value)?;
        match (target, key) {
            (Value::Buffer(h), Value::Int(i)) => {
                let len = self.heap.buffer(h)?.len();
                let idx = usize::try_from(i)
                    .ok()
                    .filter(|&j| j < len)
                    .ok_or(Reason::Bounds {
                        index: i,
                        length: len,
                    })?;
                self.heap.buffer_mut(h)?.set(idx, &value)?;
            }
            (Value::Object(h), Value::Text(k)) => {
                let value = self.check_field(h, k.as_str(), value)?;
                self.set_member(h, k.as_str(), value)?;
            }
            (Value::Map(h), Value::Text(k)) => {
                self.heap.map_insert(h, k.as_str(), value)?;
            }
            (Value::Task(h), Value::Text(k)) => {
                let id = self.heap.task(h)?.id;
                match (k.as_str(), value) {
                    ("paused", Value::Bool(paused)) => self.set_paused(id, paused)?,
                    ("paused", _) => return Err(Reason::Unfit("`paused` of a task must be true or false.".into())),
                    ("running" | "stop", _) => return Err(Reason::Unfit(format!("`{}` of a task is read-only.", k.as_str()))),
                    (name, _) => return Err(Reason::Member(name.into())),
                }
            }
            (Value::List(h), Value::Int(index)) => {
                let length = self.heap.list(h)?.len();
                let i = usize::try_from(index)
                    .ok()
                    .filter(|&i| i < length)
                    .ok_or(Reason::Bounds { index, length })?;
                self.heap.list_set(h, i, value)?;
            }
            (target, key) => return Err(super::reason::unindexed(&target, &key)),
        }
        Ok(())
    }
    fn fields(&self, source: &Value) -> Result<&crate::Fields> {
        Ok(match source {
            Value::Map(h) => self.heap.map(*h)?,
            Value::Object(h) => self.heap.object(*h)?,
            _ => return Err(Reason::Invalid),
        })
    }
    pub(super) fn spread(&mut self, target: Value, source: Value) -> Result<()> {
        let fields = self.fields(&source)?.clone();
        for (k, v) in fields.0 {
            self.put(target.clone(), Value::Text(k), v)?;
        }
        Ok(())
    }
    /// `[key, value, key, value, ...]`, which is what `for` walks.
    pub(super) fn entries(&mut self, source: Value) -> Result<Value> {
        let entries = if let Value::Frozen(h) = source {
            self.frozen_entries(h)?
        } else if let Value::List(h) | Value::Tuple(h) = source {
            self.heap
                .list(h)?
                .iter()
                .enumerate()
                .flat_map(|(i, v)| [Value::Int(i as i64), v.clone()])
                .collect()
        } else if let Value::Text(text) = &source {
            let letters = text.as_str().chars().enumerate();
            let entry = |(i, c): (usize, char)| [Value::Int(i as i64), Value::Text(c.to_string().into())];
            letters.flat_map(entry).collect()
        } else if !matches!(source, Value::Map(_) | Value::Object(_)) {
            return Err(super::reason::unlooped(&source));
        } else {
            self.fields(&source)?
                .iter()
                .flat_map(|(k, v)| [Value::Text(k.clone()), v.clone()])
                .collect()
        };
        Ok(Value::List(self.heap.list_from(entries)?))
    }
    fn frozen_entries(&mut self, h: Handle<crate::Frozen>) -> Result<Vec<Value>> {
        use crate::frozen::FrozenNode;
        let frozen = self.heap.frozen(h)?.clone();
        let keys: Vec<Value> = match frozen.segment.node(frozen.root) {
            Some(FrozenNode::List { len, .. } | FrozenNode::Tuple { len, .. }) => {
                (0..i64::from(*len)).map(Value::Int).collect()
            }
            Some(&FrozenNode::Object { start, len, .. } | &FrozenNode::Map { start, len }) => frozen
                .segment
                .entry_slice(start, len)
                .iter()
                .map(|&(key, len, _)| Value::Text(frozen.segment.str_slice(key, len).into()))
                .collect(),
            _ => return Err(Reason::Invalid),
        };
        let mut entries = Vec::with_capacity(keys.len() * 2);
        for key in keys {
            let value = self.frozen_index(h, &key)?;
            entries.push(key);
            entries.push(value);
        }
        Ok(entries)
    }
    pub(super) fn slice(
        &mut self,
        v: Value,
        a: Value,
        b: Value,
        ra: bool,
        rb: bool,
    ) -> Result<Value> {
        let length = match &v {
            Value::List(h) => self.heap.list(*h)?.len(),
            Value::Text(s) => s.as_str().chars().count(),
            _ => return Err(Reason::Invalid),
        };
        let bound = |x, reverse, default| match x {
            Value::Null => Ok(default),
            Value::Int(index) => {
                let n = usize::try_from(index)
                    .ok()
                    .filter(|&i| i <= length)
                    .ok_or(Reason::Bounds { index, length })?;
                Ok(if reverse { length - n } else { n })
            }
            _ => Err(Reason::Invalid),
        };
        let lo = bound(a, ra, 0)?;
        let hi = bound(b, rb, length)?;
        if lo > hi {
            return Err(Reason::Bounds {
                index: lo as i64,
                length: hi,
            });
        }
        match v {
            Value::List(h) => Ok(Value::List(
                self.heap.list_from(self.heap.list(h)?[lo..hi].to_vec())?,
            )),
            Value::Text(s) => Ok(Value::Text(
                s.as_str()
                    .chars()
                    .skip(lo)
                    .take(hi - lo)
                    .collect::<String>()
                    .into(),
            )),
            _ => Err(Reason::Invalid),
        }
    }
}

/// The bits of a number as [`fitting`] wants them.
pub(super) fn written(value: &Value) -> Option<(u32, u64)> {
    let long = match *value {
        Value::Int(n) => n as f64,
        Value::F64(n) => n,
        _ => return None,
    };
    Some(((long as f32).to_bits(), long.to_bits()))
}

/// A number written out in the source as what could not take it wants it. Gives
/// `why` back if that is no float.
pub(super) fn fitting(why: Reason, (short, long): (u32, u64)) -> Result<Value> {
    let (Reason::Boundary { expected, .. } | Reason::Field { expected, .. }) = why else {
        return Err(why);
    };
    super::ops::float(expected, short, long).ok_or(why)
}
