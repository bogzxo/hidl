//! What the editor knows about `change_scene`.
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
