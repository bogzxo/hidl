//! `quat`, `mat4` and the vector functions: the reference arithmetic of
//! `hidl_std::spatial` against glam and against what each operation means, and
//! the VM against the reference, bit for bit.
use hidl_compiler::{Module, Profile, compile, mir::SpatialOp};
use hidl_runtime::{TaskStatus, Trap, Value, Vm};
use hidl_std::spatial::{self as s, Mat4, Quat, Vec3, Vec4};
use std::{rc::Rc, time::Duration};

/// The formulas of glam 0.34.3 (`src/f32/scalar`), for the operations where the
/// reference does the same arithmetic. glam is not a dependency of HIDL, so they
/// are written out here, in glam's own order of terms.
mod glam {
    pub type V4 = [f32; 4];
    pub type M = [V4; 4];

    fn mul(v: V4, k: f32) -> V4 {
        [v[0] * k, v[1] * k, v[2] * k, v[3] * k]
    }
    fn times(a: V4, b: V4) -> V4 {
        [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
    }
    fn add(a: V4, b: V4) -> V4 {
        [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
    }
    fn sub(a: V4, b: V4) -> V4 {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]]
    }
    pub fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] * b[0]) + (a[1] * b[1])
    }
    pub fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
        (a[0] * b[0]) + (a[1] * b[1]) + (a[2] * b[2])
    }
    pub fn dot4(a: V4, b: V4) -> f32 {
        (a[0] * b[0]) + (a[1] * b[1]) + (a[2] * b[2]) + (a[3] * b[3])
    }
    pub fn perp_dot(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] * b[1]) - (a[1] * b[0])
    }
    pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [
            a[1] * b[2] - b[1] * a[2],
            a[2] * b[0] - b[2] * a[0],
            a[0] * b[1] - b[0] * a[1],
        ]
    }
    pub fn distance3(a: [f32; 3], b: [f32; 3]) -> f32 {
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        dot3(d, d).sqrt()
    }
    pub fn normalize3(v: [f32; 3]) -> [f32; 3] {
        let recip = dot3(v, v).sqrt().recip();
        [v[0] * recip, v[1] * recip, v[2] * recip]
    }
    pub fn normalize4(v: V4) -> V4 {
        mul(v, dot4(v, v).sqrt().recip())
    }
    pub fn quat_mul(a: V4, b: V4) -> V4 {
        let [x0, y0, z0, w0] = a;
        let [x1, y1, z1, w1] = b;
        [
            w0 * x1 + x0 * w1 + y0 * z1 - z0 * y1,
            w0 * y1 - x0 * z1 + y0 * w1 + z0 * x1,
            w0 * z1 + x0 * y1 - y0 * x1 + z0 * w1,
            w0 * w1 - x0 * x1 - y0 * y1 - z0 * z1,
        ]
    }
    pub fn quat_lerp(a: V4, end: V4, s: f32) -> V4 {
        let bias = if dot4(a, end) >= 0.0 { 1.0 } else { -1.0 };
        normalize4(add(mul(a, 1.0 - s), mul(mul(end, bias), s)))
    }
    pub fn mul_vec4(m: M, v: V4) -> V4 {
        let mut res = mul(m[0], v[0]);
        res = add(res, mul(m[1], v[1]));
        res = add(res, mul(m[2], v[2]));
        add(res, mul(m[3], v[3]))
    }
    pub fn mul_mat4(a: M, b: M) -> M {
        b.map(|column| mul_vec4(a, column))
    }
    pub fn transform_vector3(m: M, v: [f32; 3]) -> V4 {
        let mut res = mul(m[0], v[0]);
        res = add(mul(m[1], v[1]), res);
        add(mul(m[2], v[2]), res)
    }
    pub fn transform_point3(m: M, v: [f32; 3]) -> V4 {
        add(m[3], transform_vector3(m, v))
    }
    pub fn from_scale_rotation_translation(scale: [f32; 3], q: V4, at: [f32; 3]) -> M {
        let [x, y, z, w] = q;
        let (x2, y2, z2) = (x + x, y + y, z + z);
        let (xx, xy, xz) = (x * x2, x * y2, x * z2);
        let (yy, yz, zz) = (y * y2, y * z2, z * z2);
        let (wx, wy, wz) = (w * x2, w * y2, w * z2);
        let x_axis = [1.0 - (yy + zz), xy + wz, xz - wy, 0.0];
        let y_axis = [xy - wz, 1.0 - (xx + zz), yz + wx, 0.0];
        let z_axis = [xz + wy, yz - wx, 1.0 - (xx + yy), 0.0];
        [
            mul(x_axis, scale[0]),
            mul(y_axis, scale[1]),
            mul(z_axis, scale[2]),
            [at[0], at[1], at[2], 1.0],
        ]
    }
    pub fn inverse(m: M) -> M {
        let [m00, m01, m02, m03] = m[0];
        let [m10, m11, m12, m13] = m[1];
        let [m20, m21, m22, m23] = m[2];
        let [m30, m31, m32, m33] = m[3];
        let coef00 = m22 * m33 - m32 * m23;
        let coef02 = m12 * m33 - m32 * m13;
        let coef03 = m12 * m23 - m22 * m13;
        let coef04 = m21 * m33 - m31 * m23;
        let coef06 = m11 * m33 - m31 * m13;
        let coef07 = m11 * m23 - m21 * m13;
        let coef08 = m21 * m32 - m31 * m22;
        let coef10 = m11 * m32 - m31 * m12;
        let coef11 = m11 * m22 - m21 * m12;
        let coef12 = m20 * m33 - m30 * m23;
        let coef14 = m10 * m33 - m30 * m13;
        let coef15 = m10 * m23 - m20 * m13;
        let coef16 = m20 * m32 - m30 * m22;
        let coef18 = m10 * m32 - m30 * m12;
        let coef19 = m10 * m22 - m20 * m12;
        let coef20 = m20 * m31 - m30 * m21;
        let coef22 = m10 * m31 - m30 * m11;
        let coef23 = m10 * m21 - m20 * m11;
        let fac0 = [coef00, coef00, coef02, coef03];
        let fac1 = [coef04, coef04, coef06, coef07];
        let fac2 = [coef08, coef08, coef10, coef11];
        let fac3 = [coef12, coef12, coef14, coef15];
        let fac4 = [coef16, coef16, coef18, coef19];
        let fac5 = [coef20, coef20, coef22, coef23];
        let vec0 = [m10, m00, m00, m00];
        let vec1 = [m11, m01, m01, m01];
        let vec2 = [m12, m02, m02, m02];
        let vec3 = [m13, m03, m03, m03];
        let inv0 = add(sub(times(vec1, fac0), times(vec2, fac1)), times(vec3, fac2));
        let inv1 = add(sub(times(vec0, fac0), times(vec2, fac3)), times(vec3, fac4));
        let inv2 = add(sub(times(vec0, fac1), times(vec1, fac3)), times(vec3, fac5));
        let inv3 = add(sub(times(vec0, fac2), times(vec1, fac4)), times(vec2, fac5));
        let sign_a = [1.0, -1.0, 1.0, -1.0];
        let sign_b = [-1.0, 1.0, -1.0, 1.0];
        let inverse = [
            times(inv0, sign_a),
            times(inv1, sign_b),
            times(inv2, sign_a),
            times(inv3, sign_b),
        ];
        let col0 = [inverse[0][0], inverse[1][0], inverse[2][0], inverse[3][0]];
        let dot0 = times(m[0], col0);
        let dot1 = dot0[0] + dot0[1] + dot0[2] + dot0[3];
        inverse.map(|column| mul(column, 1.0 / dot1))
    }
}

