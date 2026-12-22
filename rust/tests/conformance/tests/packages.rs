use hidl_compiler::{
    Module, Profile, compile_resolved, mir,
    packages::{Package, resolve_packages},
};
use hidl_runtime::{Value, Vm};

#[test]
fn package_entry_calls_imports_after_dependency_initialization() {
    let library = Package {
        manifest: Module {
            path: "lib/project.hor",
            source: r#"project { name: "lib", namespace: Core, version: 1.0.0 }"#,
        },
        modules: &[Module {
            path: "lib.hor",
            source: "namespace Core.Math; let value: int = 21; func twice(x: int): int => x * 2;",
        }],
    };
    let game = Package {
        manifest: Module {
            path: "app/project.hor",
            source: r#"project { name: "app", namespace: App, version: 1.0.0, dependencies: { lib: 1.0.0 } }"#,
        },
        modules: &[Module {
            path: "main.hor",
            source: "using Core.Math.{twice}; let answer = twice(Core.Math.value); func main(): int => answer;",
        }],
    };
    let res = resolve_packages(&[game, library]).unwrap();
    assert_eq!(res.errors, []);
    let module = mir::lower(&res).unwrap();
    assert_eq!(mir::parse(&mir::print(&module).unwrap()).unwrap(), module);
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let program = compile_resolved(&res, profile).unwrap();
        let id = program.lookup("app/main.hor", "main").unwrap();
        let mut vm = Vm::load(program).unwrap();
        vm.initialize().unwrap();
        assert!(matches!(vm.call(id, &[]).unwrap(), Value::Int(42)));
    }
}
