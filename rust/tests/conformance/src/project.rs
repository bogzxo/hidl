use super::*;
use hidl_compiler::{
    build::{OptionSpec, Recipe, Request, Target},
    packages::{Package, resolve_packages},
    stage::{Budget, Cache, Context, Data},
};

pub fn check(
    c: &Case<'_>,
    inputs: &Inputs,
    plans: &mut Vec<vm::Plan>,
) -> (&'static str, Option<String>) {
    let manifest = Module {
        path: "project.hor",
        source: &inputs["examples/project.hor"],
    };
    let mut cache = Cache::default();
    let mut r = Recipe::read(manifest).unwrap();
    assert_eq!(r.options["trace"].default, Data::Bool(false));
    // The draft fixture environment declares an additional integer option.
    r.options.insert(
        "trace_level".into(),
        OptionSpec {
            default: Data::Int(0),
            doc: String::new(),
        },
    );
    let support = [
        Module {
            path: "debug.hor",
            source: "namespace Arena.DebugTools; func inspect():int=>1;",
        },
        Module {
            path: "data.hor",
            source: "namespace Arena.Data; let count=1;",
        },
    ];
    let lib = Package {
        manifest: Module {
            path: "std/project.hor",
            source: r#"project {name:"hidl_std",namespace:Std,version:1.0.0}"#,
        },
        modules: &[],
    };
    let original = Module {
        path: "staged.hor",
        source: &inputs["examples/staged.hor"],
    };
    let index = resolve_packages(&[
        Package {
            manifest,
            modules: &[original, support[0], support[1]],
        },
        lib,
    ])
    .unwrap();
    let names = index.project.unwrap().namespaces.into_iter().collect();
    if c.id == "project" {
        assert_eq!(c.fact("options.trace"), Some("bool:false"));
        assert_eq!(c.fact("static.effects"), Some("int:0"));
        assert_eq!(cache.evaluations, 0);
    }
    let mut eval = hidl_std::evaluator();
    for (os, has_jit) in [("ios", false), ("linux", true)] {
        let settings = r
            .configure(
                &mut cache,
                &mut eval,
                Request {
                    target: Target {
                        os: os.into(),
                        arch: "aarch64".into(),
                        has_jit,
                        profile: hidl_compiler::Profile::Debug,
                    },
                    overrides: &[],
                    namespaces: &names,
                    inputs: Context::default(),
                    budget: Budget::default(),
                },
            )
            .unwrap();
        if c.id == "project" {
            let actual = if settings.excluded.is_empty() {
                "sequence:".to_string()
            } else {
                assert_eq!(settings.excluded.len(), 1);
                format!("ref:{}", settings.excluded.first().unwrap())
            };
            assert_eq!(c.fact(&format!("{os}.excludes")), Some(actual.as_str()));
            continue;
        }
        let out = settings
            .expand(&mut cache, &mut eval, original, Budget::default())
            .unwrap();
        let Data::Bool(native) = out.constants["native"] else {
            panic!()
        };
        assert_eq!(
            c.fact(if has_jit { "jit.native" } else { "aot.native" }),
            Some(format!("bool:{native}").as_str())
        );
        let mut modules = vec![
            Module {
                path: original.path,
                source: &out.source,
            },
            support[1],
        ];
        if !settings.excludes("Arena.DebugTools") {
            modules.push(support[0]);
        }
        let res = resolve_packages(&[
            Package {
                manifest,
                modules: &modules,
            },
            lib,
        ])
        .unwrap();
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        let file = res
            .files
            .iter()
            .position(|f| f.path == "arena/staged.hor")
            .unwrap();
        let module = mir::lower(&res).unwrap();
        mir::verify(&module).unwrap();
        assert_eq!(mir::parse(&mir::print(&module).unwrap()).unwrap(), module);
        let trace = module.functions.values().any(|f| f.name == "trace");
        assert_eq!(
            c.fact("trace.present"),
            Some(format!("bool:{trace}").as_str())
        );
        assert_eq!(
            module.functions.values().any(|f| f.name == "inspect"),
            has_jit
        );
        let runtime = Case {
            facts: vec![("main([])", c.fact("main([])").unwrap().into())],
            ..*c
        };
        let plan = vm::plan(&runtime, module, &res, file);
        if has_jit {
            plans.push(plan)
        } else {
            plan.execute(vm::Profile::Debug);
        }
    }
    (if c.id == "project" { "build" } else { "vm" }, None)
}
