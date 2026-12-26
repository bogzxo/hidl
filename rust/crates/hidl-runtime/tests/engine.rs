//! What the compiler makes of calls of the engine's functions, with a prelude as the gameplay host has it.
#![cfg(feature = "vm")]

use hidl_compiler::{Module, Profile, TypingMode, compile, resolve};
use hidl_runtime::{Value, Vm};

const PRELUDE: &str = r#"loose; var last: dynamic = null;
func play_sound(sound: dynamic, at: dynamic, volume: dynamic, pitch: dynamic, bus: dynamic) {
    last = $"{sound} {at} {volume} {pitch} {bus}";
}
class DebugView { public:
    func circle(at: dynamic, radius: dynamic, color: dynamic, time: dynamic) { last = $"{at} {radius} {color} {time}"; }
}
let debug = DebugView();
func tween(target: dynamic, field: text, to: dynamic, time: dynamic, ease: dynamic): dynamic {
    last = $"{target.speed} {field} {to} {time} {ease}";
    all()
}
func spawn(prefab: dynamic, at: dynamic, values: dynamic): dynamic { last = $"{prefab} {at} {values}"; null }
func change_scene(scene: dynamic, values: dynamic, fade: dynamic) { last = $"{scene} {values} {fade}"; }
"#;

fn modules(script: &str) -> [Module<'_>; 2] {
    [
        Module {
            path: "horizon.hor",
            source: PRELUDE,
        },
        Module {
            path: "game.hor",
            source: script,
        },
    ]
}

/// What the prelude was told by `test` of the script.
fn told(script: &str) -> String {
    let modules = modules(script);
    let program = compile(&modules, Profile::Debug);
    assert!(
        program.error().is_none(),
        "{:?} {:?}",
        program.error(),
        resolve(&modules).errors
    );
    let mut vm = Vm::load(program).unwrap();
    let test = vm.program().lookup("game.hor", "test").unwrap();
    let Value::Text(text) = vm.call(test, &[]).unwrap() else {
        panic!("no text")
    };
    text.as_str().to_owned()
}

