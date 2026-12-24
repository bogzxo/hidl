//! The two float optimisations that need a view of the whole function.
//!
//! The VM stores one NaN whatever an instruction produced. Arithmetic does not
//! care which NaN it reads, so a result is only canonicalised where its bits
//! can be seen: a store, a call, a return, or a join with an untouched value.
//! Until then it is *loose*.
//!
//! A counted loop whose body only reads, computes and writes buffer elements
//! at the counter runs four `f32` or two `f64` lanes at a time in front of the
//! scalar loop, which finishes the rest and raises any fault. Sums add the
//! lanes in order, so they round like the scalar loop.
use super::*;

/// Values whose registers may hold any NaN where the VM has the canonical one.
pub(super) fn loose_values(
    mir: &Module,
    f: &Function,
    me: &FnPlan,
    order: &[Block],
    preds: &BTreeMap<Block, Vec<Block>>,
) -> Vec<bool> {
    let ty = |v: Value| match me.kinds[v.0 as usize] {
        Kind::Val(
            t @ (Ty::F32 | Ty::F64 | Ty::Angle | Ty::Vec(_) | Ty::Quat | Ty::Mat4),
            false,
        ) => Some(t),
        _ => None,
    };
    // Already canonical: a constant, or the result of a conversion.
    let single = |v: Value| match f.values[v].def {
        Def::Inst(i) => match f.insts[i].op {
            Op::F32(bits) => !f32::from_bits(bits).is_nan(),
            Op::F64(bits) => !f64::from_bits(bits).is_nan(),
            Op::CastNum | Op::Widen | Op::Measure(_) => true,
            _ => false,
        },
        Def::Param(..) => false,
    };
    let lanes = |v: Value| match f.values[v].def {
        Def::Inst(i)
            if matches!(
                f.insts[i].op,
                Op::Vec2 | Op::Vec3 | Op::Vec4 | Op::Vector | Op::Quat
            ) =>
        {
            f.insts[i].args.iter().all(|&a| single(a))
        }
        _ => single(v),
    };
    let clean = |v: Value| match f.values[v].def {
        Def::Inst(i) if f.insts[i].op == Op::Mat4 => f.insts[i].args.iter().all(|&a| lanes(a)),
        _ => lanes(v),
    };
    // Assume every join is loose and take back what an untouched value reaches.
    let mut loose = vec![false; f.values.len()];
    for &b in order {
        for &p in &f.blocks[b].params {
            loose[p.0 as usize] = b != Block(0) && ty(p).is_some();
        }
    }
    loop {
        let mut changed = false;
        for &b in order {
            for &i in &f.blocks[b].insts {
                let inst = &f.insts[i];
                let is = |v: Value| loose[v.0 as usize];
                let now = ty(inst.result).is_some()
                    && match &inst.op {
                        Op::Binary(op) => *op != Binary::Rem,
                        Op::Box
                        | Op::Literal(..)
                        | Op::Copy
                        | Op::VecLane(_)
                        | Op::Member(_)
                        // It only moves lanes.
                        | Op::Spatial(SpatialOp::Transpose) => is(inst.args[0]),
                        Op::Spatial(_) => true,
                        Op::Vec2 | Op::Vec3 | Op::Vec4 | Op::Vector | Op::Quat | Op::Mat4 => {
                            let part = if inst.op == Op::Mat4 { Ty::Vec(4) } else { Ty::F32 };
                            inst.args.iter().any(|&a| is(a))
                                && inst
                                    .args
                                    .iter()
                                    .all(|&a| ty(a) == Some(part) && (is(a) || clean(a)))
                        }
                        _ => math::any_nan(mir, me, inst),
                    };
                changed |= std::mem::replace(&mut loose[inst.result.0 as usize], now) != now;
            }
        }
        for &b in order {
            for (n, &p) in f.blocks[b].params.iter().enumerate() {
                if !loose[p.0 as usize] {
                    continue;
                }
                let keeps = preds[&b].iter().all(|from| {
                    let end = f.blocks[*from].end.as_ref().expect("planned");
                    let mut edges = end.term.edges().iter().filter(|e| e.target == b);
                    edges.all(|e| {
                        let a = e.args[n];
                        a == p || ty(a) == ty(p) && (loose[a.0 as usize] || clean(a))
                    })
                });
                if !keeps {
                    loose[p.0 as usize] = false;
                    changed = true;
                }
            }
        }
        if !changed {
            return loose;
        }
    }
}