/// SplitMix64: the same inputs on every machine and every run.
struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
    /// 0 to 1, without 1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u32 << 24) as f32
    }
    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
    /// Either sign, from 2^-10 to 2^10, every size as likely as the next.
    fn lane(&mut self) -> f32 {
        let size = (1.0 + self.unit()) * ((self.next() % 20) as f32 - 10.0).exp2();
        if self.next() & 1 == 0 { size } else { -size }
    }
    fn lanes<const N: usize>(&mut self) -> [f32; N] {
        std::array::from_fn(|_| self.lane())
    }
    fn rotation(&mut self) -> Quat {
        loop {
            let q: Quat = std::array::from_fn(|_| self.between(-1.0, 1.0));
            let square = s::dot(q, q);
            if (0.01..1.0).contains(&square) {
                return s::quat_normalize(q);
            }
        }
    }
}

/// How many `f32`s lie between two finite numbers. Both zeros are one number.
fn ulps(a: f32, b: f32) -> u32 {
    let key = |x: f32| {
        let bits = x.to_bits() as i32;
        i64::from(if bits < 0 { i32::MIN - bits } else { bits })
    };
    u32::try_from((key(a) - key(b)).abs()).unwrap()
}
fn columns(m: Mat4) -> [Vec4; 4] {
    std::array::from_fn(|i| s::column(&m, i))
}

