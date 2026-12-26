//! Fields found by their name, without a call.
//!
//! `me.body.velocity` goes from object to object by names. For an object whose
//! slots are in the table of [`Known`] ones compiled code goes that way itself:
//! the [`Hint`] of the place says in which slot the name was last, and the name
//! there has to be that very name. Whatever is not as expected, from an object
//! that is not in the table to a value of another type, starts the whole
//! [`Route`] again in its helper. That is right because reading changes nothing.
//! The helper also enters into the table and the hints what it finds.
//!
//! A write goes the same way if it puts a plain value over one of the same type.
//! That neither changes what the object takes in memory nor what the collector
//! has to know. A host still hears of it, as from [`hidl_runtime::Heap::written`].
use super::*;
use crate::getters::{Getter, getter};
use crate::rt::{MAX_SLOT, SLOT_NAME, ABSENT_TAG, map_byte, map_tag, name_offset, null_tag};
use hidl_compiler::gameplay::schema::may_be_read_only;
use hidl_runtime::{OWN_TAG, ROOM_COUNT, vm::routes::{Hint, SLOT as HINT_SLOT}};
use std::mem::{offset_of, size_of};

/// The field of a behaviour's instance with all that the host gave to it.
const WORLD: &str = "$hidl.world";
/// The handle of something in it, once a route found it.
pub(super) struct Given {
    block: Block,
    /// The register with the key of the instance.
    instance: V,
    name: &'static str,
    handle: (Variable, Variable),
}

/// What becomes of the value at the end of the way.
enum End {
    Take(Ty),
    IsNull,
    Put(Ty, Val),
    /// Call the method of this name that the class of the object has, for what
    /// it gives.
    Call(Vec<Candidate>, Option<Ty>),
}
/// A method compiled code calls directly on an instance of exactly this class,
/// or does what it does without a call.
pub(super) struct Candidate {
    pub class: u32,
    pub target: FnId,
    getter: Option<Getter>,
}
/// More are looked up each time.
const CANDIDATES: usize = 6;
/// Where the way is: at an object, or at the slots of an instance of a class.
#[derive(Clone, Copy)]
enum At {
    Object(V, V),
    Instance(u32, V, (V, V)),
}

