//! Handing a frame to the interpreter, in every profile but Release.
//!
//! Bytecode has one instruction for each MIR instruction and terminator. So
//! compiled code that cannot go on writes the values the interpreter still
//! needs, names the instruction and returns: a fault, an exhausted budget or a
//! cancelled script. The interpreter runs that instruction again and finds out
//! by itself what is the matter.
//!
//! It may also start a little earlier, as long as nothing in between has an
//! effect. All the reads and all the arithmetic between two effects share one
//! exit, which is what keeps the code small.
use super::*;
use crate::plan::{Exit, Kept};

/// A set of values as bits.
#[derive(Clone, Default, PartialEq)]
struct Set(Vec<u64>);
impl Set {
    fn new(values: usize) -> Self {
        Self(vec![0; values.div_ceil(64)])
    }
    fn insert(&mut self, v: Value) {
        self.0[v.0 as usize / 64] |= 1 << (v.0 % 64);
    }
    fn remove(&mut self, v: Value) {
        self.0[v.0 as usize / 64] &= !(1 << (v.0 % 64));
    }
    fn iter(&self) -> impl Iterator<Item = Value> {
        self.0.iter().enumerate().flat_map(|(i, &word)| {
            let mut word = word;
            std::iter::from_fn(move || {
                let bit = (word != 0).then(|| word.trailing_zeros())?;
                word &= word - 1;
                Some(Value(i as u32 * 64 + bit))
            })
        })
    }
}

/// Take a set over an instruction or a terminator, from behind it to before it.
fn before_end(f: &Function, block: Block, set: &mut Set) {
    let term = &f.blocks[block].end.as_ref().expect("planned").term;
    if let Term::Return(Some(v)) | Term::Branch(v, _) = term {
        set.insert(*v);
    }
    for e in term.edges() {
        e.args.iter().for_each(|&a| set.insert(a));
    }
}
fn before(inst: &InstData, set: &mut Set) {
    set.remove(inst.result);
    inst.args.iter().for_each(|&a| set.insert(a));
}

