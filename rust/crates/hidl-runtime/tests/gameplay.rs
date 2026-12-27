#![cfg(feature = "vm")]

use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::{Trap, Value, Vm};
#[cfg(feature = "bindings")]
use std::time::Duration;

fn load(source: &str) -> Vm {
    let program = compile(
        &[Module {
            path: "gameplay.hor",
            source,
        }],
        Profile::Debug,
    );
    assert!(
        program.error().is_none(),
        "{:?} {:?}",
        program.error(),
        hidl_compiler::resolve(&[Module {
            path: "gameplay.hor",
            source
        }])
        .errors
    );
    let mir = hidl_compiler::mir::print(program.mir()).unwrap();
    let decoded = hidl_compiler::mir::parse(&mir).unwrap();
    assert_eq!(hidl_compiler::mir::print(&decoded).unwrap(), mir);
    Vm::load(program).unwrap()
}

fn run(vm: &mut Vm, name: &str) -> Result<Value, Trap> {
    vm.call(vm.program().lookup("gameplay.hor", name).unwrap(), &[])
}

#[test]
fn class_instances_bind_defaults_and_dispatch_events() {
    let mut vm = load(
        r#"
        class Fighter(start: int = 100) { public:
            var hp: int = start;
            event hit(value: int);
            func land(n: int): int {
                hp -= n;
                hit(n);
                this.hp
            }
        }
        func test(): int {
            let a = Fighter();
            let b = Fighter(120);
            var hits = 0;
            a.hit += (x) => { hits += x; };
            a.hit += (x) => { hits += x * 2; };
            let hp_a: int = a.land(12);
            let hp_b: int = b.land(20);
            hp_a + hp_b + hits
        }
        "#,
    );
    assert_eq!(
        run(&mut vm, "test"),
        Ok(Value::Int(224)),
        "{:?}",
        vm.fault()
    );
}

#[test]
fn qualified_cases_construct_and_destructure() {
    let mut vm = load(
        r#"
        enum Loop { always, once }
        union Hit { landed(damage: int), miss }
        union OtherHit { landed(damage: int), miss }
        struct Move { repeat: Loop = once }
        func choose(hit: Hit): int {
            match hit {
                landed(amount) when amount > 0 => amount,
                landed(amount) => 1,
                Hit.miss => 2,
                _ => 0
            }
        }
        func test(): int {
            let move: Move = {};
            if (Loop.always == Loop.once || move.repeat != Loop.once) { return 0; }
            let tries = choose(Hit.landed(120)) + choose(Hit.landed(-5)) + choose(Hit.miss);
            tries + choose(null)
        }
        "#,
    );
    assert_eq!(
        run(&mut vm, "test"),
        Ok(Value::Int(123)),
        "{:?}",
        vm.fault()
    );
}

#[cfg(feature = "bindings")]
#[test]
fn nested_timer_waits_resume_at_the_checkpointed_deadline() {
    let mut vm = load(
        r#"
        func wait_for(): int {
            await 12fr;
            await next_tick;
            await 75ms;
            40
        }
        func test(): int {
            let score: int = await wait_for();
            score + 2
        }
        "#,
    );
    let Err(Trap::Suspended(first)) = run(&mut vm, "test") else {
        panic!("{:?}", vm.fault());
    };
    assert_eq!(vm.resume(first, Value::Null), Err(Trap::Busy));
    vm.advance_timers(11, Duration::ZERO).unwrap();
    assert_eq!(vm.ready_timers().count(), 0);
    vm.finish_tick().unwrap();
    let checkpoint = vm.checkpoint().unwrap();

    vm.cancel_suspension(first).unwrap();
    assert_eq!(vm.resume(first, Value::Null), Err(Trap::StaleHandle));
    vm.restore(&checkpoint).unwrap();
    assert_eq!(vm.checkpoint().unwrap().to_bytes(), checkpoint.to_bytes());
    vm.advance_timers(1, Duration::ZERO).unwrap();
    assert_eq!(vm.ready_timers().collect::<Vec<_>>(), vec![first]);
    let Err(Trap::Suspended(next)) = vm.resume(first, Value::Null) else {
        panic!("{:?}", vm.fault());
    };
    vm.advance_timers(1, Duration::ZERO).unwrap();
    let Err(Trap::Suspended(duration)) = vm.resume(next, Value::Null) else {
        panic!("{:?}", vm.fault());
    };
    vm.advance_timers(0, Duration::from_millis(74)).unwrap();
    assert_eq!(vm.ready_timers().count(), 0);
    vm.advance_timers(0, Duration::from_millis(1)).unwrap();
    assert_eq!(vm.ready_timers().collect::<Vec<_>>(), vec![duration]);
    assert_eq!(vm.resume(duration, Value::Null), Ok(Value::Int(42)));
}

