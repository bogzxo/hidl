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
class Foe(at: f32) { public:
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
    if (n > 2) { sum += try await 2fr else 5 == null ? 1 : 0; }
    if (n > 3) { let part = try work(n) / (n - 4) else 9; sum += part; }
    sum
}
// Everything between two waits is in the loops themselves.
func routine(n: int): f32 {
    let foe = Foe(0.5);
    let corners: list<f32> = [1.0, 4.0, 9.0, 16.0];
    var at = vec2(0.0, 0.0);
    var goal: int = 0;
    var before: f32 = 0.0;
    var turn: int = 0;
    while (turn < n) {
        let far = corners[goal] - at.x;
        let was = before;
        for (i in 0..goal + 3) { at += vec2(far * 0.1, i as f32); before += at.y * 0.25; }
        if (at.x > 2.0) { goal = (goal + 1) % 4; if (goal == 2) { turn += 1; continue; } }
        foe.x += far;
        await 1fr;
        // Values from before the wait and of the round before.
        at = vec2(at.y - was, at.x + far);
        if (before > 40.0) { before -= 40.0; await 2fr; before += far; }
        turn += 1;
        if (foe.x > 1000.0) { break; }
    }
    at.x + at.y * before + foe.x
}
func grid(n: int): int {
    var sum: int = 0;
    var last: int = 1;
    for (y in 0..n) {
        let row = y * 10 + last;
        for (x in 0..n) {
            let cell = row + x;
            for (k in 0..4) { sum += cell * k - sum / 7; }
            if ((x + y) % 3 == 1) { await 1fr; last = cell; }
            sum += cell - last;
        }
        last += row;
    }
    sum + last
}
// The interpreter gets to the second loop, which waits for nothing.
func behind(n: int): int {
    await 1fr;
    var sum: int = 0;
    var low: int = 1000;
    for (i in 0..n) { let v = (i * 37 + sum) % 101; if (v < low) { low = v; } sum += v; }
    sum * 1000 + low
}
func mixed(n: int, start: dynamic): dynamic {
    var best: dynamic = null;
    var heat: f32 = 0.0;
    var sum = start;
    let name = "x";
    for (i in 0..n) {
        sum = sum + i;
        if (best == null || i % 2 == 0) { best = Foe(i as f32); }
        for (k in 0..3) { best.move(0.5); sum = sum + k; }
        let left = await best.strike(i);
        if (name == "x") { sum = sum + left; }
        await 1fr;
        best.x += 1.0;
        for (k in 0..4) { for (j in 0..3) { heat += (k as f32) * 0.5 + (j as f32) - heat * 0.125; } if (heat > 20.0) { heat = heat * 0.25 - 1.0; } }
        heat = heat * 1.5 + 2.0 - (i as f32) * 0.125;
        if (heat < 0.0) { heat += 3.0; }
    }
    sum + heat
}
func fails_later(n: int): int {
    let l: list<int> = [1, 2, 3];
    var sum: int = 0;
    for (i in 0..n) {
        await 1fr;
        for (k in 0..5) { sum += l[i] * k; }
    }
    sum
}
// The frames of the caller wait as well, and get back at the next round.
func both(n: int): int {
    var sum: int = 0;
    for (i in 0..n) { sum += grid(i) % 1000; for (k in 0..6) { sum += k * i; } }
    sum
}
func untyped(n: dynamic): dynamic {
    var sum = 0;
    for (i in 0..n) { sum += i * i; if (i == 3) { await 1fr; } }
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
        ("routine", vec![int(12)]),
        ("grid", vec![int(4)]),
        ("behind", vec![int(9)]),
        ("mixed", vec![int(5), int(3)]),
        ("mixed", vec![int(4), f32(0.5)]),
        ("fails_later", vec![int(5)]),
        ("both", vec![int(4)]),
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

/// How a call ended on every machine.
pub(super) struct End {
    /// How often it waited.
    pub(super) turns: usize,
    /// Whether the budget ran out.
    pub(super) over: bool,
    pub(super) outcome: Outcome,
}

/// Run one call to its end on every machine, however often it waits.
pub(super) fn to_the_end(
    t: &Development,
    vms: &mut [Vm; 4],
    name: &str,
    args: &[Arg],
    how: &str,
) -> End {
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
            let [first, ..] = seen;
            return End { turns: turn, over, outcome: first.outcome };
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

/// The profiles that have a budget come first.
fn waiting() -> [Development; 3] {
    let profiles = [Profile::Dev, Profile::Debug, Profile::Release];
    profiles.map(|p| Development::new(lists::checked(WAITS, p)))
}

#[test]
fn what_waits_goes_on_like_the_interpreter() {
    for t in waiting() {
        let mut vms = t.vms(Limits::default());
        let (mut waits, mut joined) = (Vec::new(), Vec::new());
        for (name, args) in calls() {
            let before = vms[1].joined();
            waits.push(to_the_end(&t, &mut vms, name, &args, "").turns);
            joined.push(vms[1].joined() - before);
        }
        assert_eq!(
            waits,
            [
                0, 1, 2, 0, 1, 6, 0, 1, 1, 2, 0, 1, 1, 1, 0, 2, 14, 5, 1, 7, 5, 4, 5
            ]
        );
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
        let names = ["routine", "grid", "behind", "mixed", "fails_later", "both"];
        let ways = names.map(|name| t.jit.joins(t.program.lookup(PATH, name).unwrap()));
        assert_eq!(ways, [2, 1, 1, 1, 1, 1]);
        assert_eq!(joined[16..], [14, 5, 1, 5, 4, 4, 7]);
    }
}

/// Every third call from one of the first three on, so that the parts run beside each other.
mod a_budget_that_ends_around_a_wait_ends_at_the_same_step {
    in_each_profile! { first: Dev Debug; second: Dev Debug; third: Dev Debug; }
    fn first(profile: super::Profile) {
        super::end_a_budget_around_waits(profile, 0);
    }
    fn second(profile: super::Profile) {
        super::end_a_budget_around_waits(profile, 1);
    }
    fn third(profile: super::Profile) {
        super::end_a_budget_around_waits(profile, 2);
    }
}
fn end_a_budget_around_waits(profile: Profile, from: usize) {
    let t = &Development::new(lists::checked(WAITS, profile));
    let calls = calls().into_iter().filter(|(name, _)| *name != "tasks");
    for (name, args) in calls.skip(from).step_by(3) {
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
            if !to_the_end(t, &mut vms, name, &args, &how).over {
                break;
            }
        }
    }
}
