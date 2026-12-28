//! A function that waits stays in its program over every reload, and what it makes goes to scripts that only know the
//! classes and structs of today. So it has to have all that those have gained since.
use hidl_compiler::{Module, Profile, resolve, try_compile};
use hidl_debug::{describe_missed, reload::prepare};
use hidl_runtime::{
    Coroutine, Handle, Trap, Value, Vm,
    vm::debug::{Observer, Sight},
};
use std::{sync::Arc, time::Duration};

const PATH: &str = "game.hor";
const FIRST: &str = r#"var given: int = 0;
func next(): int { given += 1; return given; }
open class Thing { public: var place: int = next(); }
class Foe(n: int): Thing { public: var id: int = n; func hit(): int => id; }
struct Spot { x: int }
let foes: list<Foe> = [];
let spots: list<Spot> = [];
func breed(answer: dynamic, by: int) {
    var n = by;
    while (true) { await answer; n += 1; foes.push(Foe(n)); spots.push(Spot { x: n }); }
}
func look(): text {
    var all = "";
    for (i in 0..foes.length) { let foe = foes[i]; let spot = spots[i]; all += $"{foe.id} {foe.place} {foe.hit()} {spot.x};"; }
    return all;
}
"#;
/// The class and what it builds on gain something, the struct too, and what a function makes from now on has a value of
/// its own in one of the new fields.
fn second() -> String {
    FIRST
        .replace("var place: int = next();", "var place: int = next(); var high: int = next() * 100;")
        .replace("var id: int = n;", "var id: int = n; var armor: int = 7;")
        .replace("func hit(): int => id;", "func hit(): int => id + bonus(); func bonus(): int => this.armor;")
        .replace("struct Spot { x: int }", "struct Spot { x: int, y: int = this.x + 1 }")
        .replace("foes.push(Foe(n));", "let foe = Foe(n); foe.armor = 50; foes.push(foe);")
        .replace("{spot.x};", "{spot.x} {spot.y} {foe.armor} {foe.high};")
}
fn third() -> String {
    second()
        .replace("var id: int = n;", "var id: int = n; var bag: list<int> = [1, 2];")
        .replace("{foe.high};", "{foe.high} {foe.bag.length};")
}

