//! Classes that build on others: what is refused, where, and with which words.
use hidl_compiler::packages::{Package, resolve_packages};
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

fn errors(source: &str, mode: TypingMode) -> Vec<(String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, mode);
    let errors = output.diagnostics.into_iter().filter(|d| d.severity.is_error());
    errors.map(|d| (d.site.span.text(source).unwrap().to_owned(), format!("{} {}", d.code, d.message))).collect()
}

/// The only error of `source` is a T010 at `place` that says `says`.
fn refuses(source: &str, place: &str, says: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(source, mode);
        let [(at, message)] = &found[..] else { panic!("{source}\n{found:?}") };
        assert_eq!(at, place, "{source} {message}");
        assert!(message.starts_with("T010 ") && message.contains(says), "{source} {message}");
    }
}

fn takes(source: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict] {
        assert_eq!(errors(source, mode), [], "{source}");
    }
}

const ENEMY: &str = "open class Enemy(name: text) {
public:
    var health: int = 3;
    event died();
    func hurt(): int => health;
    open func cry(loud: bool): text => name;
}
";

#[test]
fn a_class_has_what_the_one_below_it_has() {
    takes(&format!("{ENEMY}class Bat: Enemy(\"bat\") {{ public: func left(): int => health - this.hurt() + hurt(); }} func f(bat: Bat): int => bat.left() + bat.health;"));
    // A parameter of the class hides a member of the same name.
    takes("open class A { public: var name: text = \"a\"; } class B(name: text): A { func own(): text => name; }");
    takes("open class A(n: int = 1) { } class B: A { } class C: A(3) { } class D: A(n: 4) { }");
    takes("interface Named { func name(): text; } open class A { func name(): text => \"a\"; } class B: A, Named { }");
    takes("interface Named { func name(): text; } abstract class Beast: Named { } class Bat: Beast { func name(): text => \"bat\"; }");
    takes("abstract class Shape { public: abstract func area(): float; } class Square: Shape { public: override func area(): float => 4.0; } func f(s: Shape): float => s.area(); func main() { f(Square()); }");
}

#[test]
fn a_class_builds_on_an_open_one() {
    refuses("class A { } class B: A { }", "A", "Nothing can build on A yet. Write `open class A` there.");
    refuses("open class A { } open class B { } class C: A, B { }", "B", "A class builds on one class, and C has A already. B could be an `interface`.");
    refuses("open class A: A { }", "A", "A would build on itself.");
    refuses("behaviour B { } class C: B { }", "B", "B is a behaviour, and no class can build on one.");
    refuses("open class A { } behaviour B: A { }", "A", "A behaviour can't build on a class. Keep an object of A in it.");
    refuses("behaviour A { } behaviour B: A { }", "A", "A behaviour can't build on another one. Put what both need in a class, or give the object A too.");
    refuses("interface I { } class C: I(3) { }", "I", "I is an interface, which takes no values.");
    let circle = errors("open class A: B { } open class B: A { }", TypingMode::Checked);
    assert_eq!(circle.len(), 2, "{circle:?}");
    assert!(circle.iter().all(|(_, message)| message.contains("would build on itself")), "{circle:?}");
}

#[test]
fn what_the_class_below_takes_is_given() {
    refuses(&format!("{ENEMY}class Bat: Enemy {{ }}"), "Enemy", "Enemy takes name. Give it here, as in `Enemy(name)`.");
    refuses(&format!("{ENEMY}class Bat: Enemy(nam: \"bat\") {{ }}"), "nam: \"bat\"", "There is no parameter 'nam'.");
    refuses("abstract class A { } let a = A();", "A()", "A is an `abstract class`. Make an object of a class that builds on it.");
}

