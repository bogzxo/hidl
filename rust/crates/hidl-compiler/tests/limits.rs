//! The range of what is declared, `current: int in 0 to max`: what of it is wrong before the program runs.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

/// The place, the code and the text of each mistake.
fn mistakes(source: &str) -> Vec<(String, &'static str, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let wrong = output.diagnostics.iter().filter(|one| one.severity.is_error());
    let mut all: Vec<_> = wrong.map(|one| (one.site.span.text(source).unwrap().to_owned(), one.code, one.message.clone())).collect();
    assert!(output.program.is_some() == all.is_empty(), "{source}\n{:?}", output.diagnostics);
    all.sort();
    all
}

#[track_caller]
fn fine(source: &str) {
    assert_eq!(mistakes(source), [], "{source}");
}

#[track_caller]
fn wrong(source: &str, place: &str, code: &str, says: &str) {
    let all = mistakes(source);
    let [(at, own, message)] = &all[..] else { panic!("{source}\n{all:?}") };
    assert_eq!((at.as_str(), *own), (place, code), "{source} {message}");
    assert!(message.contains(says), "{source}\n{message}");
}

#[test]
fn a_range_may_stand_behind_the_type_of_everything_that_gets_a_value() {
    for source in [
        "struct Health { max: int in 1 to 30 = 6, current: int in 0 to max = max }",
        "component Health { max: int in 1 to 30 = 6, current: int in 0 to max = max }",
        "class Bar { public: let max: int in 1 to 30 = 6; var now: float in 0.0 to 1.0 = 0.5; }",
        "behaviour Door(speed: f32 in 0.5 to 20 = 3) { var open: float in 0.. = 0; }",
        "func paid(count: int in 1 to 9, each: int in 1..100 = 2): int in 0.. => count * each;",
        "let twice = (n: int in 0 to 5) => n * 2;",
        "const MOST = 9; var level: int in 1 to MOST = MOST;",
        "var maybe: int? in 1 to 3 = null;",
        "var wait: duration in 0.5s to 2s = 700ms;",
        "var turn: angle in -90deg to 90deg = 0deg;",
        "var hold: frames in 1fr.. = 3fr;",
        "var wide: length in 0px to 40px = 8px;",
        "union Shape { dot, circle(r: float in 0 to 5) } let shape = Shape.circle(2);",
        "func f() { var speed: int in 0 to 10 = 3; speed = 4; print(speed); }",
        // Nobody can say that before the program runs.
        "var top = 3; func set(n: int) { top = n; } var level: int in 0 to top = 9;",
        "class Shop { public: var items: list<int> = []; var chosen: int in 0 to this.items.length - 1 = -1; }",
    ] {
        fine(source);
    }
}

#[test]
fn a_known_number_outside_of_the_range_is_a_mistake() {
    for (source, place, says) in [
        ("var a: int in 1 to 6 = 7;", "7", "'a' goes from 1 to 6, and 7 is outside of that."),
        ("var a: int in 1..6 = 6;", "6", "'a' is at least 1 and less than 6, and 6 is outside of that."),
        ("var a: float in 0.. = -0.5;", "-0.5", "'a' is at least 0, and -0.5 is outside of that."),
        ("const MOST = 9; var a: int in 1 to MOST = 10;", "10", "'a' goes from 1 to MOST, which is 9, and 10 is outside of that."),
        ("const HIGH = 12; var a: int in 1 to 9 = HIGH;", "HIGH", "and 12 is outside of that."),
        ("struct P { x: int in 0 to 2 } let p = P { x: 3 };", "3", "'x' goes from 0 to 2, and 3 is outside of that."),
        ("struct P { x: int in 0 to 2 } let p = P { x: 1 }; let q = p with { x: 4 };", "4", "'x' goes from 0 to 2"),
        ("struct P { x: float in 0 to 0.5 = 0.7 }", "0.7", "'x' goes from 0 to 0.5"),
        ("component P { speed: f32 in 240 to 1_000 = 4560 }", "4560", "'speed' goes from 240 to 1_000"),
        ("class P { public: var x: int in 0 to 2 = 1; } func f(p: P) { p.x = 5; }", "5", "'x' goes from 0 to 2"),
        ("class P { public: var x: int in 0 to 2 = 1; func f() { this.x = -1; } }", "-1", "'x' goes from 0 to 2"),
        ("class P { public: var y = 3; var x: int in 0 to this.y = 1; func f() { this.x = -1; } }", "-1", "'x' goes from 0 to this.y, and -1"),
        ("func f(n: int in 1 to 6) { print(n); } func g() { f(0); }", "0", "'n' goes from 1 to 6"),
        ("func f(a: int, n: int in 1 to 6 = 2) { print(a + n); } func g() { f(0, n: 7); }", "7", "'n' goes from 1 to 6"),
        ("class P(n: int in 1 to 6) { } func g() { P(9); }", "9", "'n' goes from 1 to 6"),
        ("func f(): int in 1 to 6 => 7;", "7", "The result of f goes from 1 to 6"),
        ("func f(a: bool): int in 1 to 6 { if a { return 0; } 3 }", "0", "The result of f goes from 1 to 6"),
        ("func f(a: bool) { let n: int in 1 to 6 = a ? 3 : 8; print(n); }", "8", "'n' goes from 1 to 6"),
        ("func f(a: int) { let n: int in 1 to 6 = match a { 1 => 3, _ => 8 }; print(n); }", "8", "'n' goes from 1 to 6"),
        ("var wait: duration in 0.5s to 2s = 100ms;", "100ms", "'wait' goes from 0.5s to 2s"),
        ("union Shape { circle(r: float in 0 to 5) } let shape = Shape.circle(9);", "9", "'r' goes from 0 to 5"),
    ] {
        wrong(source, place, "T010", says);
    }
}

