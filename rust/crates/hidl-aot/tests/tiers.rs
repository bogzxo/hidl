//! I1: a function gives the same bits, the same fault at the same place, and
//! the same effects on the VM (T0), the JIT (T1) and a loaded image (T2-S),
//! called directly or dispatched to by the VM.
use hidl_aot::{LoadedAotImage, compile_aot_image};
use hidl_compiler::{Module, Profile, Program, compile};
use hidl_native::JitModule;
use hidl_runtime::{BufferData, Fault, Value, Vm, buffer::BufferElem};
use std::rc::Rc;
use std::sync::Arc;

/// A long test once for each of these profiles, so that they run beside each other.
macro_rules! in_each_profile {
    ($($test:ident: $($profile:ident)+;)+) => {
        $(mod $test {
            $(#[test]
            #[allow(non_snake_case)]
            fn $profile() {
                super::$test(hidl_compiler::Profile::$profile);
            })+
        })+
    };
}

#[path = "tiers/absent.rs"]
mod absent;
#[path = "tiers/apart.rs"]
mod apart;
#[path = "tiers/arms.rs"]
mod arms;
#[path = "tiers/asserts.rs"]
mod asserts;
#[path = "tiers/bases.rs"]
mod bases;
#[path = "tiers/behaviours.rs"]
mod behaviours;
#[path = "tiers/cases.rs"]
mod cases;
#[path = "tiers/computed.rs"]
mod computed;
#[path = "tiers/debug.rs"]
mod debug;
#[path = "tiers/durations.rs"]
mod durations;
#[path = "tiers/exits.rs"]
mod exits;
#[path = "tiers/failures.rs"]
mod failures;
#[path = "tiers/fields.rs"]
mod fields;
#[path = "tiers/games.rs"]
mod games;
#[path = "tiers/given.rs"]
mod given;
#[path = "tiers/guards.rs"]
mod guards;
#[path = "tiers/hooks.rs"]
mod hooks;
#[path = "tiers/items.rs"]
mod items;
#[path = "tiers/known.rs"]
mod known;
#[path = "tiers/lists.rs"]
mod lists;
#[path = "tiers/making.rs"]
mod making;
#[path = "tiers/membership.rs"]
mod membership;
#[path = "tiers/named.rs"]
mod named;
#[path = "tiers/once.rs"]
mod once;
#[path = "tiers/change.rs"]
mod change;
#[path = "tiers/parts.rs"]
mod parts;
#[path = "tiers/promises.rs"]
mod promises;
#[path = "tiers/ranges.rs"]
mod ranges;
#[path = "tiers/reading.rs"]
mod reading;
#[path = "tiers/routes.rs"]
mod routes;
#[path = "tiers/rules.rs"]
mod rules;
#[path = "tiers/seeking.rs"]
mod seeking;
#[path = "tiers/spatial.rs"]
mod spatial;
#[path = "tiers/started.rs"]
mod started;
#[path = "tiers/static_members.rs"]
mod static_members;
#[path = "tiers/structs.rs"]
mod structs;
#[path = "tiers/tidying.rs"]
mod tidying;
#[path = "tiers/waits.rs"]
mod waits;
#[path = "tiers/workers.rs"]
mod workers;

/// What a game's host gives its scripts.
fn prepare(vm: &mut Vm, math: bool) {
    hidl_std::install(vm, hidl_std::Capabilities::default()).unwrap();
    if math {
        vm.bindings_mut().install_math().unwrap();
    }
}

const PATH: &str = "tiers.hor";
const SOURCE: &str = include_str!("fixtures/tiers.hor");

fn program(source: &str) -> Program {
    in_profile(source, Profile::Release)
}
fn in_profile(source: &str, profile: Profile) -> Program {
    let program = compile(&[Module { path: PATH, source }], profile);
    assert!(program.error().is_none(), "{:?}", program.error());
    program
}

