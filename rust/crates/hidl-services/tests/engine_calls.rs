//! Every function of the engine's tables is called once with only what it must have and once with everything. The project's
//! check has to take that, and the compiler too, with a prelude as the engine has it. `spawn`, `change_scene` and `tween`
//! were once refused although they were written as the guide says.
use hidl_compiler::{
    Module, Profile, TypingMode,
    gameplay::{
        WorldSchema,
        schema::{D2, D3, MemberKind, ONLY_IN_TESTS, every_call, every_part, host_names},
    },
};
use hidl_services::{Analysis, analysis::Diagnostic};

/// The functions that the engine's own script gives the others. The types there are what the compiler sees, so all
/// of them take everything and leave nothing out, as in `prelude.hor` of the engine.
const PRELUDE: &str = "loose;
func spawn(prefab: dynamic, at: dynamic, values: dynamic): dynamic { null }
func destroy(target: dynamic) { }
func play_sound(sound: dynamic, at: dynamic, volume: dynamic, pitch: dynamic, bus: dynamic) { }
func tween(target: dynamic, field: text, to: dynamic, time: dynamic, ease: dynamic): dynamic { return all(); }
func quit() { }
func change_scene(scene: dynamic, values: dynamic, fade: dynamic) { }
func save(name: text, value: dynamic) { }
func load(name: text): dynamic { null }
var scenes: dynamic = null;
var pipeline: dynamic = null;
";
const NAMES: &str = "import { spawn, destroy, play_sound, tween, quit, change_scene, save, load, scenes, pipeline } from \"../horizon.hor\"; ";

const MODES: [(TypingMode, &str); 3] =
    [(TypingMode::Loose, "loose"), (TypingMode::Checked, "checked"), (TypingMode::Strict, "strict")];

#[test]
fn the_check_takes_every_function_of_the_engine() {
    for is_3d in [false, true] {
        for (_, typing) in MODES {
            let mut app = Analysis::new();
            app.set_package_roots(&[""]).unwrap();
            app.set_asset_file("assets/tone.wav", true).unwrap();
            let world = if is_3d { "3d" } else { "2d" };
            let project = format!(
                "project {{ name: \"Calls\", namespace: Calls, version: 1.0.0, typing: {typing}, layers: [ground], tags: [coin] }}"
            );
            for (path, text) in [
                ("project.hor", project),
                ("scripts/Calls.hor", every_call(is_3d)),
                ("scenes/main.scene.hor", every_part(is_3d)),
                ("scenes/cave.scene.hor", format!("scene {world}\nentity Hall {{ Hall hall {{}} }}\n")),
                ("prefabs/cave.prefab.hor", format!("prefab {world}\nentity Cave {{ Cave cave {{}} }}\n")),
                ("environments/cave.environment.hor", "environment Cave { fog: { density: 0.1 } }\n".into()),
                ("clothes/jacket.garment.hor", "let garment = { slot: \"outer\", model: \"clothes/jacket.glb\" };\n".into()),
            ] {
                app.set_file(path, text).unwrap();
            }
            for path in ["project.hor", "scripts/Calls.hor", "scenes/main.scene.hor"] {
                let text = app.text(path).unwrap();
                let found = app.diagnostics(path).unwrap().iter().filter(|found| found.severity.is_error());
                let line = |found: &Diagnostic| text.lines().nth(found.location.range.start.line as usize).unwrap_or("").trim();
                let found: Vec<_> = found.map(|found| (line(found), &found.message)).collect();
                assert!(found.is_empty(), "{world} {typing} {path}\n{found:#?}");
            }
        }
    }
}

#[test]
fn the_compiler_takes_every_function_of_the_engine() {
    for is_3d in [false, true] {
        let script = every_call(is_3d).replacen("namespace Calls;", &format!("namespace Calls; {NAMES}"), 1);
        let modules = [
            Module { path: "horizon.hor", source: PRELUDE },
            Module { path: "scripts/Calls.hor", source: &script },
        ];
        // The engine answers these itself, without a script of its own between.
        let physics: &[&str] = match is_3d {
            true => &["physics3d.raycast", "physics3d.sweep_sphere", "physics3d.sweep_capsule", "physics3d.overlap"],
            false => &["physics2d.raycast", "physics2d.overlap"],
        };
        let resolution = hidl_compiler::resolve_with_effects(&modules, &[host_names(is_3d), physics].concat());
        assert!(resolution.errors.is_empty(), "{:#?}", resolution.errors);
        for (mode, typing) in MODES {
            let made = hidl_compiler::bytecode::compile_gameplay_with(&resolution, Profile::Dev, &WorldSchema::default(), mode);
            if let Err(error) = made {
                panic!("{typing}, 3D {is_3d}\n{}", error.lines(&resolution).join("\n"));
            }
        }
    }
}

/// So that nothing in the tables is left out of the two tests above.
#[test]
fn no_function_is_forgotten() {
    for (engine, is_3d) in [(&D2, false), (&D3, true)] {
        let script = every_call(is_3d);
        let members = engine.usable().map(|c| c.members).chain(engine.roots.iter().map(|r| r.members));
        let methods = members.chain([engine.functions]).flatten().filter(|member| member.kind == MemberKind::Method);
        // What only a test may call is in `scene_tests.rs`.
        for method in methods.filter(|method| !ONLY_IN_TESTS.contains(&method.name)) {
            let calls = script.matches(&format!("{}(", method.name)).count();
            assert!(calls >= 1 + usize::from(!method.params.is_empty()), "{} is called {calls} times", method.name);
        }
        // Nobody could call one of these without the thing it belongs to.
        let shapes = engine.shapes.iter().filter(|shape| engine.root("me").is_none_or(|me| !std::ptr::eq(me.members, shape.members)));
        let loose: Vec<_> = shapes.filter(|s| s.members.iter().any(|m| m.kind == MemberKind::Method)).map(|s| s.name).collect();
        assert!(loose.is_empty(), "`every_call` doesn't call the functions of {loose:?} yet");
    }
}
