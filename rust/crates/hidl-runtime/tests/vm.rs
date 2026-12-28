#![cfg(feature = "vm")]
use hidl_compiler::{
    Module, Profile, compile,
    mir::{FnId, Type},
};
use hidl_runtime::{
    Heap, Trap, Value, Vm,
    vm::{Limits, Reason, Status},
};

fn load(src: &str, profile: Profile, limits: Limits) -> Vm {
    let program = compile(
        &[Module {
            path: "tests.hor",
            source: src,
        }],
        profile,
    );
    assert!(program.error().is_none(), "{:?}", program.error());
    Vm::with_limits(program, limits).unwrap()
}

#[test]
fn rejected_program_is_diagnostic_only_in_every_profile() {
    use hidl_compiler::{Program, bytecode::CompileError, mir::LowerError};
    let modules = [Module {
        path: "bad.hor",
        source: "let earlier = 1; let x = missing;",
    }];
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let program: Program = compile(&modules, profile);
        assert_eq!(program.profile(), profile);
        let Some(CompileError::Lower(LowerError::Resolution(site))) = program.error() else {
            panic!("{:?}", program.error());
        };
        assert_eq!(site.span.text(modules[0].source), Some("missing"));
        assert!(program.bytecode().is_empty());
        assert!(program.mir().functions.is_empty());
        assert!(matches!(Vm::load(program), Err(Trap::InvalidProgram)));
    }
}
fn debug(src: &str) -> Vm {
    load(src, Profile::Debug, Limits::default())
}
fn function(vm: &Vm, name: &str) -> FnId {
    vm.program().lookup("tests.hor", name).unwrap()
}

#[test]
fn nested_suspension_keeps_cells_frames_and_pc_then_consumes_once() {
    let mut vm = debug(
        "func task(x: dynamic): int { var n=5; let read=()=>n; let a: int=await x; n+=a; read() } func outer(x: dynamic): int => task(x);",
    );
    let outer = function(&vm, "outer");
    assert_eq!(vm.call(outer, &[Value::Int(7)]), Ok(Value::Int(12)));
    let pending = vm.pending().unwrap();
    let Err(Trap::Suspended(h)) = vm.call(outer, std::slice::from_ref(&pending)) else {
        panic!("{:?}", vm.fault())
    };
    assert!(vm.frames().is_empty());
    assert_eq!(Value::Coroutine(vm.waiting_on(h).unwrap()), pending);
    let data = vm.heap().coroutine(h).unwrap();
    assert_eq!(data.function, function(&vm, "task").0);
    assert_eq!(data.version, 1);
    assert!(data.stack.iter().any(|v| matches!(v, Value::Cell(_))));
    let checkpoint = vm.heap().snapshot().to_bytes();
    vm.finish_tick().unwrap();
    // With HIDL_GC_CHECK every tick collects, and the state says so.
    if std::env::var_os("HIDL_GC_CHECK").is_none() {
        assert_eq!(vm.heap().snapshot().to_bytes(), checkpoint);
    }
    assert_eq!(vm.call(outer, &[Value::Int(1)]), Ok(Value::Int(6)));
    assert_eq!(vm.resume(h, Value::Int(37)), Ok(Value::Int(42)));
    assert_eq!(vm.resume(h, Value::Int(99)), Err(Trap::StaleHandle));
    assert!(vm.heap().coroutine(h).is_err());
}

#[test]
fn independent_waiters_and_faults_resume_at_original_site() {
    let src = "func wait_for(x: dynamic): int { let y: int=await x; y }";
    let mut vm = debug(src);
    let id = function(&vm, "wait_for");
    let pending = vm.pending().unwrap();
    let mut start = || match vm.call(id, std::slice::from_ref(&pending)) {
        Err(Trap::Suspended(h)) => h,
        r => panic!("{r:?}"),
    };
    let first = start();
    let second = start();
    assert_eq!(vm.resume(second, Value::Int(4)), Ok(Value::Int(4)));
    assert_eq!(vm.resume_failed(first), Err(Trap::Fault));
    let f = vm.fault().unwrap();
    assert_eq!(f.reason, Reason::FailedAwait(Default::default()));
    assert_eq!(f.site.span.text(src), Some("await x"));
    assert_eq!(vm.status(), Status::Paused);
    assert_eq!(vm.call(id, &[]), Err(Trap::Busy));
    vm.abandon();
    assert_eq!(vm.status(), Status::Ready);
}

