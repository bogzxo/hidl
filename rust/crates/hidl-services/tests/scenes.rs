//! What the editor knows about `change_scene`, and about `spawn` with values.
use hidl_services::{Analysis, analysis::Position};

const PROJECT: &str =
    "project { name: \"Doors\", namespace: Doors, version: 1.0.0, typing: strict }";
const CAVE: &str = "namespace Doors;
behaviour Cave(door: text = \"start\", level: int = 1, place: vec2 = vec2(0, 0)) for scenes.cave { }
";

fn project(script: &str) -> Analysis {
    let mut app = Analysis::new();
    app.set_package_roots(&[""]).unwrap();
    for (path, text) in [
        ("project.hor", PROJECT),
        ("scripts/Cave.hor", CAVE),
        ("scripts/Game.hor", script),
        (
            "scenes/cave.scene.hor",
            "scene 2d\nentity Cave { Cave cave {} }\n",
        ),
        ("scenes/menu.scene.hor", "scene 2d\nentity Menu { }\n"),
    ] {
        app.set_file(path, text.to_owned()).unwrap();
    }
    app
}

/// What is wrong with `line` in a function of a file.
fn wrong(line: &str) -> Vec<String> {
    let app = project(&format!("namespace Doors;\nfunc go() {{ {line} }}\n"));
    let found = app.diagnostics("scripts/Game.hor").unwrap();
    found
        .into_iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

#[test]
fn a_scene_and_what_goes_along_are_checked() {
    for right in [
        "change_scene(scenes.cave);",
        "change_scene(scenes.cave, door: \"west\", level: 3, place: vec2(1, 2), fade: 0s);",
        "let levels = [scenes.cave, scenes.menu]; change_scene(levels[1], fade: 500ms);",
        "for level in [scenes.cave, scenes.menu] { change_scene(level); }",
    ] {
        assert_eq!(wrong(right), [""; 0], "{right}");
    }
    for (line, message) in [
        (
            "change_scene(scenes.cav);",
            "T019 The project has no scene 'cav'.",
        ),
        (
            "change_scene(scenes.cave, dor: \"x\");",
            "T010 The behaviour `for scenes.cave` has no parameter `dor`, only door, level, place.",
        ),
        (
            "change_scene(scenes.menu, level: 1);",
            "T010 Nothing in the scene takes `level`. Write a behaviour `for scenes.menu` with a parameter `level`.",
        ),
    ] {
        assert_eq!(wrong(line), [message], "{line}");
    }
}

#[test]
fn the_call_shows_what_the_scene_takes() {
    let line = "func go() { change_scene(scenes.cave, ); }";
    let app = project(&format!("namespace Doors;\n{line}\n"));
    let at = Position::new(1, line.find(", ").unwrap() + 2);
    let help = app.signature_help("scripts/Game.hor", at).unwrap().unwrap();
    assert_eq!(
        help.signatures[0].label,
        "change_scene(scene, door: text = \"start\", level: int = 1, place: vec2 = vec2(0, 0), fade)"
    );
}

const BOLT: &str = "namespace Doors;
behaviour Bolt(way: vec2, speed: float = 90) for prefabs.bolt { }
behaviour Glow(strength: float) { }
";

/// What is wrong in one file of a project with a bolt, whose prefab has `parts`, and a scene with `entities`.
fn wrong_with(parts: &str, entities: &str, line: &str, file: &str) -> Vec<String> {
    // Only a behaviour has `prefabs`.
    let mut app = project(&format!("namespace Doors;\nbehaviour Go {{ on ready {{ {line} }} }}\n"));
    for (path, text) in [
        ("scripts/Bolt.hor", BOLT.to_owned()),
        ("prefabs/bolt.prefab.hor", format!("prefab 2d\nentity Bolt {{ {parts} }}\n")),
        ("scenes/hall.scene.hor", format!("scene 2d\n{entities}\n")),
    ] {
        app.set_file(path, text).unwrap();
    }
    let found = app.diagnostics(file).unwrap();
    found.into_iter().map(|d| format!("{} {}", d.code, d.message)).collect()
}

#[test]
fn what_goes_along_with_spawn_is_checked() {
    let wrong = |parts: &str, line: &str| wrong_with(parts, "", line, "scripts/Game.hor");
    let plain = "Bolt bolt { }";
    for right in [
        "spawn(prefabs.bolt, at: vec2(0, 0), way: vec2(1, 0));",
        "spawn(prefabs.bolt, vec2(0, 0), way: vec2(1, 0), speed: 200);",
        "let which = [prefabs.bolt]; spawn(which[0], at: vec2(0, 0));",
    ] {
        assert_eq!(wrong(plain, right), [""; 0], "{right}");
    }
    let written = "Bolt bolt { way: (0, 1) }";
    assert_eq!(wrong(written, "spawn(prefabs.bolt, at: vec2(0, 0));"), [""; 0]);
    assert_eq!(
        wrong(plain, "spawn(prefabs.bolt, at: vec2(0, 0));"),
        ["T010 Bolt needs a value for `way`. Write `way: …` in this call or in the prefab."]
    );
    assert_eq!(
        wrong(plain, "spawn(prefabs.bolt, at: vec2(0, 0), way: vec2(1, 0), sped: 2);"),
        ["T010 The behaviour `for prefabs.bolt` has no parameter `sped`, only way, speed."]
    );
    assert_eq!(
        wrong("Glow glow { }", "spawn(prefabs.bolt, at: vec2(0, 0));"),
        ["T010 Glow in `prefabs.bolt` needs a value for `strength`. Write it in the prefab, or write the behaviour `for prefabs.bolt` to give it here."]
    );
}

#[test]
fn a_scene_says_which_values_are_missing() {
    let wrong = |parts: &str, entities: &str| wrong_with(parts, entities, "", "scenes/hall.scene.hor");
    let missing = "T010 Bolt needs a value for `way`.";
    for (parts, entities, found) in [
        ("Bolt bolt { }", "entity One : prefabs.bolt { at: (1, 2) }", vec![missing]),
        ("Bolt bolt { }", "entity One : prefabs.bolt { bolt.way: (1, 2) }", vec![]),
        ("Bolt bolt { way: (0, 1) }", "entity One : prefabs.bolt { }", vec![]),
        ("", "entity One { Bolt bolt { } }", vec![missing]),
        ("", "entity One { Bolt bolt { way: (0, 1) } }", vec![]),
        ("Bolt bolt { }", "entity One { entity Two : prefabs.bolt { } }", vec![missing]),
    ] {
        assert_eq!(wrong(parts, entities), found, "{parts} | {entities}");
    }
}

#[test]
fn spawn_shows_what_the_prefab_takes() {
    let line = "func go() { spawn(prefabs.bolt, ); }";
    let mut app = project(&format!("namespace Doors;\n{line}\n"));
    app.set_file("scripts/Bolt.hor", BOLT.to_owned()).unwrap();
    let at = Position::new(1, line.find(", ").unwrap() + 2);
    let help = app.signature_help("scripts/Game.hor", at).unwrap().unwrap();
    assert_eq!(help.signatures[0].label, "spawn(prefab, at, way: vec2, speed: float = 90)");
}
