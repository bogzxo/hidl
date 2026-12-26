//! `quat`, `mat4` and the vector functions that go with them: the VM, the JIT
//! and a loaded image give the same bits for every operation, wherever the
//! operands come from and wherever the result goes.
use super::*;
use hidl_compiler::compile_report;
use hidl_compiler::mir::{FnId, Op, SpatialOp};
use hidl_compiler::types::TypingMode;
use hidl_native::rt;
use std::collections::BTreeSet;

fn checked(source: &str) -> Program {
    let sources = [Module { path: PATH, source }];
    let output = compile_report(&sources, Profile::Release, TypingMode::Checked);
    let errors: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|d| d.severity.is_error())
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{source}");
    output.program.expect("no errors")
}

// ---- every operation on a great many inputs ---------------------------------

/// Every form of every operation: its operands `a`, `b` and `c`, and its result.
/// `2`, `3` and `4` are vectors, `1` is an `f32`, `q` a `quat`, `m` a `mat4` and
/// `?` a `bool`.
const FORMS: &[(&str, &str, char)] = &[
    ("a * b", "qq", 'q'),
    ("a * b", "q3", '3'),
    ("slerp(a, b, c)", "qq1", 'q'),
    ("nlerp(a, b, c)", "qq1", 'q'),
    ("quat.rotate_toward(a, b, c * 1deg)", "qq1", 'q'),
    ("quat.axis_angle(a, b * 1deg)", "31", 'q'),
    ("quat.look_at(a, b, c)", "333", 'q'),
    (
        "quat.from_euler(a.x * 1deg, a.y * 1deg, a.z * 1deg)",
        "3",
        'q',
    ),
    ("a.euler", "q", '3'),
    ("a * b", "mm", 'm'),
    ("a * b", "m4", '4'),
    ("transform_point(a, b)", "m3", '3'),
    ("transform_vector(a, b)", "m3", '3'),
    ("transpose(a)", "m", 'm'),
    ("mat4.trs(a, b, c)", "3q3", 'm'),
    ("mat4.perspective(a * 1deg, b, c)", "111", 'm'),
    ("inverse(a)", "q", 'q'),
    ("inverse(a)", "m", 'm'),
    ("normalize(a)", "2", '2'),
    ("normalize(a)", "3", '3'),
    ("normalize(a)", "4", '4'),
    ("normalize(a)", "q", 'q'),
    ("dot(a, b)", "22", '1'),
    ("dot(a, b)", "33", '1'),
    ("dot(a, b)", "44", '1'),
    ("dot(a, b)", "qq", '1'),
    ("cross(a, b)", "22", '1'),
    ("cross(a, b)", "33", '3'),
    ("length(a)", "2", '1'),
    ("length(a)", "3", '1'),
    ("length(a)", "4", '1'),
    ("distance(a, b)", "22", '1'),
    ("distance(a, b)", "33", '1'),
    ("distance(a, b)", "44", '1'),
    ("a == b", "qq", '?'),
    ("a != b", "mm", '?'),
];
const INPUTS: usize = 1_000_000;
const BATCH: usize = 2_500;

