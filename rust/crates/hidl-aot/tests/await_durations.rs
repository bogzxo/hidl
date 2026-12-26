//! `await 30fr`, `await 500ms` and `await 2s` wait that long, as
//! `await wait(30fr)` does, on the VM and with compiled code around them.
use hidl_aot::{LoadedAotImage, compile_aot_image};
use hidl_compiler::{Module, Profile, compile_report, types::TypingMode};
use hidl_native::JitModule;
use hidl_runtime::{
    Trap, Value, Vm,
    vm::{Reason, TimerDelay},
};
use std::{rc::Rc, time::Duration};

const PATH: &str = "main.hor";

const SOURCE: &str = r#"
    var log: int = 0;
    class Door(time: dynamic) { public:
        var pause: dynamic = time;
        func open(): int { await this.pause; 1 }
    }
    // Compiled code around the wait
    func weigh(n: int): int { var sum = 0; for (i in 0..n) { sum += i * 3; } sum }

    func frames(): int { let a = weigh(4); await 30fr; a + weigh(3) }
    func frames_call(): int { let a = weigh(4); await wait(30fr); a + weigh(3) }
    func millis(): int { await 500ms; 27 }
    func millis_call(): int { await wait(500ms); 27 }
    func seconds(): int { await 2s; 27 }
    func seconds_call(): int { await wait(2s); 27 }

    func grouped(): int { await (30fr); 27 }
    func variable(): int { let pause = 30fr; await pause; 27 }
    func sum(): int { let pause = 10fr; await (pause + 20fr); 27 }
    func anything(): int { let pause: dynamic = 30fr; await pause; 27 }
    func item(): int { let pauses = [1fr, 30fr]; await pauses[1]; 27 }
    func member(): int { 26 + await Door(30fr).open() }
    func chosen(): int { let long = weigh(2) > 0; await (long ? 30fr : 1fr); 27 }

    func until(frames: int): int { await wait(frames); 27 }
    func long(time: duration): int { await time; 27 }

    func result(): bool => is_null(await 30fr);
    func is_null(x: dynamic): bool => x == null;
    func protected(): int { let r = try await 30fr else 5; r == null ? 27 : 0 }
    func protected_call(): int { let r = try await wait(30fr) else 5; r == null ? 27 : 0 }

    func at_once(): int { await 0fr; await 0s; let none: dynamic = 0ms; await none; 27 }
    func backwards(): int { let back = 1fr - 2fr; await back; 27 }

    // What a call gives back is its result, not a time to wait
    func cooldown(): duration => 500ms;
    func untyped(): dynamic => 30fr;
    func values(): bool { let a = await cooldown(); let b = await untyped(); a == 500ms && b == 30fr }
    func rest() { await 30fr; }
    func called(): int { await rest(); 27 }
    func plain(): int { let b: dynamic = 26; let c: int = await b; 1 + c }
"#;

/// Runs a check on the VM alone in every profile, and with JIT and AOT code.
fn on_every_tier(check: impl Fn(&str, &mut Vm)) {
    let build = |profile, mode| {
        let module = Module {
            path: PATH,
            source: SOURCE,
        };
        let output = compile_report(&[module], profile, mode);
        let Some(program) = output.program else {
            panic!("{:?}", output.diagnostics)
        };
        Rc::new(program)
    };
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
            let mut vm = Vm::from_shared(build(profile, mode), Default::default()).unwrap();
            check(&format!("VM {mode:?} {profile:?}"), &mut vm);
        }
        let program = build(Profile::Release, mode);
        let jit = JitModule::compile(program.clone()).unwrap();
        let weigh = program.lookup(PATH, "weigh").unwrap();
        assert!(jit.unsupported(weigh).is_none(), "weigh is native");
        let mut vm = Vm::from_shared(program.clone(), Default::default()).unwrap();
        assert!(jit.install(&mut vm));
        check(&format!("JIT {mode:?}"), &mut vm);

        let image = compile_aot_image(&program).unwrap();
        let image = LoadedAotImage::from_bytes(&image.image_bytes).unwrap();
        assert!(image.native_function_count() > 0);
        let mut vm = Vm::from_shared_arc(image.program().clone(), Default::default()).unwrap();
        assert!(image.install(&mut vm));
        check(&format!("AOT {mode:?}"), &mut vm);
    }
}

fn start(vm: &mut Vm, name: &str) -> Result<Value, Trap> {
    let id = vm.program().lookup(PATH, name).unwrap();
    vm.call(id, &[])
}

/// `name` waits for `delay` to the frame or nanosecond, once, and then returns `end`.
fn waits(at: &str, vm: &mut Vm, name: &str, delay: TimerDelay, end: Value) {
    let at = format!("{at} {name}");
    let Err(Trap::Suspended(wait)) = start(vm, name) else {
        panic!("{at} does not wait: {:?}", vm.fault());
    };
    assert_eq!(vm.timer_delay(wait), Ok(Some(delay)), "{at}");
    match delay {
        TimerDelay::Frames(n) => vm.advance_timers(n - 1, Duration::from_secs(60)),
        TimerDelay::Time(t) => vm.advance_timers(600, t - Duration::from_nanos(1)),
    }
    .unwrap();
    assert_eq!(vm.ready_timers().count(), 0, "{at}");
    assert_eq!(vm.resume(wait, Value::Null), Err(Trap::Busy), "{at}");
    match delay {
        TimerDelay::Frames(_) => vm.advance_timers(1, Duration::ZERO),
        TimerDelay::Time(_) => vm.advance_timers(0, Duration::from_nanos(1)),
    }
    .unwrap();
    assert_eq!(vm.ready_timers().collect::<Vec<_>>(), [wait], "{at}");
    assert_eq!(vm.resume(wait, Value::Null), Ok(end), "{at}");
    assert!(vm.fault().is_none(), "{at}");
}

