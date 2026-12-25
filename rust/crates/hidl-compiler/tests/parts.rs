//! What is refused of `velocity.x = 1`, and with which words.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

fn errors(source: &str, mode: TypingMode) -> Vec<String> {
    let output = compile_report(
        &[Module {
            path: "t.hor",
            source,
        }],
        Profile::Debug,
        mode,
    );
    let errors = output
        .diagnostics
        .into_iter()
        .filter(|d| d.severity.is_error());
    errors.map(|d| format!("{} {}", d.code, d.told())).collect()
}

fn refuses(source: &str, says: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(source, mode);
        assert!(
            found.len() == 1 && found[0].contains(says),
            "{source}\n{found:?}"
        );
    }
}

#[test]
fn a_part_that_cannot_change_is_refused_in_the_check() {
    refuses(
        "func f() { let a: vec2 = vec2(1, 2); a.x = 3; }",
        "Only a `var` can be changed",
    );
    refuses(
        "func f(a: vec2) { a.x = 3; }",
        "Only a `var` can be changed",
    );
    refuses(
        "func f() { var a: vec2 = vec2(1, 2); a.z = 3; }",
        "vec2 has no member 'z'",
    );
    refuses(
        "func f() { var a: vec2 = vec2(1, 2); a.xy = 3; }",
        "One part is set at a time",
    );
    refuses(
        "func f() { var a: vec2 = vec2(1, 2); a.x = \"b\"; }",
        "Expected f32, found text",
    );
    refuses(
        "func at(): vec2 => vec2(1, 2); func f() { at().x = 3; }",
        "`at()` gives a copy",
    );
    refuses(
        "struct Spot { at: vec2 } func f() { var spot: Spot = { at: vec2(1, 2) }; spot.at.x += 3; }",
        "`spot = spot with { at: vec2(spot.at.x + 3, spot.at.y) }`",
    );
    refuses(
        "func f() { var a: quat = quat.identity; a.x = 3; }",
        "A rotation is changed as a whole",
    );
    refuses(
        "class A { public: var at: vec2 = vec2(1, 2); } func f(a: A?) { a?.at = vec2(1, 2); }",
        "`?.` only reads",
    );
}
