use super::*;
use hidl_compiler::{
    Profile, compile_resolved, resolve_with_effects,
    stage::{Budget, Cache, Context},
};
use hidl_runtime::{CoroutineData, Trap, Value, Vm, bindings, vm::TimerDelay};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

pub fn check(c: &Case<'_>) -> (&'static str, Option<String>) {
    let path = format!("{}.hor", c.id);
    let input = Module {
        path: &path,
        source: c.source,
    };
    if c.id == "denied" {
        // Prove the effect is really installed in a runtime and unavailable
        // at compile time even when the embedding tool grants it there.
        let runtime = resolve_with_effects(
            &[Module {
                path: "runtime.hor",
                source: "func read()=>clock();",
            }],
            &["clock"],
        );
        let p = compile_resolved(&runtime, Profile::Debug).unwrap();
        let read = p.lookup("runtime.hor", "read").unwrap();
        let mut vm = Vm::load(p).unwrap();
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        vm.bindings
            .install_effect("clock", &[], "int", move |_, _| {
                count.set(count.get() + 1);
                Ok(Value::Int(10))
            })
            .unwrap();
        let error = Cache::default()
            .expand(
                &mut hidl_std::evaluator(),
                input,
                &Context::default(),
                Budget::default(),
            )
            .unwrap_err();
        assert_eq!((error.code, Some(error.span)), (c.code, c.span));
        assert_eq!(calls.get().to_string(), c.fact("effects").unwrap());
        assert_eq!(vm.call(read, &[]), Ok(Value::Int(10)));
        assert_eq!(calls.get(), 1);
        return ("comptime", None);
    }
    let res = resolve_with_effects(&[input], &["fetch_text"]);
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    let p = compile_resolved(&res, Profile::Debug).unwrap();
    let m = p.mir();
    assert_eq!(&mir::parse(&mir::print(m).unwrap()).unwrap(), m);
    let id = p.lookup(&path, "later").unwrap();
    let mut vm = Vm::load(p).unwrap();
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    vm.bindings
        .install_effect("fetch_text", &[], "dynamic", move |heap, values| {
            if !values.is_empty() {
                return Err(bindings::Error::Argument(0));
            }
            let token = heap.alloc_coroutine(CoroutineData {
                function: u32::MAX,
                version: 0,
                pc: 0,
                stack: vec![],
            })?;
            observed.borrow_mut().push(token);
            Ok(Value::Coroutine(token))
        })
        .unwrap();

    let Err(Trap::Suspended(first)) = vm.call(id, &[]) else {
        panic!("{:?}", vm.fault())
    };
    let Some(TimerDelay::Frames(frames)) = vm.timer_delay(first).unwrap() else {
        panic!("missing frame timer")
    };
    assert_eq!(format!("int:{frames}"), c.fact("wait.frames").unwrap());
    assert_eq!(vm.resume(first, Value::Null), Err(Trap::Busy));
    vm.finish_tick().unwrap();
    let checkpoint = vm.checkpoint();
    // This host closure has state, so this fixture checks scheduling independently
    // of the separate VM checkpoint tests.
    assert!(checkpoint.is_err());
    for _ in 0..frames {
        vm.advance_timers(1, Duration::ZERO).unwrap();
        vm.finish_tick().unwrap();
        assert!(events.borrow().is_empty());
    }
    assert_eq!(vm.ready_timers().collect::<Vec<_>>(), [first]);
    let Err(Trap::Suspended(second)) = vm.resume(first, Value::Null) else {
        panic!("{:?}", vm.fault())
    };
    assert_eq!(events.borrow().len(), 1);
    assert_eq!(vm.waiting_on(second), Some(events.borrow()[0]));
    let Value::Tuple(pair) = vm.resume_failed(second).unwrap() else {
        panic!("missing tuple")
    };
    let [Value::Int(n), Value::Text(message)] = vm.heap().list(pair).unwrap() else {
        panic!("bad tuple")
    };
    assert_eq!(
        format!("sequence:{n},{}", message.as_str()),
        c.fact("later()").unwrap()
    );
    assert_eq!(c.fact("effects"), Some("sequence:wait,fetch_text"));
    assert_eq!(vm.resume_failed(second), Err(Trap::StaleHandle));
    ("suspend",Some("host effects and awaited failure verified, durable replay and general handlers outstanding".into()))
}
