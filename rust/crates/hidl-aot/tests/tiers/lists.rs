//! Typed lists under `typing: checked`: the same results, faults and effects on
//! every tier, and no way for a value of another type to be read as one.
use super::*;
use hidl_compiler::compile_report;
use hidl_compiler::mir::Op;
use hidl_compiler::types::TypingMode;

const LISTS: &str = include_str!("../fixtures/lists.hor");

pub(super) fn checked(source: &str, profile: Profile) -> Program {
    let sources = [Module { path: PATH, source }];
    let output = compile_report(&sources, profile, TypingMode::Checked);
    let errors: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|d| d.severity.is_error())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    output.program.expect("no errors")
}
fn tiers() -> Tiers {
    Tiers::in_profiles(|profile| checked(LISTS, profile))
}
fn ints(x: &[i64]) -> Arg {
    List(x.iter().map(|&n| Value::Int(n)).collect())
}
fn singles(x: &[f32]) -> Arg {
    List(x.iter().map(|&x| Value::F32(x)).collect())
}
fn vec2s(x: &[[f32; 2]]) -> Arg {
    List(x.iter().map(|&x| Value::Vec2(x)).collect())
}

/// Which function a variable has first says nothing about the ones it gets later.
#[test]
fn a_variable_takes_another_function() {
    const PICKS: &str = "
func one(): int => 1;
func local(n: int): int { var pick = one; if n > 1 { pick = () => n * 10; } let sum = pick() + 1; sum }
func later(n: int): int { var pick = () => n; for i in 0..3 { pick = () => i + n; } pick() }
func add(n: int): int => n + 1;
func each(n: int): int {
    var change = (x: int) => x + 1;
    var named = add;
    if n > 1 { change = (x: int) => x * n; named = change; }
    let (all, more) = ([1, 2, 3].map(change), [1, 2, 3].map(named));
    all[0] + all[1] + all[2] + more[2] * 100
}
var kept = one;
func keep(n: int): int { kept = () => n; kept() }
";
    let t = Tiers::in_profiles(|profile| checked(PICKS, profile));
    let calls = [("local", 1, 2), ("local", 2, 21), ("later", 2, 4), ("each", 1, 409), ("each", 2, 612), ("keep", 7, 7)];
    let all = t.check(&calls.map(|(name, n, _)| (name, vec![int(n)])));
    for ((name, n, wanted), (got, _)) in calls.into_iter().zip(all) {
        assert_eq!(got, Ok(format!("Int({wanted})")), "{name}({n})");
    }
}

#[test]
fn only_what_uses_a_dynamic_value_is_interpreted() {
    let t = tiers();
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
        [
            "<init>: module initialiser",
            "Body: parameter 1 has no type",
        ]
    );
}

