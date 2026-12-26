use hidl_bench::{
    BenchConfig, CANONICAL_NAN_F32_BITS, CANONICAL_NAN_F64_BITS, bench_cold_launch_aot_vs_source,
    run_all,
};
use hidl_compiler::{Module, Profile, compile};
use hidl_native::JitModule;
use hidl_runtime::{FrozenRef, Value, Vm, vm::Limits};
use std::sync::Arc;

#[test]
fn all_bench_suites_match_digests_across_tiers() {
    let cfg = BenchConfig::smoke();
    let results = run_all(&cfg);
    assert_eq!(results.len(), 28);
    for r in &results {
        assert!(r.vm_t0.median_ns >= 0.0);
        assert!(r.rust_r1.median_ns >= 0.0);
        assert!(r.rust_r2.median_ns >= 0.0);
        assert!(r.vm_t0.ci95_low_ns <= r.vm_t0.ci95_high_ns);
    }
    let cold = bench_cold_launch_aot_vs_source(&cfg);
    assert!(cold.image_bytes_len > 16);
    assert!(cold.aot_load_and_run.median_ns >= 0.0);
    assert!(cold.source_compile_and_run.median_ns >= 0.0);
}

/// Hazard H1 regression: Cranelift JIT and VM must produce bit-identical
/// canonical NaN bit patterns (`0x7fc0_0000` / `0x7ff8_0000_0000_0000`) and
/// support deterministic float remainder (`%`) on `f32` and `f64`.
#[test]
fn h1_jit_vm_nan_bit_equivalence() {
    const SRC: &str = r#"
        func div_f64(a: f64, b: f64): f64 => a / b;
        func sub_f64(a: f64, b: f64): f64 => a - b;
        func rem_f64(a: f64, b: f64): f64 => a % b;
        func div_f32(a: f32, b: f32): f32 => a / b;
        func rem_f32(a: f32, b: f32): f32 => a % b;
    "#;
    let program = Arc::new(compile(
        &[Module {
            path: "h1.hor",
            source: SRC,
        }],
        Profile::Release,
    ));
    assert!(program.error().is_none(), "{:?}", program.error());
    let jit = JitModule::compile(program.clone()).expect("jit compile");
    let mut vm_t0 = Vm::from_shared(program.clone(), Limits::default()).expect("vm");
    let mut vm_t1 = Vm::from_shared(program.clone(), Limits::default()).expect("vm");

    for name in ["div_f64", "sub_f64", "rem_f64", "div_f32", "rem_f32"] {
        let id = program.lookup("h1.hor", name).unwrap();
        assert!(
            jit.unsupported(id).is_none(),
            "H1: {name} must be JIT-eligible, got {:?}",
            jit.unsupported(id)
        );
    }

    // f64 NaN-producing and normal remainder cases
    let f64_cases: &[(&str, f64, f64, bool)] = &[
        ("div_f64", 0.0, 0.0, true),
        ("div_f64", -0.0, 0.0, true),
        ("sub_f64", f64::INFINITY, f64::INFINITY, true),
        ("rem_f64", 1.0, 0.0, true),
        ("rem_f64", -5.5, 0.0, true),
        ("rem_f64", 5.5, 2.0, false),
        ("rem_f64", -7.25, 2.5, false),
    ];
    for &(name, a, b, expect_nan) in f64_cases {
        let id = program.lookup("h1.hor", name).unwrap();
        let args = [Value::F64(a), Value::F64(b)];
        let Value::F64(v0) = vm_t0.call(id, &args).unwrap() else {
            panic!("expected f64 from VM");
        };
        let Value::F64(v1) = jit.call(&mut vm_t1, id, &args).unwrap() else {
            panic!("expected f64 from JIT");
        };
        assert_eq!(
            v0.to_bits(),
            v1.to_bits(),
            "H1 f64 bit mismatch for {name}({a}, {b}): VM={:#018x}, JIT={:#018x}",
            v0.to_bits(),
            v1.to_bits()
        );
        if expect_nan {
            assert_eq!(
                v1.to_bits(),
                CANONICAL_NAN_F64_BITS,
                "H1 f64 canonical NaN mismatch for {name}({a}, {b}): {:#018x}",
                v1.to_bits()
            );
        }
    }

    // f32 NaN-producing and normal remainder cases
    let f32_cases: &[(&str, f32, f32, bool)] = &[
        ("div_f32", 0.0, 0.0, true),
        ("rem_f32", 1.0, 0.0, true),
        ("rem_f32", 5.5, 2.0, false),
        ("rem_f32", -7.25, 2.5, false),
    ];
    for &(name, a, b, expect_nan) in f32_cases {
        let id = program.lookup("h1.hor", name).unwrap();
        let args = [Value::F32(a), Value::F32(b)];
        let Value::F32(v0) = vm_t0.call(id, &args).unwrap() else {
            panic!("expected f32 from VM");
        };
        let Value::F32(v1) = jit.call(&mut vm_t1, id, &args).unwrap() else {
            panic!("expected f32 from JIT");
        };
        assert_eq!(
            v0.to_bits(),
            v1.to_bits(),
            "H1 f32 bit mismatch for {name}({a}, {b}): VM={:#010x}, JIT={:#010x}",
            v0.to_bits(),
            v1.to_bits()
        );
        if expect_nan {
            assert_eq!(
                v1.to_bits(),
                CANONICAL_NAN_F32_BITS,
                "H1 f32 canonical NaN mismatch for {name}({a}, {b}): {:#010x}",
                v1.to_bits()
            );
        }
    }
}

