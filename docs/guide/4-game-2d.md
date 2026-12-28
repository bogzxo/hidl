# 4. 2D game

Build a complete 2D platformer incrementally: movement, pickups, hazards, spawners, HUD, play-mode tests, menus, multiple scenes, and saves. The project runs after each section.

Create a starter project via **New Project → 2D Game** (`CoinRun`) in Hex or `hidl new CoinRun --2d`, which supplies `assets/sprites/{player_idle,coin,tiles}.png`. Replace the generated files step by step below (or place those three PNGs into a fresh folder).

## Scene, prefab, and movement

A 2D game uses four file types:

| File | Role |
| --- | --- |
| `project.hor` | Project metadata, entry scene, layers, tags, and input actions |
| `scenes/*.scene.hor` | Scene settings and entity hierarchy |
| `prefabs/*.prefab.hor` | Reusable entity templates |
| `scripts/*.hor` | Components and behaviours |

```hor file=project.hor
project {
    name: "CoinRun",
    namespace: CoinRun,
    version: 0.1.0,
    typing: checked,
    entry_scene: "scenes/Main.scene.hor",
    layers: [ground, actors, pickups],
    tags: [player, pickup, hazard],
}
```

`layers` control draw order and collision filtering. `tags` label entities for queries and checks (an entity can have multiple tags).

```hor file=scenes/Main.scene.hor
scene 2d
settings {
    gravity: (0, -900),
    clear: 0x14131b,
    tick_rate: 60,
}
entity Camera {
    position: (0, 0),
    Camera2D view {
        viewport: (640, 360),
    },
}
entity Ground {
    position: (0, -96),
    size: (640, 32),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tiled: true,
    },
    Collider2D body {
        size: (640, 32),
    },
}
entity Hero: prefabs.player {
    position: (-200, -40),
}
```

- `position` is the entity's center; `+Y` points up; 1 unit equals 1 sprite pixel.
- `Sprite2D sprite { ... }` attaches a `Sprite2D` component named `sprite` for script access (`me.sprite`).
- `Hero: prefabs.player` instantiates `prefabs/player.prefab.hor` and overrides fields inside `{ ... }`.

```hor file=prefabs/player.prefab.hor
prefab 2d
entity Player {
    position: (0, 0),
    size: (24, 32),
    tags: [player],
    layer: actors,
    Sprite2D sprite {
        asset: "assets/sprites/player_idle.png",
    },
    CharacterBody2D body {
        size: (18, 30),
    },
    PlayerController controller {},
}
```

`CharacterBody2D` resolves movement against colliders. Custom script components are declared with `behaviour`:

```hor file=scripts/PlayerController.hor
namespace CoinRun;

/// Walks with A and D or the arrows, and jumps with Space. Escape ends the game.
behaviour PlayerController(
    speed: f32 in 10 to 600 = 180,
    jump_speed: f32 in 10 to 900 = 420,
) for prefabs.player {
    expects { body: CharacterBody2D, sprite: Sprite2D }

    on fixed_tick(dt) {
        let walk = input.axis(move_x) * this.speed;
        let jumps = me.body.on_floor() && input.pressed(jump);
        me.body.velocity = vec2(walk, jumps ? this.jump_speed : me.body.velocity.y);
        if walk != 0 { me.sprite.flip_x = walk < 0; }
        if input.pressed(quit) { quit(); }
    }
}
```

