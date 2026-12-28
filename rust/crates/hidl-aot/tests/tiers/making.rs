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
        let program = Arc::new(in_profile(SOURCE, profile));
        let jit = JitModule::compile(program.clone()).unwrap();
        let why = |name: &str| jit.unsupported(program.lookup(PATH, name).unwrap());
        for name in [
            "Point", "Named", "Whole", "Loose", "Moody", "Sleeper", "Bare", "Empty", "chain",
            "sums",
        ] {
            assert_eq!(why(name), None, "{name} in {profile:?}");
        }
        for name in ["Holder", "Reading"] {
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

in_each_profile! { a_constructor_stops_where_the_interpreter_does: Dev Debug; }
fn a_constructor_stops_where_the_interpreter_does(profile: Profile) {
    let t = Development::new(in_profile(SOURCE, profile));
    for (name, args) in calls() {
        t.sweep(name, &args, 1, 1);
    }
}

#[test]
fn release_makes_the_same() {
    let program = Arc::new(in_profile(SOURCE, Profile::Release));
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
    const STEP: usize = 97;
    for t in development() {
        let mut ends = [0; 2];
        // The most each of them had without getting by.
        let mut too_little = [0; 4];
        for heap in (40_000..60_000).step_by(STEP) {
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
            for (most, _) in too_little.iter_mut().zip(&full).filter(|(_, full)| **full) {
                *most = heap;
            }
            ends[usize::from(full[0])] += 1;
        }
        // Compiled code needs no closure to call a function by its name, so it is content with less as long as there is
        // room. When the heap fills it goes on in the interpreter, which tidies up and needs those closures too. By then
        // the two have made different things, so compiled code may miss the end by one step, and never by more.
        assert!(too_little.iter().all(|&most| most <= too_little[0] + STEP), "{too_little:?}");
        let mut used = vec![];
        for vm in &mut t.vms(Limits::default()) {
            let id = vm.program().lookup(PATH, "chain").unwrap();
            vm.call(id, &[Value::Int(30)]).unwrap();
            used.push(vm.heap().used_bytes());
        }
        assert!(used.iter().all(|&bytes| bytes <= used[0]), "{used:?}");
        assert!(ends.iter().all(|&n| n > 0), "{ends:?}");
    }
}