/// The values each block leaves to the ones behind it.
fn live_out(f: &Function, order: &[Block]) -> BTreeMap<Block, Set> {
    let empty = Set::new(f.values.len());
    let mut out: BTreeMap<Block, Set> = order.iter().map(|&b| (b, empty.clone())).collect();
    let mut into = out.clone();
    loop {
        let mut changed = false;
        for &b in order.iter().rev() {
            let data = &f.blocks[b];
            let mut set = empty.clone();
            for e in data.end.as_ref().expect("planned").term.edges() {
                for (word, more) in set.0.iter_mut().zip(&into[&e.target].0) {
                    *word |= more;
                }
            }
            if out[&b] != set {
                out.insert(b, set.clone());
            }
            before_end(f, b, &mut set);
            data.insts
                .iter()
                .rev()
                .for_each(|&i| before(&f.insts[i], &mut set));
            data.params.iter().for_each(|&p| set.remove(p));
            if into[&b] != set {
                into.insert(b, set);
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

/// An exit whose code is written at the end of the function.
struct Pending {
    to: ClifBlock,
    block: Block,
    /// The instruction to go on with, by its place in the block.
    at: usize,
    count: Count,
}
/// How many instructions ran: `steps` before instruction `since` of the block.
#[derive(Clone, Copy)]
struct Count {
    steps: V,
    since: usize,
}

pub(super) struct Exits {
    /// Bytecode position of the first instruction of each block.
    offsets: Vec<u32>,
    /// At least as many steps as can run before the next look at the count.
    length: i64,
    /// Instructions run, at the ends of the blocks and behind calls.
    steps: Variable,
    count: Count,
    block: Block,
    /// The instruction being lowered.
    at: usize,
    /// The earliest one the interpreter could go on with from here.
    from: usize,
    /// The exit to there, once something needed it.
    to: Option<ClifBlock>,
    pending: Vec<Pending>,
}

/// Whether running a finished instruction again changes nothing.
pub(super) fn repeats(op: &Op) -> bool {
    !matches!(
        op,
        Op::StoreSlot { .. }
            | Op::BufStore { .. }
            | Op::Store(_)
            | Op::ListSet { .. }
            | Op::ListPush
            | Op::ListPop
            // They could fill the heap.
            | Op::BufferNew(_)
            | Op::ListNew
            | Op::ListCopy
            | Op::Record(_)
            | Op::PartialRecord(..)
    )
}

impl<M: CraneliftModule> Lower<'_, '_, M> {
    pub(super) fn open_exits(&mut self, steps: V) {
        let mut offsets = Vec::with_capacity(self.f.blocks.len());
        let mut pc = 0;
        for data in self.f.blocks.values() {
            offsets.push(pc);
            pc += data.insts.len() as u32 + 1;
        }
        self.exits = Some(Exits {
            offsets,
            length: i64::from(self.plan.steps(self.mir, self.me, self.f)),
            steps: self.var(types::I64, steps),
            count: Count { steps, since: 0 },
            block: Block(0),
            at: 0,
            from: 0,
            to: None,
            pending: Vec::new(),
        });
    }

    /// The instructions that allocate something in the interpreter, which
    /// compiled code does by itself.
    pub(super) fn makes(&self) -> impl Iterator<Item = u32> {
        let mut pc = 0;
        let mut makes = Vec::new();
        for data in self.f.blocks.values() {
            for (&i, at) in data.insts.iter().zip(pc..) {
                let op = &self.f.insts[i].op;
                let one = matches!(
                    op,
                    Op::MakeVariantTag { .. }
                        | Op::ListNew
                        | Op::ListCopy
                        | Op::BufferNew(_)
                        | Op::Record(_)
                        | Op::PartialRecord(..)
                        | Op::Object
                        | Op::NewCell(_)
                        | Op::Closure(_)
                );
                if one && !self.me.dynamic.contains(&i) && !self.on_route(i) {
                    makes.push(at);
                }
            }
            pc += data.insts.len() as u32 + 1;
        }
        makes.into_iter()
    }

    pub(super) fn exits_at_block(&mut self, block: Block) {
        // First of all, so an exit from here knows that it was counted.
        self.count_block(block, |low| low.iconst(1));
        let Some(exits) = &mut self.exits else {
            return;
        };
        let steps = self.b.use_var(exits.steps);
        exits.count = Count { steps, since: 0 };
        exits.block = block;
        (exits.at, exits.from, exits.to) = (0, 0, None);
        if block == Block(0) && !self.plan.bounds.contains_key(&self.id) {
            self.check_steps();
        }
    }

    /// Whether an instruction may run script code compiled code has not seen, or
    /// other code of its own.
    fn runs_script(&self, i: Inst) -> bool {
        let inst = &self.f.insts[i];
        match inst.op {
            Op::CallStatic { .. } => true,
            Op::Call | Op::CallDyn => !matches!(self.kind(inst.args[0]), Kind::Core(_)),
            _ => false,
        }
    }
    pub(super) fn exits_before(&mut self, at: usize, i: Inst) {
        // The interpreter needs the frame at the call it is in, and at an
        // instruction that failed after its effect.
        let dynamic = self.me.dynamic.contains(&i) && !self.on_route(i);
        let exact = match dynamic {
            true => !routes::reads(&self.f.insts[i].op),
            false => self.runs_script(i) && !self.on_route(i) || self.f.insts[i].op == Op::ListPop,
        };
        if let Some(exits) = &mut self.exits {
            exits.at = at;
            if exact && exits.from != at {
                (exits.from, exits.to) = (at, None);
            }
        }
    }
    pub(super) fn exits_after(&mut self, i: Inst) {
        if self.paths.within.contains(&i) {
            // Its route does it.
            self.exits.iter_mut().for_each(|exits| exits.at += 1);
            return;
        }
        let path = self.paths.paths.get(&i);
        // The instruction with an effect, and those behind it that ran as well.
        let (acts, behind) = match path {
            Some(path) => (path.act, usize::from(path.act != Some(i))),
            None => (Some(i), 0),
        };
        let calls = acts.is_some_and(|i| self.runs_script(i));
        let made = self.me.making.as_ref().is_some_and(|m| m.last == i);
        let again = !calls
            && !made
            && acts.is_none_or(|i| match self.me.dynamic.contains(&i) {
                true => routes::reads(&self.f.insts[i].op) || self.paths.named.contains(&i),
                false => repeats(&self.f.insts[i].op),
            });
        let bounded = self.plan.bounded(self.me, &self.f.insts[i]).is_some();
        let Some(exits) = &mut self.exits else {
            return;
        };
        exits.at += 1;
        if !again {
            (exits.from, exits.to) = (exits.at, None);
        }
        if calls {
            exits.count = Count {
                steps: self.b.use_var(exits.steps),
                since: exits.at - behind,
            };
            if !bounded {
                self.check_steps();
            }
        }
    }
    /// Whether a route takes care of an instruction.
    fn on_route(&self, i: Inst) -> bool {
        self.paths.within.contains(&i)
            || self.paths.paths.contains_key(&i)
            || self.paths.named.contains(&i)
    }

    /// Run a helper that goes a route whose last instruction is the current one,
    /// and which does something on the way. It returns a [`crate::rt`] stop.
    /// `behind` of the route's instructions come after what it does.
    pub(super) fn exits_around(&mut self, behind: usize, status: impl FnOnce(&mut Self) -> V) {
        // Up to here nothing happened, so this starts at the beginning again.
        let before = self.exit().expect("only where there are exits");
        let exact = |low: &mut Self, at: usize| {
            let exits = low.exits.as_mut().expect("as above");
            exits.at = at;
            (exits.from, exits.to) = (at, None);
        };
        let last = self.exits.as_ref().expect("as above").at;
        exact(self, last - behind);
        let status = status(self);
        let during = self.exit().expect("as above");
        let after = (behind > 0).then(|| {
            exact(self, last);
            self.exit().expect("as above")
        });
        let (bad, ok) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(bad);
        self.b.ins().brif(status, bad, &[], ok, &[]);
        self.b.switch_to_block(bad);
        let mut to = during;
        if let Some(after) = after {
            let (late, early) = (
                self.b.ins().icmp_imm_s(IntCC::Equal, status, 3),
                self.b.create_block(),
            );
            self.b.set_cold_block(early);
            self.b.ins().brif(late, after, &[], early, &[]);
            self.b.switch_to_block(early);
            to = during;
        }
        let refused = self.b.ins().icmp_imm_s(IntCC::Equal, status, 1);
        self.b.ins().brif(refused, before, &[], to, &[]);
        self.b.switch_to_block(ok);
    }
    /// Pass the step count on to the blocks behind this one.
    pub(super) fn exits_at_end(&mut self) {
        if let Some(steps) = self.steps(1) {
            self.set_steps(steps);
        }
    }

    /// Instructions run before the current one, and `more`.
    pub(super) fn steps(&mut self, more: usize) -> Option<V> {
        let exits = self.exits.as_ref()?;
        let ahead = exits.at - exits.count.since + more;
        Some(self.b.ins().iadd_imm_s(exits.count.steps, ahead as i64))
    }
    pub(super) fn set_steps(&mut self, steps: V) {
        let exits = self.exits.as_ref().expect("only where steps are counted");
        self.b.def_var(exits.steps, steps);
    }
    /// The count of the last [`Self::set_steps`] on the way here.
    pub(super) fn steps_so_far(&mut self) -> Option<V> {
        let steps = self.exits.as_ref()?.steps;
        Some(self.b.use_var(steps))
    }
    /// Tell the interpreter where it is, before it runs something.
    pub(super) fn lend_steps(&mut self) {
        if let Some(steps) = self.steps(1) {
            self.set_context(steps, field::STEPS);
            let next = self.b.ins().iadd_imm_s(self.depth, 1);
            self.set_context(next, field::DEPTH);
            self.lend_place();
        }
    }
    /// Tell a helper which instruction this is, in code that counts.
    pub(super) fn lend_place(&mut self) {
        if self.plan.blocks.is_none() {
            return;
        }
        let exits = self.exits.as_ref().expect("steps are counted");
        if let Some(&i) = self.f.blocks[exits.block].insts.get(exits.at) {
            let at = self.iconst((u64::from(self.id.0) << 32 | u64::from(i.0)) as i64);
            self.set_context(at, field::AT);
        }
    }
    /// Catch up with the interpreter.
    pub(super) fn resume_steps(&mut self) {
        if self.exits.is_some() {
            let steps = self.context(types::I64, field::STEPS);
            self.set_steps(steps);
        }
    }

    /// Whether `steps` and the instructions until the next look at them may pass
    /// the limit.
    pub(super) fn exhausted(&mut self, steps: V, more: i64) -> V {
        let length = self.exits.as_ref().expect("steps are counted").length;
        let steps = self.b.ins().iadd_imm_s(steps, more + length);
        let limit = self.context(types::I64, field::STEP_LIMIT);
        self.b.ins().icmp(IntCC::UnsignedGreaterThan, steps, limit)
    }
    /// Leave the rest to the interpreter when the budget nearly is used up. It
    /// stops at the exact instruction.
    pub(super) fn check_steps(&mut self) {
        let Some(exits) = &self.exits else {
            return;
        };
        let Count { steps, since } = exits.count;
        let more = (exits.at - since) as i64;
        let over = self.exhausted(steps, more);
        self.exit_if(over);
    }

    /// The block that hands this frame over.
    pub(super) fn exit(&mut self) -> Option<ClifBlock> {
        let exits = self.exits.as_mut()?;
        if exits.to.is_none() {
            let to = self.b.create_block();
            self.b.set_cold_block(to);
            exits.to = Some(to);
            exits.pending.push(Pending {
                to,
                block: exits.block,
                at: exits.from,
                count: exits.count,
            });
        }
        exits.to
    }
    /// Hand the frame over if `cond` holds. False in Release, which has no exits.
    pub(super) fn exit_if(&mut self, cond: V) -> bool {
        let Some(to) = self.exit() else {
            return false;
        };
        let ok = self.b.create_block();
        self.b.ins().brif(cond, to, &[], ok, &[]);
        self.b.switch_to_block(ok);
        true
    }

    /// Write the code of every exit something jumps to.
    pub(super) fn close_exits(&mut self, order: &[Block]) {
        let Some(exits) = &mut self.exits else {
            return;
        };
        let mut pending = std::mem::take(&mut exits.pending);
        if pending.is_empty() {
            return;
        }
        let offsets = std::mem::take(&mut exits.offsets);
        let entry = self
            .program
            .entry(self.id)
            .expect("a function of the program");
        let out = live_out(self.f, order);
        let leave = self.b.create_block();
        self.b.set_cold_block(leave);
        let number = self.b.append_block_param(leave, types::I32);
        let steps = self.b.append_block_param(leave, types::I64);

        // From the last exit of a block to its first, taking the live values
        // along. The exits of one block are next to each other.
        let mut live = Set::default();
        let mut at = (Block(0), 0);
        let mut first = true;
        while let Some(exit) = pending.pop() {
            let data = &self.f.blocks[exit.block];
            if first || at.0 != exit.block {
                live = out[&exit.block].clone();
                before_end(self.f, exit.block, &mut live);
                at = (exit.block, data.insts.len());
                first = false;
            }
            while at.1 > exit.at {
                at.1 -= 1;
                before(&self.f.insts[data.insts[at.1]], &mut live);
            }
            self.b.switch_to_block(exit.to);
            let room = self.context(PTR, field::EXIT);
            let mut words = 0;
            let mut values = Vec::new();
            let pc = offsets[exit.block.0 as usize] + exit.at as u32;
            let mut kept = live.clone();
            if let Some(symbols) = self.program.symbols() {
                let locals = symbols.locals(self.id, pc);
                let read: BTreeSet<u32> = locals.values().map(|local| local.reg).collect();
                let shown = self.me.shown.iter();
                shown
                    .filter(|v| read.contains(&entry.homes[v.0 as usize]))
                    .for_each(|&v| kept.insert(v));
            }
            for v in kept.iter() {
                if let Some(kept) = self.keep(v, room, &mut words) {
                    values.push((entry.homes[v.0 as usize], kept, self.loose[v.0 as usize]));
                }
            }
            self.exit_table.words = self.exit_table.words.max(words);
            self.exit_table.exits.push(Exit {
                function: self.id,
                pc,
                values,
            });
            let index = self.exit_table.exits.len() - 1;
            let index = self.b.ins().iconst(types::I32, index as i64);
            let ahead = (exit.at - exit.count.since) as i64;
            let count = self.b.ins().iadd_imm_s(exit.count.steps, ahead);
            self.b
                .ins()
                .jump(leave, &[index, count].map(BlockArg::Value));
        }
        self.b.switch_to_block(leave);
        let status = self.helper(
            "hidl_rt_exit",
            &[PTR, types::I32, types::I64],
            types::I64,
            &[self.cx, number, steps],
        );
        self.leave(status);
    }

    /// Write a value where [`crate::rt::hidl_rt_exit`] reads it, unless it is
    /// known without that.
    fn keep(&mut self, v: Value, room: V, at: &mut usize) -> Option<Kept> {
        // Nothing but the rest of its route reads it, which did not get there
        // unless the route says so.
        if routes::passing(&self.paths, self.f, v) {
            return Some(Kept::Passed);
        }
        let literal = |f: &Function| match f.values[v].def {
            Def::Inst(i) => Some(match f.insts[i].op {
                Op::Int(n) => (Ty::Int, n as u64),
                Op::Bool(b) => (Ty::Bool, u64::from(b)),
                Op::F32(bits) => (Ty::F32, u64::from(bits)),
                Op::F64(bits) => (Ty::F64, bits),
                _ => return None,
            }),
            Def::Param(..) => None,
        };
        Some(match self.kind(v).clone() {
            Kind::Val(ty, nullable) => {
                if let Some((ty, bits)) = literal(self.f) {
                    return Some(Kept::Literal(ty, bits));
                }
                let val = self.raw(v);
                self.keep_words(&val, ty, room, at);
                Kept::Plain(Operand::Value(ty, nullable))
            }
            Kind::Captured(i) => {
                let val = self.captured[i].clone();
                let ty = self.me.captured[i];
                self.keep_words(&val, ty, room, at);
                Kept::Cell(ty)
            }
            Kind::Method { class, index, recv } => {
                let Kind::Val(ty, nullable) = *self.kind(recv) else {
                    unreachable!("planned as an instance")
                };
                let val = self.raw(recv);
                self.keep_words(&val, ty, room, at);
                let name = &self.mir.classes[class as usize].methods[index].0;
                Kept::Method(ty, nullable, name.clone())
            }
            Kind::Null => Kept::Plain(Operand::Null),
            Kind::Text(text) => Kept::Plain(Operand::Text(text)),
            Kind::Func(id) => Kept::Plain(Operand::Func(id)),
            Kind::Core(path) => Kept::Plain(Operand::Core(path)),
            // No instruction that compiled reads it.
            Kind::Never | Kind::Unknown(_) => return None,
        })
    }
    fn keep_words(&mut self, val: &Val, ty: Ty, room: V, at: &mut usize) {
        let flags = MemFlagsData::trusted().with_aligned(false);
        if let Some(null) = val.null {
            let wide = self.b.ins().uextend(types::I64, null);
            self.b.ins().store(flags, wide, room, *at as i32 * 8);
            *at += 1;
        }
        let regs: Lanes = match &val.regs {
            Regs::None => Lanes::new(),
            Regs::One(v) => smallvec![*v],
            Regs::Many(v) => v.clone(),
            // Addresses are looked up again.
            Regs::Buf { key, branch, .. } | Regs::Class { key, branch, .. } => {
                smallvec![*key, *branch]
            }
        };
        let start = *at as i32 * 8;
        for (v, offset) in regs.into_iter().zip(word_offsets(ty, self.plan)) {
            self.b.ins().store(flags, v, room, start + offset);
        }
        *at += self.plan.layouts.words(ty);
    }
}
