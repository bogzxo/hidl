//! Calls that stand directly in `race(…)`, `all(…)` or before `within` are tasks of their own. When each begins, which one wins,
//! what becomes of the others and what comes back is the same on every machine, also after going back into the middle.
use super::exits::{Development, deep};
use super::*;
use hidl_runtime::vm::Limits;
use hidl_runtime::{Coroutine, Handle, Trap};
use std::time::Duration;

const APART: &str = r#"
var now: int = 0;
var log: text = "";
func next() { now += 1; }
func told(): text { log }
func note(what: text) { log += $"{now}{what} "; }

class Foe(at: f32) { public:
    var x: f32 = at;
    func move(frames: int, by: f32 = 0.5): f32 {
        for (i in 0..frames) { await 1fr; this.x += by; }
        note("moved");
        this.x
    }
}
func slow(name: text, frames: int): text {
    note($"{name}+");
    for (i in 0..frames) { await 1fr; }
    note($"{name}-");
    name
}
func at_once(name: text): text { note(name); name }
func bad(frames: int): text {
    let few: list<int> = [1, 2];
    for (i in 0..frames) { await 1fr; }
    note("bad");
    $"{few[frames + 5]}"
}
func pause(time: duration, more: int): text { await time; for (i in 0..more) { await 1fr; } "in time" }
func give(foe: Foe): Foe { await 1fr; foe }
thread func far(n: int): int { var sum: int = 0; for (i in 0..n) { sum += i; } sum }

// All begin, from left to right, also when the first one is through already.
func begins() { let one = await race(at_once("a"), slow("b", 2), at_once("c")); note($"won {one}"); }
func leftmost() { let one = await race(slow("a", 3), slow("b", 2), slow("c", 2)); note($"won {one}"); }
func rightmost() { let one = await race(slow("a", 3), slow("b", 1)); note($"won {one}"); }
func together() {
    let (a, b, c) = await all(slow("a", 2), Foe(1.0).move(3, by: 1.5), at_once("c"));
    note($"{a} {b} {c}");
}
// Who is through when its time ends is in time.
func frames_in_time() { note(try await slow("a", 2) within 2fr else "late"); }
func frames_late() { note(try await (slow("a", 3)) within 2fr else "late"); }
func seconds_in_time() { note(try await pause(500ms, 0) within 500ms else "late"); }
func seconds_late() { note(try await pause(500ms, 1) within 500ms else "late"); }
func only_a_time() { let one = await race(slow("a", 9), 300ms); note($"won {one == null}"); }
func a_time_by_name() { let pause = 300ms; let one = await race(slow("a", 9), pause); note($"won {one == null}"); }
func times_beside() { let (a, b, c) = await all(2fr, slow("a", 1), 100ms); note($"{a} {b} {c}"); }
// The very same object comes back.
func the_same() {
    let foe = Foe(1.0);
    let one = await race(give(foe), give(Foe(9.0)));
    one.x = 5.0;
    note($"{foe.x} {one == foe}");
    let again = await give(foe) within 9fr;
    again.x += 1.0;
    note($"{foe.x}");
}
// What an ended one waits for ends with it.
func outer(name: text): text {
    let one = await race(slow($"{name}1", 5), slow($"{name}2", 4));
    note($"outer {one}");
    let (a, b) = await all(slow($"{name}3", 1), slow($"{name}4", 2));
    $"{a}{b}"
}
func inner_loses() { let one = await race(outer("x"), slow("b", 2)); note($"won {one}"); await 9fr; note("end"); }
func inner_wins() { let one = await race(outer("x"), slow("b", 20)); note($"won {one}"); await 20fr; note("end"); }
func limit_around() { note(try await outer("x") within 5fr else "late"); await 9fr; note("end"); }
// A worker is through when it is through, so this names no tick.
func works_beside() {
    let (sum, name) = await all(far(10), slow("a", 1));
    log += $"{sum} {name} ";
    let least = await race(far(20), 10000s);
    log += $"{least}";
}
// A mistake is the mistake of its task.
func fails_first() { note(try await race(slow("a", 3), bad(1)) else "failed"); await 5fr; note("end"); }
func fails_at_once() { note(try await race(bad(0), slow("a", 2)) else "failed"); await 5fr; note("end"); }
func fails_lost() { note(await race(slow("a", 1), bad(3))); await 5fr; note("end"); }
func fails_all() {
    let both = try await all(slow("a", 2), bad(1), slow("c", 3)) else null;
    note($"{both == null}");
    await 5fr;
    note("end");
}
func fails_limit() { note(await bad(1) within 9fr); }
func fails_unheard() { let one = await race(slow("a", 3), bad(1)); note($"won {one}"); }
// Whoever catches it is told what was thrown in the call, and where.
func thrown(frames: int): text { for (i in 0..frames) { await 1fr; } note("thrown"); throw "no tea"; }
func fails_with_a_reason() {
    try { await all(slow("a", 3), thrown(1)); note("none"); } catch (error) { note($"{error.message} {error.line}"); }
    note(try await thrown(1) within 5fr catch (error) error.message);
}
// Ended by a routine that goes on in the very tick in which both of them would, and before them.
func stopped() {
    let both = race(slow("a", 2), slow("b", 2));
    await 2fr;
    both.stop();
    note("stopped");
    await 4fr;
    note("end");
}
// As a game waits for a key of the player.
class Keys { public:
    func next_key(): dynamic { while (true) { await 1fr; if (now > 2) return "E"; } null }
}
let keys = Keys();
class Menu { public: func ask() { let key = await keys.next_key(); note($"{key}"); } }
let menu = Menu();
func asks() { menu.ask(); }
func asks_with_a_limit() { let key = try await keys.next_key() within 5fr else "none"; note($"{key}"); }
func asks_too_late() { let key = try await keys.next_key() within 1fr else "none"; note($"{key}"); }
// Without an end.
func forever() { await race(forever(), slow("a", 3)); }
// Many, one after the other and beside each other.
func many(n: int): int {
    var sum: int = 0;
    for (i in 0..n) {
        let (a, b) = await all(count(i % 3, i), count(i % 2, 1));
        sum += a * b + (try await count(i % 4, i) within 2fr else 100);
    }
    note($"{sum}");
    sum
}
func count(frames: int, n: int): int {
    var sum: int = 0;
    for (i in 0..frames) { for (k in 0..5) { sum += k * n; } await 1fr; }
    sum + n
}
"#;

