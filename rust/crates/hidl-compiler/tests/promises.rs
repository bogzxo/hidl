//! `requires`, `ensures` and `invariant`: what of them is wrong before the program runs, and what the lines behind them know.
use hidl_compiler::{Module, Profile, Severity, TypingMode, compile_report};

/// The place, the code and the text of each message of these.
fn told(source: &str, severity: Severity) -> Vec<(String, &'static str, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let of_kind = output.diagnostics.iter().filter(|one| one.severity == severity);
    of_kind.map(|one| (one.site.span.text(source).unwrap().to_owned(), one.code, one.message.clone())).collect()
}

#[track_caller]
fn fine(source: &str) {
    assert_eq!(told(source, Severity::Error), [], "{source}");
    assert_eq!(told(source, Severity::Warning), [], "{source}");
}

#[track_caller]
fn wrong(source: &str, place: &str, code: &str, says: &str) {
    let all = told(source, Severity::Error);
    let [(at, own, message)] = &all[..] else { panic!("{source}\n{all:?}") };
    assert_eq!((at.as_str(), *own), (place, code), "{source} {message}");
    assert!(message.contains(says), "{source}\n{message}");
}

#[test]
fn a_rule_takes_everything_that_is_true_or_false() {
    for source in [
        "func take(amount: int, limit: int = 5): int requires amount > 0 requires amount <= limit when limit != 0 => amount * 2;",
        "func half(n: int): int requires n % 2 == 0 ensures result * 2 == n { return n / 2; }",
        "class Purse { public: var gold = 3; func pay(n: int) requires n <= this.gold ensures this.gold == old(this.gold) - n { this.gold -= n; } }",
        "class Shop { public: var items: list<int> = []; func add(n: int) ensures this.items.length == old(this.items.length) + 1 { this.items.push(n); } }",
        "class Door { public: var open = false; var has_key = false; invariant this.has_key when this.open; }",
        "struct Span { from: int, to: int, invariant from <= to, func size(): int => to - from; invariant size() < 100 }",
        "component Health { most: int = 9, current: int = most, invariant current <= most }",
        "behaviour Gate(wide: float = 2) { var open = 0.0; invariant this.open <= wide; }",
        "func most(all: list<int>): int requires all.length > 0 ensures all.all(one => one <= result) { var top = all[0]; for one in all { top = max(top, one); } return top; }",
        "async func wait_for(seconds: float): int requires seconds > 0 ensures result > 0 { await 1fr; return 3; }",
        "func first<T>(all: list<T>): T requires all.length > 0 => all[0];",
        // These are words of the language only where a rule stands.
        "func f(result: int, old: int): int => result + old;",
        "func old(n: int): int => n; func f(n: int): int requires n > 0 => old(n);",
        "var result = 3; func f(): int => result;",
    ] {
        fine(source);
    }
}

#[test]
fn the_condition_of_a_rule_is_a_bool() {
    wrong("func f(n: int) requires n { println(n); }", "n", "T010", "bool");
    wrong("func f(n: int) requires n > 0 when n { println(n); }", "n", "T010", "bool");
    wrong("func f(n: int): int ensures result => n;", "result", "T010", "bool");
    wrong("func f(n: int): int ensures old(n) => n;", "old(n)", "T010", "bool");
    wrong("class A { public: var n: int = 1; invariant this.n; }", "this.n", "T010", "bool");
    wrong("func f(n: int): text ensures result > 3 => $\"{n}\";", "result > 3", "T010", "can't be compared");
    wrong("func f(n: int): text ensures result.lenght > 3 => $\"{n}\";", "lenght", "T010", "length");
    wrong("func f(n: int) requires m > 0 { println(n); }", "m", "R001", "m");
}