fn lanes(ty: char) -> usize {
    match ty {
        '1' | '?' => 1,
        '2' => 2,
        '3' => 3,
        '4' | 'q' => 4,
        'm' => 16,
        _ => unreachable!(),
    }
}
/// A script that runs one form over a buffer of operands. A `mat4` has no lanes
/// a script can read, so those go to a list.
fn script(&(form, operands, result): &(&str, &str, char)) -> String {
    let mut at = 0;
    let mut lets = String::new();
    for (name, ty) in ["a", "b", "c"].into_iter().zip(operands.chars()) {
        let of = |from: usize, n: usize| {
            let lanes: Vec<_> = (from..from + n).map(|i| format!("x[p + {i}]")).collect();
            lanes.join(", ")
        };
        let value = match ty {
            '1' => of(at, 1),
            'q' => format!("quat({})", of(at, 4)),
            'm' => {
                let columns: Vec<_> = (0..4)
                    .map(|i| format!("vec4({})", of(at + i * 4, 4)))
                    .collect();
                format!("mat4({})", columns.join(", "))
            }
            n => format!("vec{n}({})", of(at, lanes(ty))),
        };
        lets += &format!("        let {name} = {value};\n");
        at += lanes(ty);
    }
    let store = match result {
        'm' => "ms[i] = r;".into(),
        '1' => "y[i] = r;".into(),
        '?' => "y[i] = if (r) { 1.0 } else { 0.0 };".into(),
        ty => (0..lanes(ty))
            .map(|i| format!("y[i * {} + {i}] = r.{};", lanes(ty), &"xyzw"[i..=i]))
            .collect::<Vec<_>>()
            .join(" "),
    };
    format!(
        "func run(x: Buffer<f32>, y: Buffer<f32>, ms: list<mat4>, n: int) {{
    for (i in 0..n) {{
        let p = i * {at};
{lets}        let r = {form};
        {store}
    }}
}}"
    )
}

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16
    }
    fn within(&mut self, size: f32) -> f32 {
        (self.next() as u32 as f32 / u32::MAX as f32 * 2.0 - 1.0) * size
    }
    fn special(&mut self) -> f32 {
        const BITS: [u32; 24] = [
            0x0000_0000, // 0
            0x8000_0000, // -0
            0x3f80_0000, // 1
            0xbf80_0000, // -1
            0x7f80_0000, // infinity
            0xff80_0000, // -infinity
            0x7fc0_0000, // the canonical NaN
            0xffc0_0000, // NaNs with other signs and payloads
            0x7fc0_1234,
            0xffff_ffff,
            0x7f80_0001, // signalling ones
            0xff80_dead,
            0x0000_0001, // the smallest and the largest subnormal
            0x807f_ffff,
            0x0080_0000, // the smallest normal number
            0x7f7f_ffff, // the largest number
            0xff7f_ffff,
            0x3f7f_ffff, // next to 1
            0x3f80_0001,
            0x3f7f_df3b, // 0.9995, where `slerp` changes its path
            0x42b4_0000, // 90, 180 and 360 degrees
            0x4334_0000,
            0xc3b4_0000,
            0x1f80_0000, // its square is subnormal
        ];
        f32::from_bits(BITS[self.next() as usize % BITS.len()])
    }
    /// The operands of input `i`. Numbers of any size and kind say little about
    /// the usual path, since nearly all of them overflow, so half of the inputs
    /// are numbers a game would have.
    fn operands(&mut self, i: usize, types: &str, out: &mut Vec<f32>) {
        let from = out.len();
        let all: usize = types.chars().map(lanes).sum();
        match i % 8 {
            0 | 1 => out.extend((0..all).map(|_| f32::from_bits(self.next() as u32))),
            2 => out.extend((0..all).map(|_| self.special())),
            // Vectors of zeros and ones of either sign: poles, ties and
            // singular matrices.
            3 => out.extend((0..all).map(|_| [0.0, -0.0, 1.0, -1.0][self.next() as usize % 4])),
            _ => {
                let mut first = None;
                for ty in types.chars() {
                    let at = out.len();
                    match ty {
                        'q' => {
                            let mut q = [(); 4].map(|()| self.within(1.0));
                            // The second one next to the first, to try both
                            // sides of every threshold.
                            if let Some(a) = first
                                && i % 16 > 7
                            {
                                let apart = [0.0, 1e-4, 0.03, 0.06][self.next() as usize % 4];
                                let sign = [1.0, -1.0][self.next() as usize % 2];
                                q = std::array::from_fn(|i| {
                                    let a: [f32; 4] = a;
                                    (a[i] + self.within(apart)) * sign
                                });
                            }
                            let size = q.iter().map(|x| x * x).sum::<f32>().sqrt();
                            q = q.map(|x| x / size);
                            first = Some(q);
                            out.extend(q);
                        }
                        '1' => out.push(match i % 3 {
                            0 => self.within(1.0).abs(),
                            1 => self.within(400.0),
                            _ => self.within(4.0),
                        }),
                        _ => out.extend((0..lanes(ty)).map(|_| self.within(10.0))),
                    }
                    // A matrix that moves things, as nearly all of them do.
                    if ty == 'm' && i % 16 > 7 {
                        for (row, w) in [(3, 0.0), (7, 0.0), (11, 0.0), (15, 1.0)] {
                            out[at + row] = w;
                        }
                    }
                }
                // One lane that does not belong.
                if i % 8 == 4 {
                    out[from + self.next() as usize % all] = self.special();
                }
            }
        }
    }
}