/// An argument that has to be made in the VM it is passed to.
#[derive(Clone, Debug)]
enum Arg {
    V(Value),
    F32s(Vec<f32>),
    F64s(Vec<f64>),
    List(Vec<Value>),
    /// The buffer passed as an earlier argument.
    Same(usize),
}
use Arg::*;

fn pass(vm: &mut Vm, args: &[Arg]) -> Vec<Value> {
    let mut out = Vec::new();
    for arg in args {
        let v = match arg {
            Same(i) => Value::clone(&out[*i]),
            arg => make(vm, arg),
        };
        out.push(v);
    }
    out
}
fn make(vm: &mut Vm, arg: &Arg) -> Value {
    let (elem, values): (_, Vec<Value>) = match arg {
        V(v) => return v.clone(),
        Same(_) => unreachable!("handled by the caller"),
        List(x) => return Value::List(vm.heap_mut().list_from(x.clone()).unwrap()),
        F32s(x) => (BufferElem::F32, x.iter().map(|&x| Value::F32(x)).collect()),
        F64s(x) => (BufferElem::F64, x.iter().map(|&x| Value::F64(x)).collect()),
    };
    let mut data = BufferData::new(elem, values.len()).unwrap();
    for (i, v) in values.iter().enumerate() {
        data.set(i, v).unwrap();
    }
    Value::Buffer(vm.heap_mut().alloc_buffer_data(data).unwrap())
}

/// Bits and contents, so that NaNs compare and handles do not matter.
fn show(vm: &Vm, v: &Value) -> String {
    match v {
        Value::F32(x) => format!("f32 {:08x}", x.to_bits()),
        Value::F64(x) => format!("f64 {:016x}", x.to_bits()),
        Value::Quat(q) => format!("quat {:08x?}", q.map(f32::to_bits)),
        Value::Mat4(m) => format!("mat4 {:08x?}", m.map(f32::to_bits)),
        Value::Buffer(h) => {
            let b = vm.heap().buffer(*h).unwrap();
            let items: Vec<_> = (0..b.len()).map(|i| show(vm, &b.get(i).unwrap())).collect();
            format!("{items:?}")
        }
        Value::List(h) | Value::Tuple(h) => {
            let items = vm.heap().list(*h).unwrap().iter();
            format!("{:?}", items.map(|v| show(vm, v)).collect::<Vec<_>>())
        }
        Value::Object(h) => {
            let fields = vm.heap().object(*h).unwrap();
            let slots: Vec<_> = fields
                .iter()
                .map(|(k, v)| (k.as_str(), show(vm, v)))
                .collect();
            format!("{:?} {:?} {slots:?}", fields.shape(), fields.variant_tag())
        }
        Value::Closure(h) => {
            let closure = vm.heap().closure(*h).unwrap();
            let captured = closure.captures.iter().map(|&cell| {
                let v = vm.heap().cell(cell).unwrap();
                // The methods of an instance capture the instance.
                match v {
                    Value::Object(_) => "object".into(),
                    v => show(vm, v),
                }
            });
            format!("{} of {:?}", closure.function, captured.collect::<Vec<_>>())
        }
        v => match v.lanes() {
            Some(x) => format!(
                "vec {:08x?}",
                x.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
            ),
            None => format!("{v:?}"),
        },
    }
}

type Outcome = (Result<String, (String, usize, usize, usize)>, Vec<String>);

fn outcome(vm: &Vm, result: Result<Value, Fault>, args: &[Value]) -> Outcome {
    let result = result.map(|v| show(vm, &v)).map_err(|f| {
        let span = f.site.span;
        (format!("{:?}", f.reason), f.line, span.start, span.end)
    });
    (result, args.iter().map(|v| show(vm, v)).collect())
}

fn call(vm: &mut Vm, name: &str, args: &[Arg]) -> Outcome {
    let args = pass(vm, args);
    let id = vm.program().lookup(PATH, name).unwrap();
    let v = vm.call(id, &args);
    let result = match vm.fault() {
        Some(f) => Err(f.clone()),
        None => Ok(v.unwrap()),
    };
    outcome(vm, result, &args)
}

