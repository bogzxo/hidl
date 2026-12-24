//! The math functions a game's scripts call without a module: `sqrt(x)`,
//! `clamp(x, 0.0, 1.0)`, `move_toward(speed, 0.0, dt)`.
//!
//! A host installs them with [`Bindings::install_math`]. To the compiler they are
//! functions of the host like any other, but their rules are here, so compiled
//! code calculates them itself. They depend on nothing but their operands, and a
//! recording leaves them out.
//!
//! The result has the type of the operands, as with an operator: an `f32` among them
//! makes it one, integers stay integers where that is exact, and all else is a `float`.
//! `atan2` and the other three that find an angle give one.
use crate::{
    Value,
    bindings::{Bindings, Error, Export, Kind, Result},
    canonical_f32, canonical_f64,
    vm::measures,
};
use hidl_compiler::mir::Unit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Math {
    Sqrt,
    Abs,
    Floor,
    Ceil,
    Round,
    Min,
    Max,
    Clamp,
    Lerp,
    MoveToward,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
}

/// What an operand is, or the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Int,
    F32,
    F64,
}

const X: &[(&str, &str)] = &[("x", "f64")];
const PAIR: &[(&str, &str)] = &[("a", "f64"), ("b", "f64")];

macro_rules! functions {
    ($($which:ident $name:literal $params:expr, $result:literal;)*) => {
        const ALL: &[(&str, Math, Export)] = &[$((
            $name,
            Math::$which,
            Export::new($name, Kind::Effect, $params, $result, |_, _, args| {
                if args.iter().any(|value| value.unit().is_some()) {
                    return Math::$which.measured(args);
                }
                match args.iter().position(|value| number(value).is_none()) {
                    Some(i) => Err(Error::Argument(i)),
                    None => Ok(Math::$which.apply(args)),
                }
            }),
        )),*];
    };
}
functions! {
    Sqrt "sqrt" X, "f64";
    Abs "abs" X, "f64";
    Floor "floor" X, "f64";
    Ceil "ceil" X, "f64";
    Round "round" X, "f64";
    Min "min" PAIR, "f64";
    Max "max" PAIR, "f64";
    Clamp "clamp" &[("x", "f64"), ("lo", "f64"), ("hi", "f64")], "f64";
    Lerp "lerp" &[("a", "f64"), ("b", "f64"), ("t", "f64")], "f64";
    MoveToward "move_toward" &[("current", "f64"), ("target", "f64"), ("delta", "f64")], "f64";
    Sin "sin" X, "f64";
    Cos "cos" X, "f64";
    Tan "tan" X, "f64";
    Asin "asin" X, "angle";
    Acos "acos" X, "angle";
    Atan "atan" X, "angle";
    Atan2 "atan2" &[("y", "f64"), ("x", "f64")], "angle";
}

impl Math {
    pub fn of(name: &str) -> Option<Self> {
        let found = ALL.iter().find(|(known, ..)| *known == name);
        found.map(|&(_, which, _)| which)
    }
    /// The type of the result, or nothing for another number of operands.
    pub fn result(self, args: &[Width]) -> Option<Width> {
        use Math::*;
        let count = match self {
            Sqrt | Abs | Floor | Ceil | Round | Sin | Cos | Tan => 1,
            Min | Max => 2,
            Clamp | Lerp | MoveToward => 3,
            // They give an angle.
            Asin | Acos | Atan | Atan2 => return None,
        };
        let whole = args.iter().all(|&a| a == Width::Int);
        (args.len() == count).then_some(match self {
            Abs | Min | Max | Clamp if whole => Width::Int,
            _ if args.contains(&Width::F32) => Width::F32,
            _ => Width::F64,
        })
    }

    /// The same for values with a unit. An angle becomes radians, which is what a
    /// bare number is. What gives one of its values back, or one between them, gives
    /// it with the unit of the first.
    fn measured(self, args: &[Value]) -> Result<Value> {
        use Math::*;
        match (self, args) {
            (Sin | Cos | Tan, [Value::Degrees(angle)]) => {
                return Ok(self.apply(&[Value::F64(angle.to_radians())]));
            }
            (Sin | Cos | Tan | Asin | Acos | Atan | Atan2 | Sqrt, _) => {
                let wrong = args.iter().position(|value| value.unit().is_some());
                return Err(Error::Argument(wrong.unwrap_or(0)));
            }
            _ => {}
        }
        let unit = args[0].unit().ok_or(Error::Argument(0))?;
        let mut plain = [0.0; 3];
        for (i, (slot, arg)) in plain.iter_mut().zip(args).enumerate() {
            let x = number(arg).ok_or(Error::Argument(i))?;
            *slot = match arg.unit() {
                // How far it is from the one to the other.
                None if self == Lerp && i == 2 => x,
                _ if self == Lerp && i == 2 => return Err(Error::Argument(i)),
                Some(own) if own == unit => x,
                Some(Unit::Seconds) if unit == Unit::Ms => x * 1000.0,
                Some(Unit::Ms) if unit == Unit::Seconds => x / 1000.0,
                _ => return Err(Error::Argument(i)),
            };
        }
        let [a, b, c] = plain;
        let out = self.exact(a, b, c);
        if unit == Unit::Frames {
            // There is no half one.
            let whole = self != Lerp;
            return whole
                .then_some(Value::Frames(out as i64))
                .ok_or(Error::Argument(0));
        }
        measures::from_float(unit, out).map_err(|_| Error::Argument(0))
    }

