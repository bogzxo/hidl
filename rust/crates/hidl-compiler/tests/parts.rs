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
        "Only one component can be set at a time: `",
    );
    refuses(
        "func f() { var a: vec2 = vec2(1, 2); a.x = \"b\"; }",
        "Expected f32, found text",
    );
    refuses(
        "func at(): vec2 => vec2(1, 2); func f() { at().x = 3; }",
        "`at()` returns a copy",
    );
    refuses(
        "struct Spot { at: vec2 } func f() { var spot: Spot = { at: vec2(1, 2) }; spot.at.x += 3; }",
        "`spot = spot with { at: vec2(spot.at.x + 3, spot.at.y) }`",
    );
    refuses(
        "struct Spot { at: vec2? } func f() { var spot = Spot { at: vec2(1, 2) }; spot.at.y = 3; }",
        "`spot = spot with { at: vec2(spot.at.x, 3) }`",
    );
    refuses(
        "struct Spot { at: (int, int) } func f() { var spot = Spot { at: (1, 2) }; spot.at.x = 3; }",
        "Fields of a struct can't be changed. Create a new one with `",
    );
    // The type makes a copy of a component, and nobody sees what changes in that.
    refuses(
        "component Health { current: int = 2 } func hurt(of: Health) { of.current -= 1; }",
        "The type `Health` makes `of` a copy of the component",
    );
    refuses(
        "component Spot { at: vec2 = vec2(1, 2) } func f(of: Spot) { of.at.x = 3; }",
        "makes `of` a copy of the component",
    );
    refuses(
        "func f() { var a: quat = quat.identity; a.x = 3; }",
        "A rotation can only be replaced as a whole",
    );
    refuses(
        "class A { public: var at: vec2 = vec2(1, 2); } func f(a: A?) { a?.at = vec2(1, 2); }",
        "`?.` can't be assigned to",
    );
}

/// Only the struct keeps what it holds. An object in it is changed as anywhere else.
#[test]
fn a_part_of_an_object_in_a_struct_can_change() {
    let mover = "class Mover { public: var x: f32 = 1; var at: vec2 = vec2(1, 2); }";
    for ty in ["Mover", "Mover?", "dynamic"] {
        for change in ["held.mover.x = 3;", "held.mover.x += 3;", "held.mover.at.x = 3;"] {
            let source = |change: &str| format!("{mover} struct Held {{ mover: {ty} }} func f() {{ var held = Held {{ mover: Mover() }}; {change} }}");
            let asked = source(&format!("if held.mover != null {{ {change} }}"));
            assert_eq!(errors(&asked, TypingMode::Loose), [""; 0], "{asked}");
            // What may be missing is asked for first.
            let found = errors(&source(change), TypingMode::Loose);
            assert_eq!(found.iter().filter(|one| one.starts_with("T016 'held.mover' can be null")).count(), usize::from(ty == "Mover?"), "{change} {found:?}");
            assert_eq!(found.len(), usize::from(ty == "Mover?"), "{change} {found:?}");
        }
    }
}
