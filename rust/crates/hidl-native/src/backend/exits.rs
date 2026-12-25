//! Handing a frame to the interpreter.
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
use crate::leaves::{Set, before, before_end, live_out};
use crate::plan::{Exit, Kept};

/// An exit whose code is written at the end of the function.
struct Pending {
    to: ClifBlock,
    block: Block,
    /// The instruction to go on with, by its place in the block.
    at: usize,
    count: Count,
}
/// How many instructions ran: `steps` before instruction `since` of the block.
/// Nothing if this code does not count.
#[derive(Clone, Copy)]
struct Count {
    steps: Option<V>,
    since: usize,
}

pub(super) struct Exits {
    /// Bytecode position of the first instruction of each block.
    offsets: Vec<u32>,
    /// At least as many steps as can run before the next look at the count.
    length: i64,
    /// Instructions run, at the ends of the blocks and behind calls.
    steps: Option<Variable>,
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
    pub(super) fn open_exits(&mut self, steps: Option<V>) {
        let mut offsets = Vec::with_capacity(self.f.blocks.len());
        let mut pc = 0;
        for data in self.mir.functions[self.source].blocks.values() {
            offsets.push(pc);
            pc += data.insts.len() as u32 + 1;
        }
        let mut steps = steps;
        if let Some(join) = self.join {
            offsets.push(join.pc);
            // Its first block does not count.
            let own = self.f.blocks[Block(0)].insts.len() as i64 + 1;
            steps = steps.map(|steps| self.b.ins().iadd_imm_s(steps, -own));
        }
        self.exits = Some(Exits {
            offsets,
            length: i64::from(self.plan.length(self.mir, self.me, self.f)),
            steps: steps.map(|steps| self.var(types::I64, steps)),
            count: Count { steps, since: 0 },
            block: Block(0),
            at: 0,
            from: 0,
            to: None,
            pending: Vec::new(),
        });
    }

    /// The instructions that allocate something in the interpreter, and whether
    /// compiled code does it by itself.
    pub(super) fn makes(&self) -> impl Iterator<Item = (u32, bool)> {
        let mut makes = Vec::new();
        let offsets = &self
            .exits
            .as_ref()
            .expect("counting code has exits")
            .offsets;
        for &block in self.order.keys() {
            if self.join.is_some() && block == Block(0) {
                continue;
            }
            let data = &self.f.blocks[block];
            let pc = offsets[block.0 as usize];
            for (&i, at) in data.insts.iter().zip(pc..) {
                let op = &self.f.insts[i].op;
                let one = matches!(
                    op,
                    Op::ListNew
                        | Op::ListCopy
                        | Op::BufferNew(_)
                        | Op::Record(_)
                        | Op::PartialRecord(..)
                        | Op::Object
                        | Op::NewCell(_)
                        | Op::Closure(_)
                        | Op::Beside(_)
                ) || matches!(op, Op::MakeVariantTag { .. })
                    // The one object of a case without payload is on nobody's bill.
                    && !self.f.insts[i].args.is_empty();
                if one {
                    makes.push((at, !self.me.dynamic.contains(&i) && !self.on_route(i)));
                }
            }
        }
        makes.into_iter()
    }

    pub(super) fn exits_at_block(&mut self, block: Block) {
        // First of all, so an exit from here knows that it was counted.
        self.count_block(block, |low| low.iconst(1));
        let Some(exits) = &mut self.exits else {
            return;
        };
        let steps = exits.steps.map(|steps| self.b.use_var(steps));
        exits.count = Count { steps, since: 0 };
        exits.block = block;
        (exits.at, exits.from, exits.to) = (0, 0, None);
        let first = self.join.map_or(Block(0), |join| join.start);
        if block == first && !self.plan.bounds.contains_key(&self.id) {
            self.check_steps();
        }
    }

