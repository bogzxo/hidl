//! What the scripts of games do most often is compiled in a way of its own. It
//! gives what the interpreter gives.
use super::exits::Development;
use super::lists::checked;
use super::*;
use hidl_runtime::bindings::{EffectInterceptor, Result as Hosted};
use hidl_runtime::{Heap, vm::Limits};
use std::{cell::RefCell, rc::Rc as Shared};

const SOURCE: &str = include_str!("../fixtures/games.hor");

fn tiers() -> Tiers {
    Tiers::in_profiles(|profile| checked(SOURCE, profile))
}
fn floats() -> [f64; 16] {
    [
        0.0,
        -0.0,
        0.5,
        1.0,
        -1.5,
        2.5,
        0.1,
        -7.25,
        1e300,
        -1e-310,
        9.3e18,
        16_777_217.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::from_bits(0xfff8_dead_beef_0001),
    ]
}
fn numbers() -> Vec<(&'static str, Vec<Arg>)> {
    let short = |x: f64| f32(x as f32);
    let mut calls = Vec::new();
    for x in floats() {
        for which in 0..11 {
            calls.push(("one", vec![int(which), short(x)]));
            calls.push(("wide", vec![int(which), f64(x)]));
        }
        for y in floats() {
            calls.push(("two", vec![short(x), short(y)]));
            calls.push(("both", vec![f64(x), short(y)]));
            for z in [0.0, -1.0, 0.3, f64::INFINITY, f64::NAN] {
                calls.push(("three", vec![short(x), short(y), short(z)]));
                calls.push(("mixed", vec![f64(x), f64(y), f64(z)]));
            }
        }
        calls.push(("handed", vec![short(x)]));
        calls.push(("angles", vec![f64(x)]));
        calls.push(("loose", vec![f64(x)]));
    }
    let whole = [0, 1, -1, 7, i64::MAX, i64::MIN, 1 << 53 | 1];
    for x in whole {
        for y in whole {
            calls.push(("whole", vec![int(x), int(y), int(3)]));
        }
        calls.push(("rounded", vec![int(x)]));
        calls.push(("turned", vec![int(x)]));
        calls.push(("loose", vec![int(x)]));
    }
    calls.push(("loose", vec![V(Value::Null)]));
    calls
}
fn games() -> Vec<(&'static str, Vec<Arg>)> {
    let mut calls = vec![
        ("far", vec![f32(3.0)]),
        ("literals", vec![int(3)]),
        ("wrong", vec![V(Value::Int(3))]),
        ("wrong", vec![V(Value::Null)]),
    ];
    for n in 0..8 {
        for name in [
            "out_of", "grown", "replaced", "units", "moods", "loot", "missing", "arms",
        ] {
            calls.push((name, vec![int(n)]));
        }
        calls.push(("levels", vec![int(n + 1)]));
    }
    calls.push(("levels", vec![int(60)]));
    calls.push(("units", vec![int(40)]));
    calls
}

#[test]
fn the_scripts_of_games_are_compiled() {
    for profile in [Profile::Release, Profile::Dev] {
        let program = Arc::new(checked(SOURCE, profile));
        let jit = JitModule::compile(program.clone()).unwrap();
        for name in [
            "one", "wide", "whole", "two", "three", "at", "near", "grow", "twice", "levels",
            "out_of", "turn", "units", "moods", "loot", "tick", "literals", "early", "skipping",
            "either",
        ] {
            let mut functions = program.mir().functions.iter();
            let (id, _) = functions.find(|(_, f)| f.name == name).unwrap();
            assert_eq!(jit.unsupported(id), None, "{name} in {profile:?}");
        }
    }
}

#[test]
fn math_functions_agree() {
    let seen = tiers().with_math().check(&numbers());
    // Which zero and which NaN is the same on every processor.
    let of = |name: &str, args: &[Arg]| {
        let calls = numbers();
        let same = |(at, given): &(&str, Vec<Arg>)| {
            *at == name && format!("{given:?}") == format!("{args:?}")
        };
        seen[calls.iter().position(same).unwrap()]
            .0
            .clone()
            .unwrap()
    };
    assert_eq!(of("one", &[int(0), f32(-1.5)]), "f32 7fc00000");
    assert_eq!(of("one", &[int(4), f32(2.5)]), "f32 40400000");
    let zeros = of("two", &[f32(0.0), f32(-0.0)]);
    assert!(zeros.contains("f32 80000000"), "{zeros}");
    let nan = of("two", &[f32(f64::NAN as f32), f32(0.5)]);
    assert!(
        nan.starts_with("[\"f32 3f000000\", \"f32 3f000000\""),
        "{nan}"
    );
}

