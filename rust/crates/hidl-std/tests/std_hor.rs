//! `std.hor` persistence driven from HIDL source.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Trap, Value as V, Vm};
use hidl_std::{Capabilities, install};

const SOURCE: &str = r#"
struct Move { name: text, damage: int, reach: float }
enum Mode { held, once }
union Figure { circle(radius: float), blank }
class Fighter { public:
    var name: text = "Ryu";
    var health: int = 100;
    func hurt(n: int): int { health -= n; health }
}

func sample(): dynamic => new {
    move: Move { name: "Jab \"quick\"\n\t{x} \\", damage: 5, reach: 1.5 },
    mode: Mode.once,
    figure: Figure.circle(2.5),
    none: Figure.blank,
    spot: vec2(1.0, -2.5),
    at3: vec3(1.0, 2.0, 3.0),
    at4: vec4(1.0, 2.0, 3.0, 4.0),
    nested: [[1, 2], [], [null, true, -3]],
    lookup: core.json.parse("{\"b\":{\"a b\":[1]},\"a\":2}"),
    raw: core.compress.inflate(core.compress.deflate("hello")),
};

func encoded(): text => core.hor.encode(sample());
func pretty(): text => core.hor.encode_pretty(sample());
func again(source: text): text => core.hor.encode(core.hor.decode(source));
func indented(source: text): text => core.hor.encode_pretty(core.hor.decode(source));
func attempt(source: text): dynamic => core.hor.try_decode(source);
func read(source: text): dynamic => core.hor.decode(source);

func damage_of(m: Move): int => m.damage;
func radius_of(f: Figure): float => match f { circle(r) => r, blank => 0.0 };
func move_damage(source: text): int => damage_of(core.hor.decode(source).move);
func figure_radius(source: text): float => radius_of(core.hor.decode(source).figure);
func mode_matches(source: text): bool => core.hor.decode(source).mode == Mode.once;

func saved_fighter(): text {
    let f = Fighter();
    f.hurt(30);
    core.hor.encode(f)
}
func reloaded(source: text): int {
    let f = Fighter();
    core.hor.apply(f, core.hor.decode(source));
    f.hurt(1)
}
func health_of(f: Fighter): int => f.health;
func decoded_health(source: text): int => health_of(core.hor.decode(source));

func save(path: text) => core.hor.save(path, new { a: 1 });
func load(path: text): text => core.hor.encode(core.hor.load(path));
func try_load(path: text): dynamic => core.hor.try_load(path);
"#;

fn vm(caps: Capabilities) -> Vm {
    let program = try_compile(
        &[Module {
            path: "test.hor",
            source: SOURCE,
        }],
        Profile::Debug,
    )
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    install(&mut vm, caps).unwrap();
    vm
}

fn call(vm: &mut Vm, name: &str, args: &[V]) -> Result<V, Trap> {
    let id = vm.program().lookup("test.hor", name).unwrap();
    vm.call(id, args)
}

fn s(value: &str) -> V {
    V::Text(value.into())
}

#[track_caller]
fn text(vm: &mut Vm, name: &str, args: &[V]) -> String {
    match call(vm, name, args) {
        Ok(V::Text(t)) => t.as_str().to_owned(),
        other => panic!("{name}: {other:?} {:?}", vm.fault()),
    }
}

#[track_caller]
fn faults(vm: &mut Vm, name: &str, args: &[V]) {
    assert_eq!(call(vm, name, args), Err(Trap::Fault), "{name} {args:?}");
    vm.abandon();
    vm.finish_tick().unwrap();
}

#[track_caller]
fn parses(data: &str) {
    let source = format!("let data = {data};\n");
    let parsed = hidl_syntax::parse(&source, hidl_syntax::ParseOptions::default());
    assert!(parsed.errors.is_empty(), "{data}: {:?}", parsed.errors);
}

