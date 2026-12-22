//! Regression tests for C7:
//! - Horizon 2D game manifests (`project.hor` with spaces in display name,
//!   `entry_scene`, `tick_rate`, `workers`, `layers`, `tags`, `actions`) parse cleanly.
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
    tick_rate: 60,
    workers: 4,
    layers: [floor, walls, actors, projectiles, triggers],
    tags: [player, enemy, pickup, door, chest, torch],
    actions: [move_x, move_y, attack, dash, interact],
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
