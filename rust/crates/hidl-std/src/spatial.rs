//! The meaning of every `quat` and `mat4` operation, and of the vector
//! functions that go with them, down to the last bit.
//!
//! Scripts must replay exactly, so this arithmetic is part of the language and
//! this file is its reference. The VM runs these functions as they stand
//! (`hidl-runtime` compiles this same file, because it cannot depend on
//! `hidl-std`), and compiled code must give the same bits.
//!
//! - Lanes are `f32`. Every intermediate result is rounded to `f32`.
//! - Sums run left to right in the order written. Nothing is fused into a
//!   multiply-add, and no sum starts from an extra zero.
//! - Sines, cosines and their inverses come from the pinned `libm` with soft
//!   floats. Square roots and divisions are correctly rounded everywhere.
//! - A result lane that is NaN is the canonical NaN.
//!
//! The space is right-handed with Y up and -Z forward. Angles are degrees.
//! Matrices are column-major and multiply column vectors.
//!
//! The file uses nothing but `libm`, so that both crates can compile it.

pub type Vec3 = [f32; 3];
pub type Vec4 = [f32; 4];
/// `x, y, z, w`. A rotation has unit length.
pub type Quat = [f32; 4];
/// Four columns, one after the other.
pub type Mat4 = [f32; 16];

pub const QUAT_IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];
pub const MAT4_IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];
/// Where `slerp` turns into `nlerp`.
pub const SLERP_LIMIT: f32 = 0.9995;
/// π / 180, rounded once: 0.017453292.
pub const RADIANS: f32 = f32::from_bits(0x3c8e_fa35);
/// 180 / π, rounded once: 57.29578.
pub const DEGREES: f32 = f32::from_bits(0x4265_2ee1);
/// Below this cosine of the pitch, yaw and roll turn about the same axis and
/// `quat_to_euler` gives the whole turn to the yaw.
pub const POLE: f32 = 1.0e-6;

/// The form a lane is stored in. It tests the bits: an optimiser may treat all
/// NaNs as equal and drop a test with `is_nan`.
#[inline]
fn stored(x: f32) -> f32 {
    let bits = x.to_bits();
    f32::from_bits(if bits << 1 > 0xff00_0000 {
        0x7fc0_0000
    } else {
        bits
    })
}
#[inline]
fn all<const N: usize>(v: [f32; N]) -> [f32; N] {
    v.map(stored)
}
#[inline]
fn negate(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], -q[3]]
}
#[inline]
fn xyz(v: [f32; 4]) -> Vec3 {
    [v[0], v[1], v[2]]
}

// ---- Vectors of two to four lanes, and the lanes of a `quat` ----

/// `((a0·b0 + a1·b1) + a2·b2) + a3·b3`, as far as there are lanes.
#[inline]
pub fn dot<const N: usize>(a: [f32; N], b: [f32; N]) -> f32 {
    let mut sum = a[0] * b[0];
    for i in 1..N {
        sum += a[i] * b[i];
    }
    stored(sum)
}
/// `sqrt(dot(v, v))`.
#[inline]
pub fn length<const N: usize>(v: [f32; N]) -> f32 {
    stored(dot(v, v).sqrt())
}
/// `length(a - b)`.
#[inline]
pub fn distance<const N: usize>(a: [f32; N], b: [f32; N]) -> f32 {
    length::<N>(std::array::from_fn(|i| a[i] - b[i]))
}
/// `v · (1 / length(v))`, or `fallback` where that factor is not a positive
/// finite number: for a zero vector, for one so long that its length is
/// infinite, and for one with a NaN lane.
#[inline]
fn unit<const N: usize>(v: [f32; N], fallback: [f32; N]) -> [f32; N] {
    let factor = 1.0 / length(v);
    if factor > 0.0 && factor < f32::INFINITY {
        all(v.map(|x| x * factor))
    } else {
        fallback
    }
}
/// A vector of length one, or zero for the zero vector.
#[inline]
pub fn normalize<const N: usize>(v: [f32; N]) -> [f32; N] {
    unit(v, [0.0; N])
}
/// `(a.y·b.z - a.z·b.y, a.z·b.x - a.x·b.z, a.x·b.y - a.y·b.x)`.
#[inline]
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    all([
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ])
}
/// The Z lane of the cross product of two vectors in the XY plane.
#[inline]
pub fn cross2(a: [f32; 2], b: [f32; 2]) -> f32 {
    stored(a[0] * b[1] - a[1] * b[0])
}

// ---- Rotations ----