/// `result` is what comes out, and `old(…)` what was there before. Each has its place.
#[test]
fn result_and_old_stand_where_there_is_one() {
    for (source, place, says) in [
        ("func f(n: int): int requires result > n => n;", "result", "`requires` is evaluated before the function runs, so `result`"),
        ("func f(n: int): int requires old(n) > 1 => n;", "old", "`requires` is evaluated before the function runs, so all values"),
        ("func f(n: int) ensures result > n { println(n); }", "result", "f has no return value, so `result` isn't available"),
        ("func f(n: int): int ensures result > old(result) => n;", "result", "`result` isn't available before the function runs"),
        ("func f(n: int): int ensures result > old(old(n)) => n;", "old", "Values in `old(…)` are already the old ones"),
        ("func f(n: int): int ensures result > old() => n;", "old()", "`old` takes one value, for example `old(count)`"),
        ("func f(n: int): int ensures result > old(n, 3) => n;", "old(n, 3)", "`old` takes one value, for example `old(count)`"),
        ("func f(all: list<int>): int ensures all.all(one => one < old(all.length)) => 1;", "old", "is evaluated once"),
    ] {
        wrong(source, place, "R001", says);
    }
    let taken = "func f(result: int): int ensures result > 0 => result;";
    wrong(taken, "result", "R003", "`result` is reserved for the return value of f");
    // Outside of a rule there is neither.
    wrong("func f(n: int): int { return result; }", "result", "R001", "result");
    wrong("func f(n: int): int { return old(n); }", "old", "R001", "old");
}

/// A list that was changed is the same list, so comparing it with itself would always be right.
#[test]
fn old_takes_a_value_that_can_not_change() {
    let class = "class Purse { public: var gold = 1; var all: list<int> = []; var by: map<text, int> = {}; var other: Purse? = null;";
    wrong(&format!("{class} func f() ensures this.all == old(this.all) {{ }} }}"), "this.all", "T010", "`old(this.all.length)`");
    wrong(&format!("{class} func f() ensures this.by == old(this.by) {{ }} }}"), "this.by", "T010", "refers to the same map");
    wrong(&format!("{class} func f() ensures this == old(this) {{ }} }}"), "this", "T010", "refers to the same object");
    wrong(&format!("{class} func f() ensures this.other == old(this.other) {{ }} }}"), "this.other", "T010", "refers to the same object");
    fine("struct Spot { x: int } class A { public: var at = Spot { x: 1 }; func f() ensures this.at == old(this.at) { } }");
}

/// A published game leaves the rules out, so nothing in them can be needed.
#[test]
fn a_rule_only_asks() {
    for (source, says) in [
        ("func f(all: list<int>) requires all.pop() == 1 { }", "Conditions after `requires` can't have side effects"),
        ("func f(all: list<int>) ensures all.pop() == 1 { }", "Conditions after `ensures` can't have side effects"),
        ("func f(all: list<int>) requires all.length > 0 when all.pop() == 1 { }", "`all.pop()` has side effects"),
        ("func f(n: int) requires n > core.random.int(1, 6) { println(n); }", "returns a different result each time"),
        ("var n = 0; func next(): int { n += 1; n } class A { public: var a = 1; invariant next() > this.a; }", "`next()` has side effects"),
        ("async func work(): int => 3; async func f() requires await work() == 3 { await 1fr; }", "waits"),
    ] {
        let all = told(source, Severity::Error);
        let is_it = |at: &str, message: &str| message.contains(says) && message.contains(&format!("`{at}` "));
        assert!(matches!(&all[..], [(at, "T025", message)] if is_it(at, message)), "{source}\n{all:?}");
    }
}

/// Nobody looks at an object when something else changes.
#[test]
fn an_invariant_names_what_belongs_to_the_object() {
    let shared = "var most = 3; class A { public: var n = 1; invariant this.n <= most; } func f() { most = 4; }";
    wrong(shared, "most", "T025", "` is a shared variable whose changes don't trigger a check. An");
    let given = "class A(most: int) { public: var n = 1; invariant this.n <= most; }";
    wrong(given, "most", "T025", "`let its_most = most;`");
    fine("class A(most: int) { public: let its_most = most; var n = 1; invariant this.n <= this.its_most; }");
    fine("const MOST = 3; class A { public: var n = 1; invariant this.n <= MOST; }");
    fine("var most = 3; func f(n: int) requires n <= most { most = n; }");
}

