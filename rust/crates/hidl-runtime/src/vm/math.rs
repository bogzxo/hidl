use super::{Reason, Result};
use crate::Value;
use hidl_compiler::mir::Binary;
use std::cmp::Ordering;

pub(super) fn lane(v: &Value) -> Result<f32> {
    match v {
        Value::F32(n) => Ok(*n),
        Value::Int(n) => Ok(*n as f32),
        Value::F64(n) => Ok(crate::value::narrow(*n)),
        _ => Err(Reason::Invalid),
    }
}
pub(super) fn vector(v: &[f32]) -> Result<Value> {
    match *v {
        [a, b] => Ok(Value::Vec2([a, b])),
        [a, b, c] => Ok(Value::Vec3([a, b, c])),
        [a, b, c, d] => Ok(Value::Vec4([a, b, c, d].into())),
        _ => Err(Reason::Invalid),
    }
}

// Avoid rounding the integer first. The upper bound is exclusive, since
// i64::MAX as f64 is already 2^63 and Rust float casts saturate.
fn int_float(i: i64, f: f64) -> Option<Ordering> {
    if f.is_nan() {
        return None;
    }
    if f >= 9223372036854775808.0 {
        return Some(Ordering::Less);
    }
    if f < -9223372036854775808.0 {
        return Some(Ordering::Greater);
    }
    let integral = f as i64;
    match i.cmp(&integral) {
        Ordering::Equal => (integral as f64).partial_cmp(&f),
        order => Some(order),
    }
}

pub(super) fn binary(op: Binary, l: &Value, r: &Value, max_text: usize) -> Result<Value> {
    use Binary::*;
    use Value::*;
    if op.comparison() {
        let ord = match (l, r) {
            (Int(a), Int(b)) => Some(a.cmp(b)),
            (F32(a), F32(b)) => a.partial_cmp(b),
            (F64(a), F64(b)) => a.partial_cmp(b),
            (F32(a), F64(b)) => (*a as f64).partial_cmp(b),
            (F64(a), F32(b)) => a.partial_cmp(&(*b as f64)),
            (Int(a), F32(b)) => int_float(*a, *b as f64),
            (Int(a), F64(b)) => int_float(*a, *b),
            (F32(a), Int(b)) => int_float(*b, *a as f64).map(Ordering::reverse),
            (F64(a), Int(b)) => int_float(*b, *a).map(Ordering::reverse),
            (Text(a), Text(b)) => Some(a.cmp(b)),
            _ if matches!(op, Eq | Ne) => return Ok(Bool((l == r) == (op == Eq))),
            _ => return Err(Reason::Invalid),
        };
        return Ok(Bool(match op {
            Eq => ord == Some(Ordering::Equal),
            Ne => ord != Some(Ordering::Equal),
            Lt => ord == Some(Ordering::Less),
            Gt => ord == Some(Ordering::Greater),
            Le => ord.is_some_and(Ordering::is_le),
            Ge => ord.is_some_and(Ordering::is_ge),
            _ => return Err(Reason::Invalid),
        }));
    }
    macro_rules! ieee {
        ($a:expr,$b:expr,$canonical:path) => {{
            let v = match op {
                Add => $a + $b,
                Sub => $a - $b,
                Mul => $a * $b,
                Div => $a / $b,
                Rem => $a % $b,
                _ => return Err(Reason::Invalid),
            };
            $canonical(v)
        }};
    }
    if let Some(a) = l.lanes() {
        let mut result = [0.; 4];
        for (i, &x) in a.iter().enumerate() {
            let y = match op {
                Add | Sub => r
                    .lanes()
                    .filter(|v| v.len() == a.len())
                    .ok_or(Reason::Invalid)?[i],
                Mul | Div => match r.lanes() {
                    Some(v) => *v
                        .get(i)
                        .filter(|_| v.len() == a.len())
                        .ok_or(Reason::Invalid)?,
                    None => lane(r)?,
                },
                _ => return Err(Reason::Invalid),
            };
            result[i] = ieee!(x, y, crate::canonical_f32);
        }
        return vector(&result[..a.len()]);
    }
    if matches!(op, Mul | Div)
        && let (Ok(x), Some(b)) = (lane(l), r.lanes())
    {
        let mut result = [0.; 4];
        for (result, &y) in result.iter_mut().zip(b) {
            *result = ieee!(x, y, crate::canonical_f32);
        }
        return vector(&result[..b.len()]);
    }
    Ok(match (l, r) {
        (Int(a), Int(b)) => Int(op.integer(*a, *b).map_err(|_| Reason::Zero(*a, *b))?),
        (F32(a), F32(b)) => F32(ieee!(*a, *b, crate::canonical_f32)),
        (F64(a), F64(b)) => F64(ieee!(*a, *b, crate::canonical_f64)),
        (F32(a), F64(b)) => F32(ieee!(*a, *b as f32, crate::canonical_f32)),
        (F64(a), F32(b)) => F32(ieee!(*a as f32, *b, crate::canonical_f32)),
        (F32(a), Int(b)) => F32(ieee!(*a, *b as f32, crate::canonical_f32)),
        (Int(a), F32(b)) => F32(ieee!(*a as f32, *b, crate::canonical_f32)),
        (F64(a), Int(b)) => F64(ieee!(*a, *b as f64, crate::canonical_f64)),
        (Int(a), F64(b)) => F64(ieee!(*a as f64, *b, crate::canonical_f64)),
        (Text(a), Text(b)) if op == Add => {
            if a.as_str().len().saturating_add(b.as_str().len()) > max_text {
                return Err(Reason::Heap);
            }
            Text(format!("{a}{b}").into())
        }
        _ if op == Mul => return super::spatial::product(l, r),
        _ => return Err(Reason::Invalid),
    })
}
pub(super) fn format(heap: &crate::Heap, v: &Value) -> Result<Value> {
    use Value::*;
    Ok(Text(
        match v {
            Int(x) => x.to_string(),
            Bool(x) => x.to_string(),
            Null => "null".to_owned(),
            F32(x) if x.is_infinite() => if x.is_sign_negative() {
                "-Infinity"
            } else {
                "Infinity"
            }
            .to_owned(),
            F64(x) if x.is_infinite() => if x.is_sign_negative() {
                "-Infinity"
            } else {
                "Infinity"
            }
            .to_owned(),
            F32(x) => x.to_string(),
            F64(x) => x.to_string(),
            Text(x) | Motion(x) => return Ok(Text(x.clone())),
            value if value.unit().is_some() => value.measure_text().ok_or(Reason::Invalid)?,
            value => heap.show(value),
        }
        .into(),
    ))
}
