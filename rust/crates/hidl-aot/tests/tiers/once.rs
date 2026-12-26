//! `once`, `when` and `once func`: what they remember belongs to an object or to the program, goes back in time with it, stays in
//! a reload, and is the same on every machine.
use super::apart::{Game, machines, runs};
use super::*;
use hidl_runtime::vm::Limits;

const ONCE: &str = r#"
var log: text = "";
func next() { }
func told(): text { log }
func note(what: text) { log += $"{what} "; }

class Door(called: text) { public:
    var at: int = 0;
    var name: text = called;
    func step(to: int) {
        this.at = to;
        once this.at > 2 { note($"{this.name}first"); }
        when this.at > 2 { note($"{this.name}each"); }
    }
    once func open(by: int): int { note($"{this.name}open"); this.at += by; this.at }
    once func ring() { note($"{this.name}ring"); }
    func again() { this.open.reset(); this.ring.reset(); }
}
open class Base { public: open once func come(n: int): int { note("base"); n } }
class Above: Base { public: override once func come(n: int): int { note("above"); base.come(n) + 10 } }

func statements() {
    let a = Door("a");
    let b = Door("b");
    for to in [1, 3, 4, 2, 5] { a.step(to); }
    b.step(3);
    a.step(1);
    a.step(9);
}
func functions() {
    let a = Door("a");
    note($"{a.open(2)} {a.open(5)} {a.at}");
    a.ring();
    a.ring();
    Door("b").ring();
    a.again();
    a.ring();
    note($"{a.open(5)}");
}
// Nothing says what is in these lists, and what is found in one may be something else with a function of that name.
class Clock { public: func reset() { note("clock"); } }
class House { public: var open: Clock = Clock(); }
func maybe(n: int): Door? { if n == 0 { return null; } Door("c") }
func of_an_item() {
    let doors = [Door("a"), Door("b")];
    doors[0].open(1);
    doors[0].open.reset();
    note($"{doors[0].open(1)}");
    maybe(0)?.open.reset();
    maybe(1)?.open.reset();
    let there = [maybe(1), maybe(0)];
    for one in there { one?.ring(); one?.ring.reset(); one?.ring(); }
    let houses = [House()];
    houses[0].open.reset();
}
func of_a_base() {
    let one: Base = Above();
    note($"{one.come(1)} {one.come(2)}");
    one.come.reset();
    note($"{one.come(3)} {Base().come(4)}");
}

// Without an object it is once for the whole program.
func passes(n: int) { once n > 1 { note("over"); } when n > 1 { note("each"); } }
func of_the_program() { for n in [1, 2, 3, 0, 2] { passes(n); } }
once func load(n: int): text { note("loads"); $"data{n}" }
once func hello() { note("hello"); }
func gives_the_first() {
    note(load(1));
    note(load(2));
    hello();
    hello();
    load.reset();
    hello.reset();
    note(load(3));
    hello();
}
func as_a_value() {
    let door = Door("a");
    let opens = door.open;
    let says = hello;
    says();
    note($"{opens(1)} {opens(9)}");
    says();
}

// It counts as done before it begins, whatever comes of it.
func leaves(n: int) {
    for i in 0..n {
        once i == 1 { note("skip"); continue; }
        when i >= 3 { note("stop"); break; }
        note($"{i}");
    }
}
func with_an_error(n: int) { once n > 0 { note("tries"); throw "broken"; } note($"on{n}"); }
func errors() {
    for n in 1..3 { try with_an_error(n) catch (error) note(error.message); }
}
once func fails(n: int): int { note("tries"); if n < 5 { throw $"bad {n}"; } n }
func failures() {
    for n in 1..3 { note(try $"{fails(n)}" catch (error) $"{error.message} {error.line}"); }
    fails.reset();
    note($"{fails(5)}");
}
once func asks_itself(n: int): int { if n > 0 { return asks_itself(n - 1); } n }
func inside_itself() { note(try $"{asks_itself(2)}" catch (error) error.message); }
once func down(n: int) { note($"{n}"); if n > 0 { down(n - 1); } }
func plainly_inside_itself() { down(3); }