/// The rotation `b` followed by the rotation `a`.
///
/// `((a.w·b + a.x·b.wzyx·(+,-,+,-)) + a.y·b.zwxy·(+,+,-,-)) + a.z·b.yxwz·(-,+,+,-)`.
#[inline]
pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    all([
        ((aw * bx + ax * bw) + ay * bz) - az * by,
        ((aw * by - ax * bz) + ay * bw) + az * bx,
        ((aw * bz + ax * by) - ay * bx) + az * bw,
        ((aw * bw - ax * bx) - ay * by) - az * bz,
    ])
}
/// `t = 2·cross(q.xyz, v)`, then `(v + q.w·t) + cross(q.xyz, t)`.
#[inline]
pub fn quat_rotate(q: Quat, v: Vec3) -> Vec3 {
    let axis = xyz(q);
    let t = cross(axis, v).map(|x| 2.0 * x);
    let u = cross(axis, t);
    all(std::array::from_fn(|i| (v[i] + q[3] * t[i]) + u[i]))
}
/// The opposite rotation: the conjugate, which is the inverse of a unit `quat`.
#[inline]
pub fn quat_inverse(q: Quat) -> Quat {
    all([-q[0], -q[1], -q[2], q[3]])
}
/// A unit `quat`, or the identity for the zero one.
#[inline]
pub fn quat_normalize(q: Quat) -> Quat {
    unit(q, QUAT_IDENTITY)
}
/// `normalize(a·(1 - t) + b·t)`, with `b` negated first when that is nearer.
#[inline]
pub fn nlerp(a: Quat, b: Quat, t: f32) -> Quat {
    let b = if dot(a, b) < 0.0 { negate(b) } else { b };
    let rest = 1.0 - t;
    quat_normalize(std::array::from_fn(|i| a[i] * rest + b[i] * t))
}
/// `(a·sin(θ·(1 - t)) + b·sin(θ·t))·(1 / sin θ)`, where `θ = acos(dot(a, b))`
/// and `b` is negated first when that is nearer. `nlerp` when the dot product
/// passes 0.9995.
#[inline]
pub fn slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let mut near = dot(a, b);
    let mut b = b;
    if near < 0.0 {
        near = -near;
        b = negate(b);
    }
    if near > SLERP_LIMIT {
        return nlerp(a, b, t);
    }
    let angle = libm::acosf(near);
    let from = libm::sinf(angle * (1.0 - t));
    let to = libm::sinf(angle * t);
    let scale = 1.0 / libm::sinf(angle);
    all(std::array::from_fn(|i| (a[i] * from + b[i] * to) * scale))
}
/// `a` turned towards `b` by at most `max_degrees`. It arrives at `b` exactly,
/// and stays at `a` when `max_degrees` is not positive.
#[inline]
pub fn rotate_toward(a: Quat, b: Quat, max_degrees: f32) -> Quat {
    let step = max_degrees * RADIANS;
    if step <= 0.0 || step.is_nan() {
        return all(a);
    }
    // The angle from the sine and the cosine: `acos` alone cannot tell small
    // angles from zero.
    let turn = quat_mul(quat_inverse(a), b);
    let angle = 2.0 * libm::atan2f(length(xyz(turn)), turn[3].abs());
    if angle <= step {
        return all(b);
    }
    slerp(a, b, step / angle)
}
/// The sine and cosine of half an angle in degrees.
#[inline]
fn half(degrees: f32) -> (f32, f32) {
    let angle = (degrees * RADIANS) * 0.5;
    (libm::sinf(angle), libm::cosf(angle))
}
/// A turn about `axis`, which need not have length one. The identity for a
/// zero axis.
#[inline]
pub fn quat_axis_angle(axis: Vec3, degrees: f32) -> Quat {
    let axis = normalize(axis);
    if axis == [0.0; 3] {
        return QUAT_IDENTITY;
    }
    let (sin, cos) = half(degrees);
    all([axis[0] * sin, axis[1] * sin, axis[2] * sin, cos])
}
/// `(pitch, yaw, roll)` in degrees, about X, Y and Z: the product
/// `yaw * pitch * roll`.
#[inline]
pub fn quat_from_euler(degrees: Vec3) -> Quat {
    let (sx, cx) = half(degrees[0]);
    let (sy, cy) = half(degrees[1]);
    let (sz, cz) = half(degrees[2]);
    all([
        (cy * sx) * cz + (sy * cx) * sz,
        (sy * cx) * cz - (cy * sx) * sz,
        (cy * cx) * sz - (sy * sx) * cz,
        (cy * cx) * cz + (sy * sx) * sz,
    ])
}
/// The `(pitch, yaw, roll)` in degrees that `quat_from_euler` turns back into
/// this rotation. The pitch is in -90 to 90. Looking straight up or down, the
/// roll is zero.
#[inline]
pub fn quat_to_euler(q: Quat) -> Vec3 {
    let [cx, cy, cz] = axes(q);
    let level = (cz[0] * cz[0] + cz[2] * cz[2]).sqrt();
    let pitch = libm::atan2f(-cz[1], level);
    let (yaw, roll) = if level < POLE {
        (libm::atan2f(-cx[2], cx[0]), 0.0)
    } else {
        // The roll is what is left after this yaw, so that an error in the one
        // makes up for the other's when the view is nearly vertical.
        let sin = cz[0] * cy[2] - cz[2] * cy[0];
        let cos = cz[2] * cx[0] - cz[0] * cx[2];
        (libm::atan2f(cz[0], cz[2]), libm::atan2f(sin, cos))
    };
    all([pitch * DEGREES, yaw * DEGREES, roll * DEGREES])
}
/// The rotation whose forward axis (-Z) points from `from` to `to` and whose Y
/// axis is as near to `up` as that allows. The identity when the points are
/// equal.
#[inline]
pub fn quat_look_at(from: Vec3, to: Vec3, up: Vec3) -> Quat {
    let forward = normalize(std::array::from_fn(|i| to[i] - from[i]));
    if forward == [0.0; 3] {
        return QUAT_IDENTITY;
    }
    // Along `up` any roll fits. Keep the one that a pitch from -Z leads to.
    let behind = if forward[1] < 0.0 { -1.0 } else { 1.0 };
    let mut right = [0.0; 3];
    for up in [up, [0.0, 0.0, behind], [0.0, 1.0, 0.0]] {
        right = normalize(cross(forward, up));
        if right != [0.0; 3] {
            break;
        }
    }
    let up = cross(right, forward);
    from_axes(right, up, forward.map(|x| -x))
}

