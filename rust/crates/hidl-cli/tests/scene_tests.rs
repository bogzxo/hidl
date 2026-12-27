//! `hidl test` and the tests in scenes. There is no engine here, so a small program answers in place of its player. What
//! the player does with a test is tested where the player is.
use serde_json::{Value, json};
use std::{env::consts::EXE_SUFFIX, fs, path::PathBuf, process::Command};

/// Says by the name of the test how it went, as `horizon-player` does.
const PLAYER: &str = r#"func main(args: list<text>): int {
    let test = args[5];
    if test == "f it does not start" { throw "the scene has a mistake"; }
    println("{\"began\":true}");
    if test == "b the door opens" { println("{\"result\":\"passed\",\"ticks\":120,\"reason\":null,\"at\":null}"); }
    if test == "c it fails" {
        println("not an answer");
        let given = $"{args[2]} {args[3]} {args[4]} {args[5]} {args[6]} {args[7]}";
        println($"{{\"result\":\"failed\",\"ticks\":7,\"reason\":\"{given}\",\"at\":{{\"file\":\"scripts/Door.hor\",\"line\":3}}}}");
    }
    if test == "d it says no" { println("{\"result\":\"failed\",\"ticks\":1,\"reason\":\"it says no\",\"at\":null}"); }
    if test == "e it dies" { return 3; }
    return 0;
}
"#;
const TESTS: &str = "namespace Doors;
test \"a plain one\" { assert 1 + 1 == 2; }

@scene(scenes.Level)
test \"b the door opens\" {
    input.press(jump);
    await 2s;
    assert true;
}
@scene(scenes.Level, limit: 90s)
test \"c it fails\" { assert false; }
@scene(scenes.Menu)
test \"d it says no\" { assert false; }
@scene(scenes.Menu)
test \"e it dies\" { assert true; }
@scene(scenes.Menu)
test \"f it does not start\" { assert true; }
";

struct Game(PathBuf);

impl Game {
    /// A game with these tests and a program folder beside it, which has a player if somebody asks for one.
    fn new(name: &str, tests: &str, has_player: bool) -> Self {
        let game = Self(std::env::temp_dir().join(format!("hidl-scene-{name}-{}", std::process::id())));
        let _ = fs::remove_dir_all(&game.0);
        for folder in ["game/scenes", "game/scripts", "bin"] {
            fs::create_dir_all(game.0.join(folder)).unwrap();
        }
        for (file, text) in [
            ("game/project.hor", "project { name: \"Doors\", namespace: Doors, version: 1.0.0, entry_scene: \"scenes/Menu.scene.hor\" }"),
            ("game/scenes/Menu.scene.hor", "scene 2d\nentity Menu { }\n"),
            ("game/scenes/Level.scene.hor", "scene 2d\nentity Door { Door door {} }\n"),
            ("game/scripts/Door.hor", "namespace Doors;\nbehaviour Door { var is_open: bool = false; }\n"),
            ("game/scripts/Tests.hor", tests),
            ("player.hor", PLAYER),
        ] {
            fs::write(game.0.join(file), text).unwrap();
        }
        // The player of the engine may stand beside the program that is tested.
        let own = game.0.join(format!("bin/hidl{EXE_SUFFIX}"));
        if fs::hard_link(env!("CARGO_BIN_EXE_hidl"), &own).is_err() {
            fs::copy(env!("CARGO_BIN_EXE_hidl"), &own).unwrap();
        }
        if has_player {
            let (code, _, err) = game.hidl(&["build", "-o", "bin/horizon-player", "player.hor"]);
            assert_eq!(code, Some(0), "{err}");
        }
        game
    }

    fn hidl(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let mut command = Command::new(self.0.join(format!("bin/hidl{EXE_SUFFIX}")));
        let done = command.args(args).current_dir(&self.0).env("PATH", "").output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap().replace("\r\n", "\n");
        (done.status.code(), text(done.stdout), text(done.stderr))
    }

