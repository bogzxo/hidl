use super::{Reason, Result, Type, Value, Vm, math};
use hidl_compiler::mir::{Binary, Unit};

/// Host-provided conversion factors. The VM never reads the clock or display.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnitContext {
    pub dpi: Option<f64>,
    pub em_px: Option<f64>,
    pub extent_px: Option<f64>,
    pub frames_per_second: Option<f64>,
}

impl Value {
    pub fn unit(&self) -> Option<Unit> {
        Some(match self {
            Self::Px(_) => Unit::Px,
            Self::Pt(_) => Unit::Pt,
            Self::Em(_) => Unit::Em,
            Self::Percent(_) => Unit::Percent,
            Self::Degrees(_) => Unit::Deg,
            Self::Frames(_) => Unit::Frames,
            Self::Milliseconds(_) => Unit::Ms,
            Self::Seconds(_) => Unit::Seconds,
            _ => return None,
        })
    }
    fn magnitude(&self) -> Result<f64> {
        match self {
            Self::Px(x)
            | Self::Pt(x)
            | Self::Em(x)
            | Self::Percent(x)
            | Self::Degrees(x)
            | Self::Milliseconds(x)
            | Self::Seconds(x)
            | Self::F64(x) => Ok(*x),
            Self::F32(x) => Ok(*x as f64),
            Self::Int(x) => Ok(*x as f64),
            _ => Err(Reason::Invalid),
        }
    }
    pub fn measure_text(&self) -> Option<String> {
        if let Self::Frames(n) = self {
            return Some(format!("{n}fr"));
        }
        let unit = self.unit()?;
        Some(format!("{}{}", self.magnitude().ok()?, unit.suffix()))
    }
}

pub(crate) fn from_float(u: Unit, x: f64) -> Result<Value> {
    let x = crate::canonical_f64(x);
    Ok(match u {
        Unit::Px => Value::Px(x),
        Unit::Pt => Value::Pt(x),
        Unit::Em => Value::Em(x),
        Unit::Percent => Value::Percent(x),
        Unit::Deg => Value::Degrees(x),
        Unit::Ms => Value::Milliseconds(x),
        Unit::Seconds => Value::Seconds(x),
        Unit::Length | Unit::Frames => return Err(Reason::Invalid),
    })
}
pub(super) fn literal(ty: Type, bits: u64) -> Result<Value> {
    match ty {
        Type::Measure(Unit::Frames) => Ok(Value::Frames(bits as i64)),
        Type::Measure(u) => from_float(u, f64::from_bits(bits)),
        _ => Err(Reason::Invalid),
    }
}
pub(super) fn neg(v: &Value) -> Result<Value> {
    from_float(v.unit().ok_or(Reason::Invalid)?, -v.magnitude()?)
}
fn factor(x: Option<f64>) -> Result<f64> {
    x.filter(|v| v.is_finite() && *v > 0.)
        .ok_or(Reason::Invalid)
}
impl UnitContext {
    fn scale(&self, unit: Unit) -> Result<f64> {
        Ok(match unit {
            Unit::Px | Unit::Ms | Unit::Deg => 1.,
            Unit::Pt => factor(self.dpi)? / 72.,
            Unit::Em => factor(self.em_px)?,
            Unit::Percent => factor(self.extent_px)? / 100.,
            Unit::Seconds => 1000.,
            Unit::Length | Unit::Frames => return Err(Reason::Invalid),
        })
    }
    /// Explicit conversions may use a frame rate. Script arithmetic never
    /// implicitly crosses the frame/time boundary or rounds a fractional frame.
    pub fn convert(&self, v: &Value, to: Unit) -> Result<Value> {
        let from = v.unit().ok_or(Reason::Invalid)?;
        if from == to || to == Unit::Length && from.length() {
            return Ok(v.clone());
        }
        if !(from.compatible(to)
            || from == Unit::Frames && to.time()
            || to == Unit::Frames && from.time())
        {
            return Err(Reason::Invalid);
        }
        // Divide by the frame rate only once. Scaling by an already
        // rounded number of ms per frame can turn 500 ms at 60 Hz into
        // 29.999... and spuriously reject an exact frame count.
        if let Value::Frames(n) = v {
            let seconds = *n as f64 / factor(self.frames_per_second)?;
            return from_float(
                to,
                if to == Unit::Ms {
                    seconds * 1000.
                } else {
                    seconds
                },
            );
        }
        if to == Unit::Frames {
            let y = v.magnitude()? * factor(self.frames_per_second)?
                / if from == Unit::Ms { 1000. } else { 1. };
            if !(-9223372036854775808.0..9223372036854775808.0).contains(&y) || y.fract() != 0.0 {
                return Err(Reason::Invalid);
            }
            Ok(Value::Frames(y as i64))
        } else {
            from_float(to, v.magnitude()? * self.scale(from)? / self.scale(to)?)
        }
    }
}