#[cfg(feature = "bindings")]
#[test]
fn gameplay_reflection_and_host_dispatch_cover_world_contracts() {
    use hidl_compiler::gameplay::{Lifecycle, WorldSchema};
    use std::collections::BTreeMap;

    let source = r#"
        component Health {
            @group("Life") max: int in 1 to 999 = 100,
            current: int = this.max
        }
        behaviour Player(speed: f32 in 1 to 500 = 240, jump: length = 72px) for prefabs.player {
            expects { body: CharacterBody2D, sprite: Sprite2D }
            var score: int = 0;
            on ready { await 12fr; this.score = me.points; }
            on fixed_tick(dt) { this.score += dt; }
            func score_now(): int => this.score;
        }
        func component_default(): int {
            let health: Health = {};
            health.current
        }
        "#;
    let res = hidl_compiler::resolve(&[Module {
        path: "gameplay.hor",
        source,
    }]);
    let mut schema = WorldSchema {
        bindings: BTreeMap::from([(
            "me".into(),
            BTreeMap::from([("points".into(), "int".into())]),
        )]),
        targets: BTreeMap::from([(
            "prefabs.player".into(),
            BTreeMap::from([
                ("body".into(), "CharacterBody2D".into()),
                ("sprite".into(), "Sprite2D".into()),
            ]),
        )]),
        is_published: false,
    };
    let program = hidl_compiler::bytecode::compile_gameplay(&res, Profile::Debug, &schema).unwrap();
    let health = &program.gameplay().components[0];
    assert_eq!(health.name, "Health");
    assert_eq!(health.fields[0].annotations[0].arguments, ["\"Life\""]);
    assert_eq!(health.fields[0].default.as_deref(), Some("100"));
    assert_eq!(health.fields[1].default.as_deref(), Some("this.max"));

    let player = &program.gameplay().behaviours[0];
    assert_eq!(player.parameters[1].default.as_deref(), Some("72px"));
    assert_eq!(player.target.as_deref(), Some("prefabs.player"));
    assert_eq!(player.expects[0].ty.as_deref(), Some("CharacterBody2D"));
    assert!(player.hooks[Lifecycle::FixedTick as usize].is_some());

    let ctor = player.constructor;
    let mut vm = Vm::load(program).unwrap();
    assert_eq!(run(&mut vm, "component_default"), Ok(Value::Int(100)));
    let me = vm.heap_mut().alloc_object().unwrap();
    vm.heap_mut()
        .set_field(me, "points", Value::Int(9))
        .unwrap();
    let instance = vm
        .spawn_behaviour(ctor, &[], &[("me", Value::Object(me))])
        .unwrap();
    let Err(Trap::Suspended(ready)) = vm.call_lifecycle(instance, Lifecycle::Ready, &[]) else {
        panic!("{:?}", vm.fault());
    };
    vm.finish_tick().unwrap();
    let checkpoint = vm.checkpoint().unwrap();
    vm.advance_timers(12, Duration::ZERO).unwrap();
    assert_eq!(vm.resume(ready, Value::Null), Ok(Value::Null));
    assert_eq!(
        vm.heap().object(instance).unwrap().get("score"),
        Some(&Value::Int(9))
    );
    vm.restore(&checkpoint).unwrap();
    vm.advance_timers(12, Duration::ZERO).unwrap();
    assert_eq!(vm.resume(ready, Value::Null), Ok(Value::Null));
    vm.call_lifecycle(instance, Lifecycle::FixedTick, &[Value::Int(3)])
        .unwrap();
    assert_eq!(
        vm.heap().object(instance).unwrap().get("score"),
        Some(&Value::Int(12))
    );

    schema.bindings.get_mut("me").unwrap().clear();
    schema
        .targets
        .get_mut("prefabs.player")
        .unwrap()
        .remove("body");
    match hidl_compiler::bytecode::compile_gameplay(&res, Profile::Debug, &schema) {
        Err(hidl_compiler::bytecode::CompileError::Type(errors)) => {
            assert_eq!(
                errors.iter().map(|e| e.code).collect::<Vec<_>>(),
                ["T019", "T019"]
            );
        }
        _ => panic!("host schema mismatch should be diagnosed"),
    }
}

#[test]
fn v2_examples_initialize_without_runtime_faults() {
    for source in [
        include_str!("../../../../docs/spec/v1/examples/behavior.hor"),
        include_str!("../../../../docs/spec/v1/examples/types.hor"),
        include_str!("../../../../docs/spec/v1/examples/moves.hor"),
        include_str!("../../../../docs/spec/v1/examples/match.hor"),
    ] {
        let mut vm = load(source);
        assert_eq!(vm.initialize(), Ok(Value::Null), "{:?}", vm.fault());
    }
}

#[test]
fn a_hook_does_not_hide_the_function_of_its_name() {
    use hidl_compiler::gameplay::Lifecycle;
    const SOURCE: &str = "var gone: int = 0;
        func destroy(n: int) { gone += n; }
        func total(): int => gone;
        behaviour Bomb() {
            on destroy { gone += 100; }
            on tick(dt) { destroy(3); }
        }";
    fn resolved(source: &str) -> hidl_compiler::Resolution<'_> {
        let path = "gameplay.hor";
        hidl_compiler::resolve(&[Module { path, source }])
    }
    let program = hidl_compiler::bytecode::compile_gameplay(
        &resolved(SOURCE),
        Profile::Dev,
        &Default::default(),
    )
    .unwrap();
    let bomb = program.gameplay().behaviours[0].constructor;
    let mut vm = Vm::load(program).unwrap();
    vm.initialize().unwrap();
    let bomb = vm.spawn_behaviour(bomb, &[], &[]).unwrap();
    vm.call_lifecycle(bomb, Lifecycle::Tick, &[Value::F32(0.1)])
        .unwrap();
    assert_eq!(run(&mut vm, "total"), Ok(Value::Int(3)));
    vm.call_lifecycle(bomb, Lifecycle::Destroy, &[]).unwrap();
    assert_eq!(run(&mut vm, "total"), Ok(Value::Int(103)));

    // One behaviour still has only one thing of a name.
    for more in [
        "on destroy {}",
        "func destroy() {}",
        "var destroy: int = 1;",
    ] {
        let twice = SOURCE.replace("on tick", &format!("{more} on tick"));
        let resolved = resolved(&twice);
        let errors: Vec<_> = resolved.errors.iter().map(|e| e.code).collect();
        assert_eq!(errors, ["R003"], "{more}");
    }
}