#[test]
fn loops_over_every_element_type_agree() {
    let t = tiers();
    let nan = f32::from_bits(0xffc0_1234);
    let mut calls = Vec::new();
    for n in [0usize, 1, 2, 3, 7, 40] {
        let x = |i: usize| i as f32 * 0.37 - 2.0;
        let floats: Vec<_> = (0..n).map(|i| Value::F64(f64::from(x(i)) * 1e9)).collect();
        let bools = (0..n).map(|i| Value::Bool(i % 3 != 1)).collect();
        let threes = (0..n).map(|i| Value::Vec3([x(i), 1.0, nan])).collect();
        let fours = (0..n).map(|i| Value::Vec4(Rc::new([x(i), 1.0, nan, -0.0])));
        let numbers: Vec<i64> = (0..n as i64).map(|i| i * 7 % 5).collect();
        let lanes: Vec<_> = (0..n).map(|i| [x(i), -x(i)]).collect();
        calls.extend([
            ("sum_ints", vec![ints(&numbers)]),
            ("sum_floats", vec![List(floats)]),
            (
                "sum_singles",
                vec![singles(&(0..n).map(x).collect::<Vec<_>>())],
            ),
            ("count", vec![List(bools)]),
            ("centre2", vec![vec2s(&lanes)]),
            ("centre3", vec![List(threes)]),
            ("centre4", vec![List(fours.collect())]),
            ("scale", vec![singles(&[nan; 3][..n.min(3)]), f32(2.0)]),
            (
                "scale",
                vec![singles(&(0..n).map(x).collect::<Vec<_>>()), f32(1.5)],
            ),
            ("prefix", vec![ints(&numbers)]),
            ("swap", vec![vec2s(&lanes)]),
            ("evens", vec![ints(&numbers)]),
            ("nans", vec![singles(&[1.0, nan, f32::INFINITY])]),
            ("quads", vec![int(n as i64)]),
            ("impacts", vec![int(n as i64)]),
            ("impact", vec![int(n as i64)]),
            ("pairs", vec![int(n as i64)]),
            ("orders", vec![int(n as i64)]),
            ("literal", vec![int(n as i64)]),
            ("long", vec![int(n as i64)]),
        ]);
    }
    for (call, out) in calls.iter().zip(t.check(&calls)) {
        assert!(out.0.is_ok(), "{call:?}: {out:?}");
    }
}

