//! `quat`, `mat4` and the vector functions that go with them, on `F32X4`
//! registers.
//!
//! `hidl-std/src/spatial.rs` says what every operation computes, down to the
//! last bit. The code here does the same multiplications, additions, divisions
//! and square roots on the same numbers in the same order, four lanes at a time:
//!
//! - `a - b` is `a + (-b)`, `2·x` is `x + x` and `a·b` is `b·a`, to the bit.
//! - A sum across lanes takes the lanes out and adds them in order.
//! - Nothing becomes a multiply-add or an estimate.
//!
//! Results are loose (see [`super::floats`]): a lane that is NaN gets the bits of
//! the canonical one where something can see them.
//!
//! What is mostly trigonometry and branches goes to one helper that runs the
//! reference itself, [`crate::rt::hidl_rt_spatial`].
//!
//! A vector stays in separate lanes, as the rest of the backend has it. It is
//! packed where it meets one of these operations. The fourth lane of a packed
//! `vec3` can hold anything, and nothing reads it.
use super::*;
use cranelift_codegen::ir::{ConstantData, Endianness, InstructionData, Opcode, ValueDef};

const LANES: ClifType = types::F32X4;
/// The sign bit of each lane that is to change sign.
const fn signs(lanes: [bool; 4]) -> [u32; 4] {
    let mut out = [0; 4];
    let mut i = 0;
    while i < 4 {
        out[i] = (lanes[i] as u32) << 31;
        i += 1;
    }
    out
}
const ONE: u32 = 1f32.to_bits();
const IDENTITY: [u32; 4] = [0, 0, 0, ONE];
/// Where `slerp` turns into `nlerp`, as in the reference.
const SLERP_LIMIT: f32 = hidl_runtime::vm::spatial::reference::SLERP_LIMIT;

impl<M: CraneliftModule> Lower<'_, '_, M> {
    // ---- registers ----------------------------------------------------------

    /// The register these are the first lanes of, in order.
    pub(super) fn whole(&self, lanes: &[V]) -> Option<V> {
        let dfg = &self.b.func.dfg;
        let mut from = None;
        for (i, &lane) in lanes.iter().enumerate() {
            let ValueDef::Result(inst, _) = dfg.value_def(lane) else {
                return None;
            };
            let InstructionData::BinaryImm8 {
                opcode: Opcode::Extractlane,
                arg,
                imm,
            } = dfg.insts[inst]
            else {
                return None;
            };
            if usize::from(imm) != i || *from.get_or_insert(arg) != arg {
                return None;
            }
        }
        from
    }
    /// Two to four lanes as one register.
    fn pack(&mut self, lanes: &[V]) -> V {
        if let Some(whole) = self.whole(lanes) {
            return whole;
        }
        let known: Vec<u32> = lanes.iter().map_while(|&v| self.float_bits(v)).collect();
        if known.len() == lanes.len() {
            let mut bits = [0; 4];
            bits[..known.len()].copy_from_slice(&known);
            return self.bits(bits);
        }
        let mut out = self.b.ins().scalar_to_vector(LANES, lanes[0]);
        for (i, &lane) in lanes.iter().enumerate().skip(1) {
            out = self.b.ins().insertlane(out, lane, i as u8);
        }
        out
    }
    fn float_bits(&self, v: V) -> Option<u32> {
        let ValueDef::Result(inst, _) = self.b.func.dfg.value_def(v) else {
            return None;
        };
        match self.b.func.dfg.insts[inst] {
            InstructionData::UnaryIeee32 { imm, .. } => Some(imm.bits()),
            _ => None,
        }
    }
    pub(super) fn unpack(&mut self, v: V, lanes: usize) -> Lanes {
        (0..lanes as u8)
            .map(|i| self.b.ins().extractlane(v, i))
            .collect()
    }
    fn bits(&mut self, lanes: [u32; 4]) -> V {
        let bytes: Vec<u8> = lanes.iter().flat_map(|x| x.to_le_bytes()).collect();
        let data = ConstantData::from(&bytes[..]);
        let data = self.b.func.dfg.constants.insert(data);
        self.b.ins().vconst(LANES, data)
    }
    /// Four lanes out of `a` (0 to 3) and `b` (4 to 7).
    fn pick(&mut self, a: V, b: V, lanes: [u8; 4]) -> V {
        let bytes: Vec<u8> = lanes
            .iter()
            .flat_map(|&lane| (0..4).map(move |i| lane * 4 + i))
            .collect();
        let mask = ConstantData::from(&bytes[..]);
        let mask = self.b.func.dfg.immediates.push(mask);
        let flags = MemFlagsData::new().with_endianness(Endianness::Little);
        let a = self.b.ins().bitcast(types::I8X16, flags, a);
        let b = self.b.ins().bitcast(types::I8X16, flags, b);
        let out = self.b.ins().shuffle(a, b, mask);
        self.b.ins().bitcast(LANES, flags, out)
    }
    fn swizzle(&mut self, v: V, lanes: [u8; 4]) -> V {
        self.pick(v, v, lanes)
    }
    /// One lane of a register in all four.
    fn spread(&mut self, v: V, lane: u8) -> V {
        self.swizzle(v, [lane; 4])
    }
    /// One lane of a vector in all four of a register.
    fn spread_lane(&mut self, lanes: &[V], lane: usize) -> V {
        match self.whole(lanes) {
            Some(whole) => self.spread(whole, lane as u8),
            None => self.b.ins().splat(LANES, lanes[lane]),
        }
    }
    /// `v` with the sign of some lanes changed.
    fn flip(&mut self, v: V, lanes: [bool; 4]) -> V {
        let signs = self.bits(signs(lanes));
        self.b.ins().bxor(v, signs)
    }
    fn add(&mut self, a: V, b: V) -> V {
        self.b.ins().fadd(a, b)
    }
    fn sub(&mut self, a: V, b: V) -> V {
        self.b.ins().fsub(a, b)
    }
    fn mul(&mut self, a: V, b: V) -> V {
        self.b.ins().fmul(a, b)
    }

