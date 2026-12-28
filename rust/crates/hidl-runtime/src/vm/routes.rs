//! Short ways to what scripts of a game read from the host, for compiled code.
//!
//! `me.body.velocity` is three names, looked up one after the other. Each place in
//! a script finds its name in the same slot nearly every time, so compiled code
//! keeps that slot as a [`Hint`]. A hint is never trusted: the name in the slot
//! is compared, and a miss searches like the interpreter does.
use super::*;
use crate::{Map, Object};
use std::sync::atomic::{AtomicU64, Ordering};

/// The slot in which a name was found last, and the address of that name.
///
/// A heap has each name once and keeps it, so the same address is the same
/// name, but only in the [`Heap::era`] in which it was noted. Several heaps may
/// share a hint and write to it at the same time. So `proof` is `word` mixed with
/// the era: halves of two different writes fit together only if both noted the
/// same `word`, and then it is true for both.
#[repr(C)]
#[derive(Debug, Default)]
pub struct Hint {
    /// The slot, from bit [`SLOT`] on, and the address of the name below that.
    /// Compiled code reads both fields as well.
    pub word: AtomicU64,
    pub proof: AtomicU64,
}
/// An address needs the bits below. The slot is above.
pub const SLOT: u32 = 48;
impl Hint {
    #[inline(always)]
    fn slot(&self) -> usize {
        (self.word.load(Ordering::Relaxed) >> SLOT) as usize
    }
    /// The slot, if the name noted in this era is still in it.
    #[inline(always)]
    fn known(&self, era: u32, slots: &[(Text, Value)]) -> Option<usize> {
        let word = self.word.load(Ordering::Relaxed);
        let at = (word >> SLOT) as usize;
        (word ^ self.proof.load(Ordering::Relaxed) == u64::from(era)
            && era != 0
            && slots.get(at)?.0.address() == word & ((1 << SLOT) - 1))
            .then_some(at)
    }
    fn set(&self, era: u32, slot: usize, name: &Text) {
        let address = name.address();
        if slot >> 16 == 0 && address >> SLOT == 0 {
            let word = (slot as u64) << SLOT | address;
            self.word.store(word, Ordering::Relaxed);
            self.proof.store(word ^ u64::from(era), Ordering::Relaxed);
        }
    }
}
impl Clone for Hint {
    fn clone(&self) -> Self {
        Self::default()
    }
}
/// It says nothing about what it belongs to.
impl PartialEq for Hint {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// `a == b` for names, which are short.
#[inline(always)]
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    if a.as_ptr() == b.as_ptr() {
        return true;
    }
    // Two pieces that may overlap cover up to 16 bytes.
    match (a.first_chunk::<8>(), b.first_chunk::<8>()) {
        (Some(x), Some(y)) if a.len() <= 16 => x == y && a.last_chunk::<8>() == b.last_chunk(),
        (None, None) if a.len() >= 4 => {
            a.first_chunk::<4>() == b.first_chunk() && a.last_chunk::<4>() == b.last_chunk()
        }
        _ => a == b,
    }
}

/// Where a name is that always is the same one for this hint.
#[inline(always)]
fn place(era: u32, fields: &crate::Fields, name: &str, hint: &Hint) -> Option<usize> {
    match hint.known(era, fields.slots()) {
        Some(at) => Some(at),
        None => search(era, fields, name, hint),
    }
}
/// Where a name is that may be another one each time.
fn search(era: u32, fields: &crate::Fields, name: &str, hint: &Hint) -> Option<usize> {
    let slots = fields.slots();
    let is = |(key, _): &(Text, Value)| same(key.as_str(), name);
    let at = match hint.slot() {
        at if slots.get(at).is_some_and(is) => at,
        _ => slots.iter().position(is)?,
    };
    hint.set(era, at, &slots[at].0);
    Some(at)
}