impl<M: CraneliftModule> Lower<'_, '_, M> {
    /// Go a route in compiled code. Gives the block that goes on behind it with
    /// its result, and leaves the current block where the helper has to do it.
    /// Nothing is emitted for a route that always needs the helper.
    pub(super) fn go_by_name(&mut self, block: Block, path: &Path, result: Inst, hints: u32) -> Option<ClifBlock> {
        let f = self.f;
        let start = path.start?;
        let &Kind::Val(Ty::Class(class), false) = self.kind(start) else {
            return None;
        };
        let given = self.kind(f.insts[result].result).clone();
        let place = |ty: Ty| inline_layout(ty).is_some();
        let end = match (path.act, path.check, given) {
            (Some(put), None, _) if f.insts[put].op == Op::Put => {
                let args = &f.insts[put].args;
                let (Kind::Text(name), &Kind::Val(ty, false)) = (self.kind(args[1]), self.kind(args[2])) else {
                    return None;
                };
                if !place(ty) || may_be_read_only(name) {
                    return None;
                }
                let value = args[2];
                End::Put(ty, self.val(value))
            }
            (Some(call), check, given) if matches!(f.insts[call].op, Op::Call | Op::CallDyn) => {
                let Op::Member(method) = &f.insts[*path.reads.last()?].op else {
                    return None;
                };
                let ty = match given {
                    _ if path.idle && check.is_none() => None,
                    Kind::Val(ty, false) if ty.plain() => Some(ty),
                    _ => return None,
                };
                if check.is_some_and(|i| f.insts[i].op == Op::IsNull) {
                    return None;
                }
                let args = &f.insts[call].args[1..];
                let classes = 0..self.mir.classes.len() as u32;
                let found: Vec<_> = classes
                    .filter_map(|class| self.candidate(class, method, args, ty.map(|ty| (ty, false)), true))
                    .collect();
                if found.is_empty() || found.len() > CANDIDATES {
                    return None;
                }
                End::Call(found, ty)
            }
            (None, None, Kind::Val(ty, false)) if place(ty) && !path.reads.is_empty() => End::Take(ty),
            (None, Some(check), Kind::Val(ty, false)) if !path.reads.is_empty() => {
                match f.insts[check].op {
                    Op::GuardType(want) if self.plan.layouts.ty(want) == Some(ty) && place(ty) => End::Take(ty),
                    Op::CastNum if place(ty) => End::Take(ty),
                    Op::IsNull => End::IsNull,
                    _ => return None,
                }
            }
            _ => return None,
        };

        let (miss, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(miss);
        let (key, branch, slots) = self.class_regs(start);
        let mut at = At::Instance(class, slots, (key, branch));
        let count = path.reads.len();
        let given = self.given_name(path);
        let known = given.and_then(|name| self.find_given(block, key, name));
        let mut note = None;
        if let Some(handle) = known {
            // Only an instance that is still there has its world.
            let Op::Member(world) = &f.insts[path.reads[0]].op else { unreachable!("planned as such") };
            let (base, offset) = self.named_slot(at, world, hints, miss);
            let tag = self.tag_at(base, offset);
            let other = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, i64::from(object_tag()));
            self.or_miss(other, miss);
            at = At::Object(handle.0, handle.1);
        } else if let Some(name) = given {
            note = Some(self.note_given(block, key, name));
        }
        let first = if known.is_some() { 2 } else { 0 };
        for (n, &read) in path.reads.iter().enumerate().skip(first) {
            if n + 1 == count && matches!(end, End::Call(..)) {
                break;
            }
            let hint = hints + n as u32;
            let (base, offset) = match &f.insts[read].op {
                Op::Member(name) => self.named_slot(at, name, hint, miss),
                &Op::LoadSlot { class_id, slot } => self.instance_slot(at, class_id, slot, miss),
                op => unreachable!("planned as a read: {op:?}"),
            };
            if n + 1 == count && path.act.is_none() {
                self.take(&end, base, offset, miss, join);
                break;
            }
            let (key, branch) = self.handle_at(base, offset, object_tag(), miss);
            at = At::Object(key, branch);
            if n == 1
                && let Some((key_var, branch_var)) = note
            {
                self.b.def_var(key_var, key);
                self.b.def_var(branch_var, branch);
            }
        }
        // Its handle, even if the slots are known: both of these need more of the entry.
        let (At::Object(key, branch) | At::Instance(_, _, (key, branch))) = at;
        match (&end, path.act) {
            (End::Put(ty, val), _) => {
                self.put_by_name((*ty, val), (key, branch), hints + count as u32, miss, join);
            }
            (End::Call(found, ty), Some(call)) => {
                let behind = usize::from(path.check.is_some());
                let wanted = ty.is_some();
                self.exits_at(behind, |low| {
                    let hint = hints + count as u32;
                    low.call_by_class(call, found, (key, branch), Some(hint), wanted, miss, join);
                });
            }
            _ => {}
        }
        // What the helper gives comes there as well.
        let mut regs = Vec::new();
        match &end {
            End::Take(ty) | End::Call(_, Some(ty)) => abi(*ty, false, self.plan, &mut regs),
            End::IsNull => regs.push(types::I8),
            End::Put(..) | End::Call(_, None) => {}
        }
        for reg in regs {
            self.b.append_block_param(join, reg);
        }
        self.b.switch_to_block(miss);
        Some(join)
    }