    /// An operand once it is known not to be null.
    fn operand(&mut self, v: Value, span: Span) -> Val {
        let val = self.raw(v);
        self.present(&val, Why::Invalid, span)
    }
    /// A vector or a `quat` in one register.
    fn wide(&mut self, val: &Val) -> V {
        match &val.regs {
            Regs::One(quat) => *quat,
            _ => self.pack(val.all()),
        }
    }
    fn vector(&mut self, v: V, lanes: usize) -> Val {
        Val::many(self.unpack(v, lanes))
    }

    // ---- making them --------------------------------------------------------

    pub(super) fn quat(&mut self, inst: &InstData) -> Val {
        let mut lanes = Lanes::new();
        for &a in &inst.args {
            lanes.push(if self.loose[inst.result.0 as usize] {
                self.raw(a).reg()
            } else {
                self.number(a, inst.span).1
            });
        }
        Val::one(self.pack(&lanes))
    }
    pub(super) fn mat4(&mut self, inst: &InstData) -> Val {
        let mut columns = Lanes::new();
        for &a in &inst.args {
            let column = if self.loose[inst.result.0 as usize] {
                self.raw(a)
            } else {
                self.val(a)
            };
            let column = self.present(&column, Why::Invalid, inst.span);
            columns.push(self.pack(column.all()));
        }
        Val::many(columns)
    }

    /// `==` or `!=` of two `quat`s or two `mat4`s: IEEE, lane by lane.
    pub(super) fn same(&mut self, op: Binary, a: &Val, b: &Val) -> Val {
        let registers = |val: &Val| match &val.regs {
            Regs::One(quat) => smallvec![*quat],
            _ => Lanes::from(val.all()),
        };
        let equal = registers(a)
            .into_iter()
            .zip(registers(b))
            .map(|(a, b)| self.b.ins().fcmp(FloatCC::Equal, a, b))
            .collect::<Lanes>();
        let equal = equal
            .into_iter()
            .reduce(|a, b| self.b.ins().band(a, b))
            .expect("at least one register");
        let equal = self.b.ins().vall_true(equal);
        Val::one(match op {
            Binary::Eq => equal,
            _ => self.b.ins().bxor_imm_u(equal, 1),
        })
    }

    // ---- operations ---------------------------------------------------------

