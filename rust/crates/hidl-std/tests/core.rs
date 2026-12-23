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
            ("root", V::F64(f64::from_bits(0x3ff6a09e667f3bcd))),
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
                    error: Error::Data(_),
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
        v.heap_mut().set_field(h, "sin", V::Null),
        Err(Trap::ReadOnlyRecord)
    );
    v.heap_mut().set_gc_interval(std::num::NonZeroU64::MIN);
    v.finish_tick().unwrap();
    assert_eq!(call(&mut v, "run", &[]), Ok(V::Object(h)));
}
#[test]
fn explicit_installation_contract() {
    let src = "func run()=>core.math.sin(1.0);";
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
    assert!(v.bindings.lookup("core.math.sin").is_none());
    assert_eq!(call(&mut v, "run", &[]), Err(Trap::Fault));
}
#[test]
fn range_arity_and_type_failures() {
    for expr in [
        "core.math.sin(true)",
        "core.math.sin()",
        "core.text.slice(\"a\",0,2)",
        "core.format.render(\"{}\",[])",
        "core.text.split(\"bad\",\"\")",
        "core.math.pow(2.0,1)",
        "core.json.stringify(core.math.sqrt(-1.0))",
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
