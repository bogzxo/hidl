//! What the editor knows about `change_scene`, and about `spawn` with values.
use hidl_services::{Analysis, analysis::{Position, Severity}};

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
            "T019 Scene 'cav' not found in the project.",
        ),
        (
            "change_scene(scenes.cave, dor: \"x\");",
            "T010 The behaviour `for scenes.cave` has no parameter `dor`. Available: door, level, place.",
        ),
        (
            "change_scene(scenes.menu, level: 1);",
            "T010 Nothing in the scene has a parameter `level`. Declare a behaviour `for scenes.menu` with it.",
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
        ["T010 Bolt requires a value for `way`. Add `way: …` to this call or to the prefab."]
    );
    assert_eq!(
        wrong(plain, "spawn(prefabs.bolt, at: vec2(0, 0), way: vec2(1, 0), sped: 2);"),
        ["T010 The behaviour `for prefabs.bolt` has no parameter `sped`. Available: way, speed."]
    );
    assert_eq!(
        wrong("Glow glow { }", "spawn(prefabs.bolt, at: vec2(0, 0));"),
        ["T010 Glow in `prefabs.bolt` requires a value for `strength`. Set it in the prefab, or declare the behaviour `for prefabs.bolt` to pass it here."]
    );
}

#[test]
fn a_scene_says_which_values_are_missing() {
    let wrong = |parts: &str, entities: &str| wrong_with(parts, entities, "", "scenes/hall.scene.hor");
    let missing = "T010 Bolt requires a value for `way`.";
    for (parts, entities, found) in [
        ("Bolt bolt { }", "entity One : prefabs.bolt { position: (1, 2) }", vec![missing]),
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

#[test]
fn a_scene_lacks_a_marker_that_its_kind_asks_for() {
    let kinds = "namespace Doors;\nenum Side { red, blue }\n\
                 @marker(icon: person, color: 0x5AA9E6) @needs(each: side) component Start { side: Side = red }\n";
    let warns = |prefab: &str, entities: &str| {
        let mut app = project("namespace Doors;\n");
        for (path, text) in [
            ("scripts/Kinds.hor", kinds.to_owned()),
            ("prefabs/gate.prefab.hor", format!("prefab 2d\nentity Gate {{ {prefab} }}\n")),
            ("scenes/hall.scene.hor", format!("scene 2d\n{entities}\n")),
        ] {
            app.set_file(path, text).unwrap();
        }
        let of_prefab = app.diagnostics("prefabs/gate.prefab.hor").unwrap();
        assert!(of_prefab.is_empty(), "a prefab lacks nothing: {of_prefab:?}");
        let found = app.diagnostics("scenes/hall.scene.hor").unwrap();
        assert!(found.iter().all(|found| found.severity == Severity::Warning), "{found:?}");
        found.into_iter().map(|found| format!("{} {}", found.code, found.message)).collect::<Vec<_>>()
    };
    let no = |side: &str| vec![format!("W011 Missing Start with side {side}. `@needs` of Start requires one of each.")];
    let start = "Start start { }";
    for (prefab, entities, found) in [
        ("", "", vec![]),
        ("", "entity One { Start start { } }", no("blue")),
        ("", "entity One { Start start { side: blue } }", no("red")),
        ("", "entity One { Start start { } }\nentity Two { Start start { side: blue, } }", vec![]),
        (start, "entity One : prefabs.gate { }", no("blue")),
        (start, "entity One : prefabs.gate { }\nentity Two : prefabs.gate { start.side: blue }", vec![]),
        ("Start start { side: blue }", "entity One : prefabs.gate { }\nentity Two { Start start { } }", vec![]),
        ("entity Inner { Start start { } }", "entity One : prefabs.gate { Inner.start.side: blue }", no("red")),
        (start, "entity One : prefabs.gate { remove start }", vec![]),
    ] {
        assert_eq!(warns(prefab, entities), found, "{prefab} / {entities}");
    }
}

/// What keeps a prefab from being a biome is told where a landscape names it.
#[test]
fn the_biome_of_a_landscape_is_looked_through() {
    const FOREST: &str = "prefabs/forest.prefab.hor";
    let mut app = hidl_services::Analysis::new();
    let mut told = |biome: &str, scene: &str| -> Vec<String> {
        app.set_file(FOREST, biome.to_owned()).unwrap();
        app.set_file("scenes/Main.scene.hor", format!("scene 3d\n{scene}\n")).unwrap();
        app.diagnostics("scenes/Main.scene.hor").unwrap().iter().map(|one| one.message.clone()).collect()
    };
    let land = "entity Land { Landscape3D land { biome: \"prefabs/forest.prefab.hor\" } }";
    let ground = "entity Ground { PrototypeBlock3D block {}, Terrain3D ground {} }";
    let tree = "Mesh3D mesh { asset: \"a.glb\" }";
    let wood = format!("entity Wood {{ TreeStand3D stand {{}}, entity A {{ {tree} }} }}");
    let biome = |inside: &str| format!("prefab 3d\nentity Forest {{ {inside} }}\n");

    // Stands can have different numbers of trees, and a biome several flowers.
    let more = format!("entity Bank {{ TreeStand3D stand {{ habitat: bank }}, entity A {{ {tree} }} entity B {{ {tree} }} }}");
    let flowers = format!("entity A {{ GroundCover3D cover {{ kind: flower }}, {tree} }} entity B {{ GroundCover3D cover {{ kind: flower }}, {tree} }}");
    assert_eq!(told(&biome(&format!("{ground} {wood} {more} {flowers}")), land), [""; 0]);

    let ferns = flowers.replace("flower", "fern");
    for (inside, says) in [
        (format!("{ground} {more}"), "'prefabs/forest.prefab.hor' has no `TreeStand3D` with `habitat: mixed`. A biome requires one."),
        (wood.clone(), "'prefabs/forest.prefab.hor' has no `Terrain3D` for the ground. A biome requires one."),
        (format!("{ground} {wood} entity Bare {{ TreeStand3D stand {{ habitat: edge }} }}"), "The stand 'Bare' in 'prefabs/forest.prefab.hor' has no trees. Add entities with a `Mesh3D` below it."),
        (format!("{ground} {wood} {ferns}"), "'A' and 'B' in 'prefabs/forest.prefab.hor' both have a `GroundCover3D` with `kind: fern`. A biome can have only one."),
    ] {
        assert_eq!(told(&biome(&inside), land), [says], "{inside}");
        assert_eq!(told(&biome(&inside), &land.replace("land {", "land { enabled: false,")), [""; 0], "{inside}");
    }
    let nested = "entity Outer { entity Land { Landscape3D land { biome: \"scenes/Main.scene.hor\" } } }";
    assert_eq!(told(&biome(""), nested), ["'scenes/Main.scene.hor' isn't a 3D prefab. A `Landscape3D` requires one."]);
}

/// A word that isn't a habitat or a kind is found as in all other components.
#[test]
fn a_misspelled_habitat_or_kind_is_found() {
    let mut app = hidl_services::Analysis::new();
    for (wrong, word) in [("TreeStand3D stand { habitat: bnak }", "bnak"), ("GroundCover3D cover { kind: ferm }, Mesh3D mesh { asset: \"a.glb\" }", "ferm")] {
        app.set_file("prefabs/a.prefab.hor", format!("prefab 3d\nentity A {{ {wrong} }}\n")).unwrap();
        let found: Vec<_> = app.diagnostics("prefabs/a.prefab.hor").unwrap().iter().map(|one| one.message.clone()).collect();
        assert!(found.len() == 1 && found[0].contains(word), "{found:?}");
    }
}

/// The names of an area are known where it is used, as in the engine.
#[test]
fn an_area_has_the_entities_of_its_scene() {
    let mut app = hidl_services::Analysis::new();
    let main = "scenes/Main.scene.hor";
    app.set_file("scenes/Harbor.scene.hor", "scene 3d\nentity Eye { Camera3D camera {} }\nentity Crane { PrototypeBlock3D block {} }\n").unwrap();
    app.set_file("scenes/Flat.scene.hor", "scene 2d\nentity A {}\n").unwrap();
    app.set_file(main, "scene 3d\nentity Harbor { Area3D area { scene: \"scenes/Harbor.scene.hor\" } }\nentity Gate { Gate gate {} }\n").unwrap();
    let mut told = |path: &str, text: &str| -> Vec<String> {
        app.set_file(path, text.to_owned()).unwrap();
        app.diagnostics(path).unwrap().iter().map(|one| one.message.clone()).collect()
    };
    let gate = |name: &str| format!("namespace Main;\nbehaviour Gate {{\n    on ready {{ scene.Harbor.{name}.enabled = false; }}\n}}\n");
    assert_eq!(told("scripts/Gate.hor", &gate("Crane")), [""; 0]);
    let unknown = told("scripts/Gate.hor", &gate("Eye"));
    assert!(unknown.len() == 1 && unknown[0].contains("Eye"), "{unknown:?}");
    for (scene, says) in [
        ("entity Harbor { Area3D area { scene: \"scenes/Main.scene.hor\" } }", "This area contains itself."),
        ("entity Harbor { Area3D area { scene: \"scenes/Flat.scene.hor\" } }", "'scenes/Flat.scene.hor' isn't a 3D scene. An area requires one."),
        ("entity A { entity B { Area3D area {} } }", "Only an entity at the root of the scene can have an `Area3D`."),
    ] {
        assert_eq!(told(main, &format!("scene 3d\n{scene}\n")), [says]);
    }
}
