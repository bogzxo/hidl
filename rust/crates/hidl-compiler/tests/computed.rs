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
    let says =
        "is worked out each time somebody reads it, so it can't be set. Change what it is made of.";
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
        "Shape has 'area' already. Write `override area` to replace it.",
    );
    refuses(
        &of("override name: text => \"round\";"),
        "name",
        "write `open name` in Shape and `override name` here",
    );
    refuses(
        &of("override func area(): float => 2.0;"),
        "area",
        "Shape has 'area' already, as `area => …`.",
    );
    refuses(
        &of("override area: text => \"a\";"),
        "area",
        "'area' gives back `float` in Shape",
    );
    refuses(
        &of("override size: float => 2.0;"),
        "size",
        "There is nothing to replace.",
    );
    let source = "open class A { open func f(): int => 1; } class B: A { override f: int => 2; }";
    refuses(source, "f", "A has 'f' already, as `func f(…)`.");
}

#[test]
fn what_cannot_be_there() {
    refuses(
        "class A { public: later: int => await 2fr; }",
        "await 2fr",
        "can't wait",
    );
    refuses(
        "component A { x: int = 1, y: int => this.x; }",
        "y",
        "A component only holds values.",
    );
    refuses(
        "interface A { y: int => 1; }",
        "y",
        "An interface only says what a class has.",
    );
    refuses(
        "struct A { x: int, y: int => this.x, z: int = 1 }",
        ",",
        "ends with `;`",
    );
    refuses(
        "struct A { x: int = this.y, y: int => 1; } let a = A { };",
        "y",
        "The struct isn't there yet while its fields get their values",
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
            "'area' is worked out when somebody reads it. Leave out the brackets.",
        );
    }
    refuses(
        "class A { public: x: int => 1; func f(): int => x(); }",
        "x()",
        "Leave out the brackets.",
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
        "N asks for a 'name' to read, and this is a function. Write `name => …`.",
    );
    let source = "interface N { func name(): text; } class A: N { public: name: text => \"a\"; }";
    refuses(
        source,
        "name",
        "N asks for a function 'name', and this one is read without brackets.",
    );
    let source = "interface N { func name(): text; } open class A { public: name: text => \"a\"; } class B: A, N { }";
    refuses(source, "B", "N asks for a function 'name'");
}
