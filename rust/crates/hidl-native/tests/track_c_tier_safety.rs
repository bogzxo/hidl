//! Track C tier-safety test for `hidl-native`: verifies that programs using
//! `thread func`, `Buffer<u8>`, `freeze`, `all`, `race`, `await ... within`,
//! and `par map` compile cleanly under Cranelift JIT, report unsupported ops
//! via `JitModule::unsupported` (zero panics), and execute with exact `I1` tier
//! equivalence via `DevSession` VM fallback while scalar functions still JIT.

use hidl_compiler::{Module, Profile, compile};
use hidl_native::{DevSession, JitModule};
use hidl_runtime::{Value, Vm};
use std::sync::Arc;

const CONCURRENCY_SRC: &str = r#"
func scalar_add(a: int, b: int): int {
    return a + b * 2;
}

thread func worker_buf(n: int): int {
    let b = Buffer<u8>(64);
    b[0] = n;
    return b[0] + b.length;
}

func make_tasks(n: int): dynamic {
    let a = worker_buf(n);
    let b = worker_buf(n + 1);
    let _both = all(a, b);
    let _first = race(a, b);
    return freeze([n, n + 1, n + 2]);
}

func await_with_timeout(t: dynamic): dynamic {
    return try await t within 10fr else -1;
}

func run_par(xs: dynamic): dynamic {
    let f = (x: int) => x + 1;
    return par map(xs, f);
}
"#;

#[test]
fn track_c_ops_fallback_cleanly_under_jit_with_i1_equivalence() {
    let program = Arc::new(compile(
        &[Module {
            path: "c7.hor",
            source: CONCURRENCY_SRC,
        }],
        Profile::Dev,
    ));
    assert!(program.error().is_none(), "compile error: {:?}", program.error());

    // 1. Cranelift JIT compilation must succeed without panicking and produce valid CLIF text.
    let jit = JitModule::compile(program.clone()).expect("JitModule::compile must succeed");
    let clif = jit.clif_text();
    assert!(clif.contains("rt_buffer_new"), "CLIF should mention rt_buffer_new");
    assert!(clif.contains("rt_freeze"), "CLIF should mention rt_freeze");
    assert!(clif.contains("rt_par_map"), "CLIF should mention rt_par_map");
    assert!(clif.contains("rt_task_all"), "CLIF should mention rt_task_all");
    assert!(clif.contains("rt_task_race"), "CLIF should mention rt_task_race");
    assert!(clif.contains("rt_wait_within"), "CLIF should mention rt_wait_within");

    // 2. Scalar function compiles natively to Cranelift machine code.
    let scalar_id = program.lookup("c7.hor", "scalar_add").unwrap();
    assert!(jit.unsupported(scalar_id).is_none());

    // 3. What a worker runs compiles as well. Functions that start tasks, wait
    // in a `try` or have an untyped parameter are reported (VM fallback).
    let worker = program.lookup("c7.hor", "worker_buf").unwrap();
    assert_eq!(jit.unsupported(worker), None);
    for name in ["make_tasks", "await_with_timeout", "run_par"] {
        let id = program.lookup("c7.hor", name).unwrap();
        assert!(
            jit.unsupported(id).is_some(),
            "{name} should be reported unsupported for Cranelift scalar JIT"
        );
    }

    // 4. DevSession runs scalar_add on JIT and concurrency functions on VM with exact I1 equivalence.
    let mut session = DevSession::new(program.clone()).expect("DevSession::new");
    let mut ref_vm = Vm::from_shared(program.clone(), Default::default()).unwrap();

    let got_scalar = session.call(scalar_id, &[Value::Int(10), Value::Int(7)]);
    let exp_scalar = ref_vm.call(scalar_id, &[Value::Int(10), Value::Int(7)]);
    assert_eq!(got_scalar, exp_scalar);
    assert_eq!(got_scalar, Ok(Value::Int(24)));

    let run_par_id = program.lookup("c7.hor", "run_par").unwrap();
    let xs_session = session
        .vm_mut()
        .heap_mut()
        .list_from(vec![Value::Int(1), Value::Int(2), Value::Int(3)])
        .unwrap();
    let xs_ref = ref_vm
        .heap_mut()
        .list_from(vec![Value::Int(1), Value::Int(2), Value::Int(3)])
        .unwrap();
    let Value::List(got_list) = session.call(run_par_id, &[Value::List(xs_session)]).unwrap() else {
        panic!("expected list from run_par");
    };
    let Value::List(exp_list) = ref_vm.call(run_par_id, &[Value::List(xs_ref)]).unwrap() else {
        panic!("expected list from ref run_par");
    };
    assert_eq!(
        session.vm().heap().list(got_list).unwrap(),
        ref_vm.heap().list(exp_list).unwrap()
    );
    assert_eq!(
        session.vm().heap().list(got_list).unwrap(),
        &[Value::Int(2), Value::Int(3), Value::Int(4)]
    );

    let (jit_calls, vm_calls) = session.call_counts();
    assert_eq!(jit_calls, 1, "scalar_add should execute on JIT");
    assert_eq!(vm_calls, 1, "run_par should fall back to VM");

    // 5. worker_buf invoked directly runs cleanly and returns 5 + 64 = 69 (make_tasks spawns workers).
    let worker_id = program.lookup("c7.hor", "worker_buf").unwrap();
    let res = session.call(worker_id, &[Value::Int(5)]).unwrap();
    assert_eq!(res, Value::Int(69));
    let make_tasks_id = program.lookup("c7.hor", "make_tasks").unwrap();
    let frozen_res = session.call(make_tasks_id, &[Value::Int(10)]).unwrap();
    assert!(matches!(frozen_res, Value::Frozen(_)));
}