impl Heap {
    /// A field of an object. `None` leaves it to the interpreter to find out
    /// what is the matter. A hint is for one name only.
    #[doc(hidden)]
    #[inline(always)]
    pub fn hinted_field(&self, h: Handle<Object>, name: &str, hint: &Hint) -> Option<&Value> {
        let fields = self.object(h).ok()?;
        Some(&fields.slots()[place(self.era, fields, name, hint)?].1)
    }
    /// An entry of a map, `Null` if it has none of that name. A hint is for one
    /// name only.
    #[doc(hidden)]
    #[inline(always)]
    pub fn hinted_entry(&self, h: Handle<Map>, name: &str, hint: &Hint) -> Option<&Value> {
        let fields = self.map(h).ok()?;
        Some(place(self.era, fields, name, hint).map_or(&Value::Null, |at| &fields.slots()[at].1))
    }
    /// [`Self::hinted_entry`] with a hint that any name may use.
    #[doc(hidden)]
    #[inline]
    pub fn entry_near(&self, h: Handle<Map>, name: &str, hint: &Hint) -> Option<&Value> {
        let fields = self.map(h).ok()?;
        Some(search(self.era, fields, name, hint).map_or(&Value::Null, |at| &fields.slots()[at].1))
    }
    /// Put another value into a field an object already has, or give it back
    /// when [`Heap::set_field`] has more to do than that.
    #[doc(hidden)]
    #[inline]
    pub fn hinted_set(
        &mut self,
        h: Handle<Object>,
        name: &str,
        hint: &Hint,
        value: Value,
    ) -> std::result::Result<(), Value> {
        let era = self.era;
        let Some(at) = self
            .object(h)
            .ok()
            .filter(|fields| fields.shape().is_none())
            .and_then(|fields| place(era, fields, name, hint))
        else {
            return Err(value);
        };
        self.replace_value(h, at, value)
    }
}

impl Vm {
    /// [`Heap::hinted_set`] for a value the field is declared to have. Gives the
    /// value back where that takes a closer look.
    #[doc(hidden)]
    #[inline]
    pub fn hinted_set(
        &mut self,
        h: Handle<Object>,
        name: &str,
        hint: &Hint,
        value: Value,
    ) -> std::result::Result<(), Value> {
        if !self.declared(h, name, hint, &value) {
            return Err(value);
        }
        self.heap.hinted_set(h, name, hint, value)
    }
    /// Whether a field is surely declared to have such a value.
    fn declared(&self, h: Handle<Object>, name: &str, hint: &Hint, value: &Value) -> bool {
        let Ok(fields) = self.heap.object(h) else {
            return false;
        };
        let Some(tag) = fields.variant_tag().filter(|tag| tag & super::CLASS_TAG != 0) else {
            // A component and what the engine made: what is there fits, so another one of its kind does.
            let near = fields.slots().get(hint.slot()).filter(|(of, _)| of.as_str() == name).map(|(_, now)| now);
            let now = near.or_else(|| fields.get(name));
            return fields.closed().is_none() || now.is_some_and(|now| super::typed::is_same_kind(now, value));
        };
        let Some(class) = self.program.classes().get((tag & !super::CLASS_TAG) as usize) else {
            return false;
        };
        let near = class.fields.get(hint.slot()).filter(|(of, _)| of == name);
        let Some((_, ty)) = near.or_else(|| class.fields.iter().find(|(of, _)| of == name)) else {
            return true;
        };
        match (ty, value) {
            (Type::Class(_), Value::Null) => true,
            (Type::Class(id), &Value::Object(of)) => {
                let of = self.heap.object(of).ok().and_then(|of| of.variant_tag());
                of == Some(super::CLASS_TAG | id)
                    || of.is_some_and(|of| {
                        of & super::CLASS_TAG != 0 && self.program.mir().is_a(of & !super::CLASS_TAG, *id)
                    })
            }
            // Its place can have anything in it, and the declaration says more.
            (Type::Dynamic, value) => match self.program.mir().declared_field(i64::from(class.id), name) {
                Some(field) => super::typed::plainly(value, field.ty) || field.or_null && matches!(value, Value::Null),
                None => true,
            },
            (&ty, value) => super::typed::plainly(value, ty),
        }
    }
    /// Whether `id` runs as compiled code when compiled code calls it.
    #[doc(hidden)]
    pub fn runs_native(&self, id: FnId) -> bool {
        self.native.ready(id)
    }
    /// Whether a collection is known to hold only what `ty` says. That it is
    /// becomes known when the interpreter's rules check it.
    #[doc(hidden)]
    pub fn is_signed(&self, v: &Value, ty: Type) -> bool {
        self.has_contract(v, ty)
    }
    /// Whether a function takes `v` as its parameter `i`, and why not. Gives what it
    /// takes in the place of `v`, if that is something else.
    #[doc(hidden)]
    #[inline]
    pub fn admit(&self, id: FnId, i: usize, v: &Value) -> std::result::Result<Option<Value>, Reason> {
        match (self.program.mir().functions[id].params.get(i), v) {
            (None | Some(Type::Dynamic), _) | (Some(Type::Str), Value::Text(_)) => Ok(None),
            (Some(&ty), v) => match super::typed::widened(v, ty) {
                Some(wider) => Ok(Some(wider)),
                None => self.guard(v, ty).map(|()| None),
            },
        }
    }
    /// The text of a literal.
    #[doc(hidden)]
    #[inline]
    pub fn literal(&mut self, text: &str) -> std::result::Result<Value, Reason> {
        Ok(Value::Text(self.heap.literal(text)?))
    }
    /// The script function behind a closure.
    #[doc(hidden)]
    #[inline]
    pub fn target(&self, h: Handle<Closure>) -> Option<FnId> {
        let function = self.heap.closure(h).ok()?.function;
        self.program.dispatch(function)
    }
}

