//! A script that waits is put aside with all its frames, those of compiled code
//! as well. What waits, for how long and with which values is the same as in
//! the interpreter, and so is everything after it.
use super::exits::{Development, Seen, deep};
use super::*;
use hidl_runtime::vm::Limits;
use hidl_runtime::{Trap, vm::TimerDelay};
use std::time::Duration;

const WAITS: &str = r#"
var log: int = 0;
class Foe(at: f32) {
    var x: f32 = at;
    var angry: bool = false;
    var turns: int = 0;
    func move(by: f32): f32 { this.x += by; this.turns += 1; this.x }
    func strike(power: int): int {
        this.turns += 1;
        if (power > 2) { await 3fr; this.turns += 10; }
        this.turns * power
    }
    func rest(): dynamic { if (this.angry) { await 1fr; } this.turns }
}
thread func far(n: int): int { var sum: int = 0; for (i in 0..n) { sum += i; } sum }
func note(n: int): int { log += n; log }
func work(n: int): int { var sum: int = 0; for (i in 0..n) { sum += i * n - sum / 3; } sum }

// Waits itself, now and then.
func sometimes(n: int, at: int): int {
    var sum: int = 0;
    for (i in 0..n) {
        sum += work(i);
        if (i == at) { await 2fr; sum += note(i); }
    }
    sum
}
// Waits in what it calls, with values of every kind around the call.
func fight(n: int, power: int): f32 {
    let foe = Foe(1.5);
    let foes: list<Foe> = [foe, Foe(2.5)];
    let push = vec3(1.0, 2.0, 3.0);
    let tag = "boss";
    var sum: f32 = 0.25;
    for (i in 0..n) {
        for (f in foes) { sum += f.move(0.5); }
        let hit = await foes[i % 2].strike(power + i);
        sum += hit as f32 * push.y;
        note(hit);
    }
    if (tag == "boss") { sum += foe.x; }
    sum + foes[1].x
}
// Nothing to wait for behind any of its `await`s.
func ready(n: int): int {
    let foe = Foe(0.0);
    var sum: int = 0;
    for (i in 0..n) { let r = await foe.rest(); sum += r as int; sum += await work(i); foe.move(1.0); }
    sum
}
func deep_down(n: int, at: int): int {
    if (n == 0) { return sometimes(4, at); }
    let below = deep_down(n - 1, at);
    note(1);
    below + n
}
func divide(a: int, b: int): int { if (a > 100) { await 1fr; } let q = a / b; if (q == 3) { await 1fr; } q }
// A handler of the interpreter below frames of both that wait and then fail.
func guarded(a: int, b: int): int { let r: int = try divide(a, b) else -1; note(r); r * 2 }
func guards(n: int): int { var sum: int = 0; for (i in 0..n) { sum += guarded(105 * (i % 2 + 1), i % 3); } sum }
func fails(n: int): int { work(n); if (n > 3) { await 1fr; } let l: list<int> = [1, 2]; l[n] }
func fails_below(n: int): int { let a = work(3); let b = fails(n); a + b }
func tasks(n: int): int {
    var sum: int = 0;
    for (i in 0..n) { sum += work(i); if (i % 2 == 1) { sum += await far(i * 10); } }
    sum
}
func maybe(n: int): int {
    var sum: int = work(n);
    if (n > 2) { sum += try await wait(2fr) else 5 == null ? 1 : 0; }
    if (n > 3) { let part = try work(n) / (n - 4) else 9; sum += part; }
    sum
}
func untyped(n: dynamic): dynamic {
    var sum = 0;
    for (i in 0..n) { sum += i * i; if (i == 3) { await wait(1fr); } }
    let pause: dynamic = n > 5 ? 2fr : 0fr;
    await pause;
    sum
}
"#;

fn calls() -> Vec<(&'static str, Vec<Arg>)> {
    vec![
        ("sometimes", vec![int(5), int(9)]),
        ("sometimes", vec![int(5), int(3)]),
        ("fight", vec![int(3), int(2)]),
        ("ready", vec![int(5)]),
        ("deep_down", vec![int(4), int(2)]),
        ("guards", vec![int(6)]),
        ("fails", vec![int(2)]),
        ("fails", vec![int(4)]),
        ("fails_below", vec![int(4)]),
        ("tasks", vec![int(5)]),
        ("maybe", vec![int(2)]),
        ("maybe", vec![int(3)]),
        ("maybe", vec![int(4)]),
        ("maybe", vec![int(6)]),
        ("untyped", vec![int(3)]),
        ("untyped", vec![int(7)]),
    ]
}

/// How a run ends, what it waits for if it does, and how many frames do with
/// which registers.
type Stage = (Seen, Option<Option<TimerDelay>>, Vec<String>);

