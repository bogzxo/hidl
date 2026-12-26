use hidl_compiler::{Module, Profile, mir::Global, try_compile};
use hidl_debug::{ActionError, PatchType, Reason, Session, Status};
use hidl_runtime::{
    Heap, Trap, Value, Vm,
    bindings::{Error, Kind},
    vm::Limits,
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn vm(source: &str, profile: Profile, limits: Limits) -> Vm {
    let p = try_compile(
        &[Module {
            path: "fault.hor",
            source,
        }],
        profile,
    )
    .unwrap();
    Vm::with_limits(p, limits).unwrap()
}
fn debug(source: &str) -> Vm {
    vm(source, Profile::Debug, Limits::default())
}
fn call(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value, Trap> {
    let id = vm.program().lookup("fault.hor", name).unwrap();
    vm.call(id, args)
}

static PANICS: AtomicUsize = AtomicUsize::new(0);

#[hidl::export(effect)]
fn broken(n: i64) -> i64 {
    PANICS.fetch_add(1, Ordering::Relaxed);
    panic!("private host payload {n}")
}
#[hidl::export(engine)]
fn ok(n: i64) -> i64 {
    n + 2
}

#[test]
fn host_panics_stop_on_the_call_with_both_frames_and_do_not_repeat() {
    let source = "func inner(callback:dynamic,n:int): int {\n    let x:int=callback(n);\n    x+1\n}\nfunc outer(callback:dynamic):int=>inner(callback,7)+3;";
    let mut expected_calls = 0;
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let mut v = vm(source, profile, Limits::default());
        assert_eq!(v.host_function(Kind::Effect, "broken"), Err(Error::Denied));
        v.bindings.install(broken::EXPORT).unwrap();
        v.bindings.install(ok::EXPORT).unwrap();
        assert_eq!(v.host_function(Kind::Engine, "broken"), Err(Error::Denied));
        let live = v.host_function(Kind::Engine, "ok").unwrap();
        assert_eq!(call(&mut v, "outer", &[live]), Ok(Value::Int(13)));
        let host = v.host_function(Kind::Effect, "broken").unwrap();
        let result = call(&mut v, "outer", &[host]);
        expected_calls += 1;
        assert_eq!(PANICS.load(Ordering::Relaxed), expected_calls);
        let f = v.fault().unwrap();
        assert_eq!(
            f.reason,
            Reason::Host {
                name: "broken",
                route: Kind::Effect,
                error: Error::Panicked
            }
        );
        assert_eq!(f.reason.code(), "V007");
        assert_eq!(f.site.span.text(source), Some("callback(n)"));
        assert_eq!((f.line, f.trace.len()), (2, 2));
        if profile == Profile::Debug {
            assert_eq!(result, Err(Trap::Fault));
        } else {
            assert_eq!(result, Ok(Value::Null));
        }
        if profile == Profile::Release {
            assert_eq!(v.logs(), &["fault.hor:2: V007 Effect broken Panicked"]);
            assert!(v.frames().is_empty());
            assert_eq!(
                Session::attach(&mut v).abandon(),
                Err(ActionError::NotPaused)
            );
            continue;
        }
        if profile == Profile::Dev {
            assert_eq!(v.status(), Status::PendingTick);
            let mut s = Session::attach(&mut v);
            assert!(s.pause().is_none());
            assert_eq!(
                s.patch_and_resume(Value::Int(2)),
                Err(ActionError::NotPaused)
            );
            assert_eq!(v.finish_tick(), Err(Trap::Fault));
        }
        assert_eq!(call(&mut v, "outer", &[]), Err(Trap::Busy));
        let mut s = Session::attach(&mut v);
        let paused = s.pause().unwrap();
        let frames = paused.frames().collect::<Vec<_>>();
        assert_eq!(frames[0].expression, "inner(callback,7)");
        assert_eq!(frames[0].function, "outer");
        assert_eq!(frames[1].function, "inner");
        assert_eq!(
            (frames[1].path, frames[1].line, frames[1].column),
            ("fault.hor", 2, 15)
        );
        assert!(frames[1].registers.contains(&Value::Int(7)));
        assert!(paused.frame(2).is_none());
        assert_eq!(s.patch_and_resume(Value::Int(38)), Ok(Value::Int(42)));
        assert_eq!(PANICS.load(Ordering::Relaxed), expected_calls);
        assert_eq!(s.status(), Status::Ready);
        assert!(v.fault().is_none() && v.logs().is_empty());
    }
}

#[test]
fn rejected_patch_preserves_stack_heap_and_pc_then_reenters_at_the_next_instruction() {
    let mut v = debug("var calls=0;func f(x:int):int{calls+=1;let n=9/x; n+1}");
    assert_eq!(call(&mut v, "f", &[Value::Int(0)]), Err(Trap::Fault));
    let before = v.heap().snapshot().to_bytes();
    let regs = v.registers(0).unwrap().to_vec();
    let fault = v.fault().unwrap().clone();
    let steps = v.steps();
    let mut other = Heap::with_limit(4096).unwrap();
    let bad = Value::Object(other.alloc_object().unwrap());
    let mut s = Session::attach(&mut v);
    assert_eq!(s.pause().unwrap().expected, Some(PatchType::Int));
    assert_eq!(
        s.patch_and_resume(bad),
        Err(ActionError::Rejected(Reason::Stale))
    );
    assert!(matches!(
        s.patch_and_resume(Value::Bool(true)),
        Err(ActionError::Rejected(Reason::Boundary { .. }))
    ));
    let pause = s.pause().unwrap();
    assert_eq!(pause.steps, steps);
    assert_eq!(pause.fault, &fault);
    assert_eq!(pause.frame(0).unwrap().registers, regs);
    assert_eq!(pause.heap.snapshot().to_bytes(), before);
    assert_eq!(s.patch_and_resume(Value::Int(41)), Ok(Value::Int(42)));
    assert_eq!(
        s.patch_and_resume(Value::Int(99)),
        Err(ActionError::NotPaused)
    );
    assert_eq!(v.global(Global(0)).unwrap(), &Value::Int(1));
    assert!(v.steps() > steps);
}

#[test]
fn subsequent_traps_are_independent_and_abandon_logs_once() {
    let mut v = debug("func read(a:dynamic):int{let n:int=a.missing;\n n/(1-1) } func done():int=>7;");
    assert_eq!(call(&mut v, "read", &[Value::Null]), Err(Trap::Fault));
    let mut s = Session::attach(&mut v);
    assert_eq!(s.pause().unwrap().fault.reason.code(), "V004");
    assert_eq!(
        s.patch_and_resume(Value::Bool(true)),
        Err(ActionError::Execution(Trap::Fault))
    );
    assert_eq!(s.pause().unwrap().fault.reason.code(), "V002");
    assert_eq!(
        s.patch_and_resume(Value::Int(5)),
        Err(ActionError::Execution(Trap::Fault))
    );
    assert_eq!(s.pause().unwrap().fault.reason, Reason::Zero(5, 0));
    assert_eq!(s.abandon(), Ok(Value::Null));
    assert_eq!(s.abandon(), Err(ActionError::NotPaused));
    assert!(v.frames().is_empty());
    assert_eq!(v.logs(), &["fault.hor:2: V001"]);
    assert_eq!(call(&mut v, "done", &[]), Ok(Value::Int(7)));
}

#[test]
fn paused_initialization_preserves_requested_entry_and_arguments_across_collection() {
    let mut v = debug(
        "var calls=0;calls+=1;let a=8/(1-1);let b=2/(1-1);func use_it(xs:dynamic):int {let n:int=xs[0]; a+b+n}",
    );
    v.heap_mut().set_gc_interval(1.try_into().unwrap());
    let h = v.heap_mut().list_from(vec![Value::Int(5)]).unwrap();
    assert_eq!(call(&mut v, "use_it", &[Value::List(h)]), Err(Trap::Fault));
    assert_eq!(v.finish_tick(), Err(Trap::Fault));
    assert!(v.heap().list(h).is_ok());
    let mut s = Session::attach(&mut v);
    assert_eq!(
        s.patch_and_resume(Value::Int(20)),
        Err(ActionError::Execution(Trap::Fault))
    );
    assert_eq!(s.patch_and_resume(Value::Int(17)), Ok(Value::Int(42)));
    assert_eq!(v.global(Global(0)).unwrap(), &Value::Int(1));
    assert_eq!(v.initialize(), Ok(Value::Null));
}

#[test]
fn patch_failed_await_then_suspend_and_resume_without_replaying() {
    let mut v =
        debug("func run(a:dynamic,b:dynamic):int {let x:int=await a;let y:int=await b;x+y}");
    let a = v.pending().unwrap();
    let b = v.pending().unwrap();
    let Err(Trap::Suspended(h)) = call(&mut v, "run", &[a, b]) else {
        panic!()
    };
    assert_eq!(v.resume_failed(h), Err(Trap::Fault));
    let mut s = Session::attach(&mut v);
    assert_eq!(s.pause().unwrap().frame(0).unwrap().expression, "await a");
    let Err(ActionError::Execution(Trap::Suspended(next))) = s.patch_and_resume(Value::Int(34))
    else {
        panic!()
    };
    assert_eq!(v.resume(next, Value::Int(8)), Ok(Value::Int(42)));
    assert_eq!(v.resume(h, Value::Int(0)), Err(Trap::StaleHandle));
}

#[test]
fn limits_and_entry_errors_cannot_be_skipped_by_patching() {
    let source = "func f(x:int):int=>x+1;";
    for (limits, args, reason) in [
        (
            Limits {
                steps: 1,
                ..Limits::default()
            },
            Value::Int(1),
            "V006",
        ),
        (
            Limits {
                depth: 0,
                ..Limits::default()
            },
            Value::Int(1),
            "V006",
        ),
        (
            Limits {
                registers: 0,
                ..Limits::default()
            },
            Value::Int(1),
            "V006",
        ),
        (Limits::default(), Value::Bool(false), "V002"),
    ] {
        let mut v = vm(source, Profile::Debug, limits);
        assert_eq!(call(&mut v, "f", &[args]), Err(Trap::Fault));
        let mut s = Session::attach(&mut v);
        assert_eq!(s.pause().unwrap().fault.reason.code(), reason);
        assert_eq!(
            s.patch_and_resume(Value::Int(5)),
            Err(ActionError::NotExpression)
        );
        assert_eq!(s.abandon(), Ok(Value::Null));
    }
}

#[test]
fn explicit_host_grants_obey_routes_generations_and_argument_checks() {
    let mut v = debug("func f(callback:dynamic,n:dynamic):int=>callback(n);");
    v.bindings.install(ok::EXPORT).unwrap();
    let handle = v.host_function(Kind::Engine, "ok").unwrap();
    v.heap_mut().set_gc_interval(1.try_into().unwrap());
    v.finish_tick().unwrap();
    assert_eq!(v.host_function(Kind::Engine, "ok"), Ok(handle.clone()));
    assert_eq!(
        call(&mut v, "f", &[handle.clone(), Value::Bool(true)]),
        Err(Trap::Fault)
    );
    assert_eq!(
        v.fault().unwrap().reason,
        Reason::Host {
            name: "ok",
            route: Kind::Engine,
            error: Error::Argument(0)
        }
    );
    let mut s = Session::attach(&mut v);
    assert_eq!(s.abandon(), Ok(Value::Null));
    assert_eq!(v.logs(), &["fault.hor:1: V007 Engine ok Argument(0)"]);
    v.heap_mut().release(&handle).unwrap();
    let forged = v
        .heap_mut()
        .alloc_closure(hidl_runtime::ClosureData {
            function: u32::MAX,
            captures: vec![],
        })
        .unwrap();
    assert_eq!(
        call(&mut v, "f", &[Value::Closure(forged), Value::Int(1)]),
        Err(Trap::Fault)
    );
    // The runtime reports a forged function index as removed (V009) or
    // invalid (V002); either way the call traps instead of running.
    assert!(
        matches!(
            v.fault().unwrap().reason,
            Reason::Invalid | Reason::FunctionRemoved
        ),
        "{:?}",
        v.fault()
    );
    v.abandon();
    let fresh = v.host_function(Kind::Engine, "ok").unwrap();
    assert_ne!(fresh, handle);
    assert_eq!(
        call(&mut v, "f", &[handle, Value::Int(0)]),
        Err(Trap::Fault)
    );
    assert_eq!(v.fault().unwrap().reason, Reason::Stale);
    v.abandon();
    assert_eq!(
        call(&mut v, "f", &[fresh, Value::Int(40)]),
        Ok(Value::Int(42))
    );
}

#[test]
fn a_bad_write_cannot_be_patched_past_a_collection_contract() {
    let source = "let xs:list<int>=[1];func write(x:dynamic){xs[0]=x;}";
    let mut v = debug(&format!("loose;{source}"));
    assert_eq!(
        call(&mut v, "write", &[Value::Bool(false)]),
        Err(Trap::Fault)
    );
    let mut s = Session::attach(&mut v);
    assert_eq!(
        s.patch_and_resume(Value::Int(4)),
        Err(ActionError::NotExpression)
    );
    assert_eq!(s.abandon(), Ok(Value::Null));
    let Value::List(h) = v.global(Global(0)).unwrap() else {
        panic!()
    };
    assert_eq!(v.heap().list(*h).unwrap(), [Value::Int(1)]);

    // Where types are checked the value is looked at before it is written, so another one can take its place if it fits.
    let mut v = debug(source);
    assert_eq!(call(&mut v, "write", &[Value::Bool(false)]), Err(Trap::Fault));
    let mut s = Session::attach(&mut v);
    assert!(matches!(s.patch_and_resume(Value::Bool(true)), Err(ActionError::Rejected(Reason::Boundary { .. }))));
    assert_eq!(s.patch_and_resume(Value::Int(4)), Ok(Value::Null));
    let Value::List(h) = v.global(Global(0)).unwrap() else { panic!() };
    assert_eq!(v.heap().list(*h).unwrap(), [Value::Int(4)]);
}

#[test]
fn fault_matrix_preserves_source_and_live_state() {
    for (source, code) in [
        ("func f():int=>5/(1-1);", "V001"),
        ("func f():int{let x:dynamic=false;x as int}", "V002"),
        ("func f():dynamic{let xs=[5];xs[4]}", "V003"),
        ("func f():dynamic{let x:dynamic=null;x.missing}", "V004"),
        ("func f():dynamic{let x=new {x:1};x.missing}", "V004"),
        ("func f():int=>f();", "V006"),
        ("func f():dynamic=>[1,2,3];", "V006"),
    ] {
        let mut v = vm(
            source,
            Profile::Debug,
            Limits {
                depth: 3,
                heap_bytes: if source.contains("[1,2,3]") {
                    1
                } else {
                    1 << 20
                },
                ..Limits::default()
            },
        );
        assert_eq!(call(&mut v, "f", &[]), Err(Trap::Fault), "{source}");
        let mut s = Session::attach(&mut v);
        let pause = s.pause().unwrap();
        assert_eq!(pause.fault.reason.code(), code, "{source}");
        assert_eq!(pause.frames().len(), pause.fault.trace.len());
        assert!(pause.frames().all(|f| !f.expression.is_empty()));
        assert_eq!(s.abandon(), Ok(Value::Null));
        assert_eq!(v.logs(), &[format!("fault.hor:1: {code}")]);
    }
}
