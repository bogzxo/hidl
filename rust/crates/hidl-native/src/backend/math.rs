//! The math functions of the prelude, see [`hidl_runtime::prelude`]. Compiled code
//! runs only where the host has these, so their rules hold.
use super::*;
use hidl_runtime::prelude::{Math, Width};

/// Whether the function is a call of compiled code, which gives the one NaN.
fn called(which: Math) -> bool {
    matches!(
        which,
        Math::Sin | Math::Cos | Math::Tan | Math::Asin | Math::Acos | Math::Atan | Math::Atan2
    )
}
/// Whether the result of a call is a float that may be any NaN, as that of
/// arithmetic. No function of the prelude tells one NaN from another.
pub(super) fn any_nan(mir: &Module, me: &FnPlan, inst: &InstData) -> bool {
    match &inst.op {
        Op::CallHost(host) => math_of(mir, *host).is_some_and(|which| !called(which)),
        Op::Call | Op::CallDyn => match &me.kinds[inst.args[0].0 as usize] {
            Kind::Core(path) => intrinsic(path) == Some(Intrinsic::Trunc),
            _ => false,
        },
        _ => false,
    }
}

impl<M: CraneliftModule> Lower<'_, '_, M> {
    pub(super) fn math(&mut self, which: Math, inst: &InstData) -> Val {
        let kinds = inst.args.iter().map(|&v| match self.kind(v) {
            Kind::Val(ty, false) => *ty,
            _ => unreachable!("planned as a number"),
        });
        let kinds: Vec<Ty> = kinds.collect();
        let stem = match which {
            Math::Asin => Some("asin"),
            Math::Acos => Some("acos"),
            Math::Atan => Some("atan"),
            Math::Atan2 => Some("atan2"),
            _ => None,
        };
        if stem.is_some() || kinds.contains(&Ty::Angle) {
            // Angles are `f64` throughout, so what they are made of is widened first.
            let v = inst.args.iter().map(|&v| {
                let (ty, v) = self.any_number(v, inst.span);
                self.convert_raw(v, ty, Ty::F64)
            });
            let mut v: Vec<V> = v.collect();
            if let Some(stem) = stem {
                return Val::one(self.helper(
                    symbol(stem, false),
                    &vec![types::F64; v.len()],
                    types::F64,
                    &v,
                ));
            }
            if called(which) {
                let radians = self.b.ins().f64const(std::f64::consts::PI / 180.0);
                v[0] = self.b.ins().fmul(v[0], radians);
            }
            return Val::one(self.float(which, Ty::F64, &v));
        }
        let widths: Vec<Width> = inst
            .args
            .iter()
            .map(|&v| match self.kind(v) {
                Kind::Val(ty, false) => width(*ty).expect("planned as a number"),
                _ => unreachable!("planned as a number"),
            })
            .collect();
        let result = which.result(&widths).expect("planned as this function");
        let operands = inst.args.iter().map(|&v| self.any_number(v, inst.span));
        let operands: Vec<(Ty, V)> = operands.collect();
        if result == Width::Int {
            let v: Vec<V> = operands.iter().map(|&(_, v)| v).collect();
            return Val::one(self.integer(which, &v));
        }
        // Those that give one of their operands, or what is exact in 32 bits, do
        // not need the 64 their rules speak of.
        let short: Vec<Option<f32>> = inst.args.iter().map(|&v| self.short(v)).collect();
        let exact = !matches!(which, Math::Lerp | Math::MoveToward);
        let fits = |(i, w): (usize, &Width)| *w == Width::F32 || short[i].is_some();
        let narrow = result == Width::F32 && exact && widths.iter().enumerate().all(fits);
        let trigonometry = called(which);
        let ty = match narrow || trigonometry && result == Width::F32 {
            true => Ty::F32,
            false => Ty::F64,
        };
        let v: Vec<V> = operands
            .iter()
            .enumerate()
            .map(|(i, &(from, v))| match short[i] {
                Some(x) if ty == Ty::F32 => self.b.ins().f32const(x),
                _ if from == ty => v,
                _ => {
                    let wide = self.convert_raw(v, from, Ty::F64);
                    self.convert_raw(wide, Ty::F64, ty)
                }
            })
            .collect();
        let out = self.float(which, ty, &v);
        if trigonometry {
            return Val::one(out);
        }
        // See `any_nan`.
        let wanted = if result == Width::F32 {
            Ty::F32
        } else {
            Ty::F64
        };
        Val::one(self.convert_raw(out, ty, wanted))
    }

    /// The value of a constant that 32 bits hold as well.
    fn short(&self, v: Value) -> Option<f32> {
        let mut v = v;
        let x = loop {
            let Def::Inst(i) = self.f.values[v].def else {
                return None;
            };
            let inst = &self.f.insts[i];
            match inst.op {
                Op::Box | Op::Literal(..) | Op::Copy => v = inst.args[0],
                Op::Int(n) => break n as f64,
                Op::F64(bits) => break f64::from_bits(bits),
                Op::F32(bits) => break f64::from(f32::from_bits(bits)),
                _ => return None,
            }
        };
        (f64::from(x as f32) == x).then_some(x as f32)
    }