struct Tiers {
    program: Arc<Program>,
    jit: JitModule,
    image: LoadedAotImage,
    /// The same source in the other profiles.
    development: Vec<exits::Development>,
    /// Whether the host has the math functions of the prelude.
    math: bool,
}

impl Tiers {
    fn new(source: &str) -> Self {
        Self::in_profiles(|profile| in_profile(source, profile))
    }
    fn in_profiles(make: impl Fn(Profile) -> Program) -> Self {
        let others = [Profile::Dev, Profile::Debug];
        Self {
            development: others.map(|p| exits::Development::new(make(p))).into(),
            ..Self::of(make(Profile::Release))
        }
    }
    fn of(program: Program) -> Self {
        let program = Arc::new(program);
        let jit = JitModule::compile(program.clone()).unwrap();
        let report = compile_aot_image(&program).unwrap();
        let image = LoadedAotImage::from_bytes(&report.image_bytes).unwrap();
        assert!(image.fallback().is_none());
        Self {
            program,
            jit,
            image,
            development: Vec::new(),
            math: false,
        }
    }
    fn with_math(mut self) -> Self {
        self.math = true;
        self.development.iter_mut().for_each(|t| t.math = true);
        self
    }
    fn vm(&self) -> Vm {
        let mut vm = Vm::from_shared(self.program.clone(), Default::default()).unwrap();
        prepare(&mut vm, self.math);
        vm
    }
    fn image_vm(&self) -> Vm {
        let mut vm = Vm::from_shared(self.image.program().clone(), Default::default()).unwrap();
        prepare(&mut vm, self.math);
        vm
    }

    /// Run a sequence of calls on fresh machines of every kind.
    fn check(&self, calls: &[(&str, Vec<Arg>)]) -> Vec<Outcome> {
        let mut interpreter = self.vm();
        let expected: Vec<Outcome> = calls
            .iter()
            .map(|(name, args)| call(&mut interpreter, name, args))
            .collect();

        let mut hooked = self.vm();
        assert!(self.jit.install(&mut hooked));
        let mut image_hooked = self.image_vm();
        assert!(self.image.install(&mut image_hooked));
        let mut direct = self.vm();
        let mut image_direct = self.image_vm();
        for ((name, args), expected) in calls.iter().zip(&expected) {
            let what = format!("{name}{args:?}");
            assert_eq!(&call(&mut hooked, name, args), expected, "T1 in VM {what}");
            assert_eq!(
                &call(&mut image_hooked, name, args),
                expected,
                "T2-S in VM {what}"
            );

            let values = pass(&mut image_direct, args);
            let v = self.image.call_entry(&mut image_direct, name, &values);
            assert_eq!(
                &outcome(&image_direct, v, &values),
                expected,
                "T2-S direct {what}"
            );

            let id = self.program.lookup(PATH, name).unwrap();
            if self.jit.unsupported(id).is_none() {
                let values = pass(&mut direct, args);
                let v = self.jit.call(&mut direct, id, &values).unwrap();
                let v = self.jit.last_fault().map_or(Ok(v), Err);
                assert_eq!(&outcome(&direct, v, &values), expected, "T1 direct {what}");
            }
        }
        self.development.iter().for_each(|t| t.check(calls));
        expected
    }
}

fn int(n: i64) -> Arg {
    V(Value::Int(n))
}
fn f32(x: f32) -> Arg {
    V(Value::F32(x))
}
fn f64(x: f64) -> Arg {
    V(Value::F64(x))
}

#[test]
fn everything_is_native() {
    let t = Tiers::new(SOURCE);
    let mut interpreted: Vec<_> = t
        .program
        .mir()
        .functions
        .iter()
        .filter_map(|(id, f)| Some(format!("{}: {}", f.name, t.jit.unsupported(id)?)))
        .collect();
    interpreted.sort();
    assert_eq!(
        interpreted,
        ["<init>: module initializer"]
    );
    let simd: Vec<_> = (t.program.mir().functions.iter())
        .filter(|(id, _)| t.jit.eligibility().simd.contains(id))
        .map(|(_, f)| f.name.as_str())
        .collect();
    assert_eq!(simd, ["signal", "blend", "level", "clear"]);
}