#[test]
fn an_index_outside_faults_alike() {
    let t = tiers();
    let xs = || ints(&[3, 5, 8]);
    let mut calls = Vec::new();
    for i in [0, 1, 2, 3, 4, -1, -3, i64::MIN, i64::MAX, 1 << 60] {
        calls.push(("at", vec![xs(), int(i)]));
        calls.push(("from_end", vec![xs(), int(i)]));
        calls.push(("put", vec![xs(), int(i), int(9)]));
        calls.push(("bump", vec![xs(), int(i), int(9)]));
    }
    let faults = t.check(&calls).iter().filter(|o| o.0.is_err()).count();
    assert_eq!(faults, 4 * 7);

    let calls = [
        ("last", vec![ints(&[])]),
        ("last", vec![xs()]),
        ("size", vec![xs()]),
        ("drain", vec![xs(), int(2)]),
        // The elements popped before the fault stay popped.
        ("drain", vec![xs(), int(4)]),
        ("overrun", vec![xs(), int(3)]),
        ("overrun", vec![xs(), int(5)]),
        ("shared", vec![int(1)]),
        ("shared", vec![int(3)]),
        ("gears", vec![int(1)]),
        ("gears", vec![int(3)]),
        ("hole", vec![int(3)]),
        ("hole", vec![int(4)]),
        ("through_null", vec![]),
    ];
    let out = t.check(&calls);
    let faulted: Vec<_> = out.iter().map(|o| o.0.is_err()).collect();
    assert_eq!(
        faulted,
        [
            true, false, false, false, true, false, true, false, true, false, true, false, true,
            true
        ]
    );
    let reason = |i: usize| &out[i].0.as_ref().unwrap_err().0;
    assert_eq!(reason(0), "Bounds { index: -1, length: 0 }");
    assert_eq!(reason(6), "Bounds { index: 3, length: 3 }");
    assert_eq!(out[6].1[0], r#"["Int(0)", "Int(1)", "Int(2)"]"#);
}

#[test]
fn values_that_do_not_go_together_are_named() {
    let t = Tiers::in_profiles(|profile| {
        checked(
            "class Shut { public: var door: int = 3; }
             func plus(a: dynamic, b: dynamic): dynamic => a + b;
             func less(a: dynamic, b: dynamic): dynamic => a < b;
             func of(a: dynamic, b: dynamic): dynamic => a[b];
             func set(a: dynamic, b: dynamic) { a[b] = 1; }
             func call(a: dynamic): dynamic => a(1);
             func call_two(): dynamic { let two: dynamic = (a: int, b: int) => a + b; two(1) }
             func call_field(): dynamic { let me: dynamic = Shut(); me.door(1) }
             func each(a: dynamic) { for x in a { println(x); } }
             func minus(a: dynamic): dynamic => -a;
             func map_of(b: dynamic): dynamic { let m: dynamic = new { a: 1 }; m[b] }",
            profile,
        )
    });
    let null = || V(Value::Null);
    let list = || ints(&[3]);
    let calls = [
        ("plus", vec![null(), int(1)]),
        ("plus", vec![list(), int(1)]),
        ("less", vec![int(1), null()]),
        ("of", vec![list(), null()]),
        ("of", vec![int(1), int(0)]),
        ("of", vec![null(), int(0)]),
        ("set", vec![null(), int(0)]),
        ("set", vec![list(), null()]),
        ("map_of", vec![int(1)]),
        ("call", vec![null()]),
        ("call_two", vec![]),
        ("call_field", vec![]),
        ("each", vec![int(4)]),
        ("each", vec![null()]),
        ("minus", vec![null()]),
    ];
    let wanted = [
        "`+` can't be used with null and an int. Something",
        "`+` can't be used with a list and an int.",
        "`<` can't be used with an int and null.",
        "The place in a list is an int, not null.",
        "Brackets take something from a list, a map or a text, not from an int.",
        "`null` holds nothing to take with brackets.",
        "`null` holds nothing to take with brackets.",
        "The place in a list is an int, not null.",
        "The key of an object is a text, not an int.",
        "Only a function can be called, and this is null.",
        "This function takes 2 values and is given 1.",
        "Only a function can be called, and this is an int.",
        "A loop goes over a list, a map or a text, not over an int.",
        "A loop goes over a list, a map or a text, not over null.",
        "A `-` stands in front of a number, not of null.",
    ];
    for ((outcome, call), wanted) in t.check(&calls).iter().zip(&calls).zip(wanted) {
        let reason = &outcome.0.as_ref().unwrap_err().0;
        assert!(reason.contains(wanted), "{call:?} {reason}");
    }
}

#[test]
fn a_list_may_change_while_it_is_walked() {
    let t = tiers();
    let mut calls = Vec::new();
    for xs in [
        &[][..],
        &[1],
        &[4, 2],
        &[3, 1, 4, 1, 5],
        &[2, 7, 1, 8, 2, 8, 1, 8],
    ] {
        for name in ["echo", "eat", "rewrite", "shrink", "shrink_elsewhere"] {
            calls.push((name, vec![ints(xs)]));
        }
        for n in [0, 1, 5, 100] {
            calls.push(("alias", vec![ints(xs), int(n)]));
            calls.push(("refill", vec![int(n)]));
        }
    }
    let out = t.check(&calls);
    // `echo` visits the elements it started with, not the ones it adds.
    let echo = calls.iter().zip(&out).filter(|(c, _)| c.0 == "echo");
    let lengths: Vec<_> = echo.map(|(_, o)| o.0.clone().unwrap()).collect();
    assert_eq!(lengths, ["Int(0)", "Int(1)", "Int(4)", "Int(8)", "Int(14)"]);
    // Reading past an element taken off by the body itself or by a callee.
    let shrunk = |name: &str| {
        let i = calls.iter().rposition(|c| c.0 == name).unwrap();
        out[i].0.as_ref().unwrap_err().0.clone()
    };
    assert_eq!(shrunk("shrink"), "Bounds { index: 7, length: 7 }");
}

/// A host that takes elements off a list it kept does so at a bad moment, but no
/// tier reads behind the end.
#[test]
fn a_host_that_shortens_a_walked_list_is_noticed() {
    let source = "func walk(xs: list<int>): f32 {
        var sum: f32 = 0.0;
        for (x in xs) { sum += sqrt(x as f32) as f32; }
        sum
    }";
    for profile in [Profile::Dev, Profile::Release] {
        let program = Arc::new(checked(source, profile));
        let insts = program
            .mir()
            .functions
            .values()
            .flat_map(|f| f.insts.values());
        assert!(!insts.map(|i| &i.op).any(|op| *op == Op::ListCopy));
        let jit = JitModule::compile(program.clone()).unwrap();
        for native in [false, true] {
            let mut vm = Vm::from_shared(program.clone(), Default::default()).unwrap();
            assert!(!native || jit.install(&mut vm));
            let list = vm.heap_mut().list_from(vec![Value::Int(4); 5]).unwrap();
            vm.bindings_mut()
                .install_effect("sqrt", &[("x", "f64")], "f64", move |heap, args| {
                    heap.pop(list).unwrap();
                    Ok(args[0].clone())
                })
                .unwrap();
            let walk = program.lookup(PATH, "walk").unwrap();
            let result = vm.call(walk, &[Value::List(list)]);
            let fault = vm.fault().map(|f| format!("{:?}", f.reason));
            let expected = "Bounds { index: 3, length: 2 }";
            assert_eq!(fault.as_deref(), Some(expected), "{native} {result:?}");
        }
    }
}