    fn apply(self, args: &[Value]) -> Value {
        use Math::*;
        if let Some(whole) = whole(args) {
            let [a, b, c] = whole;
            match self {
                Abs => return Value::Int(a.wrapping_abs()),
                Min => return Value::Int(a.min(b)),
                Max => return Value::Int(a.max(b)),
                Clamp => return Value::Int(a.clamp(b.min(c), b.max(c))),
                _ => {}
            }
        }
        let at = |i: usize| args.get(i).and_then(number);
        let [a, b, c] = [0, 1, 2].map(|i| at(i).unwrap_or(0.0));
        let narrow = args.iter().any(|v| matches!(v, Value::F32(_)));
        // The software `libm` the standard library uses, at the width of the
        // operand. The platform's own differ in the last bits between systems, and
        // a replay would with them.
        let pinned = |wide: fn(f64) -> f64, short: fn(f32) -> f32| match narrow {
            true => Value::F32(canonical_f32(short(a as f32))),
            false => Value::F64(canonical_f64(wide(a))),
        };
        let turn = |radians: f64| Value::Degrees(canonical_f64(radians.to_degrees()));
        let out = match self {
            Sin => return pinned(libm::sin, libm::sinf),
            Cos => return pinned(libm::cos, libm::cosf),
            Tan => return pinned(libm::tan, libm::tanf),
            Asin => return turn(libm::asin(a)),
            Acos => return turn(libm::acos(a)),
            Atan => return turn(libm::atan(a)),
            Atan2 => return turn(libm::atan2(a, b)),
            _ => self.exact(a, b, c),
        };
        match narrow {
            true => Value::F32(canonical_f32(out as f32)),
            false => Value::F64(canonical_f64(out)),
        }
    }
    /// What gives the same on every processor without `libm`.
    fn exact(self, a: f64, b: f64, c: f64) -> f64 {
        use Math::*;
        match self {
            Sqrt => a.sqrt(),
            Abs => a.abs(),
            Floor => a.floor(),
            Ceil => a.ceil(),
            Round => a.round(),
            Min => min(a, b),
            Max => max(a, b),
            Clamp => clamp(a, b, c),
            Lerp => a + (b - a) * c,
            MoveToward => move_toward(a, b, c),
            Sin | Cos | Tan | Asin | Acos | Atan | Atan2 => unreachable!("calculated by `libm`"),
        }
    }
}

/// The smaller one, or the one that is a number. Spelled out, because which zero
/// `f64::min` gives for a positive and a negative one differs between processors.
fn min(a: f64, b: f64) -> f64 {
    if a < b || b.is_nan() { a } else { b }
}
fn max(a: f64, b: f64) -> f64 {
    if a > b || b.is_nan() { a } else { b }
}
/// Between the two bounds, whichever is the lower one.
fn clamp(x: f64, a: f64, b: f64) -> f64 {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}
fn move_toward(current: f64, target: f64, delta: f64) -> f64 {
    let (way, delta) = (target - current, max(delta, 0.0));
    if way.abs() <= delta {
        target
    } else if way < 0.0 {
        current - delta
    } else if way > 0.0 {
        current + delta
    } else {
        f64::NAN
    }
}

/// Up to three operands, if all of them are integers.
fn whole(args: &[Value]) -> Option<[i64; 3]> {
    let mut out = [0; 3];
    for (slot, arg) in out.iter_mut().zip(args) {
        *slot = match arg {
            Value::Int(n) => *n,
            _ => return None,
        };
    }
    Some(out)
}
fn number(value: &Value) -> Option<f64> {
    use Value::*;
    Some(match value {
        Int(n) => *n as f64,
        F32(x) => f64::from(*x),
        F64(x) | Px(x) | Pt(x) | Em(x) | Percent(x) | Degrees(x) | Milliseconds(x) | Seconds(x) => {
            *x
        }
        Frames(n) => *n as f64,
        _ => return None,
    })
}

impl Bindings {
    /// Give scripts the functions of [`Math`]. A host that has one of the names
    /// already gets an error.
    pub fn install_math(&mut self) -> Result<()> {
        for &(.., mut export) in ALL {
            export.math = true;
            self.install(export)?;
        }
        Ok(())
    }
    /// Whether the functions of [`Math`] are the ones the names stand for.
    pub fn has_math(&self) -> bool {
        self.math == ALL.len()
    }
}
