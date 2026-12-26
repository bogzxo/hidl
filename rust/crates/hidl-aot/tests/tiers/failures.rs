//! `throw`, `try … else` and `try … catch (error)`. What a script gets of a failure, what it had done until then and where
//! it goes on is what the interpreter alone does, whoever runs the function that fails.
use super::exits::Development;
use super::waits::to_the_end;
use super::*;
use hidl_runtime::vm::Limits;

/// Each test counts the lines from here.
pub(super) const SCRIPT: &str = r#"var log: int = 0;
class Shot { public:
    var x: int = 0;
    func hit(by: int): int { if (by > 2) { throw $"too hard {by}"; } this.x += by; this.x }
    func careful(by: int): int => try this.hit(by) catch (error) -error.line;
}
func note(n: int): int { log += n; log }
func work(n: int): int { var sum: int = 0; for (i in 0..n) { sum += i * n - sum / 3; } sum }
func fail(n: int): int {
    if (n % 3 == 0) { throw $"no {n}"; }
    n
}
func value(n: int): text => try $"{fail(n)}" catch (error) $"{error.code} {error.line} {error.file} {error.message}";
func other(n: int): int => try fail(n) else -1;
func block(n: int): int {
    var got: int = 0;
    try { note(1); got = fail(n) * 10; note(1); } catch (error) { got -= error.line; }
    got + log
}
// What the first side changes before it fails is changed.
func changed(n: int): int {
    var sum: int = 0;
    var last: int = -1;
    for (i in 0..n) {
        try { sum += i; last = i; sum += fail(i); sum += 100; } catch (error) { sum += 1000 + last; }
    }
    sum
}
func lanes(n: int): f32 {
    var at = vec2(1.0, 1.0);
    try { at.x = 5.0; fail(n); at.x = 9.0; } catch (error) { at.y = 2.0; }
    at.x * 10.0 + at.y
}
func kept(n: int): int {
    var sum: int = 0;
    let add = (by: int) => { sum += by; if (by > n) { throw "too much"; } sum };
    try { for (i in 0..9) { add(i); } } catch (error) { sum *= 100; }
    sum
}
// Each way out of a loop leaves the `try` it stands in.
func rounds(n: int): int {
    var sum: int = 0;
    for (i in 0..n) {
        try {
            if (i == 4) { continue; }
            if (i == 8) { break; }
            sum += fail(i);
        } catch (error) {
            sum += 50;
            if (i == 6) { continue; }
        }
        sum += 1;
    }
    sum
}
func after(n: int): int { let sum = rounds(n); fail(sum * 3) }
func ways_out(n: int): int {
    for (i in 0..n) {
        try {
            if (i == 2) { return i; }
            fail(i + 1);
        } catch (error) { return -error.line; }
    }
    99
}
func after_return(n: int): int { let got = ways_out(n); fail(got + 1) }
func both_leave(n: int): int { try { return fail(n); } catch (error) { return -1; } }
func nested(n: int): text {
    var said: text = "";
    try {
        try { fail(n); said += "well "; } catch (inner) { said += "inner "; throw inner; }
        let one = [1, 2][n];
        said += $"{one}";
    } catch (outer) { said += $"{outer.code} {outer.line} {outer.message}"; }
    said
}
func renamed(n: int): text {
    try { try { fail(n); } catch (error) { throw $"while loading: {error.message}"; } } catch (error) { return $"{error.line} {error.message}"; }
    "well"
}
func passed_on(n: int): int {
    try { return fail(n); } catch (error) { note(5); throw error; }
}
func by_index(n: int): text => try $"{[1, 2, 3][n]}" catch (error) $"{error.code} {error.line}";
func of_a_method(n: int): int {
    let shot = Shot();
    var sum: int = 0;
    for (i in 0..n) { sum = sum * 10 + shot.careful(i); }
    sum
}
func by_lambda(n: int): int {
    let risky = (x: int) => { if (x > 2) { throw "big"; } x };
    var sum: int = 0;
    for (i in 0..n) { sum += try risky(i) catch (error) error.message.length; }
    sum
}
func arm(n: int): int => match n { 0 => throws_always(), 1 => try fail(3) else 7, _ => fail(n) };
func throws_always(): int { throw "always"; }
func hot(n: int): int {
    var sum: int = 0;
    try { for (i in 1..n) { sum += work(i % 7) + i; if (i == n - 1) { fail(3); } } } catch (error) { sum += error.line; }
    for (i in 0..n) { sum = (sum * 31 + i) % 100003; }
    sum
}
// Waits on both sides.
func waits(n: int): int {
    var sum: int = 0;
    try { sum += 1; await 2fr; sum += fail(n); await 1fr; sum += 10; } catch (error) { await 1fr; sum += 100 * error.line; }
    sum
}
func waits_below(n: int): text => try $"{waits_and_fails(n)}" catch (error) $"{error.line} {error.message}";
func waits_and_fails(n: int): int { work(n); await 1fr; fail(n) }
func turns(n: int): int {
    var sum: int = 0;
    for (i in 0..n) {
        try { await 1fr; if (i == 2) { continue; } sum += fail(i); for (k in 0..5) { sum += k * i; } } catch (error) { sum += 1000; }
        for (k in 0..5) { sum += k; }
    }
    sum
}
thread func far(n: int): int { if (n == 3) { throw "far away"; } if (n == 4) { return [1][n]; } n }
func of_a_task(n: int): text => try $"{await far(n)}" catch (error) $"{error.code} {error.line} {error.message}";
func task_not_caught(n: int): int { let got = await far(n); got }
func steps(): int { try { while (true) { } } else { return 1; } }
// What a `try` changes is a variable like others around it, whichever way leaves the `try`.
func around(n: int): int {
    var sum: int = 0;
    var last: int = -1;
    for (i in 0..n) {
        sum += 1;
        try {
            sum += i;
            try { last = i; sum += fail(i); if (i == 5) { break; } } catch (error) { sum += last; if (i == 3) { continue; } throw "again"; }
            if (i == 4) { continue; }
            sum += 100;
        } catch (error) { sum = sum * 2 + last; }
        last += sum % 7;
    }
    var k: int = 0;
    while (k < n) {
        k += 1;
        try { last += k; fail(k); last += 1; } catch (error) { last *= 3; }
    }
    for (i in 0..n) { sum = (sum * 31 + i + last) % 100003; }
    sum
}
"#;

