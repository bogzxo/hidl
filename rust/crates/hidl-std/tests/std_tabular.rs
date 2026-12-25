//! `std.toml` and `std.csv` driven from HIDL source.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Trap, Value as V, Vm};
use hidl_std::{Capabilities, install};

const SOURCE: &str = r#"
func toml_json(source: text): text => core.json.stringify(core.toml.parse(source));
func toml_attempt(source: text): dynamic => core.toml.try_parse(source);
func toml_round(source: text): text => toml_json(core.toml.stringify(core.json.parse(source)));
func toml_text(source: text): text => core.toml.stringify(core.json.parse(source));

func rows(source: text): text => core.json.stringify(core.csv.parse(source));
func cells(source: text): text =>
    core.json.stringify(core.csv.parse(source, new { headers: false }));
func dialect(source: text): text =>
    core.json.stringify(core.csv.parse(source, new { delimiter: ";", trim: true }));
func write(source: text): text => core.csv.stringify(core.json.parse(source));
func write_bare(source: text): text =>
    core.csv.stringify(core.json.parse(source), new { headers: false, delimiter: ";" });
"#;

fn vm() -> Vm {
    let program = try_compile(
        &[Module {
            path: "test.hor",
            source: SOURCE,
        }],
        Profile::Debug,
    )
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    install(&mut vm, Capabilities::default()).unwrap();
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
fn check(vm: &mut Vm, name: &str, source: &str, want: &str) {
    let got = call(vm, name, &[s(source)]);
    assert_eq!(got, Ok(s(want)), "{name}: {:?}", vm.fault());
}

#[track_caller]
fn faults(vm: &mut Vm, name: &str, source: &str) {
    assert_eq!(
        call(vm, name, &[s(source)]),
        Err(Trap::Fault),
        "{name} {source}"
    );
    vm.abandon();
    vm.finish_tick().unwrap();
}

#[test]
fn toml_parses_in_document_order() {
    let mut v = vm();
    check(
        &mut v,
        "toml_json",
        "title = \"x\"\n[b]\nz = 1\na = [1.5, true]\nwhen = 1979-05-27T07:32:00Z\n",
        r#"{"title":"x","b":{"z":1,"a":[1.5,true],"when":"1979-05-27T07:32:00Z"}}"#,
    );
    faults(&mut v, "toml_json", "a = ");
    faults(&mut v, "toml_json", "a = 1\na = 2\n");
    assert_eq!(call(&mut v, "toml_attempt", &[s("a = ")]), Ok(V::Null));
}

#[test]
fn toml_stringify_round_trips() {
    let mut v = vm();
    let source = r#"{"name":"x","n":[1,2],"t":{"a":1}}"#;
    check(&mut v, "toml_round", source, source);
    faults(&mut v, "toml_text", "[1,2]");
    faults(&mut v, "toml_text", r#"{"a":null}"#);
}

#[test]
fn csv_parses_maps_and_lists() {
    let mut v = vm();
    let source = "name,hp\nryu,100\n\"k,en\",90\n";
    check(
        &mut v,
        "rows",
        source,
        r#"[{"name":"ryu","hp":"100"},{"name":"k,en","hp":"90"}]"#,
    );
    check(
        &mut v,
        "cells",
        source,
        r#"[["name","hp"],["ryu","100"],["k,en","90"]]"#,
    );
    check(
        &mut v,
        "dialect",
        "a ; b\n 1 ;2 \n",
        r#"[{"a":"1","b":"2"}]"#,
    );
    faults(&mut v, "rows", "a,b\n1\n");
    faults(&mut v, "rows", "a,a\n1,2\n");
}

#[test]
fn csv_stringifies_maps_and_lists() {
    let mut v = vm();
    check(
        &mut v,
        "write",
        r#"[{"name":"ryu","hp":100},{"hp":90,"name":"k,en"}]"#,
        "name,hp\nryu,100\n\"k,en\",90\n",
    );
    check(&mut v, "write", r#"[["a","b"],[1,true]]"#, "a,b\n1,true\n");
    check(&mut v, "write", "[]", "");
    check(
        &mut v,
        "write_bare",
        r#"[{"a":1,"b":null}]"#,
        "1;\n",
    );
    faults(&mut v, "write", r#"[{"a":1},{"b":2}]"#);
    faults(&mut v, "write", r#"[[[1]]]"#);
}

/// What the program `source` is refused for, or nothing.
fn refused(source: &str) -> Vec<String> {
    let modules = [Module { path: "test.hor", source }];
    let error = try_compile(&modules, Profile::Debug).err();
    error.map_or(vec![], |error| error.problems().into_iter().map(|(_, why)| why).collect())
}

#[test]
fn an_option_that_is_not_there_is_told_before_the_program_runs() {
    let said = refused("func f(a: text): dynamic => csv.parse(a, { header: false });");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("`csv.parse` has no option `header`. It takes headers, delimiter and trim."), "{said:?}");
    let said = refused("func f(a: text) { let all: list<(text, int)> = core.csv.parse(a, new { headers: false, seperator: \";\" }); }");
    assert!(said.len() == 1 && said[0].contains("no option `seperator`"), "{said:?}");
    let said = refused("func f(): text => json.encode(1, { \"indent\": true });");
    assert!(said.len() == 1 && said[0].contains("It takes pretty, bytes and tagged."), "{said:?}");
}

/// The check knows the options from a table of its own, and the library has to take each of them.
#[test]
fn the_library_takes_every_option_that_the_check_knows() {
    let value = |option: &str| match option {
        "delimiter" => "\";\"",
        "bytes" => "\"array\"",
        _ => "true",
    };
    let first = |name: &str| match name {
        "csv.parse" => Some("\"a;b\\n1;2\""),
        "csv.stringify" => Some("[[1, 2]]"),
        "json.encode" => Some("[1, 2]"),
        // The others need the network or another program.
        _ => None,
    };
    let mut tried = 0;
    for (name, options) in hidl_compiler::library::OPTIONS {
        let Some(first) = first(name) else { continue };
        for option in options {
            let source = format!("func f() {{ {name}({first}, {{ {option}: {} }}); }}", value(option));
            let program = try_compile(&[Module { path: "test.hor", source: &source }], Profile::Debug).unwrap();
            let mut vm = Vm::load(program).unwrap();
            install(&mut vm, Capabilities::default()).unwrap();
            assert!(call(&mut vm, "f", &[]).is_ok(), "{source} {:?}", vm.fault());
            tried += 1;
        }
    }
    assert_eq!(tried, 9);
}
