#![cfg(all(feature = "vm", feature = "bindings"))]
use hidl_compiler::{Module, Profile, compile_resolved, mir, resolve_with_effects};
use hidl_runtime::{Trap, Value, Vm};
use std::{cell::Cell, rc::Rc};

#[test]
fn protected_await_resumes_once_and_fallback_is_lazy() {
    let input = Module {
        path: "demo.hor",
        source: "func read(x:dynamic)=>try await x else fallback();",
    };
    let r = resolve_with_effects(&[input], &["fallback"]);
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let p = compile_resolved(&r, profile).unwrap();
        assert_eq!(&mir::parse(&mir::print(p.mir()).unwrap()).unwrap(), p.mir());
        let f = p.lookup(input.path, "read").unwrap();
        let mut vm = Vm::load(p).unwrap();
        let calls = Rc::new(Cell::new(0));
        let spy = calls.clone();
        vm.bindings
            .install_effect("fallback", &[], "int", move |_, _| {
                spy.set(spy.get() + 1);
                Ok(Value::Int(5))
            })
            .unwrap();
        assert_eq!(vm.call(f, &[Value::Int(4)]), Ok(Value::Int(4)));
        for success in [true, false] {
            let pending = vm.pending().unwrap();
            let Err(Trap::Suspended(waiter)) = vm.call(f, &[pending]) else {
                panic!()
            };
            if success {
                assert_eq!(vm.resume(waiter, Value::Null), Ok(Value::Null));
                assert_eq!(calls.get(), 0);
            } else {
                assert_eq!(vm.resume_failed(waiter), Ok(Value::Int(5)));
                assert_eq!(calls.get(), 1);
            }
            assert_eq!(vm.resume_failed(waiter), Err(Trap::StaleHandle));
        }
    }
}
#[test]
fn resolution_does_not_grant_a_runtime_capability() {
    let input = Module {
        path: "demo.hor",
        source: "func read()=>clock();",
    };
    let p = compile_resolved(&resolve_with_effects(&[input], &["clock"]), Profile::Debug).unwrap();
    let f = p.lookup(input.path, "read").unwrap();
    let mut vm = Vm::load(p).unwrap();
    assert_eq!(vm.call(f, &[]), Err(Trap::Fault));
    assert_eq!(vm.fault().unwrap().reason.code(), "V007");
}
