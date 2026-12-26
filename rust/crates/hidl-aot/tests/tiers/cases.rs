//! Cases of enums in fields, globals and lists. All uses of a case without
//! payload share one object, and compiled code reads and writes cases in place.
//! What a script and a host see is the same on every tier, over collections,
//! checkpoints and a reload.
use super::*;
use hidl_runtime::Handle;
use std::fmt::Write as _;

const FIGHT: &str = r#"
enum Mood { Idle, Chase, Attack, Flee }
union Effect {
    none,
    burn(turns: int, damage: int),
    stun(turns: int),
    push(by: vec2, lift: vec3),
    mark(on: bool, much: f32, far: f64),
    calm,
    spin(to: quat)
}
class Fighter(luck: int) { public:
    var health: int = 100 + luck;
    var mood: Mood = Mood.Idle;
    var effect: Effect = Effect.none;
    var last: Effect = null;
    var place: vec3 = vec3(0.0, 0.0, 0.0);
    func suffer(): int {
        last = effect;
        match effect {
            burn(turns, damage) => {
                health -= damage;
                effect = turns > 1 ? Effect.burn(turns - 1, damage) : Effect.none;
                1
            },
            stun(turns) => { effect = turns > 1 ? Effect.stun(turns - 1) : Effect.calm; 2 },
            push(by, lift) => { place = place + lift + vec3(by.x, by.y, 0.0); effect = Effect.none; 3 },
            mark(on, much, far) => {
                if (on) { health += (much as f64 * far) as int; effect = Effect.mark(false, much, far); }
                else { effect = last; health -= 1; if (health % 3 == 0) { effect = Effect.none; } }
                4
            },
            spin(to) => { place = to * place; effect = Effect.stun(2); 5 },
            _ => 0
        }
    }
    func feel(): int {
        match mood {
            Mood.Idle => { if (health % 2 == 0) { mood = Mood.Chase; } 1 },
            Mood.Chase => { mood = health % 5 == 0 ? Mood.Attack : Mood.Idle; 2 },
            Mood.Attack => { mood = Mood.Flee; health -= 7; 3 },
            Mood.Flee => { if (health < 60) { health = 111; } mood = Mood.Idle; 4 },
        }
    }
}
var weather: Effect = Effect.none;
var tone: Mood = Mood.Idle;
func fighters(n: int): list<Fighter> {
    let all: list<Fighter> = [];
    for (i in 0..n) { all.push(Fighter(i)); }
    all
}
func strike(seed: int): Effect {
    let kind = seed % 7;
    if (kind == 0) { return Effect.none; }
    if (kind == 1) { return Effect.burn(3, 4 + seed % 3); }
    if (kind == 2) { return Effect.stun(2); }
    if (kind == 3) { return Effect.push(vec2(1.5, seed as f32), vec3(0.5, 0.25, -1.0)); }
    if (kind == 4) { return Effect.mark(seed % 2 == 0, 1.5, 2.25); }
    if (kind == 5) { return Effect.spin(quat(0.0, 0.0, 1.0, 0.0)); }
    Effect.calm
}
func fight(all: list<Fighter>, rounds: int): int {
    var sum: int = 0;
    for (round in 0..rounds) {
        for (i in 0..all.length) {
            let one = all[i];
            sum = (sum * 7 + one.suffer() * 5 + one.feel()) % 1000003;
            if ((i + round) % 4 == 0) { one.effect = strike(sum); }
            if ((i + round) % 9 == 0) { weather = one.effect; tone = one.mood; }
            if ((i + round) % 11 == 0) { one.effect = weather; one.mood = tone; one.last = null; }
            if (one.last == one.effect) { sum += 1; }
            sum += one.health;
        }
    }
    sum
}
func shown(): list<dynamic> => [weather, tone];
"#;