#[test]
fn tick_budget_is_shared_and_cancellation_reaches_all_profiles() {
    let src = "func one(): int => 1; func spin() { while (true) { } }";
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let mut vm = load(
            src,
            profile,
            Limits {
                steps: 8,
                ..Limits::default()
            },
        );
        let one = function(&vm, "one");
        let spin = function(&vm, "spin");
        vm.initialize().unwrap();
        vm.finish_tick().unwrap();
        for _ in 0..4 {
            assert_eq!(vm.call(one, &[]), Ok(Value::Int(1)));
        }
        assert_eq!(vm.steps(), 8);
        if profile == Profile::Release {
            assert_eq!(vm.call(one, &[]), Ok(Value::Int(1)));
            assert_eq!(vm.steps(), 10);
        } else {
            let _ = vm.call(spin, &[]);
            assert_eq!(vm.fault().unwrap().reason, Reason::Steps(8));
            assert_eq!(vm.steps(), 8);
            assert_eq!(vm.finish_tick(), Err(Trap::Fault));
            vm.abandon();
            vm.finish_tick().unwrap();
            let _ = vm.call(spin, &[]);
            assert_eq!(vm.fault().unwrap().reason, Reason::Steps(8));
            vm.abandon();
        }
        vm.finish_tick().unwrap();
        vm.cancellation().cancel();
        let _ = vm.call(spin, &[]);
        assert_eq!(vm.fault().unwrap().reason, Reason::Cancelled);
        assert_eq!(vm.steps(), 0);
    }
}

#[test]
fn explicit_stack_caps_and_partial_fault_state() {
    let mut vm = load(
        "func recurse(n: int): int => recurse(n+1);",
        Profile::Debug,
        Limits {
            depth: if cfg!(miri) { 8 } else { 256 },
            ..Limits::default()
        },
    );
    assert_eq!(
        vm.call(function(&vm, "recurse"), &[Value::Int(0)]),
        Err(Trap::Fault)
    );
    let depth = vm.frames().len();
    assert_eq!(depth, if cfg!(miri) { 8 } else { 256 });
    assert_eq!(vm.fault().unwrap().reason, Reason::Depth(depth));
    let mut vm = load(
        "func add(x: int): int => x+1;",
        Profile::Debug,
        Limits {
            registers: 1,
            ..Limits::default()
        },
    );
    assert_eq!(
        vm.call(function(&vm, "add"), &[Value::Int(0)]),
        Err(Trap::Fault)
    );
    assert_eq!(vm.fault().unwrap().reason, Reason::Registers);
    let mut vm = load(
        "let xs=[1,2,3];",
        Profile::Debug,
        Limits {
            heap_bytes: 1,
            ..Limits::default()
        },
    );
    assert_eq!(vm.initialize(), Err(Trap::Fault));
    assert_eq!(vm.fault().unwrap().reason, Reason::Heap);
    assert!(vm.fault().unwrap().reason.to_string().contains("Script memory limit exceeded. Check for a loop that creates"));
    assert_eq!(vm.heap().allocations(), 0);
}

#[test]
fn field_positions_follow_keys_and_never_retain_values_or_handles() {
    let src = "func read(x: dynamic): dynamic => x.n;";
    let mut vm = debug(src);
    let read = function(&vm, "read");
    let a = vm.heap_mut().alloc_object().unwrap();
    let b = vm.heap_mut().alloc_object().unwrap();
    let map = vm.heap_mut().alloc_map().unwrap();
    vm.heap_mut().set_field(a, "other", Value::Int(0)).unwrap();
    vm.heap_mut().set_field(a, "n", Value::Int(1)).unwrap();
    vm.heap_mut().set_field(b, "n", Value::Int(2)).unwrap();
    vm.heap_mut().set_field(b, "other", Value::Int(0)).unwrap();
    vm.heap_mut().map_insert(map, "n", Value::Int(3)).unwrap();
    assert_eq!(vm.program().member_sites(), 1);
    for (value, n) in [
        (a.into(), 1),
        (a.into(), 1),
        (map.into(), 3),
        (b.into(), 2),
        (a.into(), 1),
    ] {
        assert_eq!(vm.call(read, &[value]), Ok(Value::Int(n)));
    }
    vm.heap_mut().remove_field(a, "other").unwrap();
    vm.heap_mut().set_field(a, "n", Value::Int(4)).unwrap();
    assert_eq!(vm.call(read, &[a.into()]), Ok(Value::Int(4)));
    vm.heap_mut().remove_field(a, "n").unwrap();
    vm.heap_mut().set_field(a, "wrong", Value::Int(5)).unwrap();
    assert_eq!(vm.call(read, &[a.into()]), Err(Trap::Fault));
    let fault = vm.fault().unwrap();
    assert_eq!(fault.reason.code(), "V004");
    assert_eq!(fault.reason.to_string(), "This object has no member 'n'. Available: wrong.");
    assert_eq!(fault.site.span.text(src), Some("x.n"));
    vm.abandon();
    let child = Value::List(vm.heap_mut().alloc_list().unwrap());
    vm.heap_mut().set_field(b, "n", child.clone()).unwrap();
    assert_eq!(vm.call(read, &[b.into()]), Ok(child.clone()));
    vm.heap_mut().release(&child).unwrap();
    let _replacement = vm.heap_mut().alloc_list().unwrap();
    assert_eq!(vm.call(read, &[b.into()]), Err(Trap::Fault));
    assert_eq!(vm.fault().unwrap().reason, Reason::Stale);
    #[cfg(feature = "vm-stats")]
    {
        let stats = vm.take_stats();
        // The shrunken object has no field at the old offset, hence no
        // comparison there. Maps use their own lookup.
        assert_eq!((stats.reads, stats.hint_hits, stats.probes), (8, 3, 14));
    }
}

