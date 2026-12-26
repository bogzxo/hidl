//! `try expr else fallback` (SD45): the fallback runs only for a
//! recoverable fault in the operand, unwinding frames back to the handler.
#![cfg(feature = "vm")]
use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::vm::Reason;
use hidl_runtime::{Trap, Value, Vm};

const PROFILES: [Profile; 3] = [Profile::Debug, Profile::Dev, Profile::Release];

fn vm(src: &str, profile: Profile) -> Vm {
    let program = compile(&[Module { path: "try.hor", source: src }], profile);
    assert!(program.error().is_none(), "{src}: {:?}", program.error());
    Vm::load(program).unwrap()
}

fn each(src: &str, cases: &[(&[Value], Value)]) {
    for p in PROFILES {
        let mut vm = vm(src, p);
        let f = vm.program().lookup("try.hor", "f").expect("f");
        for (args, expected) in cases {
            let got = vm.call(f, args);
            assert_eq!(vm.fault().map(|f| f.reason.clone()), None, "{p:?} {src} {args:?}");
            assert_eq!(got, Ok(expected.clone()), "{p:?} {src} {args:?}");
        }
    }
}

#[test]
fn fallback_runs_only_when_the_operand_faults() {
    each(
        "func f(a: int, b: int): int { let r: int = try (a / b) else 0; r }",
        &[
            (&[Value::Int(10), Value::Int(2)], Value::Int(5)),
            (&[Value::Int(1), Value::Int(0)], Value::Int(0)),
        ],
    );
}

#[test]
fn faults_in_callees_unwind_to_the_handler_frame() {
    each(
        "func div(a: int, b: int): int => a / b;
         func deeper(b: int): int => div(10, b) + 1;
         func f(b: int): int { let x = 7; let r: int = try deeper(b) else x * 2; r + x }",
        &[
            (&[Value::Int(0)], Value::Int(21)),
            (&[Value::Int(5)], Value::Int(10)),
        ],
    );
}

#[test]
fn handlers_nest_and_do_not_leak_across_iterations() {
    each(
        "func f(n: int): int { var s = 0; for (i in 0..n) { let v: int = try (10 / (i - 2)) else 100; s += v; } s }",
        &[(&[Value::Int(5)], Value::Int(100)), (&[Value::Int(0)], Value::Int(0))],
    );
    each(
        "func f(b: int): int { let v: int = try (try (1 / b) else (2 / b)) else 99; v }",
        &[(&[Value::Int(0)], Value::Int(99)), (&[Value::Int(1)], Value::Int(1))],
    );
}

#[test]
fn a_returning_callee_drops_its_own_handlers() {
    // `g` installs and leaves a handler; after it returns, a fault in `f`
    // must not be caught by anything `g` left behind.
    let src = "func g(b: int): int { let v: int = try (1 / b) else 5; v }
               func f(b: int): int { let x = g(b); x / b }";
    for p in PROFILES {
        let mut vm = vm(src, p);
        let f = vm.program().lookup("try.hor", "f").unwrap();
        let got = vm.call(f, &[Value::Int(0)]);
        let fault = vm.fault().expect("uncaught").clone();
        assert!(matches!(fault.reason, Reason::Zero(5, 0)), "{p:?} {fault:?}");
        assert_eq!(fault.line, 2);
        match p {
            Profile::Debug => assert_eq!(got, Err(Trap::Fault)),
            _ => assert_eq!(got, Ok(Value::Null)),
        }
    }
}

#[test]
fn fallback_faults_propagate_and_budgets_are_not_caught() {
    for (src, line) in [
        ("func f(b: int): int {\n let v: int = try (1 / b) else (2 / b);\n v }", 2),
        ("func r(n: int): int => r(n + 1) + 1;\nfunc f(b: int): int {\n let v: int = try r(b) else 1;\n v }", 1),
    ] {
        for p in PROFILES {
            let mut vm = vm(src, p);
            let f = vm.program().lookup("try.hor", "f").unwrap();
            let got = vm.call(f, &[Value::Int(0)]);
            let fault = vm.fault().expect("uncaught").clone();
            assert_eq!(fault.line, line, "{p:?} {src} {fault:?}");
            if p == Profile::Debug {
                assert_eq!(got, Err(Trap::Fault));
            }
        }
    }
}

/// What nobody catches is told with the text that was thrown, at the line where that happened.
#[test]
fn what_nobody_catches_says_what_was_thrown_and_where() {
    let source = "func fails() {\n throw \"There is no price\";\n}\nfunc f(again: bool): int {\n try { fails(); } catch (error) { if again { throw error; } }\n fails();\n 1 }";
    for p in PROFILES {
        for again in [true, false] {
            let mut vm = vm(source, p);
            let f = vm.program().lookup("try.hor", "f").unwrap();
            // Dev and Release go on behind a fault and tell it here.
            let _ = vm.call(f, &[Value::Bool(again)]);
            let fault = vm.fault().unwrap_or_else(|| panic!("{p:?} {again} is uncaught"));
            assert_eq!((fault.reason.to_string().as_str(), fault.line), ("There is no price", 2), "{p:?} {again}");
            assert!(matches!(fault.reason, Reason::Thrown(..)), "{fault:?}");
        }
    }
}

#[test]
fn writes_before_the_fault_are_kept() {
    each(
        "var hits = 0;
         func g(b: int): int { hits += 1; 10 / b }
         func f(b: int): int { let v: int = try g(b) else -1; v * 100 + hits }",
        &[
            (&[Value::Int(0)], Value::Int(-99)),
            (&[Value::Int(5)], Value::Int(202)),
        ],
    );
}
