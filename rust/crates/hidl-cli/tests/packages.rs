use std::process::{Command, Output};

fn check(roots: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hidl"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
        .args(["check", "--packages"])
        .args(roots)
        .output()
        .unwrap()
}

#[test]
fn explicit_roots_static_manifest_and_nested_package_boundary() {
    let ok = check(&["app", "library"]);
    assert!(ok.status.success(), "{:?}", ok.stderr);
    assert_eq!(
        String::from_utf8(ok.stdout).unwrap().trim(),
        "Resolved 2 packages, 2 modules"
    );
    let missing = check(&["app"]);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8(missing.stderr)
            .unwrap()
            .contains("Missing dependency 'lib' at 1.0.0")
    );
}
#[test]
fn stable_visibility_diagnostic() {
    let bad = check(&["bad", "library"]);
    assert!(!bad.status.success());
    assert_eq!(bad.stderr, check(&["library", "bad"]).stderr);
    assert_eq!(
        String::from_utf8(bad.stderr).unwrap().replace("\r\n", "\n"),
        "bad/bad.hor:1:19: error[R002]: 'hidden' isn't public, so nobody outside of its file or its package can use it\n1 | using Core.Items.{hidden};\n  |                   ^^^^^^\n  related library/items.hor:1:36\n"
    );
}
