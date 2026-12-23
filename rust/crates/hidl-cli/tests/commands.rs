use std::{path::Path, process::Command};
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
#[test]
fn typed_project_and_args() {
    for root in ["tool", "tool/project.hor"] {
        assert_eq!(
            cmd(".", &["run", root, "library", "--", "a", "--flag"], 4),
            ("".into(), "".into())
        );
        assert_eq!(
            cmd(".", &["test", root, "library"], 0).0,
            "ok tool/start.hor::test_external\nok tool/start.hor::test_text\n2 passed, 0 failed\n"
        );
    }
    assert_eq!(cmd("library", &["check"], 0).0, "Checked 1 modules\n");
    bad(&["run", "library"], "missing entry reference");
}
#[test]
fn invalid_references_and_missing_dependency() {
    bad(&["check", "not_fn"], "T007");
    bad(&["run", "bad_entry"], "qualified function reference");
    bad(&["run", "missing_entry"], "R001");
    bad(&["run", "private_entry"], "R002");
    bad(&["run", "tool"], "Missing dependency");
    bad(&["run", "app", "library"], "unknown_hook");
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
        "ok tests.hor::test_one\nok tests.hor::test_two\nok tests.hor::test_after\n3 passed, 2 failed\n"
    );
    assert!(
        err.contains("test_false: returned false")
            && err.contains("test_fault:")
            && err.contains("V001"),
        "{err}"
    );
    bad(&["test", "scripts/bad_test.hor"], "T007");
    bad(&["test", "scripts/trap.hor"], "no test_");
}
#[test]
fn formatter_is_non_destructive() {
    let path = Path::new(ROOT).join("scripts/format.hor");
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        cmd(".", &["fmt", "scripts/format.hor"], 0).0,
        "// preserve me\nfunc main(): int => 1 + 2;\n"
    );
    bad(
        &["fmt", "--check", "scripts/format.hor"],
        "needs formatting",
    );
    bad(&["fmt", "scripts/wrong.hor"], "wrong.hor:");
    assert_eq!(before, std::fs::read(&path).unwrap());
}
#[test]
fn help_and_argument_errors() {
    assert!(cmd(".", &["--help"], 0).0.contains("hidl migrate"));
    bad(&["run", "--unsafe"], "hidl run");
    bad(&["check", "--packages"], "hidl check");
}

#[test]
fn staging_on_the_cli() {
    cmd(".", &["run", "scripts/stage.hor"], 12);
    let dir = "../../../../../docs/spec/v1/examples";
    cmd(dir, &["check", "arithmetic.hor"], 0);
    cmd(dir, &["run", "legacy_path.hor"], 0);
    let err = cmd(dir, &["check", "budget.hor"], 1).1;
    assert!(err.contains("C002") && err.contains("spin"), "{err}");
}

#[test]
fn a_loop_over_a_typed_list_has_no_fallback_note() {
    let out = cmd(".", &["check", "--perf-report", "typed_lists"], 0).0;
    let notes: Vec<&str> = out.lines().filter(|l| l.contains("P016]")).collect();
    // Text elements stay with the interpreter, instances do not.
    let noted = |name| notes.iter().any(|l| l.contains(name));
    assert!(noted("::join ") && !noted("::tick "), "{out}");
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
        err.contains("hot.hor:7:") && err.contains("[P007]"),
        "{out} {err}"
    );
    assert!(!out.contains(" 0 P-series"), "{out}");
    // A plain check stays quiet about performance.
    let (_, err) = cmd(".", &["check", "perf_project"], 0);
    assert!(!err.contains("P007"), "{err}");
}

#[test]
fn for_walks_a_frozen_list_on_the_caller_and_on_a_worker() {
    for mode in ["--vm", "--aot"] {
        cmd(".", &["run", "scripts/frozen.hor", mode], 36);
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
    while (!job.done) { await one(); }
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
