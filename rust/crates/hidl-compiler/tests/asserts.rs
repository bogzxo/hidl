//! Tests, `test "the gate opens" { … }`, and `assert`: what of them is wrong, and what the lines behind an `assert` know.
use hidl_compiler::{Module, Profile, Severity, TypingMode, compile_report};

/// The place, the code, the text and the proposal of each message of these.
fn told(source: &str, severity: Severity) -> Vec<(String, &'static str, String, Option<String>)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let of_kind = output.diagnostics.iter().filter(|one| one.severity == severity);
    let all = of_kind.map(|one| {
        let instead = one.fixes.first().map(|fix| fix.edits[0].1.clone());
        (one.site.span.text(source).unwrap().to_owned(), one.code, one.message.clone(), instead)
    });
    all.collect()
}

#[track_caller]
fn fine(source: &str) {
    assert_eq!(told(source, Severity::Error), [], "{source}");
    assert_eq!(told(source, Severity::Warning), [], "{source}");
}

#[track_caller]
fn wrong(source: &str, place: &str, code: &str, says: &str) -> Option<String> {
    let all = told(source, Severity::Error);
    let [(at, own, message, instead)] = &all[..] else { panic!("{source}\n{all:?}") };
    assert_eq!((at.as_str(), *own), (place, code), "{source} {message}");
    assert!(message.contains(says), "{source}\n{message}");
    instead.clone()
}

const DOG: &str = "open class Animal { public: open func name(): text => \"\"; } class Dog : Animal { public: func bark(): int => 3; }\n";

#[test]
fn a_test_is_a_sentence_and_what_has_to_be_so() {
    for source in [
        "test \"one and one\" { assert 1 + 1 == 2; }",
        "test \"it waits\" { await 1s; assert true, \"time goes on\"; }",
        "test \"it leaves\" { if 1 > 2 { return; } assert 2 > 1; }",
        "func check(n: int) { assert n > 0, $\"{n} is too small\"; } test \"a call is enough\" { check(3); }",
        // Two files may say the same, and none of these is the name of anything.
        "test \"a\" { assert true; } func a(): int => 1; test \"a()\" { assert a() == 1; }",
        // Only a test may do something there.
        "test \"a push\" { let all = [1]; assert all.pop() == 1; }",
        "var test = 3; func f(assert: int): int { let test = assert; test + assert }",
        "struct S { test: int, assert: bool = false } let s = S { test: 3 }; let n = s.assert;",
        // What only begins like one is called somewhere.
        "func test_beep(): bool => true; let is_loud = test_beep();",
        "func test_all(names: list<text>): int => names.length;",
    ] {
        fine(source);
    }
    // Two packages of the engine's names aren't in the way.
    let files = [("a.hor", "namespace A; test \"it works\" { assert true; }"), ("b.hor", "namespace A; test \"it works\" { assert true; }")];
    let modules = files.map(|(path, source)| Module { path, source });
    let output = compile_report(&modules, Profile::Debug, TypingMode::Checked);
    assert!(output.program.is_some(), "{:?}", output.diagnostics);
}

#[test]
fn what_is_wrong_with_a_test_is_said_once() {
    let instead = wrong("test \"a sum\" { let n = 3; return n == 3; }", "return n == 3;", "T010", "Tests have no return value. Use `assert`, for example `assert");
    assert_eq!(instead.as_deref(), Some("assert n == 3;"));
    let instead = wrong("test \"a sum\" { if 1 > 2 { return true; } assert 1 < 2; }", "return true;", "T010", "Tests have no return value. Use `return;` to end a test.");
    assert_eq!(instead.as_deref(), Some("return;"));
    let instead = wrong("test \"a sum\" { let n = 3; n == 3 }", "n == 3", "T010", "The result of this comparison isn't used");
    assert_eq!(instead.as_deref(), Some("assert n == 3;"));
    let instead = wrong("test \"a sum\" { let n = 3; n == 3; assert n > 1; }", "n == 3", "T010", "The result of this comparison isn't used");
    assert_eq!(instead.as_deref(), Some("assert n == 3"));
    wrong("test \"a\" { assert true; } test \"a\" { assert true; }", "\"a\"", "R003", "Duplicate test \"a\"");
    wrong("test \"a\" { assert 3; }", "3", "T010", "bool");
    wrong("test \"a\" { assert true, 3; }", "3", "T010", "text");

    let warned = told("test \"a sum\" { let n = 3; println(\"\"); }", Severity::Warning);
    assert!(warned.iter().all(|one| one.1 != "W024"), "{warned:?}");
    let warned = told("test \"a sum\" { }", Severity::Warning);
    assert!(matches!(&warned[..], [(at, "W024", ..)] if at == "\"a sum\""), "{warned:?}");
    let warned = told("func test_the_sum_is_right(): bool => 1 + 1 == 2;", Severity::Warning);
    let [(at, "W023", message, None)] = &warned[..] else { panic!("{warned:?}") };
    assert!(at == "test_the_sum_is_right" && message.contains("`test \"the sum is right\" { … }`"), "{message}");
}

/// A published game leaves these lines out, so they can't be needed for anything.
#[test]
fn outside_of_a_test_an_assert_only_asks() {
    for (source, says) in [
        ("func f(all: list<int>) { assert all.pop() == 1; }", "`all.pop()` has side effects"),
        ("var n = 0; func next(): int { n += 1; n } func f() { assert next() > 0; }", "`next()` has side effects"),
        ("func f() { assert core.random.int(1, 6) > 0; }", "returns a different result each time"),
        ("async func work(): int => 3; func f() { assert await work() == 3; }", "waits"),
    ] {
        let all = told(source, Severity::Error);
        let is_it = |at: &str, message: &str| message.contains(says) && message.contains(&format!("`{at}` "));
        assert!(matches!(&all[..], [(at, "T025", message, _)] if is_it(at, message)), "{source}\n{all:?}");
    }
    for source in [
        "func f(all: list<int>, is_it: func(int): bool) { assert all.any(is_it); assert is_it(3); assert all.length > 0; }",
        "class A { public: var n = 0; func is_new(): bool => this.n == 0; } func f(a: A) { assert a.is_new(); assert A().is_new(); }",
    ] {
        fine(source);
    }
}

#[test]
fn the_lines_behind_an_assert_know_that_it_is_so() {
    for source in [
        "func f(n: int?): int { assert n != null; n + 1 }",
        "func f(n: int?, m: int?): int { assert n != null && m != null, \"both\"; n + m }",
        "func f(n: int?): int { assert !(n == null); let twice = n * 2; twice }",
        "func f(all: map<text, int>): int { assert \"a\" in all; all[\"a\"] + 1 }",
    ] {
        fine(source);
    }
    fine(&format!("{DOG}func f(one: Animal): int {{ assert one is Dog; one.bark() }}"));
    // In the text it is known that it isn't so, and in front of the line nothing is.
    wrong("func f(n: int?): int { let twice = n * 2; assert n != null; twice }", "n", "T016", "null");
    wrong("func f(n: int?): int { if 1 > 2 { assert n != null; } n + 1 }", "n", "T016", "null");
}
