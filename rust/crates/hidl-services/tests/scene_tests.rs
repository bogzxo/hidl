//! What the editor knows about a test in a scene, `@scene(scenes.Level) test "the door opens" { … }`.
use hidl_services::{Analysis, analysis::Position};

const LEVEL: &str = "scene 2d\nentity Hero { tags: [player], Purse purse {}, Walker walker {} }\n";
const HERO: &str = "namespace Doors;
component Purse { coins: int = 0 }
behaviour Walker { var steps: int = 0; }
";

fn project(tests: &str) -> Analysis {
    let mut app = Analysis::new();
    app.set_package_roots(&[""]).unwrap();
    for (path, text) in [
        ("project.hor", "project { name: \"Doors\", namespace: Doors, version: 1.0.0, tags: [player] }"),
        ("scripts/Hero.hor", HERO),
        ("scripts/Tests.hor", tests),
        ("scenes/Level.scene.hor", LEVEL),
        ("scenes/Menu.scene.hor", "scene 2d\nentity Menu { }\n"),
    ] {
        app.set_file(path, text.to_owned()).unwrap();
    }
    app
}

fn wrong(tests: &str) -> Vec<String> {
    let app = project(&format!("namespace Doors;\n{tests}\n"));
    let found = app.diagnostics("scripts/Tests.hor").unwrap();
    found.into_iter().map(|d| format!("{} {}", d.code, d.message)).collect()
}

/// What a test with these lines has wrong.
fn wrong_in(lines: &str) -> Vec<String> {
    wrong(&format!("@scene(scenes.Level)\ntest \"one\" {{\n    {lines}\n    assert true;\n}}"))
}

#[test]
fn a_test_sees_its_scene_and_plays_for_the_player() {
    for right in [
        "let coins = scene.Hero.purse.coins; if coins != 1 { throw $\"{coins} coins, not 1\"; }",
        "input.press(jump); await 2s; input.release(jump);",
        "input.press(move_x, -0.5); await 10fr; input.release(move_x);",
        "for hero in world.query(player) { hero.purse.coins += 1; }",
        "while scene.Hero.walker.steps < 3 { await 1fr; }",
    ] {
        assert_eq!(wrong_in(right), [""; 0], "{right}");
    }
    let limit = "@scene(scenes.Menu, limit: 90s) test \"one\" { assert scene.Menu != null; }";
    assert_eq!(wrong(limit), [""; 0]);
}

#[test]
fn what_a_test_has_not_is_said() {
    for (lines, code, part) in [
        ("me.position = (0, 0);", "R001", "A test has no entity, so `me` isn't available"),
        ("nodes.Hat.enabled = false;", "R001", "so `nodes` isn't available"),
        ("scene.Hero.purse.coin = 1;", "T019", "'coin'"),
        ("input.press(jmp);", "T019", "jmp"),
    ] {
        let said = wrong_in(lines);
        assert!(said.len() == 1 && said[0].starts_with(code) && said[0].contains(part), "{lines} {said:?}");
    }
}

/// Whoever writes one for the first time asks for the scene and doesn't know yet how a test gets it.
#[test]
fn a_test_without_a_scene_is_told_how_to_get_one() {
    for (lines, name) in [
        ("let hero = scene.Hero; assert hero != null;", "scene"),
        ("input.press(jump); await 1s; assert scene.Hero.walker.steps > 0;", "input"),
        ("for hero in world.query(player) { assert hero != null; }", "world"),
        ("assert [1].map((n) => { save(\"best\", n); return n; }).length == 1;", "save"),
        ("spawn(prefabs.Hero, at: (0, 0));", "spawn"),
    ] {
        let mut app = project(&format!("namespace Doors;\n\ntest \"one\" {{\n    {lines}\n}}\n"));
        app.set_file("scenes/Cave.scene.hor", LEVEL.to_owned()).unwrap();
        let found = app.diagnostics("scripts/Tests.hor").unwrap();
        let said: Vec<_> = found.iter().map(|d| &*d.message).collect();
        let of_the_project = "Add the scene before the test: `@scene(scenes.Cave)`";
        assert_eq!(said, [format!("`{name}` is only available in a scene test. {of_the_project}")], "{lines}");
        let fix = &found[0].fixes[0];
        assert_eq!(fix.title, "Add `@scene(scenes.Cave)` before the test");
        let (place, text) = &fix.edits[0];
        assert_eq!((place.range.start, place.range.end, &**text), (Position::new(2, 0), Position::new(2, 0), "@scene(scenes.Cave)\n"));
    }
    let said = wrong("test \"one\" { me.position = (0, 0); }");
    assert!(said.len() == 1 && said[0].contains("`me` isn't available. Add `@scene(scenes.Level)` before the test and access an entity by its name") && said[0].contains("`@scene(scenes.Level)`"), "{said:?}");
    // With a function of its own by that name it needs nothing.
    assert_eq!(wrong("func save(n: int): int { return n; }\ntest \"one\" { assert save(1) == 1; }"), [""; 0]);
}