- Behaviour parameters (`speed`, `jump_speed`) are overridable per instance (`controller.speed: 250`) and appear as sliders in Hex's Inspector when bounded with `in`.
- `in 10 to 600` rejects out-of-range values in scenes at check time and stops scripts on out-of-range writes in development/tests (use `if` for player input validation).
- `for prefabs.player` gives the checker the target prefab's components; `expects` requires sibling components on `me`.
- `on fixed_tick(dt)` runs at `tick_rate` (default 60 Hz) for deterministic movement and physics.
- `me` is the owning entity; `this` is the behaviour instance.
- `input.axis(move_x)` returns `-1` to `1`; `input.pressed(jump)` is `true` on the trigger tick only. Built-in actions are listed in [Actions](reference.md#actions); custom bindings are shown in [Custom input actions](#custom-input-actions).
- `quit()` exits the game.

Run with **F5** in Hex or `hidl run`. Edit `420` to `600` and save while running to hot-reload immediately; `hidl run` logs `Reloaded scripts/PlayerController.hor` (or keeps the previous script if compilation fails).

## Shared components and pickups

A `component` stores shared data on an entity without behaviour methods. `scene.Hero` accesses a top-level entity by name; `destroy(me)` removes an entity from the scene.

```hor file=prefabs/coin.prefab.hor
prefab 2d
entity Coin {
    position: (0, 0),
    size: (16, 16),
    tags: [pickup],
    layer: pickups,
    Sprite2D sprite {
        asset: "assets/sprites/coin.png",
    },
    Coin coin {},
}
```

```hor file=scripts/Coin.hor
namespace CoinRun;

/// What the hero has with him.
component Purse {
    coins: int = 0,
    lives: int = 3,
}

/// Turns around and waits for the hero.
behaviour Coin(reach: f32 = 22) for prefabs.coin {
    var time: f32 = 0;

    on fixed_tick(dt) {
        this.time += dt;
        me.scale = vec2(cos(this.time * 4), 1);
        if length(scene.Hero.world_position - me.world_position) < this.reach {
            scene.Hero.purse.coins += 1;
            destroy(me);
        }
    }
}
```

Add `Hurtbox2D` and `Purse` to the player prefab, and add a platform and coins to the scene:

```hor file=prefabs/player.prefab.hor
prefab 2d
entity Player {
    position: (0, 0),
    size: (24, 32),
    tags: [player],
    layer: actors,
    Sprite2D sprite {
        asset: "assets/sprites/player_idle.png",
    },
    CharacterBody2D body {
        size: (18, 30),
    },
    Hurtbox2D hurt {
        size: (16, 28),
    },
    Purse purse {},
    PlayerController controller {},
}
```

```hor file=scenes/Main.scene.hor
scene 2d
settings {
    gravity: (0, -900),
    clear: 0x14131b,
    tick_rate: 60,
}
entity Camera {
    position: (0, 0),
    Camera2D view {
        viewport: (640, 360),
    },
}
entity Ground {
    position: (0, -96),
    size: (640, 32),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tiled: true,
    },
    Collider2D body {
        size: (640, 32),
    },
}
entity Block {
    position: (-20, -48),
    size: (64, 32),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tiled: true,
    },
    Collider2D body {
        size: (64, 32),
    },
}
entity Hero: prefabs.player {
    position: (-200, -40),
}
entity CoinLow: prefabs.coin {
    position: (-120, -64),
}
entity CoinHigh: prefabs.coin {
    position: (-20, -8),
}
entity CoinFar: prefabs.coin {
    position: (140, -64),
}
```

## Hazards, state machines, and combat

When a `Hitbox2D` overlaps a `Hurtbox2D`, the engine invokes `func on_hit(hit)` on the hurt entity's behaviours.

```hor file=prefabs/slime.prefab.hor
prefab 2d
entity Slime {
    position: (0, 0),
    size: (24, 16),
    tags: [hazard],
    layer: actors,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tint: 0x66dd77,
    },
    Hitbox2D bite {
        size: (20, 12),
        damage: 1,
    },
    Slime mind {},
}
```

```hor file=scripts/Slime.hor
namespace CoinRun;

enum Mood { strolling, resting }

/// Goes to and fro between two places, and rests at each end.
behaviour Slime(
    way: f32 = 60,
    speed: f32 = 40,
) for prefabs.slime {
    var start: f32 = 0;
    var direction: f32 = 1;
    var mood: Mood = strolling;

    on ready { this.start = me.position.x; }

    on fixed_tick(dt) {
        match this.mood {
            strolling => { this.stroll(dt); },
            resting => {},
        }
    }

    func stroll(dt: f32) {
        me.position += vec2(this.direction * this.speed * dt, 0);
        if abs(me.position.x - this.start) > this.way { this.rest(); }
    }

    func rest() {
        this.mood = resting;
        this.direction = this.start > me.position.x ? 1 : -1;
        await 1s;
        this.mood = strolling;
    }
}
```

`on ready` runs once when the entity spawns. Model multi-state behaviours with an `enum` and `match`, and use `await` for non-blocking delays.

Update `PlayerController` to handle `on_hit` with temporary invulnerability:

```hor file=scripts/PlayerController.hor
namespace CoinRun;

/// Walks with A and D or the arrows, and jumps with Space. Escape ends the game.
behaviour PlayerController(
    speed: f32 in 10 to 600 = 180,
    jump_speed: f32 in 10 to 900 = 420,
) for prefabs.player {
    expects { body: CharacterBody2D, sprite: Sprite2D, purse: Purse }

    var start: vec2 = vec2(0, 0);
    var safe: bool = false;

    on ready { this.start = me.position; }

    on fixed_tick(dt) {
        let walk = input.axis(move_x) * this.speed;
        let jumps = me.body.on_floor() && input.pressed(jump);
        me.body.velocity = vec2(walk, jumps ? this.jump_speed : me.body.velocity.y);
        if walk != 0 { me.sprite.flip_x = walk < 0; }
        if input.pressed(quit) { quit(); }
    }

    func on_hit(hit) {
        if this.safe { return; }
        me.purse.lives -= hit.damage;
        if me.purse.lives <= 0 {
            me.purse.lives = 3;
            me.position = this.start;
        }
        this.blink();
    }

    /// Nothing can hurt the hero for a moment.
    func blink() {
        this.safe = true;
        for i in 0..6 {
            me.sprite.visible = i % 2 == 1;
            await 150ms;
        }
        this.safe = false;
    }
}
```

## Spawning and timers

`spawn(prefabs.name, at: pos, ...)` instantiates a prefab at run time. Named arguments after `at` initialize parameters of behaviours declared `for` that prefab and are checked at compile time.

```hor file=prefabs/rock.prefab.hor
prefab 2d
entity Rock {
    position: (0, 0),
    size: (14, 14),
    tags: [hazard],
    layer: actors,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tint: 0xff9966,
    },
    Hitbox2D edge {
        size: (12, 12),
        damage: 1,
    },
    Rock rock {},
}
```

```hor file=scripts/Rocks.hor
namespace CoinRun;

behaviour Rock(speed: f32 = 140) for prefabs.rock {
    on fixed_tick(dt) {
        me.position -= vec2(0, this.speed * dt);
        if me.position.y < -84 { destroy(me); }
    }
}

/// Lets a rock fall every now and then.
behaviour Sky(
    every: duration = 2s,
    width: f32 = 240,
) {
    on ready {
        while true {
            await this.every;
            let x = random.float(-this.width, this.width);
            spawn(prefabs.rock, at: vec2(x, 170), speed: random.float(110, 170) as f32);
        }
    }
}
```

- `while true` loops containing `await` yield cleanly on each iteration.
- `random.float` returns `float`; cast with `as f32` for `f32` fields.
- `random` seeds differently per launch, but replays deterministically when scrubbing back in Hex's timeline.

## Tweens, queries, and HUD

`world.query(tag)` returns all entities with that tag. `tween(field, to: target, time: duration, ease: ...)` interpolates a field over time and can be awaited.

```hor file=scripts/Gate.hor
namespace CoinRun;

/// Rises when no coin is left.
behaviour Gate(height: f32 = 96) {
    var won: bool = false;

    on ready {
        while world.query(pickup).length > 0 { await 10fr; }
        await tween(me.position, to: me.position + vec2(0, this.height), time: 1s, ease: out_quad);
        while scene.Hero.position.x < me.position.x { await 1fr; }
        this.won = true;
    }
}
```

A `.layout.hor` overlay renders read-only HUD bindings over the scene. `@preview` supplies sample values so Hex can render the layout without running the game.

```hor file=layouts/hud.layout.hor
layout
@preview {
    scene.Hero.purse.coins: 2,
    scene.Hero.purse.lives: 3,
    scene.Gate.gate.won: false,
}
stack hud {
    anchor: top_left,
    fill: horizontal,
    direction: horizontal,
    padding: 12,
    spacing: 24,
    label coins { text: $"COINS {scene.Hero.purse.coins}", color: 0xffd24a },
    label lives {
        text: $"LIVES {scene.Hero.purse.lives}",
        if scene.Hero.purse.lives == 1 { color: 0xff6b5e },
    },
    label news { text: scene.Gate.gate.won ? "YOU MADE IT!" : "", bold },
}
```

Attach `CanvasLayer`, `Sky`, `Gate`, and `Slime` to `scenes/Main.scene.hor`:

```hor file=scenes/Main.scene.hor
scene 2d
settings {
    gravity: (0, -900),
    clear: 0x14131b,
    tick_rate: 60,
}
entity Camera {
    position: (0, 0),
    Camera2D view {
        viewport: (640, 360),
    },
    CanvasLayer hud {
        layout: "layouts/hud.layout.hor",
    },
    Sky sky {},
}
entity Ground {
    position: (0, -96),
    size: (640, 32),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tiled: true,
    },
    Collider2D body {
        size: (640, 32),
    },
}
entity Block {
    position: (-20, -48),
    size: (64, 32),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tiled: true,
    },
    Collider2D body {
        size: (64, 32),
    },
}
entity Gate {
    position: (240, -16),
    size: (16, 128),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tint: 0x8899ff,
        tiled: true,
    },
    Collider2D body {
        size: (16, 128),
    },
    Gate gate {},
}
entity Hero: prefabs.player {
    position: (-200, -40),
}
entity CoinLow: prefabs.coin {
    position: (-120, -64),
}
entity CoinHigh: prefabs.coin {
    position: (-20, -8),
}
entity CoinFar: prefabs.coin {
    position: (140, -64),
}
entity Slime: prefabs.slime {
    position: (90, -72),
    mind.speed: 50,
}
```

## A test that plays

`@scene(scenes.Name)` runs a headless play-mode test inside a scene via `hidl test`.

```hor file=scripts/Tests.hor
namespace CoinRun;

@scene(scenes.Main)
test "the hero takes a coin" {
    input.press(move_x);
    await 1s;
    input.release(move_x);
    assert scene.Hero.purse.coins == 1;
}
```

```text
ok scripts/Tests.hor: the hero takes a coin (scenes.Main)
1 passed
```

- `input.press(action[, value])` and `input.release(action)` simulate input (available only in scene tests; directional axes accept floats such as `input.press(move_x, -0.5)`).
- `await 1s` advances simulated ticks (60 ticks at 60 Hz) as fast as the CPU runs, not in real time. Frame-rate measurements aren't meaningful in scene tests.
- `scene`, `world`, and `spawn` work as in behaviours; `me` is unavailable.
- Each test starts a fresh scene with deterministic randomness and no persistent saves. Any script error or scene change before completion fails the test.
- Default timeout is `60s`; override per test with `@scene(scenes.Main, limit: 90s)`.

Lowering player speed to `18` fails with both comparison sides:

```text
FAIL scripts/Tests.hor: the hero takes a coin (scenes.Main)
  scripts/Tests.hor:8: `scene.Hero.purse.coins == 1` is false
    left:  0
    right: 1
```

## Menus, multiple scenes, and saves

Module-level variables persist across `change_scene` calls; behaviour state belongs to its scene and resets on scene load. Store cross-scene state in a module file and persist it with `save` and `load`.

```hor file=scripts/Game.hor
namespace CoinRun;

struct Progress { level: int = 0, coins: int = 0, seconds: float = 0 }

let levels = [scenes.Main, scenes.Cave];
public var progress: Progress = load("progress") ?? Progress { };

public func play() { change_scene(levels[progress.level]); }

/// The hero is through the gate.
public func level_done(coins: int) {
    let next = progress.level + 1;
    let was_last = next == levels.length;
    progress = progress with { level: was_last ? 0 : next, coins: progress.coins + coins };
    save("progress", progress);
    if was_last { change_scene(scenes.Menu, won: true, fade: 1s); } else { play(); }
}

behaviour Menu(won: bool = false) for scenes.Menu {
    var title: text = "COIN RUN";
    var news: text = "";

    on ready {
        if this.won { this.title = "YOU MADE IT!"; }
        this.news = $"{progress.coins} coins in {floor(progress.seconds)} seconds";
    }
    on fixed_tick(dt) {
        if input.pressed(forget) { this.start_over(); }
        if input.pressed(quit) { quit(); }
    }
    func on_pressed(name) {
        if name == "play" { play(); }
        if name == "forget" { this.start_over(); }
        if name == "leave" { quit(); }
    }
    func start_over() {
        progress = Progress { };
        save("progress", progress);
        this.news = "All is forgotten";
    }
}
```

- `scenes` exposes every scene as a typed value (misspelled names are compile errors).
- Named arguments to `change_scene` (`won: true`) pass parameters to behaviours declared `for` that scene. `fade` sets transition duration (`0s` cuts immediately).
- `save(key, value)` writes persistent data; `load(key)` deserializes into the expected type or returns `null`.
- Button presses call `func on_pressed(name)` on every scene behaviour that defines it. Sliders, toggles, and lists call `func on_changed(name, value)`.

Update `Gate` to advance levels and save elapsed time on exit:

```hor file=scripts/Gate.hor
namespace CoinRun;

/// Rises when no coin is left.
behaviour Gate(height: f32 = 96) {
    var won: bool = false;

    on ready {
        while world.query(pickup).length > 0 { await 10fr; }
        await tween(me.position, to: me.position + vec2(0, this.height), time: 1s, ease: out_quad);
        while scene.Hero.position.x < me.position.x { await 1fr; }
        this.won = true;
        await 2s;
        level_done(scene.Hero.purse.coins);
    }
    on fixed_tick(dt) { progress = progress with { seconds: progress.seconds + dt }; }
    on quit { save("progress", progress); }
}
```

**Data-loss warning:** `on quit` runs with a shared 1-second timeout on clean exit, may not run when a browser tab closes, and never runs on power loss or crashes. Save critical progress at checkpoints (such as level completion), not only in `on quit`.

```hor file=layouts/menu.layout.hor
layout
@preview {
    scene.Menu.menu.title: "COIN RUN",
    scene.Menu.menu.news: "3 coins in 40 seconds",
}
stack menu {
    anchor: center,
    padding: 24,
    spacing: 12,
    label title { text: scene.Menu.menu.title, color: 0xffd24a, bold },
    label news { text: scene.Menu.menu.news },
    button play { label: "Play", on_pressed: "play" },
    button forget { label: "Forget (Delete)", on_pressed: "forget" },
    button leave { label: "Leave (Escape)", on_pressed: "leave" },
}
```

Input routing for `CanvasLayer`:

- **`menu: true`:** focuses the first button automatically and routes arrow keys / Space / Enter (and gamepad D-pad / left stick / `Pad.A`) to the menu instead of game actions. Stacked menus route input to the topmost visible menu.
- **`menu: false` (default, HUD):** game actions keep focus. `Tab` focuses the first button; arrows/`Tab` navigate; `Escape` releases focus; clicking leaves no focus. Any key, click, or text input handled by a layout isn't forwarded to game actions.

```hor file=scenes/Menu.scene.hor
scene 2d
settings {
    clear: 0x14131b,
}
entity Menu {
    position: (0, 0),
    Camera2D view {
        viewport: (640, 360),
    },
    CanvasLayer page {
        layout: "layouts/menu.layout.hor",
        menu: true,
    },
    Menu menu {},
}
```

```hor file=scenes/Cave.scene.hor
scene 2d
settings {
    gravity: (0, -900),
    clear: 0x0b1016,
    tick_rate: 60,
}
entity Camera {
    position: (0, 0),
    Camera2D view {
        viewport: (640, 360),
    },
    CanvasLayer hud {
        layout: "layouts/hud.layout.hor",
    },
    Sky sky {
        every: 1s,
    },
}
entity Ground {
    position: (0, -96),
    size: (640, 32),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tint: 0x7788aa,
        tiled: true,
    },
    Collider2D body {
        size: (640, 32),
    },
}
entity Gate {
    position: (240, -16),
    size: (16, 128),
    layer: ground,
    Sprite2D sprite {
        asset: "assets/sprites/tiles.png",
        tint: 0x8899ff,
        tiled: true,
    },
    Collider2D body {
        size: (16, 128),
    },
    Gate gate {},
}
entity Hero: prefabs.player {
    position: (-200, -40),
}
entity CoinLeft: prefabs.coin {
    position: (-100, -64),
}
entity CoinRight: prefabs.coin {
    position: (100, -64),
}
entity Slime: prefabs.slime {
    position: (0, -72),
    mind.speed: 90,
}
```

```hor file=project.hor
project {
    name: "CoinRun",
    namespace: CoinRun,
    version: 0.1.0,
    typing: checked,
    entry_scene: "scenes/Menu.scene.hor",
    layers: [ground, actors, pickups],
    tags: [player, pickup, hazard],
    actions: {
        forget: [Delete, Pad.Y],
    },
}
```

### Custom input actions

Declare custom actions in `project.hor` under `actions`. Referencing an undeclared action in code is a compile error. Built-in actions (`move_x`, `jump`, etc.) are available automatically with keyboard and gamepad bindings (see [Actions](reference.md#actions)); redefining a built-in action replaces all of its default bindings.

Axis actions specify `minus` and `plus` lists (analog sticks report continuous values):

```hor fragment
    actions: {
        zoom: {
            minus: [Q, Pad.RightStickDown],
            plus: [E, Pad.RightStickUp],
        },
    },
```

Next: [5. 3D game](5-game-3d.md).