impl Vm {
    /// What [`Op::Inside`](hidl_compiler::mir::Op::Inside) says.
    pub(super) fn is_inside(&self, value: &Value, [first, last]: [&Value; 2], takes_last: bool) -> bool {
        let fits = |op: Binary, end: &Value| {
            // `1.65` in an `f32` is another number than in a `float`, and somebody who writes both means the same.
            let end = match (value, end) {
                (Value::F32(_), Value::F64(end)) => &Value::F32(*end as f32),
                _ => end,
            };
            match self.binary(op, value, end) {
                Ok(Value::Bool(true)) | Err(_) => true,
                Ok(_) => op != Binary::Lt && self.is_near(value, end),
            }
        };
        fits(Binary::Ge, first) && fits(if takes_last { Binary::Le } else { Binary::Lt }, last)
    }

    /// Whether two floats differ by a millionth at the most.
    fn is_near(&self, a: &Value, b: &Value) -> bool {
        if matches!((a, b), (Value::Int(_), Value::Int(_)) | (Value::Frames(_), _) | (_, Value::Frames(_))) {
            return false;
        }
        let b = match a.unit().filter(|unit| b.unit() != Some(*unit)) {
            Some(unit) => self.unit_context.convert(b, unit),
            None => Ok(b.clone()),
        };
        let (Ok(a), Ok(b)) = (a.magnitude(), b.and_then(|b| b.magnitude())) else { return false };
        (a - b).abs() <= b.abs().max(1.0) * 1e-6
    }

    pub(super) fn binary(&self, op: Binary, a: &Value, b: &Value) -> Result<Value> {
        use Binary::*;
        let (left, right) = (a.unit(), b.unit());
        if left.is_none() && right.is_none() {
            return math::binary(op, a, b, self.limits.heap_bytes);
        }
        if matches!(op, Eq | Ne) && (left.is_none() || right.is_none()) {
            return Ok(Value::Bool(op == Ne));
        }
        if let (Some(x), Some(y)) = (left, right)
            && !x.compatible(y)
        {
            return Err(Reason::Invalid);
        }
        if left == Some(Unit::Frames) || right == Some(Unit::Frames) {
            let (x, y) = match (a, b) {
                (Value::Frames(x), Value::Frames(y)) if op == Div => {
                    return math::binary(op, &Value::F64(*x as f64), &Value::F64(*y as f64), 0);
                }
                (Value::Frames(x), Value::Frames(y))
                    if op.comparison() || matches!(op, Add | Sub | Rem) =>
                {
                    (*x, *y)
                }
                (Value::Int(x), Value::Frames(y)) if op == Mul => (*x, *y),
                (Value::Frames(x), Value::Int(y)) if matches!(op, Mul | Div) => (*x, *y),
                _ => return Err(Reason::Invalid),
            };
            return match math::binary(op, &Value::Int(x), &Value::Int(y), 0)? {
                Value::Int(n) => Ok(Value::Frames(n)),
                v => Ok(v),
            };
        }
        let u = left.or(right).ok_or(Reason::Invalid)?;
        let (x, y) = match (left, right) {
            (Some(l), Some(r)) if op.comparison() || matches!(op, Add | Sub | Div | Rem) => {
                let target = if (op.comparison() || op == Div) && l != r {
                    if l.time() { Unit::Ms } else { Unit::Px }
                } else {
                    l
                };
                (
                    self.unit_context.convert(a, target)?.magnitude()?,
                    self.unit_context.convert(b, target)?.magnitude()?,
                )
            }
            (Some(_), None) if matches!(op, Mul | Div) => (a.magnitude()?, b.magnitude()?),
            (None, Some(_)) if op == Mul => (a.magnitude()?, b.magnitude()?),
            _ => return Err(Reason::Invalid),
        };
        let ratio = left.is_some() && right.is_some() && op == Div;
        match math::binary(op, &Value::F64(x), &Value::F64(y), 0)? {
            Value::F64(n) if !ratio => from_float(u, n),
            v => Ok(v),
        }
    }
}