#[test]
fn a_test_in_a_scene_has_one_form() {
    for (tests, code, part) in [
        ("@scene(scenes.Levl) test \"one\" { assert true; }", "T021", "'Levl'"),
        ("@scene test \"one\" { assert true; }", "T010", "Expected a scene, for example `@scene(scenes.Level)`"),
        ("@scene(\"Level\") test \"one\" { assert true; }", "T010", "Expected a scene, for example `@scene(scenes.Level)`"),
        ("@scene(scenes.Level, 90s) test \"one\" { assert true; }", "T010", "`@scene(scenes.Level, limit: 90s)`"),
        ("@scene(scenes.Level, limit: 0s) test \"one\" { assert true; }", "T010", "more than 0s"),
        ("@scene(scenes.Level) func test_the_door(): bool { return true; }", "T007", "`test \"the door\" { … }`"),
        ("@scene(scenes.Level) test \"one\" { return true; }", "T010", "Tests have no return value. Use `return;` to end a test."),
        ("@scene(scenes.Level) test \"one\" { scene.Hero.walker.steps == 0; }", "T010", "`assert scene.Hero.walker.steps == 0;`"),
        ("@scene(scenes.Level) test \"one\"(n: int) { assert n > 0; }", "T007", "A scene test can't have parameters"),
        ("func play() { input.press(jump); }", "R001", "`input` is only available in a behaviour and in a scene test"),
        ("behaviour Cheat { on ready { input.release(jump); } }", "T019", "` is only available in tests, for example `@scene(scenes.Level)"),
    ] {
        let mut app = project(&format!("namespace Doors;\n{tests}\n"));
        app.check_types();
        let found = app.diagnostics("scripts/Tests.hor").unwrap().iter().cloned().chain(app.type_mistakes("scripts/Tests.hor"));
        let said: Vec<_> = found.map(|d| format!("{} {}", d.code, d.message)).collect();
        assert!(said.iter().any(|said| said.starts_with(code) && said.contains(part)), "{tests} {said:?}");
    }
}

/// What is offered at the `|` in a script with only this text.
fn offers(text: &str) -> Vec<String> {
    let text = format!("namespace Doors;\n{text}");
    let at = text.find('|').unwrap();
    let app = project(&text.replace('|', ""));
    let before = &text[..at];
    let line = before.matches('\n').count();
    let character = before.len() - before.rfind('\n').map_or(0, |at| at + 1);
    let offers = app.completions("scripts/Tests.hor", Position { line, character }).unwrap();
    offers.into_iter().map(|offer| offer.candidate.label).collect()
}

#[test]
fn the_editor_offers_what_a_test_has() {
    let has = |offers: &[String], name: &str| offers.iter().any(|offer| offer == name);
    let there = offers("@scene(scenes.Level)\ntest \"one\" {\n    |\n    assert true;\n}\n");
    for name in ["scene", "world", "input", "spawn", "destroy", "assert"] {
        assert!(has(&there, name), "{name} {there:?}");
    }
    assert!(!has(&there, "me") && !has(&there, "nodes"), "{there:?}");

    let pressed = offers("@scene(scenes.Level)\ntest \"one\" {\n    input.|\n    assert true;\n}\n");
    assert!(has(&pressed, "press") && has(&pressed, "release") && has(&pressed, "axis"), "{pressed:?}");
    let played = offers("behaviour Hop {\n    on ready {\n        input.|\n    }\n}\n");
    assert!(has(&played, "axis") && !has(&played, "press") && !has(&played, "release"), "{played:?}");

    let scenes = offers("@scene(|)\ntest \"one\" { assert true; }\n");
    assert!(has(&scenes, "scenes.Level") && has(&scenes, "scenes.Menu"), "{scenes:?}");
    let named = offers("@scene(scenes.|)\ntest \"one\" { assert true; }\n");
    assert!(has(&named, "Level") && has(&named, "Menu"), "{named:?}");
}

/// To a reader it is a function. Only the compiler has a behaviour of it.
#[test]
fn a_test_in_a_scene_looks_like_a_function() {
    let app = project("namespace Doors;\n@scene(scenes.Level)\ntest \"the door opens\" {\n    assert true;\n}\n");
    let outline = app.document_symbols("scripts/Tests.hor").unwrap();
    let test = outline.iter().find(|symbol| symbol.name == "\"the door opens\"").expect("the outline has the test");
    assert_eq!(format!("{:?}", test.kind), "Function");
    assert_eq!((test.range.start.line, test.range.end.line), (1, 4));
    let buttons = app.code_lenses("scripts/Tests.hor").unwrap();
    assert_eq!(buttons.iter().filter(|button| button.title == "Run test").count(), 1);
    // No scene and no entity can take it for one of its behaviours.
    let scene = app.diagnostics("scenes/Level.scene.hor").unwrap();
    assert!(scene.is_empty(), "{scene:?}");
}
