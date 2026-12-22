use hidl_compiler::{
    Module, Profile,
    build::{OptionSpec, Recipe, Request, Settings, Target},
    packages::{Package, resolve_packages},
    stage::{Budget, Cache, Context, Data},
};
use hidl_runtime::{Value, Vm};
use std::collections::BTreeSet;

const PROJECT: &str = include_str!("../../../../docs/spec/v1/examples/project.hor");
const STAGED: &str = include_str!("../../../../docs/spec/v1/examples/staged.hor");
fn recipe(src: &str) -> Recipe {
    Recipe::read(Module {
        path: "project.hor",
        source: src,
    })
    .unwrap()
}
fn configure(r: &Recipe, args: &[&str], cache: &mut Cache) -> Result<Settings, String> {
    let names = BTreeSet::from([
        "Arena".into(),
        "Arena.DebugTools".into(),
        "Arena.Data".into(),
    ]);
    r.configure(
        cache,
        &mut hidl_std::evaluator(),
        Request {
            target: Target {
                os: "linux".into(),
                arch: "aarch64".into(),
                has_jit: true,
                profile: Profile::Debug,
            },
            overrides: &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            namespaces: &names,
            inputs: Context::default(),
            budget: Budget::default(),
        },
    )
}
#[test]
fn original_project() {
    let mut r = recipe(PROJECT);
    assert_eq!(r.options["trace"].doc, "Report each transition.");
    assert_eq!(r.options["trace"].default, Data::Bool(false));
    r.options.insert(
        "trace_level".into(),
        OptionSpec {
            default: Data::Int(0),
            doc: String::new(),
        },
    );
    let mut cache = Cache::default();
    let mut eval = hidl_std::evaluator();
    for (os, trace, level) in [("ios", false, 0), ("linux", true, 2)] {
        let settings = configure(
            &r,
            &[&format!("platform={os}"), &format!("trace={trace}")],
            &mut cache,
        )
        .unwrap();
        assert_eq!(settings.excludes("Arena.DebugTools"), os == "ios");
        let Data::Object(config) = &settings.context.values["config"] else {
            panic!()
        };
        assert!(config.contains(&("trace_level".into(), Data::Int(level))));
        let out = settings
            .expand(
                &mut cache,
                &mut eval,
                Module {
                    path: "main.hor",
                    source: STAGED,
                },
                Budget::default(),
            )
            .unwrap();
        assert_eq!(out.constants["native"], Data::Bool(os == "linux"));
        let res = resolve_packages(&[
            Package {
                manifest: Module {
                    path: "project.hor",
                    source: PROJECT,
                },
                modules: &[Module {
                    path: "main.hor",
                    source: &out.source,
                }],
            },
            Package {
                manifest: Module {
                    path: "lib/project.hor",
                    source: r#"project {name:"hidl_std",namespace:Std,version:1.0.0}"#,
                },
                modules: &[],
            },
        ])
        .unwrap();
        let program = hidl_compiler::compile_resolved(&res, Profile::Debug).unwrap();
        assert_eq!(program.lookup("arena/main.hor", "trace").is_some(), trace);
        let main = program.lookup("arena/main.hor", "main").unwrap();
        let mut vm = Vm::load(program).unwrap();
        let args = vm.heap_mut().list_from(vec![]).unwrap();
        assert_eq!(vm.call(main, &[Value::List(args)]), Ok(Value::Int(6)));
    }
}
#[test]
fn options_discovery_and_cache() {
    let src = r#"project {name:"arena", namespace:Arena, version:1.0.0}
func build(b:Build){
    /// Select a level
    b.option("level", int, default: 0);
    if (config.has("level") && config.level > 2) b.exclude(Arena.Data);
}"#;
    let r = recipe(src);
    assert_eq!(r.options["level"].doc, "Select a level");
    let mut cache = Cache::default();
    for _ in 0..2 {
        let s = configure(&r, &["level=4"], &mut cache).unwrap();
        assert!(s.excludes("Arena.Data.Part"));
    }
    assert_eq!((cache.evaluations, cache.hits), (1, 1));
    for args in [
        vec!["level=false"],
        vec!["level=2", "level=4"],
        vec!["wat=true"],
    ] {
        assert!(
            configure(&r, &args, &mut cache)
                .unwrap_err()
                .contains("C005")
        );
    }
    assert_eq!(cache.evaluations, 1);
}
#[test]
fn guarded_expressions() {
    let r =
        recipe(r#"project {name:"arena", namespace:Arena, version:1.0.0,options:{trace:false}}"#);
    let mut cache = Cache::default();
    let s = configure(&r, &[], &mut cache).unwrap();
    let mut expand = |source: &str| {
        s.expand(
            &mut cache,
            &mut hidl_std::evaluator(),
            Module {
                path: "main.hor",
                source,
            },
            Budget::default(),
        )
    };
    let out=expand(r#"comptime func active(x:int):bool => x>2;
        @if(debug && active(3) && profile.name=="Debug" && target.arch==aarch64 && !config.trace) func kept():int=>1;
        @if(config.has("missing")) func omitted():int=>4;
        func main():bool=>config.trace;"#).unwrap();
    assert!(!out.source.contains("omitted"));
    assert!(out.source.contains("kept"));
    assert!(!out.source.contains("config.trace"));
    assert!(expand("@if(false) func bad():int=>true;").is_err());
}

#[test]
fn hook_is_pure_and_metadata_is_static() {
    for (body, why) in [
        ("config.trace=true;", "immutable"),
        ("b.exclude(Arena.Missing);", "unknown namespace"),
        ("b.define(nameof(missing),1);", "unknown option"),
        ("clock();", "C001"),
        ("compile_error(\"stop build\");", "stop build"),
    ] {
        let src = format!(
            "project {{name:\"arena\", namespace:Arena,version:1.0.0,options:{{trace:false}}}} func build(b:Build){{{body}}}"
        );
        let r = recipe(&src);
        let mut cache = Cache::default();
        let err = configure(&r, &[], &mut cache).unwrap_err();
        assert!(err.contains(why), "{err}");
    }
    for body in [
        "b.option(\"trace\",bool,default:false);",
        "if (debug) b.option(\"other\",bool,default:false);",
        "b.option(\"other\",int,default:false);",
    ] {
        let src = format!(
            "project {{name:\"arena\", namespace:Arena,version:1.0.0,options:{{trace:false}}}} func build(b:Build){{{body}}}"
        );
        let e = Recipe::read(Module {
            path: "project.hor",
            source: &src,
        })
        .unwrap_err();
        assert!(e.contains("C005"), "{e}");
    }
}