    pub(super) fn spatial(&mut self, op: SpatialOp, args: &[Value], span: Span) -> Val {
        use SpatialOp as S;
        let vals: SmallVec<[Val; 3]> = args.iter().map(|&a| self.operand(a, span)).collect();
        let kind = |i: usize| match *self.kind(args[i]) {
            Kind::Val(ty, _) => ty,
            _ => unreachable!("planned operand"),
        };
        let ty = kind(0);
        let width = match ty {
            Ty::Vec(n) => usize::from(n),
            _ => 4,
        };
        match op {
            S::QuatMul => {
                let (a, b) = (vals[0].reg(), vals[1].reg());
                Val::one(self.quat_mul(a, b))
            }
            S::QuatRotate => {
                let v = self.wide(&vals[1]);
                let turned = self.quat_rotate(vals[0].reg(), v);
                self.vector(turned, 3)
            }
            S::Nlerp => {
                let (a, b, t) = (vals[0].reg(), vals[1].reg(), vals[2].reg());
                let near = self.dot(a, b, 4);
                let b = self.nearer(b, near);
                Val::one(self.nlerp(a, b, t))
            }
            S::Slerp => self.slerp(&vals),
            S::RotateToward
            | S::AxisAngle
            | S::LookAt
            | S::FromEuler
            | S::ToEuler
            | S::Perspective => self.by_reference(op, &vals),
            S::Mat4Mul => {
                let mut out = Lanes::new();
                for &column in vals[1].all() {
                    let by = [0, 1, 2, 3].map(|lane| self.spread(column, lane));
                    out.push(self.combine(vals[0].all(), &by));
                }
                Val::many(out)
            }
            S::Mat4MulVec4 | S::TransformPoint | S::TransformVector => {
                let lanes = vals[1].all();
                let by: Lanes = (0..lanes.len())
                    .map(|i| self.spread_lane(lanes, i))
                    .collect();
                let mut sum = self.combine(vals[0].all(), &by);
                if op == S::TransformPoint {
                    sum = self.add(sum, vals[0].all()[3]);
                }
                self.vector(sum, lanes.len())
            }
            S::Transpose => {
                let columns = self.transpose(vals[0].all());
                Val::many(columns)
            }
            S::Trs => self.trs(&vals),
            S::Inverse if ty == Ty::Quat => {
                Val::one(self.flip(vals[0].reg(), [true, true, true, false]))
            }
            S::Inverse => self.inverse(vals[0].all()),
            S::Normalize => {
                let v = self.wide(&vals[0]);
                if ty == Ty::Quat {
                    return Val::one(self.unit(v, 4, Some(IDENTITY)));
                }
                let v = self.unit(v, width, None);
                self.vector(v, width)
            }
            S::Dot => Val::one(self.dot_of(&vals[0], &vals[1], width)),
            S::Cross if width == 2 => {
                let (a, b) = (vals[0].all(), vals[1].all());
                let (x, y) = (self.mul(a[0], b[1]), self.mul(a[1], b[0]));
                Val::one(self.sub(x, y))
            }
            S::Cross => {
                let (a, b) = (self.wide(&vals[0]), self.wide(&vals[1]));
                let cross = self.cross(a, b);
                self.vector(cross, 3)
            }
            S::Length => {
                let square = self.dot_of(&vals[0], &vals[0], width);
                Val::one(self.b.ins().sqrt(square))
            }
            S::Distance => {
                let (a, b) = (vals[0].all(), vals[1].all());
                let apart = if self.whole(a).is_some() || self.whole(b).is_some() {
                    let (a, b) = (self.pack(a), self.pack(b));
                    let apart = self.sub(a, b);
                    self.vector(apart, width)
                } else {
                    Val::many(a.iter().zip(b).map(|(&a, &b)| self.sub(a, b)).collect())
                };
                let square = self.dot_of(&apart, &apart, width);
                Val::one(self.b.ins().sqrt(square))
            }
        }
    }

    /// Run the reference on the operands.
    fn by_reference(&mut self, op: SpatialOp, vals: &[Val]) -> Val {
        let types = op.operands().expect("it has one form");
        let result = op.result(types).expect("its own operands");
        let ty = |ty: MirType| self.plan.layouts.ty(ty).expect("a type in registers");
        let (types, result) = (types.iter().map(|&t| ty(t)).collect::<Vec<_>>(), ty(result));
        let mut at = 0;
        for (val, &ty) in vals.iter().zip(&types) {
            self.set_words(val, ty, &mut at);
        }
        let op = self.b.ins().iconst(types::I32, op as i64);
        let args = [self.cx, op];
        self.helper("hidl_rt_spatial", &[PTR, types::I32], types::I64, &args);
        self.words(result, false, &mut 0)
    }