/// A machine with the buffers and the list a script works on.
struct Bench {
    vm: Vm,
    args: Vec<Value>,
    entry: FnId,
}
impl Bench {
    fn new(mut vm: Vm, input: usize, output: usize) -> Self {
        let buffer = |vm: &mut Vm, len| {
            let data = BufferData::new(BufferElem::F32, len).unwrap();
            Value::Buffer(vm.heap_mut().alloc_buffer_data(data).unwrap())
        };
        let zero = Value::Mat4(Rc::new([0.0; 16]));
        let args = vec![
            buffer(&mut vm, input),
            buffer(&mut vm, output),
            Value::List(vm.heap_mut().list_from(vec![zero; BATCH]).unwrap()),
            Value::Int(BATCH as i64),
        ];
        let entry = vm.program().lookup(PATH, "run").unwrap();
        Self { vm, args, entry }
    }
    fn run(&mut self, input: &[f32]) {
        let Value::Buffer(x) = self.args[0] else {
            unreachable!()
        };
        let (_, to, len) = self.vm.heap_mut().buffer_raw_mut(x).unwrap();
        assert_eq!(len, input.len());
        // SAFETY: the buffer has as many `f32`s, and nothing else runs.
        unsafe {
            std::ptr::copy_nonoverlapping(input.as_ptr().cast::<u8>(), to, len * 4);
        }
        self.vm.call(self.entry, &self.args).unwrap();
        assert!(self.vm.fault().is_none(), "{:?}", self.vm.fault());
    }
    fn output(&self, result: char, bits: &mut Vec<u32>) {
        bits.clear();
        if result == 'm' {
            let Value::List(list) = self.args[2] else {
                unreachable!()
            };
            for v in self.vm.heap().list(list).unwrap() {
                let Value::Mat4(m) = v else {
                    panic!("{v:?} in a list of mat4")
                };
                bits.extend(m.iter().map(|x| x.to_bits()));
            }
        } else {
            let Value::Buffer(y) = self.args[1] else {
                unreachable!()
            };
            let bytes = self.vm.heap().buffer(y).unwrap().as_bytes();
            bits.extend(bytes.as_chunks().0.iter().map(|&b| u32::from_ne_bytes(b)));
        }
    }
}

fn ops_of(t: &Tiers, id: FnId) -> Vec<SpatialOp> {
    let ops = t.program.mir().functions.get(id).unwrap().insts.values();
    let ops = ops.filter_map(|i| match i.op {
        Op::Spatial(op) => Some(op),
        _ => None,
    });
    ops.collect()
}

fn form_agrees(index: usize) {
    let form = &FORMS[index];
    let &(text, operands, result) = form;
    let t = Tiers::of(checked(&script(form)));
    let id = t.program.lookup(PATH, "run").unwrap();
    assert_eq!(t.jit.unsupported(id), None, "{text} on {operands}");
    let width: usize = operands.chars().map(lanes).sum();
    let bench = |vm| Bench::new(vm, BATCH * width, BATCH * lanes(result));
    let mut vm = bench(t.vm());
    let mut jit = t.vm();
    assert!(t.jit.install(&mut jit));
    let mut jit = bench(jit);
    let mut aot = t.image_vm();
    assert!(t.image.install(&mut aot));
    let mut aot = bench(aot);

    let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ (index as u64 + 1) << 32);
    let mut input = Vec::with_capacity(BATCH * width);
    let (mut expected, mut found) = (Vec::new(), Vec::new());
    for batch in 0..INPUTS / BATCH {
        input.clear();
        for i in 0..BATCH {
            random.operands(batch * BATCH + i, operands, &mut input);
        }
        vm.run(&input);
        vm.output(result, &mut expected);
        for (tier, bench) in [("JIT", &mut jit), ("AOT", &mut aot)] {
            bench.run(&input);
            bench.output(result, &mut found);
            if found == expected {
                continue;
            }
            let at = (0..found.len()).find(|&i| found[i] != expected[i]).unwrap();
            let n = lanes(result);
            let (row, lane) = (at / n, at % n);
            panic!(
                "{tier}: `{text}` on {operands}, lane {lane}\n  of {:?}\n  is  {:08x?}\n  not {:08x?}",
                &input[row * width..][..width],
                &found[row * n..][..n],
                &expected[row * n..][..n],
            );
        }
    }
}