#[test]
fn what_the_engine_calls_requires_nothing() {
    let source = "behaviour A { func on_contact(contact) requires contact.speed > 0 { } }";
    let all = told(source, Severity::Error);
    assert!(all.iter().any(|(at, code, message)| at == "requires" && *code == "T010" && message.contains("called by the engine")), "{all:?}");
}

const ANIMAL: &str = "open class Animal { public: var legs = 4; open func hurt(by: int in 0 to 3): int requires by != 2 ensures result >= 0 => by; }\n";

/// Whoever has an `Animal` knows only what stands there.
#[test]
fn a_function_that_replaces_another_keeps_its_rules() {
    fine(&format!("{ANIMAL}class Spider: Animal {{ public: override func hurt(by: int): int => by + 1; }}"));
    fine(&format!("{ANIMAL}class Spider: Animal {{ public: override func hurt(by: int in 0 to 3): int ensures result > by => by + 1; }}"));
    let stricter = format!("{ANIMAL}class Spider: Animal {{ public: override func hurt(by: int): int requires by > 0 => by + 1; }}");
    let all = told(&stricter, Severity::Error);
    assert!(matches!(&all[..], [(_, _, message)] if message.contains(". Move `requires` there. It also applies here.")), "{all:?}");
    let narrower = format!("{ANIMAL}class Spider: Animal {{ public: override func hurt(by: int in 0 to 2): int => by + 1; }}");
    let all = told(&narrower, Severity::Error);
    assert!(matches!(&all[..], [(_, _, message)] if message.contains("'by' must have the same range or none")), "{all:?}");

    // The rule is looked at in another class, where only the object and the parameters are.
    let lambda = "open class A { public: open func f(all: list<int>) requires all.all(one => one > 0) { } }";
    wrong(lambda, "one => one > 0", "T025", "` must also satisfy this condition, but can't contain a nested");
    fine("func is_right(all: list<int>): bool => all.all(one => one > 0); open class A { public: open func f(all: list<int>) requires is_right(all) { } }");
    let given = "open class A(most: int) { public: open func f(n: int) requires n < most { } }";
    wrong(given, "most", "T025", "`let its_most = most;`");
}

/// Without what the function requires its first line wouldn't run.
#[test]
fn the_body_knows_what_the_function_requires() {
    for source in [
        "func f(name: text?): int requires name != null => name.length;",
        "func f(name: text?): int requires name != null requires name.length > 0 { let long = name.length; long }",
        "func f(name: text?): int requires name.length > 0 when name != null { if name == null { return 0; } name.length }",
        "func f(name: text?): int requires name != null ensures result == name.length => name.length;",
        "func f(n: int?, m: int?): int requires n != null && m != null => n + m;",
        "func find(all: list<int>): int? ensures result > 0 when result != null => all.find(one => one > 0);",
        "class A { public: var name: text? = null; invariant this.name.length > 0 when this.name != null; }",
        "open class Animal { public: } class Dog: Animal { public: func bark(): int => 3; } func f(one: Animal): int requires one is Dog => one.bark();",
    ] {
        fine(source);
    }
    // It isn't known where the rule says that it doesn't always count, nor in front of it.
    wrong("func f(name: text?, long: bool): int requires name != null when long => name.length;", "name.length", "T016", "'name' can be null");
    wrong("func f(name: text?): int requires name.length > 0 requires name != null => name.length;", "name.length", "T016", "'name' can be null");
    // What the function wrote to since then is another value.
    let written = "class A { public: var name: text? = null; func f() requires this.name != null ensures this.name.length > 0 { this.name = null; } }";
    wrong(written, "this.name.length", "T016", "'this.name' can be null");
}