#[test]
fn direct_branch_keeps_the_faulting_pc_and_budget_on_both_arms() {
    use hidl_compiler::bytecode::Code;
    let src = "func select(n: int): int { if(n>0) return n+1; return n-1; }";
    for profile in [Profile::Debug, Profile::Dev] {
        for n in [-1, 1] {
            let mut vm = load(
                src,
                profile,
                Limits {
                    steps: 3,
                    ..Limits::default()
                },
            );
            let id = function(&vm, "select");
            vm.initialize().unwrap();
            vm.finish_tick().unwrap();
            let code = &vm.program().entry(id).unwrap().code;
            let Code::BranchDirect(_, targets) = code[2] else {
                panic!("{code:?}")
            };
            let target = targets[usize::from(n < 0)];
            let _ = vm.call(id, &[Value::Int(n)]);
            let fault = vm.fault().unwrap();
            assert_eq!(fault.reason, Reason::Steps(3));
            assert_eq!(vm.steps(), 3);
            assert_eq!(fault.trace.last().unwrap().pc, target);
            assert_eq!(
                fault.site,
                vm.program().debug_info(id).unwrap()[target as usize]
            );
        }
    }
}

#[test]
fn host_guards_foreign_handles_and_stale_children() {
    let mut vm = debug("func read(x: dynamic): int => x.n; func int_only(x: int): int => x;");
    let read = function(&vm, "read");
    let int_only = function(&vm, "int_only");
    let mut other = Heap::with_limit(4096).unwrap();
    let foreign = Value::Object(other.alloc_object().unwrap());
    assert_eq!(vm.call(read, &[foreign]), Err(Trap::Fault));
    assert_eq!(vm.fault().unwrap().reason, Reason::Stale);
    vm.abandon();
    let parent = vm.heap_mut().alloc_object().unwrap();
    let child = Value::List(vm.heap_mut().alloc_list().unwrap());
    vm.heap_mut().set_field(parent, "n", child.clone()).unwrap();
    vm.heap_mut().release(&child).unwrap();
    assert_eq!(vm.call(read, &[Value::Object(parent)]), Err(Trap::Fault));
    assert_eq!(vm.fault().unwrap().reason, Reason::Stale);
    vm.abandon();
    assert_eq!(vm.call(int_only, &[Value::Bool(false)]), Err(Trap::Fault));
    assert_eq!(
        vm.fault().unwrap().reason,
        Reason::Boundary {
            expected: Type::Int,
            actual: Type::Bool
        }
    );
}

#[test]
fn snapshots_iteration_before_mutation_and_preserves_types_through_aliases() {
    let mut vm = debug(
        "func copy(): int { let xs: list<int>=[1,2,3]; var n=0; for (i,v in xs) { n+=v; xs.push(8); } n } func fail(){let xs:list<int>=[1]; let a:dynamic=xs; a[0]=false;}",
    );
    assert_eq!(vm.call(function(&vm, "copy"), &[]), Ok(Value::Int(6)));
    assert_eq!(vm.call(function(&vm, "fail"), &[]), Err(Trap::Fault));
    assert_eq!(
        vm.fault().unwrap().reason,
        Reason::Boundary {
            expected: Type::Int,
            actual: Type::Bool
        }
    );
}

