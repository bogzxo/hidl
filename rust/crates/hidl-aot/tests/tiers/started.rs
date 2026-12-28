//! `async func`: a call begins at once and gives a task, whoever makes it and however. It can be stopped and paused, and all of
//! it is the same on every machine, also after going back into the middle.
use super::apart::{Game, machines, runs};
use super::*;
use hidl_runtime::vm::Limits;

const STARTED: &str = r#"
var now: int = 0;
var log: text = "";
func next() { now += 1; }
func told(): text { log }
func note(what: text) { log += $"{now}{what} "; }

async func walk(name: text, frames: int): text {
    note($"{name}+");
    for (i in 0..frames) { await 1fr; }
    note($"{name}-");
    name
}
async func at_once(name: text): text { note(name); name }
async func nothing(frames: int) { await (frames * 1fr); note("done"); }
class Door(at: int) { public:
    var x: int = at;
    async func open(by: int, times: int = 2): int { for (i in 0..times) { this.x += by; await 1fr; } note("open"); this.x }
}
open class Base { public: open async func come(): text { await 1fr; "base" } }
class Above: Base { public: override async func come(): text { await 2fr; "above" } }
struct Step { frames: int, async func go(): int { await (this.frames * 1fr); note("went"); this.frames } }

// It begins at the call, up to its first `await`, and gives its value as often as somebody asks.
func begins() { let a = walk("a", 2); note("behind"); let got = await a; note(got); note(await a); }
func nobody_waits() { walk("a", 1); note("on"); await 3fr; note("end"); }
func through_at_once() { let a = at_once("a"); note($"{a.running}"); note(await a); }
func nothing_there() { await nothing(4); note("then"); await nothing(1); }
func without_a_value() { let a = nothing(2); await a; note($"{a.running}"); }
func as_a_value() {
    let walks = walk;
    let doubled = async (n: int) => { await (n * 1fr); note("lambda"); n * 2 };
    let a = walks("a", 1);
    let b = doubled(2);
    note($"{await a} {await b}");
}
func of_an_object() {
    let door = Door(1);
    let a: Task<int> = door.open(2);
    let b = door.open(by: 10, times: 1);
    note($"{door.x}");
    let first: int = await a;
    note($"{first} {await b}");
}
func of_a_base() { let one: Base = Above(); note(await one.come()); note(await Base().come()); }
func of_a_struct() { let step = Step { frames: 2 }; let a = step.go(); note("on"); note($"{await a}"); }
func captures() {
    var sum: int = 0;
    let add = async (n: int) => { sum += n; await 1fr; sum += n; };
    add(1);
    add(2);
    note($"{sum}");
    await 2fr;
    note($"{sum}");
}
async func down(n: int): int { if (n == 0) { return 0; } let below = await down(n - 1); below + 1 }
func calls_itself() { note($"{await down(20)}"); }
func in_a_race() { note(await race(walk("a", 2), walk("b", 1))); await 4fr; note("end"); }
func all_of_them() { let (a, b) = await all(walk("a", 2), at_once("b")); note($"{a}{b}"); }
func limited() { note(try await walk("a", 5) within 2fr else "late"); await 5fr; note("end"); }

func stops() {
    let a = walk("a", 5);
    await 1fr;
    a.stop();
    note($"{a.running}");
    note(try await a else "stopped");
    await 6fr;
    note("end");
}
async func around() { walk("x", 3); await 5fr; note("around"); }
func stops_what_it_began() { let a = around(); await 1fr; a.stop(); await 9fr; note("end"); }
var mine: Task<int>? = null;
async func ends_itself(): int { await 1fr; mine?.stop(); note("still here"); await 1fr; note("never"); 1 }
func stops_itself() { mine = ends_itself(); await 4fr; note($"{mine?.running}"); }