/// The three axes of a rotation: the columns of its matrix.
#[inline]
fn axes(q: Quat) -> [Vec3; 3] {
    let [x, y, z, w] = q;
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz) = (x * x2, x * y2, x * z2);
    let (yy, yz, zz) = (y * y2, y * z2, z * z2);
    let (wx, wy, wz) = (w * x2, w * y2, w * z2);
    [
        [1.0 - (yy + zz), xy + wz, xz - wy],
        [xy - wz, 1.0 - (xx + zz), yz + wx],
        [xz + wy, yz - wx, 1.0 - (xx + yy)],
    ]
}
/// The rotation with these axes, taken from the largest of its four lanes.
#[inline]
fn from_axes(x: Vec3, y: Vec3, z: Vec3) -> Quat {
    let [m00, m01, m02] = x;
    let [m10, m11, m12] = y;
    let [m20, m21, m22] = z;
    all(if m22 <= 0.0 {
        let difference = m11 - m00;
        let rest = 1.0 - m22;
        if difference <= 0.0 {
            let square = rest - difference;
            let k = 0.5 / square.sqrt();
            [square * k, (m01 + m10) * k, (m02 + m20) * k, (m12 - m21) * k]
        } else {
            let square = rest + difference;
            let k = 0.5 / square.sqrt();
            [(m01 + m10) * k, square * k, (m12 + m21) * k, (m20 - m02) * k]
        }
    } else {
        let sum = m11 + m00;
        let rest = 1.0 + m22;
        if sum <= 0.0 {
            let square = rest - sum;
            let k = 0.5 / square.sqrt();
            [(m02 + m20) * k, (m12 + m21) * k, square * k, (m01 - m10) * k]
        } else {
            let square = rest + sum;
            let k = 0.5 / square.sqrt();
            [(m12 - m21) * k, (m20 - m02) * k, (m01 - m10) * k, square * k]
        }
    })
}

// ---- Matrices ----

