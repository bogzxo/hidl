use hidl_aot::{HNI_MAGIC, LoadedAotImage, compile_aot_image};
use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::{Value, Vm, vm::Limits};

#[test]
fn aot_image_roundtrip_matches_vm_and_handles_calls_and_nan() {
    const SRC: &str = r#"
        func helper(x: int): int => x * 3 + 1;
        func compute(n: int): int {
            var acc: int = 0;
            for (i in 0..n) {
                acc = acc + helper(i);
            }
            acc
        }
        func nan_rem(a: f64, b: f64): f64 => a % b;
    "#;
    let program = compile(
        &[Module {
            path: "aot_test.hor",
            source: SRC,
        }],
        Profile::Release,
    );
    assert!(program.error().is_none(), "{:?}", program.error());

    let report = compile_aot_image(&program).expect("compile_aot_image");
    assert_eq!(&report.image_bytes[0..8], HNI_MAGIC);
    assert!(
        report
            .functions
            .iter()
            .any(|f| f.name == "compute" && f.native)
    );
    assert!(
        report
            .functions
            .iter()
            .any(|f| f.name == "nan_rem" && f.native)
    );

    let loaded =
        LoadedAotImage::from_bytes(&report.image_bytes).expect("LoadedAotImage::from_bytes");
    assert_eq!(loaded.program_digest(), report.program_digest);
    assert!(loaded.native_function_count() >= 3);

    let mut vm_aot = Vm::from_shared_arc(loaded.program().clone(), Limits::default()).unwrap();
    let mut vm_ref = Vm::load(program).unwrap();
    let compute_id = vm_ref.program().lookup("aot_test.hor", "compute").unwrap();
    let nan_id = vm_ref.program().lookup("aot_test.hor", "nan_rem").unwrap();

    let aot_out = loaded
        .call_entry(&mut vm_aot, "compute", &[Value::Int(100)])
        .expect("aot compute");
    let vm_out = vm_ref.call(compute_id, &[Value::Int(100)]).unwrap();
    assert_eq!(aot_out, vm_out);

    let Value::F64(aot_nan) = loaded
        .call_entry(&mut vm_aot, "nan_rem", &[Value::F64(1.0), Value::F64(0.0)])
        .expect("aot nan_rem")
    else {
        panic!("expected f64");
    };
    let Value::F64(vm_nan) = vm_ref
        .call(nan_id, &[Value::F64(1.0), Value::F64(0.0)])
        .unwrap()
    else {
        panic!("expected f64");
    };
    assert_eq!(aot_nan.to_bits(), vm_nan.to_bits());
    assert_eq!(aot_nan.to_bits(), 0x7ff8_0000_0000_0000);
}