/// A loop [`Lower::lane_loop`] can run several elements at a time.
struct Lanewise {
    body: Block,
    /// `F32` or `F64`.
    elem: Ty,
    /// The counter, by header parameter.
    counter: usize,
    /// The loop runs while the counter is below this.
    bound: Value,
    /// Header parameters that add up one lane value per element.
    sums: Vec<usize>,
}

fn recognise(
    f: &Function,
    me: &FnPlan,
    preds: &BTreeMap<Block, Vec<Block>>,
    header: Block,
) -> Option<Lanewise> {
    let head = &f.blocks[header];
    let any = |p: &Value| matches!(me.kinds[p.0 as usize], Kind::Val(Ty::Any, _));
    if head.params.iter().any(any) {
        return None;
    }
    let Term::Branch(test, [into, _]) = &head.end.as_ref()?.term else {
        return None;
    };
    let body = into.target;
    let inside = &f.blocks[body];
    let Term::Jump(back) = &inside.end.as_ref()?.term else {
        return None;
    };
    if back.target != header || preds[&body] != [header] || !inside.params.is_empty() {
        return None;
    }
    let def = |v: Value| match f.values[v].def {
        Def::Inst(i) => Some(&f.insts[i]),
        Def::Param(..) => None,
    };
    let kind = |v: Value| match me.kinds[v.0 as usize] {
        Kind::Val(t, false) => Some(t),
        _ => None,
    };
    let local: BTreeSet<Value> = [head, inside]
        .iter()
        .flat_map(|b| &b.insts)
        .map(|&i| f.insts[i].result)
        .collect();
    let param = |v: Value| head.params.iter().position(|&p| p == v);
    let literal =
        |v: Value| def(v).is_some_and(|i| matches!(i.op, Op::Int(_) | Op::F32(_) | Op::F64(_)));
    // The same in every iteration, and known before the first.
    let fixed = |v: Value| match param(v) {
        Some(n) => back.args[n] == v,
        None => !local.contains(&v) || literal(v),
    };

    let test = def(*test).filter(|t| t.op == Op::Binary(Binary::Lt))?;
    let [i, bound] = test.args[..] else {
        return None;
    };
    let counter = param(i)?;
    let step = def(back.args[counter]).filter(|s| s.op == Op::Binary(Binary::Add))?;
    let one = |v: Value| def(v).is_some_and(|d| d.op == Op::Int(1));
    let length = |v: Value| def(v).is_some_and(|d| d.op == Op::BufLen && fixed(d.args[0]));
    if !(step.args[0] == i && one(step.args[1]))
        || kind(i) != Some(Ty::Int)
        || kind(bound) != Some(Ty::Int)
        || !(fixed(bound) || length(bound))
    {
        return None;
    }
    for &at in &head.insts {
        let inst = &f.insts[at];
        if !(literal(inst.result) || length(inst.result) || std::ptr::eq(inst, test)) {
            return None;
        }
    }

    // One use, so the sum of the elements so far is never looked at.
    let uses = |v: Value| {
        let insts = head.insts.iter().chain(&inside.insts);
        let args = insts.flat_map(|&i| &f.insts[i].args);
        args.chain(&back.args).filter(|&&a| a == v).count()
    };
    let mut sums = Vec::new();
    let mut terms = BTreeMap::new();
    for (n, &p) in head.params.iter().enumerate() {
        if n == counter || back.args[n] == p {
            continue;
        }
        let total = def(back.args[n]).filter(|d| d.op == Op::Binary(Binary::Add))?;
        let term = match total.args[..] {
            [a, b] if a == p => b,
            [a, b] if b == p => a,
            _ => return None,
        };
        if uses(p) != 1 || uses(total.result) != 1 || !local.contains(&total.result) {
            return None;
        }
        terms.insert(total.result, (p, term));
        sums.push(n);
    }

    let mut elem = None;
    let mut same = |t: Option<Ty>| {
        t.filter(|t| matches!(t, Ty::F32 | Ty::F64) && *elem.get_or_insert(*t) == *t)
    };
    let mut lanes = BTreeSet::new();
    let mut touches = false;
    for &at in &inside.insts {
        let inst = &f.insts[at];
        let result = inst.result;
        if literal(result) || result == step.result && uses(result) == 1 {
            continue;
        }
        let lane = |v: Value| lanes.contains(&v) || fixed(v);
        if let Some(&(p, term)) = terms.get(&result) {
            if !lane(term) || same(kind(p)) != same(kind(term)) || same(kind(p)).is_none() {
                return None;
            }
            continue;
        }
        let place = |b: BufferElem| {
            let t = match b {
                BufferElem::F32 => Ty::F32,
                BufferElem::F64 => Ty::F64,
                _ => return None,
            };
            let ok =
                kind(inst.args[0]) == Some(Ty::Buf(b)) && fixed(inst.args[0]) && inst.args[1] == i;
            ok.then_some(t)
        };
        match &inst.op {
            Op::BufLoad { elem, .. } => {
                same(place(*elem))?;
                touches = true;
                lanes.insert(result);
            }
            Op::BufStore { elem, .. } => {
                same(place(*elem))?;
                touches = true;
                same(kind(inst.args[2])).filter(|_| lane(inst.args[2]))?;
            }
            Op::Neg => {
                same(kind(inst.args[0])).filter(|_| lane(inst.args[0]))?;
                lanes.insert(result);
            }
            Op::Binary(Binary::Add | Binary::Sub | Binary::Mul | Binary::Div) => {
                for &a in &inst.args {
                    same(kind(a)).filter(|_| lane(a))?;
                }
                lanes.insert(result);
            }
            _ => return None,
        }
    }
    Some(Lanewise {
        body,
        elem: elem.filter(|_| touches)?,
        counter,
        bound,
        sums,
    })
}