#[test]
fn scalars_agree() {
    let t = Tiers::new(SOURCE);
    let ints = [0, 1, -1, 3, 4, 63, 64, 65, -70, i64::MAX, i64::MIN];
    let floats = [
        0.0,
        -0.0,
        1.5,
        -7.25,
        1e300,
        -1e-310,
        9.3e18,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        -f64::NAN,
        f64::from_bits(0x7ff0_dead_beef_0001),
    ];
    let mut calls = Vec::new();
    for a in ints {
        for b in ints {
            for name in ["ints", "divide", "compare"] {
                calls.push((name, vec![int(a), int(b)]));
            }
        }
    }
    for a in floats {
        for b in floats {
            for name in ["floats", "order", "math"] {
                calls.push((name, vec![f64(a), f64(b)]));
            }
            calls.push(("singles", vec![f32(a as f32), f32(b as f32)]));
        }
        calls.push(("narrow", vec![f64(a)]));
        calls.push(("truncate", vec![f64(a)]));
        calls.push(("widen", vec![int(3), f32(a as f32)]));
        calls.push((
            "widen",
            vec![int(i64::MAX), f32(f32::from_bits(0xff80_0001))],
        ));
    }
    t.check(&calls);
}

#[test]
fn vectors_objects_and_enums_agree() {
    let t = Tiers::new(SOURCE);
    let v = |x: &[f32]| {
        V(match *x {
            [x, y] => Value::Vec2([x, y]),
            [x, y, z, w] => Value::Vec4(Rc::new([x, y, z, w])),
            _ => unreachable!(),
        })
    };
    let nan = f32::from_bits(0xffc0_1234);
    let mut calls = vec![
        ("quad", vec![v(&[1.0, 5.0, nan, -0.0]), f32(0.0)]),
        ("quad", vec![v(&[1.0, 5.0, 9.0, 1e38]), f32(1e-3)]),
        ("same", vec![v(&[1.0, 0.0]), v(&[1.0, -0.0])]),
        ("same", vec![v(&[1.0, nan]), v(&[1.0, nan])]),
        ("same", vec![v(&[1.0, 2.0]), v(&[1.0, 3.0])]),
    ];
    for n in 0..4 {
        for (a, b) in [
            (1.5, 2.5),
            (nan, 1.0),
            (0.0, 0.0),
            (1.0, nan),
            (0.0, f32::INFINITY),
        ] {
            calls.push(("route", vec![f32(a), f32(b), int(n)]));
            calls.push(("turn", vec![v(&[a, b]), int(n)]));
        }
    }
    for n in [0, 1, 2, 3, 5, 40, 200] {
        for name in [
            "lanes", "spin", "drive", "power", "gear_of", "linked", "grows", "pick", "orders",
        ] {
            calls.push((name, vec![int(n)]));
        }
    }
    let out = t.check(&calls);
    assert!(
        out.iter().any(|o| o.0.is_err()),
        "`linked(0)` reads through null"
    );
}

