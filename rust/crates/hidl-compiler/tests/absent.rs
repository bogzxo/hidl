//! What isn't in the language yet says so, once, where it stands, in every typing mode.
use hidl_compiler::build::{Data, Target, choose};
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

fn errors(source: &str, mode: TypingMode) -> Vec<(&'static str, String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, mode);
    let errors = output.diagnostics.into_iter().filter(|d| d.severity.is_error());
    errors.map(|d| (d.code, d.site.span.text(source).unwrap().to_owned(), d.message)).collect()
}

/// The only error of `source` is at `place` and says `says`.
fn says(source: &str, place: &str, says: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(source, mode);
        let [(_, at, message)] = &found[..] else { panic!("{source}\n{found:?}") };
        assert_eq!(at, place, "{source}");
        assert!(message.contains(says), "{message}");
    }
}

#[test]
fn what_a_base_class_has_is_missed_where_the_class_begins() {
    let base = "open class Enemy { public: var health: int = 3; func hurt(): int => 1; event died(); } class Bat: Enemy { public: ";
    // Called, read without `this`, read by nobody, and through a value of unknown type.
    for rest in [
        "} func main() { println(Bat().hurt()); }",
        "func left(): int => health; } func main() { println(Bat().left()); }",
        "}",
        "} func strike(it_is) { it_is.hurt(); }",
    ] {
        says(&format!("{base}{rest}"), "Enemy", "Bat doesn't get 'died', 'health' and 'hurt' from Enemy.");
    }
    let through = "open class A { func a(): int => 1; } abstract class B: A { func a(): int => 2; abstract func b(); } class C: B { func b() { } }";
    says(through, "B", "C doesn't get 'a' from B");
    let with_body = "interface Named { func name(): text => \"?\"; } class Bat: Named { }";
    says(with_body, "Named", "Bat doesn't get 'name' from Named");
}

#[test]
fn a_class_has_what_its_interface_asks_for() {
    let source = "interface Named { func name(): text; } class Bat: Named { }";
    says(source, "Named", "Named asks for 'name', which Bat doesn't have.");
    let source = "interface Named { func name(): text; } abstract class Beast: Named { } class Bat: Beast { func name(): text => \"bat\"; }";
    assert_eq!(errors(source, TypingMode::Strict), []);
}

#[test]
fn a_class_in_the_place_of_the_one_it_builds_on() {
    let source = "abstract class Shape { abstract func area(): float; } class Square: Shape { override func area(): float => 4.0; } func f(s: Shape): float => s.area(); func main() { f(Square()); }";
    says(source, "Square()", "Expected Shape, found Square. One class in the place of another isn't there yet.");
}

#[test]
fn default_values_methods_of_structs_computed_members_and_in() {
    let default = "Default values for the parameters of a function aren't there yet.";
    says("func f(a: int, b: int = 2): int => a - b;", "2", default);
    says("class A { public: func f(b: int = 2): int => b; }", "2", default);
    says("let f = (b: int = 2) => b;", "2", default);
    says("struct A { x: int, func twice(): int => 1 }", "twice", "Methods on a struct aren't there yet.");
    says("struct A { x: int, twice => this.x * 2 }", "twice", "Write a function that takes the struct.");
    let class = "class A { var x: int = 1; public: twice => x * 2; func more(): int => twice + 1; }";
    says(class, "twice", "Write a function, `func twice() => …`.");
    for all in ["[1, 2]", "new { a: 1 }", "\"abc\"", "0..4"] {
        says(&format!("let all = {all}; let found = 1 in all;"), "in", "isn't there yet");
    }
    let parameters_of_a_class = "class A(n: int = 4) { public: func f(): int => n; } let four = A().f();";
    assert_eq!(errors(parameters_of_a_class, TypingMode::Strict), []);
}

#[test]
fn extend_is_for_classes() {
    for (of, name) in [("text", "text"), ("list<int>", "list"), ("Hit", "Hit"), ("Gear", "Gear")] {
        let source = format!("struct Hit {{ n: int }} enum Gear {{ idle }} extend {of} {{ func shout() {{ }} }}");
        says(&source, of, &format!("`extend` adds functions to a class. For {name}, write a function that takes it."));
    }
}

#[test]
fn styles_and_spreads_are_for_layouts() {
    for source in [
        "let a = new { x: 1 }; let b = new { ...a, y: 2 };",
        "struct A { x: int } let a = A { x: 1 }; let b = A { ...a };",
        "let a = [1]; let b = [...a, 2];",
    ] {
        let found = errors(source, TypingMode::Loose);
        assert!(matches!(&found[..], [("P004", at, _)] if at == "..."), "{source} {found:?}");
    }
    says("style warning { color: 0xff0000 }", "warning", "A style stands in a file that starts with `layout`");
}

#[test]
fn the_other_words_that_wait() {
    says("let title = $menu.title;", "$menu.title", "Texts in several languages aren't there yet.");
    says("class A { public: static func f(): int => 1; }", "f", "Members without an instance aren't there yet.");
}