func pauses() {
    let a = walk("a", 4);
    await 2fr;
    a.paused = true;
    note($"{a.paused} {a.running}");
    await 5fr;
    a.paused = false;
    note($"{a.paused}");
    note(await a);
}
func pauses_a_time() { let a = seconds(); await 300ms; a.paused = true; await 1s; a.paused = false; await a; }
async func seconds() { await 500ms; note("over"); }
// What it began stands still with it.
async func leads() { let a = walk("x", 3); note(await a); }
func pauses_what_it_began() { let a = leads(); await 1fr; a.paused = true; await 5fr; a.paused = false; await a; note("end"); }
// What it only waits for goes on, and it hears of that when it goes on itself.
async func hears(of: Task<text>) { note($"heard {await of}"); }
func pauses_who_waits() {
    let a = walk("a", 2);
    let b = hears(a);
    b.paused = true;
    await 4fr;
    b.paused = false;
    await b;
    note("end");
}
// A limit in it stands still, and one around it runs on.
async func limits_itself() { note(try await walk("a", 3) within 4fr else "late"); }
func pauses_a_limit() { let a = limits_itself(); await 1fr; a.paused = true; await 6fr; a.paused = false; await a; note("end"); }
func limit_goes_on() { let a = walk("a", 1); a.paused = true; note(try await a within 3fr else "late"); }
// Two that hold the same one, and one that is through.
func paused_twice() {
    let a = leads();
    a.paused = true;
    a.paused = true;
    await 2fr;
    a.paused = false;
    await a;
    a.paused = true;
    note($"{a.paused} {a.running}");
}
func paused_race() { let a = race(walk("a", 2), walk("b", 3)); a.paused = true; await 3fr; a.paused = false; note(await a); }
func stops_a_paused_one() { let a = walk("a", 1); a.paused = true; await 2fr; a.stop(); note(try await a else "stopped"); }

async func fails(frames: int): int { await (frames * 1fr); throw $"no {frames}"; }
async func fails_at_once(): int { throw "at once"; }
func catches() {
    let a = fails(1);
    note(try $"{await a}" catch (error) error.message);
    let b = fails_at_once();
    note("on");
    note(try $"{await b}" catch (error) $"{error.message} {error.line}");
}
async func again() { again(); }
func without_an_end() { await again(); }

func adds(n: int): int {
    var sum: int = 0;
    let door = Door(0);
    for (i in 0..n) {
        let one = counted(i % 3, i);
        if (i % 5 == 0) { one.stop(); }
        if (i % 4 == 0) { one.paused = true; one.paused = false; }
        sum += try await one else 1000;
        door.open(1, i % 2);
    }
    sum + door.x
}
async func counted(frames: int, n: int): int {
    var sum: int = 0;
    for (i in 0..frames) { for (k in 0..5) { sum += k * n; } await 1fr; }
    sum + n
}
func many(n: int) { note($"{adds(n)}"); }

// Who waits right away calls what the function does in its own place.
func waits_there() { note(await at_once("a")); note(await walk("b", 2)); note("end"); }
func catches_there() {
    note(try $"{await fails(1)}" catch (error) error.message);
    note(try $"{await fails_at_once()}" catch (error) $"{error.message} {error.line}");
}
async func through(name: text, frames: int): text { let got = await walk(name, frames); $"{got}!" }
async func further(name: text): text { note("in"); await through(name, 5) }
func stops_there() { let a = further("x"); await 1fr; a.stop(); await 9fr; note("end"); }
func pauses_there() { let a = further("x"); await 1fr; a.paused = true; await 5fr; a.paused = false; note(await a); }
func captures_there() {
    var sum: int = 0;
    let add = async (n: int) => { sum += n; await 1fr; sum += n; };
    await add(1);
    await add(2);
    note($"{sum}");
}
func of_an_object_there() { let door = Door(1); note($"{await door.open(2)}"); note($"{await door.open(by: 10, times: 1)}"); }
// If what it gives is a task, that is waited for as well, as with a task of its own.
async func same(of: dynamic) { of }
async func same_later(of: dynamic) { await 1fr; of }
func gives_a_task() {
    let first = same(walk("a", 1));
    note(await first);
    note(await same(walk("b", 1)));
    note(await same_later(walk("c", 3)));
}
func gives_tasks(n: int) {
    var sum: int = 0;
    for (i in 0..n) { let one: int = await same(counted(1, i)); note("got"); sum += one; }
    note($"{sum}");
}
func in_a_race_there() { note(await race(further("a"), walk("b", 1))); await 9fr; note("end"); }
func sums_there(n: int): int {
    var sum: int = 0;
    for (i in 0..n) { sum += await counted(0, i); }
    sum
}
func many_there(n: int) { note($"{sums_there(n)}"); }
func some_wait_there(n: int) {
    var sum: int = 0;
    for (i in 0..n) { sum += await counted(if (i % 7 == 0) { 1 } else { 0 }, i); }
    note($"{sum}");
}
async func leaves_one(): int { walk("x", 1); 1 }
"#;