#[test]
fn buffers_agree_at_every_length_and_bound() {
    let t = Tiers::new(SOURCE);
    let mut calls = Vec::new();
    for n in [0i64, 1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 33, 100] {
        let x: Vec<f32> = (0..n).map(|i| i as f32 * 0.37 - 3.0).collect();
        let y: Vec<f32> = (0..n)
            .map(|i| {
                if i == 6 {
                    f32::from_bits(0xffc0_0001)
                } else {
                    1.0 / (i as f32 + 0.1)
                }
            })
            .collect();
        calls.push(("signal", vec![int(n)]));
        calls.push(("bytes", vec![int(n)]));
        calls.push(("make", vec![int(n)]));
        // Shorter, exact and past the end: the stores before a fault stay.
        for upto in [n - 1, n, n + 1, n + 6] {
            let args = vec![F32s(x.clone()), F32s(y.clone()), int(upto), f32(2.5)];
            calls.push(("blend", args));
            calls.push((
                "blend",
                vec![F32s(y.clone()), Same(0), int(upto), f32(-0.5)],
            ));
            let args = vec![
                F32s(x.clone()),
                F32s(y[..n as usize / 2].to_vec()),
                int(upto),
                f32(0.1),
            ];
            calls.push(("blend", args));
        }
        let d: Vec<f64> = (0..n).map(|i| (i * i) as f64 * 0.1).collect();
        calls.push(("smooth", vec![F64s(d.clone()), int(n)]));
        calls.push(("level", vec![F64s(d.clone()), F64s(d.clone()), f64(0.3)]));
        calls.push((
            "level",
            vec![
                F64s(d.clone()),
                F64s(d[..n as usize / 2].to_vec()),
                f64(4.0),
            ],
        ));
        for from in [0, 1, -1, n - 5, i64::MAX, i64::MIN] {
            for v in [2.0, -f32::NAN] {
                calls.push(("clear", vec![F32s(x.clone()), int(from), f32(v)]));
            }
        }
        calls.push(("smooth", vec![F64s(d), int(n + 1)]));
        for i in [-1, 0, n - 1, n, i64::MAX, i64::MIN] {
            calls.push(("peek", vec![F32s(x.clone()), int(i)]));
            calls.push(("poke", vec![F32s(x.clone()), int(i), f32(7.0)]));
        }
    }
    calls.push(("make", vec![int(-1)]));
    calls.push(("make", vec![int(i64::MAX)]));
    let out = t.check(&calls);
    assert!(out.iter().any(|o| o.0.is_err()));
}

#[test]
fn globals_nested_calls_and_faults_agree() {
    let t = Tiers::new(SOURCE);
    let mut calls = Vec::new();
    for n in [3, 10, 0, 25] {
        for name in ["count", "warm", "listy", "through", "fib"] {
            calls.push((name, vec![int(n.min(15))]));
        }
    }
    for name in ["bad_list", "deep_fault", "forever"] {
        calls.push((name, vec![int(2)]));
        calls.push(("count", vec![int(4)]));
    }
    let out = t.check(&calls);
    assert_eq!(out.iter().filter(|o| o.0.is_err()).count(), 3);
}

/// Every byte of an image either loads to the same program or is refused.
#[test]
fn a_damaged_image_is_refused() {
    let report = compile_aot_image(&program(SOURCE)).unwrap();
    let mut bytes = report.image_bytes;
    for at in (0..bytes.len()).step_by(997) {
        bytes[at] ^= 0x40;
        assert!(LoadedAotImage::from_bytes(&bytes).is_err(), "byte {at}");
        bytes[at] ^= 0x40;
    }
    assert!(LoadedAotImage::from_bytes(&bytes[..bytes.len() - 1]).is_err());
    assert!(LoadedAotImage::from_bytes(&bytes).is_ok());
}

#[test]
fn machines_on_other_threads_share_one_image() {
    let report = compile_aot_image(&program(SOURCE)).unwrap();
    let image = Arc::new(LoadedAotImage::from_bytes(&report.image_bytes).unwrap());
    let runs: Vec<_> = (0..4)
        .map(|_| {
            let image = image.clone();
            std::thread::spawn(move || {
                let mut vm =
                    Vm::from_shared(image.program().clone(), Default::default()).unwrap();
                call_image(&image, &mut vm, "power", 60)
            })
        })
        .collect();
    let results: Vec<_> = runs.into_iter().map(|t| t.join().unwrap()).collect();
    assert!(results.windows(2).all(|w| w[0] == w[1]));
}
fn call_image(image: &LoadedAotImage, vm: &mut Vm, name: &str, n: i64) -> String {
    let v = image.call_entry(vm, name, &[Value::Int(n)]).unwrap();
    show(vm, &v)
}