#[test]
fn phi_cycles_and_loop_live_through_values_match_wrapping_model() {
    let mut vm = debug(
        "func run(n: int, bias: int): int { var a=1;var b=3;var c=5;for(i in 0..n){let old=a; a=b;b=c;c=old; if (i%3==1) continue; c=c*bias+i; } a*7+b*11+c }",
    );
    let id = function(&vm, "run");
    let mut seed = 0x0102_0304_0506_i64;
    for _ in 0..if cfg!(miri) { 3 } else { 4096 } {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let n = if cfg!(miri) { seed & 3 } else { seed & 63 };
        let (mut a, mut b, mut c) = (1_i64, 3_i64, 5_i64);
        for i in 0..n {
            (a, b, c) = (b, c, a);
            if i % 3 != 1 {
                c = c.wrapping_mul(seed).wrapping_add(i);
            }
        }
        let expected = (a.wrapping_mul(7))
            .wrapping_add(b.wrapping_mul(11))
            .wrapping_add(c);
        assert_eq!(
            vm.call(id, &[Value::Int(n), Value::Int(seed)]),
            Ok(Value::Int(expected))
        );
        vm.finish_tick().unwrap();
    }
}

#[test]
fn slices_count_scalars_and_reject_reverse_or_negative_bounds() {
    let mut vm = debug(
        "func head(x: text): text=>x[..^1]; func tail(x: text): text=>x[1..]; func bad(x: text): text=>x[2..1];",
    );
    for (name, want) in [("head", "雪"), ("tail", "🦀")] {
        assert_eq!(
            vm.call(function(&vm, name), &[Value::Text("雪🦀".into())]),
            Ok(Value::Text(want.into()))
        );
    }
    assert_eq!(
        vm.call(function(&vm, "bad"), &[Value::Text("abc".into())]),
        Err(Trap::Fault)
    );
    assert_eq!(vm.fault().unwrap().reason.code(), "V003");
}

#[test]
fn host_reclamation_invalidates_wait_tokens_without_executing() {
    let mut vm = debug("func f(x:dynamic): dynamic=>await x;");
    let token = vm.pending().unwrap();
    let Err(Trap::Suspended(handle)) = vm.call(function(&vm, "f"), std::slice::from_ref(&token))
    else {
        panic!()
    };
    let steps = vm.steps();
    vm.heap_mut().release(&token).unwrap();
    assert_eq!(vm.resume(handle, Value::Int(1)), Err(Trap::StaleHandle));
    assert_eq!(vm.steps(), steps);
}

#[test]
fn ieee_edges_and_large_mixed_comparisons() {
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let mut vm = load(
            "func less(a:int,b:float): bool=>a<b; func rem(x:f32,y:f32):f32=>x%y; func div(a:int,b:int):int=>a/b;",
            profile,
            Limits::default(),
        );
        let less = function(&vm, "less");
        for (a, b, want) in [
            (i64::MAX, 9223372036854775808.0, true),
            (i64::MIN, -9223372036854775808.0, false),
            (-1, -0.5, true),
            (1, f64::NAN, false),
            (0, -0.0, false),
        ] {
            assert_eq!(
                vm.call(less, &[Value::Int(a), Value::F64(b)]),
                Ok(Value::Bool(want))
            );
        }
        let Value::F32(nan) = vm
            .call(function(&vm, "rem"), &[Value::F32(1.0), Value::F32(0.0)])
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(nan.to_bits(), 0x7fc00000);
        let div = function(&vm, "div");
        assert_eq!(
            vm.call(div, &[Value::Int(i64::MIN), Value::Int(-1)]),
            Ok(Value::Int(i64::MIN))
        );
        assert_eq!(
            vm.call(div, &[Value::Int(-7), Value::Int(3)]),
            Ok(Value::Int(-2))
        );
    }
}

#[test]
fn generated_dynamic_inputs_never_panic_or_escape_limits() {
    let mut vm = debug(
        "func apply(x:dynamic,i:dynamic):dynamic=>x[i]; func dispatch(f:dynamic,x:dynamic):dynamic=>f(x);",
    );
    let index = function(&vm, "apply");
    let call = function(&vm, "dispatch");
    let object = vm.heap_mut().alloc_object().unwrap();
    let list = vm.heap_mut().list_from(vec![Value::Int(5)]).unwrap();
    // They are used in many ticks.
    let _held = (vm.heap_mut().root(object).unwrap(), vm.heap_mut().root(list).unwrap());
    let (object, list) = (Value::Object(object), Value::List(list));
    let values = [
        Value::Null,
        Value::Int(i64::MIN),
        Value::Int(0),
        Value::Int(i64::MAX),
        Value::F32(f32::NAN),
        Value::Bool(false),
        Value::Text("雪".into()),
        object,
        list,
    ];
    for a in &values {
        for b in &values {
            for id in [index, call] {
                let result = vm.call(id, &[a.clone(), b.clone()]);
                if result.is_err() {
                    assert_eq!(result, Err(Trap::Fault));
                    assert!(matches!(
                        vm.fault().unwrap().reason.code(),
                        "V002" | "V003" | "V004"
                    ));
                    vm.abandon();
                }
                assert!(vm.steps() < 32);
                vm.finish_tick().unwrap();
            }
        }
    }
}
