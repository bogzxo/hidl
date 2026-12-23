//! In strict mode a `T?` is checked for `null` before one of its members is read. Every way of checking counts.
use std::{fs, process::Command};

/// The lines of `source` that `hidl check --typing strict` finds a missing check in.
fn unchecked(name: &str, source: &str) -> Vec<usize> {
    let file = std::env::temp_dir().join(format!("hidl-nulls-{name}-{}.hor", std::process::id()));
    fs::write(&file, source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
    let output = command
        .args(["check", "--typing", "strict"])
        .arg(&file)
        .output()
        .unwrap();
    fs::remove_file(&file).unwrap();
    let said = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    let mut lines = Vec::new();
    for line in said.lines().filter(|line| line.contains("error")) {
        assert!(line.contains("T016"), "{said}");
        let line = line.split_once(".hor:").unwrap().1;
        lines.push(line.split(':').next().unwrap().parse().unwrap());
    }
    lines
}

const BOX: &str = "struct Box { label: text }
func find(): Box? => null;
";

#[test]
fn every_check_for_null_counts() {
    let source = r#"
func early(b: Box?): text { if b == null { return "none"; } b.label }
func early_short(b: Box?): text { if (b == null) return "none"; b.label }
func choice(b: Box?): text => b != null ? b.label : "none";
func other_way(b: Box?): text { if b == null { "none" } else { b.label } }
func both(a: Box?, b: Box?): bool => a != null && b != null && a.label == b.label;
func either(b: Box?): bool => b == null || b.label == "";
func safe(b: Box?): text => b?.label ?? "none";
func same_name(b: Box): text => b.label;
func filled(b: Box?): text { var b2: Box? = b; if b2 == null { b2 = Box { label: "new" }; } b2.label }
func loops(): int {
    var b: Box? = find();
    var n = 0;
    while b != null { n += b.label.length; b = find(); }
    for i in 0..3 {
        let one: Box? = find();
        if one == null { continue; }
        n += one.label.length;
    }
    n
}
func arms(b: Box?): text => match b { null => "none", _ => b.label };
func lambda(b: Box?): dynamic { if b == null { return null; } () => b.label }
"#;
    assert_eq!(unchecked("counts", &(BOX.to_owned() + source)), []);
}

#[test]
fn what_is_not_checked_is_reported() {
    let source = r#"func plain(b: Box?): text => b.label;
func too_late(b: Box?): text { let l = b.label; if b == null { return ""; } l }
func wrong_way(b: Box?): text { if b == null { return b.label; } "" }
func gone_again(b: Box?): text { if b == null { return ""; } var c: Box? = b; c = find(); c.label }
func one_way(b: Box?, x: bool): text { if x { if b == null { return ""; } } b.label }
func after_a_turn(): int {
    var b: Box? = Box { label: "a" }; var n = 0;
    for i in 0..2 {
        n += b.label.length;
        b = null;
    }
    n
}
"#;
    let found = unchecked("reported", &(BOX.to_owned() + source));
    assert_eq!(found, [3, 4, 5, 6, 7, 11]);
}
