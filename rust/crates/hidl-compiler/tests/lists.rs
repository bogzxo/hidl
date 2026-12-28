//! `list<T>` under `typing: checked`: what it accepts, what it reports, and
//! that loose files compile as if it did not exist.
use hidl_compiler::{
    Module, Profile, Program, compile, compile_report,
    mir::{self, Element, Op, Type},
    types::TypingMode,
};

fn report(source: &str, mode: TypingMode) -> Result<Program, Vec<(String, String, String)>> {
    let sources = [Module {
        path: "t.hor",
        source,
    }];
    let output = compile_report(&sources, Profile::Release, mode);
    let errors: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|d| d.severity.is_error())
        .map(|d| {
            let at = d.site.span.text(source).unwrap_or("").to_owned();
            (d.code.to_owned(), d.message.clone(), at)
        })
        .collect();
    if errors.is_empty() {
        Ok(output.program.expect("a program without errors"))
    } else {
        Err(errors)
    }
}
fn accept(source: &str) -> Program {
    report(source, TypingMode::Checked).unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}
/// The message and source text of the only error.
fn reject(source: &str) -> (String, String) {
    let errors = report(source, TypingMode::Checked).err();
    let errors = errors.unwrap_or_else(|| panic!("accepted {source}"));
    let [(code, message, at)] = &errors[..] else {
        panic!("{source}\n{errors:?}")
    };
    assert_eq!(code, "T010", "{message}");
    (message.clone(), at.clone())
}

const DECLARATIONS: &str = r#"
class Body(sx: f32) { var x: f32 = sx; }
class Rock(sx: f32) { var x: f32 = sx; }
enum Gear { idle, drive }
enum Side { left, right }
struct Hit { at: vec2, force: f32 = 1.0 }
struct Miss { at: vec2 }
"#;

