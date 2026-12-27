//! `on change health(old)`: what counts as another value, which hooks one assignment runs and in which order, and that it is the
//! same on every machine, after going back and in a reload.
use super::apart::{Game, machines, runs};
use super::*;
use hidl_runtime::vm::Limits;

const CHANGE: &str = r#"
var log: text = "";
func next() { }
func told(): text { log }
func note(what: text) { log += $"{what} "; }

struct Spot { x: int, tag: text }
class Bar { public:
    var health: int = 100;
    var speed: float = 1.5;
    var name: text = "a";
    var spot: Spot = Spot { x: 1, tag: "s" };
    var at: vec2 = vec2(1, 2);
    var items: list<int> = [1];
    var other: Bar? = null;
    var free: dynamic = 1;
    var bare: int = 0;
    on change health(old) { note($"h{old}>{this.health}"); }
    on change speed(old) { note($"s{old}>{this.speed}"); }
    on change name(old) { note($"n{old}>{this.name}"); }
    on change spot(old) { note($"p{old.x}>{this.spot.x}"); }
    on change at(old) { note($"a{old.x}>{this.at.x}"); }
    on change items(old) { note($"i{old.length}>{this.items.length}"); }
    on change other(old) { note(old == null ? "o+" : "o-"); }
    on change free(old) { note($"f{old}"); }
    on change bare { note("b"); }
    func hurt(by: int) { this.health -= by; }
}

func numbers() {
    let bar = Bar();
    bar.health = 100;
    bar.hurt(30);
    bar.hurt(0);
    bar.health += 5;
    bar.speed = 1.5;
    bar.speed = 0.0;
    bar.speed = -0.0;
    bar.speed = 0.0;
    let none = 0.0 / bar.speed;
    bar.speed = none;
    bar.speed = none + 1.0;
    bar.speed = 2.0;
    bar.bare = 3;
    bar.bare = 3;
}
func contents() {
    let bar = Bar();
    bar.name = "a";
    bar.name += "b";
    bar.spot = Spot { x: 1, tag: "s" };
    bar.spot = Spot { x: 2, tag: "s" };
    bar.spot = bar.spot with { x: 3 };
    bar.at = vec2(1, 2);
    bar.at.x += 4;
    bar.at.x = 5;
}
func the_same_one() {
    let bar = Bar();
    bar.items.push(2);
    bar.items = bar.items;
    bar.items = [1, 2];
    bar.other = null;
    bar.other = bar;
    bar.other = bar;
    bar.other = Bar();
    bar.free = 1;
    bar.free = "one";
    bar.free = [1];
}
// Of an object that could be anything only the running program knows whether it has a hook.
func of_anything() {
    let bar: dynamic = Bar();
    bar.health = 7;
    bar.health = 7;
    bar.health -= 2;
    bar.speed = 3;
    bar.at.y = 9;
    let map: dynamic = { health: 1 };
    map.health = 2;
    note($"{map.health}");
}

class Pair { public:
    var a: int = 0;
    var b: int = 0;
    var c: int = 0;
    on change a(old) { note($"a{old}>{this.a}"); this.b = this.a; this.a += 100; }
    on change b { note($"b{this.b}"); this.a = this.b + 1; }
    on change c(c) { if c < 0 { note("back"); } else if this.c > 5 { throw "too much"; } }
}
func each_once() {
    let pair = Pair();
    pair.a = 1;
    note($"{pair.a} {pair.b}");
    pair.b = 5;
    note($"{pair.a} {pair.b}");
}
// A mistake in a hook is one of whoever assigned, and the next assignment runs it again.
func mistakes() {
    let pair = Pair();
    for to in [3, 9, 2, 8] {
        try { pair.c = to; note("went"); } catch (error) { note(error.message); }
    }
    note($"{pair.c}");
}

open class Base { public:
    var life: int = 3;
    var own: int = 0;
    on change life(old) { note($"base{old}"); }
    func lose() { this.life -= 1; this.own += 1; }
}
class Above: Base { public:
    on change life(old) { note($"above{old}>{this.life}"); }
    on change own { note("own"); }
}
class Plain: Base { public: var more: int = 0; }
func of_a_base() {
    let one: Base = Above();
    one.lose();
    Base().lose();
    Plain().lose();
    let any: dynamic = Above();
    any.life = 0;
}
class Made(step: int) { public:
    var at: int = step;
    var set: int = this.first();
    on change at { note($"{this.at} by {step}"); }
    on change set { note("set"); }
    func first(): int { this.at = 9; 4 }
}
func as_it_is_made() {
    let made = Made(2);
    note($"{made.at} {made.set}");
    made.at += 1;
}
func many(rounds: int): int {
    let bar = Bar();
    for i in 0..rounds { bar.speed = (i % 3) * 1.0; bar.bare = i / 10; }
    log.length
}
"#;