fn start(profile: Profile, compiled: bool) -> Vm {
    start_with(FIRST, profile, compiled)
}
fn start_with(source: &str, profile: Profile, compiled: bool) -> Vm {
    let modules = [Module { path: PATH, source }];
    let mut vm = Vm::load(try_compile(&modules, profile).unwrap()).unwrap();
    hidl_std::install(&mut vm, hidl_std::Capabilities::default()).unwrap();
    if compiled {
        vm.compile_with(Arc::new(hidl_native::Compiler));
    }
    vm.initialize().unwrap();
    vm.finish_tick().unwrap();
    vm
}
fn call(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value, Trap> {
    let id = vm.program().lookup(PATH, name).unwrap();
    vm.call(id, args)
}
fn breed(vm: &mut Vm, by: i64) -> Handle<Coroutine> {
    let answer = vm.pending().unwrap();
    let Err(Trap::Suspended(waits)) = call(vm, "breed", &[answer, Value::Int(by)]) else { panic!("it waits") };
    vm.finish_tick().unwrap();
    waits
}
fn goes_on(vm: &mut Vm, waits: &mut Handle<Coroutine>) {
    let Err(Trap::Suspended(next)) = vm.resume(*waits, Value::Null) else { panic!("{:?}", vm.fault()) };
    *waits = next;
}
fn save(vm: &mut Vm, text: &str) {
    vm.apply_reload(prepare(vm, PATH, text).unwrap()).unwrap();
}
fn save_and_give(vm: &mut Vm, text: &str, compiled: bool) {
    let before = vm.shared_program().clone();
    save(vm, text);
    assert!(vm.catch_up_all(&before).unwrap().is_empty());
    vm.finish_tick().unwrap();
    assert!(!compiled || vm.await_native(Duration::from_secs(60)));
}
fn look(vm: &mut Vm) -> String {
    let seen = call(vm, "look", &[]).unwrap();
    assert!(vm.fault().is_none(), "{:?}", vm.fault());
    vm.heap().show(&seen)
}

/// Three saves, and a function that waits since before each of them. `at_once` looks at the things in the same tick.
fn over_three_saves(profile: Profile, compiled: bool, at_once: bool) -> Vec<String> {
    let mut vm = start(profile, compiled);
    let mut all = vec![];
    let mut waiting = vec![breed(&mut vm, 0)];
    let texts = [second(), third(), third() + "// The end\n"];
    for (n, text) in texts.iter().enumerate() {
        save_and_give(&mut vm, text, compiled);
        waiting.push(breed(&mut vm, (n as i64 + 1) * 10));
        for _ in 0..2 {
            for waits in &mut waiting {
                goes_on(&mut vm, waits);
                if at_once {
                    look(&mut vm);
                }
            }
            vm.finish_tick().unwrap();
        }
        all.push(look(&mut vm));
        vm.finish_tick().unwrap();
    }
    assert!(vm.take_missed().is_empty());
    all
}

#[test]
fn what_an_old_function_makes_has_everything_its_class_has_gained() {
    let all = over_three_saves(Profile::Debug, false, false);
    // The first function knows no armor, the second gives 50 to what it makes, and nothing of that is lost later.
    let first = all[0].split(';').next().unwrap();
    assert!(first.contains("1 1 8 1 2 7 "), "{first}");
    for (n, seen) in all.iter().enumerate() {
        let things: Vec<Vec<&str>> = seen.trim_matches('"').split(';').filter(|one| !one.is_empty()).map(|one| one.split(' ').collect()).collect();
        for thing in &things {
            let id: i64 = thing[0].parse().unwrap();
            let armor = if id < 10 { 7 } else { 50 };
            assert_eq!(thing[2], (id + armor).to_string(), "{seen}");
            assert_eq!((thing[3], thing[4], thing[5]), (&*id.to_string(), &*(id + 1).to_string(), &*armor.to_string()), "{seen}");
            assert!(thing[6].parse::<i64>().unwrap() >= 100, "{seen}");
            assert_eq!(thing.get(7).copied(), (n > 0).then_some("2"), "{seen}");
        }
        assert_eq!(things.len(), [4, 10, 18][n]);
    }
}

#[test]
fn it_is_the_same_in_every_tier_and_whenever_somebody_looks() {
    let wanted = over_three_saves(Profile::Debug, false, false);
    for (profile, compiled) in [(Profile::Dev, false), (Profile::Dev, true)] {
        assert_eq!(over_three_saves(profile, compiled, false), wanted, "{profile:?} {compiled}");
    }
    // Whoever looks in the same tick has them renewed earlier, which only changes the order of `next`.
    let at_once = over_three_saves(Profile::Debug, false, true);
    assert_eq!(over_three_saves(Profile::Dev, true, true), at_once);
    assert_eq!(at_once[2].matches(';').count(), wanted[2].matches(';').count());
}

/// Compiled code finds the fields of a class that nothing builds on by their place. So an object that an old function makes
/// has to have them in the order of today from the start.
#[test]
fn compiled_code_finds_the_fields_where_they_are_today() {
    let first = r#"class Foe(n: int) { public: var old: int = 9; var id: int = n; var last: int = 3; }
let foes: list<Foe> = [];
func breed(answer: dynamic, by: int) {
    var n = by;
    while (true) { await answer; n += 1; foes.push(Foe(n)); }
}
"#;
    let second = first.replace("var old: int = 9; ", "var front: int = 70; ")
        + r#"func change() {
    for (i in 0..foes.length) { let foe = foes[i]; foe.front += foe.id; foe.id *= 2; foe.last += foe.front; }
}
func look(): text {
    var all = "";
    for (i in 0..foes.length) { let foe = foes[i]; all += $"{foe.front} {foe.id} {foe.last};"; }
    return all;
}
"#;
    for (profile, compiled) in [(Profile::Debug, false), (Profile::Dev, false), (Profile::Dev, true)] {
        let mut vm = start_with(first, profile, compiled);
        let mut waits = breed(&mut vm, 0);
        // The first is there before the save, and the others are made by the old function after it.
        goes_on(&mut vm, &mut waits);
        vm.finish_tick().unwrap();
        save_and_give(&mut vm, &second, compiled);
        for _ in 0..2 {
            goes_on(&mut vm, &mut waits);
            vm.finish_tick().unwrap();
        }
        assert!(vm.take_missed().is_empty());
        for wanted in ["70 1 3;70 2 3;70 3 3;", "71 2 74;72 4 75;73 6 76;"] {
            let seen = look(&mut vm);
            assert!(seen.contains(wanted), "{profile:?} {compiled}: {seen}");
            vm.finish_tick().unwrap();
            call(&mut vm, "change", &[]).unwrap();
            assert!(vm.fault().is_none(), "{:?}", vm.fault());
            vm.finish_tick().unwrap();
        }
    }
}

