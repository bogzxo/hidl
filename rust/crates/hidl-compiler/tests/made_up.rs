//! What a test with parameters can be given.
use hidl_compiler::{Module, Profile, Severity, TypingMode, compile_report};

fn told(source: &str, typing: TypingMode) -> Vec<(String, &'static str, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, typing);
    let told = output.diagnostics.iter().filter(|one| one.severity != Severity::Hint);
    told.map(|one| (one.site.span.text(source).unwrap().to_owned(), one.code, one.message.clone())).collect()
}

#[test]
fn everything_that_is_made_of_plain_values_can_be_made_up() {
    let declared = "union Mood { calm, angry(how: int) }
        union Shape { circle(radius: float), group(all: list<Shape>), pair(left: Shape, right: Shape) }
        struct Span { from: int, to: int in from to 100 }
        struct Node { value: Span, next: Node?, mood: Mood = Mood.calm }
        component Health { most: int = 9, current: int in 0 to most = most }
        type Percent = int in 0 to 100;
        type Pace = float;";
    for ty in [
        "int", "float", "f32", "bool", "text", "vec2", "vec3", "vec4", "duration", "angle", "int?", "list<int>", "list<list<text>>", "Mood",
        "Shape", "Span", "Node", "Node?", "list<Node>", "Health", "Percent", "Pace", "int in 1 to 64", "float in 0 to 1", "duration in 0s to 5s",
    ] {
        for typing in [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict] {
            let source = format!("{declared}\ntest \"a\" (it: {ty}) {{ assert $\"{{it}}\" != \"?\"; }}");
            assert_eq!(told(&source, typing), [], "{source}");
        }
    }
}

#[test]
fn an_end_can_be_a_parameter_in_front() {
    let source = "const MOST = 9;
        func half(n: int): int => n / 2;
        test \"a\" (size: int in 1 to MOST, at: int in 0..size, far: int in half(at) to size + MOST) { assert at < size + far; }";
    assert_eq!(told(source, TypingMode::Checked), []);
}

#[test]
fn what_nobody_can_make_up_is_an_error_at_its_type() {
    let declared = "class Door { public: var is_open = false; }
        struct Room { name: text, door: Door }
        struct House { rooms: list<Room> }
        struct Pair<A> { left: A, right: A }
        union Way { none, through(door: Door) }
        union Loose { none, any(value) }";
    for (ty, says) in [
        ("Door", "can't generate a `Door`. Supported: numbers"),
        ("Door?", "can't generate a `Door`."),
        ("Room", "can't generate `Door`, the type of `it.door`,"),
        ("House", "can't generate `Door`, the type of `it.rooms.door`,"),
        ("Way", "can't generate `Door`, the type of `it.through.door`,"),
        ("Loose", "can't generate `dynamic`, the type of `it.any.value`,"),
        ("Pair<int>", "a `Pair<int>`."),
        ("map<text, int>", "a `map<text,int>`."),
        ("func(int): int", "a `func(int):int`."),
    ] {
        let source = format!("{declared}\ntest \"a\" (it: {ty}) {{ assert it != null; }}");
        let all = told(&source, TypingMode::Loose);
        let found = all.iter().find(|(at, code, message)| at == ty && *code == "T010" && message.contains(says));
        assert!(found.is_some(), "{ty}: {all:?}");
    }
}

#[test]
fn a_parameter_of_a_test_has_a_type_and_nothing_to_begin_with() {
    for (source, at, says) in [
        ("test \"a\" (size) { assert size > 0; }", "size", "requires the type: `size: int in 1 to 64`"),
        ("test \"a\" (size: int = 3) { assert size > 0; }", "3", "The default value of 'size' is never used"),
    ] {
        let all = told(source, TypingMode::Loose);
        assert!(matches!(&all[..], [(place, "T010", message)] if place == at && message.contains(says)), "{source}: {all:?}");
    }
}