// Conditions with several parts, one in another one, and two that are the same.
func nested(a: int, b: int) {
    once a > 0 && b > 0 { note("both"); when a > b { note("never twice"); } }
    when a > 0 { once b > 0 { note("inner"); } }
    when a > 0 { note("one"); }
    when a > 0 { note("two"); }
}
func several() { nested(1, 0); nested(0, 0); nested(1, 1); nested(0, 1); nested(2, 1); }
func captured() {
    var sum: int = 0;
    let add = (n: int) => { once n > 1 { sum += 100; } when n > 2 { sum += 10; } sum += n; };
    for n in [1, 2, 3, 4, 1, 3] { add(n); }
    note($"{sum}");
}

func adds(n: int): int {
    let doors = [Door("a"), Door("b"), Door("c")];
    var sum: int = 0;
    for i in 0..n {
        let door = doors[i % 3];
        once i > 5 { sum += 1000; }
        when i % 7 > 4 { sum += 1; }
        door.at = i;
        sum += door.weighs(i % 4);
        if i % 50 == 0 { door.weighs.reset(); }
    }
    sum
}
extend Door { }
func many(n: int) { note($"{adds(n)}"); }
"#;

/// With a function in the class that nothing but the sum uses.
fn source() -> String {
    ONCE.replace("extend Door { }\n", "").replace("    func again()", "    once func weighs(n: int): int { this.at * 2 + n }\n    func again()")
}