/// The library finishes a struct whose fields are all there, but only the machine knows that it is one of an older program.
#[test]
fn a_struct_that_an_older_function_reads_has_the_new_fields() {
    let first = r#"struct Spot { x: int }
let spots: list<Spot> = [];
func breed(answer: dynamic, by: int) {
    var n = by;
    while (true) { await answer; n += 1; let spot: Spot = core.json.parse("{\"x\":" + $"{n}" + "}"); spots.push(spot); }
}
"#;
    let second = first.replace("x: int }", "x: int, y: int = this.x + 1 }")
        + r#"func look(): text { var all = ""; for spot in spots { all += $"{spot.x} {spot.y};"; } return all; }
"#;
    for (profile, compiled) in [(Profile::Debug, false), (Profile::Dev, false), (Profile::Dev, true)] {
        let mut vm = start_with(first, profile, compiled);
        let mut waits = breed(&mut vm, 0);
        goes_on(&mut vm, &mut waits);
        vm.finish_tick().unwrap();
        save_and_give(&mut vm, &second, compiled);
        for _ in 0..2 {
            goes_on(&mut vm, &mut waits);
            vm.finish_tick().unwrap();
        }
        assert!(vm.take_missed().is_empty());
        let seen = look(&mut vm);
        assert!(seen.contains("1 2;2 3;3 4;"), "{profile:?} {compiled}: {seen}");
    }
}

#[test]
fn a_state_in_the_middle_goes_the_same_way_again() {
    let mut vm = start(Profile::Dev, false);
    let mut waits = breed(&mut vm, 0);
    save_and_give(&mut vm, &second(), false);
    save_and_give(&mut vm, &third(), false);
    let state = vm.checkpoint().unwrap();
    let from = waits;
    let mut round = |vm: &mut Vm| -> Vec<Vec<u8>> {
        waits = from;
        let mut states = vec![];
        for _ in 0..12 {
            goes_on(vm, &mut waits);
            // What the function made has to be whole first.
            assert!(matches!(vm.checkpoint(), Err(Trap::Busy)));
            vm.finish_tick().unwrap();
            states.push(vm.checkpoint().unwrap().to_state_bytes());
        }
        states
    };
    let first = round(&mut vm);
    vm.restore(&state).unwrap();
    assert!(round(&mut vm) == first);
}

struct Stops;
impl Observer for Stops {
    fn before(&mut self, _: &Vm) -> bool {
        true
    }
}

#[test]
fn a_debugger_does_not_stop_while_it_gets_them() {
    let mut vm = start(Profile::Debug, false);
    let mut waits = breed(&mut vm, 0);
    save_and_give(&mut vm, &second(), false);
    goes_on(&mut vm, &mut waits);
    let all: Arc<[bool]> = vec![true; vm.program().function_count()].into();
    vm.debug_observe(Box::new(Stops), Sight { functions: all, depth: usize::MAX, until: u64::MAX, before: None });
    vm.finish_tick().unwrap();
    // It still looks, and stops at what is called next.
    assert_eq!(call(&mut vm, "look", &[]), Err(Trap::DebugStop));
    vm.debug_detach();
    vm.abandon();
    vm.finish_tick().unwrap();
    assert!(look(&mut vm).contains("1 1 8 1 2 7 "));
}