#[test]
fn a_frame_count_or_duration_is_waited_for() {
    use TimerDelay::{Frames, Time};
    on_every_tier(|at, vm| {
        for name in [
            "frames",
            "frames_call",
            "grouped",
            "variable",
            "sum",
            "called",
            "anything",
            "item",
            "member",
            "chosen",
            "protected",
            "protected_call",
        ] {
            waits(at, vm, name, Frames(30), Value::Int(27));
        }
        for name in ["millis", "millis_call"] {
            waits(
                at,
                vm,
                name,
                Time(Duration::from_millis(500)),
                Value::Int(27),
            );
        }
        for name in ["seconds", "seconds_call"] {
            waits(at, vm, name, Time(Duration::from_secs(2)), Value::Int(27));
        }
        waits(at, vm, "result", Frames(30), Value::Bool(true));
    });
}

#[test]
fn an_await_that_has_nothing_to_wait_for_goes_on() {
    on_every_tier(|at, vm| {
        assert_eq!(start(vm, "at_once"), Ok(Value::Int(27)), "{at}");
        assert_eq!(start(vm, "values"), Ok(Value::Bool(true)), "{at}");
        assert_eq!(start(vm, "plain"), Ok(Value::Int(27)), "{at}");
        // A time that is over before it starts is refused, as `wait` does.
        let _ = start(vm, "backwards");
        let reason = vm.fault().map(|f| f.reason.clone());
        assert_eq!(reason, Some(Reason::Invalid), "{at}");
        vm.abandon();
    });
}

#[test]
fn a_long_wait_keeps_its_moment_and_equal_ones_their_order() {
    on_every_tier(|tier, vm| {
        let start = |vm: &mut Vm, name: &str, arg: Value| {
            let id = vm.program().lookup(PATH, name).unwrap();
            match vm.call(id, &[arg]) {
                Err(Trap::Suspended(h)) => h,
                other => panic!("{tier}: {name} gave {other:?}"),
            }
        };
        // More than 32 bits hold, and more than any game lasts.
        let far = start(vm, "until", Value::Int(1 << 40));
        let never = start(vm, "until", Value::Int(i64::MAX));
        let days = start(vm, "long", Value::Seconds(1e6));
        let late = start(vm, "until", Value::Int(3));
        let soon = [(); 3].map(|()| start(vm, "until", Value::Int(2)));
        let left = |vm: &Vm, h| vm.timer_delay(h).unwrap().unwrap();
        assert_eq!(left(vm, far), TimerDelay::Frames(1 << 40), "{tier}");
        assert_eq!(left(vm, never), TimerDelay::Frames(u64::MAX >> 2), "{tier}");
        let day = TimerDelay::Time(Duration::from_secs(1_000_000));
        assert_eq!(left(vm, days), day, "{tier}");
        vm.cancel_suspension(soon[1]).unwrap();
        vm.advance_timers(1, Duration::ZERO).unwrap();
        assert_eq!(vm.ready_timers().count(), 0, "{tier}");
        vm.advance_timers(2, Duration::ZERO).unwrap();
        let ready: Vec<_> = vm.ready_timers().collect();
        assert_eq!(ready, [soon[0], soon[2], late], "{tier}");
        vm.advance_timers((1 << 40) - 3, Duration::from_secs(1_000_000))
            .unwrap();
        for h in vm.ready_timers().collect::<Vec<_>>() {
            assert_eq!(vm.resume(h, Value::Null), Ok(Value::Int(27)), "{tier}");
        }
        assert_eq!(vm.ready_timers().count(), 0, "{tier}");
        assert!(
            matches!(vm.resume(never, Value::Null), Err(Trap::Busy)),
            "{tier}"
        );
    });
}

/// `await 30fr` needs no function, so one of the script that is called `wait` has nothing to do with it.
#[test]
fn a_time_is_waited_for_beside_a_function_called_wait() {
    let source = "func wait(): int => 1;
        class Door {
            public:
            func wait(): int => 2;
            func open(): int { await 30fr; this.wait() }
        }
        func outside(): int { await 30fr; wait() + 2 }
        func inside(): int => Door().open();";
    let output = compile_report(&[Module { path: PATH, source }], Profile::Dev, TypingMode::Checked);
    let program = output.program.unwrap_or_else(|| panic!("{:?}", output.diagnostics));
    let mut vm = Vm::from_shared(Rc::new(program), Default::default()).unwrap();
    waits("own", &mut vm, "outside", TimerDelay::Frames(30), Value::Int(3));
    let Err(Trap::Suspended(wait)) = start(&mut vm, "inside") else {
        panic!("it does not wait: {:?}", vm.fault());
    };
    assert_eq!(vm.timer_delay(wait), Ok(Some(TimerDelay::Frames(30))));
}