pub(super) fn wrong<'a>(all: &[super::exits::Development], cases: &[(&'static str, &'a str)]) -> Vec<(&'static str, String, &'a str)> {
    let told = cases.iter().map(|&(name, said)| (name, runs(all, name, &[]), said));
    told.filter(|(_, told, said)| told != said).collect()
}

#[test]
fn a_hook_runs_when_its_variable_gets_another_value() {
    let all = machines(CHANGE);
    let wrong = wrong(&all, &[
        ("numbers", "h100>70 h70>75 s1.5>0 s0>NaN sNaN>2 b"),
        ("contents", "na>ab p1>2 p2>3 a1>5"),
        ("the_same_one", "i2>2 o+ o- f1 fone"),
        ("of_anything", "h100>7 h7>5 s1.5>3 a1>1 2"),
        ("each_once", "a0>1 b1 102 1 b5 a102>6 106 6"),
        ("mistakes", "went too much went too much 8"),
        ("of_a_base", "base3 above3>2 own base3 base3 base3 above3>0"),
        ("as_it_is_made", "9 by 2 9 4 10 by 2"),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn many_assignments_say_the_same_on_every_machine() {
    let all = machines(CHANGE);
    let mut said = String::new();
    let (mut speed, mut bare) = (1.5, 0);
    for i in 0..400 {
        let now = f64::from(i % 3);
        if now != speed {
            said.push_str(&format!("s{speed}>{now} "));
        }
        speed = now;
        if i / 10 != bare {
            said.push_str("b ");
        }
        bare = i / 10;
    }
    assert_eq!(runs(&all, "many", &[Value::Int(400)]), said.trim_end());
}

const WAITS: &str = r#"
var now: int = 0;
var log: text = "";
func next() { now += 1; if now == 3 { door.turns = 50; } }
func told(): text { log }
func note(what: text) { log += $"{now}{what} "; }

class Door { public:
    var open: bool = false;
    var turns: int = 0;
    var angle: int = 0;
    event moved();
    on change open {
        note(this.open ? "opens" : "closes");
        this.open = this.open;
        await 2fr;
        note("done");
        // Nobody holds the hook by now, so this is an assignment as any other.
        this.turns += 1;
    }
    on change turns(old) { note($"t{old}"); }
    on change angle { note($"g{this.angle}"); if this.angle > 2 { throw "stuck"; } this.moved(); note("told"); }
}
var door: Door = Door();
func nobody_waits() {
    door.open = true;
    note("on");
    door.open = false;
    note("off");
    await 4fr;
    note("end");
}
func a_listener_that_waits() {
    door.moved += () => { note("hears"); await 1fr; note("heard"); };
    door.angle = 1;
    note("on");
    await 2fr;
    try { door.angle = 7; } catch (error) { note(error.message); }
    note("end");
}
"#;

#[test]
fn an_assignment_never_waits_for_its_hook() {
    let all = machines(WAITS);
    let wrong = wrong(&all, &[
        ("nobody_waits", "0opens 0on 0closes 0off 2done 2t0 2done 2t1 3t2 4end"),
        ("a_listener_that_waits", "0g1 0hears 0on 1heard 1told 2g7 2stuck 2end"),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Going back puts values back, and that is no change that a hook hears of.
#[test]
fn going_back_runs_no_hook() {
    for one in &machines(WAITS) {
        for vm in one.vms(Limits::default()) {
            let mut game = Game::new(vm);
            game.start("nobody_waits", &[], 1);
            let mut states = vec![];
            for _ in 0..5 {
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

/// An object that is there already gets a hook that is new, loses one that is gone and keeps its values without running any.
#[test]
fn a_reload_gives_an_object_its_new_hooks() {
    let before = WAITS.to_owned();
    let hook = "on change turns(old) { note($\"t{old}\"); }";
    let gone = before.replace(hook, "");
    assert_ne!(gone, before);
    let other = before.replace("note($\"t{old}\")", "note($\"T{old}\")");
    let start = "0opens 0on 0closes 0off";
    for (from, to, said) in [
        // What waits goes on as it was written then, and that knew of the hook. The assignment in the third tick is a new call.
        (&before, &gone, "2done 2t0 2done 2t1 4end"),
        // The other way round it knew of none.
        (&gone, &before, "2done 2done 3t2 4end"),
        (&before, &other, "2done 2t0 2done 2t1 3T2 4end"),
    ] {
        let resolved = hidl_compiler::resolve(&[Module { path: PATH, source: to }]);
        for one in &machines(from)[..2] {
            for vm in one.that_change() {
                let mut game = Game::new(vm);
                game.start("nobody_waits", &[], 1);
                game.vm.finish_tick().unwrap();
                let before = game.vm.shared_program().clone();
                let prepared = game.vm.prepare_reload(PATH, &resolved).unwrap();
                game.vm.apply_reload(prepared).unwrap();
                assert!(game.vm.catch_up_all(&before).unwrap().is_empty());
                assert_eq!(game.to_the_end(), format!("{start} {said}"), "{:?}", one.profile);
            }
        }
    }
}

/// A hook that can't reach its own variable needs nothing around it. Any other one is guarded against itself as before, also
/// where only something that it calls, holds or makes gets there.
#[test]
fn only_a_hook_that_may_reach_its_variable_is_guarded() {
    let class = |hook: &str| format!(
        "var told: int = 0;
        func far(lamp: Lamp) {{ lamp.level = 9; }}
        func near(n: int): int {{ told += n; return n; }}
        class Far(lamp: Lamp) {{ var done: int = start(lamp); }}
        func start(lamp: Lamp): int {{ lamp.level = 8; return 1; }}
        class Lamp {{ public: var level: int = 0; var at: vec2 = vec2(0, 0); var other: int = 0; var sum: int = 0; var most: int = 5; var held = near;
            on change other {{ this.level = 3; }}
            {hook}
            func dim() {{ this.level -= 1; }}
            func add(n: int) {{ this.sum += n; }}
        }}
        func play(rounds: int): int {{
            let lamp = Lamp();
            for i in 0..rounds {{ lamp.level = i * 10; lamp.at = vec2(i as float, 0); }}
            lamp.sum * 1000 + lamp.level + told
        }}"
    );
    for (hook, is_guarded) in [
        ("on change level(old) { this.sum += old; }", false),
        ("on change level(old) { this.add(old); near(old); }", false),
        ("on change level(old) { this.sum += max(old, this.most); }", false),
        ("on change level { let all = [1, 2].map(n => near(n)); this.sum += all.length; }", false),
        ("on change level { this.at.x = 1.0; }", false),
        ("on change level { this.level = 1; }", true),
        ("on change level { this.dim(); }", true),
        ("on change level { far(this); }", true),
        ("on change level { this.other += 1; }", true),
        ("on change level { Far(this); }", true),
        ("on change level { this.held(1); }", true),
        ("on change level { let all = [1, 2].map(this.held); this.sum += all.length; }", true),
        ("on change level { [1].any(n => { this.dim(); return true; }); }", true),
        ("on change at { this.at.x = 2.0; }", true),
    ] {
        let t = Tiers::of(lists::checked(&class(hook), Profile::Release)).with_math();
        let of = if hook.contains("change at") { "$hidl.change.at" } else { "$hidl.change.level" };
        let (_, function) = t.program.mir().functions.iter().find(|(_, f)| f.name == of).expect("the function of the hook");
        let guarded = function.insts.values().any(|inst| inst.op == hidl_compiler::mir::Op::TryEnter);
        assert_eq!(guarded, is_guarded, "{hook}");
        t.check(&[("play", vec![int(3)]), ("play", vec![int(40)])]);
    }
}

/// What stands around a hook is no detour by way of the interpreter.
#[test]
fn an_assignment_with_a_hook_stays_in_machine_code() {
    let source = "class Lamp { public: var level: int = 0; var warmth: float = 0; var is_on: bool = false; var next: Lamp? = null; var sum: int = 0;
        on change level(old) { this.sum += old; }
        on change warmth { this.sum += 1; }
        on change is_on(was) { if was { this.sum += 100; } }
        on change next { this.sum += 1000; }
    }
    func play(rounds: int): int {
        let lamp = Lamp();
        for i in 0..rounds { lamp.level = i; lamp.warmth = i as float; lamp.is_on = i % 2 == 0; lamp.next = i % 3 == 0 ? lamp : null; }
        lamp.sum
    }";
    let t = Tiers::of(lists::checked(source, Profile::Release));
    let hidden: Vec<_> = t.program.mir().functions.iter().filter(|(_, f)| f.name.starts_with("$hidl.change.")).collect();
    assert_eq!(hidden.len(), 4);
    for (id, function) in hidden {
        assert_eq!(t.jit.unsupported(id), None, "{}", function.name);
    }
    t.check(&[("play", vec![int(7)]), ("play", vec![int(60)])]);
}