#[test]
fn a_value_of_another_type_is_an_error_wherever_it_would_enter() {
    // Element type, a good value, and a bad one with what the message calls it.
    let cases = [
        ("int", "1", r#""a""#, "text"),
        ("int", "1", "true", "bool"),
        ("f32", "1.5", "true", "bool"),
        ("bool", "false", "1", "int"),
        ("text", r#""a""#, "1", "int"),
        ("vec2", "vec2(1.0, 2.0)", "vec3(1.0, 2.0, 3.0)", "vec3"),
        ("vec3", "vec3(1.0, 2.0, 3.0)", "1.5", "float"),
        ("Body", "Body(1.0)", "Rock(1.0)", "Rock"),
        ("Body", "null", "5", "int"),
        ("Gear", "Gear.idle", "Side.left", "Side"),
        (
            "Hit",
            "Hit { at: vec2(0.0, 0.0) }",
            "vec2(0.0, 0.0)",
            "vec2",
        ),
    ];
    for (ty, good, bad, found) in cases {
        let places: [fn(&str, &str) -> String; 6] = [
            |t, v| format!("func f() {{ var xs: list<{t}> = [{v}]; }}"),
            |t, v| format!("func f(xs: list<{t}>) {{ xs.push({v}); }}"),
            |t, v| format!("func f(xs: list<{t}>) {{ xs[0] = {v}; }}"),
            |t, v| format!("func f(): list<{t}> => [{v}];"),
            |t, v| format!("func g(xs: list<{t}>) {{}} func f() {{ g([{v}]); }}"),
            |t, v| format!("class Bag {{ var xs: list<{t}> = [{v}]; }}"),
        ];
        for place in places {
            let _ = accept(&format!("{DECLARATIONS}{}", place(ty, good)));
            let (message, at) = reject(&format!("{DECLARATIONS}{}", place(ty, bad)));
            assert_eq!(
                message,
                format!("A list<{ty}> can't contain '{bad}', which is {found}.")
            );
            assert_eq!(at, bad);
        }
    }
}

#[test]
fn a_mixed_literal_is_reported_at_the_odd_element() {
    let (message, at) = reject(r#"func f() { let xs: list<int> = [1, 2, "three", 4]; }"#);
    assert_eq!(at, r#""three""#);
    assert!(message.contains("list<int>"), "{message}");
}

#[test]
fn elements_keep_their_type_when_read() {
    let uses = [
        "xs[0]",
        "xs[^1]",
        "xs.pop()",
        "{ var y: int = 0; for (x in xs) { y = x; } y }",
        "{ var y: int = 0; for (i, x in xs) { y = x + i; } y }",
        "xs.length",
        "xs.filter(x => x > 1).length",
    ];
    for expr in uses {
        let _ = accept(&format!("func f(xs: list<int>): int => {expr};"));
    }
    for expr in &uses[..3] {
        let errors = report(
            &format!("func f(xs: list<int>): text {{ let t: text = {expr}; t }}"),
            TypingMode::Checked,
        );
        assert!(errors.is_err(), "{expr}");
    }
    let errors = report(
        "func f(xs: list<int>) { for (x in xs) { let t: text = x; } }",
        TypingMode::Checked,
    );
    assert!(errors.is_err());
    // A literal gives a binding without an annotation its type.
    let (message, _) = reject(r#"func f() { let xs = [1, 2]; xs.push("a"); }"#);
    assert_eq!(message, r#"A list<int> can't contain '"a"', which is text."#);
}

#[test]
fn an_empty_literal_fits_every_list() {
    let sources = [
        "func f() { var xs: list<T> = []; }",
        "func f(): list<T> => [];",
        "func f(): list<T> { return []; }",
        "func f(flip: bool): list<T> => if (flip) { [] } else { [] };",
        "func g(xs: list<T>): int => xs.length; func f(): int => g([]);",
        "class Bag(xs: list<T> = []) { var held: list<T> = xs; } func f(): Bag => Bag();",
        "class Bag { var xs: list<T> = []; func clear() { this.xs = []; } }",
        "struct Bag { xs: list<T> = [] } func f(): Bag => Bag {};",
        "let XS: list<T> = [];",
        "thread func g(): list<T> => []; func f() { var xs: list<T> = try await g() else []; }",
        "func f(xs: list<T>?) { let ys: list<T> = xs ?? []; }",
    ];
    for ty in [
        "int", "f32", "vec3", "text", "Body", "Gear", "Hit", "dynamic",
    ] {
        // Nobody copies an object out of another thread (C001).
        for source in sources.iter().filter(|source| ty != "Body" || !source.starts_with("thread")) {
            let source = source.replace("<T>", &format!("<{ty}>"));
            let _ = accept(&format!("{DECLARATIONS}{source}"));
        }
    }
}

fn ops(program: &Program) -> Vec<&Op> {
    let functions = program.mir().functions.values();
    functions
        .flat_map(|f| f.insts.values().map(|i| &i.op))
        .collect()
}
fn is_typed_list(op: &Op) -> bool {
    matches!(
        op,
        Op::ListNew
            | Op::ListLen
            | Op::ListGet { .. }
            | Op::ListSet { .. }
            | Op::ListPush
            | Op::ListPop
            | Op::ListCopy
    )
}

#[test]
fn loose_files_and_bare_lists_stay_dynamic() {
    let body = r#"
        func f(xs: list, ys: list<dynamic>) {
            xs.push(1); xs.push("two"); ys.push(true); ys[0] = 2.5;
            for (x in xs) { ys.push(x); }
            let mixed = [1, "two", true];
            let none = [];
            none.push(1); none.push("two");
        }
    "#;
    let checked = accept(body);
    assert!(!ops(&checked).into_iter().any(is_typed_list));

    let typed = r#"
        func f(xs: list<int>, i: int): int {
            var s: int = 0;
            for (x in xs) { s += x; }
            xs.push(s); xs[i] = 3;
            let ys = [1, 2, 3];
            s + xs[i] + ys.length
        }
    "#;
    let source = [Module {
        path: "t.hor",
        source: typed,
    }];
    let plain = compile(&source, Profile::Release);
    let loose = report(typed, TypingMode::Loose).unwrap();
    assert!(!ops(&loose).into_iter().any(is_typed_list));
    let print = |p: &Program| mir::print(p.mir()).unwrap();
    // A script on its own is checked.
    assert_eq!(print(&plain), print(&accept(typed)));
    assert_ne!(print(&plain), print(&loose));
    // One file can opt out of a checked project.
    let opted = accept(&format!("loose;\n{typed}"));
    assert!(!ops(&opted).into_iter().any(is_typed_list));
    assert!(ops(&accept(typed)).into_iter().any(is_typed_list));
    // What a loose file may do, a checked one reports.
    let mixed = r#"func f() { let xs = [1, 2]; xs.push("a"); }"#;
    assert!(report(mixed, TypingMode::Loose).is_ok());
    assert!(report(mixed, TypingMode::Checked).is_err());
}

#[test]
fn typed_lists_survive_the_text_form() {
    let source = format!(
        "{DECLARATIONS}{}",
        [
            "int", "f32", "float", "bool", "vec2", "vec3", "vec4", "Body", "Gear", "Hit", "text"
        ]
        .iter()
        .enumerate()
        .map(|(i, t)| format!(
            "func f{i}(xs: list<{t}>, n: int): list<{t}> {{
                    let out: list<{t}> = [];
                    for (x in xs) {{ out.push(x); }}
                    out[n] = xs.pop();
                    out[0] = xs[xs.length - 1];
                    out
                }}\n"
        ))
        .collect::<String>()
    );
    let program = accept(&source);
    let printed = mir::print(program.mir()).unwrap();
    let parsed = mir::parse(&printed).unwrap();
    mir::verify(&parsed).unwrap();
    assert_eq!(mir::print(&parsed).unwrap(), printed);
    let kinds = |m: &mir::Module| -> Vec<Type> { m.functions.values().map(|f| f.result).collect() };
    assert_eq!(kinds(&parsed), kinds(program.mir()));
    let lists = kinds(&parsed);
    for el in [Element::Vec2, Element::Vec3, Element::Vec4] {
        assert!(lists.contains(&Type::List(el)));
    }
    assert!(
        lists
            .iter()
            .any(|t| matches!(t, Type::List(Element::Class(_))))
    );
    assert!(
        lists
            .iter()
            .any(|t| matches!(t, Type::List(Element::Enum(_))))
    );
    assert!(
        lists
            .iter()
            .any(|t| matches!(t, Type::List(Element::Record(_))))
    );
}

/// Whether the loops of `source` read and write without a bounds check.
fn unchecked(source: &str) -> Vec<bool> {
    let program = accept(source);
    ops(&program)
        .iter()
        .filter_map(|op| match op {
            Op::ListGet { unchecked } | Op::ListSet { unchecked } => Some(*unchecked),
            _ => None,
        })
        .collect()
}

#[test]
fn a_bounds_check_goes_only_with_a_proof() {
    // The loop cannot leave the list, and nothing in it changes the length.
    for source in [
        "func f(xs: list<int>): int { var s: int = 0; for (x in xs) { s += x; } s }",
        "func f(xs: list<f32>) { for (i in 0..xs.length) { xs[i] = xs[i] * 2.0; } }",
        "func f(xs: list<int>): int { var s: int = 0; for (x in xs) { if (x > 3) { continue; } s += x; } s }",
    ] {
        let checks = unchecked(source);
        assert!(!checks.is_empty() && checks.iter().all(|&u| u), "{source}");
    }
    for source in [
        "func f(xs: list<int>, i: int): int => xs[i];",
        "func f(xs: list<int>, n: int) { for (i in 0..n) { xs[i] = 1; } }",
        "func f(xs: list<int>) { for (i in 0..xs.length) { xs[i] = 1; xs.pop(); } }",
        "func g(xs: list<int>) { xs.pop(); } func f(xs: list<int>) { for (i in 0..xs.length) { xs[i] = 1; g(xs); } }",
        "func f(xs: list<int>, ys: list<int>) { for (i in 0..xs.length) { ys[i] = 1; } }",
        "func f(xs: list<int>, g: dynamic) { for (i in 0..xs.length) { xs[i] = 1; g(); } }",
    ] {
        assert!(unchecked(source).iter().any(|&u| !u), "{source}");
    }
}