#[test]
fn spatial_reference_matches_glam() {
    let near = |name: &str, ours: &[f32], theirs: &[f32]| {
        assert_eq!(ours.len(), theirs.len());
        for (a, b) in ours.iter().zip(theirs) {
            assert!(
                a.is_finite() && b.is_finite() && ulps(*a, *b) <= 2,
                "{name}: {ours:?} and {theirs:?}"
            );
        }
    };
    let mut random = Random(1);
    for _ in 0..100_000 {
        let (a2, b2): ([f32; 2], [f32; 2]) = (random.lanes(), random.lanes());
        let (a3, b3): (Vec3, Vec3) = (random.lanes(), random.lanes());
        let (a4, b4): (Vec4, Vec4) = (random.lanes(), random.lanes());
        let (p, q) = (random.rotation(), random.rotation());
        let (m, n): (Mat4, Mat4) = (random.lanes(), random.lanes());
        let (gm, gn) = (columns(m), columns(n));
        let t = random.unit();

        near("dot", &[s::dot(a2, b2)], &[glam::dot2(a2, b2)]);
        near("dot", &[s::dot(a3, b3)], &[glam::dot3(a3, b3)]);
        near("dot", &[s::dot(a4, b4)], &[glam::dot4(a4, b4)]);
        near("length", &[s::length(a2)], &[glam::dot2(a2, a2).sqrt()]);
        near("length", &[s::length(a3)], &[glam::dot3(a3, a3).sqrt()]);
        near("length", &[s::length(a4)], &[glam::dot4(a4, a4).sqrt()]);
        near("distance", &[s::distance(a3, b3)], &[glam::distance3(a3, b3)]);
        near("cross", &s::cross(a3, b3), &glam::cross(a3, b3));
        near("cross", &[s::cross2(a2, b2)], &[glam::perp_dot(a2, b2)]);
        near("normalize", &s::normalize(a3), &glam::normalize3(a3));
        near("normalize", &s::normalize(a4), &glam::normalize4(a4));
        near("quat normalize", &s::quat_normalize(a4), &glam::normalize4(a4));
        near("quat.mul", &s::quat_mul(p, q), &glam::quat_mul(p, q));
        near("quat inverse", &s::quat_inverse(q), &[-q[0], -q[1], -q[2], q[3]]);
        near("nlerp", &s::nlerp(p, q, t), &glam::quat_lerp(p, q, t));
        near("mat4.mul_vec4", &s::mat4_mul_vec4(&m, a4), &glam::mul_vec4(gm, a4));
        let product = glam::mul_mat4(gm, gn);
        near("mat4.mul", &s::mat4_mul(&m, &n), product.as_flattened());
        let point = glam::transform_point3(gm, a3);
        near("mat4.point", &s::transform_point(&m, a3), &point[..3]);
        let vector = glam::transform_vector3(gm, a3);
        near("mat4.vector", &s::transform_vector(&m, a3), &vector[..3]);
        let trs = glam::from_scale_rotation_translation(b3, q, a3);
        near("mat4.trs", &s::mat4_trs(a3, q, b3), trs.as_flattened());
        let inverse = glam::inverse(gm);
        near("mat4 inverse", &s::mat4_inverse(&m), inverse.as_flattened());
        for (i, x) in s::transpose(&m).iter().enumerate() {
            near("mat4.transpose", &[*x], &[gm[i % 4][i / 4]]);
        }
    }
}

#[test]
fn normalize_of_zero_is_not_nan() {
    for zero in [0.0, -0.0] {
        assert_eq!(s::normalize([zero; 2]), [0.0; 2]);
        assert_eq!(s::normalize([zero; 3]), [0.0; 3]);
        assert_eq!(s::normalize([zero; 4]), [0.0; 4]);
        assert_eq!(s::quat_normalize([zero; 4]), s::QUAT_IDENTITY);
        assert_eq!(s::quat_axis_angle([zero; 3], 90.0), s::QUAT_IDENTITY);
    }
    // Too short or too long to measure
    let (tiny, huge) = (f32::from_bits(1), f32::MAX);
    for lane in [tiny, huge, f32::INFINITY, f32::NAN] {
        assert_eq!(s::normalize([lane; 3]), [0.0; 3], "{lane}");
        assert_eq!(s::quat_normalize([lane; 4]), s::QUAT_IDENTITY, "{lane}");
    }
    let here = [1.0, 2.0, 3.0];
    assert_eq!(s::quat_look_at(here, here, [0.0, 1.0, 0.0]), s::QUAT_IDENTITY);

    let mut vm = machine(
        "func a() => normalize(vec2(0.0, 0.0)); func b() => normalize(vec3(0.0, 0.0, 0.0));\n\
         func c() => normalize(vec4(0.0, 0.0, 0.0, 0.0)); func d() => normalize(quat(0.0, 0.0, 0.0, 0.0));\n\
         func e(v) => normalize(v);",
    );
    assert_eq!(call(&mut vm, "a", &[]), Ok(Value::Vec2([0.0; 2])));
    assert_eq!(call(&mut vm, "b", &[]), Ok(Value::Vec3([0.0; 3])));
    assert_eq!(call(&mut vm, "c", &[]), Ok(vec4([0.0; 4])));
    assert_eq!(call(&mut vm, "d", &[]), Ok(quat(s::QUAT_IDENTITY)));
    assert_eq!(call(&mut vm, "e", &[quat([0.0; 4])]), Ok(quat(s::QUAT_IDENTITY)));
}

fn close(a: &[f32], b: &[f32], within: f32) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= within)
}
/// `q` and `-q` are one rotation.
fn same_turn(a: Quat, b: Quat, within: f32) -> bool {
    close(&a, &b, within) || close(&a, &b.map(|x| -x), within)
}

