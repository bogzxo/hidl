use std::process::{Command, Output};

fn migrate(path: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hidl"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/legacy"))
        .args(["migrate", path])
        .output()
        .unwrap()
}

#[test]
fn output_and_review_notes_are_separate() {
    let result = migrate("old.hor");
    assert!(result.status.success());
    let source = String::from_utf8(result.stdout)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        source,
        "let title = $\"Hello {name}\";\nvar ticks = 0;\nticks += 1;\n"
    );
    let log = String::from_utf8(result.stderr).unwrap();
    assert!(log.contains("old.hor:1 Change Converted backtick template"));
    assert!(log.contains("Review") && log.contains("'name'"));
}
#[test]
fn errors_do_not_publish_partial_source() {
    let bad = migrate("error.hor");
    assert!(!bad.status.success());
    assert!(bad.stdout.is_empty());
    assert!(
        String::from_utf8(bad.stderr)
            .unwrap()
            .contains("preprocessor branch")
    );
    assert!(migrate("old.hor").status.success());
}