/// Gives the program that runs what a debugger needs or takes it away, as a host does when one comes and leaves.
fn swap_symbols(vm: &mut Vm, symbols: bool, compiled: bool) {
    let program = vm.shared_program().clone();
    let modules: Vec<_> = program.mir().files.values().map(|file| Module { path: &file.path, source: &file.text }).collect();
    vm.apply_reload(vm.prepare_symbols(&resolve(&modules), symbols).unwrap()).unwrap();
    assert_eq!(vm.program().symbols().is_some(), symbols);
    assert!(!compiled || vm.await_native(Duration::from_secs(60)));
}

/// The save puts a class and a struct before the others, so a program made anew from the same text has other numbers.
#[test]
fn a_debugger_that_comes_and_leaves_moves_no_class() {
    let moved = "class Early { public: var a: int = 1; }\nstruct Soon { a: int }\n".to_owned() + &second();
    let seen = |debugged: bool, compiled: bool| {
        let mut vm = start(Profile::Dev, compiled);
        let mut waiting = vec![breed(&mut vm, 0)];
        goes_on(&mut vm, &mut waiting[0]);
        vm.finish_tick().unwrap();
        save_and_give(&mut vm, &moved, compiled);
        waiting.push(breed(&mut vm, 10));
        let mut all = vec![];
        for symbols in [true, false] {
            for waits in &mut waiting {
                goes_on(&mut vm, waits);
            }
            vm.finish_tick().unwrap();
            if debugged {
                swap_symbols(&mut vm, symbols, compiled);
            }
            all.push(look(&mut vm));
            vm.finish_tick().unwrap();
        }
        assert!(vm.take_missed().is_empty());
        all
    };
    let alone = seen(false, false);
    assert!(alone[1].contains("1 1 8 1 2 7 "), "{alone:?}");
    for (debugged, compiled) in [(true, false), (false, true), (true, true)] {
        assert_eq!(seen(debugged, compiled), alone, "{debugged} {compiled}");
    }
}

#[test]
fn what_it_can_not_have_is_told_once() {
    let mut vm = start(Profile::Dev, false);
    let mut waits = breed(&mut vm, 0);
    let text = FIRST
        .replace("var id: int = n;", "var id: int = n; var first: int = n;")
        .replace("struct Spot { x: int }", "struct Spot { x: int, y: int = 10 / (this.x - 2) }")
        .replace("{spot.x};", "{spot.x} {foe.first};");
    save_and_give(&mut vm, &text, false);
    for _ in 0..3 {
        goes_on(&mut vm, &mut waits);
        vm.finish_tick().unwrap();
    }
    let said: Vec<_> = vm.take_missed().iter().map(|missed| describe_missed(vm.program(), missed)).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains("'first' of Foe requires a parameter"), "{said:?}");
    assert!(said[1].contains("Division by zero") && said[1].contains("Spot"), "{said:?}");
    assert!(look(&mut vm).contains("3 3 3 3 0;"));
    assert!(vm.take_missed().is_empty());
}

#[test]
fn a_fault_that_nobody_has_read_yet_stays() {
    let mut vm = start(Profile::Dev, false);
    let mut waits = breed(&mut vm, 0);
    let text = second() + "func breaks(): int { let none: list<int> = []; return none[3]; }\n";
    save_and_give(&mut vm, &text, false);
    let _ = call(&mut vm, "breaks", &[]);
    vm.abandon();
    goes_on(&mut vm, &mut waits);
    vm.finish_tick().unwrap();
    assert!(vm.fault().is_none());
    let steps = |vm: &mut Vm| {
        call(vm, "look", &[]).unwrap();
        let steps = vm.steps();
        vm.finish_tick().unwrap();
        steps
    };
    let alone = steps(&mut vm);
    assert_eq!(steps(&mut vm), alone);
}
