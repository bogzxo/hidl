use hidl_compiler::{
    Module, Profile,
    stage::{Budget, Cache, Context, Data, Error, Output},
    try_compile,
};
use hidl_runtime::{Value, Vm};
fn build(cache: &mut Cache, src: &str, c: &Context, b: Budget) -> Result<Output, Error> {
    cache.expand(
        &mut hidl_std::evaluator(),
        Module {
            path: "test.hor",
            source: src,
        },
        c,
        b,
    )
}
fn expand(src: &str) -> Output {
    build(
        &mut Cache::default(),
        src,
        &Context::default(),
        Budget::default(),
    )
    .unwrap()
}
fn run(output: &Output) -> Value {
    let p = try_compile(
        &[Module {
            path: "test.hor",
            source: &output.source,
        }],
        Profile::Debug,
    )
    .unwrap();
    let id = p.lookup("test.hor", "main").unwrap();
    Vm::load(p).unwrap().call(id, &[]).unwrap()
}
#[test]
fn helpers_blocks_and_unselected_branch() {
    let src = r#"
        comptime func twice(x:int):int {x*2}
        func three():int=>3;
        const steps:int=comptime twice(three());
        comptime {
            const checked:int=steps;
            if (steps < 1) compile_error("empty");
        }
        comptime if (checked == 6) { const chosen = true; }
        else { const chosen = false; comptime {compile_error("wrong arm");} }
        func main():int => chosen ? checked : 0;
    "#;
    let output = expand(src);
    assert_eq!(run(&output), Value::Int(6));
    assert!(!output.source.contains("twice"));
    assert!(!output.source.contains("wrong arm"));
    assert_eq!(output.constants["chosen"], Data::Bool(true));
}
#[test]
fn block_locals_share_one_query() {
    let output =
        expand("comptime {var x=0; for(i in 0..4){x+=i;} const total=x;} func main():int=>total;");
    assert_eq!(run(&output), Value::Int(6));
    assert!(!output.source.contains("var x"));
}
#[test]
fn pure_core_tables_and_lookup() {
    let output = expand(
        "comptime func table():list<int>{ let xs:list<int>=[]; for(i in 0..3){xs.push(i*i);} xs } const squares:list<int>=comptime table(); const r:float=comptime core.math.sqrt(4.0); func main():int=>squares[2];",
    );
    assert_eq!(output.constants["r"], Data::F64(2f64.to_bits()));
    assert_eq!(run(&output), Value::Int(4));
}
#[test]
fn cache_reuses_unchanged_transitive_inputs() {
    let mut cache = Cache::default();
    let mut c = Context::default();
    let src = r#"comptime func get():text => read_input("a.txt"); const title=comptime get(); func main():text=>title;"#;
    c.resources.insert("a.txt".into(), b"one".to_vec());
    for _ in 0..2 {
        let out = build(&mut cache, src, &c, Budget::default()).unwrap();
        assert_eq!(run(&out), Value::Text("one".into()));
        assert_eq!(out.dependencies, ["a.txt"]);
    }
    assert_eq!((cache.evaluations, cache.hits), (1, 1));
    c.resources.insert("a.txt".into(), b"two".to_vec());
    let out = build(&mut cache, src, &c, Budget::default()).unwrap();
    assert_eq!(run(&out), Value::Text("two".into()));
    c.dependency_lock.push(1);
    build(&mut cache, src, &c, Budget::default()).unwrap();
    build(
        &mut cache,
        &src.replace("get():text", "get(): text"),
        &c,
        Budget::default(),
    )
    .unwrap();
    assert_eq!(cache.evaluations, 4);
}
#[test]
fn denied_call_and_generated_origin() {
    let src = include_str!("../../../../docs/spec/v1/examples/denied.hor");
    let mut cache = Cache::default();
    let err = build(&mut cache, src, &Context::default(), Budget::default()).unwrap_err();
    assert_eq!(err.code, "C001");
    assert_eq!(err.span.text(src), Some("clock()"));
    assert_eq!(cache.evaluations, 0);
    let src = "const n=comptime 3+9;func main():int=>n;";
    let output = expand(src);
    let start = output.source.find("12").unwrap();
    let span = output.original(hidl_syntax::Span {
        start,
        end: start + 2,
    });
    assert_eq!(span.text(src), Some("comptime 3+9"));
    let start = output.source.find("main").unwrap();
    assert_eq!(
        output
            .original(hidl_syntax::Span {
                start,
                end: start + 4
            })
            .text(src),
        Some("main")
    );
}
#[test]
fn spin_has_a_real_budget_and_source_trace() {
    let src = include_str!("../../../../docs/spec/v1/examples/budget.hor");
    let mut cache = Cache::default();
    for _ in 0..2 {
        let e = build(
            &mut cache,
            src,
            &Context::default(),
            Budget {
                steps: 1024,
                ..Budget::default()
            },
        )
        .unwrap_err();
        assert_eq!(e.code, "C002", "{e}");
        assert_eq!(e.steps, 1024);
        assert_eq!(e.span.text(src), Some("while"), "{e:?}");
        assert!(e.trace.iter().any(|n| n == "spin"));
    }
    assert_eq!(cache.evaluations, 2);
}
#[test]
fn deny_ambient_inputs_cycles_and_failed_expansions() {
    for (src, code) in [
        (r#"comptime { compile_error("explain"); }"#, "C004"),
        ("const x=comptime 1 / 0;", "C004"),
        ("const x=comptime now();", "C001"),
        ("const a=comptime b;const b=comptime a;", "C003"),
        (r#"const x=comptime read_input("../secret");"#, "C001"),
        (
            "comptime func helper():int=>clock.now();const x=comptime helper();",
            "C001",
        ),
        ("comptime if (false){const nope:int=true;}", "C003"),
        (
            "comptime func bad():dynamic=>()=>1;const x=comptime bad();",
            "C003",
        ),
    ] {
        let e = build(
            &mut Cache::default(),
            src,
            &Context::default(),
            Budget::default(),
        )
        .unwrap_err();
        assert_eq!(e.code, code, "{src}: {e:?}");
        if src.contains("explain") {
            assert_eq!(e.message, "explain");
            assert_eq!(e.span.text(src), Some("compile_error(\"explain\")"));
        }
    }
}
#[test]
fn memory_nodes_depth_and_transitive_budget() {
    let src = "comptime func grow():text{var x=\"ab\"; for(i in 0..20){x=x+x;} x}const t=comptime grow();";
    for b in [
        Budget {
            bytes: 65536,
            ..Budget::default()
        },
        Budget {
            nodes: 5,
            ..Budget::default()
        },
        Budget {
            depth: 1,
            ..Budget::default()
        },
    ] {
        let e = build(&mut Cache::default(), src, &Context::default(), b).unwrap_err();
        assert_eq!(e.code, "C002", "{e}");
    }
    let src = "const x=1; const y=2;";
    let e = build(
        &mut Cache::default(),
        src,
        &Context::default(),
        Budget {
            steps: 4,
            ..Budget::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.code, "C002");
}