#[test]
fn a_match_has_an_arm_for_every_case() {
    let gears = "enum Gear { idle, drive, back } func f(gear: Gear): int => match gear";
    says(&format!("{gears} {{ idle => 0, drive => 1 }};"), "match", "There is no arm for 'back'.");
    says(&format!("{gears} {{ idle => 0, back when 1 > 2 => 1 }};"), "match", "There is no arm for 'back' and 'drive'.");
    says(&format!("{gears} {{ _ => 0, back => 1 }};"), "back => 1", "this one is never reached");
    let fine = [
        "{ idle => 0, drive => 1, back => 2 }",
        "{ idle => 0, _ => 1 }",
        "{ idle when 1 > 2 => 0, _ => 1 }",
        "{ Gear.idle => 0, Gear.drive => 1, Gear.back => 2 }",
    ];
    for arms in fine {
        assert_eq!(errors(&format!("{gears} {arms};"), TypingMode::Strict), [], "{arms}");
    }
}

#[test]
fn what_was_dropped_says_what_to_write() {
    says("macro func twice(e: Syntax.Expr): Syntax.Expr { e }", "macro", "HIDL has no macros. Write a function");
    says("generator kinds(sheet: path): list { }", "generator", "HIDL has no macros.");
    says("migrate 2 -> 3 { new { a: 1 } }", "migrate", "Give a new field a value");
    says("partial panel menu { func open() { } }", "partial", "A layout has no script of its own.");
    says("version 3 let a = 1;", "version", "stands in 'project.hor'");
    says("func f() { } let g = ref f;", "ref", "`ref` is not needed.");
    says("let a = `hello`;", "`", "A text stands in double quotes");
    says("func main() { println!(1); }", "!", "A function is called without '!'");
}

#[test]
fn what_people_try_first_gets_a_sentence() {
    says("func f() { var v = vec2(1.0, 2.0); v.x += 5.0; }", "v.x += 5.0;", "`v = vec2(v.x + 5.0, v.y)`");
    says("let a: dynamic = 1; let b = 3 as text;", "3", "makes a text");
    says("let r = 1..4;", "1..4", "A range stands behind `in`");
    says("func slow(): int => 1; func f() { let a = await slow() within 1s; }", "slow()", "is for tasks");
    says("func slow(): int => 1; func f() { let a = await race(slow(), slow()); }", "slow()", "is for tasks");
    says("let c = \"a\" + 1;", "\"a\" + 1", "A text is only added to a text.");
    says("let a = math.sqr(4.0);", "sqr", "`math` has no function 'sqr'");
    says("let a = core.maths.sqrt(4.0);", "maths", "The library has no 'maths'");
    says("let a = math.clamp(4.0, 0.0, 1.0);", "math.clamp", "without `math.`");
    says("let k = \"a\"; let a = new { [k]: 1 };", "[", "`entries[name] = value;`");
    says("func f(n: ref int) { }", "ref", "`ref` is not needed");
    says("struct Pair<A, B> { a: A, b: B } let p: Pair<int, text> = { a: 1 };", "{ a: 1 }", "Pair requires b");
    let own = "let math = { \"a\": 1 }; func f(): dynamic => math.a;";
    assert!(errors(own, TypingMode::Loose).is_empty());
    let map = "func f() { let m: map<text, int> = { \"b\": 1 }; let n = m.length; }";
    let found = errors(map, TypingMode::Checked);
    assert!(matches!(&found[..], [("T010", _, says)] if says.starts_with("A map has no members.")), "{found:?}");
}

#[test]
fn a_condition_that_no_project_could_answer_is_said() {
    says("@if(target.os == \"window\") let a = 1;", "\"window\"", "There is \"windows\", \"macos\"");
    says("@if(target.name == \"web\") let a = 1;", "target.name", "`@if` knows `target.os`");
    says("@if(debug) let a = 1;", "debug", "`profile.debug`");
    says("func f() { @if(profile.debug == 1) f(); }", "profile.debug == 1", "One side is bool and the other is int.");
    says("func f() { let web = target.os == \"web\"; }", "target", "`target` is only known in `@if(…)`");
    for source in [
        "@if(target.os == \"web\") func a(): int => 1; @if(target.os != \"web\") func a(): int => 2;",
        "class A { public: @if(profile.debug) func a(): int => 1; @if(!profile.debug) func a(): int => 2; }",
        "@if(config.anything && target.arch != \"wasm32\") let a = 1;",
        "struct S { at: int } func f(target: S): int => target.at;",
    ] {
        let target = Target { options: [("anything".to_owned(), Data::Bool(true))].into(), ..Target::default() };
        let chosen = choose(source, &target).unwrap();
        assert_eq!(errors(chosen.as_deref().unwrap_or(source), TypingMode::Checked), [], "{source}");
    }
}

/// A thread is handed its values and sees nothing of the function that starts it.
#[test]
fn what_a_thread_would_need_from_around_it() {
    let lambda = "func main() { let n = 4; let twice = thread () => n * 2; await twice(); }";
    says(lambda, "thread () => n * 2", "can't use `n` from the function around it");
    let map = "func main() { let k = 3; par map([1, 2], n => n * k); }";
    says(map, "par map([1, 2], n => n * k)", "can't use `k` from around it");
    for fine in [
        "let k = 3; func main() { par map([1, 2], n => n * k); }",
        "func main() { let twice = thread (n: int) => n * 2; await twice(4); }",
        "func main() { let k = 3; let b = Buffer<int>(3); par for i in 0..3 { b[i] = i * k; } }",
    ] {
        assert_eq!(errors(fine, TypingMode::Checked), []);
    }
}