fn all_say(cases: &[(&str, &str)]) {
    let all = machines(STARTED);
    let wrong: Vec<_> = cases.iter().map(|&(name, said)| (name, runs(&all, name, &[]), said)).filter(|(_, told, said)| told != said).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_call_begins_at_once_and_gives_a_task() {
    all_say(&[
        ("begins", "0a+ 0behind 2a- 2a 2a"),
        ("nobody_waits", "0a+ 0on 1a- 3end"),
        ("through_at_once", "0a 0false 0a"),
        ("without_a_value", "2done 2false"),
        ("as_a_value", "0a+ 1a- 2lambda 2a 4"),
        ("of_an_object", "013 1open 2open 215 15"),
        ("of_a_base", "2above 3base"),
        ("of_a_struct", "0on 2went 22"),
        ("captures", "03 26"),
        ("calls_itself", "020"),
        ("in_a_race", "0a+ 0b+ 1b- 1b 5end"),
        ("all_of_them", "0a+ 0b 2a- 2ab"),
        ("limited", "0a+ 2late 7end"),
    ]);
}

#[test]
fn who_waits_right_away_gets_the_same_without_a_task() {
    let line = 1 + STARTED.lines().position(|line| line.contains("throw \"at once\"")).unwrap();
    all_say(&[
        ("waits_there", "0a 0a 0b+ 2b- 2b 2end"),
        ("catches_there", &format!("1no 1 1at once {line}")),
        ("stops_there", "0in 0x+ 10end"),
        ("pauses_there", "0in 0x+ 10x- 10x!"),
        ("captures_there", "26"),
        ("of_an_object_there", "2open 25 3open 315"),
        ("in_a_race_there", "0in 0a+ 0b+ 1b- 1b 10end"),
        ("gives_a_task", "0a+ 1a- 1a 1b+ 2b- 2b 2c+ 5c- 5c"),
    ]);
    assert_eq!(runs(&machines(STARTED), "gives_tasks", &[Value::Int(3)]), "1got 2got 3got 333");
    // More than there may be tasks in one tick.
    let n = 70_000;
    assert_eq!(runs(&machines(STARTED), "many_there", &[Value::Int(n)]), format!("0{}", n * (n - 1) / 2));
    let sum: i64 = (0..100).map(|i| if i % 7 == 0 { 11 * i } else { i }).sum();
    assert_eq!(runs(&machines(STARTED), "some_wait_there", &[Value::Int(100)]), format!("15{sum}"));
}

/// Only a function that starts nothing itself runs in the place of who waits for it, and it is the same ones in each profile.
#[test]
fn what_starts_nothing_itself_needs_no_task() {
    for profile in [Profile::Dev, Profile::Debug, Profile::Release] {
        let program = lists::checked(STARTED, profile);
        let is_in_place = |name: &str| program.mir().in_place.contains(&program.lookup(PATH, name).unwrap());
        for name in ["walk", "at_once", "nothing", "fails", "fails_at_once", "counted", "through", "further"] {
            assert!(is_in_place(name), "{name} {profile:?}");
        }
        for name in ["around", "again", "down", "leaves_one", "limits_itself", "waits_there"] {
            assert!(!is_in_place(name), "{name} {profile:?}");
        }
    }
}

#[test]
fn a_task_stops_at_its_await_and_takes_along_what_it_began() {
    all_say(&[
        ("stops", "0a+ 1false 1stopped 7end"),
        ("stops_what_it_began", "0x+ 10end"),
        ("stops_itself", "1still here 4false"),
        ("stops_a_paused_one", "0a+ 2stopped"),
    ]);
}

#[test]
fn a_paused_task_has_as_much_left_as_it_had() {
    all_say(&[
        ("pauses", "0a+ 2true true 7false 9a- 9a"),
        ("pauses_a_time", "15over"),
        ("pauses_what_it_began", "0x+ 8x- 8x 8end"),
        ("pauses_who_waits", "0a+ 2a- 4heard a 4end"),
        ("pauses_a_limit", "0a+ 9a- 9a 9end"),
        ("limit_goes_on", "0a+ 3late"),
        ("paused_twice", "0x+ 5x- 5x 5false false"),
        ("paused_race", "0a+ 0b+ 5a- 5a"),
    ]);
}

#[test]
fn a_mistake_is_told_to_who_waits_and_never_lost() {
    let line = 1 + STARTED.lines().position(|line| line.contains("throw \"at once\"")).unwrap();
    all_say(&[("catches", &format!("1no 1 1on 1at once {line}"))]);
    for one in &machines(STARTED) {
        for vm in one.vms(Limits::default()) {
            let mut game = Game::new(vm);
            // The innermost one fails, and who began it doesn't wait for it.
            game.start("without_an_end", &[], 1);
            assert_eq!(game.to_the_end(), "", "{:?}", one.profile);
            let told = game.vm.unheard_failures(true);
            assert!(matches!(&told[..], [one] if one.contains("`again` is started again and again without an end.")), "{told:?}");
            game.start("fails", &[Value::Int(2)], 1);
            let mut told = vec![];
            for _ in 0..70 {
                game.tick();
                told.extend(game.vm.unheard_failures(false));
            }
            let line = 1 + STARTED.lines().position(|line| line.contains("throw $\"no {frames}\"")).unwrap();
            assert_eq!(told, [format!("Task 'fails' failed at {PATH}:{line}: no 2")], "{:?}", one.profile);
        }
    }
}

/// A state from the middle goes on as the first time, with what was started and what stands still in it.
#[test]
fn going_back_into_the_middle_of_started_calls_ends_the_same_way() {
    let names = [
        "pauses", "pauses_a_time", "pauses_what_it_began", "pauses_who_waits", "pauses_a_limit", "paused_race", "stops", "captures",
        "pauses_there", "captures_there", "in_a_race_there",
    ];
    for one in &machines(STARTED) {
        for vm in one.vms(Limits::default()) {
            let mut game = Game::new(vm);
            for (owner, name) in (1..).zip(names) {
                game.start(name, &[], owner);
            }
            game.start("many", &[Value::Int(9)], 90);
            let mut states = vec![];
            for _ in 0..12 {
                states.push((game.state(), game.waits.clone()));
                game.tick();
            }
            let end = game.to_the_end();
            let bytes = game.state().to_state_bytes();
            for (at, (state, waits)) in states.iter().enumerate().rev() {
                game.vm.restore(state).unwrap();
                assert_eq!(game.vm.checkpoint().unwrap().to_state_bytes(), state.to_state_bytes(), "{at}");
                game.waits.clone_from(waits);
                assert_eq!(game.to_the_end(), end, "{:?} from {at}", one.profile);
                assert!(game.state().to_state_bytes() == bytes, "{:?} from {at}", one.profile);
            }
        }
    }
}

#[test]
fn many_started_calls_give_the_same_sum() {
    // One that waits for nothing is through at its call, and to stop it changes nothing.
    let is_stopped = |i: i64| i % 5 == 0 && i % 3 != 0;
    let each = (0..60i64).map(|i| if is_stopped(i) { 1000 } else { i % 3 * 10 * i + i } + i % 2);
    let told = runs(&machines(STARTED), "many", &[Value::Int(60)]);
    let sum = format!("48{}", each.sum::<i64>());
    assert!(told.split(' ').any(|one| one == sum), "{sum} {told}");
}

/// What runs goes on with its old code and keeps its task. Whoever calls the function afterwards gets the new one.
#[test]
fn a_task_ends_with_the_code_it_began_with() {
    let before = STARTED.replace("note(\"done\");", "note(\"old\");");
    let after = STARTED.replace("note(\"done\");", "note(\"new\");");
    let resolved = hidl_compiler::resolve(&[Module { path: PATH, source: &after }]);
    for one in &machines(&before)[..2] {
        for vm in one.that_change() {
            let mut game = Game::new(vm);
            game.start("nothing", &[Value::Int(3)], 1);
            game.start("pauses", &[], 2);
            game.start("without_a_value", &[], 3);
            game.start("nothing_there", &[], 5);
            game.tick();
            game.vm.finish_tick().unwrap();
            let prepared = game.vm.prepare_reload(PATH, &resolved).unwrap();
            game.vm.apply_reload(prepared).unwrap();
            game.start("nothing", &[Value::Int(3)], 4);
            assert_eq!(game.to_the_end(), "0a+ 2true true 2old 2false 3old 4old 4then 4new 5old 7false 9a- 9a", "{:?}", one.profile);
        }
    }
}