#[test]
fn the_space_is_right_handed_with_y_up_and_looks_along_minus_z() {
    const X: Vec3 = [1.0, 0.0, 0.0];
    const Y: Vec3 = [0.0, 1.0, 0.0];
    const Z: Vec3 = [0.0, 0.0, 1.0];
    const FORWARD: Vec3 = [0.0, 0.0, -1.0];
    let turn = |axis, v| s::quat_rotate(s::quat_axis_angle(axis, 90.0), v);
    assert!(close(&turn(X, Y), &Z, 1e-6));
    assert!(close(&turn(Y, Z), &X, 1e-6));
    assert!(close(&turn(Z, X), &Y, 1e-6));
    assert!(close(&s::cross(X, Y), &Z, 0.0));

    // Pitch up, turn left, and roll towards the left
    let rotate = |euler, v| s::quat_rotate(s::quat_from_euler(euler), v);
    assert!(close(&rotate([90.0, 0.0, 0.0], FORWARD), &Y, 1e-6));
    assert!(close(&rotate([0.0, 90.0, 0.0], FORWARD), &[-1.0, 0.0, 0.0], 1e-6));
    assert!(close(&rotate([0.0, 0.0, 90.0], Y), &[-1.0, 0.0, 0.0], 1e-6));

    // Depth is one at the near plane and falls towards zero. A point at the edge
    // of the view lands at the edge of the image.
    let view = s::mat4_perspective(90.0, 2.0, 0.5);
    let see = |at: Vec3| {
        let [x, y, z, w] = s::mat4_mul_vec4(&view, [at[0], at[1], at[2], 1.0]);
        [x / w, y / w, z / w]
    };
    assert!(close(&see([0.0, 0.0, -0.5]), &[0.0, 0.0, 1.0], 1e-6));
    assert!(close(&see([20.0, 10.0, -10.0]), &[1.0, 1.0, 0.05], 1e-6));
    assert!(see([0.0, 0.0, -1e9])[2] < 1e-8);
}

#[test]
fn every_operation_does_what_it_says() {
    let mut random = Random(2);
    for _ in 0..20_000 {
        let euler = [
            random.between(-90.0, 90.0),
            random.between(-180.0, 180.0),
            random.between(-180.0, 180.0),
        ];
        let q = s::quat_from_euler(euler);
        let [pitch, yaw, roll] = [0, 1, 2].map(|i| {
            let axis = std::array::from_fn(|lane| f32::from(u8::from(lane == i)));
            s::quat_axis_angle(axis, euler[i])
        });
        let product = s::quat_mul(s::quat_mul(yaw, pitch), roll);
        assert!(same_turn(q, product, 1e-6), "{euler:?}");
        let again = s::quat_from_euler(s::quat_to_euler(q));
        assert!(same_turn(q, again, 1e-6), "{euler:?}");

        let (a, b) = (random.rotation(), random.rotation());
        let v: Vec3 = std::array::from_fn(|_| random.between(-10.0, 10.0));
        let both = s::quat_rotate(s::quat_mul(a, b), v);
        assert!(close(&both, &s::quat_rotate(a, s::quat_rotate(b, v)), 2e-5));
        assert!(close(&s::quat_rotate(s::quat_inverse(a), s::quat_rotate(a, v)), &v, 2e-5));

        // A blend goes the short way at an even speed
        let t = random.unit();
        let angle = |a: Quat, b: Quat| {
            let turn = s::quat_mul(s::quat_inverse(a), b);
            let sine = s::length([turn[0], turn[1], turn[2]]);
            2.0 * sine.atan2(turn[3].abs()).to_degrees()
        };
        let whole = angle(a, b);
        let blend = s::slerp(a, b, t);
        assert!((angle(a, blend) - whole * t).abs() < 0.02, "{whole} {t}");
        assert!(same_turn(s::slerp(a, b, 0.0), a, 1e-6));
        assert!(same_turn(s::slerp(a, b, 1.0), b, 1e-6));
        assert!(same_turn(s::nlerp(a, b, 1.0), b, 1e-6));
        let step = random.between(0.1, 200.0);
        let stepped = s::rotate_toward(a, b, step);
        assert!((angle(a, stepped) - whole.min(step)).abs() < 0.02);
        if step > whole + 0.01 {
            assert_eq!(stepped, b, "it arrives exactly");
        }
        assert_eq!(s::rotate_toward(a, b, -step), a);

        // Scale, then rotate, then move, and back again
        let at: Vec3 = std::array::from_fn(|_| random.between(-10.0, 10.0));
        let scale: Vec3 = std::array::from_fn(|_| random.between(0.5, 2.0));
        let m = s::mat4_trs(at, a, scale);
        let scaled: Vec3 = std::array::from_fn(|i| v[i] * scale[i]);
        let turned = s::quat_rotate(a, scaled);
        assert!(close(&s::transform_vector(&m, v), &turned, 5e-5));
        let moved: Vec3 = std::array::from_fn(|i| turned[i] + at[i]);
        let placed = s::transform_point(&m, v);
        assert!(close(&placed, &moved, 5e-5));
        let back = s::mat4_inverse(&m);
        assert!(close(&s::transform_point(&back, placed), &v, 1e-3));
        assert!(close(&s::mat4_mul(&back, &m), &s::MAT4_IDENTITY, 1e-4));

        // The view goes from one point to the other and does not roll
        let look = s::quat_look_at(at, v, [0.0, 1.0, 0.0]);
        let to: Vec3 = s::normalize(std::array::from_fn(|i| v[i] - at[i]));
        assert!(close(&s::quat_rotate(look, [0.0, 0.0, -1.0]), &to, 2e-6));
        if to[1].abs() < 0.99 {
            assert!(s::quat_rotate(look, [1.0, 0.0, 0.0])[1].abs() < 1e-5);
        }
    }
    // Straight up and straight down, there is no level to keep
    for y in [-1.0, 1.0] {
        let look = s::quat_look_at([0.0; 3], [0.0, y, 0.0], [0.0, 1.0, 0.0]);
        let forward = s::quat_rotate(look, [0.0, 0.0, -1.0]);
        assert!(close(&forward, &[0.0, y, 0.0], 1e-6), "{forward:?}");
        let vertical = s::quat_from_euler([90.0 * y, 30.0, 0.0]);
        assert!(close(&s::quat_to_euler(vertical), &[90.0 * y, 30.0, 0.0], 1e-3));
        // Nearly there, the three angles still make the same rotation.
        for off in [1.0, 0.1, 0.01, 1e-3, 1e-4, 1e-5, 0.0] {
            for turn in 0..36 {
                let turn = turn as f32 * 10.0 - 175.0;
                let q = s::quat_from_euler([y * (90.0 - off), turn, 0.7 * turn]);
                let angles = s::quat_to_euler(q);
                assert!(same_turn(q, s::quat_from_euler(angles), 2e-6), "{off} {turn}");
            }
        }
    }
}