impl<M: CraneliftModule> Lower<'_, '_, M> {
    /// Replace every NaN by the canonical one.
    pub(super) fn canonical(&mut self, v: V) -> V {
        let ty = self.b.func.dfg.value_type(v);
        let b = &mut self.b;
        let (lanes, nan) = if ty.lane_type() == types::F32 {
            (types::F32X4, b.ins().f32const(f32::NAN))
        } else {
            (types::F64X2, b.ins().f64const(f64::NAN))
        };
        debug_assert_eq!(f32::NAN.to_bits(), 0x7fc0_0000);
        // A scalar select would branch; the vector unit does not.
        let (x, nan) = if ty.is_vector() {
            (v, b.ins().splat(lanes, nan))
        } else {
            (
                b.ins().scalar_to_vector(lanes, v),
                b.ins().scalar_to_vector(lanes, nan),
            )
        };
        let is_nan = b.ins().fcmp(FloatCC::Unordered, x, x);
        let is_nan = b.ins().bitcast(lanes, MemFlagsData::new(), is_nan);
        let out = b.ins().bitselect(is_nan, nan, x);
        if ty.is_vector() {
            out
        } else {
            b.ins().extractlane(out, 0)
        }
    }

    /// Enter the loop at `edge.target`, whose arguments are `args`, through a
    /// loop over whole vectors when it allows one. Returns whether it did.
    pub(super) fn lane_loop(&mut self, edge: &Edge, args: &[V]) -> bool {
        let header = edge.target;
        let Some(l) = recognise(self.f, self.me, &self.preds, header) else {
            return false;
        };
        let head = &self.f.blocks[header];
        let inside = &self.f.blocks[l.body];
        let Term::Jump(back) = &inside.end.as_ref().expect("recognised").term else {
            unreachable!("recognised as a jump")
        };
        let mut place = Vec::new();
        let mut at = 0;
        for &p in &head.params {
            place.push(at);
            if let Kind::Val(ty, nullable) = *self.kind(p) {
                let mut regs = Vec::new();
                abi(ty, nullable, self.plan, &mut regs);
                at += regs.len();
            }
        }
        // What a value outside the lanes is called before the loop.
        let outer = |v: Value| match head.params.iter().position(|&p| p == v) {
            Some(n) => edge.args[n],
            None => v,
        };
        let (scalar, wide, width) = match l.elem {
            Ty::F32 => (types::F32, types::F32X4, 4),
            _ => (types::F64, types::F64X2, 2),
        };

        // Every element up to the last whole vector is inside every buffer.
        let bound = match self.f.values[l.bound].def {
            Def::Inst(i) if self.f.insts[i].op == Op::BufLen => {
                self.buf_regs(outer(self.f.insts[i].args[0])).3
            }
            Def::Inst(i) if matches!(self.f.insts[i].op, Op::Int(_)) => {
                let Op::Int(n) = self.f.insts[i].op else {
                    unreachable!("just matched")
                };
                self.iconst(n)
            }
            _ => self.val(outer(l.bound)).reg(),
        };
        let mut limit = bound;
        let mut buffers = BTreeSet::new();
        for &i in &inside.insts {
            let inst = &self.f.insts[i];
            if matches!(inst.op, Op::BufLoad { .. } | Op::BufStore { .. })
                && buffers.insert(outer(inst.args[0]))
            {
                let len = self.buf_regs(outer(inst.args[0])).3;
                limit = self.b.ins().smin(limit, len);
            }
        }
        let zero = self.iconst(0);
        let limit = self.b.ins().smax(limit, zero);
        let last = self.b.ins().iadd_imm_s(limit, -width);
        let first = args[place[l.counter]];
        let forward = self
            .b
            .ins()
            .icmp(IntCC::SignedGreaterThanOrEqual, first, zero);
        let fits = self.b.ins().icmp(IntCC::SignedLessThanOrEqual, first, last);
        let mut enter = self.b.ins().band(forward, fits);
        // Instructions of one round, which have to be left in the budget.
        let round = (head.insts.len() + inside.insts.len() + 2) as i64 * width;
        let steps = self.steps_so_far().filter(|_| self.plan.steps);
        if let Some(steps) = steps {
            let over = self.exhausted(steps, round);
            enter = self.b.ins().band_not(enter, over);
        }

        let (block, done) = (self.b.create_block(), self.b.create_block());
        let i = self.b.append_block_param(block, types::I64);
        let mut start = vec![BlockArg::Value(first)];
        let mut sums = Vec::new();
        for &n in &l.sums {
            sums.push(self.b.append_block_param(block, scalar));
            start.push(BlockArg::Value(args[place[n]]));
        }
        let counted = steps.map(|steps| {
            start.push(BlockArg::Value(steps));
            self.b.append_block_param(block, types::I64)
        });
        let scalar_args: Vec<_> = args.iter().copied().map(BlockArg::Value).collect();
        let target = self.blocks[&header];
        self.b
            .ins()
            .brif(enter, block, &start, target, &scalar_args);
        self.b.switch_to_block(block);
        if counted.is_none() {
            self.stop_if_cancelled(header);
        }

        let mut lanes: BTreeMap<Value, (V, bool)> = BTreeMap::new();
        for &at in &inside.insts {
            let inst = &self.f.insts[at];
            // The lanes of an operand and whether they are loose.
            let read = |low: &mut Self, v: Value| -> (V, bool) {
                if let Some(&known) = lanes.get(&v) {
                    return known;
                }
                let v = outer(v);
                let x = match self::constant(low.f, v) {
                    Some(Op::F32(bits)) => low.b.ins().f32const(f32::from_bits(*bits)),
                    Some(Op::F64(bits)) => low.b.ins().f64const(f64::from_bits(*bits)),
                    _ => low.raw(v).reg(),
                };
                (low.b.ins().splat(wide, x), low.loose[v.0 as usize])
            };
            let out = match &inst.op {
                Op::Int(_) | Op::F32(_) | Op::F64(_) => continue,
                _ if inst.result == back.args[l.counter] => continue,
                Op::BufLoad { elem, .. } => {
                    let at = self.lane_address(outer(inst.args[0]), *elem, i);
                    let flags = self.flags(Region::Buffer(*elem));
                    (self.b.ins().load(wide, flags, at, 0), false)
                }
                Op::BufStore { elem, .. } => {
                    let (x, loose) = read(self, inst.args[2]);
                    let x = if loose { self.canonical(x) } else { x };
                    let at = self.lane_address(outer(inst.args[0]), *elem, i);
                    let flags = self.flags(Region::Buffer(*elem));
                    self.b.ins().store(flags, x, at, 0);
                    continue;
                }
                Op::Neg => {
                    let (x, loose) = read(self, inst.args[0]);
                    let x = if loose { self.canonical(x) } else { x };
                    (self.b.ins().fneg(x), false)
                }
                Op::Binary(op) => {
                    let sum = l.sums.iter().position(|&n| back.args[n] == inst.result);
                    if let Some(k) = sum {
                        let total = head.params[l.sums[k]];
                        let term = inst.args[usize::from(inst.args[0] == total)];
                        let (x, _) = read(self, term);
                        for lane in 0..width as u8 {
                            let x = self.b.ins().extractlane(x, lane);
                            sums[k] = self.b.ins().fadd(sums[k], x);
                        }
                        continue;
                    }
                    let (x, _) = read(self, inst.args[0]);
                    let (y, _) = read(self, inst.args[1]);
                    (self.float_op(*op, l.elem, x, y), true)
                }
                op => unreachable!("not recognised: {op:?}"),
            };
            lanes.insert(inst.result, out);
        }

        let next = self.b.ins().iadd_imm_s(i, width);
        let mut more = self.b.ins().icmp(IntCC::SignedLessThanOrEqual, next, last);
        // The scalar loop stops where the interpreter would.
        let counted = counted.map(|steps| {
            let steps = self.b.ins().iadd_imm_s(steps, round);
            let over = self.exhausted(steps, round);
            let cancelled = self.cancelled();
            let stop = self.b.ins().bor(over, cancelled);
            more = self.b.ins().band_not(more, stop);
            steps
        });
        let again: Vec<_> = std::iter::once(next)
            .chain(sums.iter().copied())
            .chain(counted)
            .map(BlockArg::Value)
            .collect();
        self.b.ins().brif(more, block, &again, done, &[]);
        self.b.switch_to_block(done);
        if let Some(steps) = counted {
            self.set_steps(steps);
        }
        for block in [header, l.body] {
            self.count_block(block, |low| low.b.ins().isub(next, first));
        }
        let mut rest = args.to_vec();
        rest[place[l.counter]] = next;
        for (&n, &sum) in l.sums.iter().zip(&sums) {
            let loose = self.loose[head.params[n].0 as usize];
            rest[place[n]] = if loose { sum } else { self.canonical(sum) };
        }
        let rest: Vec<_> = rest.into_iter().map(BlockArg::Value).collect();
        self.b.ins().jump(target, &rest);
        self.simd = true;
        true
    }

    fn lane_address(&mut self, buf: Value, elem: BufferElem, index: V) -> V {
        let ptr = self.buf_regs(buf).2;
        let shift = i64::from(elem.stride().trailing_zeros());
        let offset = self.b.ins().ishl_imm_u(index, shift);
        self.b.ins().iadd(ptr, offset)
    }
}

fn constant(f: &Function, v: Value) -> Option<&Op> {
    match f.values[v].def {
        Def::Inst(i) => Some(&f.insts[i].op),
        Def::Param(..) => None,
    }
}