/// The part of a game's host that makes calls, wakes who waits and tells of what ended. A tick is a tenth of a second.
pub(super) struct Game {
    pub(super) vm: Vm,
    pub(super) waits: Vec<(Handle<Coroutine>, u64)>,
    said: Vec<String>,
}

impl Game {
    pub(super) fn new(mut vm: Vm) -> Self {
        vm.initialize().unwrap();
        Self { vm, waits: vec![], said: vec![] }
    }

    pub(super) fn start(&mut self, name: &str, args: &[Value], owner: u64) {
        let id = self.vm.program().lookup(PATH, name).unwrap();
        self.vm.set_current_owner(Some(owner));
        let out = self.vm.call(id, args);
        self.after(out, owner);
    }

    /// Notes who waits and what failed. What began in a `race`, an `all` or before a limit waited before the call did.
    fn after(&mut self, out: Result<Value, Trap>, owner: u64) {
        if self.vm.fault().is_some() && !self.vm.fail_started() {
            let fault = self.vm.fault().unwrap();
            self.said.push(format!("{} {}", fault.line, fault.reason));
            self.vm.abandon();
        }
        let begun = self.vm.take_begun().into_iter();
        self.waits.extend(begun.map(|(handle, owner)| (handle, owner.unwrap())));
        if let Err(Trap::Suspended(handle)) = out {
            self.waits.push((handle, owner));
        }
        self.vm.set_current_owner(None);
    }

    fn owner(&mut self, handle: Handle<Coroutine>) -> u64 {
        let at = self.waits.iter().position(|row| row.0 == handle).unwrap();
        let owner = self.waits.remove(at).1;
        self.vm.set_current_owner(Some(owner));
        owner
    }

    fn wake_for_tasks(&mut self) {
        while let Some(handle) = self.vm.due_task() {
            let owner = self.owner(handle);
            let out = self.vm.resume_task(handle);
            self.after(out, owner);
        }
    }

