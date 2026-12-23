# Horizon games and scenes

Verified with `horizon-player.exe` on 2026-12-22. The engine source is `D:\Dev\rust\horizon\rust\src\gameplay`. Working samples are in `D:\Dev\rust\hex\samples`: `super_solstice` (platformer), `solstice_dungeon` (top-down) and `rad_horizon_racer` (pseudo-3D racer). Read them for structure, but see [Known gaps in the samples](#known-gaps-in-the-samples).

## Engine limits

These differ from command-line HIDL, and `hidl check` does not report them.

1. **No standard library.** `println`, `math.*`, `json`, `random`, `fs` and the rest fault with `V002`.
2. **Math is bare engine functions:** `sin cos tan atan2 sqrt abs floor ceil round min max clamp move_toward vec2 vec3 ivec2`.
3. **Delay only with `await wait(...)` or `await next_tick`.** `await 30fr` and `await 500ms` do not wait at all.
4. **Never `await` a `thread func` in a game.** The host resumes only timer waits. That invocation of the hook stays suspended (later ticks still start new ones), `within` never times out, and `else` never runs. Use `par map`, which completes immediately, or spread work over ticks.
5. **`spawn` returns `null`.** Configure the spawned entity through its prefab, or from its own `on ready`.
6. **A script fault stops the headless run but the exit code is `0`.** Search the output for `script fault`.

## Files

```text
game/
  project.hor
  scripts/*.hor            code modules
  scenes/*.scene.hor       entity placement
  prefabs/*.prefab.hor     reusable entities
  layouts/*.layout.hor     HUD
  assets/                  images and sounds
```

## A complete small game

`project.hor`:

```hor
project {
    name: "Dot Chase",
    namespace: DotChase,
    version: 0.1.0,
    entry: DotChase.Game.main,
    typing: checked,
    entry_scene: "scenes/Main.scene.hor",
    tick_rate: 60,
    workers: 2,
    layers: [floor, actors],
    tags: [player, coin],
    actions: [move_x, move_y, render_toggle],
}
```

`scripts/Game.hor`:

```hor
namespace DotChase.Game;

func main(): int => 0
```

`scripts/Player.hor`:

```hor
namespace DotChase;

component Wallet {
    @range(0, 999) coins: int = 0,
}

// Pure arithmetic on typed values: this is what can compile to native code.
func clamp_f32(x: f32, lo: f32, hi: f32): f32 {
    if (x < lo) return lo;
    if (x > hi) return hi;
    x
}

func within(ax: f32, ay: f32, bx: f32, by: f32, reach: f32): bool {
    let dx = ax - bx;
    let dy = ay - by;
    dx * dx + dy * dy < reach * reach
}

behaviour PlayerControl(
    @range(20, 400) speed: f32 = 140,
) for prefabs.player {
    expects {
        wallet: Wallet,
    }

    var ready_to_log: bool = false;

    on ready {
        await wait(30fr);
        this.ready_to_log = true;
    }

    on fixed_tick(dt: f32) {
        let x = me.pose.at.x + input.axis(move_x) * this.speed * dt;
        let y = me.pose.at.y + input.axis(move_y) * this.speed * dt;
        me.pose.at = (clamp_f32(x, -150.0, 150.0), clamp_f32(y, -80.0, 80.0));

        let coins = world.query(coin);
        for coin in coins {
            if (!coin.enabled) continue;
            if (within(me.pose.at.x, me.pose.at.y, coin.pose.at.x, coin.pose.at.y, 14.0)) {
                coin.enabled = false;
                me.wallet.coins += 1;
            }
        }
    }
}
```

`prefabs/player.prefab.hor`:

```hor
prefab 2d
entity Player {
    at: (0, 0),
    size: (16, 16),
    tag: player,
    layer: actors,
    Wallet wallet {
        coins: 0,
    },
    PlayerControl control {
        speed: 140,
    },
}
```

`scenes/Main.scene.hor`:

```hor
scene 2d
settings {
    gravity: (0, 0),
    clear: 0x101018,
    tick_rate: 60,
}

entity Camera {
    at: (0, 0),
    Camera2D view {
        viewport: (320, 180),
        zoom: 1,
        active: true,
    },
}

entity Hero : prefabs.player {
    at: (0, 0),
    control.speed: 160,
}

entity CoinA {
    at: (0, 0),
    size: (8, 8),
    tag: coin,
}

entity Hud {
    at: (0, 0),
    CanvasLayer layer {
        layout: "layouts/hud.layout.hor",
        order: 10,
    },
}
```

`layouts/hud.layout.hor`:

```hor
layout
@preview { scene.Hero.wallet.coins: 3 }
stack hud {
    anchor: top_left,
    fill: horizontal,
    direction: horizontal,
    padding: 10,
    spacing: 22,
    color: 0x0f1729b8,
    label title { text: "DOT CHASE", bold, color: 0xffeb9e },
    label coins { text: $"COINS {scene.Hero.wallet.coins}" },
}
```

Run it:

```text
hidl check game
horizon-player --project game --headless-ticks 300
horizon-player --project game
```

## Behaviours and components

- `component Name { field: type = default, }` declares data. `@range(lo, hi)` bounds it.
- `behaviour Name(param: type = default) for prefabs.x { ... }` declares logic.
- `expects { instance: Type }` names sibling components, then reached as `me.instance`.
- `var` members are per-instance state, read as `this.name`.
- Hooks: `on ready`, `on tick(dt)`, `on fixed_tick(dt)`, `on enable`, `on disable`, `on destroy`, `on reload`. Put simulation in `fixed_tick`.
- A method named `on_hit` receives hits from `Hitbox2D` and `Hurtbox2D`. The event has `damage`, `knockback` and, when known, `source`.

```hor
behaviour Target() {
    var hp: int = 3;

    func on_hit(event: dynamic) {
        this.hp -= event.damage;
        if (this.hp <= 0) destroy(me);
    }
}
```

## The world from a script

| Name | Use |
|---|---|
| `me.pose.at`, `me.pose.scale`, `me.pose.rotation` | Position, as `(x, y)`. Y points up |
| `me.enabled`, `me.name` | Switch off, identify |
| `me.<instance>` | A sibling component |
| `me.body.velocity`, `me.body.on_floor()`, `me.body.on_wall()` | With a `CharacterBody2D` named `body`. `velocity` is in units per second. The scene's `gravity`, times the body's `gravity_scale`, adds to it every tick, so a script sets a jump speed once and leaves `velocity.y` alone after that |
| `me.sprite.asset`, `flip_x`, `tint`, `order`, `cast_shadows` | With a `Sprite2D` named `sprite` |
| `nodes.Muzzle.world_position` | A child entity |
| `scene.Hero` | An entity by name, or `null` |
| `world.query(tag)` | Entities with a tag |
| `spawn(prefabs.coin, at: (x, y))` | Instantiate `prefabs/coin.prefab.hor` |
| `destroy(me)` | Remove an entity |
| `input.axis(a)`, `input.held(a)`, `input.pressed(a)` | Actions |

Component methods are reachable through the instance: `scene.Hero.controller.apply_damage(1)`.

Cross-module values from `me`, `scene` and `world` are dynamic. Convert them to typed locals, pass those to typed helpers, then assign the results back.

## Input actions

The engine binds keys by **action name**. A name it does not know is never pressed.

| Action | Keys |
|---|---|
| `move_x`, `steer` | A/D, Left/Right |
| `move_y` | W/S, Up/Down |
| `jump` | Space, W, Up, Z, K |
| `run` | Shift, X, J |
| `fire`, `shoot` | J, Z, left Ctrl, left mouse |
| `attack` | J, Z, K, X, left mouse |
| `dash` | Space, Shift |
| `interact` | E, Enter, F, right mouse |
| `throttle`, `accelerate` | W, Up |
| `brake` | S, Down |
| `turbo` | Space, Shift, Z, X |
| `sunset_toggle` | Tab, T |
| `render_toggle`, `pipeline_toggle` | P |

## Prefabs and scenes

Every entry in the brackets of an entity or a component has a comma after it, the `}` of a child included. Entities beside each other have none. `hidl fmt` puts in what is missing.

A prefab file is `prefab 2d` or `prefab 3d` followed by one `entity`. A scene instance inherits it and overrides properties with `instance.property`:

```hor
scene 2d
entity EliteStalker : prefabs.stalker {
    at: (0, 64),
    sprite.tint: 0xff6b8b,
    health.max: 6,
    ai.speed: 108,
}
```

Component types include `Sprite2D`, `Animator2D`, `Text2D`, `Camera2D`, `Tilemap2D`, `Collider2D`, `CharacterBody2D`, `RigidBody2D`, `Light2D`, `ParticleEmitter2D`, `AudioSource2D`, `Hitbox2D`, `Hurtbox2D`, `CanvasLayer` and `RenderPipeline2D`.

## Lighting and materials

Name the material maps explicitly. They are not found by file name when a scene loads:

```hor
scene 2d
entity QuestionBlock {
    at: (64, -20),
    size: (16, 16),
    Sprite2D sprite {
        asset: "assets/sprites/question_block.png",
        normal_map: "assets/sprites/question_block_n.png",
        orm_map: "assets/sprites/question_block_orm.png",
        emissive_map: "assets/sprites/question_block_e.png",
        cast_shadows: true,
        shadow_footprint: 0.25,
    },
}
```

When a script later changes `asset`, maps named after the old picture follow to the matching names of the new one. `shadow_footprint` is how much of the sprite blocks light, from the bottom up (1 is all).

`emissive` is the colour a sprite glows in and `emissive_strength` how much of it, from 0 for not at all to 1. Everything that is an angle is in degrees, `rotation` as well as `direction`, `aperture` and `spread`.

Names that are known have no quotes: tags and layers of `project.hor`, input actions, and the values a field can have, such as `type: spot`. Text, such as a path or a name on the screen, has them.

Choose the technique with one `RenderPipeline2D` entity. Presets: `unlit`, `direct`, `pbr`, `pathtraced`, `cinematic`.

```hor
scene 2d
entity RenderPipeline {
    RenderPipeline2D pipeline {
        preset: pathtraced,
        ambient: 0xbfd4ff,
        ambient_intensity: 0.75,
        bloom: true,
        bloom_intensity: 0.3,
        bloom_threshold: 0.9,
    },
}
```

From a script:

```hor
behaviour RenderSwitch() {
    on fixed_tick(dt: f32) {
        if (!input.pressed(render_toggle)) return;
        if (pipeline.is_preset(pathtraced)) {
            pipeline.set_preset(unlit);
        } else {
            pipeline.set_preset(pathtraced);
            pipeline.set_bloom(true, 0.3, 0.9);
        }
    }
}
```

Other calls: `set_lighting_mode`, `set_pathtracing(on, rays, bounces)`, `set_shadows(on, softness)`, `set_ambient(color, intensity)`, `set_tonemap`, `set_exposure`.

## HUD

A `.layout.hor` file is shown by a `CanvasLayer`, over a 2D and over a 3D scene. It starts with `layout`, then come styles, `@preview` and one part with the others in it: `stack`, `label`, `progress_bar`, `image`, `grid`, `group` and so on.

- It reads the game and is worked out again after every tick: `scene.Hero.stats.coins`, `scene.Hero.controller.keys`, `world.query(enemy).length`. It can't write, call your functions or answer to a click.
- Choices are plain names, colours are `0xRRGGBB` or `0xRRGGBBAA`, texts with values are `$"HP {scene.Hero.health.current}"`.
- `when scene.Hero.health.current <= 2 { color: 0xff6b5e }` sets properties only then. `if condition { … } else { … }` and `for item in list { … }` make parts.
- `style warning { … }` holds shared properties, used as `label a: warning { … }` or `...warning`.
- `include hp { file: "hp.layout.hor" }` puts another layout there, by its path from this one.
- `@preview { scene.Hero.stats.coins: 7 }` gives Hex values while no game runs.
- `hidl check` finds parts, properties and names of the scene that aren't there.

## Speed in games

- Hooks, behaviour methods and anything calling an engine function run on the VM.
- Only helpers made of typed arithmetic, comparisons, loops, typed lists and buffers compile to native code.
- Compare squared distances instead of calling `sqrt`.
- Keep `world.query` and `spawn` out of per-element inner loops.
- The bundled samples compile 4 of 57, 4 of 49 and 8 of 61 functions natively. Expect native code to matter only for heavy typed helpers.

Build a native image and place it where the player looks:

```text
horizon-player --project game --emit-hni game/__hpak__/native/x86_64.hni
horizon-player --project game --headless-ticks 300
```

The second command prints `scripts: NativeAOT image, N of M functions native`, or why the image was declined. An image of older sources is declined. `hidl build --emit-hni` output is not usable by the player, which adds its own prelude. `--vm` forces the VM.

## Testing and debugging

- `horizon-player --project game --headless-ticks 600` runs the simulation without a window.
- Add `--verify-replay 60` to check that replaying gives identical state.
- `--verify-replay` also compares VM line counters. A small script that calls `input.axis` can report a mismatch whose two lines differ only in `line horizon.hor:N x... steps...`. That is a counter difference, not game state.
- There is no printing. To probe a value, fault on purpose, for example `if (x > 100.0) { let stop = 1 / 0; }`, and read the reported line.
- In the Hex IDE, the HIDL debugger offers **Step Back** (time travel) and **Fix and Resume**, which swaps in edited code and runs the tick again. Both use the VM.

## Publishing

Use **Publish Game** in the Hex IDE. It runs a strict check, cooks a `.hpak`, bundles `horizon-player`, and can include a native image for the current OS and CPU. A published pack runs with `horizon-player --pack game.hpak`, and `--emit-hni` also accepts `--pack`.

## Known gaps in the samples

Do not copy these.

- `await <thread func>` in `solstice_dungeon` (stalker pathfinding), `super_solstice` (bonus sky coins) and `rad_horizon_racer` (course generation) never resumes. The stalker falls back to direct chase only because each tick starts the hook again.
- `solstice_dungeon/scripts/Pathfinding.hor` calls `open.remove(best_i)`, which lists do not have.
- `rad_horizon_racer` declares `project_road_bands` with `par for` over outer variables, so it would run sequentially.