#[test]
fn a_function_is_replaced_on_purpose() {
    let with = |own: &str| format!("{ENEMY}class Bat: Enemy(\"bat\") {{ {own} }}");
    takes(&with("override func cry(loud: bool): text => base.cry(loud);"));
    refuses(&with("func cry(loud: bool): text => \"\";"), "cry", "Enemy has a function 'cry' already. Write `override func cry` to replace it.");
    refuses(&with("override func hurt(): int => 1;"), "hurt", "write `open func hurt` in Enemy and `override func hurt` here");
    refuses(&with("func hurt(): int => 1;"), "hurt", "Give this one another name, or write `open func hurt` in Enemy");
    refuses(&with("override func bite(): int => 1;"), "bite", "There is nothing to replace. Leave out `override`.");
    refuses(&with("override func cry(): text => \"\";"), "cry", "'cry' takes `(loud: bool)` in Enemy, and has to take the same here.");
    refuses(&with("override func cry(loud: int): text => \"\";"), "cry", "'cry' takes `(loud: bool)` in Enemy");
    refuses(&with("override func cry(loud: bool): int => 1;"), "cry", "'cry' gives back `text` in Enemy, and has to do the same here.");
    refuses(&with("var health: int = 4;"), "health", "Enemy has 'health' already. Give this one another name.");
    refuses(&with("func died() { }"), "died", "Enemy has 'died' already. Give this one another name.");
    refuses(&with("override var other: int = 4;"), "other", "Only a function can be replaced, or a member that is worked out with `=>`. Leave out `override`.");
    refuses("interface I { func a(): int; } class C: I { override func a(): int => 1; }", "a", "An interface only asks for it, there is nothing to replace.");
    // An object of a class stands for one of the class below it, so a function can give back that.
    takes("open class A { open func same(): A => this; } class B: A { override func same(): B => this; }");
    refuses("class A { open func a(): int => 1; }", "a", "Nothing can build on A, so nothing replaces 'a'.");
}

/// What a method gives back has the type that it says, as with a function outside of a class.
#[test]
fn a_method_gives_back_what_it_says() {
    let with = |body: &str| {
        format!(
            "open class Ball {{ public: var size: f32 = 1.0; var count: int = 1; var name: text = \"a\"; var on: bool = true;
             func jump(): float => 2.0; func half(): f32 => 0.5; open func whole(): int => 3; func word(): text => \"b\";
             func flag(): bool => true; func own() {{ {body} }} }}
             class Big: Ball {{ public: override func whole() => 4; }} func takes(x: f32): f32 => x;"
        )
    };
    let not_float = "Expected f32, found float. Write `as f32` behind the value to convert it.";
    for (body, place) in [
        ("size = jump();", "jump()"),
        ("size = this.jump();", "this.jump()"),
        ("size += jump();", "size += jump();"),
        ("size -= jump() * 2;", "size -= jump() * 2;"),
        ("let x: f32 = jump();", "jump()"),
        ("takes(jump());", "jump()"),
        ("Ball().size = Big().jump();", "Big().jump()"),
    ] {
        refuses(&with(body), place, not_float);
    }
    refuses(&with("size = whole();"), "whole()", "Expected f32, found int.");
    refuses(&with("count = Big().whole() * 0.5;"), "Big().whole() * 0.5", "Expected int, found");
    refuses(&with("count += jump();"), "count += jump();", "Expected int, found float.");
    refuses(&with("count -= word();"), "count -= word();", "These two types don't go together");
    refuses(&with("name += whole();"), "name += whole();", "These two types don't go together");
    refuses(&with("if whole() { }"), "whole()", "Expected bool, found int.");
    let instead = with("let x = word() ?? \"c\";");
    let found = errors(&instead, TypingMode::Loose);
    assert!(found[0].1.contains("`??` is for a value that can be `null`"), "{found:?}");
    refuses(&with("let x = word().size;"), "size", "text has no member 'size'.");
    for body in [
        "size = half(); size += half(); size *= half() * 2.0; size = jump() as f32;",
        "count = whole(); count += whole(); count = Big().whole(); let x: float = whole(); let y: float = half();",
        "name = word(); name += word(); on = flag(); on = !flag() || Big().flag(); let n = word().length;",
        "let all = [jump(), half()]; let one = jump() + half() + whole(); let is = whole() == 3 && half() < jump();",
    ] {
        takes(&with(body));
    }
}

/// One that takes the place of another gives back the same, and may leave out what that is.
#[test]
fn a_function_that_replaces_another_one_can_leave_out_what_it_gives_back() {
    let with = |own: &str| {
        let below = "open class A { public: open func size(): f32 => 1.0; open func name(): text => \"a\"; open area: int => 1; }
            open class B: A { }";
        format!("{below} class C: B {{ public: {own} }}")
    };
    takes(&with("override func size() => 2; override func name() { return \"c\"; } override area => 4;"));
    refuses(&with("override func name() => 3;"), "3", "Expected text, found int.");
    refuses(&with("override func name() { return 3; }"), "3", "Expected text, found int.");
    refuses(&with("override func size() => \"big\";"), "\"big\"", "Expected f32, found text.");
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(&with("override area => 0.5;"), mode);
        assert_eq!(found, [("0.5".into(), "T009 An int has no fraction: 0.5".into())]);
    }
}