#[test]
fn instances_agree() {
    let t = tiers();
    for (n, frames) in [(0, 3), (1, 1), (5, 0), (17, 9)] {
        let out = t.check(&[("simulate", vec![int(n), int(frames)])]);
        assert_eq!(out[0].0.is_ok(), n == 0 || frames > 0, "{out:?}");
    }
}

/// Dynamic code and the host can still reach a typed list. Whatever they do,
/// compiled code reports the wrong value and never reads it as another type.
#[test]
fn a_value_of_another_type_is_reported_not_read() {
    let t = tiers();
    let id = |name: &str| t.program.lookup(PATH, name).unwrap();
    let wrong = [
        Value::F64(1.5),
        Value::Bool(true),
        Value::Null,
        Value::Vec2([1.0, 2.0]),
    ];
    for wrong in wrong {
        let mut results = Vec::new();
        for native in [false, true] {
            // Refused as an argument.
            let mut vm = t.vm();
            assert!(!native || t.jit.install(&mut vm));
            let mixed = vm
                .heap_mut()
                .list_from(vec![Value::Int(1), wrong.clone()])
                .unwrap();
            let _ = vm.call(id("sum_ints"), &[Value::List(mixed)]);
            let refused = format!("{:?}", vm.fault().expect("a fault").reason);

            // Written by the host into a list the script holds as `list<int>`.
            let mut vm = t.vm();
            assert!(!native || t.jit.install(&mut vm));
            let Value::List(list) = vm.call(id("literal"), &[Value::Int(5)]).unwrap() else {
                panic!("a list")
            };
            vm.heap_mut().list_set(list, 1, wrong.clone()).unwrap();
            let _ = vm.call(id("at"), &[Value::List(list), Value::Int(1)]);
            let read = vm.fault().expect("a fault");
            let read = (format!("{:?}", read.reason), read.site);
            results.push((refused, read));
        }
        assert_eq!(results[0], results[1], "{wrong:?}");
    }
}

#[test]
fn debug_and_release_code_agree() {
    let release = tiers();
    let debug = Arc::new(checked(LISTS, Profile::Debug));
    let calls = [
        ("simulate", vec![int(6), int(4)]),
        ("impact", vec![int(9)]),
        ("orders", vec![int(10)]),
        ("refill", vec![int(30)]),
        ("hole", vec![int(3)]),
        ("rewrite", vec![ints(&[1, 2, 3])]),
        // Last, because a debugged machine stays at its fault.
        ("shrink_elsewhere", vec![ints(&[1, 2, 3])]),
    ];
    let mut vm = Vm::from_shared(debug, Default::default()).unwrap();
    hidl_std::install(&mut vm, hidl_std::Capabilities::default()).unwrap();
    let expected: Vec<_> = calls
        .iter()
        .map(|(f, args)| call(&mut vm, f, args))
        .collect();
    assert_eq!(release.check(&calls), expected);
}
