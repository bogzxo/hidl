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
    refuses("class A { } class B: A { }", "A", "A can't be inherited. Declare it as `open class A`.");
    refuses("open class A { } open class B { } class C: A, B { }", "B", "A class can only have one base class. C already inherits from A. Consider declaring B as an `interface`.");
    refuses("open class A: A { }", "A", "A can't inherit from itself.");
    refuses("behaviour B { } class C: B { }", "B", "B is a behaviour. Classes can't inherit from behaviours.");
    refuses("open class A { } behaviour B: A { }", "A", "A behaviour can't inherit from a class. Use a field of type A instead.");
    refuses("behaviour A { } behaviour B: A { }", "A", "A behaviour can't inherit from a behaviour. Move the shared code to a class, or add A to the entity.");
    refuses("interface I { } class C: I(3) { }", "I", "I is an interface and has no constructor arguments.");
    let circle = errors("open class A: B { } open class B: A { }", TypingMode::Checked);
    assert_eq!(circle.len(), 2, "{circle:?}");
    assert!(circle.iter().all(|(_, message)| message.contains("can't inherit from itself.")), "{circle:?}");
}

#[test]
fn what_the_class_below_takes_is_given() {
    refuses(&format!("{ENEMY}class Bat: Enemy {{ }}"), "Enemy", "Enemy requires name. Pass it here: `Enemy(name)`.");
    refuses(&format!("{ENEMY}class Bat: Enemy(nam: \"bat\") {{ }}"), "nam: \"bat\"", "Unknown parameter 'nam'.");
    refuses("abstract class A { } let a = A();", "A()", "A is an `abstract class`. Create an object of a derived class.");
}

#[test]
fn a_function_is_replaced_on_purpose() {
    let with = |own: &str| format!("{ENEMY}class Bat: Enemy(\"bat\") {{ {own} }}");
    takes(&with("override func cry(loud: bool): text => base.cry(loud);"));
    refuses(&with("func cry(loud: bool): text => \"\";"), "cry", "Function 'cry' is already declared in Enemy. Use `override func cry` to override it.");
    refuses(&with("override func hurt(): int => 1;"), "hurt", "declare `open func hurt` in Enemy and `override func hurt` here");
    refuses(&with("func hurt(): int => 1;"), "hurt", "Use a different name, or declare `open func hurt` in Enemy");
    refuses(&with("override func bite(): int => 1;"), "bite", "No base function to override. Remove `override`.");
    refuses(&with("override func cry(): text => \"\";"), "cry", "'cry' has the parameters `(loud: bool)` in Enemy. The override must have the same.");
    refuses(&with("override func cry(loud: int): text => \"\";"), "cry", "'cry' has the parameters `(loud: bool)` in Enemy");
    refuses(&with("override func cry(loud: bool): int => 1;"), "cry", "'cry' returns `text` in Enemy. The override must return the same type.");
    refuses(&with("var health: int = 4;"), "health", "'health' is already declared in Enemy. Use a different name.");
    refuses(&with("func died() { }"), "died", "'died' is already declared in Enemy. Use a different name.");
    refuses(&with("override var other: int = 4;"), "other", "Only functions and computed properties (`=>`) can be overridden. Remove `override`.");
    refuses("interface I { func a(): int; } class C: I { override func a(): int => 1; }", "a", "This implements an interface function and overrides nothing.");
    // An object of a class stands for one of the class below it, so a function can give back that.
    takes("open class A { open func same(): A => this; } class B: A { override func same(): B => this; }");
    refuses("class A { open func a(): int => 1; }", "a", "A can't be inherited, so 'a' can't be overridden.");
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
    let not_float = "Expected f32, found float. Add `as f32` after the value to convert it.";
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
    refuses(&with("count -= word();"), "count -= word();", "Incompatible types");
    refuses(&with("name += whole();"), "name += whole();", "Incompatible types");
    refuses(&with("if whole() { }"), "whole()", "Expected bool, found int.");
    let instead = with("let x = word() ?? \"c\";");
    let found = errors(&instead, TypingMode::Loose);
    assert!(found[0].1.contains("`??` requires a value that can be `null`"), "{found:?}");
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
        assert_eq!(found, [("0.5".into(), "T009 An int can't have a fraction: 0.5".into())]);
    }
}

#[test]
fn every_function_says_what_it_does_somewhere() {
    refuses("abstract class A { abstract func b(); } class C: A { }", "A", "C doesn't implement 'b' from A.");
    refuses("interface Named { func name(): text; } class Bat: Named { }", "Named", "Bat doesn't implement 'name' from Named.");
    refuses("interface Named { func name(): text => \"?\"; } class Bat: Named { func name(): text => \"b\"; }", "name", "Interface functions can't have a body. Implement '");
    refuses("class A { abstract func b(); }", "b", "A function without a body requires an `abstract class`. Declare");
    refuses("class A { func b(); }", "b", "'b' has no body. Add one.");
    refuses("abstract class A { func b(); }", "b", "Add one, or declare it as `abstract func b`.");
    refuses("abstract class A { abstract func b(): int => 1; }", "b", "'b' has a body and can't be abstract. Use `open func b`");
}

#[test]
fn base_calls_what_was_replaced() {
    let with = |own: &str| format!("{ENEMY}class Bat: Enemy(\"bat\") {{ func own(): dynamic => {own}; }}");
    takes(&with("base.hurt() + base.hurt()"));
    refuses(&with("base"), "base", "`base` must be followed by a function: `base.name()`.");
    refuses(&with("base.health"), "health", "`base.` can only call functions. Use `health`.");
    refuses(&with("base.bite()"), "bite", "Enemy has no function 'bite'.");
    refuses("abstract class A { public: abstract func a(): int; } class B: A { override func a(): int => base.a(); }", "a", "A doesn't implement 'a', so it can't be called.");
    // Elsewhere it is a name like any other.
    takes("class A(base: int) { func twice(): int => base * 2; } func f() { let base = 3; println(base); }");
    assert!(errors("class A { func a(): int => base.a(); }", TypingMode::Checked)[0].1.starts_with("R001 Unknown name 'base'"));
}

#[test]
fn an_object_stands_for_one_of_the_class_below_and_not_the_other_way() {
    let classes = "open class A { } class B: A { } class C: A { } class D { }";
    takes(&format!("{classes} func a(it: A) {{ }} func f(b: B, all: list<A>) {{ a(b); all.push(b); let one: A = b; let back = one as B; }}"));
    refuses(&format!("{classes} func b(it: B) {{ }} func f(a: A) {{ b(a); }}"), "a", "Expected B, found A. If it is one, cast it with `as` and the class name.");
    refuses(&format!("{classes} func f(b: B) {{ let c = b as C; }}"), "b as C", "B is never a C. Neither derives from the other.");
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
class B: A { public: func sum(): int => own; }"), ["R002 own 'own' is private in A. Declare it below `public:` to use it from outside."]);
    assert_eq!(file("namespace P;
class B: A { public: func sum(): int => this.own; }"), ["R002 own 'own' is private in A. Declare it below `public:` to use it from outside."]);
}