    /// `((l0 + l1) + l2) + l3`, as far as there are lanes.
    fn sum(&mut self, v: V, lanes: usize) -> V {
        self.unpack(v, lanes)
            .into_iter()
            .reduce(|a, b| self.b.ins().fadd(a, b))
            .expect("a vector has lanes")
    }
    fn dot(&mut self, a: V, b: V, lanes: usize) -> V {
        let products = self.mul(a, b);
        self.sum(products, lanes)
    }
    fn dot_of(&mut self, a: &Val, b: &Val, width: usize) -> V {
        let packed = |low: &Self, val: &Val| match &val.regs {
            Regs::One(_) => true,
            _ => low.whole(val.all()).is_some(),
        };
        if packed(self, a) || packed(self, b) {
            let (a, b) = (self.wide(a), self.wide(b));
            return self.dot(a, b, width);
        }
        let pairs = a.all().iter().zip(b.all());
        let products: Lanes = pairs.map(|(&a, &b)| self.b.ins().fmul(a, b)).collect();
        products
            .into_iter()
            .reduce(|a, b| self.b.ins().fadd(a, b))
            .expect("a vector has lanes")
    }
    /// `v · (1 / length(v))`, or the fallback (zero for `None`) where that
    /// factor is not a positive finite number.
    fn unit(&mut self, v: V, lanes: usize, fallback: Option<[u32; 4]>) -> V {
        let square = self.dot(v, v, lanes);
        let length = self.b.ins().sqrt(square);
        let one = self.b.ins().f32const(1.0);
        let factor = self.b.ins().fdiv(one, length);
        let factor = self.b.ins().splat(LANES, factor);
        let (zero, infinite) = (self.bits([0; 4]), self.bits([f32::INFINITY.to_bits(); 4]));
        let positive = self.b.ins().fcmp(FloatCC::LessThan, zero, factor);
        let finite = self.b.ins().fcmp(FloatCC::LessThan, factor, infinite);
        let good = self.b.ins().band(positive, finite);
        let good = self.b.ins().bitcast(LANES, MemFlagsData::new(), good);
        let scaled = self.mul(v, factor);
        match fallback {
            None => self.b.ins().band(scaled, good),
            Some(fallback) => {
                let fallback = self.bits(fallback);
                self.b.ins().bitselect(good, scaled, fallback)
            }
        }
    }
    /// `(a.y·b.z - a.z·b.y, a.z·b.x - a.x·b.z, a.x·b.y - a.y·b.x)`, made as its
    /// Z, X and Y lanes and then turned round, which saves a shuffle.
    fn cross(&mut self, a: V, b: V) -> V {
        const NEXT: [u8; 4] = [1, 2, 0, 3];
        let (a_next, b_next) = (self.swizzle(a, NEXT), self.swizzle(b, NEXT));
        let (x, y) = (self.mul(a, b_next), self.mul(a_next, b));
        let turned = self.sub(x, y);
        self.swizzle(turned, NEXT)
    }

    /// `((a.w·b + a.x·b.wzyx·(+,-,+,-)) + a.y·b.zwxy·(+,+,-,-)) + a.z·b.yxwz·(-,+,+,-)`.
    fn quat_mul(&mut self, a: V, b: V) -> V {
        let w = self.spread(a, 3);
        let mut sum = self.mul(w, b);
        for (lane, order, minus) in [
            (0, [3, 2, 1, 0], [false, true, false, true]),
            (1, [2, 3, 0, 1], [false, false, true, true]),
            (2, [1, 0, 3, 2], [true, false, false, true]),
        ] {
            let by = self.spread(a, lane);
            let turned = self.swizzle(b, order);
            let term = self.mul(by, turned);
            let term = self.flip(term, minus);
            sum = self.add(sum, term);
        }
        sum
    }
    /// `t = 2·cross(q.xyz, v)`, then `(v + q.w·t) + cross(q.xyz, t)`.
    fn quat_rotate(&mut self, q: V, v: V) -> V {
        let half = self.cross(q, v);
        let t = self.add(half, half);
        let w = self.spread(q, 3);
        let along = self.mul(w, t);
        let sum = self.add(v, along);
        let across = self.cross(q, t);
        self.add(sum, across)
    }

