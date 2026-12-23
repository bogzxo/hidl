//! Compiled constructors make all of an instance at once. It is the one the
//! interpreter makes, and what goes wrong on the way goes wrong as it does there.
use super::exits::{Development, deep};
use super::*;
use hidl_runtime::vm::{Limits, Reason};

const SOURCE: &str = include_str!("../fixtures/making.hor");

fn calls() -> Vec<(&'static str, Vec<Arg>)> {
    let text = |x: &str| V(Value::Text(x.into()));
    let null = || V(Value::Null);
    vec![
        ("point", vec![f32(1.5), f32(-0.0)]),
        ("point", vec![f32(f32::NAN), f32(2.0)]),
        ("sums", vec![int(5)]),
        ("named", vec![f32(3.0)]),
        ("whole", vec![int(7)]),
        ("whole", vec![int(0)]),
        ("whole", vec![int(i64::MAX)]),
        ("loose", vec![int(3)]),
        ("loose", vec![null()]),
        ("loose", vec![text("x")]),
        ("said", vec![text("x")]),
        ("said", vec![int(1)]),
        ("said", vec![null()]),
        ("passed", vec![f32(1.0), f32(2.0)]),
        ("passed", vec![int(1), f64(2.0)]),
        ("passed", vec![f32(1.0), text("x")]),
        ("passed", vec![null(), f32(1.0)]),
        ("moods", vec![int(4)]),
        ("sleepers", vec![int(4)]),
        ("bare", vec![]),
        ("empty", vec![]),
        ("held", vec![int(4)]),
        ("reads", vec![int(4)]),
        ("chain", vec![int(4)]),
    ]
}
fn development() -> [Development; 2] {
    [Profile::Dev, Profile::Debug].map(|p| Development::new(in_profile(SOURCE, p)))
}

#[test]
fn constructors_are_compiled() {
    for profile in [Profile::Release, Profile::Dev] {
        let program = Rc::new(in_profile(SOURCE, profile));
        let jit = JitModule::compile(program.clone()).unwrap();
        let why = |name: &str| jit.unsupported(program.lookup(PATH, name).unwrap());
        for name in [
            "Point", "Named", "Whole", "Loose", "Moody", "Sleeper", "Bare", "Empty", "chain",
            "sums",
        ] {
            assert_eq!(why(name), None, "{name} in {profile:?}");
        }
        for name in ["Holder", "Reads"] {
            assert!(why(name).is_some(), "{name} in {profile:?}");
        }
    }
}

#[test]
fn instances_are_the_same() {
    for t in development() {
        t.check(&calls());
    }
}

#[test]
fn a_constructor_stops_where_the_interpreter_does() {
    for t in development() {
        for (name, args) in calls() {
            t.sweep(name, &args, 1, 1);
        }
    }
}

#[test]
fn release_makes_the_same() {
    let program = Rc::new(in_profile(SOURCE, Profile::Release));
    let jit = JitModule::compile(program.clone()).unwrap();
    let make = || Vm::from_shared(program.clone(), Limits::default()).unwrap();
    let (mut plain, mut native) = (make(), make());
    assert!(jit.install(&mut native));
    for (name, args) in calls() {
        let [a, b] = [&mut plain, &mut native].map(|vm| {
            let id = vm.program().lookup(PATH, name).unwrap();
            let args = pass(vm, &args);
            let out = vm.call(id, &args);
            let fault = vm.fault().map(|f| (f.reason.clone(), f.site, f.line));
            let seen = out.ok().map(|v| deep(vm, &v, 6));
            vm.abandon();
            (seen, fault)
        });
        assert_eq!(a, b, "{name}{args:?}");
    }
}

/// A heap that is full before the constructor is done.
#[test]
fn a_full_heap_is_the_same_fault() {
    for t in development() {
        let mut ends = [0; 2];
        for heap in (40_000..60_000).step_by(97) {
            let limits = Limits {
                heap_bytes: heap,
                ..Limits::default()
            };
            let mut full = vec![];
            for vm in &mut t.vms(limits) {
                let id = vm.program().lookup(PATH, "chain").unwrap();
                let out = vm.call(id, &[Value::Int(30)]);
                full.push(vm.fault().is_some_and(|f| f.reason == Reason::Heap));
                assert!(out.is_ok() || full.last() == Some(&true), "{out:?}");
            }
            // Compiled code needs no closure to call a function by its name.
            assert!(full[0] || !full.contains(&true), "{heap} bytes {full:?}");
            ends[usize::from(full[0])] += 1;
        }
        assert!(ends.iter().all(|&n| n > 0), "{ends:?}");
    }
}