fn all_say(cases: &[(&str, &str)]) {
    let all = machines(&source());
    let wrong: Vec<_> = cases.iter().map(|&(name, said)| (name, runs(&all, name, &[]), said)).filter(|(_, told, said)| told != said).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn each_object_remembers_what_it_did() {
    all_say(&[
        ("statements", "afirst aeach aeach bfirst beach aeach"),
        ("functions", "aopen 2 2 2 aring bring aring aopen 7"),
        ("of_an_item", "aopen aopen 2 cring cring clock"),
        ("of_a_base", "above base 11 11 above base base 13 4"),
        ("captured", "134"),
    ]);
}

#[test]
fn without_an_object_the_program_remembers_it() {
    all_say(&[
        ("of_the_program", "over each each"),
        ("gives_the_first", "loads data1 data1 hello loads data3 hello"),
        ("as_a_value", "hello aopen 1 1"),
        ("several", "one two both inner one two one two"),
    ]);
}

#[test]
fn it_counts_as_done_before_it_begins() {
    let line = 1 + source().lines().position(|line| line.contains("throw $\"bad {n}\"")).unwrap();
    let failures = format!("tries bad 1 {line} bad 1 (in the first call of 'fails', which runs only once) {line} tries 5");
    all_say(&[
        ("errors", "tries broken on2"),
        ("failures", &failures),
        ("inside_itself", "'asks_itself' runs only once and still works out what it gives, so it can't ask itself for that"),
        ("plainly_inside_itself", "3"),
    ]);
    let all = machines(&source());
    assert_eq!(runs(&all, "leaves", &[Value::Int(5)]), "0 skip 2 stop");
}

#[test]
fn many_of_them_give_the_same_sum() {
    let all = machines(&source());
    let told = runs(&all, "many", &[Value::Int(400)]);
    // What a door weighs is worked out at its first round and again behind each reset.
    let (mut sum, mut held, mut before) = (0i64, [None::<i64>; 3], false);
    for i in 0..400i64 {
        if i == 6 {
            sum += 1000;
        }
        let now = i % 7 > 4;
        sum += i64::from(now && !before);
        before = now;
        let door = (i % 3) as usize;
        sum += *held[door].get_or_insert(i * 2 + i % 4);
        if i % 50 == 0 {
            held[door] = None;
        }
    }
    assert_eq!(told, sum.to_string());
}

const STARTED: &str = r#"
var now: int = 0;
var log: text = "";
func next() { now += 1; hall.tick(); }
func told(): text { log }
func note(what: text) { log += $"{now}{what} "; }

class Hall { public:
    var bell: bool = false;
    var bells: int = 0;
    func tick() {
        // A block that waits doesn't begin again in the next tick.
        once now == 2 { note("a"); await 3fr; note("b"); }
        when now % 4 == 1 { this.bells += 1; note($"c{this.bells}"); }
    }
    once async func cross(frames: int): int { note("go"); await (frames * 1fr); note("over"); frames }
    async func walk() { once now >= 0 { note("w"); } await 1fr; note("x"); }
    once func breaks() { await 1fr; }
}
var hall: Hall = Hall();
func waits() { await 9fr; note("end"); }
func same_task() {
    let a = hall.cross(2);
    let b = hall.cross(5);
    note($"{a.running} {await b}");
    note($"{await a} {await hall.cross(7)}");
    hall.cross.reset();
    note($"{await hall.cross(1)}");
}
func resets_a_running_one() {
    hall.cross(3);
    await 1fr;
    hall.cross.reset();
    note("reset");
    note($"{await hall.cross(2)}");
    await 4fr;
    note("end");
}
// The memory is of the object and not of the task.
func walks_twice() { await hall.walk(); await hall.walk(); note("end"); }
"#;

fn started() -> String {
    STARTED.replace("    once func breaks() { await 1fr; }\n", "")
}

#[test]
fn what_waits_begins_once_and_gives_all_the_same_task() {
    let all = machines(&started());
    let wrong: Vec<_> = [
        ("waits", "1c1 2a 5c2 5b 9c3 9end"),
        ("same_task", "0go 1c1 2a 2over 2true 2 22 2 2go 3over 31 5c2 5b"),
        ("resets_a_running_one", "0go 1c1 1reset 1go 2a 3over 32 5c2 5b 7end"),
        ("walks_twice", "0w 1c1 1x 2a 2x 2end 5c2 5b"),
    ]
    .into_iter()
    .map(|(name, said)| (name, runs(&all, name, &[]), said))
    .filter(|(_, told, said)| told != said)
    .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A state from the middle goes on as the first time, and so does what was done by then.
#[test]
fn going_back_brings_back_what_was_not_done_yet() {
    for one in &machines(&started()) {
        for vm in one.vms(Limits::default()) {
            let mut game = Game::new(vm);
            for (owner, name) in (1..).zip(["waits", "same_task", "walks_twice"]) {
                game.start(name, &[], owner);
            }
            let mut states = vec![];
            for _ in 0..9 {
                states.push((game.state(), game.waits.clone()));
                game.tick();
            }
            let end = game.to_the_end();
            for (at, (state, waits)) in states.iter().enumerate().rev() {
                game.vm.restore(state).unwrap();
                game.waits.clone_from(waits);
                assert_eq!(game.to_the_end(), end, "{:?} from {at}", one.profile);
            }
        }
    }
}

/// What was done stays done, unless it asks for something else now.
#[test]
fn a_reload_keeps_what_was_done() {
    let before = started();
    let same = before.replace("note(\"a\")", "note(\"A\")").replace("note($\"c{this.bells}\")", "note($\"C{this.bells}\")");
    let other = same.replace("once now == 2", "once now == 4");
    for (after, said) in [(same, "1c1 2a 5C2 5b 9C3 9end"), (other, "1c1 2a 4A 5C2 5b 7b 9C3 9end")] {
        let resolved = hidl_compiler::resolve(&[Module { path: PATH, source: &after }]);
        // What is built for a release doesn't change any more.
        for one in machines(&before).iter().filter(|one| one.profile != Profile::Release) {
            for vm in one.that_change() {
                let mut game = Game::new(vm);
                game.start("waits", &[], 1);
                for _ in 0..3 {
                    game.tick();
                }
                game.vm.finish_tick().unwrap();
                let prepared = game.vm.prepare_reload(PATH, &resolved).unwrap();
                game.vm.apply_reload(prepared).unwrap();
                let told = game.to_the_end();
                assert_eq!(told, said, "{:?}", one.profile);
            }
        }
    }
}