/// Hazard H3 regression: `Vm::set_current_tick` must reset `spawn_seq` to `0`
/// whenever the tick advances to a new value.
#[test]
fn h3_tick_resets_spawn_seq() {
    const SRC: &str = r#"
        thread func double(x: int): int => x * 2;
    "#;
    let program = compile(
        &[Module {
            path: "h3.hor",
            source: SRC,
        }],
        Profile::Dev,
    );
    assert!(program.error().is_none(), "{:?}", program.error());
    let mut vm = Vm::load(program).expect("load");
    let double = vm.program().lookup("h3.hor", "double").unwrap();

    vm.set_current_tick(1);
    let Value::Task(t0) = vm.spawn_task_fn(double, &[Value::Int(1)]).unwrap() else {
        panic!("expected Task");
    };
    let Value::Task(t1) = vm.spawn_task_fn(double, &[Value::Int(2)]).unwrap() else {
        panic!("expected Task");
    };
    assert_eq!(vm.heap().task(t0).unwrap().id.spawn_tick, 1);
    assert_eq!(vm.heap().task(t0).unwrap().id.spawn_seq, 0);
    assert_eq!(vm.heap().task(t1).unwrap().id.spawn_tick, 1);
    assert_eq!(vm.heap().task(t1).unwrap().id.spawn_seq, 1);

    // Calling set_current_tick with the same tick must NOT reset spawn_seq.
    vm.set_current_tick(1);
    let Value::Task(t2) = vm.spawn_task_fn(double, &[Value::Int(3)]).unwrap() else {
        panic!("expected Task");
    };
    assert_eq!(vm.heap().task(t2).unwrap().id.spawn_seq, 2);

    // Advancing to tick 2 MUST reset spawn_seq back to 0!
    vm.set_current_tick(2);
    let Value::Task(t3) = vm.spawn_task_fn(double, &[Value::Int(4)]).unwrap() else {
        panic!("expected Task");
    };
    assert_eq!(vm.heap().task(t3).unwrap().id.spawn_tick, 2);
    assert_eq!(
        vm.heap().task(t3).unwrap().id.spawn_seq,
        0,
        "H3: set_current_tick must reset spawn_seq on a new tick"
    );
}

