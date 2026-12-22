//! `quat` and `mat4` in a program where some functions are native and others run
//! on the VM: whatever tier the program is on, it gives the same bits and the
//! same faults.
use hidl_aot::{LoadedAotImage, compile_aot_image};
use hidl_compiler::{Module, Profile, compile};
use hidl_native::JitModule;
use hidl_runtime::{Value, Vm};
use std::rc::Rc;

const PATH: &str = "spatial.hor";
const SOURCE: &str = r#"
class Craft(turned: f32) {
    var at: vec3 = vec3(turned, 2.0, 3.0);
    var orientation: quat = quat.axis_angle(vec3(0.0, 1.0, 0.0), turned);
    var places: list<mat4> = [mat4.identity];
    var speed: f32 = turned * 0.5;
    func forward(): vec3 => orientation * vec3(0.0, 0.0, -1.0);
    func step(dt: f32) {
        at = at + forward() * (speed * dt);
        orientation = orientation * quat.from_euler(vec3(dt, 2.0 * dt, 0.0));
        places.push(mat4.trs(at, orientation, vec3(1.0, 1.0, 1.0)));
    }
}
shape Pose { at: vec3, facing: quat, view: mat4 = mat4.identity }
enum Order { wait, turn(to: quat), go(by: mat4) }

var home: quat = quat.identity;
var visits: int = 0;

// Plain numbers, below and above functions that are not native
func mix(a: f32, b: f32): f32 => a * 0.25 + b * 0.75;
func angle(n: int): f32 => mix(n as f32, 90.0) * 3.0;
func turned(n: int): quat => quat.axis_angle(vec3(1.0, 2.0, 3.0), angle(n));
func weight(n: int): f32 { let q = turned(n); mix(q.x, q.w) }
func total(n: int): f32 {
    var sum: f32 = 0.0;
    for (i in 0..n) { sum += weight(i); }
    sum
}
func anything(n: int): dynamic => turned(n);
func twice(n: int): bool { let a = anything(n); let b = anything(n + 1); a == a && a != b }

func remember(n: int): quat { home = home * turned(n); visits += 1; home }
func fly(n: int): mat4 {
    let craft = Craft(10.0);
    for (i in 0..n) { craft.step(mix(0.1, 0.1)); }
    craft.places[n] * inverse(craft.places[0])
}
func pose(n: int): vec4 {
    let p = Pose { at: vec3(1.0, 2.0, 3.0), facing: turned(n) };
    let q = p.facing;
    p.view * vec4(q.x, q.y, q.z, q.w)
}
func decide(o: Order): f32 => match (o) {
    Order.wait => mix(1.0, 2.0),
    Order.turn(q) => q.w,
    Order.go(m) => transform_point(m, vec3(1.0, 1.0, 1.0)).x,
};
func order(n: int): f32 {
    let orders = [Order.wait, Order.turn(turned(n)), Order.go(fly(n))];
    decide(orders[n % 3])
}
func keep(n: int): f32 {
    let q = turned(n);
    let later = (t: f32) => slerp(quat.identity, q, t);
    later(0.5).w + length(q * vec3(1.0, 0.0, 0.0))
}
func wrong(n: int): f32 { let a: dynamic = n; let q: quat = a; q.x }
func through(n: int): f32 => mix(wrong(n), 1.0);
"#;

/// The type and the bits.
fn show(v: &Value) -> String {
    let (name, lanes): (_, &[f32]) = match v {
        Value::F32(x) => ("f32", std::slice::from_ref(x)),
        Value::Quat(q) => ("quat", &q[..]),
        Value::Mat4(m) => ("mat4", &m[..]),
        v => match v.lanes() {
            Some(lanes) => ("vec", lanes),
            None => return format!("{v:?}"),
        },
    };
    format!("{name}{:08x?}", lanes.iter().map(|x| x.to_bits()).collect::<Vec<_>>())
}

type Outcome = Result<String, (String, usize, usize)>;

fn call(vm: &mut Vm, name: &str, n: i64) -> Outcome {
    let id = vm.program().lookup(PATH, name).unwrap();
    let result = vm.call(id, &[Value::Int(n)]);
    match vm.fault() {
        Some(f) => Err((format!("{:?}", f.reason), f.line, f.site.span.start)),
        None => Ok(show(&result.unwrap())),
    }
}

#[test]
fn quat_and_mat4_agree_in_a_program_of_mixed_tiers() {
    let module = Module {
        path: PATH,
        source: SOURCE,
    };
    let program = compile(&[module], Profile::Release);
    assert!(program.error().is_none(), "{:?}", program.error());
    let program = Rc::new(program);
    let jit = JitModule::compile(program.clone()).unwrap();
    let image = compile_aot_image(&program).unwrap();
    let image = LoadedAotImage::from_bytes(&image.image_bytes).unwrap();
    assert!(image.fallback().is_none());
    assert!(image.native_function_count() > 0);

    // Only what needs the interpreter for another reason is left to it.
    let interpreted: Vec<_> = (program.mir().functions.iter())
        .filter_map(|(id, f)| Some(format!("{}: {}", f.name, jit.unsupported(id)?)))
        .collect();
    assert_eq!(
        interpreted,
        [
            "<init>: module initialiser",
            "Craft: parameter 1 has no type",
            "step: field `places` of type Dynamic",
            "fly: field `places` of type Dynamic",
            "decide: parameter 1 of type Enum(0)",
            "order: an enum with a reference payload",
            "keep: `NewCell` needs the interpreter",
            "wrong: a Int checked as Quat",
        ]
    );

    let fresh = |vm: Vm| {
        let mut vm = vm;
        hidl_std::install(&mut vm, Default::default()).unwrap();
        vm
    };
    let mut plain = fresh(Vm::from_shared(program.clone(), Default::default()).unwrap());
    let mut jitted = fresh(Vm::from_shared(program.clone(), Default::default()).unwrap());
    assert!(jit.install(&mut jitted));
    let shared = image.program().clone();
    let mut compiled = fresh(Vm::from_shared_arc(shared.clone(), Default::default()).unwrap());
    assert!(image.install(&mut compiled));
    let mut direct = fresh(Vm::from_shared_arc(shared, Default::default()).unwrap());

    // `remember` reads a global that every call before it has changed.
    let names = [
        "angle", "turned", "weight", "total", "anything", "twice", "remember", "fly", "pose",
        "order", "keep", "wrong", "through",
    ];
    let mut faults = 0;
    for n in 0..12 {
        for name in names {
            let expected = call(&mut plain, name, n);
            assert_eq!(call(&mut jitted, name, n), expected, "JIT {name}({n})");
            assert_eq!(call(&mut compiled, name, n), expected, "AOT {name}({n})");
            let result = match image.call_entry(&mut direct, name, &[Value::Int(n)]) {
                Ok(v) => Ok(show(&v)),
                Err(f) => Err((format!("{:?}", f.reason), f.line, f.site.span.start)),
            };
            assert_eq!(result, expected, "AOT entry {name}({n})");
            let faulty = matches!(name, "wrong" | "through");
            assert_eq!(expected.is_err(), faulty, "{name}({n}): {expected:?}");
            faults += usize::from(faulty);
            if name == "twice" {
                assert_eq!(expected, Ok("Bool(true)".into()));
            }
        }
    }
    assert_eq!(faults, 24);
}