#[test]
fn methods_cases_and_texts_agree() {
    tiers().with_math().check(&games());
}

/// `return`, `break` and `continue` in the block of an arm leave the function or
/// the loop around it.
#[test]
fn an_arm_can_leave() {
    let calls: Vec<_> = (0..9).map(|n| ("arms", vec![int(n)])).collect();
    let seen = tiers().check(&calls);
    for (n, expected) in [
        (1, [1, 1, 237, 3, 347, 4, 0, -1]),
        (3, [3, 1, 33, 2, 33, 4, 2, 6]),
        (8, [8, 1, 16, 2, -8, 4, 2345, 10]),
    ] {
        let expected = expected.map(|n| format!("Int({n})"));
        assert_eq!(seen[n].0.clone().unwrap(), format!("{expected:?}"));
    }
}

/// A number written out in the source is the float a parameter wants, also if
/// only the running call finds out which function it is. A calculated one is not.
#[test]
fn written_numbers_fit_a_call_of_anything() {
    let names = ["computed", "too_large", "fraction"];
    let mut calls = vec![("unknown", vec![int(3)]), ("known", vec![int(3)])];
    calls.extend(names.map(|name| (name, vec![int(3)])));
    let seen = tiers().check(&calls);
    let texts = seen[0].0.clone().unwrap();
    assert_eq!(texts, seen[1].0.clone().unwrap());
    assert!(texts.contains("16777216 16777217 0 16777214"), "{texts}");
    for (at, name) in names.iter().enumerate() {
        let (why, ..) = seen[at + 2].0.clone().unwrap_err();
        assert!(why.contains("Boundary"), "{name} {why}");
    }
}

/// A field, an entry and an element take what they are declared to hold, also if
/// only the running program knows what is written to.
#[test]
fn a_write_to_anything_checks_the_type() {
    let mut calls = vec![("write", vec![int(3)])];
    calls.extend((0..10).map(|which| ("misfit", vec![int(which)])));
    let seen = tiers().check(&calls);
    let texts = seen[0].0.clone().unwrap();
    assert!(texts.contains("2.2 3 4 7.4 -1.9 0.1 16777216"), "{texts}");
    for (which, (result, _)) in seen[1..].iter().enumerate() {
        let (why, line, ..) = result.clone().unwrap_err();
        let kind = if (5..8).contains(&which) {
            "Boundary"
        } else {
            "Field"
        };
        assert!(why.starts_with(kind), "{which} {why}");
        let written = SOURCE.lines().nth(line - 1).unwrap();
        assert!(
            written.contains(&format!("{} => {{", which)) || which == 9,
            "{which} {written}"
        );
    }
}

fn stops_where_the_interpreter_does(calls: &[(&str, i64, usize)]) {
    let mut t = Development::new(checked(SOURCE, Profile::Dev));
    t.math = true;
    for &(name, n, by) in calls {
        t.sweep(name, &[int(n)], 1, by);
    }
}
#[test]
fn levels_stop_where_the_interpreter_does() {
    stops_where_the_interpreter_does(&[("levels", 3, 37), ("out_of", 1, 1), ("grown", 1, 1), ("replaced", 1, 1)]);
}
#[test]
fn loot_stops_where_the_interpreter_does() {
    stops_where_the_interpreter_does(&[("units", 3, 1), ("loot", 2, 1), ("missing", 4, 1), ("literals", 2, 1)]);
}
#[test]
fn arms_stop_where_the_interpreter_does() {
    stops_where_the_interpreter_does(&[("arms", 4, 1), ("unknown", 2, 1), ("write", 2, 1)]);
}