#[inline]
pub fn column(m: &Mat4, i: usize) -> Vec4 {
    [m[4 * i], m[4 * i + 1], m[4 * i + 2], m[4 * i + 3]]
}
#[inline]
pub fn mat4_from_columns(c: [Vec4; 4]) -> Mat4 {
    std::array::from_fn(|i| c[i / 4][i % 4])
}
/// `((c0·v.x + c1·v.y) + c2·v.z) + c3·v.w`.
#[inline]
pub fn mat4_mul_vec4(m: &Mat4, v: Vec4) -> Vec4 {
    all(std::array::from_fn(|i| {
        ((m[i] * v[0] + m[4 + i] * v[1]) + m[8 + i] * v[2]) + m[12 + i] * v[3]
    }))
}
/// `a` times each column of `b`.
#[inline]
pub fn mat4_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    mat4_from_columns(std::array::from_fn(|i| mat4_mul_vec4(a, column(b, i))))
}
/// `((c0·v.x + c1·v.y) + c2·v.z) + c3`, without a division by `w`.
#[inline]
pub fn transform_point(m: &Mat4, v: Vec3) -> Vec3 {
    all(std::array::from_fn(|i| {
        ((m[i] * v[0] + m[4 + i] * v[1]) + m[8 + i] * v[2]) + m[12 + i]
    }))
}
/// `(c0·v.x + c1·v.y) + c2·v.z`.
#[inline]
pub fn transform_vector(m: &Mat4, v: Vec3) -> Vec3 {
    all(std::array::from_fn(|i| {
        (m[i] * v[0] + m[4 + i] * v[1]) + m[8 + i] * v[2]
    }))
}
#[inline]
pub fn transpose(m: &Mat4) -> Mat4 {
    std::array::from_fn(|i| m[(i % 4) * 4 + i / 4])
}
/// Scale first, then rotate, then move.
#[inline]
pub fn mat4_trs(at: Vec3, orientation: Quat, scale: Vec3) -> Mat4 {
    let axes = axes(orientation);
    let axis = |i: usize| {
        let [x, y, z] = axes[i];
        [x * scale[i], y * scale[i], z * scale[i], 0.0]
    };
    mat4_from_columns([axis(0), axis(1), axis(2), [at[0], at[1], at[2], 1.0]]).map(stored)
}
/// A view into -Z with infinite reversed depth: one at `near`, zero at
/// infinity. `fov` is the whole vertical angle in degrees, `aspect` is width
/// over height.
#[inline]
pub fn mat4_perspective(fov: f32, aspect: f32, near: f32) -> Mat4 {
    let (sin, cos) = half(fov);
    let f = cos / sin;
    let mut m = [0.0; 16];
    m[0] = f / aspect;
    m[5] = f;
    m[11] = -1.0;
    m[14] = near;
    all(m)
}
/// The cofactors of `m` times one over its determinant. The lanes are not
/// finite when `m` has no inverse.
#[inline]
pub fn mat4_inverse(m: &Mat4) -> Mat4 {
    let [
        m00, m01, m02, m03, //
        m10, m11, m12, m13, //
        m20, m21, m22, m23, //
        m30, m31, m32, m33,
    ] = *m;
    // Each row holds the 2x2 determinants of one pair of lanes, for columns
    // (2,3), (2,3), (1,3) and (1,2).
    let pairs = |a: [f32; 3], b: [f32; 3]| {
        let of = |i: usize, j: usize| a[i] * b[j] - a[j] * b[i];
        [of(1, 2), of(1, 2), of(0, 2), of(0, 1)]
    };
    let (x, y, z, w) = (
        [m10, m20, m30],
        [m11, m21, m31],
        [m12, m22, m32],
        [m13, m23, m33],
    );
    let zw = pairs(z, w);
    let yw = pairs(y, w);
    let yz = pairs(y, z);
    let xw = pairs(x, w);
    let xz = pairs(x, z);
    let xy = pairs(x, y);
    let v0 = [m10, m00, m00, m00];
    let v1 = [m11, m01, m01, m01];
    let v2 = [m12, m02, m02, m02];
    let v3 = [m13, m03, m03, m03];
    let sum = |a: Vec4, fa: Vec4, b: Vec4, fb: Vec4, c: Vec4, fc: Vec4, odd: usize| -> Vec4 {
        std::array::from_fn(|i| {
            let x = (a[i] * fa[i] - b[i] * fb[i]) + c[i] * fc[i];
            if i % 2 == odd { -x } else { x }
        })
    };
    let c0 = sum(v1, zw, v2, yw, v3, yz, 1);
    let c1 = sum(v0, zw, v2, xw, v3, xz, 0);
    let c2 = sum(v0, yw, v1, xw, v3, xy, 1);
    let c3 = sum(v0, yz, v1, xz, v2, xy, 0);
    let determinant = ((m00 * c0[0] + m01 * c1[0]) + m02 * c2[0]) + m03 * c3[0];
    let scale = 1.0 / determinant;
    mat4_from_columns([c0, c1, c2, c3]).map(|x| stored(x * scale))
}