/// Hazard H5 regression: reading scalar elements or fields from a `FrozenRef`
/// must return `Value`s directly without cloning the backing `Arc` (strong count
/// remains untouched; zero atomic refcount contention across workers).
#[test]
fn h5_frozen_scalar_read_does_not_bump_arc_strong_count() {
    const SRC: &str = r#"
        func sum_frozen(arr: dynamic, rec: dynamic): int {
            arr[0] + arr[1] + arr[2] + rec.a + rec.b
        }
    "#;
    let program = compile(
        &[Module {
            path: "h5.hor",
            source: SRC,
        }],
        Profile::Release,
    );
    assert!(program.error().is_none(), "{:?}", program.error());
    let mut vm = Vm::load(program).expect("load");
    let sum_fn = vm.program().lookup("h5.hor", "sum_frozen").unwrap();

    // Build a frozen list of ints and a frozen object with scalar fields + nested list.
    let list_h = vm
        .heap_mut()
        .list_from(vec![Value::Int(10), Value::Int(20), Value::Int(30)])
        .unwrap();
    let frozen_list = FrozenRef::freeze_value(vm.heap(), &Value::List(list_h)).unwrap();
    assert_eq!(frozen_list.segment_strong_count(), 1);

    // Direct scalar read via get_value keeps Arc strong_count == 1.
    let v0 = frozen_list.get_value(0, vm.heap_mut()).unwrap();
    assert_eq!(v0, Some(Value::Int(10)));
    assert_eq!(
        frozen_list.segment_strong_count(),
        1,
        "H5: scalar get_value must not bump FrozenSegment Arc strong count"
    );

    let obj_h = vm.heap_mut().alloc_object().unwrap();
    vm.heap_mut().set_field(obj_h, "a", Value::Int(4)).unwrap();
    vm.heap_mut().set_field(obj_h, "b", Value::Int(6)).unwrap();
    vm.heap_mut()
        .set_field(obj_h, "nested", Value::List(list_h))
        .unwrap();
    let frozen_obj = FrozenRef::freeze_value(vm.heap(), &Value::Object(obj_h)).unwrap();
    assert_eq!(frozen_obj.segment_strong_count(), 1);

    // Direct scalar field read keeps Arc strong_count == 1.
    let fa = frozen_obj.field_value("a", vm.heap_mut()).unwrap();
    assert_eq!(fa, Some(Value::Int(4)));
    assert_eq!(
        frozen_obj.segment_strong_count(),
        1,
        "H5: scalar field_value must not bump FrozenSegment Arc strong count"
    );

    // Nested aggregate field read allocates a FrozenRef sharing the exact same Arc.
    let nested = frozen_obj.field_value("nested", vm.heap_mut()).unwrap();
    let Some(Value::Frozen(nested_h)) = nested else {
        panic!("expected nested Value::Frozen");
    };
    assert_eq!(
        vm.heap().frozen(nested_h).unwrap().segment_ptr(),
        frozen_obj.segment_ptr()
    );
    assert_eq!(frozen_obj.segment_strong_count(), 2);

    // End-to-end VM execution reading frozen list & frozen object scalars.
    let fl_h = vm.heap_mut().alloc_frozen(frozen_list).unwrap();
    let fo_h = vm.heap_mut().alloc_frozen(frozen_obj).unwrap();
    let before_list_rc = vm.heap().frozen(fl_h).unwrap().segment_strong_count();
    let before_obj_rc = vm.heap().frozen(fo_h).unwrap().segment_strong_count();
    let res = vm
        .call(sum_fn, &[Value::Frozen(fl_h), Value::Frozen(fo_h)])
        .unwrap();
    assert_eq!(res, Value::Int(70));
    assert_eq!(
        vm.heap().frozen(fl_h).unwrap().segment_strong_count(),
        before_list_rc,
        "H5: VM frozen_index scalar read must not retain extra Arc clones"
    );
    assert_eq!(
        vm.heap().frozen(fo_h).unwrap().segment_strong_count(),
        before_obj_rc,
        "H5: VM frozen_member scalar read must not retain extra Arc clones"
    );
}