/// A host with a function of its own by one of the names keeps it.
#[test]
fn another_function_of_the_host_is_called() {
    let source =
        "func half(x: f32): f32 => sqrt(x) + 1.0;\nfunc outer(x: f32): f32 => half(x) * 2.0;";
    let program = Arc::new(in_profile(source, Profile::Dev));
    let jit = JitModule::compile(program.clone()).unwrap();
    for native in [false, true] {
        let mut vm = Vm::from_shared(program.clone(), Limits::default()).unwrap();
        assert!(!native || jit.install(&mut vm));
        vm.bindings_mut()
            .install_stateless_effect("sqrt", &[("x", "f64")], "f64", |_, _, args| match args {
                [Value::F32(x)] => Ok(Value::F32(x * 0.5)),
                _ => panic!("{args:?}"),
            })
            .unwrap();
        assert_eq!(
            call(&mut vm, "outer", &[f32(8.0)]).0.unwrap(),
            "f32 41200000"
        );
        assert!(vm.bindings_mut().install_math().is_err());
    }
}

/// A recording has nothing about what only calculates.
#[test]
fn a_recording_leaves_math_out() {
    struct Seen(Shared<RefCell<Vec<&'static str>>>);
    impl EffectInterceptor for Seen {
        fn before_effect(
            &mut self,
            name: &'static str,
            _: u64,
            _: &mut Heap,
            _: &[Value],
        ) -> Option<Hosted<Value>> {
            self.0.borrow_mut().push(name);
            None
        }
        fn after_effect(
            &mut self,
            _: &'static str,
            _: u64,
            _: &Heap,
            _: &[Value],
            _: &Hosted<Value>,
            _: bool,
        ) {
        }
    }
    let program = Arc::new(in_profile(
        "func go(x: f32): f32 { destroy(x); sqrt(x) }",
        Profile::Dev,
    ));
    let jit = JitModule::compile(program.clone()).unwrap();
    for native in [false, true] {
        let mut vm = Vm::from_shared(program.clone(), Limits::default()).unwrap();
        prepare(&mut vm, true);
        vm.bindings_mut()
            .install_stateless_effect("destroy", &[("x", "f64")], "f64", |_, _, _| Ok(Value::Null))
            .unwrap();
        let seen = Shared::new(RefCell::new(Vec::new()));
        vm.bindings_mut().set_effect_interceptor(Seen(seen.clone()));
        assert!(!native || jit.install(&mut vm));
        assert_eq!(call(&mut vm, "go", &[f32(4.0)]).0.unwrap(), "f32 40000000");
        assert_eq!(*seen.borrow(), ["destroy"], "{native}");
    }
}

/// An angle is a value of its own in compiled code, with the digits the interpreter gives it.
#[test]
fn angles_are_compiled_and_agree() {
    const ANGLES: &str = include_str!("../fixtures/angles.hor");
    let program = Arc::new(checked(ANGLES, Profile::Release));
    let jit = JitModule::compile(program.clone()).unwrap();
    for (id, function) in program.mir().functions.iter() {
        if !["<init>", "loose", "Turner", "maybe"].contains(&function.name.as_str()) {
            assert_eq!(jit.unsupported(id), None, "{}", function.name);
        }
    }
    let degrees = |x: f64| V(Value::Degrees(x));
    let mut calls = Vec::new();
    for x in floats() {
        for y in floats() {
            for which in 0..19 {
                calls.push(("turned", vec![int(which), f64(x), f32(y as f32)]));
            }
            for which in 0..6 {
                calls.push(("number", vec![int(which), f64(x), f32(y as f32)]));
            }
        }
        calls.push((
            "facing",
            vec![V(Value::Quat(Rc::new([0.0, 0.6, 0.0, 0.8]))), degrees(x)],
        ));
        calls.push(("spun", vec![int(20), degrees(x)]));
        calls.push(("maybe", vec![degrees(x)]));
        calls.push(("loose", vec![degrees(x)]));
        calls.push(("loose", vec![f64(x)]));
    }
    calls.push(("maybe", vec![V(Value::Null)]));
    let tiers = Tiers::in_profiles(|profile| checked(ANGLES, profile)).with_math();
    let seen = tiers.check(&calls);
    let straight = calls.iter().position(|(name, given)| {
        *name == "turned" && format!("{given:?}") == format!("{:?}", [int(0), f64(1.0), f32(0.0)])
    });
    let straight = seen[straight.unwrap()].0.clone().unwrap();
    assert!(straight.contains("90"), "{straight}");
}
