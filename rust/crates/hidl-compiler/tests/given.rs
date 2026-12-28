//! Default values of parameters: where they can stand, and what a call without them says.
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

/// The only error of `source` is a T010 at `place` that says `says`.
fn refuses(source: &str, place: &str, says: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(source, mode);
        let [(at, message)] = &found[..] else {
            panic!("{source}\n{found:?}")
        };
        assert_eq!(at, place, "{source} {message}");
        assert!(
            message.starts_with("T010 ") && message.contains(says),
            "{source} {message}"
        );
    }
}

fn takes(source: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict] {
        assert_eq!(errors(source, mode), [], "{source}");
    }
}

#[test]
fn a_named_function_has_default_values_behind_the_others() {
    takes(
        "func f(a: int, b: int = a * 2, c: text? = null): int => a + b; func g(): int => f(1) + f(1, 2) + f(1, c: \"x\") + f(c: null, a: 4);",
    );
    takes(
        "class A { public: var n: int = 1; func f(b: int = n): int => b; } func g(a: A): int => a.f() + a.f(2);",
    );
    takes("func f(a: int = 1): int => if a > 3 { a } else { f(a + 1) };");
    refuses(
        "func f(a: int = 1, b: int): int => a;",
        "b",
        "'b' has no default value and must come before 'a'.",
    );
    refuses(
        "func f() { let g = (b: int = 2) => b; }",
        "2",
        "Only named functions can have default values. Pass the value at",
    );
    refuses(
        "class A { event hit(by: int = 2); }",
        "2",
        "Only named functions can have default values. Pass the value at",
    );
    refuses(
        "interface I { func f(a: int = 1): int; }",
        "1",
        "Interface functions can't have default values. Declare them in",
    );
    refuses(
        "func f(g: dynamic = x => x) { }",
        "x => x",
        "A default value can't be a lambda. Declare a function and use",
    );
    refuses(
        "struct A { x: int, f: func(int): int = x => x } func f(): A => A { x: 1 };",
        "x => x",
        "A default value can't be a lambda. Declare a function and use",
    );
    refuses("func f(a: int = \"one\"): int => a;", "\"one\"", "");
    refuses("func f(a: int = null): int => a;", "null", "");
    let later = errors(
        "func f(a: int = b, b: int = 1): int => a;",
        TypingMode::Checked,
    );
    assert!(
        matches!(&later[..], [(at, message)] if at == "b" && message.starts_with("R001 ")),
        "{later:?}"
    );
}

#[test]
fn a_function_that_replaces_another_one_has_its_default_values() {
    let base = "open class A(own: int) { public: open func f(a: int = 1): int => a; }";
    takes(&format!(
        "{base} class B: A(1) {{ public: override func f(a: int): int => a * 2; }} func g(b: B): int => b.f();"
    ));
    refuses(
        &format!("{base} class B: A(1) {{ override func f(a: int = 4): int => a; }}"),
        "4",
        "An overriding function inherits its default values. Remove this",
    );
    let own = base.replace("= 1", "= own");
    takes(&own);
    refuses(
        &format!("{own} class B: A(1) {{ override func f(a: int): int => a; }}"),
        "own",
        "' isn't available in derived classes, so a default value can't",
    );
}

#[test]
fn a_call_says_which_value_it_needs() {
    let f = "func f(a: int, b: int, c: int = 1): int => a;";
    refuses(
        &format!("{f} func g(): int => f(1);"),
        "f(1)",
        "'f' requires a value for 'b'.",
    );
    refuses(
        &format!("{f} func g(): int => f(c: 1, b: 2);"),
        "f(c: 1, b: 2)",
        "'f' requires a value for 'a'.",
    );
    refuses(
        &format!("{f} func g(): int => f(1, 2, 3, 4);"),
        "4",
        "`f(a: int, b: int, c: int = …)` expects 3 values, got 4.",
    );
    let class = "class A { public: func f(a: int, b: int = 1, c: int = 2): int => a; }";
    takes(&format!("{class} func g(a: A): int => a.f(1, c: 4);"));
    refuses(
        &format!("{class} func g(a: A): int => a.f();"),
        "a.f()",
        "'f' requires a value for 'a'.",
    );
    refuses(
        &format!("{class} func g(a: A): int => a.f(c: 1);"),
        "a.f(c: 1)",
        "'f' requires a value for 'a'.",
    );
    refuses(
        &format!("{class} func g(a: A): int => a.f(1, 2, 3, 4);"),
        "4",
        "`f(a: int, b: int = …, c: int = …)` expects 3 values, got 4.",
    );
    let inside =
        "func g(): int { let n = 1; func f(a: int = n, b: int = 2): int => a + b; f(b: 1) }";
    takes(inside);
    let more = "class A { public: var n: int = 1; } extend A { func f(a: int = this.n, b: int = 2): int => a + b; }";
    takes(&format!("{more} func g(a: A): int => a.f(b: 1) + a.f(3);"));
    takes(
        &more
            .replace(" } extend", " func h(): int => 1; } extend")
            .replace(
                "=> a + b; }",
                "=> a + b; func k(): int => this.f(b: 1) + this.h() + this.n; }",
            ),
    );
    refuses(
        &format!("{more} func g(a: A): int => a.f(c: 1);"),
        "c: 1",
        "Unknown parameter 'c'.",
    );
}

#[test]
fn a_task_works_its_default_values_out_too() {
    takes(
        "thread func f(a: int, b: int = a * 2): int => a + b; func g(): dynamic { let one: dynamic = await f(1); one }",
    );
    let state = "var seen: int = 1; thread func f(a: int = seen): int => a;";
    let found = errors(state, TypingMode::Checked);
    assert!(
        matches!(&found[..], [(at, message)] if at == "seen" && message.starts_with('C')),
        "{found:?}"
    );
}

#[test]
fn a_function_that_is_given_away_needs_no_types() {
    let each = "func each(run: func(int, text)) { run(1, \"a\"); }";
    let given = format!("{each}\nfunc f() {{ each((at, name) => {{ let more = at + 1; }}); }}");
    assert_eq!(errors(&given, TypingMode::Strict), []);
    // What it is called with is known all the same.
    let wrong = format!("{each}\nfunc f() {{ each((at, name) => {{ let more: text = at; }}); }}");
    let found = errors(&wrong, TypingMode::Strict);
    assert!(matches!(&found[..], [(place, said)] if place == "at" && said.starts_with("T0")), "{found:?}");
    // Nobody says what these get.
    for kept in [
        "func f() { let run = (at) => { let more = at; }; }",
        "func f(run: dynamic) { run((at) => { let more = at; }); }",
        "func f(list: dynamic) { list.each((at) => { let more = at; }); }",
    ] {
        let found = errors(kept, TypingMode::Strict);
        assert!(found.iter().any(|(place, said)| place == "at" && said.starts_with("T014")), "{kept} {found:?}");
    }
}