fn stage(vm: &Vm, result: Result<Value, Trap>) -> (Stage, Option<Trap>) {
    let mut waits = None;
    let mut frames = Vec::new();
    let mut trap = None;
    let end = match result {
        Err(Trap::Suspended(h)) => {
            waits = Some(vm.timer_delay(h).unwrap());
            let stack = &vm.heap().coroutine(h).unwrap().stack;
            frames.push(format!("{:?}", vm.suspended_depth(h)));
            frames.extend(stack.iter().map(|v| deep(vm, v, 3)));
            trap = Some(Trap::Suspended(h));
            Ok(Value::Null)
        }
        result => match vm.fault() {
            Some(f) => Err(f.clone()),
            None => Ok(result.unwrap()),
        },
    };
    (
        (Seen::after(vm, outcome(vm, end, &[])), waits, frames),
        trap,
    )
}

/// Run one call to its end on every machine, however often it waits. Returns
/// how often that was, and whether the budget ran out.
fn to_the_end(
    t: &Development,
    vms: &mut [Vm; 4],
    name: &str,
    args: &[Arg],
    how: &str,
) -> (usize, bool) {
    let mut results = vms.each_mut().map(|vm| {
        let args = pass(vm, args);
        let id = vm.program().lookup(PATH, name).unwrap();
        vm.call(id, &args)
    });
    for turn in 0.. {
        let how = format!("{name}{args:?} {how} turn {turn}");
        let mut stages = Vec::new();
        let mut waiting = Vec::new();
        for (vm, result) in vms.iter().zip(results) {
            let ((seen, waits, frames), trap) = stage(vm, result);
            stages.push(seen);
            waiting.push((waits, frames, trap));
        }
        let seen: [Seen; 4] = stages.try_into().ok().unwrap();
        let over = t.compare(vms, &seen, &how);
        for other in &waiting[1..] {
            assert_eq!(other.0, waiting[0].0, "{how}");
            let (a, b) = (&other.1, &waiting[0].1);
            assert_eq!(a.len(), b.len(), "{how}");
            for (a, b) in a.iter().zip(b) {
                // Nothing reads the register any more.
                assert!(a == b || a == "Null", "{how} {a} is not {b}");
            }
        }
        if waiting[0].0.is_none() {
            vms.iter_mut().for_each(Vm::abandon);
            return (turn, over);
        }
        // Other scripts run in the meantime.
        for vm in vms.iter_mut() {
            let id = vm.program().lookup(PATH, "work").unwrap();
            let _ = vm.call(id, &[Value::Int(4)]);
            vm.abandon();
        }
        let mut waiting = waiting.into_iter();
        results = vms.each_mut().map(|vm| {
            let (delay, _, trap) = waiting.next().unwrap();
            let Some(Trap::Suspended(h)) = trap else {
                panic!("{how} waits")
            };
            let _ = vm.finish_tick();
            match delay.unwrap() {
                Some(TimerDelay::Frames(n)) => vm.advance_timers(n, Duration::ZERO).unwrap(),
                Some(other) => panic!("{how} waits for {other:?}"),
                None => loop {
                    if let Some(result) = vm.poll_task_waiter(h).unwrap() {
                        return result;
                    }
                    std::thread::yield_now();
                },
            }
            vm.resume(h, Value::Null)
        });
    }
    unreachable!("it ends")
}

fn waiting() -> [Development; 2] {
    [Profile::Dev, Profile::Debug].map(|p| Development::new(lists::checked(WAITS, p)))
}

#[test]
fn what_waits_goes_on_like_the_interpreter() {
    for t in waiting() {
        let mut vms = t.vms(Limits::default());
        let mut waits = Vec::new();
        for (name, args) in calls() {
            waits.push(to_the_end(&t, &mut vms, name, &args, "").0);
        }
        assert_eq!(waits, [0, 1, 2, 0, 1, 6, 0, 1, 1, 2, 0, 1, 1, 1, 0, 2]);
        for name in [
            "sometimes",
            "fight",
            "ready",
            "deep_down",
            "divide",
            "fails",
            "fails_below",
            "tasks",
            "maybe",
            "guards",
        ] {
            let id = t.program.lookup(PATH, name).unwrap();
            assert_eq!(t.jit.unsupported(id), None, "{name}");
        }
    }
}

#[test]
fn a_budget_that_ends_around_a_wait_ends_at_the_same_step() {
    for t in waiting() {
        for (name, args) in calls().into_iter().filter(|(name, _)| *name != "tasks") {
            for steps in 1.. {
                let limits = Limits {
                    steps,
                    ..Limits::default()
                };
                let mut vms = t.vms(limits);
                if vms.iter_mut().any(|vm| vm.initialize().is_err()) {
                    continue;
                }
                let how = format!("with {steps} steps");
                if !to_the_end(&t, &mut vms, name, &args, &how).1 {
                    break;
                }
            }
        }
    }
}