    /// Whether an instruction may run script code compiled code has not seen, or
    /// other code of its own.
    pub(super) fn runs_script(&self, i: Inst) -> bool {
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
                steps: exits.steps.map(|steps| self.b.use_var(steps)),
                since: exits.at - behind,
            };
            if !bounded {
                self.check_steps();
            }
            self.look_soon();
        }
    }
    /// Lower something as if the current instruction was the one `behind` before
    /// it, which has an effect.
    pub(super) fn exits_at<T>(&mut self, behind: usize, lower: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.exits.as_mut().map(|exits| {
            let before = (exits.at, exits.from, exits.to);
            exits.at -= behind;
            (exits.from, exits.to) = (exits.at, None);
            before
        });
        let out = lower(self);
        if let (Some(exits), Some(before)) = (&mut self.exits, before) {
            (exits.at, exits.from, exits.to) = before;
        }
        out
    }
    /// Go to `miss` if the budget may end within a function that does not look
    /// at it.
    pub(super) fn affords(&mut self, target: FnId, miss: ClifBlock) {
        let Some(&bound) = self.plan.bounds.get(&target) else {
            return;
        };
        let Some(steps) = self.steps(1).filter(|_| self.plan.steps) else {
            return;
        };
        let over = self.exhausted(steps, i64::from(bound));
        self.or_miss(over, miss);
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
        let steps = exits.count.steps?;
        Some(self.b.ins().iadd_imm_s(steps, ahead as i64))
    }
    pub(super) fn set_steps(&mut self, steps: V) {
        let exits = self.exits.as_ref().expect("only where steps are counted");
        self.b.def_var(exits.steps.expect("as above"), steps);
    }
    /// The count of the last [`Self::set_steps`] on the way here.
    pub(super) fn steps_so_far(&mut self) -> Option<V> {
        let steps = self.exits.as_ref()?.steps?;
        Some(self.b.use_var(steps))
    }
    /// Tell the interpreter where it is, before it runs something.
    pub(super) fn lend_steps(&mut self) {
        if let Some(steps) = self.steps(1) {
            self.set_context(steps, field::STEPS);
        }
        let next = self.b.ins().iadd_imm_s(self.depth, 1);
        self.set_context(next, field::DEPTH);
        self.lend_place();
    }
    /// Tell a helper which instruction this is, in code that counts.
    pub(super) fn lend_place(&mut self) {
        if self.plan.blocks.is_none() {
            return;
        }
        let exits = self.exits.as_ref().expect("steps are counted");
        if let Some(&i) = self.f.blocks[exits.block].insts.get(exits.at) {
            let i = self.join.map_or(i, |join| join.insts[i.0 as usize]);
            let at = self.iconst((u64::from(self.source.0) << 32 | u64::from(i.0)) as i64);
            self.set_context(at, field::AT);
        }
    }
    /// Catch up with the interpreter.
    pub(super) fn resume_steps(&mut self) {
        if self
            .exits
            .as_ref()
            .is_some_and(|exits| exits.steps.is_some())
        {
            let steps = self.context(types::I64, field::STEPS);
            self.set_steps(steps);
        }
        self.guess_steps();
    }
    /// Count a call whose steps nobody counted.
    pub(super) fn guess_steps(&mut self) {
        const CALL: i64 = 16;
        if !self.plan.steps
            && let Some(steps) = self.steps_so_far()
        {
            let steps = self.b.ins().iadd_imm_s(steps, CALL);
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
        let Some(exits) = self.exits.as_ref().filter(|_| self.plan.steps) else {
            return;
        };
        let Count { steps, since } = exits.count;
        let steps = steps.expect("everything counts");
        let more = (exits.at - since) as i64;
        let over = self.exhausted(steps, more);
        self.exit_if(over);
    }

    /// Look at the budget and do what `flags` does when `look` steps have run, and not in each turn of a loop. That
    /// leaves one comparison for each turn. The budget ends at the same instruction as if each turn had looked: `look` is
    /// never beyond the last step at which [`Self::check_steps`] goes on.
    pub(super) fn look_at_times(&mut self, look: Variable, flags: impl FnOnce(&mut Self)) {
        /// About 256 turns of a small loop, which take less than a microsecond.
        const STRIP: i64 = 1024;
        let steps = self.steps(0).expect("only code that counts looks at times");
        let until = self.b.use_var(look);
        let due = self.b.ins().icmp(IntCC::UnsignedGreaterThan, steps, until);
        let (now, on) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(now);
        self.b.ins().brif(due, now, &[], on, &[]);
        self.b.switch_to_block(now);
        self.check_steps();
        self.rarely();
        flags(self);
        self.rarely();
        // `check_steps` went on, so this many steps fit into the limit.
        let length = self.exits.as_ref().expect("as above").length;
        let limit = self.context(types::I64, field::STEP_LIMIT);
        let last = self.b.ins().iadd_imm_s(limit, -length);
        let next = self.b.ins().iadd_imm_s(steps, STRIP);
        let next = self.b.ins().umin(next, last);
        self.b.def_var(look, next);
        self.b.ins().jump(on, &[]);
        self.b.switch_to_block(on);
    }
    /// The next loop looks at everything after its first turn, because something may have raised a flag.
    pub(super) fn look_soon(&mut self) {
        if let Some(look) = self.look {
            let now = self.b.ins().iconst(types::I64, 0);
            self.b.def_var(look, now);
        }
    }
    /// The block that is written now belongs to a way that is rarely taken.
    fn rarely(&mut self) {
        if let Some(block) = self.b.current_block() {
            self.b.set_cold_block(block);
        }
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
    pub(super) fn close_exits(&mut self) {
        let Some(exits) = &mut self.exits else {
            return;
        };
        let mut pending = std::mem::take(&mut exits.pending);
        if pending.is_empty() {
            return;
        }
        // A call at the end of a route may have needed one before the route did.
        let same = |a: &Pending, b: &Pending| a.block == b.block;
        let blocks = pending.chunk_by_mut(same);
        blocks.for_each(|exits| exits.sort_by_key(|exit| exit.at));
        let offsets = std::mem::take(&mut exits.offsets);
        let entry = self
            .program
            .entry(self.source)
            .expect("a function of the program");
        // The interpreter goes on in the whole function.
        let f = &self.mir.functions[self.source];
        let out = live_out(f, &reverse_postorder(f));
        let leave = self.b.create_block();
        self.b.set_cold_block(leave);
        let number = self.b.append_block_param(leave, types::I32);
        let steps = exits
            .steps
            .map(|_| self.b.append_block_param(leave, types::I64));

        // From the last exit of a block to its first, taking the live values
        // along. The exits of one block are next to each other.
        let mut live = Set::default();
        let mut at = (Block(0), 0);
        let mut first = true;
        while let Some(exit) = pending.pop() {
            // Where that is in the whole function.
            let (block, from) = match self.join {
                Some(join) if exit.block == join.start => join.rest,
                _ => (exit.block, 0),
            };
            let data = &f.blocks[block];
            if first || at.0 != exit.block {
                live = out[&block].clone();
                before_end(f, block, &mut live);
                at = (exit.block, data.insts.len());
                first = false;
            }
            while at.1 > from + exit.at {
                at.1 -= 1;
                before(&f.insts[data.insts[at.1]], &mut live);
            }
            self.b.switch_to_block(exit.to);
            let room = self.context(PTR, field::EXIT);
            let mut words = 0;
            let mut values = Vec::new();
            let pc = offsets[exit.block.0 as usize] + exit.at as u32;
            let mut kept = live.clone();
            if let Some(symbols) = self.program.symbols() {
                let locals = symbols.locals(self.source, pc);
                let read: BTreeSet<u32> = locals.values().map(|local| local.reg).collect();
                let homes = entry.homes.iter().zip(0..);
                homes
                    .filter(|(home, _)| read.contains(home))
                    .for_each(|(_, v)| kept.insert(Value(v)));
            }
            for v in kept.iter() {
                let home = entry.homes[v.0 as usize];
                let v = self.join.map_or(v, |join| join.version(exit.block, v));
                if let Some(kept) = self.keep(v, room, &mut words) {
                    values.push((home, kept, self.loose[v.0 as usize]));
                }
            }
            self.exit_table.words = self.exit_table.words.max(words);
            self.exit_table.exits.push(Exit {
                function: self.source,
                pc,
                values,
            });
            let index = self.exit_table.exits.len() - 1;
            let index = self.b.ins().iconst(types::I32, index as i64);
            let ahead = (exit.at - exit.count.since) as i64;
            let mut args = vec![BlockArg::Value(index)];
            args.extend(
                exit.count
                    .steps
                    .map(|steps| BlockArg::Value(self.b.ins().iadd_imm_s(steps, ahead))),
            );
            self.b.ins().jump(leave, &args);
        }
        self.b.switch_to_block(leave);
        let steps = steps.unwrap_or_else(|| self.context(types::I64, field::STEPS));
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
                Op::Measure(bits) if f.values[v].ty == MirType::Measure(Unit::Deg) => {
                    (Ty::Angle, bits)
                }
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