fn refused(script: &str) -> String {
    let program = compile(&modules(script), Profile::Debug);
    let problems = program.error().expect("a mistake").problems();
    problems.into_iter().map(|(_, why)| why).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_sound_takes_what_it_is_given_by_name() {
    let play = |call: &str| {
        told(&format!(
            "import {{ play_sound, last }} from \"horizon.hor\";\nfunc test(): text {{ {call}; last }}"
        ))
    };
    assert_eq!(
        play("play_sound(\"coin.wav\")"),
        "coin.wav null null null null"
    );
    assert_eq!(
        play("play_sound(\"coin.wav\", volume: 0.5)"),
        "coin.wav null 0.5 null null"
    );
    assert_eq!(
        play("play_sound(\"coin.wav\", bus: \"music\", pitch: 2)"),
        "coin.wav null null 2 music"
    );
}

/// The functions of the prelude take more than a call has to give. The compiler adds the rest.
#[test]
fn strict_scripts_leave_out_what_the_compiler_gives() {
    let script = "
import { change_scene, debug, play_sound, spawn, tween } from \"horizon.hor\";
class Mover { public: var speed: f32 = 3; }
let mover = Mover();
func test(coin: dynamic) {
    spawn(coin, at: vec2(0, 0));
    change_scene(coin);
    play_sound(\"coin.wav\", volume: 0.5);
    debug.circle(vec2(1, 2), 4);
    tween(mover.speed, to: 8, time: 1s);
}
";
    let modules = modules(script);
    let resolution = resolve(&modules);
    assert!(resolution.errors.is_empty(), "{:?}", resolution.errors);
    let said = hidl_compiler::types::all_errors(&resolution, Some(TypingMode::Strict));
    let said: Vec<_> = said.iter().filter(|said| said.severity.is_error()).map(|said| &said.message).collect();
    assert!(said.is_empty(), "{said:?}");
    let program = hidl_compiler::compile_report(&modules, Profile::Debug, TypingMode::Strict).program;
    assert!(program.is_some_and(|program| program.error().is_none()));
}

#[test]
fn a_sound_needs_its_file() {
    let said = refused(
        "import { play_sound } from \"horizon.hor\";\nfunc test() { play_sound(volume: 0.5); }",
    );
    assert!(said.contains("needs `audio`"), "{said}");
}

#[test]
fn what_is_drawn_can_leave_out_its_color() {
    let modules = [
        Module {
            path: "horizon.hor",
            source: PRELUDE,
        },
        Module {
            path: "game.hor",
            source: "import { debug, last } from \"horizon.hor\";\nfunc test(): text { debug.circle(1, 4, time: 2s); last }",
        },
    ];
    let mut vm = Vm::load(compile(&modules, Profile::Debug)).unwrap();
    let test = vm.program().lookup("game.hor", "test").unwrap();
    let Value::Text(text) = vm.call(test, &[]).unwrap() else {
        panic!("no text")
    };
    assert_eq!(text.as_str(), "1 4 null 2000ms");
    let said = refused("import { debug } from \"horizon.hor\";\nfunc test() { debug.circle(1); }");
    assert!(said.contains("needs `radius`"), "{said}");
}

const MOVER: &str = "import { tween, last } from \"horizon.hor\";
class Mover { public:
    var speed: f32 = 3;
    var place: vec2 = vec2(1, 2);
    var name = \"a\";
    var is_open = false;
    let most: f32 = 4;
    func half(): f32 => this.speed / 2;
    func go() { tween(speed, to: 8, time: 1s, ease: \"out_sine\"); }
}
let mover = Mover();
func next(): Mover { mover.speed += 1; return mover; }
";

/// What the engine makes of a component has its entity with it, and a struct has no such thing.
#[test]
fn a_component_with_a_type_still_knows_its_entity() {
    let script = |ty: &str| {
        format!(
            "component Health {{ max: int = 3, current: int = 2 }} struct Wound {{ max: int = 3, current: int = 2 }}
            func live(): dynamic => new {{ current: 1, entity: \"Hero\" }};
            func test(): text {{ let own: {ty} = live(); let any: dynamic = own; $\"{{own.current}} {{own.max}} {{any.entity}}\" }}"
        )
    };
    assert_eq!(told(&script("Health")), "1 3 Hero");
    let wound = script("Wound");
    let mut vm = Vm::load(compile(&modules(&wound), Profile::Debug)).unwrap();
    let test = vm.program().lookup("game.hor", "test").unwrap();
    let _ = vm.call(test, &[]);
    let fault = vm.fault().expect("a struct has no entity").reason.to_string();
    assert!(fault.contains("which has no field 'entity'"), "{fault}");
}

#[test]
fn a_tween_gets_the_object_and_the_name_of_the_field() {
    let tell = |call: &str| told(&format!("{MOVER}func test(): text {{ {call}; last }}"));
    assert_eq!(
        tell("tween(mover.speed, to: 8, time: 300ms)"),
        "3 speed 8 300ms null"
    );
    assert_eq!(
        tell("tween(mover.place, time: 2s, to: mover.place + vec2(1, 0))"),
        "3 place vec2(2, 2) 2000ms null"
    );
    assert_eq!(tell("mover.go()"), "3 speed 8 1000ms out_sine");
    // What stands in front of the field is worked out once.
    assert_eq!(
        tell("tween(next().speed, to: 8, time: 1s)"),
        "4 speed 8 1000ms null"
    );
}

#[test]
fn a_tween_moves_whole_fields_only() {
    for (call, says) in [
        (
            "let own = 1; tween(own, to: 2, time: 1s)",
            "`own` is a name of its own",
        ),
        (
            "tween(mover.half(), to: 2, time: 1s)",
            "`mover.half()` is what a call gives",
        ),
        (
            "tween(mover.place.x, to: 2, time: 1s)",
            "Write `tween(mover.place, to: …",
        ),
        (
            "tween(mover.name, to: \"b\", time: 1s)",
            "holds nothing that has values in between",
        ),
        (
            "tween(mover.is_open, to: true, time: 1s)",
            "holds nothing that has values in between",
        ),
        (
            "tween(mover.most, to: 2, time: 1s)",
            "'most' can only be read",
        ),
        (
            "tween(mover.speed, 2, time: 1s)",
            "Say which value it is, as in `to: place`",
        ),
        ("tween(mover.speed, to: 2)", "`tween` needs `time`"),
        (
            "tween(mover.speed, to: 2, time: 3)",
            "'time' is a time, such as `300ms`",
        ),
        (
            "tween(mover.speed, to: 2, time: 1s, delay: 1s)",
            "`tween` has no `delay`",
        ),
        ("tween(to: 2, time: 1s)", "Say first which field moves"),
    ] {
        let said = refused(&format!("{MOVER}func test() {{ {call}; }}"));
        assert!(said.contains(says), "{call} {said}");
    }
}