/// The line of `SCRIPT` with this in it.
fn line(text: &str) -> usize {
    1 + SCRIPT.lines().position(|line| line.contains(text)).unwrap()
}

enum Ends {
    With(i64),
    WithF32(f32),
    Says(String),
    /// Nothing catches it. The start of the reason, and the line.
    Fails(&'static str, usize),
}
use Ends::*;

fn says(text: impl Into<String>) -> Ends {
    Says(text.into())
}

/// What is called, how often that waits, and how it ends.
fn cases() -> Vec<(&'static str, i64, usize, Ends)> {
    let thrown = line("throw $\"no {n}\"");
    let at = thrown as i64;
    vec![
        ("value", 1, 0, says("1")),
        ("value", 3, 0, says(format!("V010 {thrown} {PATH} no 3"))),
        ("other", 2, 0, With(2)),
        ("other", 6, 0, With(-1)),
        ("block", 2, 0, With(20 + 2)),
        ("block", 3, 0, With(-at + 1)),
        ("changed", 1, 0, With(1000)),
        // 0 fails, 1 and 2 go well, 3 fails, 4 goes well.
        ("changed", 5, 0, With(1000 + 102 + 104 + 3 + 1003 + 108)),
        ("lanes", 2, 0, WithF32(91.0)),
        ("lanes", 3, 0, WithF32(52.0)),
        ("kept", 9, 0, With(36)),
        ("kept", 2, 0, With(600)),
        // 0 and 3 are caught, 6 is caught and goes on at once, 4 goes on, 8 ends it.
        ("rounds", 20, 0, With(51 + 2 + 3 + 51 + 6 + 50 + 8)),
        ("after", 20, 0, Fails("Thrown", thrown)),
        ("ways_out", 9, 0, With(2)),
        ("ways_out", 1, 0, With(99)),
        ("after_return", 9, 0, Fails("Thrown", thrown)),
        ("both_leave", 4, 0, With(4)),
        ("both_leave", 3, 0, With(-1)),
        ("nested", 1, 0, says("well 2")),
        ("nested", 3, 0, says(format!("inner V010 {thrown} no 3"))),
        ("renamed", 3, 0, says(format!("{} while loading: no 3", line("while loading")))),
        ("passed_on", 5, 0, With(5)),
        ("passed_on", 6, 0, Fails("Thrown", thrown)),
        ("by_index", 1, 0, says("2")),
        ("by_index", 3, 0, says(format!("V003 {}", line("by_index")))),
        ("of_a_method", 4, 0, With(130 - line("too hard") as i64)),
        ("by_lambda", 5, 0, With(1 + 2 + 3 + 3)),
        ("arm", 0, 0, Fails("Thrown", line("throw \"always\""))),
        ("arm", 1, 0, With(7)),
        ("arm", 2, 0, With(2)),
        ("waits", 1, 2, With(12)),
        ("waits", 3, 2, With(1 + 100 * at)),
        ("waits_below", 4, 1, says("4")),
        ("waits_below", 9, 1, says(format!("{thrown} no 9"))),
        ("turns", 5, 5, With(4 * 10 + 2 * 1000 + (1 + 10) + (4 + 40))),
        ("of_a_task", 1, 1, says("1")),
        ("of_a_task", 3, 1, says(format!("V010 {} far away", line("far away")))),
        // Once it goes through, once it goes on early, and once it ends the loop.
        ("around", 2, 0, With(1095)),
        ("around", 5, 0, With(76827)),
        ("around", 9, 0, With(51)),
        ("task_not_caught", 3, 1, Fails("FailedAwait", line("let got = await far(n)"))),
    ]
}

fn development() -> [Development; 3] {
    let profiles = [Profile::Dev, Profile::Debug, Profile::Release];
    profiles.map(|p| Development::new(lists::checked(SCRIPT, p)))
}

#[test]
fn what_fails_is_caught_alike() {
    for t in development() {
        for (name, n, waits, ends) in cases() {
            let mut vms = t.vms(Limits::default());
            let end = to_the_end(&t, &mut vms, name, &[int(n)], "");
            assert_eq!(end.turns, waits, "{name}({n}) waits");
            let wanted = |value: Value| Ok(show(&vms[0], &value));
            match ends {
                With(number) => assert_eq!(end.outcome.0, wanted(Value::Int(number)), "{name}({n})"),
                WithF32(number) => assert_eq!(end.outcome.0, wanted(Value::F32(number)), "{name}({n})"),
                Says(text) => assert_eq!(end.outcome.0, wanted(Value::Text(text.as_str().into())), "{name}({n})"),
                Fails(why, line) => {
                    let (reason, at, ..) = end.outcome.0.expect_err(name);
                    assert!(reason.starts_with(why) && at == line, "{name}({n}) fails with {reason} in line {at}");
                }
            }
        }
        let mut vms = t.vms(Limits::default());
        to_the_end(&t, &mut vms, "hot", &[int(400)], "");
        // The index of a list in a task. Its place is the one in the task.
        let end = to_the_end(&t, &mut vms, "of_a_task", &[int(4)], "");
        let said = end.outcome.0.unwrap();
        assert!(said.contains(&format!("V003 {}", line("far away"))), "{said}");
    }
}

/// Only the interpreter knows a `try`. Everything else is compiled, also what throws and what comes behind a `try`. A
/// function that does nothing but throw would only hand its frame over.
#[test]
fn a_try_stays_with_the_interpreter() {
    let t = Development::new(lists::checked(SCRIPT, Profile::Release));
    let mut left = vec![];
    for (id, f) in t.program.mir().functions.iter() {
        let tries = f.insts.values().any(|inst| inst.op == hidl_compiler::mir::Op::TryEnter);
        if !tries && f.name != "<init>" && f.name != "throws_always" {
            left.extend(t.jit.unsupported(id).map(|why| format!("{}: {why}", f.name)));
        }
    }
    // The one in `kept` adds to a variable of the function around it. The two others wait each time they are called, so they
    // would only hand their frame over as well.
    let waits = ["waits_and_fails: `Measure` needs the interpreter", "task_not_caught: `SpawnThread` needs the interpreter"];
    assert_eq!(left, ["<lambda>: captures a variable that changes", waits[0], waits[1]]);
    // The loop in the `try` has no way in, and the one behind it has.
    let ways = ["hot", "waits", "around"].map(|name| t.jit.joins(t.program.lookup(PATH, name).unwrap()));
    assert_eq!(ways, [1, 0, 1]);
}

/// A budget that is used up is no failure that a script can catch.
#[test]
fn nobody_catches_the_end_of_a_budget() {
    for t in &development()[..2] {
        let limits = Limits { steps: 500, ..Limits::default() };
        let mut vms = t.vms(limits);
        let end = to_the_end(t, &mut vms, "steps", &[], "");
        let (reason, ..) = end.outcome.0.unwrap_err();
        assert!(end.over && reason.starts_with("Steps"), "{reason}");
    }
}

// Wherever the budget ends, both have done the same until then.
in_each_profile! { a_budget_that_ends_around_a_try_ends_at_the_same_step: Dev Debug; }
fn a_budget_that_ends_around_a_try_ends_at_the_same_step(profile: Profile) {
    let t = &Development::new(lists::checked(SCRIPT, profile));
    for (name, n) in [("value", 3), ("changed", 4), ("rounds", 9), ("nested", 3), ("kept", 2), ("waits", 3), ("turns", 4), ("around", 6)] {
        for steps in 1.. {
            let limits = Limits { steps, ..Limits::default() };
            let mut vms = t.vms(limits);
            if vms.iter_mut().any(|vm| vm.initialize().is_err()) {
                continue;
            }
            if !to_the_end(t, &mut vms, name, &[int(n)], &format!("with {steps} steps")).over {
                break;
            }
        }
    }
}
