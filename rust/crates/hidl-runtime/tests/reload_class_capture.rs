//! Regression tests for C7:
//! - Horizon 2D game manifests (`project.hor` with spaces in display name,
//!   `entry_scene`, `layers`, `tags`, `actions`) parse cleanly.
//! - Live hot-reload (`Program::replacement` / `Vm::prepare_reload`) on a `behaviour` /
//!   class with methods and synthesized receiver capture cells never panics.

use hidl_compiler::{
    Module, Profile, compile_resolved, packages::parse_manifest, resolve,
};
use hidl_runtime::Vm;

#[test]
fn parses_horizon_2d_game_manifest() {
    let manifest = r#"
project {
    name: "Solstice Dungeon",
    namespace: SolsticeDungeon,
    version: 0.1.0,
    entry: SolsticeDungeon.Game.main,
    typing: checked,
    entry_scene: "scenes/Dungeon1.scene.hor",
    layers: [floor, walls, actors, projectiles, triggers],
    tags: [player, enemy, pickup, door, chest, torch],
    actions: { open_map: [M, Pad.Y] },
}
"#;
    let parsed = parse_manifest(Module {
        path: "project.hor",
        source: manifest,
    })
    .expect("manifest should parse cleanly");
    assert_eq!(parsed.name, "Solstice Dungeon");
    assert_eq!(parsed.namespace, "SolsticeDungeon");
    assert_eq!(parsed.version, [0, 1, 0]);
}

#[cfg(feature = "debugger")]
#[test]
fn prepare_reload_on_class_with_methods_does_not_panic() {
    let v1 = r#"
class Hero {
    var hp: int = 100;
    func heal(amount: int): int {
        this.hp = this.hp + amount;
        return this.hp;
    }
    func damage(amount: int): int {
        this.hp = this.hp - amount;
        return this.hp;
    }
}
func main(): int {
    let h = Hero();
    return h.heal(10);
}
"#;
    let v2 = r#"
class Hero {
    var hp: int = 100;
    func heal(amount: int): int {
        this.hp = this.hp + amount + 5;
        return this.hp;
    }
    func damage(amount: int): int {
        this.hp = this.hp - amount;
        return this.hp;
    }
}
func main(): int {
    let h = Hero();
    return h.heal(10);
}
"#;
    let res1 = resolve(&[Module {
        path: "hero.hor",
        source: v1,
    }]);
    assert!(res1.errors.is_empty(), "{:?}", res1.errors);
    let prog1 = compile_resolved(&res1, Profile::Dev).expect("compile v1");
    let mut vm = Vm::load(prog1).expect("load v1");
    let _ = vm.initialize();
    let _ = vm.finish_tick();

    let res2 = resolve(&[Module {
        path: "hero.hor",
        source: v2,
    }]);
    assert!(res2.errors.is_empty(), "{:?}", res2.errors);
    let prepared = vm
        .prepare_reload("hero.hor", &res2)
        .expect("prepare_reload on class with methods must not panic");
    let _ = vm.apply_reload(prepared).expect("apply_reload");
}

#[cfg(feature = "debugger")]
#[test]
fn the_functions_of_structs_are_replaced() {
    let source = |more: &str| {
        format!(
            "struct Near {{ x: int, func far(): int => x + {more}; }}
            struct Wide {{ x: int, func far(): int => x * 2; }}
            func far(): int => 5;
            let near = Near {{ x: 1 }};
            func main(): int => near.far() * 100 + Wide {{ x: 3 }}.far() * 10 + far();"
        )
    };
    let (before, after) = (source("1"), source("7"));
    let of = |source| {
        resolve(&[Module {
            path: "far.hor",
            source,
        }])
    };
    let program = compile_resolved(&of(&before), Profile::Dev).expect("a program");
    let mut vm = Vm::load(program).expect("a machine");
    vm.initialize().unwrap();
    let main = |vm: &mut Vm| {
        let id = vm.program().lookup("far.hor", "main").unwrap();
        vm.call(id, &[])
    };
    assert_eq!(main(&mut vm), Ok(hidl_runtime::Value::Int(265)));
    vm.finish_tick().unwrap();
    let prepared = vm.prepare_reload("far.hor", &of(&after)).unwrap();
    vm.apply_reload(prepared).unwrap();
    assert_eq!(main(&mut vm), Ok(hidl_runtime::Value::Int(865)));
}

/// The game goes on while a script that was saved is compiled. A program that came in between makes that worthless.
#[cfg(feature = "debugger")]
#[test]
fn the_next_program_is_made_on_another_thread() {
    use hidl_runtime::vm::reload::{Error, Replacing};
    let source = |step: &str| format!("var n = 0; func main(): int {{ n += {step}; return n; }}");
    let (one, ten, hundred) = (source("1"), source("10"), source("100"));
    fn module(source: &str) -> Module<'_> {
        Module { path: "count.hor", source }
    }
    let first = compile_resolved(&resolve(&[module(&one)]), Profile::Dev).unwrap();
    let mut vm = Vm::load(first).unwrap();
    let count = |vm: &mut Vm| {
        let main = vm.program().lookup("count.hor", "main").unwrap();
        let told = vm.call(main, &[]).unwrap();
        vm.finish_tick().unwrap();
        told
    };
    let elsewhere = |replacing: Replacing, source: &str| {
        let compile = || replacing.changes(&resolve(&[module(source)])).unwrap();
        std::thread::scope(|scope| scope.spawn(compile).join().unwrap())
    };
    assert_eq!(count(&mut vm), hidl_runtime::Value::Int(1));
    let (tens, hundreds) = (elsewhere(vm.replacing(), &ten), elsewhere(vm.replacing(), &hundred));
    assert_eq!(count(&mut vm), hidl_runtime::Value::Int(2));
    vm.apply_reload(tens).unwrap();
    assert_eq!(count(&mut vm), hidl_runtime::Value::Int(12));
    assert!(matches!(vm.apply_reload(hundreds), Err(Error::Stale)));
    assert_eq!(count(&mut vm), hidl_runtime::Value::Int(22));
}
