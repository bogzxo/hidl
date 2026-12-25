//! What the compiler makes of calls of the engine's functions, with a prelude as the gameplay host has it.
#![cfg(feature = "vm")]

use hidl_compiler::{Module, Profile, compile, resolve};
use hidl_runtime::{Value, Vm};

const PRELUDE: &str = r#"loose; var last: dynamic = null;
func play_sound(sound: dynamic, at: dynamic, volume: dynamic, pitch: dynamic, bus: dynamic) {
    last = $"{sound} {at} {volume} {pitch} {bus}";
}
class DebugView { public:
    func circle(at: dynamic, radius: dynamic, color: dynamic, time: dynamic) { last = $"{at} {radius} {color} {time}"; }
}
let debug = DebugView();
"#;

fn modules(script: &str) -> [Module<'_>; 2] {
    [Module { path: "horizon.hor", source: PRELUDE }, Module { path: "game.hor", source: script }]
}

/// What the prelude was told by `test` of the script.
fn told(script: &str) -> String {
    let modules = modules(script);
    let program = compile(&modules, Profile::Debug);
    assert!(program.error().is_none(), "{:?} {:?}", program.error(), resolve(&modules).errors);
    let mut vm = Vm::load(program).unwrap();
    let test = vm.program().lookup("game.hor", "test").unwrap();
    let Value::Text(text) = vm.call(test, &[]).unwrap() else { panic!("no text") };
    text.as_str().to_owned()
}

fn refused(script: &str) -> String {
    compile(&modules(script), Profile::Debug).error().expect("a mistake").to_string()
}

#[test]
fn a_sound_takes_what_it_is_given_by_name() {
    let play = |call: &str| {
        told(&format!(
            "import {{ play_sound, last }} from \"horizon.hor\";\nfunc test(): text {{ {call}; last }}"
        ))
    };
    assert_eq!(play("play_sound(\"coin.wav\")"), "coin.wav null null null null");
    assert_eq!(play("play_sound(\"coin.wav\", volume: 0.5)"), "coin.wav null 0.5 null null");
    assert_eq!(play("play_sound(\"coin.wav\", bus: \"music\", pitch: 2)"), "coin.wav null null 2 music");
}

#[test]
fn a_sound_needs_its_file() {
    let said = refused("import { play_sound } from \"horizon.hor\";\nfunc test() { play_sound(volume: 0.5); }");
    assert!(said.contains("needs `audio`"), "{said}");
}

#[test]
fn what_is_drawn_can_leave_out_its_color() {
    let modules = [
        Module { path: "horizon.hor", source: PRELUDE },
        Module {
            path: "game.hor",
            source: "import { debug, last } from \"horizon.hor\";\nfunc test(): text { debug.circle(1, 4, time: 2s); last }",
        },
    ];
    let mut vm = Vm::load(compile(&modules, Profile::Debug)).unwrap();
    let test = vm.program().lookup("game.hor", "test").unwrap();
    let Value::Text(text) = vm.call(test, &[]).unwrap() else { panic!("no text") };
    assert_eq!(text.as_str(), "1 4 null 2s");
}