#[cfg(feature = "bindings")]
impl Vm {
    /// What naming a host function does, for one that is called right away.
    #[doc(hidden)]
    #[inline]
    pub fn name_host(&mut self, host: u32) -> std::result::Result<(), Reason> {
        if self
            .hosts
            .named(&self.bindings, &self.heap, &self.program, host)
        {
            return Ok(());
        }
        let program = self.program.clone();
        let name = program
            .mir()
            .host_functions
            .get(host as usize)
            .ok_or(Reason::Invalid)?;
        self.effect(name).map(|_| ())
    }
    /// [`Self::call_host_with`] for a host function that can only look at the
    /// heap, with arguments that refer to nothing in it. Nothing if it is any
    /// other, or if somebody has to see the call. Then nothing happened.
    #[doc(hidden)]
    #[inline]
    pub fn ask_host(&self, host: u32, args: &[Value]) -> Option<std::result::Result<Value, Reason>> {
        if self.counters.is_some() {
            return None;
        }
        let export = self.hosts.known(host)?;
        let answer = self.bindings.ask(&self.heap, export, args)?;
        Some(answer.map_err(|(name, route, error)| Reason::Host { name, route, error }))
    }
    /// Call a host function by its number in the program. The flag says whether
    /// it may have changed the heap.
    #[doc(hidden)]
    #[inline]
    pub fn call_host_with(
        &mut self,
        host: u32,
        args: &[Value],
    ) -> std::result::Result<(Value, bool), Reason> {
        let (name, route, export) = self.host_export(host)?;
        for arg in args {
            self.guard(arg, Type::Dynamic)?;
        }
        let result = self
            .bindings
            .dispatch_by_id(&mut self.heap, route, export, args, self.steps);
        #[cfg(feature = "debugger")]
        self.show_output();
        result
            .map(|v| (v, self.bindings.changes_heap(export)))
            .map_err(|error| Reason::Host { name, route, error })
    }
}
#[cfg(not(feature = "bindings"))]
impl Vm {
    #[doc(hidden)]
    pub fn name_host(&mut self, _: u32) -> std::result::Result<(), Reason> {
        Err(Reason::Invalid)
    }
    #[doc(hidden)]
    pub fn call_host_with(
        &mut self,
        _: u32,
        _: &[Value],
    ) -> std::result::Result<(Value, bool), Reason> {
        Err(Reason::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_same_when_all_their_bytes_are() {
        let long = "abcdefghijklmnopqrstuvwxyz";
        for n in 0..=long.len() {
            let name = &long[..n];
            // Another copy, so that not the address decides.
            let copy = name.to_owned();
            assert!(same(name, &copy));
            assert!(!same(name, &format!("{name}!")));
            for i in 0..n {
                let mut other = name.to_owned();
                other.replace_range(i..=i, "?");
                assert!(!same(name, &other), "{name} {other}");
            }
        }
    }

    #[test]
    fn a_hint_never_gives_the_field_of_another_name() {
        let mut heap = Heap::with_limit(1 << 16).unwrap();
        let hint = Hint::default();
        let (a, b) = (heap.alloc_object().unwrap(), heap.alloc_object().unwrap());
        for (object, names) in [(a, ["x", "y"]), (b, ["y", "x"])] {
            for name in names {
                let text = Value::Text(heap.intern(name).unwrap());
                heap.set_field(object, name, text).unwrap();
            }
        }
        for name in ["x", "y"] {
            let hint = Hint::default();
            for object in [a, b, a, a, b] {
                let found = heap.hinted_field(object, name, &hint).unwrap();
                assert!(matches!(found, Value::Text(t) if t.as_str() == name));
            }
        }
        let map = heap.alloc_map().unwrap();
        for name in ["x", "y"] {
            let text = Value::Text(heap.intern(name).unwrap());
            heap.map_insert(map, name, text).unwrap();
        }
        for name in ["x", "y", "y", "z", "x"] {
            let found = heap.entry_near(map, name, &hint).unwrap();
            assert!(match found {
                Value::Text(t) => t.as_str() == name,
                _ => name == "z",
            });
        }
        let hint = Hint::default();
        assert!(heap.hinted_field(a, "z", &Hint::default()).is_none());
        assert!(
            heap.hinted_set(a, "z", &Hint::default(), Value::Int(1))
                .is_err()
        );
        assert!(heap.hinted_set(a, "y", &hint, Value::Int(1)).is_ok());
        assert_eq!(heap.object(a).unwrap().get("y"), Some(&Value::Int(1)));
        // A method is more than its field.
        let method = heap
            .alloc_closure(ClosureData {
                function: 0,
                captures: vec![],
            })
            .unwrap();
        heap.set_field(a, "x", Value::Closure(method)).unwrap();
        let hint = Hint::default();
        assert!(heap.hinted_set(a, "x", &hint, Value::Int(1)).is_err());
        heap.release(&Value::Object(a)).unwrap();
        assert!(heap.hinted_field(a, "x", &hint).is_none());
    }

    #[test]
    fn a_hint_of_a_timeline_that_is_gone_says_nothing() {
        let mut heap = Heap::with_limit(1 << 16).unwrap();
        let object = heap.alloc_object().unwrap();
        heap.set_field(object, "x", Value::Int(1)).unwrap();
        let before = heap.snapshot();
        let hint = Hint::default();
        assert_eq!(heap.hinted_field(object, "x", &hint), Some(&Value::Int(1)));
        let slots = |heap: &Heap| heap.object(object).unwrap().slots().to_vec();
        assert_eq!(hint.known(heap.era, &slots(&heap)), Some(0));
        heap.restore(&before).unwrap();
        assert_eq!(hint.known(heap.era, &slots(&heap)), None);
        assert_eq!(heap.hinted_field(object, "x", &hint), Some(&Value::Int(1)));
        assert_eq!(hint.known(heap.era, &slots(&heap)), Some(0));
        // Half of what another heap wrote at the same time.
        hint.word.store(1 << SLOT | 8, Ordering::Relaxed);
        assert_eq!(hint.known(heap.era, &slots(&heap)), None);
        assert_eq!(heap.hinted_field(object, "x", &hint), Some(&Value::Int(1)));
    }

    #[test]
    fn a_host_sees_which_objects_were_written() {
        let mut heap = Heap::with_limit(1 << 16).unwrap();
        let object = heap.alloc_object().unwrap();
        let mut last = heap.written(object).unwrap();
        assert_eq!(heap.written(object), Some(last));
        let mut changed = |heap: &mut Heap| {
            let now = heap.written(object).unwrap();
            std::mem::replace(&mut last, now) != now && heap.written(object) == Some(now)
        };
        heap.set_field(object, "x", Value::Int(1)).unwrap();
        assert!(changed(&mut heap));
        assert!(heap.object(object).unwrap().get("x").is_some() && !changed(&mut heap));
        // The value it has.
        heap.set_field(object, "x", Value::Int(1)).unwrap();
        assert!(!changed(&mut heap));
        heap.set_slot(object, 0, Value::Int(2)).unwrap();
        assert!(changed(&mut heap));
        let before = heap.snapshot();
        heap.hinted_set(object, "x", &Hint::default(), Value::Int(3))
            .unwrap();
        assert!(changed(&mut heap));
        // Back, and on to another value than before.
        heap.restore(&before).unwrap();
        assert!(changed(&mut heap));
        heap.set_field(object, "x", Value::Int(4)).unwrap();
        assert!(changed(&mut heap));
        heap.remove_field(object, "x").unwrap();
        assert!(changed(&mut heap));
        // Compiled code writes to instances without a trace.
        heap.set_variant_tag(object, 1).unwrap();
        assert_eq!(heap.written(object), None);
    }

    #[test]
    fn a_host_is_told_which_watched_lists_changed() {
        let mut heap = Heap::with_limit(1 << 16).unwrap();
        let [a, b] = [(); 2].map(|()| heap.alloc_list().unwrap());
        for list in [a, b, a] {
            heap.push(list, Value::Int(1)).unwrap();
        }
        let told = |heap: &mut Heap| {
            let mut slots = Vec::new();
            heap.take_touched(|slot| slots.push(slot));
            slots
        };
        heap.push(a, Value::Int(3)).unwrap();
        assert!(!heap.is_list_watched(a) && told(&mut heap).is_empty());
        heap.watch_list(b).unwrap();
        for change in 0..7 {
            heap.watch_list(a).unwrap();
            assert!(heap.is_list_watched(a) && told(&mut heap).is_empty());
            match change {
                0 => heap.push(a, Value::Int(4)).unwrap(),
                1 => drop(heap.pop(a).unwrap()),
                2 => heap.list_set(a, 0, Value::Int(9)).unwrap(),
                3 => drop(heap.remove_at(a, 0).unwrap()),
                4 => heap.list_slice_mut(a).unwrap()[0] = Value::Int(7),
                5 => heap.insert(a, 0, Value::Int(8)).unwrap(),
                _ => heap.clear(&Value::List(a)).unwrap(),
            }
            assert!(!heap.is_list_watched(a), "{change}");
            assert_eq!(told(&mut heap), [a.to_bits().0 as u32], "{change}");
        }
        // Nobody can say what a restored heap has in common with the one before.
        let before = heap.snapshot();
        heap.restore(&before).unwrap();
        assert!(!heap.is_list_watched(b));
    }

    #[test]
    fn a_host_is_told_which_watched_objects_changed() {
        let mut heap = Heap::with_limit(1 << 16).unwrap();
        let [a, b, c] = [(); 3].map(|()| heap.alloc_object().unwrap());
        let slot = |h: crate::Handle<crate::Object>| h.to_bits().0 as u32;
        for object in [a, b, c] {
            heap.set_field(object, "x", Value::F32(0.0)).unwrap();
        }
        let told = |heap: &mut Heap| {
            let mut slots = Vec::new();
            heap.take_touched(|slot| slots.push(slot));
            slots
        };
        assert_eq!(told(&mut heap), []);
        for object in [a, b] {
            assert_eq!(heap.watch(object), heap.written(object));
        }
        // The same bits, and then others.
        heap.set_field(a, "x", Value::F32(0.0)).unwrap();
        heap.hinted_set(c, "x", &Hint::default(), Value::F32(1.0))
            .unwrap();
        assert_eq!(told(&mut heap), []);
        heap.hinted_set(a, "x", &Hint::default(), Value::F32(-0.0))
            .unwrap();
        heap.set_slot(a, 0, Value::F32(2.0)).unwrap();
        assert_eq!(told(&mut heap), [slot(a)]);
        assert_eq!(told(&mut heap), []);
        // Seen by the host before it asked.
        heap.set_field(b, "x", Value::Int(1)).unwrap();
        heap.watch(b).unwrap();
        assert_eq!(told(&mut heap), []);
        let before = heap.snapshot();
        for (change, object) in [(0, a), (1, b), (2, b), (3, a)] {
            heap.watch(object).unwrap();
            match change {
                0 => drop(heap.remove_field(object, "x").unwrap()),
                1 => heap.set_field(object, "new", Value::Null).unwrap(),
                2 => assert_eq!(
                    heap.set_slot_named(object, 0, "x", Value::Int(7)),
                    Ok(None)
                ),
                _ => heap.set_variant_tag(object, 1).unwrap(),
            }
            assert_eq!(told(&mut heap), [slot(object)], "{change}");
        }
        assert_eq!(
            heap.set_slot_named(b, 0, "y", Value::Int(8)),
            Ok(Some(Value::Int(8)))
        );
        // What was watched when the snapshot was made is watched again.
        let timeline = heap.timeline();
        heap.restore(&before).unwrap();
        assert_ne!(heap.timeline(), timeline);
        heap.set_field(b, "x", Value::Int(2)).unwrap();
        assert_eq!(told(&mut heap), [slot(b)]);
    }

    #[test]
    fn a_literal_is_the_name_the_heap_has() {
        let mut heap = Heap::with_limit(1 << 16).unwrap();
        let before = heap.snapshot();
        let first = heap.literal("jump").unwrap();
        assert!(first.shares_storage(&heap.literal("jump").unwrap()));
        assert!(first.shares_storage(&heap.intern("jump").unwrap()));
        // Another timeline has no such name yet, and charges for it again.
        heap.restore(&before).unwrap();
        let used = heap.used_bytes();
        heap.literal("jump").unwrap();
        assert!(heap.used_bytes() > used);
    }
}
