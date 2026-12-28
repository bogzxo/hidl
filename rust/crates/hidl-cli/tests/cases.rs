//! Tests with parameters: which values `hidl test` gives them, and what it says of one that fails.
use super::commands::Tests;

fn passes(name: &str, tests: &str) -> Vec<String> {
    let tests = Tests::within("60s", name, tests);
    let (code, out, err) = tests.run(&["--seed", "7"]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    out.lines().map(str::to_owned).collect()
}

/// What stands behind `FAIL` and what is counted, for a file with one test.
fn fails(name: &str, tests: &str) -> String {
    fails_within("60s", name, tests)
}

fn fails_within(limit: &str, name: &str, tests: &str) -> String {
    let tests = Tests::within(limit, name, tests);
    let (code, out, err) = tests.run(&["--seed", "7"]);
    assert_eq!((code, out.lines().last()), (Some(1), Some("0 passed, 1 failed")), "{out}{err}");
    err
}

#[test]
fn a_few_ways_are_all_tried() {
    let told = passes(
        "ways",
        "union Mood { calm, angry(level: int in 1 to 3) }
struct Span { from: int in 0 to 3, to: int in from to 3 }
test \"one place in a line\" (size: int in 1 to 8, at: int in 0..size) { assert at < size; }
test \"a bool\" (is_on: bool, is_off: bool) { assert is_on != is_off || is_on == is_off; }
test \"a union\" (mood: Mood, other: Mood?) { assert mood == mood; assert other == null || other == other; }
test \"a struct\" (span: Span) { assert span.from <= span.to; }
test \"nothing to choose\" (one: int in 5 to 5) { assert one == 5; }
",
    );
    assert_eq!(
        told,
        [
            "ok Tests.hor: one place in a line, all 36 cases",
            "ok Tests.hor: a bool, all 4 cases",
            "ok Tests.hor: a union, all 20 cases",
            "ok Tests.hor: a struct, all 10 cases",
            "ok Tests.hor: nothing to choose, all 1 cases",
            "5 passed",
        ]
    );
}

#[test]
fn of_many_ways_some_are_tried() {
    let told = passes(
        "many",
        "struct Entry { name: text, price: float in 0 to 99.5, tags: list<text> }
union Tree { sum(left: Tree, right: Tree), number(value: int) }
func size(tree: Tree): int => match tree { sum(left, right) => size(left) + size(right) + 1, number(_) => 1 };
test \"a range\" (n: int in -10 to 1000000) { assert n in -10 to 1000000; }
test \"every kind\" (a: float, b: f32 in 0 to 1, c: text, d: vec3, e: duration in 0s to 5s, f: list<int>, g: int?) {
    assert b in 0 to 1 && e in 0s to 5s && f.length <= 16 && d == d && a == a;
    assert c.length >= 0 && (g == null || g == g);
}
test \"a struct\" (entry: Entry, more: list<Entry>) { assert entry.price <= 99.5 && more.all(one => one.price >= 0); }
test \"a tree ends\" (tree: Tree) { assert size(tree) > 0; }
",
    );
    let names = ["a range", "every kind", "a struct", "a tree ends"];
    let expected: Vec<String> = names.map(|name| format!("ok Tests.hor: {name}, 200 cases")).into_iter().chain(["4 passed".into()]).collect();
    assert_eq!(told, expected);
}

/// The first case of all is the simplest there is.
#[test]
fn the_simplest_case_is_told() {
    let told = fails("first", "test \"near\" (size: int in 1 to 8, at: int in 0..size) { assert at < 3; }\n");
    assert_eq!(told, "FAIL Tests.hor: near\n  Tests.hor:2: `at < 3` is false\n    left:  3\n    right: 3\n    given: size: 4, at: 3\n    case 10 of 36\n");

    let told = fails("smaller", "test \"small\" (n: int, other: int) { assert n < 1234 || other < 0; }\n");
    assert!(told.contains("given: n: 1234, other: 0\n    use `--seed 7` to repeat the same cases\n"), "{told}");

    // Only what the test needs to fail is left in it.
    let told = fails("list", "test \"no big ones\" (all: list<int>) { assert all.all(one => one < 100); }\n");
    assert!(told.contains("given: all: [100]\n"), "{told}");

    let told = fails("text", "test \"no q\" (word: text) { assert !(\"q\" in word); }\n");
    assert!(told.contains("given: word: \"q\"\n"), "{told}");
}