/// A value and all below it. An object that was there already is told by its
/// number, so two graphs are the same only if they share the same objects.
fn graph(vm: &Vm, value: &Value, seen: &mut Vec<Handle<hidl_runtime::Object>>, out: &mut String) {
    match value {
        Value::Object(h) => {
            if let Some(at) = seen.iter().position(|s| s == h) {
                let _ = write!(out, "&{at} ");
                return;
            }
            let fields = vm.heap().object(*h).unwrap();
            // A case is what it holds. Compiled code may copy one.
            if fields.shape().is_none() {
                seen.push(*h);
            }
            let _ = write!(out, "{:?}{:?}(", fields.shape(), fields.variant_tag());
            for (name, value) in fields
                .iter()
                .filter(|(_, v)| !matches!(v, Value::Closure(_)))
            {
                let _ = write!(out, "{name:?} ");
                graph(vm, value, seen, out);
            }
            out.push(')');
        }
        Value::List(h) => vm
            .heap()
            .list(*h)
            .unwrap()
            .iter()
            .for_each(|v| graph(vm, v, seen, out)),
        plain => {
            let _ = write!(out, "{} ", show(vm, plain));
        }
    }
}
fn run(vm: &mut Vm, name: &str, args: &[Value]) -> Value {
    let id = vm.program().lookup(PATH, name).unwrap();
    let v = vm.call(id, args).unwrap();
    assert!(vm.fault().is_none(), "{name}: {:?}", vm.fault());
    v
}
/// The fighters live in a list of the script, so that a checkpoint has them.
fn source() -> String {
    format!(
        "{FIGHT}\nvar team: list<Fighter> = [];\nfunc gather(n: int) {{ team = fighters(n); }}\nfunc round(n: int): int => fight(team, n);\nfunc everyone(): list<Fighter> => team;\n"
    )
}
fn state(vm: &mut Vm, out: &mut String) {
    let (all, shown) = (run(vm, "everyone", &[]), run(vm, "shown", &[]));
    let mut seen = Vec::new();
    graph(vm, &all, &mut seen, out);
    graph(vm, &shown, &mut seen, out);
}

/// [`play`] has to give `expected`. Shows the first place that differs.
fn same(played: &[String], expected: &[String], what: &str) {
    for (tick, (is, was)) in played.iter().zip(expected).enumerate() {
        if let Some(at) = is.bytes().zip(was.bytes()).position(|(a, b)| a != b) {
            let part = |s: &str| {
                String::from_utf8_lossy(
                    &s.as_bytes()[at.saturating_sub(300)..(at + 80).min(s.len())],
                )
                .into_owned()
            };
            panic!("{what}, tick {tick}:\n{}\n\n{}", part(is), part(was));
        }
    }
    assert_eq!(played, expected, "{what}");
}

/// Ticks with a collection after each, and all of it again from the middle.
fn play(vm: &mut Vm) -> Vec<String> {
    vm.heap_mut().set_gc_interval(1.try_into().unwrap());
    run(vm, "gather", &[Value::Int(9)]);
    let mut ticks = Vec::new();
    let mut kept = Vec::new();
    let tick = |vm: &mut Vm| {
        let sum = run(vm, "round", &[Value::Int(3)]);
        let mut out = show(vm, &sum);
        state(vm, &mut out);
        vm.finish_tick().unwrap();
        out
    };
    for _ in 0..40 {
        ticks.push(tick(vm));
        kept.push(vm.checkpoint().unwrap());
    }
    for back_to in [30, 11, 0] {
        vm.restore(&kept[back_to]).unwrap();
        for (at, was) in ticks.iter().enumerate().skip(back_to + 1) {
            assert_eq!(&tick(vm), was, "tick {at} after a step back to {back_to}");
        }
    }
    ticks
}

#[test]
fn cases_are_the_same_on_every_tier() {
    let source = source();
    let t = Tiers::in_profiles(|profile| lists::checked(&source, profile));
    for name in ["fight", "strike"] {
        assert_eq!(
            t.jit.unsupported(t.program.lookup(PATH, name).unwrap()),
            None,
            "{name}"
        );
    }
    let expected = play(&mut t.vm());
    assert!(expected.windows(2).all(|two| two[0] != two[1]));
    let mut vm = t.vm();
    assert!(t.jit.install(&mut vm));
    same(&play(&mut vm), &expected, "T1");
    let mut vm = t.image_vm();
    assert!(t.image.install(&mut vm));
    same(&play(&mut vm), &expected, "T2-S");
    for t in &t.development {
        let mut vms = t.vms(Default::default());
        let [vm, jit, image, counting] = vms.each_mut().map(play);
        same(&jit, &vm, &format!("T1 {:?}", t.profile));
        same(&image, &vm, &format!("T2-S {:?}", t.profile));
        same(&counting, &vm, &format!("T1 counting {:?}", t.profile));
    }
}

