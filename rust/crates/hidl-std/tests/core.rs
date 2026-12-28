use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{
    Trap, Value as V, Vm,
    bindings::{Error, Kind},
    vm::{Limits, Reason},
};
use hidl_std::{Capabilities, install};
fn vm(src: &str, profile: Profile) -> Vm {
    let p = try_compile(
        &[Module {
            path: "core.hor",
            source: src,
        }],
        profile,
    )
    .unwrap();
    let mut vm = Vm::load(p).unwrap();
    install(&mut vm, Capabilities::default()).unwrap();
    vm
}
fn call(vm: &mut Vm, name: &str, args: &[V]) -> Result<V, Trap> {
    let id = vm.program().lookup("core.hor", name).unwrap();
    vm.call(id, args)
}
fn s(value: &str) -> V {
    V::Text(value.into())
}

#[test]
fn profile_rows() {
    let src = include_str!("rows.hor");
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let mut v = vm(src, profile);
        for (name, want) in [
            ("unicode", s("SS/🐾/界")),
            ("compose", s("{5} true null")),
            ("scalars", V::Int(3)),
            ("ordered", s(r#"{"z":3,"a":2}"#)),
            ("arrays", s("[4,3,2]")),
            ("data", s(r#"new {z:1,a:["🐾",null]}"#)),
            ("seed", V::Int(0xe220a8397b1dcdafu64 as i64)),
            ("root", V::F64(f64::from_bits(0x3ff428a2f98d728b))),
            ("shadow", V::Int(7)),
        ] {
            let actual = call(&mut v, name, &[]);
            assert_eq!(actual, Ok(want), "{profile:?} {name} {:?}", v.fault());
            assert!(v.fault().is_none());
            v.finish_tick().unwrap();
        }
        assert_eq!(
            install(&mut v, Capabilities::default()),
            Err(Error::Duplicate)
        );
        assert_eq!(
            v.host_function(Kind::Effect, "core.random.bits"),
            Err(Error::Denied)
        );
    }
}
#[test]
fn source_order_snapshot_and_real_lambda_capture() {
    let mut v = vm(
        r#"
        func collect(xs:list<int>, extra:int) {
            xs.filter(it > 0).map(x => x + extra).map(it * 2)
        }
        func run() => core.json.stringify(collect([1,0,2],5));
    "#,
        Profile::Debug,
    );
    assert_eq!(
        call(&mut v, "run", &[]),
        Ok(s("[12,14]")),
        "{:?}",
        v.fault()
    );
}
#[test]
fn malformed_and_bounded_data_fault_at_call() {
    let src = "func read(x:text) => core.json.parse(x); func data(x:text)=>core.hidl.parse(x);";
    let mut v = vm(src, Profile::Debug);
    for (name, bad) in [
        ("read", "[1,]"),
        ("read", "9223372036854775808"),
        ("read", "1e500"),
        ("read", "01"),
        ("read", r#"{"a":1,"\u0061":2}"#),
        ("read", "false true"),
        ("read", r#""\ud800""#),
        ("read", &"[".repeat(10000)),
        ("read", &"x".repeat((1 << 20) + 1)),
        ("data", "new {a:unsafe()}"),
        ("data", "new {a:1,a:2}"),
        ("data", "new {a:1}; run()"),
    ] {
        assert_eq!(call(&mut v, name, &[s(bad)]), Err(Trap::Fault));
        let f = v.fault().unwrap();
        assert!(
            matches!(
                f.reason,
                Reason::Host {
                    error: Error::Data(_) | Error::Failed(_),
                    ..
                }
            ),
            "{f:?}"
        );
        assert_eq!(f.reason.code(), "V007");
        v.abandon();
        v.finish_tick().unwrap();
    }
}
#[test]
fn graph_alias_cycle_and_stale_handles() {
    let mut v = vm(
        "func encode(x:dynamic)=>core.json.stringify(x);",
        Profile::Debug,
    );
    let row = v.heap_mut().list_from(vec![V::Int(9)]).unwrap();
    let h = v
        .heap_mut()
        .list_from(vec![V::List(row), V::List(row)])
        .unwrap();
    assert_eq!(call(&mut v, "encode", &[V::List(h)]), Ok(s("[[9],[9]]")));
    v.heap_mut().push(row, V::List(h)).unwrap();
    assert_eq!(call(&mut v, "encode", &[V::List(h)]), Err(Trap::Fault));
    assert!(matches!(
        v.fault().unwrap().reason,
        Reason::Host {
            error: Error::Data("cyclic data"),
            ..
        }
    ));
    v.abandon();
    v.heap_mut().set_gc_interval(std::num::NonZeroU64::MIN);
    v.finish_tick().unwrap();
    assert_eq!(v.heap().validate(&V::List(h)), Err(Trap::StaleHandle));
    assert_eq!(call(&mut v, "encode", &[V::List(h)]), Err(Trap::Fault));
    assert_eq!(v.fault().unwrap().reason, Reason::Stale);
    assert_eq!(
        v.bindings
            .invoke(v.heap(), Kind::Engine, "core.json.stringify", &[V::List(h)]),
        Err(Error::Denied)
    );
}
#[test]
fn numeric_and_unicode_round_trip() {
    let mut v = vm(
        "func json(x:text)=>core.json.stringify(core.json.parse(x)); func data(x:text)=>core.hidl.stringify(core.hidl.parse(x));",
        Profile::Debug,
    );
    assert_eq!(call(&mut v, "json", &[s("-0")]), Ok(s("0")));
    for x in [
        r#"[-9223372036854775808,9223372036854775807,0,-0.0,1.0000000000000002,5e-324]"#,
        r#"["ß","🐾","\r\n","\u0000"]"#,
    ] {
        for mode in ["json", "data"] {
            assert_eq!(
                call(&mut v, mode, &[s(x)]),
                Ok(s(x)),
                "{mode}: {:?}",
                v.fault()
            );
        }
    }
    assert_eq!(
        call(&mut v, "json", &[s(r#""\ud83d\udc3e""#)]),
        Ok(s(r#""🐾""#))
    );
}
#[test]
fn core_is_sealed_and_survives_collection() {
    let mut v = vm("func run()=>core.math;", Profile::Debug);
    let m = v.program().mir();
    assert_eq!(
        hidl_compiler::mir::parse(&hidl_compiler::mir::print(m).unwrap()).unwrap(),
        *m
    );
    let V::Object(h) = call(&mut v, "run", &[]).unwrap() else {
        panic!()
    };
    assert_eq!(
        v.heap_mut().set_field(h, "exp", V::Null),
        Err(Trap::ReadOnlyRecord)
    );
    v.heap_mut().set_gc_interval(std::num::NonZeroU64::MIN);
    v.finish_tick().unwrap();
    assert_eq!(call(&mut v, "run", &[]), Ok(V::Object(h)));
}
#[test]
fn explicit_installation_contract() {
    let src = "func run()=>core.math.exp(1.0);";
    let p = try_compile(
        &[Module {
            path: "core.hor",
            source: src,
        }],
        Profile::Debug,
    )
    .unwrap();
    let mut v = Vm::with_limits(
        p,
        Limits {
            heap_bytes: 1024,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(
        install(&mut v, Capabilities::default()),
        Err(Error::Heap(Trap::HeapLimit))
    );
    assert!(v.bindings.lookup("core.math.exp").is_none());
    assert_eq!(call(&mut v, "run", &[]), Err(Trap::Fault));
}
#[test]
fn range_arity_and_type_failures() {
    for expr in [
        "core.text.slice(\"a\",0,2)",
        "core.format.render(\"{}\",[])",
        "core.text.split(\"bad\",core.text.slice(\"a\",0,0))",
        "core.json.stringify(core.math.log(-1.0))",
    ] {
        let mut v = vm(&format!("func run()=>{expr};"), Profile::Debug);
        assert_eq!(call(&mut v, "run", &[]), Err(Trap::Fault), "{expr}");
        assert!(
            matches!(v.fault().unwrap().reason, Reason::Host { .. }),
            "{expr} {:?}",
            v.fault()
        );
    }
}

#[test]
fn print_and_log_reach_the_host_sink_not_stdout() {
    let src = r#"
    func run(n: int) {
        core.print("a");
        core.println(n);
        core.println([1, 2.5, "x"]);
        core.log.info("ready");
        core.log.warn(true);
        core.log.error(null);
    }
    "#;
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let mut v = vm(src, profile);
        assert_eq!(call(&mut v, "run", &[V::Int(7)]), Ok(V::Null));
        assert!(v.fault().is_none(), "{:?}", v.fault());
        assert_eq!(
            v.take_output(),
            "a7\n[1, 2.5, \"x\"]\n[info] ready\n[warn] true\n[error] null\n"
        );
        assert_eq!(v.take_output(), "");
    }
}

const LARGE: &str = r#"func joined(xs: list): list => core.list.concat(xs, xs);
func turned(xs: list): list => core.list.reverse(xs);
func parts(all: text): list => core.text.split(all, ",");
func grows(): int { let xs = [0]; for x in 0..1000000 { xs.push(x); } xs.length }
func fills(): int { let m: map<text, int> = {}; for x in 0..1000000 { m[$"{x}"] = x; } m.length }
func copies(m: map): int { let all: list<dynamic> = []; for x in 0..100 { all.push(core.map.with(m, "a", x)); } all.length }
func repeated(): text => core.text.repeat("ab", 9223372036854775807);
func replaced(all: text): text => core.text.replace(all, ",", all);
func padded(): text => core.text.pad_end("a", 9223372036854775807);
"#;

#[test]
fn what_is_too_large_stops_with_its_line_before_it_is_made() {
    // A fault is an error for the host in Debug alone. In Release it gets `null` and finds the fault.
    for (profile, ends) in [(Profile::Debug, Err(Trap::Fault)), (Profile::Release, Ok(V::Null))] {
        too_large(profile, &ends);
    }
}
fn too_large(profile: Profile, ends: &Result<V, Trap>) {
    let program = || try_compile(&[Module { path: "core.hor", source: LARGE }], profile).unwrap();
    let small = Limits { heap_bytes: 512 << 10, ..Limits::default() };
    let commas = s(&",".repeat(100_000));
    for (at, (name, code)) in [
        ("joined", "V006"),
        ("turned", "V006"),
        ("parts", "V006"),
        ("grows", "V006"),
        ("fills", "V006"),
        ("copies", "V006"),
        ("repeated", "V007"),
        ("replaced", "V007"),
        ("padded", "V007"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut v = Vm::with_limits(program(), small).unwrap();
        install(&mut v, Capabilities::default()).unwrap();
        let args = match name {
            "joined" | "turned" => vec![V::List(v.heap_mut().list_from(vec![V::Int(1); 18_000]).unwrap())],
            "parts" | "replaced" => vec![commas.clone()],
            "copies" => {
                let map = v.heap_mut().alloc_map().unwrap();
                for x in 0..500 {
                    v.heap_mut().map_insert(map, &x.to_string(), V::Int(x)).unwrap();
                }
                vec![V::Map(map)]
            }
            _ => vec![],
        };
        assert_eq!(call(&mut v, name, &args), *ends, "{name}");
        let fault = v.fault().unwrap_or_else(|| panic!("{name} ends without a fault"));
        assert_eq!((fault.reason.code(), fault.line as usize), (code, at + 1), "{name}: {}", fault.reason);
        if code == "V007" {
            assert!(fault.reason.to_string().ends_with("the text is too long"), "{name}: {}", fault.reason);
        }
    }
}

#[test]
fn a_map_has_no_fixed_size() {
    let mut v = vm("func more(m: map): int => core.map.with(core.map.without(m, \"7\"), \"new\", 1).length;", Profile::Release);
    let map = v.heap_mut().alloc_map().unwrap();
    for x in 0..5000 {
        v.heap_mut().map_insert(map, &x.to_string(), V::Int(x)).unwrap();
    }
    assert_eq!(call(&mut v, "more", &[V::Map(map)]), Ok(V::Int(5000)));
}

/// Going back in time plays a tick again from what a checkpoint kept.
#[test]
fn a_list_is_shuffled_the_same_way_when_its_tick_is_played_again() {
    let source = "func tick(): text => $\"{random.shuffle([1, 2, 3, 4, 5, 6, 7, 8, 9])}\";";
    let mut v = vm(source, Profile::Release);
    v.heap_mut().seed_random(5);
    let first = call(&mut v, "tick", &[]).unwrap();
    v.finish_tick().unwrap();
    let kept = v.checkpoint().unwrap();
    let next = call(&mut v, "tick", &[]).unwrap();
    assert_ne!(next, first, "chance goes on");
    v.restore(&kept).unwrap();
    assert_eq!(call(&mut v, "tick", &[]), Ok(next.clone()));
    // Another machine has the library already, as the checkpoint has it.
    let mut other = kept.restore().unwrap();
    assert_eq!(call(&mut other, "tick", &[]), Ok(next));
}

#[test]
fn lists_and_maps_are_compared_by_what_they_hold() {
    for (expression, wanted) in [
        ("core.list.equal([1, 2], [1, 2])", true),
        ("core.list.equal([1, 2], [2, 1])", false),
        ("core.list.equal([1, 2], [1, 2, 3])", false),
        ("core.list.equal([], [])", true),
        ("core.list.equal([1], [1.0])", true),
        ("core.list.equal([1, \"a\", null], [1, \"a\", null])", true),
        ("core.list.equal([1s], [1000ms])", true),
        ("core.list.equal([[1], { \"a\": [2] }], [[1], { \"a\": [2] }])", true),
        ("core.list.equal([[1], { \"a\": [2] }], [[1], { \"a\": [3] }])", false),
        ("core.list.equal([Item { name: \"a\" }], [Item { name: \"a\" }])", true),
        ("core.list.equal([Item { name: \"a\" }], [Item { name: \"b\" }])", false),
        ("core.list.equal([shelf], [shelf])", true),
        ("core.list.equal([shelf], [Shelf()])", false),
        ("core.list.equal(round, other_round)", true),
        ("core.map.equal({ \"a\": 1, \"b\": 2 }, { \"b\": 2, \"a\": 1 })", true),
        ("core.map.equal({ \"a\": 1, \"b\": 2 }, { \"b\": 2, \"c\": 1 })", false),
        ("core.map.equal({ \"a\": 1 }, { \"a\": 1, \"b\": 2 })", false),
        ("core.map.equal(typed, { \"a\": 1 })", true),
        // As `in` has it.
        ("core.list.index_of([Item { name: \"a\" }, Item { name: \"b\" }], Item { name: \"b\" }) == 1", true),
        ("core.list.index_of([[1]], [1]) == -1", true),
        ("core.list.index_of([9007199254740993], 9007199254740992) == -1", true),
    ] {
        let source = format!(
            "struct Item {{ name: text }}
            class Shelf {{ public: var rows: int = 1; }}
            func run(): bool {{
                let shelf = Shelf();
                let round: list<dynamic> = [1];
                round.push(round);
                let other_round: list<dynamic> = [1];
                other_round.push(other_round);
                let typed: map<text, int> = {{ \"a\": 1 }};
                {expression}
            }}"
        );
        let mut v = vm(&source, Profile::Release);
        assert_eq!(call(&mut v, "run", &[]), Ok(V::Bool(wanted)), "{expression} {:?}", v.fault());
    }
}

#[test]
fn numbers_have_one_order_whatever_their_type() {
    // As `float` the first two are the same number, and sorting must not meet a contradiction there.
    let source = "func run(): text => $\"{core.list.sort([9007199254740993, 9007199254740992, 9007199254740992.0, 0.5, -1])}\";
    func none(): list => [1.0, 0.0 / 0.0].sort_by(it);
    func least(): dynamic => [1.0, 0.0 / 0.0].min_by(it);";
    // Only there a fault is an error for the host too.
    let mut v = vm(source, Profile::Debug);
    assert_eq!(call(&mut v, "run", &[]), Ok(s("[-1, 0.5, 9007199254740992, 9007199254740992, 9007199254740993]")));
    for (name, says) in [("none", "sort_by doesn't support this"), ("least", "min_by doesn't support this")] {
        assert_eq!(call(&mut v, name, &[]), Err(Trap::Fault));
        let says_it = v.fault().unwrap().reason.to_string();
        assert!(says_it.starts_with(says), "{says_it}");
        v.abandon();
        v.finish_tick().unwrap();
    }
}
