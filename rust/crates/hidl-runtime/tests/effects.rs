#![cfg(all(feature = "vm", feature = "bindings"))]
use hidl_compiler::{Module, Profile, compile_resolved, mir, resolve_with_effects};
use hidl_runtime::{Trap, Value, Vm, bindings::Error};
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

/// A query can make new values, and a VM that has one can still be put back to an earlier tick.
#[test]
fn a_query_survives_a_checkpoint() {
    let input = Module {
        path: "demo.hor",
        source: "var sum = 0; func ask(n: int): int { let hit = world.near(n); sum = sum + hit[0]; sum }",
    };
    let program = compile_resolved(&resolve_with_effects(&[input], &["world.near"]), Profile::Release);
    let program = program.unwrap();
    let ask = program.lookup(input.path, "ask").unwrap();
    let mut vm = Vm::load(program).unwrap();
    vm.bindings
        .install_query("world.near", &[("n", "int")], "dynamic", |heap, args| {
            let twice = match args[0] { Value::Int(n) => n * 2, _ => 0 };
            heap.list_from(vec![Value::Int(twice)]).map(Value::List).map_err(|e| Error::Failed(e.to_string()))
        })
        .unwrap();
    assert_eq!(vm.call(ask, &[Value::Int(1)]), Ok(Value::Int(2)));
    vm.finish_tick().unwrap();
    let before = vm.checkpoint().unwrap();
    for _ in 0..2 {
        assert_eq!(vm.call(ask, &[Value::Int(5)]), Ok(Value::Int(12)));
        vm.restore(&before).unwrap();
    }
    let mut other = before.restore().unwrap();
    assert_eq!(other.call(ask, &[Value::Int(5)]), Ok(Value::Int(12)));
}

/// What the table of the engine lets a script leave out, the host still gets, as `null`.
#[test]
fn an_argument_left_out_of_a_3d_query_is_null() {
    let source = "func plain() => physics3d.overlap(vec3(0.0, 0.0, 0.0), 2.0);
func named() => physics3d.overlap(vec3(0.0, 0.0, 0.0), 2.0, \"world\");";
    let input = Module { path: "demo.hor", source };
    let resolved = resolve_with_effects(&[input], &["physics3d", "physics3d.overlap"]);
    let program = compile_resolved(&resolved, Profile::Release).unwrap();
    let functions = ["plain", "named"].map(|name| program.lookup(input.path, name).unwrap());
    let mut vm = Vm::load(program).unwrap();
    vm.bindings
        .install_query("physics3d.overlap", &[("a", "vec3"), ("b", "f32"), ("c", "dynamic")], "dynamic", |_, args| {
            assert_eq!(args.len(), 3);
            Ok(args[2].clone())
        })
        .unwrap();
    assert_eq!(vm.call(functions[0], &[]), Ok(Value::Null));
    assert_eq!(vm.call(functions[1], &[]), Ok(Value::Text("world".into())));
}
