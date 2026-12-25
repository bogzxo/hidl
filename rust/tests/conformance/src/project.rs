use super::*;
use hidl_compiler::{
    build::{Data, Recipe, Target, choose},
    packages::{Package, Purpose, resolve_packages},
};

/// `options.x` is an option as project.hor has it. `web.main([])` is what the project gives there.
pub fn check(c: &Case<'_>, inputs: &Inputs, plans: &mut Vec<vm::Plan>) {
    let manifest = Module {
        path: "project.hor",
        source: &inputs["project.hor"],
    };
    let recipe = Recipe::read(manifest).unwrap();
    for (name, wanted) in &c.facts {
        if let Some(option) = name.strip_prefix("options.") {
            let Data::Bool(value) = recipe.options[option].default else {
                panic!("{name}")
            };
            assert_eq!(*wanted, format!("bool:{value}"));
            continue;
        }
        let (os, call) = name.split_once('.').unwrap();
        let target = Target {
            os: os.into(),
            ..Target::default()
        };
        let target = recipe.target(Purpose::Run, &[], target).unwrap();
        let source = choose(c.source, &target).unwrap().unwrap();
        assert_eq!(source.len(), c.source.len());
        let modules = [
            Module {
                path: "chosen.hor",
                source: &source,
            },
            Module {
                path: "data.hor",
                source: "namespace Arena.Data; let count=1;",
            },
        ];
        let library = Package {
            manifest: Module {
                path: "std/project.hor",
                source: r#"project {name:"hidl_std",namespace:Std,version:1.0.0}"#,
            },
            modules: &[],
        };
        let project = Package {
            manifest,
            modules: &modules,
        };
        let res = resolve_packages(&[project, library]).unwrap();
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        let file = res.files.iter().position(|f| f.path == "arena/chosen.hor");
        let module = mir::lower(&res).unwrap();
        mir::verify(&module).unwrap();
        assert_eq!(mir::parse(&mir::print(&module).unwrap()).unwrap(), module);
        assert!(!module.functions.values().any(|f| f.name == "trace"));
        let runtime = Case {
            facts: vec![(call, wanted)],
            ..*c
        };
        plans.push(vm::plan(&runtime, module, &res, file.unwrap()));
    }
}