    pub(super) fn tick(&mut self) {
        let _ = self.vm.finish_tick();
        self.vm.advance_tick();
        self.vm.advance_timers(1, Duration::from_millis(100)).unwrap();
        self.start("next", &[], 0);
        self.vm.deliver_completed_tasks(self.vm.current_tick());
        self.wake_for_tasks();
        let mut before: Vec<Handle<Coroutine>> = vec![];
        loop {
            // One of them may let another go on whose time has come long ago.
            let ready: Vec<_> = self.vm.ready_timers().filter(|handle| !before.contains(handle)).collect();
            if ready.is_empty() {
                break;
            }
            for (handle, _) in self.waits.clone() {
                // One before it may have ended it.
                if ready.contains(&handle) && self.vm.timer_delay(handle).is_ok() {
                    let owner = self.owner(handle);
                    let out = self.vm.resume(handle, Value::Null);
                    self.after(out, owner);
                }
            }
            before.extend(ready);
        }
        while self.vm.deliver_started() {
            self.wake_for_tasks();
        }
        let vm = &self.vm;
        self.waits.retain(|&(handle, _)| vm.timer_delay(handle).is_ok());
    }

    fn told(&mut self) -> String {
        let id = self.vm.program().lookup(PATH, "told").unwrap();
        let told = self.vm.call(id, &[]).unwrap();
        let Value::Text(told) = told else { panic!("{}", deep(&self.vm, &told, 1)) };
        let mut all = told.as_str().trim_end().to_string();
        for said in &self.said {
            all += &format!(" FAULT {said}");
        }
        all
    }

    /// The state between two ticks.
    pub(super) fn state(&mut self) -> hidl_runtime::vm::Checkpoint {
        self.vm.finish_tick().unwrap();
        self.vm.checkpoint().unwrap()
    }