    /// `b`, or `-b` where the dot product `near` is negative.
    fn nearer(&mut self, b: V, near: V) -> V {
        let near = self.b.ins().splat(LANES, near);
        let zero = self.bits([0; 4]);
        let far = self.b.ins().fcmp(FloatCC::LessThan, near, zero);
        let far = self.b.ins().bitcast(LANES, MemFlagsData::new(), far);
        let signs = self.bits(signs([true; 4]));
        let signs = self.b.ins().band(far, signs);
        self.b.ins().bxor(b, signs)
    }
    /// `normalize(a·(1 - t) + b·t)`.
    fn nlerp(&mut self, a: V, b: V, t: V) -> V {
        let one = self.b.ins().f32const(1.0);
        let rest = self.sub(one, t);
        let rest = self.b.ins().splat(LANES, rest);
        let t = self.b.ins().splat(LANES, t);
        let (a, b) = (self.mul(a, rest), self.mul(b, t));
        let sum = self.add(a, b);
        self.unit(sum, 4, Some(IDENTITY))
    }
    /// The short way inline. The arc needs an arc cosine and three sines.
    fn slerp(&mut self, vals: &[Val]) -> Val {
        let (a, b, t) = (vals[0].reg(), vals[1].reg(), vals[2].reg());
        let near = self.dot(a, b, 4);
        let size = self.b.ins().fabs(near);
        let limit = self.b.ins().f32const(SLERP_LIMIT);
        let close = self.b.ins().fcmp(FloatCC::GreaterThan, size, limit);
        let [short, arc, join] = [(); 3].map(|()| self.b.create_block());
        let out = self.b.append_block_param(join, LANES);
        self.b.ins().brif(close, short, &[], arc, &[]);
        self.b.switch_to_block(short);
        let b = self.nearer(b, near);
        let blend = self.nlerp(a, b, t);
        self.b.ins().jump(join, &[BlockArg::Value(blend)]);
        self.b.switch_to_block(arc);
        let turned = self.by_reference(SpatialOp::Slerp, vals).reg();
        self.b.ins().jump(join, &[BlockArg::Value(turned)]);
        self.b.switch_to_block(join);
        Val::one(out)
    }

    // ---- matrices -----------------------------------------------------------

