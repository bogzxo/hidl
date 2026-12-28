//! `quat`, `mat4` and the vector functions in the VM. This only takes registers
//! apart and puts results together: what each operation computes is said in
//! [`mod@reference`].
use super::{Reason, Result};
use crate::Value;
use hidl_compiler::mir::{Op, SpatialOp};
use std::rc::Rc;

/// The reference arithmetic. It is the file of `hidl-std`, which depends on
/// this crate and so cannot be called from here.
#[path = "../../../hidl-std/src/spatial.rs"]
pub mod reference;
use reference as r;

fn number(v: &Value) -> Result<f32> {
    match v {
        Value::F32(x) => Ok(*x),
        _ => Err(Reason::Invalid),
    }
}
fn vec3(v: &Value) -> Result<r::Vec3> {
    match v {
        Value::Vec3(x) => Ok(*x),
        _ => Err(Reason::Invalid),
    }
}
fn vec4(v: &Value) -> Result<&r::Vec4> {
    match v {
        Value::Vec4(x) => Ok(x),
        _ => Err(Reason::Invalid),
    }
}
fn quat(v: &Value) -> Result<r::Quat> {
    match v {
        Value::Quat(x) => Ok(**x),
        _ => Err(Reason::Invalid),
    }
}
fn mat4(v: &Value) -> Result<&r::Mat4> {
    match v {
        Value::Mat4(x) => Ok(x),
        _ => Err(Reason::Invalid),
    }
}
fn new_quat(q: r::Quat) -> Value {
    Value::Quat(Rc::new(q))
}
fn new_mat4(m: r::Mat4) -> Value {
    Value::Mat4(Rc::new(m))
}

/// `q * q`, `q * vec3`, `m * m` and `m * vec4` of values without a static type.
pub(super) fn product(a: &Value, b: &Value) -> Result<Value> {
    Ok(match (a, b) {
        (Value::Quat(a), Value::Quat(b)) => new_quat(r::quat_mul(**a, **b)),
        (Value::Quat(q), Value::Vec3(v)) => Value::Vec3(r::quat_rotate(**q, *v)),
        (Value::Mat4(a), Value::Mat4(b)) => new_mat4(r::mat4_mul(a, b)),
        (Value::Mat4(m), Value::Vec4(v)) => Value::Vec4(Rc::new(r::mat4_mul_vec4(m, **v))),
        _ => return Err(Reason::Invalid),
    })
}

pub(super) fn quat_member(q: &r::Quat, name: &str) -> Result<Value> {
    Ok(match name {
        "x" => Value::F32(q[0]),
        "y" => Value::F32(q[1]),
        "z" => Value::F32(q[2]),
        "w" => Value::F32(q[3]),
        "euler" => Value::Vec3(r::quat_to_euler(*q)),
        _ => return Err(Reason::Member(name.into())),
    })
}

/// `Op::Quat` from its lanes and `Op::Mat4` from its columns.
pub(super) fn construct<'a>(
    op: &Op,
    count: usize,
    get: impl Fn(usize) -> &'a Value,
) -> Result<Value> {
    if count != 4 {
        return Err(Reason::Invalid);
    }
    if *op == Op::Quat {
        let mut lanes = [0.0; 4];
        for (i, lane) in lanes.iter_mut().enumerate() {
            *lane = number(get(i))?;
        }
        return Ok(new_quat(lanes));
    }
    let mut columns = [[0.0; 4]; 4];
    for (i, column) in columns.iter_mut().enumerate() {
        *column = *vec4(get(i))?;
    }
    Ok(new_mat4(r::mat4_from_columns(columns)))
}

/// The operands were checked when the module was, unless they are dynamic.
pub(super) fn eval<'a>(
    op: SpatialOp,
    count: usize,
    get: impl Fn(usize) -> &'a Value,
) -> Result<Value> {
    use SpatialOp as S;
    use Value::{F32, Mat4, Quat, Vec2, Vec3, Vec4};
    let expected = match op {
        S::ToEuler | S::FromEuler | S::Transpose | S::Inverse | S::Normalize | S::Length => 1,
        S::Slerp | S::Nlerp | S::RotateToward | S::LookAt | S::Trs | S::Perspective => 3,
        _ => 2,
    };
    if count != expected {
        return Err(Reason::Invalid);
    }
    let a = get(0);
    Ok(match op {
        S::QuatMul | S::QuatRotate | S::Mat4Mul | S::Mat4MulVec4 => product(a, get(1))?,
        S::Slerp => new_quat(r::slerp(quat(a)?, quat(get(1))?, number(get(2))?)),
        S::Nlerp => new_quat(r::nlerp(quat(a)?, quat(get(1))?, number(get(2))?)),
        S::RotateToward => new_quat(r::rotate_toward(quat(a)?, quat(get(1))?, number(get(2))?)),
        S::AxisAngle => new_quat(r::quat_axis_angle(vec3(a)?, number(get(1))?)),
        S::LookAt => new_quat(r::quat_look_at(vec3(a)?, vec3(get(1))?, vec3(get(2))?)),
        S::FromEuler => new_quat(r::quat_from_euler(vec3(a)?)),
        S::ToEuler => Vec3(r::quat_to_euler(quat(a)?)),
        S::TransformPoint => Vec3(r::transform_point(mat4(a)?, vec3(get(1))?)),
        S::TransformVector => Vec3(r::transform_vector(mat4(a)?, vec3(get(1))?)),
        S::Transpose => new_mat4(r::transpose(mat4(a)?)),
        S::Trs => new_mat4(r::mat4_trs(vec3(a)?, quat(get(1))?, vec3(get(2))?)),
        S::Perspective => new_mat4(r::mat4_perspective(
            number(a)?,
            number(get(1))?,
            number(get(2))?,
        )),
        S::Inverse => match a {
            Quat(q) => new_quat(r::quat_inverse(**q)),
            Mat4(m) => new_mat4(r::mat4_inverse(m)),
            _ => return Err(Reason::Invalid),
        },
        S::Normalize => match a {
            Vec2(v) => Vec2(r::normalize(*v)),
            Vec3(v) => Vec3(r::normalize(*v)),
            Vec4(v) => Vec4(Rc::new(r::normalize(**v))),
            Quat(q) => new_quat(r::quat_normalize(**q)),
            _ => return Err(Reason::Invalid),
        },
        S::Dot => F32(match (a, get(1)) {
            (Vec2(a), Vec2(b)) => r::dot(*a, *b),
            (Vec3(a), Vec3(b)) => r::dot(*a, *b),
            (Vec4(a), Vec4(b)) | (Quat(a), Quat(b)) => r::dot(**a, **b),
            _ => return Err(Reason::Invalid),
        }),
        S::Cross => match (a, get(1)) {
            (Vec3(a), Vec3(b)) => Vec3(r::cross(*a, *b)),
            (Vec2(a), Vec2(b)) => F32(r::cross2(*a, *b)),
            _ => return Err(Reason::Invalid),
        },
        S::Length => F32(match a {
            Vec2(v) => r::length(*v),
            Vec3(v) => r::length(*v),
            Vec4(v) => r::length(**v),
            _ => return Err(Reason::Invalid),
        }),
        S::Distance => F32(match (a, get(1)) {
            (Vec2(a), Vec2(b)) => r::distance(*a, *b),
            (Vec3(a), Vec3(b)) => r::distance(*a, *b),
            (Vec4(a), Vec4(b)) => r::distance(**a, **b),
            _ => return Err(Reason::Invalid),
        }),
    })
}