/// A sum that is only too big at the last end of both ranges is found, because those come first.
#[test]
fn the_ends_of_the_ranges_come_first() {
    let told = fails("ends", "test \"a sum\" (a: int in 0 to 1000000, b: int in -5 to 1000000) { assert a + b < 2000000; }\n");
    assert!(told.contains("given: a: 1000000, b: 1000000\n"), "{told}");
    let told = fails("low", "test \"a sum\" (a: int in 0 to 1000000, b: int in -1000000 to 5) { assert a + b > -1000000; }\n");
    assert!(told.contains("given: a: 0, b: -1000000\n"), "{told}");
}

/// Values that break a rule of their type are none that a test could get.
#[test]
fn what_breaks_a_rule_is_no_case() {
    let even = "struct Even { n: int in 0 to 9, invariant n % 2 == 0 }\n";
    assert_eq!(passes("even", &format!("{even}test \"even\" (it: Even) {{ assert it.n % 2 == 0; }}\n")), ["ok Tests.hor: even, all 5 cases", "1 passed"]);
    let none = "struct None { n: int in 0 to 9, invariant n > 9 }\n";
    let told = fails("none", &format!("{none}test \"none\" (it: None) {{ assert it.n > 9; }}\n"));
    assert!(told.contains("`hidl test` couldn't generate matching values. None has the invariant `n > 9`"), "{told}");
}

/// Each case begins with fresh variables, waits by its own clock, and only what the one that fails has printed is shown.
#[test]
fn a_case_knows_nothing_of_the_others() {
    let told = passes(
        "fresh",
        "var count = 0;
test \"alone\" (n: int in 1 to 5) { count += n; println(\"quiet\"); await 100ms; assert count == n; }
",
    );
    assert_eq!(told, ["ok Tests.hor: alone, all 5 cases", "1 passed"]);
    let tests = Tests::within("60s", "loud", "test \"loud\" (n: int in 1 to 5) { println($\"n is {n}\"); assert n < 3; }\n");
    let (_, out, _) = tests.run(&[]);
    assert_eq!(out, "n is 3\n0 passed, 1 failed\n");
}

#[test]
fn a_case_that_does_not_end_is_told_with_its_values() {
    let told = fails_within("1s", "endless", "test \"a loop\" (n: int in 1 to 5) { var at = n; while at == 2 { at = n; } assert at == n; }\n");
    assert!(told.contains("timed out after 1 s while running\n    given: n: 2\n    case 2 of 5\n"), "{told}");
}

#[test]
fn a_program_reads_how_many_cases_there_were() {
    let tests = Tests::within("60s", "told", "test \"few\" (n: bool) { assert n || !n; }\ntest \"many\" (n: int) { assert n == n; }\ntest \"plain\" { assert 1 == 1; }\n");
    let all: Vec<_> = tests.lines(&["--seed", "12"]).iter().map(|line| (line["cases"].clone(), line["seed"].clone())).collect();
    let null = serde_json::Value::Null;
    assert_eq!(all[..3], [(2.into(), null.clone()), (200.into(), 12.into()), (null.clone(), null)]);

    // Without a number each run has its own, and says it.
    let tests = Tests::within("60s", "again", "test \"many\" (n: int) { assert n < 100000; }\n");
    let first = tests.lines(&[]);
    let seed = first[0]["seed"].as_u64().unwrap().to_string();
    assert_eq!(tests.lines(&["--seed", &seed])[0]["reason"], first[0]["reason"]);
    let (code, _, err) = tests.run(&["--seed", "many"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("Missing seed. A failed test prints the number to use"), "{err}");
}
