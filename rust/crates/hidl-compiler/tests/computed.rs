//! Members that are worked out when somebody reads them: what is refused, where, and with which words.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

fn errors(source: &str, mode: TypingMode) -> Vec<(String, String)> {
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
    errors
        .map(|d| {
            (
                d.site.span.text(source).unwrap().to_owned(),
                format!("{} {}", d.code, d.message),
            )
        })
        .collect()
}

/// The only error of `source` is at `place` and says `says`.
fn refuses(source: &str, place: &str, says: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(source, mode);
        let [(at, message)] = &found[..] else {
            panic!("{source}\n{found:?}")
        };
        assert_eq!(at, place, "{source} {message}");
        assert!(message.contains(says), "{source} {message}");
    }
}

fn takes(source: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict] {
        assert_eq!(errors(source, mode), [], "{source}");
    }
}

const TYPES: &str = "struct Size { width: float, area: float => width * 2.0; }
open class Shape { public: var side: float = 1.0; open area: float => side * side; name: text => \"shape\"; }
";

#[test]
fn a_class_and_a_struct_can_have_them() {
    takes("struct A { x: int, twice => this.x * 2; more: int => twice + 1 }");
    takes("class A { var x: int = 1; public: twice => x * 2; func more(): int => twice + 1; }");
    takes("class Hero { public: var hp: int = 3; } extend Hero { dead: bool => this.hp <= 0; }");
    takes(
        "behaviour Hero { var hp: int = 3; dead: bool => hp <= 0; on tick(dt) { if dead { hp = 3; } } }",
    );
    takes(
        "interface Named { name: text; } class A: Named { public: name: text => \"a\"; } let one: Named = A(); let n: text = one.name;",
    );
    takes(&format!(
        "{TYPES} class Round: Shape {{ override area: float => base.area * 3.0; }}"
    ));
    takes(&format!(
        "{TYPES} func all(one: Shape, two: Size): float => one.area + two.area; let n: text = Shape().name;"
    ));
}

#[test]
fn nobody_can_set_them() {
    let says = "' is computed on each read and can't be set. Change the values";
    for (line, place) in [
        ("one.area = 2.0;", "one.area = 2.0;"),
        ("one.area += 2.0;", "one.area += 2.0;"),
        ("two.area = 2.0;", "two.area = 2.0;"),
    ] {
        let source = format!("{TYPES} func f(one: Shape, two: Size) {{ {line} }}");
        refuses(&source, place, says);
    }
    refuses(
        "class A { public: x: int => 1; func f() { x = 2; } }",
        "x = 2;",
        says,
    );
    refuses(
        "class A { public: x: int => 1; func f() { this.x = 2; } }",
        "this.x = 2;",
        says,
    );
    refuses(
        "struct A { n: int, x: int => 1; func f() { this.x = 2; } }",
        "this.x = 2;",
        says,
    );
    refuses(
        "struct A { n: int, x: int => 1; } let a = A { n: 1, x: 2 };",
        "x",
        "x",
    );
}

#[test]
fn what_they_give_has_their_type() {
    for line in ["let a: text = one.area;", "let a: text = two.area;"] {
        let source = format!("{TYPES} func f(one: Shape, two: Size) {{ {line} }}");
        refuses(&source, &line[14..22], "Expected text, found float");
    }
    refuses(
        "class A { public: x: int => \"a\"; }",
        "\"a\"",
        "Expected int, found text",
    );
    refuses(
        "struct A { n: int, x: int => \"a\"; }",
        "\"a\"",
        "Expected int, found text",
    );
}

#[test]
fn it_is_replaced_on_purpose_and_stays_what_it_is() {
    let of = |line: &str| format!("{TYPES} class Round: Shape {{ {line} }}");
    refuses(
        &of("area: float => 2.0;"),
        "area",
        "'area' is already declared in Shape. Use `override area` to override it.",
    );
    refuses(
        &of("override name: text => \"round\";"),
        "name",
        "or declare `open name` in Shape and `override name` here",
    );
    refuses(
        &of("override func area(): float => 2.0;"),
        "area",
        "'area' is declared in Shape as `area => …`.",
    );
    refuses(
        &of("override area: text => \"a\";"),
        "area",
        "'area' returns `float` in Shape",
    );
    refuses(
        &of("override size: float => 2.0;"),
        "size",
        "No base function to override.",
    );
    let source = "open class A { open func f(): int => 1; } class B: A { override f: int => 2; }";
    refuses(source, "f", "'f' is declared in A as `func f(…)`.");
}

#[test]
fn what_cannot_be_there() {
    refuses(
        "class A { public: later: int => await 2fr; }",
        "await 2fr",
        "A computed property can't be async",
    );
    refuses(
        "component A { x: int = 1, y: int => this.x; }",
        "y",
        "Components contain only data. Declare the function in a",
    );
    refuses(
        "interface A { y: int => 1; }",
        "y",
        "Interface functions can't have a body. Implement '",
    );
    refuses(
        "struct A { x: int, y: int => this.x, z: int = 1 }",
        ",",
        "ends with `;`",
    );
    refuses(
        "struct A { x: int = this.y, y: int => 1; } let a = A { };",
        "y",
        "Methods can't be called while the fields of the struct are",
    );
}

#[test]
fn a_thread_function_reads_only_what_is_worked_out_from_the_object() {
    let of = |body: &str| {
        format!(
            "var many = 1; struct A {{ n: int, x: int => {body}; }} thread func f(a: A): int => a.x;"
        )
    };
    takes(&of("n + 1"));
    let found = errors(&of("n + many"), TypingMode::Checked);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.starts_with("C004 `many`"), "{found:?}");
    // A function of a struct is looked at in the same way.
    let source = "var many = 1; struct A { n: int, func x(): int => n + many; } thread func f(a: A): int => a.x();";
    assert!(
        errors(source, TypingMode::Checked)[0]
            .1
            .starts_with("C004 `many`")
    );
}

#[test]
fn it_is_read_without_brackets() {
    for line in ["one.area()", "two.area()"] {
        let source = format!("{TYPES} func f(one: Shape, two: Size): float => {line};");
        refuses(
            &source,
            line,
            "'area' is a computed property. Remove the parentheses.",
        );
    }
    refuses(
        "class A { public: x: int => 1; func f(): int => x(); }",
        "x()",
        "' is a computed property. Remove the parentheses.",
    );
}

#[test]
fn an_interface_asks_for_what_is_read_or_for_what_is_called() {
    takes(
        "interface N { name: text; } class A: N { public: var name: text = \"a\"; } class B: N { public: name: text => \"b\"; }",
    );
    let source = "interface N { name: text; } class A: N { public: func name(): text => \"a\"; }";
    refuses(
        source,
        "name",
        "N requires a property 'name', but this is a function. Use `name => …`.",
    );
    let source = "interface N { func name(): text; } class A: N { public: name: text => \"a\"; }";
    refuses(
        source,
        "name",
        "N requires a function 'name', but this is a property.",
    );
    let source = "interface N { func name(): text; } open class A { public: name: text => \"a\"; } class B: A, N { }";
    refuses(source, "B", "N requires a function 'name'");
}