/// The functions with four lanes in a register, against the VM, which runs the
/// reference.
/// Every tenth form from `first` on.
fn tiers_agree_on_forms(first: usize) {
    for index in (first..FORMS.len()).step_by(10) {
        form_agrees(index);
    }
}
macro_rules! tiers_agree {
    ($($name:ident $first:literal)+) => { $(#[test] fn $name() { tiers_agree_on_forms($first); })+ };
}
tiers_agree! {
    tiers_agree_on_spatial_ops_0 0 tiers_agree_on_spatial_ops_1 1 tiers_agree_on_spatial_ops_2 2 tiers_agree_on_spatial_ops_3 3
    tiers_agree_on_spatial_ops_4 4 tiers_agree_on_spatial_ops_5 5 tiers_agree_on_spatial_ops_6 6 tiers_agree_on_spatial_ops_7 7
    tiers_agree_on_spatial_ops_8 8 tiers_agree_on_spatial_ops_9 9
}

/// The tests above leave none of the operations out.
#[test]
fn every_spatial_op_is_in_a_form() {
    let ops = |form| {
        let t = Tiers::of(checked(&script(form)));
        let id = t.program.lookup(PATH, "run").unwrap();
        ops_of(&t, id)
    };
    let seen: BTreeSet<&str> = FORMS.iter().flat_map(ops).map(|op| op.name()).collect();
    assert_eq!(seen, SpatialOp::ALL.iter().map(|op| op.name()).collect());
}

// ---- where the values can be ------------------------------------------------

const PLACES: &str = r#"
enum Turn { none, by(to: quat, speed: f32) }
enum Order { wait, go(by: mat4) }
struct Pose { at: vec3, facing: quat, view: mat4 = mat4.identity }
class Craft(facing: quat, n: int) { public:
    var at: vec3 = vec3(1.0, 2.0, 3.0);
    var orientation: quat = facing;
    var view: mat4 = mat4.identity;
    var turn: Turn = Turn.none;
    var trail: list<mat4> = [];
    func forward(): vec3 => this.orientation * vec3(0.0, 0.0, -1.0);
    func step(dt: f32) {
        this.at += this.forward() * dt;
        this.orientation = normalize(this.orientation * quat.from_euler(dt * 1deg, 2.0 * dt * 1deg, 0deg));
        this.view = mat4.trs(this.at, this.orientation, vec3(1.0, 1.0, 1.0));
        this.turn = Turn.by(this.orientation, dt);
        this.trail.push(this.view);
    }
}
var home: quat = quat.identity;
var eye: mat4 = mat4.identity;

// Across a call, as they came.
func same_quat(q: quat): quat => q;
func same_mat4(m: mat4): mat4 => m;
func through(q: quat, m: mat4, v: vec3, n: int): vec3 =>
    if (n == 0) { transform_point(m, q * v) } else { through(q * q, m * m, q * v, n - 1) };

// Across blocks, in and out of lanes.
func choose(a: quat, b: quat, first: bool): quat { var q: quat = a; if (!first) { q = b; } q }
func pick(a: mat4, b: mat4, first: bool): mat4 { var m: mat4 = a; if (!first) { m = b * a; } m }
func powers(q: quat, n: int): mat4 {
    var r: quat = quat.identity;
    var m: mat4 = mat4.identity;
    for (i in 0..n) { r = r * q; m = m * mat4.trs(r * vec3(1.0, 0.0, 0.0), r, vec3(1.0, 2.0, 0.5)); }
    m
}
func backwards(q: quat): quat => quat(q.w, q.z, q.y, q.x);
func again(q: quat): quat => quat(q.x, q.y, q.z, q.w);
func axis(q: quat): vec3 => vec3(q.x, q.y, q.z);
func upright(q: quat): quat => quat(q.x, q.y, q.z, 1.0);
func along(q: quat, v: vec3): f32 => dot(vec3(q.x, q.y, q.z), v) + dot(q * v, v) + length(q * v);
func apart(q: quat, v: vec3): f32 => distance(q * v, v) + distance(v, q * v) + distance(v, vec3(v.z, v.y, v.x));
func equal(a: quat, b: quat, m: mat4, n: mat4): int {
    var r: int = 0;
    if (a == b) { r += 1; }
    if (a != b) { r += 2; }
    if (m == n) { r += 4; }
    if (m != n) { r += 8; }
    r
}
func round_trip(m: mat4): mat4 => transpose(transpose(m));
func constant(): mat4 => mat4(vec4(1.0, 2.0, 3.0, 4.0), vec4(5.0, 6.0, 7.0, 8.0), vec4(0.0, 1.0, 0.0, 0.0), vec4(0.0, 0.0, 0.0, 1.0));

// Kept somewhere.
func remember(q: quat): quat {
    let before = home;
    home = home * q;
    eye = eye * mat4.trs(vec3(1.0, 0.0, 0.0), home, vec3(1.0, 1.0, 1.0));
    before * home
}
func seen(): mat4 => eye;
func fly(q: quat, n: int): mat4 {
    let craft = Craft(q, n);
    let first = craft.view;
    let dt: f32 = 0.25;
    for (i in 0..n) { craft.step(dt); }
    let turned = match (craft.turn) { Turn.none => quat.identity, Turn.by(to, speed) => nlerp(to, q, speed), };
    if (n > 1) { craft.trail[n - 1] = craft.trail[0] * craft.trail[n - 1]; }
    var all: mat4 = first * mat4.trs(craft.at, turned, vec3(1.0, 1.0, 1.0));
    for (m in craft.trail) { all = all * m; }
    all
}
func pose(q: quat, m: mat4): mat4 {
    let p = Pose { at: vec3(1.0, 2.0, 3.0), facing: q };
    let r = Pose { at: q * p.at, facing: p.facing * q, view: m };
    p.view * r.view * mat4.trs(r.at, r.facing, p.at)
}
func obey(m: mat4, n: int): mat4 {
    let o = if (n == 0) { Order.wait } else { Order.go(m) };
    match (o) { Order.wait => mat4.identity, Order.go(by) => by * by, }
}
func turns(q: quat, n: int): quat {
    let t = if (n == 0) { Turn.none } else { Turn.by(q, 2.0) };
    match (t) { Turn.none => quat.identity, Turn.by(to, speed) => to * quat(speed, 0.0, 0.0, 1.0), }
}
func total(qs: list<quat>): quat { var r: quat = quat.identity; for (q in qs) { r = r * q; } r }
func swap(qs: list<quat>, i: int, j: int) { let q: quat = qs[i]; qs[i] = qs[j]; qs[j] = q; }
func pile(ms: list<mat4>, m: mat4, n: int): mat4 {
    for (i in 0..n) { ms.push(m * ms[i]); }
    ms.pop()
}
func maybe(q: quat, n: int): quat? => if (n == 0) { null } else { q * q };
func or_home(q: quat, n: int): quat => maybe(q, n) ?? quat(0.0, 1.0, 0.0, 0.0);
"#;

fn quat(x: [f32; 4]) -> Value {
    Value::Quat(Rc::new(x))
}
fn mat4(x: [f32; 16]) -> Value {
    Value::Mat4(Rc::new(x))
}
/// Rotations, and lanes that are no rotation at all.
fn quats() -> Vec<Value> {
    let nan = f32::from_bits(0xffc0_1234);
    let mut random = Random(7);
    let mut out = vec![
        quat([0.0, 0.0, 0.0, 1.0]),
        quat([-0.0, 0.0, -0.0, -1.0]),
        quat([0.0; 4]),
        quat([nan, 0.5, f32::from_bits(0x7f80_0001), 0.5]),
        quat([f32::INFINITY, 1.0, -0.0, f32::MIN_POSITIVE]),
        quat([1e30, -1e30, 1e-30, 1.0]),
    ];
    for i in 4..8 {
        let mut lanes = Vec::new();
        random.operands(i * 16 + 5, "q", &mut lanes);
        out.push(quat(lanes.try_into().unwrap()));
    }
    out
}
fn matrices() -> Vec<Value> {
    let mut random = Random(11);
    let mut special = Vec::new();
    (0..8).for_each(|i| random.operands(i, "m", &mut special));
    special.as_chunks().0.iter().map(|&m| mat4(m)).collect()
}

/// A result that is NaN looks the same from a script, whatever the processor
/// made of it. A lane that was only moved keeps its bits.
#[test]
fn quat_and_mat4_agree_wherever_they_are_kept() {
    let t = Tiers::of(checked(PLACES));
    let interpreted: Vec<_> = (t.program.mir().functions.iter())
        .filter_map(|(id, f)| Some(format!("{}: {}", f.name, t.jit.unsupported(id)?)))
        .collect();
    let names: Vec<_> = interpreted
        .iter()
        .map(|f| f.split(':').next().unwrap())
        .collect();
    assert_eq!(names, ["<init>"], "{interpreted:?}");
    let vectors = [[1.0, -2.0, 0.5], [0.0, -0.0, f32::NAN], [1e20, 1e20, 1e-20]];
    let vectors = vectors.map(|v| V(Value::Vec3(v)));
    let (quats, matrices) = (quats(), matrices());
    let mut calls = vec![("constant", vec![])];
    let after = |x: &[Value], i: usize| V(x[(i + 1) % x.len()].clone());
    for (i, q) in quats.iter().enumerate() {
        let (q, other) = (V(q.clone()), after(&quats, i));
        let m = V(matrices[i % matrices.len()].clone());
        for name in [
            "same_quat",
            "backwards",
            "again",
            "axis",
            "upright",
            "remember",
        ] {
            calls.push((name, vec![q.clone()]));
        }
        calls.push(("seen", vec![]));
        for v in &vectors {
            calls.push(("along", vec![q.clone(), v.clone()]));
            calls.push(("apart", vec![q.clone(), v.clone()]));
            for n in [0, 1, 3] {
                calls.push(("through", vec![q.clone(), m.clone(), v.clone(), int(n)]));
            }
        }
        for first in [true, false] {
            let first = V(Value::Bool(first));
            calls.push(("choose", vec![q.clone(), other.clone(), first]));
        }
        for n in [0, 1, 2, 9] {
            for name in ["powers", "fly", "turns", "or_home", "maybe"] {
                calls.push((name, vec![q.clone(), int(n)]));
            }
        }
        calls.push(("pose", vec![q.clone(), m.clone()]));
    }
    for (i, m) in matrices.iter().enumerate() {
        let (m, other) = (V(m.clone()), after(&matrices, i));
        calls.push(("same_mat4", vec![m.clone()]));
        calls.push(("round_trip", vec![m.clone()]));
        for flag in [0, 1] {
            let first = V(Value::Bool(flag == 1));
            calls.push(("pick", vec![m.clone(), other.clone(), first]));
            calls.push(("obey", vec![m.clone(), int(flag)]));
        }
        for n in [0, 1, 4] {
            let list = List(vec![matrices[i].clone(), matrices[0].clone()]);
            calls.push(("pile", vec![list, m.clone(), int(n)]));
        }
    }
    let zeros = |x: f32| (quat([x, 1.0, 0.0, 0.0]), mat4([x; 16]));
    let ((a, m), (b, n), (c, o)) = (zeros(0.0), zeros(-0.0), zeros(f32::NAN));
    for (a, b, m, n) in [
        (&a, &b, &m, &n),
        (&c, &c, &o, &o),
        (&a, &c, &m, &o),
        (&quats[0], &quats[1], &matrices[4], &matrices[5]),
    ] {
        calls.push(("equal", [a, b, m, n].map(|v| V(v.clone())).to_vec()));
    }
    calls.push(("total", vec![List(quats.clone())]));
    calls.push(("total", vec![List(vec![])]));
    calls.push(("pile", vec![List(vec![]), V(matrices[4].clone()), int(1)]));
    for (i, j) in [(0, 3), (3, 3), (0, 99), (-1, 0)] {
        calls.push(("swap", vec![List(quats.clone()), int(i), int(j)]));
    }
    let out = t.check(&calls);
    let faults: Vec<_> = calls
        .iter()
        .zip(&out)
        .filter(|(_, o)| o.0.is_err())
        .map(|(c, _)| c.0)
        .collect();
    assert_eq!(faults, ["pile", "swap", "swap"]);
    let result = |name: &str| {
        let at = calls.iter().zip(&out).filter(|(c, _)| c.0 == name);
        at.map(|(c, o)| (&c.1, o.0.clone().unwrap()))
            .collect::<Vec<_>>()
    };
    let equal: Vec<_> = result("equal").into_iter().map(|r| r.1).collect();
    assert_eq!(equal, ["Int(5)", "Int(10)", "Int(10)", "Int(10)"]);
    let vm = t.vm();
    for name in ["same_quat", "again", "same_mat4", "round_trip"] {
        for (args, result) in result(name) {
            let V(arg) = &args[0] else { unreachable!() };
            assert_eq!(result, show(&vm, arg), "{name}");
        }
    }
}

/// A value nothing knows the type of, and one of the wrong type.
#[test]
fn quats_out_of_a_dynamic_value_agree() {
    const SOURCE: &str = "
func turn(x: dynamic, v: vec3): vec3 { let q: quat = x; q * v }
func move(x: dynamic, v: vec3): vec3 { let m: mat4 = x; transform_point(m, v) }
func any(q: quat): dynamic => q * q;
func one(x: dynamic): dynamic => inverse(x);
func back(q: quat, v: vec3): vec3 { let r: quat = one(any(q)); r * v }
";
    let t = Tiers::new(SOURCE);
    let v = V(Value::Vec3([1.0, 2.0, 3.0]));
    let mut calls = Vec::new();
    for x in quats().into_iter().chain(matrices()) {
        calls.push(("one", vec![V(x.clone())]));
        calls.push(("turn", vec![V(x.clone()), v.clone()]));
        calls.push(("move", vec![V(x.clone()), v.clone()]));
        if matches!(x, Value::Quat(_)) {
            calls.push(("any", vec![V(x.clone())]));
            calls.push(("back", vec![V(x), v.clone()]));
        }
    }
    let four = Value::Vec4(Rc::new([1.0; 4]));
    for x in [Value::Int(1), Value::Null, four] {
        calls.push(("turn", vec![V(x.clone()), v.clone()]));
        calls.push(("move", vec![V(x.clone()), v.clone()]));
        calls.push(("one", vec![V(x)]));
    }
    let faults = t.check(&calls).iter().filter(|o| o.0.is_err()).count();
    assert_eq!(faults, quats().len() + matrices().len() + 9);
}

// ---- memory -----------------------------------------------------------------

/// The system allocator, counting for each thread by itself.
struct Counting;
thread_local!(pub(crate) static ALLOCATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
fn count() {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}
// SAFETY: everything is passed on as it came.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        count();
        unsafe { std::alloc::System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        count();
        unsafe { std::alloc::System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, at: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        count();
        unsafe { std::alloc::System.realloc(at, layout, size) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(at, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn typed_spatial_code_allocates_nothing() {
    const SOURCE: &str = "
class Craft() { public:
    var at: vec3 = vec3(1.0, 2.0, 3.0);
    var tint: vec4 = vec4(1.0, 2.0, 3.0, 4.0);
    var facing: quat = quat.identity;
    var view: mat4 = mat4.identity;
    func step(dt: f32) {
        this.facing = turned(this.facing, dt);
        this.at += this.facing * vec3(0.0, 0.0, dt);
        this.view = mat4.trs(this.at, this.facing, vec3(1.0, 1.0, 1.0));
        this.tint = this.view * this.tint;
    }
}
let craft: Craft = Craft();
var home: quat = quat.identity;
var eye: mat4 = mat4.identity;
func turned(q: quat, dt: f32): quat => normalize(q * quat.from_euler(dt * 1deg, 2.0 * dt * 1deg, 0deg));
func moved(m: mat4, v: vec3): mat4 => m * mat4.trs(v, quat.identity, vec3(1.0, 1.0, 1.0));
func run(n: int): f32 {
    var q: quat = quat.identity;
    var m: mat4 = mat4.identity;
    var sum: f32 = 0.0;
    for (i in 0..n) {
        let t: f32 = (i % 7) as f32 * 0.1;
        craft.step(t);
        home = home * craft.facing;
        eye = inverse(craft.view);
        let a = quat.axis_angle(vec3(1.0, t, 0.0), t * 90.0 * 1deg);
        let b = quat.look_at(craft.at, vec3(0.0, t, 0.0), vec3(0.0, 1.0, 0.0));
        q = slerp(q, nlerp(a, b, t), 0.5);
        q = quat.rotate_toward(q, home, 3deg) * inverse(b);
        m = mat4.perspective((60.0 + t) * 1deg, 1.5, 0.1) * transpose(moved(eye, q.euler));
        let v = transform_point(m, craft.at) + transform_vector(craft.view, cross(craft.at, vec3(t, 1.0, 2.0)));
        if (q == a || m == eye) { sum += 1.0; }
        sum += dot(q, a) + dot(v, craft.at) + length(normalize(v)) + distance(v, craft.at) + (m * craft.tint).x;
        sum += cross(vec2(t, 1.0), vec2(2.0, t));
    }
    sum
}
";
    let t = Tiers::of(checked(SOURCE));
    let entry = t.program.lookup(PATH, "run").unwrap();
    for name in ["run", "turned", "moved"] {
        let id = t.program.lookup(PATH, name).unwrap();
        assert_eq!(t.jit.unsupported(id), None, "{name}");
    }
    let ops = t.program.mir().functions.iter();
    let ops = ops.flat_map(|(_, f)| f.insts.values());
    let ops: BTreeSet<_> = ops
        .filter_map(|i| match i.op {
            Op::Spatial(op) => Some(op.name()),
            _ => None,
        })
        .collect();
    assert_eq!(ops, SpatialOp::ALL.iter().map(|op| op.name()).collect());

    let (mut jit, mut aot) = (t.vm(), t.image_vm());
    assert!(t.jit.install(&mut jit) && t.image.install(&mut aot));
    for (tier, vm) in [("JIT", &mut jit), ("AOT", &mut aot)] {
        // The first call runs the initialisers.
        vm.call(entry, &[Value::Int(3)]).unwrap();
        for n in [1, 10_000] {
            let before = ALLOCATIONS.get();
            let result = vm.call(entry, &[Value::Int(n)]).unwrap();
            let count = ALLOCATIONS.get() - before;
            assert!(matches!(result, Value::F32(_)) && vm.fault().is_none());
            assert_eq!(count, 0, "{tier}, {n} times round the loop");
        }
    }
    // The count is of something: the VM makes a box for every result.
    let mut vm = t.vm();
    vm.call(entry, &[Value::Int(3)]).unwrap();
    let before = ALLOCATIONS.get();
    vm.call(entry, &[Value::Int(10)]).unwrap();
    assert!(ALLOCATIONS.get() - before > 100);
}

/// Two vectors, a number and a vector, and `(1, 2)` beside a vector.
#[test]
fn vectors_multiply_and_divide_lane_by_lane() {
    let t = Tiers::of(checked(
        "func two(a: vec2, n: int): vec2 => a * (2, n) + (6, 1) / a + n * a - a / (4, 0.5);
         func three(a: vec3, b: vec3): vec3 => a * b / (1, 2, 3) + 1.5 / b;
         func four(a: vec4): bool => a * a == (1, 4, 9, 16);",
    ));
    for name in ["two", "three", "four"] {
        let id = t.program.lookup(PATH, name).unwrap();
        assert_eq!(t.jit.unsupported(id), None, "{name}");
    }
    let vec4 = |v: [f32; 4]| V(Value::Vec4(std::rc::Rc::new(v)));
    let calls = [
        ("two", vec![V(Value::Vec2([3.0, 4.0])), int(3)]),
        ("two", vec![V(Value::Vec2([0.0, -0.0])), int(-1)]),
        (
            "three",
            vec![
                V(Value::Vec3([1.0, 2.0, 3.0])),
                V(Value::Vec3([0.5, 0.0, -2.0])),
            ],
        ),
        ("four", vec![vec4([1.0, 2.0, 3.0, 4.0])]),
        ("four", vec![vec4([1.0, 2.0, 3.0, 5.0])]),
    ];
    for (call, out) in calls.iter().zip(t.check(&calls)) {
        assert!(out.0.is_ok(), "{call:?}: {out:?}");
    }
}

// ---- images and other processors --------------------------------------------

/// The digest at the head of an image, which covers everything after it.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let step = |h: u64, &b: &u8| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, step)
}
/// An image as another version of the call boundary would have made it.
fn of_version(image: &[u8], version: u32) -> Vec<u8> {
    let mut image = image.to_vec();
    image[16..24].copy_from_slice(&rt::fingerprint(version).to_le_bytes());
    let digest = fnv1a_64(&image[16..]);
    image[8..16].copy_from_slice(&digest.to_le_bytes());
    image
}

#[test]
fn old_images_are_refused_and_rebuilt() {
    assert_eq!(rt::ABI_VERSION, 16);
    let source = "func turn(q: quat, v: vec3): vec3 => q * v;";
    let program = checked(source);
    let image = compile_aot_image(&program).unwrap().image_bytes;
    assert_eq!(of_version(&image, rt::ABI_VERSION), image);
    let old = [1, 2, 3, 4, 5, 6, 7, 8, 9].map(|version| of_version(&image, version));
    for image in &old {
        let why = LoadedAotImage::from_bytes(image).err().unwrap();
        assert!(why.contains("different version of hidl"), "{why}");
    }

    let run = |image: &LoadedAotImage| {
        assert_eq!(image.native_function_count(), 1);
        let mut vm = Vm::from_shared_arc(image.program().clone(), Default::default()).unwrap();
        let args = [quat([0.0, 0.6, 0.0, 0.8]), Value::Vec3([1.0, 2.0, 3.0])];
        let turned = image.call_entry(&mut vm, "turn", &args).unwrap();
        show(&vm, &turned)
    };
    let (current, rebuilt) = LoadedAotImage::open_or_rebuild(&image, &program).unwrap();
    assert!(rebuilt.is_none());
    let expected = run(&current);
    // Those of other versions, a damaged one, and none at all.
    for bytes in [&old[0][..], &old[1], &image[..image.len() / 2], &[]] {
        let (loaded, rebuilt) = LoadedAotImage::open_or_rebuild(bytes, &program).unwrap();
        assert_eq!(run(&loaded), expected);
        assert_eq!(rebuilt.unwrap().image_bytes, image);
    }
    // An image of this version, but of another program.
    let other = checked("func turn(q: quat, v: vec3): vec3 => q * (q * v);");
    let (loaded, rebuilt) = LoadedAotImage::open_or_rebuild(&image, &other).unwrap();
    assert!(rebuilt.is_some());
    assert_ne!(run(&loaded), expected);
}

/// An object is for any x86-64 processor, so nothing here may need one of the
/// instruction sets the processor of this test has.
#[cfg(target_arch = "x86_64")]
#[test]
fn the_oldest_processor_has_the_instructions() {
    use hidl_native::{Target, aot::emit_object};
    let mut programs: Vec<_> = FORMS.iter().map(|form| checked(&script(form))).collect();
    programs.push(checked(PLACES));
    for target in [Target::WindowsX64, Target::LinuxX64] {
        for (i, program) in programs.iter().enumerate() {
            let object = emit_object(program, target);
            let form = FORMS.get(i).map(|f| f.0);
            assert!(
                object.is_ok(),
                "{form:?} for {}: {:?}",
                target.name(),
                object.err()
            );
        }
    }
}