#[test]
fn typed_data_round_trips() {
    let mut v = vm(Capabilities::default());
    let compact = text(&mut v, "encoded", &[]);
    for part in [
        "move: Move { name: ",
        r#""Jab \"quick\"\n\t{x} \\""#,
        "damage: 5, reach: 1.5 }",
        "mode: Mode.once",
        "figure: Figure.circle(2.5)",
        "none: Figure.blank",
        "spot: vec2(1, -2.5)",
        "at3: vec3(1, 2, 3)",
        "at4: vec4(1, 2, 3, 4)",
        "nested: [[1, 2], [], [null, true, -3]]",
        r#"lookup: { "b": { "a b": [1] }, "a": 2 }"#,
        r#"raw: bytes("aGVsbG8=")"#,
    ] {
        assert!(compact.contains(part), "{part} not in {compact}");
    }
    assert!(!compact.contains('\n'));
    parses(&compact);
    assert_eq!(text(&mut v, "again", &[s(&compact)]), compact);

    let pretty = text(&mut v, "pretty", &[]);
    assert!(pretty.contains("\n    mode: Mode.once,\n"), "{pretty}");
    parses(&pretty);
    assert_eq!(text(&mut v, "again", &[s(&pretty)]), compact);

    // Decoded values keep their nominal identity.
    assert_eq!(
        call(&mut v, "move_damage", &[s(&compact)]),
        Ok(V::Int(5)),
        "{:?}",
        v.fault()
    );
    assert_eq!(
        call(&mut v, "figure_radius", &[s(&compact)]),
        Ok(V::F64(2.5)),
        "{:?}",
        v.fault()
    );
    assert_eq!(
        call(&mut v, "mode_matches", &[s(&compact)]),
        Ok(V::Bool(true)),
        "{:?}",
        v.fault()
    );
}

#[test]
fn class_instances_reload_with_their_methods() {
    let mut v = vm(Capabilities::default());
    let saved = text(&mut v, "saved_fighter", &[]);
    assert_eq!(saved, r#"Fighter { name: "Ryu", health: 70 }"#);
    assert_eq!(
        call(&mut v, "reloaded", &[s(&saved)]),
        Ok(V::Int(69)),
        "{:?}",
        v.fault()
    );
    assert_eq!(
        call(&mut v, "decoded_health", &[s(&saved)]),
        Ok(V::Int(70)),
        "{:?}",
        v.fault()
    );
}

#[test]
fn literal_forms_are_canonical() {
    let mut v = vm(Capabilities::default());
    for form in [
        "null",
        "[true, false, null]",
        "-9223372036854775808",
        "[1.0, -0.0, 1e300, 5e-324]",
        "(1, \"two\")",
        "[4fr, -4fr, 12px, -3px, 50%, 90deg, 250ms, 1.5s, 2em, 10pt]",
        "1.2.3",
        "new {}",
        "{}",
        r#"{ "a": 1 }"#,
        r#"new { a: 1, "not a name": 2 }"#,
        r#""\u{7}\0🐾""#,
        "Widget { size: 2 }",
        "Widget {}",
        "Colour.red",
        "Colour.mix(1, [2])",
    ] {
        parses(form);
        assert_eq!(text(&mut v, "again", &[s(form)]), form);
    }
    assert_eq!(
        text(&mut v, "indented", &[s("new { a: 1, b: [[1]] }")]),
        "new {\n    a: 1,\n    b: [\n        [1],\n    ],\n}"
    );
    assert_eq!(
        text(&mut v, "again", &[s("// note\nnew {a:0x1F,}")]),
        "new { a: 31 }"
    );
}

#[test]
fn decode_rejects_anything_that_is_not_data() {
    let mut v = vm(Capabilities::default());
    let deep = "[".repeat(100) + &"]".repeat(100);
    for bad in [
        "new {a: unsafe()}",
        "new {a: name}",
        "name",
        "this",
        "a.b.c",
        "os.exit()",
        "1 + 2",
        "!true",
        "-name",
        "x => 1",
        "(x) => x",
        "{ 1 }",
        "new { a }",
        "new { a.b: 1 }",
        "new { a => 1 }",
        "new { a: 1, a: 2 }",
        "new { a: 1, ...other }",
        "[...other]",
        r#"$"x{1}""#,
        "1..2",
        "comptime 1",
        "try 1 else 2",
        "if (true) { 1 }",
        "vec2(1)",
        "vec2(a, b)",
        r#"bytes("!!")"#,
        "bytes(data)",
        "1; run()",
        "1) + (2",
        "1); let x = (2",
        "1, 2",
        "[1,",
        "",
        &deep,
    ] {
        faults(&mut v, "read", &[s(bad)]);
        assert_eq!(call(&mut v, "attempt", &[s(bad)]), Ok(V::Null), "{bad}");
    }
}

#[cfg(feature = "system")]
#[test]
fn save_is_atomic_and_load_reads_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.hor");
    let arg = s(path.to_str().unwrap());
    let mut caps = Capabilities::default();
    caps.fs = true;
    let mut v = vm(caps);
    assert_eq!(
        call(&mut v, "try_load", std::slice::from_ref(&arg)),
        Ok(V::Null)
    );
    for _ in 0..2 {
        assert_eq!(
            call(&mut v, "save", std::slice::from_ref(&arg)),
            Ok(V::Null),
            "{:?}",
            v.fault()
        );
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "new {\n    a: 1,\n}\n"
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(text(&mut v, "load", &[arg]), "new { a: 1 }");
}