/// A change of any bit here changes what recordings replay to.
#[test]
fn the_reference_keeps_its_bits() {
    let mut random = Random(3);
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut keep = |lanes: &[f32]| {
        for lane in lanes {
            assert!(!lane.is_nan() || lane.to_bits() == 0x7fc0_0000);
            for byte in lane.to_bits().to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
            }
        }
    };
    for _ in 0..2_000 {
        let (a, b, v): (Quat, Quat, Vec3) = (random.rotation(), random.rotation(), random.lanes());
        let (at, up): (Vec3, Vec3) = (random.lanes(), random.lanes());
        let (m, n): (Mat4, Mat4) = (random.lanes(), random.lanes());
        let (t, degrees) = (random.unit(), random.between(-360.0, 360.0));
        keep(&s::quat_mul(a, b));
        keep(&s::quat_rotate(a, v));
        keep(&s::slerp(a, b, t));
        keep(&s::nlerp(a, b, t));
        keep(&s::rotate_toward(a, b, degrees));
        keep(&s::quat_axis_angle(v, degrees));
        keep(&s::quat_look_at(at, v, up));
        keep(&s::quat_from_euler(v));
        keep(&s::quat_to_euler(a));
        keep(&s::mat4_mul(&m, &n));
        keep(&s::mat4_trs(at, a, v));
        keep(&s::mat4_perspective(degrees, t, v[0]));
        keep(&s::mat4_inverse(&m));
        keep(&s::normalize(v));
    }
    assert_eq!(hash, EXPECTED_BITS, "{hash:#x}");
}
const EXPECTED_BITS: u64 = 0xffdd_d9b1_2585_1b2b;

// ---- The VM ----

const PATH: &str = "spatial.hor";