#[test]
fn a_range_that_can_not_be_is_a_mistake() {
    for (source, place, code, says) in [
        ("var a: int in 5 to 1 = 3;", "in 5 to 1", "T010", "Nothing lies in `5 to 1`"),
        ("var a: int in 3..3 = 3;", "in 3..3", "T010", "Nothing lies in `3..3`"),
        ("var a: text in 1 to 3 = \"a\";", "in 1 to 3", "T010", "A range is for one number, and 'a' is text."),
        ("var a: list<int> in 1 to 3 = [];", "in 1 to 3", "T010", "Make a struct with a field that has the range"),
        ("var a: int in 1 to \"b\" = 1;", "\"b\"", "T010", "Expected int, found text"),
        ("var a: int in 0.5 to 3 = 1;", "0.5", "T010", "Expected int, found float"),
        ("var a: int in 0s to 3s = 1;", "0s", "T010", "Expected int, found duration"),
        ("func f(most: int?) { let a: int in 0 to most = 1; print(a); }", "most", "T016", "may be null"),
        ("behaviour Door { on tick(dt: float in 0 to 1) { print(dt); } }", "in 0 to 1", "T010", "The engine calls `on tick`"),
        ("interface Hurts { func hurt(by: int in 0 to 5); }", "in 0 to 5", "T010", "`hurt` has no body here"),
        ("class P(most: int) { public: var x: int in 0 to most = 0; }", "most", "T010", "Keep it in a field"),
    ] {
        wrong(source, place, code, says);
    }
}

#[test]
fn the_end_of_a_range_only_asks() {
    let around = "var n = 1; var held = () => 3;
        func next(): int { n += 1; n } func again(): int => next(); func by_chance(): int => core.random.int(1, 6);
        func total(xs: list<int>): int { var sum = 0; for x in xs { sum += x; } sum }
        func evens(xs: list<int>): int { var all: list<int> = []; for x in xs { if x % 2 == 0 { all.push(x); } } all.length }
        func loud(n: int): int { print(n); n }
        async func late(): int { await 1s; 3 }
        class Bag { public: var items: list<int> = [1]; func most(): int => this.items.length; func take(): int => this.items.pop() ?? 0; }
        ";
    let end = |end: &str| format!("{around}func f(xs: list<int>, bag: Bag) {{ let a: int in 0 to {end} = 0; print(a); }}");
    for fine_one in ["n", "xs.length", "total(xs)", "evens(xs) + 1", "loud(4)", "bag.most()", "max(n, 4)", "floor(2.5) as int", "xs.filter(x => x > 2).length"] {
        fine(&end(fine_one));
    }
    for (one, says) in [
        ("next()", "`next()` changes something."),
        ("again()", "`again()` changes something."),
        ("by_chance()", "`by_chance()` gives something else each time."),
        ("core.random.int(1, 6)", "`core.random.int(1, 6)` gives something else each time."),
        ("held()", "calls what a variable holds"),
        ("await late()", "`await late()` waits."),
        ("bag.take()", "`bag.take()` changes something."),
        ("(xs.pop() ?? 0)", "`xs.pop()` changes something."),
        ("core.time.now_ms()", "reaches out of the program"),
        ("Bag().most()", "`Bag()` makes an object."),
    ] {
        // The mark stands where the sentence points, and not below everything around it.
        wrong(&end(one), says.split('`').nth(1).unwrap_or(one), "T025", says);
    }
}

/// An engine asks for the default of a field to tell which ones a scene has to give.
#[test]
fn the_range_of_a_field_is_not_its_default() {
    let source = "component Health { max: int in 1 to 30 = 6, current: int in 0 to max = max, armor: int in 0 to 5 }";
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let program = output.program.unwrap_or_else(|| panic!("{:?}", output.diagnostics));
    let fields = &program.gameplay().components[0].fields;
    let defaults: Vec<_> = fields.iter().map(|field| (field.name.as_str(), field.ty.as_deref(), field.default.as_deref())).collect();
    assert_eq!(defaults, [("max", Some("int"), Some("6")), ("current", Some("int"), Some("max")), ("armor", Some("int"), None)]);
}