    fn integer(&mut self, which: Math, v: &[V]) -> V {
        let b = &mut self.b;
        match which {
            Math::Abs => {
                // Wraps on the smallest one like `wrapping_abs`.
                let below = b.ins().icmp_imm_s(IntCC::SignedLessThan, v[0], 0);
                let negative = b.ins().ineg(v[0]);
                b.ins().select(below, negative, v[0])
            }
            Math::Min => b.ins().smin(v[0], v[1]),
            Math::Max => b.ins().smax(v[0], v[1]),
            Math::Clamp => {
                let low = b.ins().smin(v[1], v[2]);
                let high = b.ins().smax(v[1], v[2]);
                let x = b.ins().smax(v[0], low);
                b.ins().smin(x, high)
            }
            which => unreachable!("{which:?} gives no integer"),
        }
    }

    fn float(&mut self, which: Math, ty: Ty, v: &[V]) -> V {
        let narrow = ty == Ty::F32;
        let width = if narrow { types::F32 } else { types::F64 };
        match which {
            Math::Sqrt => self.b.ins().sqrt(v[0]),
            Math::Abs => self.b.ins().fabs(v[0]),
            Math::Floor => self.b.ins().floor(v[0]),
            Math::Ceil => self.b.ins().ceil(v[0]),
            Math::Round | Math::Sin | Math::Cos | Math::Tan => {
                let stem = match which {
                    Math::Round => "round",
                    Math::Sin => "sin",
                    Math::Cos => "cos",
                    _ => "tan",
                };
                self.helper(symbol(stem, narrow), &[width], width, v)
            }
            Math::Asin | Math::Acos | Math::Atan | Math::Atan2 => {
                unreachable!("they give an angle")
            }
            Math::Min => self.better(FloatCC::LessThan, v[0], v[1]),
            Math::Max => self.better(FloatCC::GreaterThan, v[0], v[1]),
            Math::Clamp => {
                let (x, a, b) = (v[0], v[1], v[2]);
                let ordered = self.mask(FloatCC::LessThanOrEqual, a, b);
                let low = self.either(ordered, a, b);
                let high = self.either(ordered, b, a);
                let below = self.mask(FloatCC::LessThan, x, low);
                let above = self.mask(FloatCC::GreaterThan, x, high);
                let x = self.either(above, high, x);
                self.either(below, low, x)
            }
            Math::Lerp => {
                let b = &mut self.b;
                let way = b.ins().fsub(v[1], v[0]);
                let part = b.ins().fmul(way, v[2]);
                b.ins().fadd(v[0], part)
            }
            Math::MoveToward => {
                let (current, target) = (v[0], v[1]);
                let zero = self.b.ins().f64const(0.0);
                let delta = self.better(FloatCC::GreaterThan, v[2], zero);
                let b = &mut self.b;
                let way = b.ins().fsub(target, current);
                let far = b.ins().fabs(way);
                let step = b.ins().fcopysign(delta, way);
                let next = b.ins().fadd(current, step);
                let nowhere = self.mask(FloatCC::Unordered, way, way);
                let next = self.either(nowhere, way, next);
                let arrives = self.mask(FloatCC::LessThanOrEqual, far, delta);
                self.either(arrives, target, next)
            }
        }
    }

    /// `a` if it compares so to `b` or `b` is not a number, else `b`.
    fn better(&mut self, order: FloatCC, a: V, b: V) -> V {
        let first = self.mask(order, a, b);
        let nan = self.mask(FloatCC::Unordered, b, b);
        let first = self.b.ins().bor(first, nan);
        self.either(first, a, b)
    }
    /// Compare in the vector unit, for [`Self::either`].
    fn mask(&mut self, order: FloatCC, a: V, b: V) -> V {
        let [a, b] = [a, b].map(|v| self.alone(v));
        self.b.ins().fcmp(order, a, b)
    }
    /// A scalar select would branch on some processors; the vector unit does not.
    fn either(&mut self, first: V, a: V, b: V) -> V {
        let [a, b] = [a, b].map(|v| self.alone(v));
        let lanes = self.b.func.dfg.value_type(a);
        let first = self.b.ins().bitcast(lanes, MemFlagsData::new(), first);
        let out = self.b.ins().bitselect(first, a, b);
        self.b.ins().extractlane(out, 0)
    }
    fn alone(&mut self, v: V) -> V {
        let lanes = match self.b.func.dfg.value_type(v) {
            types::F32 => types::F32X4,
            _ => types::F64X2,
        };
        self.b.ins().scalar_to_vector(lanes, v)
    }
}

/// How the prelude calls a number type.
pub(crate) fn width(ty: Ty) -> Option<Width> {
    Some(match ty {
        Ty::Int => Width::Int,
        Ty::F32 => Width::F32,
        Ty::F64 => Width::F64,
        _ => return None,
    })
}