#[test]
fn a_case_without_payload_is_one_object() {
    let mut vm = Vm::load(lists::checked(&source(), Profile::Dev)).unwrap();
    run(&mut vm, "gather", &[Value::Int(50)]);
    let all = run(&mut vm, "everyone", &[]);
    let Value::List(all) = all else { panic!() };
    let moods: Vec<_> = vm
        .heap()
        .list(all)
        .unwrap()
        .iter()
        .map(|fighter| {
            let Value::Object(h) = fighter else { panic!() };
            let fields = vm.heap().object(*h).unwrap();
            (fields.get("mood").cloned(), fields.get("effect").cloned())
        })
        .collect();
    assert!(moods.windows(2).all(|two| two[0] == two[1]));
    // It outlives a collection that finds it nowhere.
    vm.heap_mut().set_gc_interval(1.try_into().unwrap());
    run(&mut vm, "gather", &[Value::Int(0)]);
    vm.finish_tick().unwrap();
    run(&mut vm, "gather", &[Value::Int(2)]);
    let Value::List(all) = run(&mut vm, "everyone", &[]) else {
        panic!()
    };
    let Value::Object(h) = vm.heap().list(all).unwrap()[1] else {
        panic!()
    };
    let fields = vm.heap().object(h).unwrap();
    assert_eq!(
        moods[0],
        (fields.get("mood").cloned(), fields.get("effect").cloned())
    );
}

/// The numbers of the cases move with a reload, and what holds one keeps it.
#[test]
fn a_reload_moves_the_cases() {
    let source = source();
    let changed = source
        .replace(
            "enum Mood { Idle,",
            "enum Weapon { Sword, Bow }\nenum Mood { Idle,",
        )
        .replace("    none,\n", "    calm,\n    none,\n")
        .replace("    calm,\n    spin", "    spin");
    let resolved = hidl_compiler::resolve(&[Module {
        path: PATH,
        source: changed.as_str(),
    }]);
    let scenario = |native: bool| {
        let program = Rc::new(lists::checked(&source, Profile::Dev));
        let mut vm = Vm::from_shared(program, Default::default()).unwrap();
        vm.heap_mut().set_gc_interval(1.try_into().unwrap());
        let mut out = String::new();
        run(&mut vm, "gather", &[Value::Int(9)]);
        for part in 0..2 {
            let jit = JitModule::compile(Rc::new((**vm.shared_program()).clone())).unwrap();
            assert!(!native || jit.install(&mut vm));
            for _ in 0..6 {
                let v = run(&mut vm, "round", &[Value::Int(3)]);
                out.push_str(&show(&vm, &v));
                state(&mut vm, &mut out);
                vm.finish_tick().unwrap();
            }
            if part == 0 {
                let prepared = vm.prepare_reload(PATH, &resolved).unwrap();
                vm.apply_reload(prepared).unwrap();
            }
        }
        out
    };
    assert_eq!(scenario(true), scenario(false));
}

const SIGNS: &str = r#"
enum Way { Up, Down, Left }
class Signs { public:
    var known: map<text, Way>? = null;
    func learn(): int {
        known = { door: Up, stairs: Down };
        known["window"] = Left;
        known.length
    }
    func shut(): bool => known != null && known["window"] == Left;
}
let first: map<text, Way> = { door: Down };
func start(quick: bool): map<text, Way> => quick ? { door: Up } : first;
func at(which: int): int {
    let names: list<text> = ["door", "stairs", "roof"];
    let name = names[which];
    let ways: map<text, Way> = { door: Up, stairs: Down };
    if ways[name] == Up { return 1; }
    match ways[name] { Down => 2, Left => 3, _ => 4 }
}
func turned(): bool {
    let ways = start(true);
    ways["door"] = Down;
    ways["door"] == Down && ways["door"] != Up
}
func taken(): bool {
    let ways: map<text, Way> = { door: Up };
    let gone = ways.remove("door");
    gone == Up && ways.length == 0
}
func learned(): bool {
    let signs = Signs();
    signs.learn() == 3 && signs.shut()
}
func wrong(what: dynamic): int {
    let ways: map<text, Way> = {};
    ways["door"] = what;
    ways.length
}
"#;

#[test]
fn a_map_has_cases_by_their_name_alone_as_a_list_has() {
    // In `loose` a map in a field takes anything, so nothing says there what a bare name is.
    let tiers = Tiers::in_profiles(|profile| lists::checked(SIGNS, profile));
    let seen = tiers.check(&[
        ("at", vec![int(0)]),
        ("at", vec![int(1)]),
        ("at", vec![int(2)]),
        ("turned", vec![]),
        ("taken", vec![]),
        ("learned", vec![]),
        ("wrong", vec![int(3)]),
    ]);
    let shown: Vec<_> = seen.iter().map(|(result, _)| format!("{result:?}")).collect();
    let right = ["Int(1)", "Int(2)", "Int(4)", "Bool(true)", "Bool(true)", "Bool(true)"];
    for (shown, right) in shown.iter().zip(right) {
        assert!(shown.contains(right), "{shown:?}");
    }
    assert!(shown[6].contains("Boundary"), "{shown:?}");
}