    /// The lines of JSON in the order of the names, without how long a test took, and what they are counted as.
    fn lines(&self, args: &[&str]) -> (Vec<Value>, Value) {
        let (_, out, err) = self.hidl(&[&["test", "--message-format", "json"], args].concat());
        let lines = out.lines().map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("{line}")));
        let mut lines: Vec<Value> = lines.collect();
        let count = lines.pop().unwrap_or_else(|| panic!("{err}"));
        lines.sort_by_key(|line| line["test"].to_string());
        for line in &mut lines {
            line["ms"].take();
        }
        (lines, count)
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_player_runs_the_tests_in_scenes() {
    let game = Game::new("runs", TESTS, true);
    let (lines, count) = game.lines(&["game"]);
    let one = |name: &str, line: u32, scene: Value, result: &str, ticks: Value, reason: Value, at: Value| {
        json!({
            "test": name, "file": "game/scripts/Tests.hor", "line": line, "scene": scene, "result": result, "ticks": ticks,
            "ms": null, "reason": reason, "at": at, "kept": null, "cases": null, "seed": null, "printed": null,
        })
    };
    let (level, menu, no) = (json!("game/scenes/Level.scene.hor"), json!("game/scenes/Menu.scene.hor"), Value::Null);
    assert_eq!(lines[0], one("a plain one", 2, no.clone(), "passed", no.clone(), no.clone(), no.clone()));
    assert_eq!(lines[1], one("b the door opens", 4, level.clone(), "passed", json!(120), no.clone(), no.clone()));
    let given = "--scene scenes/Level.scene.hor --scene-test c it fails --test-limit 90000ms";
    let at = json!({ "file": "game/scripts/Door.hor", "line": 3 });
    assert_eq!(lines[2], one("c it fails", 10, level, "failed", json!(7), json!(given), at));
    assert_eq!(lines[3], one("d it says no", 12, menu, "failed", json!(1), json!("it says no"), no.clone()));
    let reason = |line: &Value| (line["result"].to_string(), line["reason"].as_str().unwrap_or_default().to_owned());
    let (dies, no_start) = (reason(&lines[4]), reason(&lines[5]));
    assert!(dies.0 == "\"failed\"" && dies.1.starts_with("the game ended before the test did") && dies.1.contains('3'), "{dies:?}");
    assert!(no_start.1.starts_with("the game didn't start: ") && no_start.1.contains("the scene has a mistake"), "{no_start:?}");
    // What the player said beside its answers is what the test printed.
    assert!(lines[5]["printed"].as_str().is_some_and(|text| text.contains("the scene has a mistake")), "{}", lines[5]);
    assert_eq!((lines.len(), count), (6, json!({ "passed": 2, "failed": 4, "skipped": 0 })));

    // For people, with what the game printed in front.
    let (code, out, err) = game.hidl(&["test", "--only", "door", "game"]);
    assert_eq!((code, out.as_str()), (Some(0), "ok game/scripts/Tests.hor: b the door opens (scenes.Level)\n1 passed\n"), "{err}");
    let (code, out, err) = game.hidl(&["test", "--only", "it fails", "game/scripts/Tests.hor"]);
    let failed = format!("FAIL game/scripts/Tests.hor: c it fails (scenes.Level)\n  game/scripts/Door.hor:3: {given}\n");
    assert_eq!((code, out.as_str(), err), (Some(1), "0 passed, 1 failed\n", failed));
}

/// A build server isn't green with tests that never ran.
#[test]
fn without_a_player_they_are_skipped() {
    let game = Game::new("skips", TESTS, false);
    let (lines, count) = game.lines(&["game"]);
    assert_eq!(count, json!({ "passed": 1, "failed": 0, "skipped": 5 }));
    let why = "a test in a scene needs the engine, and there is no `horizon-player` beside `hidl`";
    let is_skipped = |line: &Value| line["result"] == "skipped" && line["reason"] == why && line["ticks"].is_null();
    assert!(lines[1..].iter().all(is_skipped), "{lines:?}");
    let (code, out, err) = game.hidl(&["test", "--only", "door", "game"]);
    assert_eq!((code, out.as_str()), (Some(1), "0 passed, 1 not run\n"));
    assert_eq!(err, format!("SKIPPED game/scripts/Tests.hor: b the door opens (scenes.Level): {why}\n"));

    // A list needs no player.
    let (code, out, _) = game.hidl(&["test", "--list", "--only", "e", "game"]);
    let listed = "game/scripts/Tests.hor: a plain one\ngame/scripts/Tests.hor: b the door opens (scenes.Level)\n\
                  game/scripts/Tests.hor: e it dies (scenes.Menu)\ngame/scripts/Tests.hor: f it does not start (scenes.Menu)\n";
    assert_eq!((code, out.as_str()), (Some(0), listed));
}

#[test]
fn a_test_in_a_scene_that_can_not_run_is_refused() {
    let game = Game::new("refused", "", false);
    let test = |text: &str| {
        fs::write(game.0.join("game/scripts/Tests.hor"), format!("namespace Doors;\n{text}\n")).unwrap();
        let (code, out, err) = game.hidl(&["test", "game"]);
        assert_eq!((code, out.as_str()), (Some(1), ""), "{text}: {err}");
        err
    };
    for (text, code, part) in [
        ("@scene(scenes.Levl) test \"one\" { assert true; }", "T021", "There is no scene 'Levl'"),
        ("@scene(scenes.Level) func test_the_door(): bool => true;", "T007", "`test \"the door\" { … }`"),
        ("@scene(scenes.Level) test \"one\"(n: int) { assert n > 0; }", "T007", "has no parameters"),
        ("@scene(scenes.Level) test \"one\" { scene.Dor.door.is_open = true; }", "", "Dor"),
    ] {
        let said = test(text);
        assert!(said.contains(code) && said.contains(part) && said.contains("Tests.hor:2:"), "{text}: {said}");
    }
    // The engine doesn't tell two of one name apart, whatever namespace they are in.
    fs::write(game.0.join("game/scripts/Again.hor"), "namespace Doors.Again;\n@scene(scenes.Menu) test \"one\" { assert true; }\n").unwrap();
    let said = test("@scene(scenes.Level) test \"one\" { assert true; }");
    assert!(said.contains("Tests.hor:2:27: error[R003]: 'game/scripts/Again.hor' has a test \"one\" in a scene already"), "{said}");
    fs::remove_file(game.0.join("game/scripts/Again.hor")).unwrap();
    // Outside of a project there is no scene.
    fs::write(game.0.join("alone.hor"), "@scene(scenes.Level) test \"one\" { assert true; }\n").unwrap();
    let (code, _, err) = game.hidl(&["test", "alone.hor"]);
    assert!(code == Some(1) && err.contains("'alone.hor' has a test in a scene, and no folder around it has a project.hor"), "{err}");
}
