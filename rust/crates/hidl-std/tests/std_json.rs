//! `std.json` driven from HIDL source.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Trap, Value as V, Vm};
use hidl_std::{Capabilities, install};

const SOURCE: &str = r#"
struct Move { name: text, damage: int }
union Figure { circle(radius: float), blank }
class Fighter {
    var name: text = "Ryu";
    var health: int = 100;
    func hurt(n: int): int { health -= n; health }
}

func parse(source: text) => core.json.parse(source);
func round(source: text) => core.json.stringify(core.json.parse(source));
func pretty(source: text) => core.json.stringify_pretty(core.json.parse(source));
func attempt(source: text) => core.json.try_parse(source);
func pointer(source: text, path: text) =>
    core.json.stringify(core.json.get_path(core.json.parse(source), path));

func vectors() => core.json.stringify([vec2(1.0, 2.5), vec3(1.0, 2.0, 3.0), vec4(1.0, 2.0, 3.0, 4.0)]);
func numbers() => core.json.stringify([4fr, 12px, 1.2.3, true, null]);
func payload(): dynamic => core.compress.inflate(core.compress.deflate("hello"));
func base64() => core.json.stringify(payload());
func array() => core.json.encode(payload(), new { bytes: "array" });
func shape_json() => core.json.stringify(Move { name: "Jab", damage: 5 });
func tagged() => core.json.encode(Move { name: "Jab", damage: 5 }, new { tagged: true });
func instance() => core.json.stringify(Fighter());
func variants() => core.json.stringify([Figure.blank, Figure.circle(2.5)]);
// The check refuses it where it is written out in the call.
func unknown_option() { let options: dynamic = new { nope: true }; return core.json.encode(1, options); }

func write(path: text) => core.json.write_file(path, new { a: [1, 2], b: "c" }, true);
func read(path: text) => core.json.stringify(core.json.read_file(path));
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
fn check(vm: &mut Vm, name: &str, args: &[V], want: &str) {
    let got = call(vm, name, args);
    assert_eq!(got, Ok(s(want)), "{name}: {:?}", vm.fault());
}

#[track_caller]
fn faults(vm: &mut Vm, name: &str, args: &[V]) {
    assert_eq!(call(vm, name, args), Err(Trap::Fault), "{name} {args:?}");
    vm.abandon();
    vm.finish_tick().unwrap();
}

#[test]
fn primitives_lists_and_maps_round_trip_in_order() {
    let mut v = vm(Capabilities::default());
    for source in [
        r#"{"z":1,"a":[true,false,null],"m":{"k":"v"}}"#,
        r#"[-9223372036854775808,9223372036854775807,0,-0.0,1.5]"#,
        r#"["line\nbreak","quote\"d",""]"#,
        "[]",
        "{}",
    ] {
        check(&mut v, "round", &[s(source)], source);
    }
    check(&mut v, "round", &[s("[-0, 1]")], "[0,1]");
    check(
        &mut v,
        "pretty",
        &[s(r#"{"a":[1,2]}"#)],
        "{\n  \"a\": [\n    1,\n    2\n  ]\n}",
    );
}

#[test]
fn hidl_values_convert() {
    let mut v = vm(Capabilities::default());
    for (name, want) in [
        ("vectors", "[[1.0,2.5],[1.0,2.0,3.0],[1.0,2.0,3.0,4.0]]"),
        ("numbers", r#"["4fr","12px","1.2.3",true,null]"#),
        ("base64", r#""aGVsbG8=""#),
        ("array", "[104,101,108,108,111]"),
        ("shape_json", r#"{"name":"Jab","damage":5}"#),
        ("tagged", r#"{"$type":"Move","name":"Jab","damage":5}"#),
        ("instance", r#"{"name":"Ryu","health":100}"#),
        ("variants", r#"["blank",{"circle":[2.5]}]"#),
    ] {
        check(&mut v, name, &[], want);
    }
    faults(&mut v, "unknown_option", &[]);
}

#[test]
fn json_pointer_follows_rfc_6901() {
    let mut v = vm(Capabilities::default());
    let source = s(r#"{"a":{"b/c":[10,20]},"m~n":1}"#);
    for (path, want) in [
        ("/a/b~1c/1", "20"),
        ("/m~0n", "1"),
        ("/missing", "null"),
        ("/a/b~1c/01", "null"),
        ("/a/b~1c/-", "null"),
        ("", r#"{"a":{"b/c":[10,20]},"m~n":1}"#),
    ] {
        check(&mut v, "pointer", &[source.clone(), s(path)], want);
    }
    faults(&mut v, "pointer", &[source.clone(), s("a")]);
    faults(&mut v, "pointer", &[source, s("/m~2n")]);
}

#[test]
fn bad_input_faults_and_try_parse_returns_null() {
    let mut v = vm(Capabilities::default());
    let deep = "[".repeat(100);
    let long = "x".repeat((1 << 20) + 1);
    for bad in [
        "[1,]",
        "18446744073709551616",
        "-9223372036854775809",
        "1e500",
        r#""\udc00""#,
        r#"{"a":1,"a":2}"#,
        "1 2",
        &deep,
        &long,
    ] {
        faults(&mut v, "parse", &[s(bad)]);
        assert_eq!(call(&mut v, "attempt", &[s(bad)]), Ok(V::Null));
    }
}

#[cfg(feature = "system")]
#[test]
fn files_need_the_fs_capability() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out").join("data.json");
    let arg = s(path.to_str().unwrap());

    let mut sandboxed = vm(Capabilities::default());
    faults(&mut sandboxed, "write", std::slice::from_ref(&arg));
    assert!(!path.exists());

    let mut caps = Capabilities::default();
    caps.fs = true;
    let mut v = vm(caps);
    assert_eq!(
        call(&mut v, "write", std::slice::from_ref(&arg)),
        Ok(V::Null),
        "{:?}",
        v.fault()
    );
    assert!(std::fs::read_to_string(&path).unwrap().contains("\n  \"a\""));
    check(&mut v, "read", &[arg], r#"{"a":[1,2],"b":"c"}"#);
}