    /// `((c0·by0 + c1·by1) + c2·by2) + c3·by3`, as far as there are factors.
    fn combine(&mut self, columns: &[V], by: &[V]) -> V {
        let pairs = columns.iter().zip(by);
        let terms: Lanes = pairs.map(|(&c, &by)| self.b.ins().fmul(c, by)).collect();
        terms
            .into_iter()
            .reduce(|a, b| self.b.ins().fadd(a, b))
            .expect("a matrix has columns")
    }
    fn transpose(&mut self, m: &[V]) -> Lanes {
        const LOW: [u8; 4] = [0, 1, 4, 5];
        const HIGH: [u8; 4] = [2, 3, 6, 7];
        const EVEN: [u8; 4] = [0, 2, 4, 6];
        const ODD: [u8; 4] = [1, 3, 5, 7];
        let mut out = Lanes::new();
        for half in [LOW, HIGH] {
            let (a, b) = (self.pick(m[0], m[1], half), self.pick(m[2], m[3], half));
            out.push(self.pick(a, b, EVEN));
            out.push(self.pick(a, b, ODD));
        }
        out
    }
    /// Scale first, then rotate, then move.
    fn trs(&mut self, vals: &[Val]) -> Val {
        let q = vals[1].reg();
        let twice = self.add(q, q);
        let product = |low: &mut Self, a: [u8; 4], b: [u8; 4]| {
            let (a, b) = (low.swizzle(q, a), low.swizzle(twice, b));
            low.mul(a, b)
        };
        // (xx, xy, xz), (yy, yz, zz) and (wz, wy, wx).
        let x = product(self, [0, 0, 0, 0], [0, 1, 2, 3]);
        let yz = product(self, [1, 1, 2, 2], [1, 2, 2, 2]);
        let w = product(self, [3, 3, 3, 3], [2, 1, 0, 3]);
        // 1 - (yy + zz), 1 - (xx + zz), 1 - (xx + yy)
        let first = self.pick(yz, x, [0, 4, 4, 4]);
        let second = self.swizzle(yz, [2, 2, 0, 0]);
        let sum = self.add(first, second);
        let ones = self.bits([ONE; 4]);
        let diagonal = self.sub(ones, sum);
        // (xy, xz, yz) plus and minus (wz, wy, wx)
        let mixed = self.pick(x, yz, [1, 2, 5, 5]);
        let (plus, minus) = (self.add(mixed, w), self.sub(mixed, w));
        // (d0, plus0, minus1), (minus0, d1, plus2), (plus1, minus2, d2)
        let pair = self.pick(diagonal, plus, [0, 0, 4, 4]);
        let a = self.pick(pair, minus, [0, 2, 5, 5]);
        let pair = self.pick(minus, diagonal, [0, 0, 5, 5]);
        let b = self.pick(pair, plus, [0, 2, 6, 6]);
        let pair = self.pick(plus, minus, [1, 1, 6, 6]);
        let c = self.pick(pair, diagonal, [0, 2, 6, 6]);
        let scale = vals[2].all();
        let xyz = self.bits([!0, !0, !0, 0]);
        let mut out = Lanes::new();
        for (i, axis) in [a, b, c].into_iter().enumerate() {
            let by = self.spread_lane(scale, i);
            let axis = self.mul(axis, by);
            out.push(self.b.ins().band(axis, xyz));
        }
        let at = self.wide(&vals[0]);
        let one = self.b.ins().f32const(1.0);
        out.push(self.b.ins().insertlane(at, one, 3));
        Val::many(out)
    }
    /// The cofactors times one over the determinant.
    fn inverse(&mut self, m: &[V]) -> Val {
        // For lanes a and b, the 2x2 determinants of columns (2,3), (2,3), (1,3)
        // and (1,2): `upper` has lane a of the first column of each pair,
        // `lower` that of the second.
        let mut upper = Lanes::new();
        let mut lower = Lanes::new();
        let mut across = Lanes::new();
        for lane in 0..4 {
            let row = [lane, lane, lane + 4, lane + 4];
            upper.push(self.pick(m[2], m[1], row));
            let last = self.pick(m[3], m[2], row);
            lower.push(self.swizzle(last, [0, 0, 0, 2]));
            // That lane of columns 1, 0, 0 and 0.
            let first = self.pick(m[1], m[0], row);
            across.push(self.swizzle(first, [0, 2, 2, 2]));
        }
        let pairs = |low: &mut Self, a: usize, b: usize| {
            let (x, y) = (low.mul(upper[a], lower[b]), low.mul(lower[a], upper[b]));
            low.sub(x, y)
        };
        let zw = pairs(self, 2, 3);
        let yw = pairs(self, 1, 3);
        let yz = pairs(self, 1, 2);
        let xw = pairs(self, 0, 3);
        let xz = pairs(self, 0, 2);
        let xy = pairs(self, 0, 1);
        const EVEN: [bool; 4] = [true, false, true, false];
        const ODD: [bool; 4] = [false, true, false, true];
        let mut columns = Lanes::new();
        for (terms, minus) in [
            ([(1, zw), (2, yw), (3, yz)], ODD),
            ([(0, zw), (2, xw), (3, xz)], EVEN),
            ([(0, yw), (1, xw), (3, xy)], ODD),
            ([(0, yz), (1, xz), (2, xy)], EVEN),
        ] {
            let [a, b, c] = terms.map(|(lane, by)| self.mul(across[lane], by));
            let sum = self.sub(a, b);
            let sum = self.add(sum, c);
            columns.push(self.flip(sum, minus));
        }
        let mut determinant = None;
        for (i, &column) in columns.iter().enumerate() {
            let lane = self.b.ins().extractlane(m[0], i as u8);
            let first = self.b.ins().extractlane(column, 0);
            let term = self.mul(lane, first);
            determinant = Some(match determinant {
                None => term,
                Some(sum) => self.add(sum, term),
            });
        }
        let one = self.b.ins().f32const(1.0);
        let scale = self.b.ins().fdiv(one, determinant.expect("four terms"));
        let scale = self.b.ins().splat(LANES, scale);
        Val::many(
            columns
                .iter()
                .map(|&c| self.b.ins().fmul(c, scale))
                .collect(),
        )
    }
}