    /// The name of what the host gave to a behaviour, if a route goes on from
    /// there: `me` of `me.position`.
    fn given_name(&self, path: &Path) -> Option<&'static str> {
        let f = self.f;
        let [world, given, rest @ ..] = &path.reads[..] else {
            return None;
        };
        let (Op::Member(world), Op::Member(name)) = (&f.insts[*world].op, &f.insts[*given].op) else {
            return None;
        };
        // Without anything behind it the value itself is wanted.
        if world != WORLD || rest.is_empty() && path.act.is_none() {
            return None;
        }
        hidl_compiler::gameplay::WORLD_BINDINGS.iter().find(|known| *known == name).copied()
    }
    /// The handle of what the host gave to an instance, where a route found it
    /// that ran before in any case. An instance keeps its world, and nothing
    /// replaces what is in it, so it is still that one. One found before a loop
    /// is not taken into it: if it wasn't in the table of known slots then, all
    /// rounds would miss it.
    fn find_given(&mut self, block: Block, instance: V, name: &str) -> Option<(V, V)> {
        let instance = self.b.func.dfg.resolve_aliases(instance);
        let found = self.given.iter().rev().find(|given| {
            given.name == name
                && given.instance == instance
                && self.always_after(given.block, block)
                && !self.loops.iter().any(|round| round.contains(&block) && !round.contains(&given.block))
        });
        let (key, branch) = found?.handle;
        Some((self.b.use_var(key), self.b.use_var(branch)))
    }
    /// Remember what the host gave to an instance once it is found. Until then
    /// it is a handle that nothing has.
    fn note_given(&mut self, block: Block, instance: V, name: &'static str) -> (Variable, Variable) {
        let nothing = self.iconst(-1);
        let key = self.b.declare_var(types::I64);
        self.b.def_var(key, nothing);
        let nothing = self.b.ins().iconst(types::I32, -1);
        let branch = self.b.declare_var(types::I32);
        self.b.def_var(branch, nothing);
        let instance = self.b.func.dfg.resolve_aliases(instance);
        self.given.push(Given { block, instance, name, handle: (key, branch) });
        (key, branch)
    }

    /// What compiled code calls directly for a method that `class` declares and
    /// others override. Nothing if there are too many, or none that it can call.
    pub(super) fn overriding(&self, class: u32, method: &str, inst: &InstData) -> Vec<Candidate> {
        let ty = match *self.kind(inst.result) {
            Kind::Val(Ty::Any, _) => return Vec::new(),
            Kind::Val(ty, nullable) => Some((ty, nullable)),
            _ => None,
        };
        let classes = 0..self.mir.classes.len() as u32;
        let mut found: Vec<_> = classes
            .filter(|&own| self.mir.is_a(own, class))
            .filter_map(|own| self.candidate(own, method, &inst.args[1..], ty, false))
            .collect();
        if found.len() > CANDIDATES {
            found.clear();
        }
        found
    }

    /// The method of a class, if compiled code calls it directly with these
    /// arguments and gets a `ty` or does not look. An entry of a map is only
    /// read in its place where there is a hint for its name.
    fn candidate(
        &self,
        class: u32,
        method: &str,
        args: &[Value],
        ty: Option<(Ty, bool)>,
        hinted: bool,
    ) -> Option<Candidate> {
        let methods = &self.mir.classes[class as usize].methods;
        let &(_, target) = methods.iter().find(|(name, _)| name == method)?;
        let target = self.mir.called_with(target, args.len());
        let callee = self.plan.functions.get(&target)?;
        // Anything else but the instance would have to be looked up on it.
        let own = self.plan.receivers.contains(&target);
        let gives = ty.is_none() || callee.result == ty;
        let count = self.mir.functions[target].params.len() == args.len();
        let takes = args.iter().zip(&self.mir.functions[target].params).zip(&callee.params);
        // Nothing here may refuse an argument, that is up to the helper.
        let takes = takes.into_iter().all(|((&arg, &want), &ty)| match (self.kind(arg), ty) {
            (Kind::Val(own, false), ty) if ty != Ty::Any => *own == ty,
            (Kind::Text(_), Ty::Any) => matches!(want, MirType::Str | MirType::Dynamic),
            (Kind::Val(..) | Kind::Null, Ty::Any) => want == MirType::Dynamic,
            _ => false,
        });
        let getter = getter(&self.plan.layouts, &self.mir.functions[target])
            .filter(|getter| getter.class == class && Some((getter.ty, false)) == ty)
            // Another name each time is for the helper.
            .filter(|getter| getter.map.is_none() || hinted && matches!(self.kind(args[0]), Kind::Text(_)));
        let any = callee.params.contains(&Ty::Any) && getter.is_none();
        // A host with other math has a function interpreted by what is in its own code.
        let math = !callee.math || self.me.math;
        (own && gives && count && takes && math && callee.making.is_none() && (!any || self.me.wild))
            .then_some(Candidate { class, target, getter })
    }
    /// Call the method that an object has by its class. What the class declares
    /// is what the object has, or it would no longer have the tag.
    pub(super) fn call_by_class(
        &mut self,
        call: Inst,
        found: &[Candidate],
        (key, branch): (V, V),
        hint: Option<u32>,
        wanted: bool,
        miss: ClifBlock,
        join: ClifBlock,
    ) {
        if let Some(deep) = self.too_deep {
            self.or_miss(deep, miss);
        }
        let (entry, other) = self.entry_of((key, branch));
        self.or_miss(other, miss);
        let flags = self.flags(Region::Known);
        let slots = offset_of!(Known, slots) as i32;
        let slots = self.b.ins().load(PTR, flags, entry, slots);
        let room = self.b.ins().load(types::I64, flags, entry, offset_of!(Known, room) as i32);
        let mask = self.iconst((1 << ROOM_COUNT) - 1);
        let written = self.b.ins().band(room, mask);
        let sealed = self.b.ins().icmp_imm_s(IntCC::Equal, written, 0);
        self.or_miss(sealed, miss);
        let tag = self.b.ins().load(types::I32, flags, written, OWN_TAG);
        let count = self.b.ins().ushr_imm_u(room, i64::from(ROOM_COUNT));
        let live = self.live.get(&call).cloned().unwrap_or_default();
        let inst = &self.f.insts[call];
        for &Candidate { class, target, ref getter } in found {
            let next = self.b.create_block();
            let fits = self.b.create_block();
            let own = self.b.ins().icmp_imm_u(IntCC::Equal, tag, i64::from(CLASS_TAG | class));
            self.b.ins().brif(own, fits, &[], next, &[]);
            self.b.switch_to_block(fits);
            let fields = self.mir.classes[class as usize].fields.len() as i64;
            let short = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, count, fields);
            self.or_miss(short, miss);
            if let Some(watched) = self.watched(target) {
                self.or_miss(watched, miss);
            }
            if let Some(getter) = getter {
                self.glance(getter, target, slots, hint, miss, join);
                self.b.switch_to_block(next);
                continue;
            }
            self.affords(target, miss);
            let callee = &self.plan.functions[&target];
            let moves = callee.enters_vm && !live.is_empty();
            let before = moves.then(|| self.context(types::I64, field::EPOCH));
            let args: Vec<_> = inst.args[1..].iter().copied().zip(callee.params.clone()).collect();
            let extra: &[V] = if callee.captured.is_empty() { &[] } else { &[key, branch, slots] };
            // The count goes on from here on each of the ways.
            let val = self.direct(target, &args, extra, inst.span);
            if let Some(before) = before {
                self.refresh(before, &live);
            }
            match wanted {
                true => self.join(&val, join),
                false => {
                    self.b.ins().jump(join, &[]);
                }
            }
            self.b.switch_to_block(next);
        }
        self.b.ins().jump(miss, &[]);
    }

    /// Read what a small function would give, and count as if it had run.
    fn glance(&mut self, getter: &Getter, target: FnId, slots: V, hint: Option<u32>, miss: ClifBlock, join: ClifBlock) {
        let after = self.steps(1).filter(|_| self.plan.steps);
        if let Some(steps) = after {
            // With what is checked behind it, as in the helper.
            let over = self.exhausted(steps, getter.steps[0] as i64 + 1);
            self.or_miss(over, miss);
        }
        let (mut base, mut offset) = (slots, (usize::from(getter.slot) * SLOT + SLOT_VALUE) as i32);
        if getter.map.is_some() {
            let map = self.handle_at(base, offset, map_byte(), miss);
            let (entry, other) = self.entry_of(map);
            let flags = self.flags(Region::Known);
            let tag = offset_of!(Known, kind) as i32 + 4;
            let tag = self.b.ins().load(types::I32, flags, entry, tag);
            let want = map_tag(getter.ty).expect("a plain type");
            let want = self.b.ins().iconst(types::I32, i64::from(want));
            let foreign = self.b.ins().bxor(tag, want);
            let foreign = self.b.ins().uextend(types::I64, foreign);
            let other = self.b.ins().bor(other, foreign);
            let hint = hint.expect("one for the name of the entry");
            (base, offset) = (self.slot_in(entry, other, hint, miss), SLOT_VALUE as i32);
        }
        let done = self.b.create_block();
        self.take(&End::Take(getter.ty), base, offset, miss, done);
        let mut regs = Vec::new();
        abi(getter.ty, false, self.plan, &mut regs);
        let out: Vec<_> = regs.into_iter().map(|ty| self.b.append_block_param(done, ty)).collect();
        self.b.switch_to_block(done);
        match after {
            Some(steps) => {
                let steps = self.b.ins().iadd_imm_s(steps, getter.steps[0] as i64);
                self.set_steps(steps);
            }
            None => self.guess_steps(),
        }
        for &block in &getter.blocks[0] {
            self.count_entry(target, block);
        }
        let out: Vec<_> = out.into_iter().map(BlockArg::Value).collect();
        self.b.ins().jump(join, &out);
    }

    /// Memory that scripts and compiled code also reach by a slot of a class.
    /// Neither knows of the other, so nothing is moved past such an access.
    fn by_name(&self) -> MemFlagsData {
        MemFlagsData::trusted().with_aligned(false).with_volatile(true)
    }
    /// Go on in a new block unless `cond` holds.
    pub(super) fn or_miss(&mut self, cond: V, miss: ClifBlock) {
        let next = self.b.create_block();
        self.b.ins().brif(cond, miss, &[], next, &[]);
        self.b.switch_to_block(next);
    }
    /// The tag of a value. Only helpers change one in place.
    fn tag_at(&mut self, base: V, offset: i32) -> V {
        let flags = self.flags(Region::SlotTag);
        self.b.ins().load(types::I8, flags, base, offset)
    }
    fn handle_at(&mut self, base: V, offset: i32, of: u8, miss: ClifBlock) -> (V, V) {
        let tag = self.tag_at(base, offset);
        let other = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, i64::from(of));
        self.or_miss(other, miss);
        let flags = self.by_name();
        let at = offset + HANDLE as i32;
        let key = self.b.ins().load(types::I64, flags, base, at);
        let branch = self.b.ins().load(types::I32, flags, base, at + 8);
        (key, branch)
    }

    /// The entry of an object, and what in it is not about this object.
    fn entry_of(&mut self, (key, branch): (V, V)) -> (V, V) {
        let flags = self.flags(Region::Known);
        let table = self.b.ins().load(PTR, flags, self.cx, field::KNOWN);
        let mask = self.b.ins().load(types::I64, flags, self.cx, field::KNOWN_MASK);
        let size = i64::from(size_of::<Known>().trailing_zeros());
        let entry = self.b.ins().ishl_imm_u(key, size);
        let entry = self.b.ins().band(entry, mask);
        let entry = self.b.ins().iadd(table, entry);
        let known = self.b.ins().load(types::I64, flags, entry, offset_of!(Known, key) as i32);
        let of = self.b.ins().load(types::I32, flags, entry, offset_of!(Known, kind) as i32);
        let other = self.b.ins().bxor(known, key);
        let foreign = self.b.ins().bxor(of, branch);
        let foreign = self.b.ins().uextend(types::I64, foreign);
        (entry, self.b.ins().bor(other, foreign))
    }
    /// Where the value of a declared field is, by the class of the instance.
    fn instance_slot(&mut self, at: At, class: u32, slot: u16, miss: ClifBlock) -> (V, i32) {
        let offset = (usize::from(slot) * SLOT + SLOT_VALUE) as i32;
        let handle = match at {
            At::Instance(of, slots, _) if of == class => return (slots, offset),
            At::Instance(_, _, handle) => handle,
            At::Object(key, branch) => (key, branch),
        };
        let (entry, other) = self.entry_of(handle);
        let flags = self.flags(Region::Known);
        let tag = offset_of!(Known, kind) as i32 + 4;
        let tag = self.b.ins().load(types::I32, flags, entry, tag);
        let want = self.b.ins().iconst(types::I32, i64::from(CLASS_TAG | class));
        let foreign = self.b.ins().bxor(tag, want);
        let foreign = self.b.ins().uextend(types::I64, foreign);
        let other = self.b.ins().bor(other, foreign);
        self.or_miss(other, miss);
        let slots = offset_of!(Known, slots) as i32;
        (self.b.ins().load(PTR, flags, entry, slots), offset)
    }
    /// Where the value of a field is that only has a name.
    fn named_slot(&mut self, at: At, name: &str, hint: u32, miss: ClifBlock) -> (V, i32) {
        let handle = match at {
            At::Object(key, branch) => (key, branch),
            At::Instance(class, slots, handle) => {
                let fields = &self.mir.classes[class as usize].fields;
                match fields.iter().position(|(field, _)| field == name) {
                    Some(slot) if slot <= usize::from(MAX_SLOT) => {
                        return (slots, (slot * SLOT + SLOT_VALUE) as i32);
                    }
                    _ => handle,
                }
            }
        };
        let (entry, other) = self.entry_of(handle);
        (self.slot_in(entry, other, hint, miss), SLOT_VALUE as i32)
    }
    /// The slot of an entry in which the name of a hint is.
    fn slot_in(&mut self, entry: V, other: V, hint: u32, miss: ClifBlock) -> V {
        let hints = self.constant(PTR, field::HINTS);
        let at = (hint as usize * size_of::<Hint>()) as i32;
        // Other machines write to hints as well, and only helpers do.
        let flags = self.flags(Region::Known);
        let word = at + offset_of!(Hint, word) as i32;
        let word = self.b.ins().load(types::I64, flags, hints, word);
        let proof = at + offset_of!(Hint, proof) as i32;
        let proof = self.b.ins().load(types::I64, flags, hints, proof);
        let era = self.b.ins().load(types::I64, flags, self.cx, field::ERA);
        let slots = offset_of!(Known, slots) as i32;
        let slots = self.b.ins().load(PTR, flags, entry, slots);
        let room = self.b.ins().load(types::I64, flags, entry, offset_of!(Known, room) as i32);

        let noted = self.b.ins().bxor(word, proof);
        let late = self.b.ins().bxor(noted, era);
        let other = self.b.ins().bor(other, late);
        self.or_miss(other, miss);
        let slot = self.b.ins().ushr_imm_u(word, i64::from(HINT_SLOT));
        let count = self.b.ins().ushr_imm_u(room, i64::from(ROOM_COUNT));
        let outside = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, slot, count);
        self.or_miss(outside, miss);
        let at = self.b.ins().imul_imm_u(slot, SLOT as i64);
        let at = self.b.ins().iadd(slots, at);
        // The names of slots stay as long as their entry does.
        let name = self.b.ins().load(types::I64, flags, at, SLOT_NAME as i32);
        let name = self.b.ins().iadd_imm_s(name, name_offset());
        let mask = self.iconst((1 << HINT_SLOT) - 1);
        let want = self.b.ins().band(word, mask);
        let foreign = self.b.ins().icmp(IntCC::NotEqual, name, want);
        self.or_miss(foreign, miss);
        at
    }

    /// Go on to `join` with the value at the end.
    fn take(&mut self, end: &End, base: V, offset: i32, miss: ClifBlock, join: ClifBlock) {
        let tag = self.tag_at(base, offset);
        let ty = match end {
            End::Take(ty) => *ty,
            End::IsNull => {
                // Any other tag is an answer, but this is no value at all.
                let absent = self.b.ins().icmp_imm_u(IntCC::Equal, tag, i64::from(ABSENT_TAG));
                self.or_miss(absent, miss);
                let null = self.b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(null_tag()));
                self.b.ins().jump(join, &[BlockArg::Value(null)]);
                return;
            }
            End::Put(..) | End::Call(..) => unreachable!("that is no read"),
        };
        let (want, payload) = inline_layout(ty).expect("planned as such");
        let other = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, i64::from(want));
        self.or_miss(other, miss);
        let mut regs = Vec::new();
        abi(ty, false, self.plan, &mut regs);
        let flags = self.by_name();
        let mut out = Vec::new();
        for (reg, at) in regs.into_iter().zip((0..).step_by(4)) {
            let v = self.b.ins().load(reg, flags, base, offset + payload + at);
            out.push(BlockArg::Value(v));
        }
        self.b.ins().jump(join, &out);
    }

    /// Put a plain value over one of the same type, and say so.
    fn put_by_name(
        &mut self,
        (ty, val): (Ty, &Val),
        handle: (V, V),
        hint: u32,
        miss: ClifBlock,
        join: ClifBlock,
    ) {
        let (entry, other) = self.entry_of(handle);
        let at = self.slot_in(entry, other, hint, miss);
        let flags = self.flags(Region::Known);
        let room = self.b.ins().load(types::I64, flags, entry, offset_of!(Known, room) as i32);
        let mask = self.iconst((1 << ROOM_COUNT) - 1);
        let written = self.b.ins().band(room, mask);
        let tag = self.tag_at(at, SLOT_VALUE as i32);
        let (want, payload) = inline_layout(ty).expect("planned as such");
        let other = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, i64::from(want));
        let sealed = self.b.ins().icmp_imm_s(IntCC::Equal, written, 0);
        let other = self.b.ins().bor(other, sealed);
        self.or_miss(other, miss);

        // The same bits again are no change.
        let mut regs = Vec::new();
        self.flat(val, &mut regs);
        let flags = self.by_name();
        let first = SLOT_VALUE as i32 + payload;
        let mut changed = None;
        for (&v, at_lane) in regs.iter().zip((0..).step_by(4)) {
            let ty = self.b.func.dfg.value_type(v);
            let bits = ty.as_int();
            let old = self.b.ins().load(bits, flags, at, first + at_lane);
            let new = match ty.is_float() {
                true => self.b.ins().bitcast(bits, MemFlagsData::new(), v),
                false => v,
            };
            let lane = self.b.ins().bxor(old, new);
            changed = Some(match changed {
                Some(before) => self.b.ins().bor(before, lane),
                None => lane,
            });
        }
        let changed = changed.expect("a value has registers");
        let [write, told, watched, store] = std::array::from_fn(|_| self.b.create_block());
        self.b.set_cold_block(watched);
        self.b.ins().brif(changed, write, &[], join, &[]);

        self.b.switch_to_block(write);
        let before = self.b.ins().load(types::I64, flags, written, 0);
        let is_watched = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, before, 0);
        self.b.ins().brif(is_watched, watched, &[], told, &[]);
        self.b.switch_to_block(watched);
        self.helper("hidl_rt_touch", &[PTR, types::I64], types::I64, &[self.cx, handle.0]);
        self.b.ins().jump(store, &[]);
        self.b.switch_to_block(told);
        self.b.ins().jump(store, &[]);

        self.b.switch_to_block(store);
        let writes = self.constant(PTR, field::WRITES);
        let count = self.b.ins().load(types::I64, flags, writes, 0);
        let count = self.b.ins().iadd_imm_s(count, 1);
        self.b.ins().store(flags, count, writes, 0);
        self.b.ins().store(flags, count, written, 0);
        for (v, at_lane) in regs.into_iter().zip((0..).step_by(4)) {
            self.b.ins().store(flags, v, at, first + at_lane);
        }
        self.b.ins().jump(join, &[]);
    }
}