#[test]
fn every_function_says_what_it_does_somewhere() {
    refuses("abstract class A { abstract func b(); } class C: A { }", "A", "A asks for 'b', which C doesn't have.");
    refuses("interface Named { func name(): text; } class Bat: Named { }", "Named", "Named asks for 'name', which Bat doesn't have.");
    refuses("interface Named { func name(): text => \"?\"; } class Bat: Named { func name(): text => \"b\"; }", "name", "An interface only says what a class has.");
    refuses("class A { abstract func b(); }", "b", "Only an `abstract class` can leave out what a function does.");
    refuses("class A { func b(); }", "b", "'b' has no body. Write what it does.");
    refuses("abstract class A { func b(); }", "b", "Write what it does, or `abstract func b`.");
    refuses("abstract class A { abstract func b(): int => 1; }", "b", "'b' has a body, so it isn't abstract. Write `open func b`");
}

#[test]
fn base_calls_what_was_replaced() {
    let with = |own: &str| format!("{ENEMY}class Bat: Enemy(\"bat\") {{ func own(): dynamic => {own}; }}");
    takes(&with("base.hurt() + base.hurt()"));
    refuses(&with("base"), "base", "`base` stands in front of a function, as in `base.name()`.");
    refuses(&with("base.health"), "health", "`base.` only calls functions. Write `health`.");
    refuses(&with("base.bite()"), "bite", "Enemy has no function 'bite'.");
    refuses("abstract class A { public: abstract func a(): int; } class B: A { override func a(): int => base.a(); }", "a", "A doesn't say what 'a' does, so there is nothing to call.");
    // Elsewhere it is a name like any other.
    takes("class A(base: int) { func twice(): int => base * 2; } func f() { let base = 3; println(base); }");
    assert!(errors("class A { func a(): int => base.a(); }", TypingMode::Checked)[0].1.starts_with("R001 Unknown name 'base'"));
}

#[test]
fn an_object_stands_for_one_of_the_class_below_and_not_the_other_way() {
    let classes = "open class A { } class B: A { } class C: A { } class D { }";
    takes(&format!("{classes} func a(it: A) {{ }} func f(b: B, all: list<A>) {{ a(b); all.push(b); let one: A = b; let back = one as B; }}"));
    refuses(&format!("{classes} func b(it: B) {{ }} func f(a: A) {{ b(a); }}"), "a", "Expected B, found A. Where it is one, write `as` and the name of the class behind it.");
    refuses(&format!("{classes} func f(b: B) {{ let c = b as C; }}"), "b as C", "B is never a C, neither builds on the other.");
    refuses(&format!("{classes} func b(it: A) {{ }} func f(d: D) {{ b(d); }}"), "d", "Expected A, found D.");
}

#[test]
fn what_is_private_stays_in_its_class() {
    let project = Module { path: "p", source: r#"project { name: "p", namespace: P, version: 1.0.0 }"# };
    let file = |source: &'static str| {
        let modules = [Module { path: "a.hor", source: "namespace P;
open class A { var own: int = 1; internal: var near: int = 2; public: var far: int = 3; func all(): int => own + near + far; }" },
            Module { path: "b.hor", source }];
        let package = Package { manifest: project, modules: &modules };
        let found = resolve_packages(&[package]).unwrap();
        let errors = found.errors.iter().map(|e| format!("{} {} {}", e.code, e.site.span.text(source).unwrap_or("?"), e.message));
        errors.collect::<Vec<_>>()
    };
    assert_eq!(file("namespace P;
class B: A { public: func sum(): int => near + this.far + all(); }"), Vec::<String>::new());
    assert_eq!(file("namespace P;
class B: A { public: func sum(): int => own; }"), ["R002 own 'own' is private in A, so only A itself can use it. What stands below `public:` is for everybody."]);
    assert_eq!(file("namespace P;
class B: A { public: func sum(): int => this.own; }"), ["R002 own 'own' is private in A, so only A itself can use it. What stands below `public:` is for everybody."]);
}
