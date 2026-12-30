use std::{fs, path::Path, process::Command};
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
fn cmd(dir: &str, args: &[&str], expected: i32) -> (String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hidl"))
        .current_dir(Path::new(ROOT).join(dir))
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(o.stdout).unwrap().replace("\r\n", "\n");
    let stderr = String::from_utf8(o.stderr).unwrap().replace("\r\n", "\n");
    assert_eq!(
        o.status.code(),
        Some(expected),
        "{args:?} {stdout} {stderr}"
    );
    (stdout, stderr)
}
fn bad(args: &[&str], why: &str) {
    let (out, err) = cmd(".", args, 1);
    assert!(out.is_empty() && err.contains(why), "{args:?} {out} {err}")
}
/// A release of HexRS has one number for all its programs. The build gets it in `HEXRS_VERSION`.
#[test]
fn the_version_is_the_one_of_the_release() {
    let version = option_env!("HEXRS_VERSION")
        .filter(|release| !release.is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    for args in [["--version"], ["-V"], ["version"]] {
        assert_eq!(cmd(".", &args, 0), (format!("hidl {version}\n"), "".into()));
    }
}
#[test]
fn typed_project_and_args() {
    for root in ["tool", "tool/project.hor"] {
        assert_eq!(
            cmd(".", &["run", root, "library", "--", "a", "--flag"], 4),
            ("".into(), "".into())
        );
        assert_eq!(
            cmd(".", &["test", root, "library"], 0).0,
            "ok tool/start.hor: the library is there\nok tool/start.hor: a sharp s has two capitals\n2 passed\n"
        );
    }
    assert_eq!(
        cmd("library", &["check"], 0).0,
        "Checked 2 files, no problems found\n"
    );
    bad(&["run", "library"], "has no entry point. Add `entry:");
}
/// A script called `Settings.hor` was left out without a word, and what stood in it was unknown everywhere else.
#[test]
fn a_script_may_have_any_name_and_what_is_left_out_is_told() {
    let folder = std::env::temp_dir().join(format!("hidl-names-{}", std::process::id()));
    let write = |path: &str, text: &str| {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("project.hor", "project { name: \"small\", namespace: Small, version: 1.0.0, entry: Small.main }\n");
    write(".hex/settings.hor", "let settings = { editor: { tab_size: 2 } };\n");
    write("main.hor", "namespace Small;\nfunc main() { print(volume); }\n");
    let check = |code| cmd(folder.to_str().unwrap(), &["check", "."], code);
    for name in ["settings.hor", "Settings.hor", "scripts/settings.hor", "scripts/Settings.hor"] {
        write(name, "namespace Small;\npublic var volume: int = 5;\n");
        assert_eq!(check(0), ("Checked 3 files, no problems found\n".into(), "".into()), "{name}");
        std::fs::remove_file(folder.join(name)).unwrap();
    }
    // It is told where the name is missing as well.
    write("scripts/build/Volume.hor", "namespace Small;\npublic var volume: int = 5;\n");
    let (out, err) = check(1);
    let built = "scripts/build skipped: this folder name is reserved for build output. Move the scripts to another folder\n";
    assert!(err.starts_with(built) && format!("{out}{err}").contains("Unknown name 'volume'"), "{out} {err}");
    write("main.hor", "namespace Small;\nfunc main() { }\n");
    write("tools/maker/project.hor", "project { name: \"maker\", namespace: Maker, version: 1.0.0 }\n");
    write("Hero.HOR", "namespace Small;\n");
    write(".drafts/Hero.hor", "namespace Small;\n");
    write("target/debug/log.txt", "nothing of ours");
    let (out, err) = check(0);
    assert_eq!(out, "Checked 2 files, no problems found\n");
    let told = [
        ".drafts skipped: names that begin with a dot are ignored\n",
        "Hero.HOR skipped: the extension must be lowercase .hor\n",
        built,
        "tools/maker skipped: it has its own project.hor\n",
    ];
    assert_eq!(err, told.concat());
    std::fs::remove_dir_all(folder).unwrap();
}
#[test]
fn invalid_references_and_missing_dependency() {
    bad(&["check", "not_fn"], "T007");
    bad(&["run", "bad_entry"], "qualified function reference");
    bad(&["run", "missing_entry"], "R001");
    bad(&["run", "private_entry"], "R002");
    bad(&["run", "tool"], "Missing dependency");
    bad(
        &["run", "app", "library"],
        "unknown loose namespace App.Nowhere",
    );
}
/// The function a project begins with has the forms that the one of a single file has.
#[test]
fn a_project_begins_with_any_main() {
    let folder = std::env::temp_dir().join(format!("hidl-begin-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let project = "project { name: \"small\", namespace: Small, version: 1.0.0, entry: Small.main }\n";
    std::fs::write(folder.join("project.hor"), project).unwrap();
    let run = |main: &str| {
        std::fs::write(folder.join("main.hor"), format!("{main}\n")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_hidl")).arg("run").arg(&folder).output().unwrap();
        (output.status.code(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    let plain = run("func main() { print(\"here\"); }");
    let number = run("func main(): int => 3;");
    // Without a type nobody asks what it ends with.
    let ends = ["{ print(\"here\") }", "{ if 1 < 2 { print(\"here\") } else { print(1) } }", "{ print(\"here\"); [7].pop() }",
        "{ match 3 { 3 => print(\"here\"), _ => print(1) } }", "=> print(\"here\");"].map(|body| run(&format!("func main() {body}")));
    let words = run("func main(args: list<text>) { print(args.length); }");
    let wrong = run("let a = 1;\nfunc main(count: int) { print(count); }");
    let nothing = run("func other() {}");
    let waits = run("async func main() { println(1); await 1ms; println(2); }");
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(plain, (Some(0), "here".into()));
    assert_eq!(number.0, Some(3), "{}", number.1);
    for end in ends {
        assert_eq!(end, (Some(0), "here".into()));
    }
    assert_eq!(words, (Some(0), "0".into()));
    assert_eq!(wrong.0, Some(1));
    assert!(wrong.1.contains("main.hor:2:6: error[T007]") && wrong.1.contains("`func main()`"), "{}", wrong.1);
    // It returned at the first `await`, and the program with it.
    assert!(waits.1.contains("error[T007]") && waits.1.contains("can't be an `async func`"), "{}", waits.1);
    assert_eq!(nothing.0, Some(1));
    assert!(nothing.1.contains("Entry point 'Small.main' not found in the project"), "{}", nothing.1);
}
#[test]
fn what_a_script_gets_stands_behind_two_dashes() {
    let script = std::env::temp_dir().join(format!("hidl-dashes-{}.hor", std::process::id()));
    std::fs::write(&script, "func main(args: list<text>) { print(args); }\n").unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_hidl")).arg("run").arg(&script).args(args).output().unwrap();
        (output.status.code(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    let (without, with) = (run(&["fast"]), run(&["--", "fast"]));
    std::fs::remove_file(&script).unwrap();
    assert_eq!(without.0, Some(1));
    let help = format!("To pass `fast` to the script, put it after `--`: `hidl run {} -- fast`", script.display());
    assert!(without.1.contains(&help), "{}", without.1);
    assert_eq!(with, (Some(0), "[\"fast\"]".into()));
}
/// The player has the debugger of a game. Here is none, so what is said tells that it was looked for.
#[test]
fn a_game_is_debugged_in_the_player() {
    let folder = std::env::temp_dir().join(format!("hidl-debug-game-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("scripts")).unwrap();
    std::fs::write(folder.join("project.hor"), "project { name: \"Hop\", namespace: Hop, version: 1.0.0, entry_scene: \"scenes/Main.scene.hor\" }\n").unwrap();
    std::fs::write(folder.join("scripts/Hop.hor"), "behaviour Hop() {}\n").unwrap();
    std::fs::write(folder.join("scripts/Tool.hor"), "func main() { println(1); }\n").unwrap();
    // Horizon's player may stand beside the program that is tested, so it is started from a folder of its own.
    let alone = folder.join(format!("hidl{}", std::env::consts::EXE_SUFFIX));
    if std::fs::hard_link(env!("CARGO_BIN_EXE_hidl"), &alone).is_err() {
        std::fs::copy(env!("CARGO_BIN_EXE_hidl"), &alone).unwrap();
    }
    let debug = |path: &str| {
        let mut command = Command::new(&alone);
        command.arg("debug").arg(folder.join(path)).env("PATH", "").stdin(std::process::Stdio::null());
        String::from_utf8(command.output().unwrap().stderr).unwrap()
    };
    let said = ["", "project.hor", "scripts/Hop.hor", "scripts/Tool.hor"].map(debug);
    std::fs::remove_dir_all(&folder).unwrap();
    for said in &said[..3] {
        assert!(said.contains("Hop is a game with scenes") && said.contains("horizon-player"), "{said}");
    }
    assert!(!said[3].contains("is a game"), "a script with a `main` runs by itself: {}", said[3]);
}
/// Whoever checks one file that belongs to no project hears of it too.
#[test]
fn a_number_outside_of_its_range_is_an_error_in_a_single_file() {
    let file = std::env::temp_dir().join(format!("hidl-range-{}.hor", std::process::id()));
    let check = |speed: &str| {
        std::fs::write(&file, format!("component Hop {{ speed: f32 in 240 to 1_000 = {speed}, }}\n")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_hidl")).arg("check").arg(&file).output().unwrap();
        (output.status.code(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    };
    let (inside, outside) = (check("420.5"), check("4_560"));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(inside.0, Some(0), "{}", inside.1);
    assert_eq!(outside.0, Some(1), "{}", outside.1);
    assert_eq!(outside.1.matches("T010").count(), 1, "{}", outside.1);
    assert!(outside.1.contains("'speed' must be from 240 to 1_000, found 4560"), "{}", outside.1);
}
#[test]
fn imports_unicode_arguments_and_initialization() {
    cmd(".", &["run", "scripts/go.hor", "--", "🐾"], 7);
    cmd(".", &["run", "scripts/go.hor", "--", "other"], 3);
    cmd(".", &["check", "scripts/initializer.hor"], 0);
    bad(&["run", "scripts/initializer.hor"], "V001");
    bad(&["run", "scripts/trap.hor"], "trap.hor:2:");
    bad(&["run", "scripts/unresolved.hor"], "R001");
    bad(&["run", "scripts/wrong.hor"], "wrong.hor:");
    bad(
        &["run", "scripts/trap.hor", "--", "extra"],
        "takes no arguments",
    );
}
#[test]
fn tests_keep_running_with_fresh_globals() {
    let (out, err) = cmd(".", &["test", "scripts/tests.hor"], 1);
    assert_eq!(
        out,
        "ok scripts/tests.hor: one\nok scripts/tests.hor: two\nok scripts/tests.hor: after\n3 passed, 2 failed\n"
    );
    assert!(
        err.contains("FAIL scripts/tests.hor: wrong\n  scripts/tests.hor:4: This line must be unreachable")
            && err.contains("tests.hor: a fault\n")
            && err.contains("V001"),
        "{err}"
    );
    bad(&["test", "scripts/bad_test.hor"], "T010");
    bad(&["test", "scripts/trap.hor"], "No tests in");
}
/// In a file and in a project, whose files have other paths in the compiler.
#[test]
fn a_test_that_fails_shows_both_sides() {
    let folder = std::env::temp_dir().join(format!("hidl-sides-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let tests = r#"namespace Shop;
enum Mood { calm, angry }
struct Item { name: text, price: int = 2 }
func total(all: list<Item>): int { var sum = 0; for one in all { sum += one.price; } sum }
func mood(): Mood => calm;

test "a sum" { assert total([Item { name: "a" }]) == 3; }
test "a text" { let name = "rope"; assert name + " " == "rope"; }
test "a part" { let n = total([]); assert n == 0 && n > 4 && n == 7; }
test "a case" { assert mood() == angry; }
test "a call" { assert [1, 2].filter(n => n > 5).length > 0, "nobody is there"; }
test "a chain" { let n = 7; assert 0 <= n < 5; }
test "nothing" { let found = [1, 2].find(n => n > 5); assert found != null; }
test "no question with sides" { assert !(1 in [1]); }
test "all is well" { assert total([]) == 0; }
"#;
    fs::write(folder.join("Tests.hor"), tests).unwrap();
    let run = |args: &[&str]| {
        let done = Command::new(env!("CARGO_BIN_EXE_hidl")).arg("test").args(args).current_dir(&folder).output().unwrap();
        (String::from_utf8(done.stdout).unwrap(), String::from_utf8(done.stderr).unwrap())
    };
    let expected = r#"FAIL Tests.hor: a sum
  Tests.hor:7: `total([Item { name: "a" }]) == 3` is false
    left:  2
    right: 3
FAIL Tests.hor: a text
  Tests.hor:8: `name + " " == "rope"` is false
    left:  "rope "
    right: "rope"
FAIL Tests.hor: a part
  Tests.hor:9: `n > 4` is false
    left:  0
    right: 4
FAIL Tests.hor: a case
  Tests.hor:10: `mood() == angry` is false
    left:  Mood.calm
    right: Mood.angry
FAIL Tests.hor: a call
  Tests.hor:11: nobody is there
    `[1, 2].filter(n => n > 5).length > 0` is false
    left:  0
    right: 0
FAIL Tests.hor: a chain
  Tests.hor:12: `n < 5` is false
    left:  7
    right: 5
FAIL Tests.hor: nothing
  Tests.hor:13: `found != null` is false
FAIL Tests.hor: no question with sides
  Tests.hor:14: `!(1 in [1])` is false
"#;
    let alone = run(&["Tests.hor"]);
    fs::write(folder.join("project.hor"), "project { name: \"shop\", namespace: Shop, version: 1.0.0 }\n").unwrap();
    let (project, one) = (run(&[]), run(&["--only", "well"]));
    let none = run(&["--only", "cheap"]);
    fs::remove_dir_all(&folder).unwrap();
    for (out, err) in [alone, project] {
        assert_eq!(err, expected);
        assert_eq!(out, "ok Tests.hor: all is well\n1 passed, 8 failed\n");
    }
    assert_eq!(one, ("ok Tests.hor: all is well\n1 passed\n".into(), String::new()));
    assert!(none.1.contains("with 'cheap' in the name"), "{none:?}");
}
#[test]
fn the_formatter_writes_a_file_or_a_folder() {
    let folder = std::env::temp_dir().join(format!("hidl-fmt-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("scripts")).unwrap();
    let file = folder.join("scripts/format.hor");
    let before = std::fs::read_to_string(Path::new(ROOT).join("scripts/format.hor")).unwrap();
    std::fs::write(&file, &before).unwrap();
    let folder = folder.to_str().unwrap();
    // `--check` only asks.
    let (out, _) = cmd(folder, &["fmt", "--check", "."], 1);
    assert_eq!(
        out,
        "scripts/format.hor isn't formatted\n1 of 1 file to format\n"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    let (out, _) = cmd(folder, &["fmt", "."], 0);
    assert_eq!(out, "scripts/format.hor\n1 of 1 file changed\n");
    let laid_out = "// preserve me\nfunc main(): int => 1 + 2;\n";
    assert_eq!(std::fs::read_to_string(&file).unwrap(), laid_out);
    cmd(folder, &["fmt", "--check", "scripts/format.hor"], 0);
    std::fs::remove_dir_all(folder).unwrap();
    bad(&["fmt", "scripts/wrong.hor"], "wrong.hor:");
}
#[test]
fn help_and_argument_errors() {
    assert!(cmd(".", &["--help"], 0).0.contains("hidl merge"));
    bad(&["run", "--unsafe"], "hidl run");
    bad(&["check", "--packages"], "hidl check");
}

#[test]
fn examples_of_the_specification_on_the_cli() {
    let dir = "../../../../../docs/spec/v1/examples";
    cmd(dir, &["check", "arithmetic.hor"], 0);
    cmd(dir, &["run", "legacy_path.hor"], 0);
}

#[test]
fn a_loop_over_a_typed_list_has_no_fallback_note() {
    let (out, err) = cmd(".", &["check", "--perf-report", "typed_lists"], 0);
    let notes: Vec<&str> = err.lines().filter(|l| l.contains("hint[S007]")).collect();
    // Text elements stay with the interpreter, instances do not.
    let noted = |name| notes.iter().any(|l| l.contains(name));
    assert!(noted("`join`") && !noted("`tick`"), "{out} {err}");
    assert!(
        out.lines()
            .any(|l| l.contains("::tick ") && l.contains("[AOT")),
        "{out}"
    );
}

#[test]
fn a_project_perf_report_lints_every_module() {
    let (out, err) = cmd(".", &["check", "perf_project", "--perf-report"], 0);
    assert!(
        err.contains("hot.hor:7:") && err.contains("[S004]"),
        "{out} {err}"
    );
    assert!(out.contains(", 1 performance hint (0 of them S007)"), "{out}");
    // A plain check stays quiet about performance.
    let (_, err) = cmd(".", &["check", "perf_project"], 0);
    assert!(!err.contains("S004"), "{err}");
}

/// A hint about speed names only what somebody can change. The world that a behaviour gets isn't written anywhere, and a time
/// has its type.
#[test]
fn a_behaviour_with_types_has_no_hint_about_speed() {
    let folder = std::env::temp_dir().join(format!("hidl-hints-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("project.hor"), "project { name: \"Hints\", namespace: Hints, version: 1.0.0, typing: strict }\n").unwrap();
    let check = |script: &str| {
        std::fs::write(folder.join("Main.hor"), format!("namespace Hints;\n{script}\n")).unwrap();
        let (out, err) = cmd(".", &["check", folder.to_str().unwrap(), "--perf-report"], 0);
        out + &err
    };
    let typed = check(
        "behaviour Last() { var n: int = 0; }
behaviour Held(by: int = 1) {
    var held: duration = 0s;
    var plain: f32 = 0;
    on fixed_tick(dt) { this.held += dt * 1s; this.plain += dt; }
}",
    );
    assert!(!typed.contains("[S007]"), "{typed}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// What a project says with `lints`, and a line with a comment, counts for the warnings too.
#[test]
fn a_project_sets_its_warnings() {
    let folder = std::env::temp_dir().join(format!("hidl-lints-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let check = |lints: &str, line: &str, expected: i32| {
        let project = format!("project {{ name: \"Quiet\", namespace: Quiet, version: 1.0.0, entry: Quiet.main, lints: {{ {lints} }} }}\n");
        std::fs::write(folder.join("project.hor"), project).unwrap();
        let script = format!("namespace Quiet;\n\nfunc shown(n: int): text => $\"{{n}}\";\n\nfunc main() {{\n    {line}\n    println(shown(1));\n}}\n");
        std::fs::write(folder.join("Main.hor"), script).unwrap();
        let (out, err) = cmd(".", &["check", folder.to_str().unwrap()], expected);
        out + &err
    };
    let unused = "let unused = 1;";
    let usual = check("", unused, 0);
    assert!(usual.contains("Main.hor:6:9: warning[W008]") && usual.contains("Checked 2 files, 1 warning\n"), "{usual}");
    assert!(check("W008: deny", unused, 1).contains("Main.hor:6:9: error[W008]"));
    for (lints, line) in [("W008: allow", unused), ("", "let unused = 1; // hidl: allow(W007, W008)"), ("W008: deny", "// hidl: allow(W008)\n    let unused = 1;")] {
        let quiet = check(lints, line, 0);
        assert!(quiet.contains(", no problems found") && !quiet.contains("W008"), "{lints} {line} {quiet}");
    }
    // Whoever has a function without machine code hears of it once the project asks for that.
    assert!(check("S007: deny", "", 1).contains("Main.hor:3:1: error[S007]: `shown` can't be compiled to machine code"));
    assert!(check("S007: allow", "", 0).contains(", no problems found"));
    // A mistake stays one, whatever stands beside it.
    assert!(check("", "let n: int = \"a\"; // hidl: allow(T010)", 1).contains("error[T010]"));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn for_walks_a_frozen_list_on_the_caller_and_on_a_worker() {
    for how in [&["--code", "interpreted"][..], &["--aot"]] {
        cmd(".", &[&["run", "scripts/frozen.hor"], how].concat(), 36);
    }
}

#[test]
fn a_task_that_fails_unnoticed_is_printed_at_the_end() {
    let dir = std::env::temp_dir().join(format!("hidl-unheard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("mill.hor");
    std::fs::write(
        &file,
        "thread func share(n: int): int {
    return 10 / n;
}
thread func one(): int { 1 }
func main(): int {
    let job = share(0);
    while (job.running) { await one(); }
    return 0;
}
",
    )
    .unwrap();
    let (out, err) = cmd(".", &["run", file.to_str().unwrap()], 0);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out, "");
    assert!(
        err.starts_with("Task 'share' failed at ")
            && err.ends_with("mill.hor:2: Division by zero: 10 / 0\n"),
        "{err}"
    );
}

/// What the command line says about types counts more than what the project says, and in the whole folder.
#[test]
fn the_typing_of_a_check_counts_for_a_project_as_for_a_file() {
    let root = std::env::temp_dir().join(format!("hidl-typing-{}", std::process::id()));
    fs::create_dir_all(root.join("scripts")).unwrap();
    let project = |typing: &str| {
        let text = format!("project {{\n    name: \"Types\",\n    namespace: Types,\n    version: 0.1.0,\n{typing}}}\n");
        fs::write(root.join("project.hor"), text).unwrap();
    };
    let dir = root.to_str().unwrap();
    let file = "func add(): int {\n    let xs = [1, 2];\n    xs.push(0.5);\n    xs.length\n}\nfunc main() {\n    println(add());\n}\n";
    fs::write(root.join("scripts/Add.hor"), file).unwrap();
    let refused = |args: &[&str]| {
        let (out, err) = cmd(dir, args, 1);
        let said = out + &err;
        assert!(said.contains("Add.hor:3:13: error[T009]"), "{args:?} {said}");
    };
    project("");
    refused(&["check", "."]);
    refused(&["check", "scripts/Add.hor"]);
    refused(&["check", "--typing", "strict", "."]);
    refused(&["build", "--emit-mir", "."]);
    cmd(dir, &["check", "--typing", "loose", "."], 0);
    project("    typing: loose,\n");
    cmd(dir, &["check", "."], 0);
    for args in [&["check", "--typing", "checked", "."][..], &["check", "--strict", "."], &["build", "--emit-mir", "--typing", "checked", "."]] {
        refused(args);
    }
    fs::remove_dir_all(root).unwrap();
}
/// `run` and `build` are for the work on the project itself, so one that uses it doesn't get them.
#[test]
fn a_dependency_has_its_options_without_its_run() {
    let folder = std::env::temp_dir().join(format!("hidl-options-{}", std::process::id()));
    let files = [
        ("tool/project.hor", "project { name: \"tool\", namespace: Tool, version: 1.0.0, entry: Tool.main, dependencies: { lib: 1.0.0 } }\n"),
        ("tool/a.hor", "namespace Tool;\nfunc main() {}\n"),
        (
            "lib/project.hor",
            "project { name: \"lib\", namespace: Lib, version: 1.0.0, entry: Lib.Items.main, options: { trace: false }, run: { options: { trace: true } }, build: { options: { trace: true } } }\n",
        ),
        ("lib/items.hor", "namespace Lib.Items;\n@if(config.trace) func told(): text => 1;\nfunc main() {}\n"),
    ];
    for (path, text) in files {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let ask = |how: &[&str], roots: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
        let done = command.args(how).args(roots.iter().map(|root| folder.join(root))).output().unwrap();
        (done.status.code(), String::from_utf8(done.stderr).unwrap())
    };
    // One of them reads `run`, the other `build`.
    let said = [&["check"][..], &["build", "--emit-mir"]].map(|how| (ask(how, &["lib"]), ask(how, &["tool", "lib"])));
    fs::remove_dir_all(&folder).unwrap();
    for (alone, used) in said {
        assert!(alone.0 == Some(1) && alone.1.contains("T010"), "{alone:?}");
        assert_eq!(used.0, Some(0), "{}", used.1);
    }
}
/// A game with scenes reads its options from `project.hor`, and what is said can be written there as it is.
#[test]
fn an_option_for_a_game_is_told_as_the_project_writes_it() {
    let folder = std::env::temp_dir().join(format!("hidl-option-game-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("project.hor"), "project { name: \"Hop\", namespace: Hop, version: 1.0.0, entry_scene: \"scenes/Main.scene.hor\" }\n").unwrap();
    // Beside the program that is built here somebody may have put a player, and that would start.
    let own = folder.join(format!("hidl{}", std::env::consts::EXE_SUFFIX));
    // Linux doesn't start a copy while a program that another test starts still holds it open for writing. A link was never open.
    if fs::hard_link(env!("CARGO_BIN_EXE_hidl"), &own).is_err() {
        fs::copy(env!("CARGO_BIN_EXE_hidl"), &own).unwrap();
    }
    let said = ["title=Hello", "level=2", "cheats"].map(|define| {
        let mut command = Command::new(&own);
        command.args(["run", "-D", define]).arg(&folder).env("PATH", "");
        String::from_utf8(command.output().unwrap().stderr).unwrap()
    });
    fs::remove_dir_all(&folder).unwrap();
    for (said, written) in said.iter().zip(["{ title: \"Hello\" }", "{ level: 2 }", "{ cheats: true }"]) {
        assert!(said.contains(written), "{said}");
    }
}
/// The project that is started says how much its scripts say about their types, and all commands ask it. One that it uses
/// has no say in it.
#[test]
fn a_dependency_has_no_say_in_the_typing() {
    let folder = std::env::temp_dir().join(format!("hidl-typing-of-two-{}", std::process::id()));
    let script = "namespace Tool;\nfunc main() {\n    let xs = [1, 2];\n    xs.push(0.5);\n    println(xs.length);\n}\n";
    let write = |path: &str, text: &str| {
        fs::create_dir_all(folder.join(path).parent().unwrap()).unwrap();
        fs::write(folder.join(path), text).unwrap();
    };
    write("tool/a.hor", script);
    write("lib/items.hor", "namespace Lib;\npublic let size = 2;\n");
    let mut said = vec![];
    for (own, other, is_right) in [("typing: loose,", "typing: checked,", true), ("", "typing: loose,", false)] {
        write("tool/project.hor", &format!("project {{ name: \"tool\", namespace: Tool, version: 1.0.0, {own} entry: Tool.main, dependencies: {{ lib: 1.0.0 }} }}\n"));
        write("lib/project.hor", &format!("project {{ name: \"lib\", namespace: Lib, version: 1.0.0, {other} }}\n"));
        for how in [&["check"][..], &["run"], &["run", "--code", "interpreted"], &["build", "--emit-mir"]] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
            let done = command.args(how).args([folder.join("tool"), folder.join("lib")]).output().unwrap();
            let text = String::from_utf8(done.stderr).unwrap() + &String::from_utf8(done.stdout).unwrap();
            said.push((how, is_right, done.status.success(), text));
        }
    }
    fs::remove_dir_all(&folder).unwrap();
    for (how, is_right, went, text) in said {
        assert!(went == is_right && (went || text.contains("T009")), "{how:?} {is_right} {text}");
    }
}
/// 120 million rounds, lists of more than 64 MB and 70,000 started calls, which a tick of a game may not do.
#[test]
fn a_program_may_calculate_for_long_and_hold_much() {
    let folder = std::env::temp_dir().join(format!("hidl-long-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let run = |name: &str, script: &str| {
        fs::write(folder.join(name), script).unwrap();
        let done = Command::new(env!("CARGO_BIN_EXE_hidl")).args(["run", name]).current_dir(&folder).output().unwrap();
        String::from_utf8([done.stdout, done.stderr].concat()).unwrap()
    };
    let steps = "func part(from: int): int {
    var sum = 0;
    for i in 0..2_000_000 { sum += (from + i) % 7; }
    sum
}
func main() {
    var sum = 0;
    for n in 0..60 { sum += part(n); }
    println(sum);
}";
    let memory = "func filled(): list<int> {
    let all: list<int> = [];
    for i in 0..1_000_000 { all.push(i); }
    all
}
func main() {
    let kept: list<list<int>> = [];
    for i in 0..9 { kept.push(filled()); }
    println(kept.length);
}";
    // More than one tick may start, which is counted from one wait to the next.
    let calls = "async func one(i: int): int { return i % 2; }
func main() {
    var sum = 0;
    for i in 0..70_000 { sum += await one(i); if i % 10_000 == 0 { await 1fr; } }
    println(sum);
}";
    let said = std::thread::scope(|scope| {
        let long = scope.spawn(|| run("long.hor", steps));
        let calls = scope.spawn(|| run("calls.hor", calls));
        [run("large.hor", memory), long.join().unwrap(), calls.join().unwrap()]
    });
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(said.each_ref().map(|text| text.trim()), ["9", "359999992", "35000"]);
}
/// A program is read again when it starts, and then with the typing that it was built with.
#[test]
fn a_program_keeps_its_typing() {
    let folder = std::env::temp_dir().join(format!("hidl-typing-of-program-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("project.hor"), "project { name: \"tool\", namespace: Tool, version: 1.0.0, typing: loose, entry: Tool.main }\n").unwrap();
    fs::write(folder.join("a.hor"), "namespace Tool;\nfunc main() {\n    let xs = [1, 2];\n    xs.push(0.5);\n    println(xs.length);\n}\n").unwrap();
    let program = folder.join(format!("made{}", std::env::consts::EXE_SUFFIX));
    // A program for looking into has its scripts in it.
    let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
    let built = command.args(["build", "--debug", "-o"]).args([&program, &folder]).output().unwrap();
    let ran = built.status.success().then(|| Command::new(&program).output().unwrap());
    fs::remove_dir_all(&folder).unwrap();
    let ran = ran.unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&built.stderr)));
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "3", "{}", String::from_utf8_lossy(&ran.stderr));
}
/// Only the program that is built from it is called after a project.
#[test]
fn a_project_without_a_name_is_checked_and_started() {
    let folder = std::env::temp_dir().join(format!("hidl-unnamed-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let ask = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
        let done = command.args(args).arg(&folder).env("PATH", "").output().unwrap();
        (done.status.code(), String::from_utf8(done.stdout).unwrap() + &String::from_utf8(done.stderr).unwrap())
    };
    fs::write(folder.join("project.hor"), "project { entry: Tool.main }\n").unwrap();
    fs::write(folder.join("a.hor"), "namespace Tool;\nfunc main() {\n    println(\"here\");\n}\n").unwrap();
    let (checked, ran, built) = (ask(&["check"]), ask(&["run"]), ask(&["build"]));
    // The player starts a game, and there is none in an empty folder.
    fs::write(folder.join("project.hor"), "project { entry_scene: \"scenes/Main.scene.hor\" }\n").unwrap();
    let game = ask(&["run"]);
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(checked.0, Some(0), "{}", checked.1);
    assert_eq!(ran, (Some(0), "here\n".to_owned()));
    assert!(built.0 == Some(1) && built.1.contains("The project has no name for the program. Add `name: \"Shop\",` to"), "{}", built.1);
    assert!(!game.1.contains("R001"), "{}", game.1);
}
#[test]
fn a_run_asks_the_project_for_the_typing() {
    for args in [&["run", "--strict", "main.hor"][..], &["run", "--typing", "loose", "main.hor"]] {
        let (out, err) = cmd(ROOT, args, 1);
        assert!((out + &err).contains(&format!("Unknown option '{}' for `hidl run`", args[1])));
    }
}
/// A project with the tests of each case, and what `hidl test` says about them.
pub(crate) struct Tests(std::path::PathBuf);
impl Tests {
    pub(crate) fn new(name: &str, tests: &str) -> Self {
        Self::within("200ms", name, tests)
    }
    /// A project that gives its tests so much time.
    pub(crate) fn within(limit: &str, name: &str, tests: &str) -> Self {
        /// Two tests may take the same name, and each of them clears its folder away.
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("hidl-{name}-{}-{made}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let project = format!("project {{ name: \"small\", namespace: Small, version: 1.0.0, run: {{ test_limit: {limit} }} }}\n");
        fs::write(folder.join("project.hor"), project).unwrap();
        fs::write(folder.join("Tests.hor"), format!("namespace Small;\n{tests}")).unwrap();
        Self(folder)
    }
    pub(crate) fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let done = Command::new(env!("CARGO_BIN_EXE_hidl")).arg("test").args(args).current_dir(&self.0).output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap().replace("\r\n", "\n");
        (done.status.code(), text(done.stdout), text(done.stderr))
    }
    /// The lines of JSON, without how long a test took.
    pub(crate) fn lines(&self, args: &[&str]) -> Vec<serde_json::Value> {
        let (_, out, _) = self.run(&[&["--message-format", "json"], args].concat());
        let lines = out.lines().map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("{line}")));
        let mut lines: Vec<serde_json::Value> = lines.collect();
        for line in &mut lines {
            if let Some(took) = line.get_mut("ms") {
                assert!(took.take().is_u64());
            }
        }
        lines
    }
}
impl Drop for Tests {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// By the clock of the script and by that of the computer, and in calls that run beside the test.
#[test]
fn a_test_that_does_not_end_fails_at_its_line() {
    let tests = Tests::new(
        "late",
        "test \"a loop\" {
    var n = 0;
    while n >= 0 { n = 1 - n; }
    assert n > 0;
}
test \"a wait\" {
    await 300ms;
    assert true;
}
test \"many frames\" {
    while true { await 1fr; }

}
thread func spin(): int {
    var n = 0;
    while n >= 0 { n = 1 - n; }
    return n;
}
test \"a worker\" {
    let n = await spin();
    assert n == 1;
}
test \"in time\" {
    await 150ms;
    assert true;
}
",
    );
    let (code, out, err) = tests.run(&[]);
    assert_eq!((code, out.as_str()), (Some(1), "ok Tests.hor: in time\n1 passed, 4 failed\n"), "{err}");
    let said: Vec<_> = err.lines().collect();
    assert_eq!(
        said,
        [
            "FAIL Tests.hor: a loop",
            "  Tests.hor:4: timed out after 0.2 s while running",
            "FAIL Tests.hor: a wait",
            "  Tests.hor:8: timed out after 0.2 s while waiting",
            "FAIL Tests.hor: many frames",
            "  Tests.hor:12: timed out after 0.2 s while waiting",
            "FAIL Tests.hor: a worker",
            "  Tests.hor:21: timed out after 0.2 s while waiting",
        ]
    );
}

/// A call of the library that sleeps doesn't hear that the time is over.
#[test]
fn a_test_that_can_not_be_ended_ends_the_run() {
    let tests = Tests::new(
        "stuck",
        "test \"a good one\" { assert true; }
test \"one that sleeps\" { core.time.sleep_ms(60000); }
test \"one behind it\" { assert true; }
",
    );
    let began = std::time::Instant::now();
    let (code, out, err) = tests.run(&[]);
    assert!(began.elapsed().as_secs() < 30);
    assert_eq!((code, out.as_str()), (Some(1), "ok Tests.hor: a good one\n1 passed, 1 failed, 1 skipped\n"));
    assert!(err.starts_with("FAIL Tests.hor: one that sleeps\n  timed out after 0.2 s while in a library call that can't be stopped. The remaining tests were skipped"), "{err}");
}

/// Whoever reads the lines of JSON has to know which test said it, also of one that never ends and one with cases.
#[test]
fn what_a_test_printed_stands_in_its_line() {
    let tests = Tests::within(
        "2s",
        "printed",
        "test \"much\" { for n in 0..500 { println(n); } }
test \"cases\" (n: int in 0 to 5) { println($\"with {n}\"); assert n < 3; }
test \"a loop\" { println(\"so far\"); while true { } }
test \"one that sleeps\" { println(\"good night\"); core.time.sleep_ms(60000); }
",
    );
    let said = tests.lines(&[]);
    let printed = |at: usize| said[at]["printed"].as_str().unwrap_or_else(|| panic!("{}", said[at]));
    assert!(printed(0).starts_with("300\n301\n") && printed(0).ends_with("\n499"), "{}", printed(0));
    assert_eq!((printed(1), printed(2)), ("with 3", "so far"));
    assert_eq!(said.len(), 5);
    // What the library holds up has given nothing away yet or all of it, and the run goes on to its end either way.
    assert!(matches!(said[3]["printed"].as_str(), None | Some("good night")), "{}", said[3]);
}

/// The form that Hex reads.
#[test]
fn tests_are_told_as_json() {
    let tests = Tests::new(
        "json",
        "func half(n: int): int {
    if n % 2 != 0 { throw $\"{n} is odd\"; }
    return n / 2;
}
test \"half of four\" { println(\"Hello\"); assert half(4) == 2; }
test \"half of three\" { assert half(3) == 1; }
test \"a wrong half\" { assert half(4) == 3; }
test \"a fault\" { let none = 0; assert 1 / none == 0; }
",
    );
    let one = |name: &str, line: u32, result: &str, reason: serde_json::Value, at: serde_json::Value| {
        let printed = if name == "half of four" { "Hello".into() } else { serde_json::Value::Null };
        serde_json::json!({
            "test": name, "file": "Tests.hor", "line": line, "scene": null, "result": result, "ticks": null, "ms": null,
            "cases": null, "seed": null, "reason": reason, "at": at, "kept": null, "printed": printed,
        })
    };
    let null = serde_json::Value::Null;
    let at = |line: u32| serde_json::json!({ "file": "Tests.hor", "line": line });
    let said = tests.lines(&[]);
    assert_eq!(said[0], one("half of four", 6, "passed", null.clone(), null.clone()));
    assert_eq!(said[1], one("half of three", 7, "failed", "3 is odd".into(), at(3)));
    let sides = "`half(4) == 3` is false\n  left:  2\n  right: 3";
    assert_eq!(said[2], one("a wrong half", 8, "failed", sides.into(), at(8)));
    assert_eq!((&said[3]["result"], &said[3]["at"]), (&"failed".into(), &at(9)));
    assert_eq!(said[4], serde_json::json!({ "passed": 1, "failed": 3, "skipped": 0 }));
    assert_eq!(said.len(), 5);

    // What a test prints stands in its line and nowhere else, and people read the same in words.
    let (code, _, err) = tests.run(&["--message-format=json"]);
    assert_eq!((code, err.as_str()), (Some(1), ""));
    let (_, out, err) = tests.run(&["--only", "of three"]);
    assert_eq!((out.as_str(), err.as_str()), ("0 passed, 1 failed\n", "FAIL Tests.hor: half of three\n  Tests.hor:3: 3 is odd\n"));
}

#[test]
fn tests_are_listed_without_running_them() {
    let tests = Tests::new("list", "test \"one\" { println(\"ran\"); assert false; }\n\ntest \"another\" { assert true; }\n");
    let (code, out, err) = tests.run(&["--list"]);
    assert_eq!((code, out.as_str(), err.as_str()), (Some(0), "Tests.hor: one\nTests.hor: another\n", ""));
    let listed = |name: &str, line: u32| serde_json::json!({ "test": name, "file": "Tests.hor", "line": line, "scene": null });
    assert_eq!(tests.lines(&["--list"]), [listed("one", 2), listed("another", 4)]);
    assert_eq!(tests.lines(&["--list", "--only", "other"]), [listed("another", 4)]);
    assert!(tests.lines(&["--list", "--only", "nothing"]).is_empty());

    // A whole sentence is that test alone.
    let more = "test \"the gate\" { }\ntest \"the gate opens\" { }\ntest \"the gate opens twice\" { }\n";
    fs::write(tests.0.join("More.hor"), format!("namespace Small;\n{more}")).unwrap();
    let names = |only: &str, file: &str| -> Vec<String> {
        let lines = tests.lines(&["--list", "--only", only, file]);
        lines.iter().map(|line| line["test"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(names("the gate opens", "."), ["the gate opens"]);
    assert_eq!(names("gate opens", "More.hor"), ["the gate opens", "the gate opens twice"]);
    assert_eq!(names("the gate opens", "Tests.hor"), [""; 0]);

    // Mistakes come as `hidl check` tells them, all at once.
    fs::write(tests.0.join("Tests.hor"), "namespace Small;\ntest \"one\" { assert 1; }\ntest \"another\" { assert \"x\"; }\n").unwrap();
    let codes: Vec<_> = tests.lines(&["--list"]).iter().map(|line| (line["code"].clone(), line["line"].clone())).collect();
    assert_eq!(codes, [("T010".into(), 2.into()), ("T010".into(), 3.into())]);
}

/// What stops a check before it reads a script comes in the same form as what is wrong with one.
#[test]
fn a_wrong_project_is_told_in_json_too() {
    let folder = std::env::temp_dir().join(format!("hidl-json-project-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let said = |manifest: &str, more: &[&str]| -> Vec<serde_json::Value> {
        fs::write(folder.join("project.hor"), manifest).unwrap();
        let (out, err) = cmd(folder.to_str().unwrap(), &[&["check", "--message-format", "json"], more].concat(), 1);
        assert_eq!(err, "", "{manifest}");
        out.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let one = said("project { name: \"m\", namespace: M, version: 0.1.0, entyr: M.main }", &[]);
    assert_eq!(one.len(), 1, "{one:?}");
    assert_eq!((&one[0]["code"], &one[0]["severity"]), (&"C006".into(), &"error".into()));
    assert_eq!((&one[0]["file"], &one[0]["line"], &one[0]["col"], &one[0]["end_col"]), (&"project.hor".into(), &1.into(), &52.into(), &57.into()));
    let needs = said("project { name: \"m\", namespace: M, version: 0.1.0, dependencies: { tools: 1.0.0 } }", &[]);
    assert!(needs[0]["message"].as_str().unwrap().contains("tools"), "{needs:?}");
    let gone = said("project { }", &["nowhere"]);
    assert!(gone[0]["file"].is_null() && gone[0]["message"].as_str().unwrap().contains("nowhere"), "{gone:?}");
    fs::remove_dir_all(folder).unwrap();
}

/// The skills lie beside the program, so this one runs a copy of it with a folder of its own.
#[test]
fn the_skills_are_found_beside_the_program() {
    let folder = std::env::temp_dir().join(format!("hidl-skills-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let program = folder.join(format!("hidl{}", std::env::consts::EXE_SUFFIX));
    // Linux doesn't start a copy while a program that another test starts still holds it open for writing. A link was never open.
    if fs::hard_link(env!("CARGO_BIN_EXE_hidl"), &program).is_err() {
        fs::copy(env!("CARGO_BIN_EXE_hidl"), &program).unwrap();
    }
    let run = |args: &[&str]| {
        let out = Command::new(&program).arg("skill").args(args).output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
    };
    let (code, out, err) = run(&[]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(err.contains("No skills found in"), "{err}");

    for (name, text) in [("hidl", "# HIDL\n"), ("horizon-games", "# Games\n")] {
        fs::create_dir_all(folder.join("skills").join(name)).unwrap();
        fs::write(folder.join("skills").join(name).join("SKILL.md"), text).unwrap();
    }
    let (code, out, _) = run(&[]);
    assert_eq!((code, Path::new(out.trim_end())), (Some(0), &*folder.join("skills")));
    assert_eq!(run(&["hidl"]), (Some(0), "# HIDL\n".into(), String::new()));
    let (code, _, err) = run(&["horizon-game"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("Did you mean 'horizon-games'?") && err.contains("Available: hidl, horizon-games"), "{err}");
    fs::remove_dir_all(folder).unwrap();
}

/// The answer of a server had a function in it, so the check let it through and it failed when the thread was done.
#[test]
fn an_answer_of_a_server_comes_back_from_a_thread() {
    let folder = std::env::temp_dir().join(format!("hidl-answers-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let script = "thread func ask(url: text): HttpResponse { return http.get(url); }
thread func calls(): list<dynamic> { return [() => 1]; }
func main() {
    let server = http.serve(\"127.0.0.1:0\", new { \"GET /\": req => http.json_response(200, new { coins: 3 }) });
    let answer = await ask(server.url);
    println($\"{answer.status} {answer.json().coins} {answer.body.length > 0}\");
    server.close();
    println(try await calls() else \"no functions\");
}
";
    std::fs::write(folder.join("ask.hor"), script).unwrap();
    let (out, _) = cmd(folder.to_str().unwrap(), &["run", "ask.hor"], 0);
    assert_eq!(out, "200 3 true\nno functions\n");
    std::fs::remove_dir_all(folder).unwrap();
}