fn machine(source: &str) -> Vm {
    let program = compile(&[Module { path: PATH, source }], Profile::Release);
    assert!(program.error().is_none(), "{source}\n{:?}", program.error());
    let mut vm = Vm::load(program).unwrap();
    hidl_std::install(&mut vm, Default::default()).unwrap();
    vm
}
fn call(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value, Trap> {
    let id = vm.program().lookup(PATH, name).unwrap();
    let result = vm.call(id, args);
    // A release build ends a tick that faults and goes on with a null.
    if vm.fault().is_some() { Err(Trap::Fault) } else { result }
}
fn vec4(v: Vec4) -> Value {
    Value::Vec4(Rc::new(v))
}
fn quat(q: Quat) -> Value {
    Value::Quat(Rc::new(q))
}
fn mat4(m: Mat4) -> Value {
    Value::Mat4(Rc::new(m))
}
/// The type and the bits, so that NaNs and zeros count.
fn show(v: &Value) -> String {
    let (name, lanes): (_, &[f32]) = match v {
        Value::F32(x) => ("f32", std::slice::from_ref(x)),
        Value::Quat(q) => ("quat", &q[..]),
        Value::Mat4(m) => ("mat4", &m[..]),
        v => ("vec", v.lanes().unwrap_or_else(|| panic!("{v:?}"))),
    };
    format!("{name}{:08x?}", lanes.iter().map(|x| x.to_bits()).collect::<Vec<_>>())
}

const OPERATIONS: &str = "
func mul(a: quat, b: quat) => a * b;
func rotate(a: quat, v: vec3) => a * v;
func rotate_named(a: quat, v: vec3) => rotate_vec3(a, v);
func slerp_(a: quat, b: quat, t: f32) => slerp(a, b, t);
func nlerp_(a: quat, b: quat, t: f32) => nlerp(a, b, t);
func toward(a: quat, b: quat, t: f32) => quat.rotate_toward(a, b, t * 1deg);
func axis_angle(v: vec3, t: f32) => quat.axis_angle(v, t * 1deg);
func look_at(v: vec3, w: vec3) => quat.look_at(v, w);
func look_at_up(v: vec3, w: vec3, up: vec3) => quat.look_at(v, w, up);
func from_euler(v: vec3) => quat.from_euler(v.x * 1deg, v.y * 1deg, v.z * 1deg);
func to_euler(a: quat) => a.euler;
func mat_mul(m: mat4, n: mat4) => m * n;
func mat_vec(m: mat4, v: vec4) => m * v;
func point(m: mat4, v: vec3) => transform_point(m, v);
func vector(m: mat4, v: vec3) => transform_vector(m, v);
func transposed(m: mat4) => transpose(m);
func trs(v: vec3, a: quat, w: vec3) => mat4.trs(v, a, w);
func perspective(a: f32, b: f32, c: f32) => mat4.perspective(a * 1deg, b, c);
func lanes(a: quat) => vec4(a.w, a.z, a.y, a.x);
func made(a: f32, b: f32, c: f32) => quat(a, b, c, a);
func columns(a: vec4, b: vec4) => mat4(a, b, b, a);
func identity() => quat.identity;
func mat_identity() => mat4.identity;
func inverse_(a) => inverse(a);
func normalize_(a) => normalize(a);
func dot_(a, b) => dot(a, b);
func cross_(a, b) => cross(a, b);
func length_(a) => length(a);
func distance_(a, b) => distance(a, b);
func times(a, b) => a * b;
func same(a, b) => a == b;
func inverse_quat(a: quat) => inverse(a);
func inverse_mat4(m: mat4) => inverse(m);
func normalize_quat(a: quat) => normalize(a);
func normalize_vec3(v: vec3) => normalize(v);
func dot_vec3(v: vec3, w: vec3) => dot(v, w);
func cross_vec3(v: vec3, w: vec3) => cross(v, w);
func length_vec3(v: vec3) => length(v);
func distance_vec3(v: vec3, w: vec3) => distance(v, w);
";

#[test]
fn the_vm_gives_the_bits_of_the_reference() {
    let mut vm = machine(OPERATIONS);
    let mut random = Random(4);
    let odd = [
        0.0,
        -0.0,
        1.0,
        f32::from_bits(1),
        f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::from_bits(0x7fc0_0000),
    ];
    for round in 0..600 {
        // Every third round has odd lanes among the plain ones
        let mut lane = || {
            let pick = random.next() as usize;
            if round % 3 == 0 && pick.is_multiple_of(4) {
                odd[(pick >> 8) % odd.len()]
            } else {
                random.lane()
            }
        };
        let mut four = || -> Vec4 { std::array::from_fn(|_| lane()) };
        let (mut a, mut b, c, d) = (four(), four(), four(), four());
        let m = s::mat4_from_columns([four(), four(), four(), four()]);
        let n = s::mat4_from_columns([four(), four(), four(), four()]);
        if round % 3 != 0 {
            (a, b) = (s::quat_normalize(a), s::quat_normalize(b));
        }
        let [v, w, up]: [Vec3; 3] = [c, d, four()].map(|x| [x[0], x[1], x[2]]);
        let (v2, w2) = ([c[0], c[1]], [d[0], d[1]]);
        let t = if round % 3 == 1 { random.unit() } else { c[3] };

        let f = Value::F32;
        let (v3, q) = (Value::Vec3, quat);
        let cases: Vec<(&str, Vec<Value>, Value)> = vec![
            ("mul", vec![q(a), q(b)], q(s::quat_mul(a, b))),
            ("times", vec![q(a), q(b)], q(s::quat_mul(a, b))),
            ("rotate", vec![q(a), v3(v)], v3(s::quat_rotate(a, v))),
            ("rotate_named", vec![q(a), v3(v)], v3(s::quat_rotate(a, v))),
            ("times", vec![q(a), v3(v)], v3(s::quat_rotate(a, v))),
            ("slerp_", vec![q(a), q(b), f(t)], q(s::slerp(a, b, t))),
            ("nlerp_", vec![q(a), q(b), f(t)], q(s::nlerp(a, b, t))),
            ("toward", vec![q(a), q(b), f(t)], q(s::rotate_toward(a, b, t))),
            ("axis_angle", vec![v3(v), f(t)], q(s::quat_axis_angle(v, t))),
            ("look_at", vec![v3(v), v3(w)], q(s::quat_look_at(v, w, [0.0, 1.0, 0.0]))),
            ("look_at_up", vec![v3(v), v3(w), v3(up)], q(s::quat_look_at(v, w, up))),
            ("from_euler", vec![v3(v)], q(s::quat_from_euler(v))),
            ("to_euler", vec![q(a)], v3(s::quat_to_euler(a))),
            ("mat_mul", vec![mat4(m), mat4(n)], mat4(s::mat4_mul(&m, &n))),
            ("times", vec![mat4(m), mat4(n)], mat4(s::mat4_mul(&m, &n))),
            ("mat_vec", vec![mat4(m), vec4(c)], vec4(s::mat4_mul_vec4(&m, c))),
            ("times", vec![mat4(m), vec4(c)], vec4(s::mat4_mul_vec4(&m, c))),
            ("point", vec![mat4(m), v3(v)], v3(s::transform_point(&m, v))),
            ("vector", vec![mat4(m), v3(v)], v3(s::transform_vector(&m, v))),
            ("transposed", vec![mat4(m)], mat4(s::transpose(&m))),
            ("trs", vec![v3(v), q(a), v3(w)], mat4(s::mat4_trs(v, a, w))),
            (
                "perspective",
                vec![f(v[0]), f(v[1]), f(v[2])],
                mat4(s::mat4_perspective(v[0], v[1], v[2])),
            ),
            ("lanes", vec![q(a)], vec4([a[3], a[2], a[1], a[0]])),
            ("made", vec![f(v[0]), f(v[1]), f(v[2])], q([v[0], v[1], v[2], v[0]])),
            ("columns", vec![vec4(a), vec4(b)], mat4(s::mat4_from_columns([a, b, b, a]))),
            ("identity", vec![], q(s::QUAT_IDENTITY)),
            ("mat_identity", vec![], mat4(s::MAT4_IDENTITY)),
            ("inverse_", vec![q(a)], q(s::quat_inverse(a))),
            ("inverse_quat", vec![q(a)], q(s::quat_inverse(a))),
            ("inverse_", vec![mat4(m)], mat4(s::mat4_inverse(&m))),
            ("inverse_mat4", vec![mat4(m)], mat4(s::mat4_inverse(&m))),
            ("normalize_", vec![Value::Vec2(v2)], Value::Vec2(s::normalize(v2))),
            ("normalize_", vec![v3(v)], v3(s::normalize(v))),
            ("normalize_vec3", vec![v3(v)], v3(s::normalize(v))),
            ("normalize_", vec![vec4(c)], vec4(s::normalize(c))),
            ("normalize_", vec![q(c)], q(s::quat_normalize(c))),
            ("normalize_quat", vec![q(c)], q(s::quat_normalize(c))),
            ("dot_", vec![Value::Vec2(v2), Value::Vec2(w2)], f(s::dot(v2, w2))),
            ("dot_", vec![v3(v), v3(w)], f(s::dot(v, w))),
            ("dot_vec3", vec![v3(v), v3(w)], f(s::dot(v, w))),
            ("dot_", vec![vec4(c), vec4(d)], f(s::dot(c, d))),
            ("dot_", vec![q(a), q(b)], f(s::dot(a, b))),
            ("cross_", vec![Value::Vec2(v2), Value::Vec2(w2)], f(s::cross2(v2, w2))),
            ("cross_", vec![v3(v), v3(w)], v3(s::cross(v, w))),
            ("cross_vec3", vec![v3(v), v3(w)], v3(s::cross(v, w))),
            ("length_", vec![Value::Vec2(v2)], f(s::length(v2))),
            ("length_", vec![v3(v)], f(s::length(v))),
            ("length_vec3", vec![v3(v)], f(s::length(v))),
            ("length_", vec![vec4(c)], f(s::length(c))),
            (
                "distance_",
                vec![Value::Vec2(v2), Value::Vec2(w2)],
                f(s::distance(v2, w2)),
            ),
            ("distance_", vec![v3(v), v3(w)], f(s::distance(v, w))),
            ("distance_vec3", vec![v3(v), v3(w)], f(s::distance(v, w))),
            ("distance_", vec![vec4(c), vec4(d)], f(s::distance(c, d))),
        ];
        for (name, args, expected) in cases {
            let result = call(&mut vm, name, &args).unwrap_or_else(|e| panic!("{name} {e:?}"));
            assert_eq!(show(&result), show(&expected), "{name} {args:?}");
        }
    }
    // Every operation has a script above that uses it.
    let used: std::collections::BTreeSet<_> = vm
        .program()
        .mir()
        .functions
        .values()
        .flat_map(|f| f.insts.values())
        .filter_map(|i| match i.op {
            hidl_compiler::mir::Op::Spatial(op) => Some(op),
            _ => None,
        })
        .collect();
    assert_eq!(used.len(), SpatialOp::ALL.len());
}

#[test]
fn values_without_a_static_type() {
    let mut vm = machine(&format!(
        "{OPERATIONS}
        func member(a) => a.y;
        func euler(a) => a.euler;
        func no_member(a) => a.up;
        func typed(a): quat => a;
        func turned(a) => slerp(a, a, 0.5);
        func kind(a) => typeof(a);
        func is_null(a: quat): bool => a == null;"
    ));
    let q = quat([0.0, 0.6, 0.0, 0.8]);
    let m = mat4(s::MAT4_IDENTITY);
    let v = vec4([0.0, 0.6, 0.0, 0.8]);
    let args = std::slice::from_ref;
    assert_eq!(call(&mut vm, "member", args(&q)), Ok(Value::F32(0.6)));
    let euler = Value::Vec3(s::quat_to_euler([0.0, 0.6, 0.0, 0.8]));
    assert_eq!(call(&mut vm, "euler", args(&q)), Ok(euler));
    assert_eq!(call(&mut vm, "kind", args(&q)), Ok(Value::Text("quat".into())));
    assert_eq!(call(&mut vm, "kind", args(&m)), Ok(Value::Text("mat4".into())));
    assert_eq!(call(&mut vm, "typed", args(&q)), Ok(q.clone()));
    assert_eq!(call(&mut vm, "turned", args(&q)).map(|v| show(&v)), {
        let q = [0.0, 0.6, 0.0, 0.8];
        Ok(show(&quat(s::slerp(q, q, 0.5))))
    });
    // A quat equals a quat with the same lanes, and nothing else.
    for (a, b, expected) in [
        (&q, &quat([-0.0, 0.6, 0.0, 0.8]), true),
        (&q, &quat([0.0, -0.6, 0.0, -0.8]), false),
        (&q, &v, false),
        (&m, &mat4(s::MAT4_IDENTITY), true),
        (&m, &q, false),
    ] {
        let result = call(&mut vm, "same", &[a.clone(), b.clone()]);
        assert_eq!(result, Ok(Value::Bool(expected)), "{a:?} {b:?}");
    }
    // What the compiler refuses when it knows the types is a fault when not.
    let (one, text) = (Value::Int(1), Value::Text("a".into()));
    let bad: &[(&str, &[&Value])] = &[
        ("typed", &[&v]),
        ("turned", &[&v]),
        ("no_member", &[&q]),
        ("no_member", &[&m]),
        ("member", &[&m]),
        ("times", &[&q, &one]),
        ("times", &[&q, &v]),
        ("times", &[&q, &m]),
        ("times", &[&m, &q]),
        ("times", &[&Value::Vec3([1.0; 3]), &q]),
        ("inverse_", &[&v]),
        ("inverse_", &[&text]),
        ("normalize_", &[&m]),
        ("normalize_", &[&one]),
        ("dot_", &[&q, &v]),
        ("dot_", &[&one, &one]),
        ("cross_", &[&v, &v]),
        ("length_", &[&q]),
        ("length_", &[&text]),
        ("distance_", &[&q, &q]),
    ];
    for (name, args) in bad {
        let args: Vec<Value> = args.iter().map(|&v| v.clone()).collect();
        let result = call(&mut vm, name, &args);
        assert_eq!(result, Err(Trap::Fault), "{name} {args:?}");
        vm.abandon();
    }
    assert_eq!(call(&mut vm, "member", args(&q)), Ok(Value::F32(0.6)));
}

#[test]
fn a_worker_thread_takes_and_gives_both() {
    let mut vm = machine(
        "thread func turn(q: quat): quat => q * q;\n\
         thread func place(all: list<mat4>): list<mat4> => [all[1] * all[0]];\n\
         func list(a, b) => [a, b];",
    );
    vm.set_worker_threads(1);
    let q = [0.0, 0.6, 0.0, 0.8];
    let a = s::mat4_trs([1.0, 2.0, 3.0], q, [1.0, 2.0, 0.5]);
    let b = s::mat4_perspective(60.0, 1.5, 0.1);
    let list = call(&mut vm, "list", &[mat4(a), mat4(b)]).unwrap();
    for (name, arg, expected) in [
        ("turn", quat(q), quat(s::quat_mul(q, q))),
        ("place", list, mat4(s::mat4_mul(&b, &a))),
    ] {
        let id = vm.program().lookup(PATH, name).unwrap();
        let Value::Task(task) = vm.spawn_task_fn(id, &[arg]).unwrap() else {
            panic!("a task")
        };
        let task = vm.heap().task(task).unwrap().id;
        vm.wait_and_drain_tasks(&[task], Duration::from_secs(10)).unwrap();
        let result = match vm.task_status(task) {
            Some(TaskStatus::Completed(v)) => v.clone(),
            other => panic!("{name}: {other:?}"),
        };
        let mut result = result.into_heap(vm.heap_mut()).unwrap();
        if let Value::List(list) = result {
            result = vm.heap().list(list).unwrap()[0].clone();
        }
        assert_eq!(show(&result), show(&expected), "{name}");
    }
}

#[test]
fn json_has_the_lanes() {
    let mut vm = machine("func write(a) => core.json.stringify(a);");
    let result = call(&mut vm, "write", &[quat([0.0, 0.5, -1.0, 2.0])]);
    assert_eq!(result, Ok(Value::Text("[0.0,0.5,-1.0,2.0]".into())));
    let matrix = std::array::from_fn(|i| i as f32);
    let lanes: Vec<String> = (0..16).map(|i| format!("{i}.0")).collect();
    let expected = format!("[{}]", lanes.join(","));
    let result = call(&mut vm, "write", &[mat4(matrix)]);
    assert_eq!(result, Ok(Value::Text(expected.as_str().into())));
}