    /// Until nobody waits.
    pub(super) fn to_the_end(&mut self) -> String {
        for turn in 0..4000 {
            // One that was through at once is told of in the next tick.
            if self.waits.is_empty() && !self.vm.has_started() {
                return self.told();
            }
            self.tick();
            // Only a worker takes that long.
            if turn > 100 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        panic!("it has no end: {}", self.told());
    }
}

pub(super) fn machines(source: &str) -> [Development; 3] {
    let profiles = [Profile::Dev, Profile::Debug, Profile::Release];
    profiles.map(|profile| Development::new(lists::checked(source, profile)))
}

/// What `name` says on every machine, which has to be the same.
pub(super) fn runs(all: &[Development], name: &str, args: &[Value]) -> String {
    let mut told = vec![];
    for one in all {
        for (at, vm) in one.vms(Limits::default()).into_iter().enumerate() {
            let mut game = Game::new(vm);
            game.start(name, args, 1);
            told.push((format!("{:?} {at}", one.profile), game.to_the_end()));
        }
    }
    let first = told[0].1.clone();
    for (which, other) in told {
        assert_eq!(other, first, "{name} {which}");
    }
    first
}

#[test]
fn all_begin_from_left_to_right_and_the_leftmost_wins() {
    let all = machines(APART);
    let runs = |name| runs(&all, name, &[]);
    assert_eq!(runs("begins"), "0a 0b+ 0c 1won a");
    assert_eq!(runs("leftmost"), "0a+ 0b+ 0c+ 2b- 2c- 2won b");
    assert_eq!(runs("rightmost"), "0a+ 0b+ 1b- 1won b");
    assert_eq!(runs("together"), "0a+ 0c 2a- 3moved 3a 5.5 c");
}

#[test]
fn whoever_is_through_when_the_time_ends_is_in_time() {
    let all = machines(APART);
    let runs = |name| runs(&all, name, &[]);
    assert_eq!(runs("frames_in_time"), "0a+ 2a- 2a");
    assert_eq!(runs("frames_late"), "0a+ 2late");
    assert_eq!(runs("seconds_in_time"), "5in time");
    assert_eq!(runs("seconds_late"), "5late");
    assert_eq!(runs("only_a_time"), "0a+ 3won true");
    assert_eq!(runs("a_time_by_name"), "0a+ 3won true");
    assert_eq!(runs("times_beside"), "0a+ 1a- 2null a null");
}

#[test]
fn an_object_comes_back_as_the_same_one() {
    assert_eq!(runs(&machines(APART), "the_same", &[]), "15 true 26");
}

#[test]
fn what_an_ended_one_waits_for_ends_with_it() {
    let all = machines(APART);
    let runs = |name| runs(&all, name, &[]);
    assert_eq!(runs("inner_loses"), "0x1+ 0x2+ 0b+ 2b- 2won b 11end");
    let wins = "0x1+ 0x2+ 0b+ 4x2- 4outer x2 4x3+ 4x4+ 5x3- 6x4- 6won x3x4 26end";
    assert_eq!(runs("inner_wins"), wins);
    assert_eq!(runs("limit_around"), "0x1+ 0x2+ 4x2- 4outer x2 4x3+ 4x4+ 5x3- 5late 14end");
    assert_eq!(runs("works_beside"), "0a+ 1a- 45 a 190");
}

#[test]
fn a_mistake_is_the_one_of_its_task() {
    let all = machines(APART);
    let runs = |name| runs(&all, name, &[]);
    assert_eq!(runs("fails_first"), "0a+ 1bad 1failed 6end");
    assert_eq!(runs("fails_at_once"), "0bad 0a+ 1failed 6end");
    assert_eq!(runs("fails_lost"), "0a+ 1a- 1a 6end");
    assert_eq!(runs("fails_all"), "0a+ 0c+ 1bad 1true 6end");
    for (name, said) in [("fails_limit", "1bad"), ("fails_unheard", "0a+ 1bad")] {
        let told = runs(name);
        assert!(told.starts_with(&format!("{said} FAULT ")) && told.contains("Task 'bad' failed at tiers.hor:"), "{told}");
    }
}

#[test]
fn what_is_thrown_in_a_started_call_is_caught_with_its_place() {
    let line = 1 + APART.lines().position(|line| line.contains("throw \"no tea\"")).unwrap();
    let told = runs(&machines(APART), "fails_with_a_reason", &[]);
    assert_eq!(told, format!("0a+ 1thrown 1no tea {line} 2thrown 2no tea"));
}

#[test]
fn what_is_ended_in_the_middle_of_a_tick_ends_quietly() {
    assert_eq!(runs(&machines(APART), "stopped", &[]), "0a+ 0b+ 2stopped 6end");
}

#[test]
fn what_starts_itself_without_an_end_is_a_mistake() {
    let told = runs(&machines(APART), "forever", &[]);
    assert!(told.contains("`forever` is started again and again"), "{told}");
}

#[test]
fn an_entity_that_goes_takes_all_of_its_own_along() {
    for one in &machines(APART) {
        for vm in one.vms(Limits::default()) {
            let mut game = Game::new(vm);
            game.start("inner_wins", &[], 1);
            game.start("leftmost", &[], 2);
            game.tick();
            // As the host does it.
            game.vm.cancel_owner(1);
            for (handle, _) in game.waits.extract_if(.., |&mut (_, owner)| owner == 1) {
                let _ = game.vm.cancel_suspension(handle);
            }
            assert_eq!(game.to_the_end(), "0x1+ 0x2+ 0b+ 0a+ 0b+ 0c+ 2b- 2c- 2won b", "{:?}", one.profile);
            assert!(!game.vm.waits_in("slow") && !game.vm.waits_in("outer"));
        }
    }
}

/// The engine keeps the keys of a player from the game while a script waits in the function that gives the next one.
#[test]
fn a_host_sees_in_which_function_a_script_waits() {
    for one in &machines(APART) {
        for (name, until, said) in [("asks", 3, "3E"), ("asks_with_a_limit", 3, "3E"), ("asks_too_late", 1, "1none")] {
            for vm in one.vms(Limits::default()) {
                let mut game = Game::new(vm);
                assert!(!game.vm.waits_in("next_key"));
                game.start(name, &[], 1);
                for tick in 0..until {
                    assert!(game.vm.waits_in("next_key"), "{name} in tick {tick}, {:?}", one.profile);
                    game.tick();
                }
                assert!(!game.vm.waits_in("next_key"), "{name}, {:?}", one.profile);
                assert_eq!(game.told(), said, "{name}, {:?}", one.profile);
            }
        }
    }
}

/// A state from the middle of a race goes on as the first time, with what was started in it.
#[test]
fn going_back_into_the_middle_ends_the_same_way() {
    let names = ["together", "inner_wins", "limit_around", "the_same", "fails_all", "seconds_late", "leftmost"];
    for one in &machines(APART) {
        for vm in one.vms(Limits::default()) {
            let mut game = Game::new(vm);
            for (owner, name) in (1..).zip(names) {
                game.start(name, &[], owner);
            }
            game.start("many", &[Value::Int(12)], 90);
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
fn many_of_them_give_the_same_sum() {
    let sum: i64 = (0..60i64)
        .map(|i| {
            let count = |frames: i64, n: i64| frames * 10 * n + n;
            let last = if i % 4 > 2 { 100 } else { count(i % 4, i) };
            count(i % 3, i) * count(i % 2, 1) + last
        })
        .sum();
    let told = runs(&machines(APART), "many", &[Value::Int(60)]);
    assert!(told.ends_with(&sum.to_string()), "{told} and not {sum}");
}
