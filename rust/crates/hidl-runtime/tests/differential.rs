//! Optimised and unoptimised profiles must agree (I1 at the MIR level):
//! Debug runs only literal folding, Dev and Release run the full pipeline.
#![cfg(feature = "vm")]
use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::{Value, Vm};

fn run(src: &str, profile: Profile, args: &[Value]) -> (Option<Value>, Option<String>) {
    let program = compile(
        &[Module {
            path: "diff.hor",
            source: src,
        }],
        profile,
    );
    assert!(program.error().is_none(), "{src}: {:?}", program.error());
    let mut vm = Vm::load(program).unwrap();
    let f = vm.program().lookup("diff.hor", "f").expect("f");
    let result = vm.call(f, args);
    let fault = vm.fault().map(|f| format!("{:?} {:?}", f.reason, f.site));
    (result.ok().filter(|_| fault.is_none()), fault)
}

fn agree(src: &str, args: &[Value]) {
    let reference = run(src, Profile::Debug, args);
    for profile in [Profile::Dev, Profile::Release] {
        assert_eq!(run(src, profile, args), reference, "{profile:?}: {src}");
    }
}

#[test]
fn loop_carried_values_are_not_folded() {
    for src in [
        // A value defined in the loop header and read two blocks later.
        "func f(n: int): int { var i = 0; var acc = 0; while (i < n) { let d = i * 2; if (n > 100) { acc += 1; } acc += d; i += 1; } acc }",
        "func f(n: int): int { var i = 0; var last = 0; while (i < n) { let d = i + 7; if (i == 3) { last = d; } else { if (i > 5) { last = d * 2; } } i += 1; } last }",
        "func f(n: int): int { var a = 1; var b = 1; for (i in 0..n) { let t = a + b; a = b; b = t; } b }",
        "func f(n: int): int { var x = 0; var y = 10; while (x < n) { if (x % 2 == 0) { y += x; } else { y -= 1; } x += 1; } y }",
        "func f(n: int): int { var total = 0; for (i in 0..n) { for (j in 0..i) { if (j == 2) continue; if (j > 4) break; total += i * j; } } total }",
        "func f(n: int): int { var s = 0; var k = 0; while (true) { k += 1; if (k > n) break; let m = k * k; if (m % 3 == 0) continue; s += m; } s }",
        "func f(n: int): int { var flag = false; var c = 0; for (i in 0..n) { if (flag) { c += 10; } flag = i > 2; } c }",
        "func f(n: int): int { var v = 5; var i = 0; while (i < n) { let w = v; v = 5; if (i > 1) { v = w + i; } i += 1; } v }",
    ] {
        for n in [0, 1, 2, 3, 4, 7, 12] {
            agree(src, &[Value::Int(n)]);
        }
    }
}

#[test]
fn closures_switches_and_text_agree() {
    for src in [
        "func f(n: int): int { var t = 0; let add = (x) => x + n; for (i in 0..n) { t = add(t); } t }",
        "func f(n: int): int { var c = 0; let bump = () => { c += 1; }; for (i in 0..n) { bump(); } c }",
        "func f(n: int): text { var s = \"\"; for (i in 0..n) { s = s + \"ab\"; } s }",
        "func f(n: int): int { if (n == 0) return 10; if (n == 1) return 20; n * 3 }",
        "func f(n: int): int { let xs: list<int> = []; for (i in 0..n) { xs.push(i * i); } var s = 0; for (x in xs) { s += x; } s }",
    ] {
        for n in [0, 1, 2, 5] {
            agree(src, &[Value::Int(n)]);
        }
    }
}

#[test]
fn faults_agree_on_site_and_reason() {
    for src in [
        "func f(n: int): int { var d = 3; for (i in 0..n) { d -= 1; } 10 / d }",
        "func f(n: int): int { let xs: list<int> = [1, 2, 3]; xs[n] }",
        "func f(n: int): int { var d = 1; if (n > 2) { d = 0; } n % d }",
    ] {
        for n in [0, 1, 2, 3, 4] {
            agree(src, &[Value::Int(n)]);
        }
    }
}

#[test]
fn record_fields_read_by_declared_name_whatever_the_layout() {
    // Defaults are stored after the supplied fields and `with` keeps the
    // supplied order, so a declared offset is not always the stored one.
    for src in [
        "struct P { x: int, y: int = this.x + 1, z: int } func f(n: int): int { let p = P { z: n, x: 2 }; p.x * 100 + p.y * 10 + p.z }",
        "struct P { x: int, y: int = this.x + 1, z: int } func f(n: int): int { let p = P { x: 1, z: 3 }; let q = p with { z: n }; q.y * 10 + q.z }",
        "struct P { a: int, b: int } func f(n: int): int { let p = P { b: n, a: 7 }; p.a - p.b }",
    ] {
        for n in [0, 4] {
            agree(src, &[Value::Int(n)]);
        }
    }
}

#[test]
fn an_object_in_a_struct_changes_and_names_in_brackets_have_their_types() {
    let holds = "class Mover { public: var x: f32 = 1; var at: vec2 = vec2(1, 2); } struct Held { mover: Mover, any: dynamic } struct Sale { price: float, part: float = 2 }";
    for (body, gives) in [
        ("let held = Held { mover: Mover(), any: Mover() }; held.mover.x = n as f32; held.mover.x += 2; held.mover.x", 5.0),
        ("let held = Held { mover: Mover(), any: Mover() }; held.any.x = n as f32; held.any.x += 1; held.any.x", 4.0),
        ("let (a, b): (f32, f32) = (3, 2); a / b", 1.5),
        ("let {x, y}: vec2 = (3, 2); x / y", 1.5),
        ("let any: dynamic = { price: n }; let {price, part}: Sale = any; price / part", 1.5),
        ("let pair = (n, 2); let (a, b): (int, int) = pair; (a + b) as float", 5.0),
    ] {
        let source = format!("{holds} func f(n: int): float {{ {body} }}");
        agree(&source, &[Value::Int(3)]);
        let (value, fault) = run(&source, Profile::Release, &[Value::Int(3)]);
        let value = value.map(|value| match value {
            Value::F64(value) => value,
            Value::F32(value) => value.into(),
            other => panic!("{source} {other:?}"),
        });
        assert_eq!((value, fault), (Some(gives), None), "{source}");
    }
    let pair = "struct Pair<A, B> { a: A, b: B } func start(): Task<int>? { return null; }";
    agree(&format!("{pair} func f(n: int): bool {{ let p = Pair {{ a: n, b: null }}; p.b == null && start() == null }}"), &[Value::Int(3)]);
}
