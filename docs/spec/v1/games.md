# Games: scenes, behaviours, layouts

A game is a [project](build.md#the-project-file) containing scenes. Built-in components, globals, and actions are listed in the [Engine API reference](../../guide/reference.md).

## Scenes and prefabs

`.scene.hor` files define initial scene state; `.prefab.hor` files define reusable entity templates; `.layout.hor` files define UI overlays. Files begin with `scene 2d`/`scene 3d` or `prefab 2d`/`prefab 3d`; a project is 3D if any scene is 3D.

```hor file=project.hor
project {
    name: "Rules",
    namespace: Rules,
    version: 1.0.0,
    typing: strict,
    entry_scene: "scenes/Main.scene.hor",
    layers: [world, actors],
    tags: [guest],
}
```

```hor file=prefabs/guest.prefab.hor
prefab 2d
entity Guest {
    tags: [guest],
    Purse purse { coins: 2 },
    Guest mind {},
    entity Hand {
        position: (4, 0),
        entity Ring {},
    },
    entity Shadow {},
}
```

```hor file=scenes/Main.scene.hor
scene 2d
settings { gravity: (0, -900), tick_rate: 60 }
entity Ada : prefabs.guest {
    position: (10, 0),
    purse.coins: 5,
    Hand.position: (6, 1),
    remove Shadow,
}
entity Bo : prefabs.guest { position: (20, 0) }
```

```hor file=scripts/Guest.hor
namespace Rules;

component Purse { coins: int = 0 }

behaviour Guest(greeting: text = "I am") {
    expects { purse: Purse }

    on ready {
        let ring = me.Hand.Ring.world_position;
        println($"{this.greeting} {me.name} with {me.purse.coins}, my ring is at {ring}");
        println(nodes.Ring.name);
    }
}
```
```text
I am Ada with 5, my ring is at vec2(16, 1)
Ring
I am Bo with 2, my ring is at vec2(24, 0)
Ring
```

- **Document structure:** scenes hold optional `settings` followed by top-level entities; prefabs hold exactly one root entity and no `settings` (`P004`).
- **Entities:** `entity Name { ... }` holds comma-separated entity fields, components, behaviours, and child entities (which inherit parent transforms, enabled state, and destruction); overrides like `purse.coins: 5` must appear after the component they modify.
- **Components:** written `Type name { ... }`; scripts access them by `name`, allowing multiple components of the same type on one entity.
- **Component groups:** nested engine field groups use block syntax (`fog: { density: 0.02, height: 4 }`); non-block group values are `T010`, and dotted keys inside a component such as `fog.density: 0.02` are `T003`.
- **Literal values:** numbers, strings, booleans, vectors, lists, maps, colors like `0xff8800`, bare enums/layers/tags/actions, quoted asset paths, and unit-qualified angles/durations (`T010` without unit); omitted fields use defaults.
- Structs, classes, and payload unions can't be written in scene or prefab files (`T010`).
- **Prefab instantiation:** `entity Ada : prefabs.guest` inherits the prefab, overrides component fields (`purse.coins`), descendant fields (`Hand.position`), or group fields (`environment.fog.density`), removes items with `remove Name`, or adds new components and children.
- Replacing a whole prefab group with `environment.fog: { ... }` is `T010`.
- Prefabs may inherit other prefabs without cycles; `prefabs.guest` resolves a uniquely named `guest.prefab.hor` anywhere in the project, or `: "prefabs/guest.prefab.hor"` specifies an explicit path.
- **Entity/component names:** sibling entities and components can't share names, nor can a child entity share a name with a component on its parent (`P004`).
- Non-identifier names use non-empty quotes, such as `entity "Left Arm" { ... }`.
- **Scene `settings`:** `gravity`, `tick_rate`, and `clear`.
- **Environment presets:** `.environment.hor` files hold `environment Name { ... }` with `Environment3D` groups, `time_of_day`, and `day_length` (scene-only fields like `lod_error` are `T003`).
- Single preset inheritance (`environment Storm: environments.rain { ... }`) merges per field including inside groups, forbids cycles (`T023`), and resolves `environments.<name>` anywhere (`T019`).
- Static validation reports unknown fields (`T003`), type mismatches (`T010`), and missing files (`T019`).

## Behaviours and components

`component` declares plain entity data (fields with defaults only); `behaviour` declares per-entity script logic.

- Constructor parameters appear in `(...)`, require types and defaults or scene/spawn overrides, and accept [ranges](types.md#ranges) (rendered as sliders in Hex).
- `@group("Name")` groups subsequent Inspector parameters; `@when(expr)` hides parameters in Hex while false (`==`, `!=`, `!`, `&&`, `||` with literal RHS; hidden parameters keep their values at run time).
- Bodies declare `var`, `const`, `func`, and `event`; member names resolve implicitly to `this.<member>` unless shadowed.
- Lifecycle hooks (`on ready`, `on fixed_tick(dt)`, etc.) come from a fixed set; unknown hook names are errors.
- `on change field(old) { ... }` follows [When a variable changes](evaluation.md#when-a-variable-changes); `tween` updates fire before `on fixed_tick` in the same tick, and Hex Inspector edits fire at the start of the next tick (coalescing edits between ticks).
- `for prefabs.guest` binds the target prefab for static checking (`T021` if unattached) and enables named parameter passing in `spawn`; `for scenes.cave` does the same for [`change_scene`](#from-scene-to-scene).
- `expects { purse: Purse }` requires sibling components on the entity (`T022` if missing).

## What has to stay where it is

`@fixed` or `@fixed(condition)` on a `component` marks its entity as stationary.

```hor part=scripts/PostLamp.hor
namespace Rules;

@fixed(is_wired)
component PostLamp { is_wired: bool = true, wires: int = 2 }
```

- `hidl check` and Hex report `T024` if a script writes `position`, a `RigidBody3D` is attached, or an ancestor moves.
- Conditions use `@when` syntax over the component's own fields (`@fixed` alone is unconditional).
- Only statically certain violations are reported (skipped for dynamic entity movement or while mutating a condition field); `@fixed` has no runtime effect.

## Markers and tags

- `tags: [player, night]` assigns `project.hor` tags queried via `tag in entity.tags` and `world.query(tag)`; scene `tags` replace prefab `tags` as a whole.
- `@marker(icon: ..., color: 0xRRGGBB, shape: point|figure|volume)` displays an editor icon/gizmo (`figure` shows a 1.8 m reference silhouette; `volume` uses sensor colliders).
- `@needs(each: field)` warns (`W011`) in scenes containing any marker when an enum variant has no marker; neither annotation affects runtime execution.
- `world.all(ComponentType)` returns every instance of a script-declared component, each exposing `.entity`.

```hor part=scripts/SpawnPoint.hor
namespace Rules;

enum Team { red, blue }

/// Where a team begins.
@marker(icon: person, color: 0x5AA9E6, shape: figure) @needs(each: team)
component SpawnPoint { team: Team = red, wait: int in 0 to 10 = 0 }
```

```hor fragment
for point in world.all(SpawnPoint) {
    if point.team == red { spawn(prefabs.guest, at: point.entity.world_position); }
}
```

## What a script reaches

| Root | Scope and behavior |
| --- | --- |
| `me` | Owning entity (behaviours only): fields (`me.position`), components (`me.purse`), direct children (`me.Hand`) |
| `nodes` | Uniquely named descendant of `me` at any depth (behaviours only; ambiguous names error and require paths like `me.Hand.Ring`) |
| `scene` | Top-level scene entities by name (`null` if missing: use `scene.Hero?.purse` or null check) |
| `world.query(tag)` | All entities carrying `tag`, including disabled entities |
| `world.all(Comp)` | All script component instances of `Comp` (each exposes `.entity`) |
| `input` | Action state (`axis`, `held`, `pressed`, rebinding) |
| `prefabs`, `scenes`, `layers`, `tags`, `actions` | Project symbols by name |
| `physics2d`, `physics3d`, `pipeline`, `pipeline3d` | Physics queries and render controls |
| `environment` | Active `Environment3D` (assign group fields like `environment.fog.density`, never whole groups, `T010`) |
| `cutscene` | [Cutscene playback](#cutscenes) |
| `debug` | [2D debug drawing](#drawing-for-yourself) |

- Module functions and classes receive only explicit arguments (`me` and `nodes` are behaviour-only); `spawn`, `destroy`, `change_scene`, `quit`, `play_sound`, `tween`, `save`, and `load` are globally available.
- Entities and components pass by reference; positions/transforms are values (`me.position += vec2(1, 0)`).
- Engine objects and classes have fixed members (no dynamic properties, no writes to read-only members like `me.transform.forward`); bad names report `T019`/`P007` statically or `V004` dynamically with closest-name suggestions.

### Keys

`input.axis`, `input.held`, and `input.pressed` query built-in ([Actions](../../guide/reference.md#actions)) or `project.hor` `actions`:

- Button list such as `open_map: [M, Tab, Mouse.Middle, Pad.Y]`: any binding activates (`axis` is `1`, or `0`–`1` for analog triggers and sticks).
- Axis pair (`zoom: { minus: [Q], plus: [E] }`): `axis` spans `-1` to `1`.
- Declaring a built-in action in `project.hor` replaces all its defaults; `look_x` and `look_y` track mouse/right stick with no key bindings; unknown keys report `R001`, unknown actions `T019`.
- Runtime rebinding persists across launches:

```hor part=scripts/Settings.hor
namespace Rules;

behaviour Settings {
    var shown: text = "";

    func change() {
        let button = await input.next_button();
        input.rebind(jump, button);
        this.shown = core.text.join(input.buttons_of(jump), " or ");
    }
}
```

- `await input.next_button()` captures the next keyboard/gamepad input name (or `null` on Escape; combine with `within` to time out) without forwarding it to gameplay.
- `input.rebind(action, button)` replaces that device's binding on `action` and unbinds it from any other action (`null` is a no-op).
- `input.buttons_of(action)` returns active binding names; `input.reset(action)` restores `project.hor` defaults; pass `way: minus` for the negative side of a two-way axis (default `plus`).

## A tick

Simulation advances in fixed ticks (`tick_rate` Hz, default 60), decoupled from render frame rate:

1. Queued events and callbacks: `on ready` for newly spawned behaviours (including on disabled entities), `on_hit`, `on_pressed`, `on_changed`, `on_contact`, `on_water`, `on_break`, `on_animation_event`, `on_finished`, `on_ragdoll`, `on_navigation`, `on_locomotion`, `on_day_phase`, and completed worker tasks.
2. Ready `await` continuations in FIFO order.
3. `on enable` and `on disable` for state changes (initially enabled entities don't receive `on enable`).
4. `on fixed_tick(dt)` with fixed step `dt` in seconds.
5. Deferred `spawn` (runs `on ready`) and `destroy` (runs `on disable` then `on destroy`).
6. Physics and animation step.
7. `on tick(dt)` with the same `dt` (for post-physics followers like cameras).

Behaviours execute in scene tree order (top to bottom, parent before children) with immediate visibility of mutations.

```hor file=prefabs/leaf.prefab.hor
prefab 2d
entity Leaf { Leaf leaf {} }
```

```hor file=scenes/Main.scene.hor
scene 2d
entity Tree { position: (3, 0), Tree tree {} }
```

```hor file=scripts/Tree.hor
namespace Rules;

behaviour Tree {
    var ticks: int = 0;

    on ready {
        println("tree ready");
        await 1fr;
        println("tree waited");
    }
    on fixed_tick(dt) {
        this.ticks += 1;
        if this.ticks > 2 { return; }
        println($"tree {this.ticks}");
        if this.ticks == 1 {
            spawn(prefabs.leaf, at: me.position + vec2(0, 1));
            println("nothing there yet");
        }
    }
}

behaviour Leaf for prefabs.leaf {
    on ready { println($"leaf ready at {me.position}"); }
    on fixed_tick(dt) {
        println("leaf falls");
        destroy(me);
    }
    on disable { println("leaf off"); }
    on destroy { println("leaf gone"); }
}
```
```text
tree ready
tree 1
nothing there yet
leaf ready at vec2(3, 1)
tree waited
tree 2
leaf falls
leaf off
leaf gone
```

- **`spawn(prefabs.leaf, at: pos[, param: val])`:** queues a root entity for step 5 and returns void (`let x = spawn(...)` is `T010`).
- Named arguments initialize parameters of behaviours declared `for` that prefab (checked like calls, `T010`, overriding prefab defaults; dynamic prefab expressions like `spawn(all[i], ...)` forbid extra parameters).
- Dynamic prefab paths use `@asset("prefab")`: passing a string literal directly to `spawn` is `T010` (use `prefabs.name`), and unannotated dynamic strings warn `W005`:

```hor part=scripts/Chest.hor
namespace Rules;

behaviour Chest(@asset("prefab") loot: text = "prefabs/leaf.prefab.hor") {
    on destroy { spawn(this.loot, at: me.position); }
}
```

- **`destroy(entity)`:** removes the entity and descendants at step 5; references remain valid handles afterward with `enabled == false` and no-op writes.
- **`quit()`:** finishes the current tick, runs `on quit` instead of `on destroy`, and exits (stops playback in Hex, freezes the last frame on web, and cancels on Time Machine rewind).
- **`on quit`:** runs on enabled entities in scene order with a shared 1-second budget (paused during breakpoints); exceeding it or hitting `await` aborts the hook; browsers may close tabs without running `on quit`, so save at checkpoints too.
- **Suspending hooks:** any behaviour method may `await` without blocking other hooks (if `on fixed_tick` awaits, the next tick starts a fresh invocation); awaiting calls stop on entity destruction but continue while disabled.
- **`async func` tasks:** belong to the calling entity, persist in Time Machine/snapshots (not saves), and finish under old code across hot reloads:

```hor part=scripts/Stroll.hor
namespace Rules;

behaviour Stroll(width: f32 = 64) {
    var walk: Task? = null;

    on ready { this.walk = this.to_and_fro(); }

    on fixed_tick(dt) {
        let walk = this.walk;
        if walk != null { walk.paused = input.held(interact); }
    }

    async func to_and_fro() {
        while true {
            await tween(me.position, to: me.position + vec2(this.width, 0), time: 2s);
            await tween(me.position, to: me.position - vec2(this.width, 0), time: 2s);
        }
    }
}
```

- **`once` and `when`:** stored per entity/behaviour instance, reset on spawn and scene load, preserved across Time Machine, snapshots, and hot reloads (while function name and condition text match), and not saved to disk:

```hor part=scripts/Bell.hor
namespace Rules;

behaviour Bell {
    func on_hit(hit) {
        once hit.damage > 20 { play_sound("assets/audio/coin.wav"); }
    }
}
```

- See [When a script fails](#when-a-script-fails) for runtime fault behavior.

## From scene to scene

`change_scene(scenes.cave[, fade: 500ms][, param: val])` transitions scenes (`T019` on unknown scene).

- Current tick completes first (last `change_scene` in a tick wins; `quit()` overrides all), then `on disable`/`on destroy` run and all tasks, sounds, and physics clear.
- New scene loads fresh with `on ready` (changing to the active scene restarts it).
- Module-level variables and RNG state persist across scenes; behaviour state resets, and stale entity references have `enabled == false`.
- The previous frame stays visible while loading; if the target scene fails to load, the error logs and the current scene continues.
- `fade: 0s` cuts immediately; omitting `fade` uses a brief default fade.
- Extra named arguments pass to behaviours declared `for` that scene (`T010` checked; unavailable when calling through a dynamic scene value like `levels[i]`).
- Published games include `entry_scene` plus every scene referenced in scripts.

```hor file=scenes/cave.scene.hor
scene 2d
entity Cave { Cave cave {} }
```

```hor file=scenes/Main.scene.hor
scene 2d
entity House { House house {} }
```

```hor file=scripts/House.hor
namespace Rules;

public var gold = 0;

behaviour House {
    on ready {
        println($"home with {gold} gold");
        if gold > 0 {
            quit();
            return;
        }
        change_scene(scenes.cave, door: "west");
        println("the tick goes on");
        await 1fr;
        println("this never comes");
    }
    on destroy { println("the house is gone"); }
    on quit { println("good night"); }
}

behaviour Cave(door: text = "middle", deep: int = 1) for scenes.cave {
    on ready {
        println($"cave {this.deep}, by the {this.door} door");
        gold += 5;
        change_scene(scenes.Main, fade: 0s);
    }
}
```
```text
home with 0 gold
the tick goes on
the house is gone
cave 1, by the west door
home with 5 gold
good night
```

## What lies ahead

`physics2d` and `physics3d` query the physics state from the end of the previous tick.

```hor part=scripts/Guard.hor
namespace Rules;

behaviour Guard(reach: f32 = 80) {
    var saw: bool = false;

    on fixed_tick(dt) {
        let hit = physics2d.raycast(me.position, vec2(1, 0), this.reach);
        this.saw = hit != null && guest in hit.entity.tags;
        for near in physics2d.overlap(me.position, 20) { near.enabled = false; }
    }
}
```

- `raycast` returns `Hit2D?` or `Hit3D?` (`point`, `normal`, `distance`, `entity`); `overlap` returns all entities intersecting a circle/sphere.
- Queries exclude the calling entity and (in 2D) sensors; optional `layer: name` or `layer: [a, b]` filters targets.
- `physics3d.explode(pos, radius, impulse)` and `Breakable3D.shatter()` queue effects for the physics step of the current tick, firing `on_break` on the next tick.
- `HitInfo2D` is separate and delivered to `on_hit` by `Hitbox2D`/`Hurtbox2D` overlaps.

## Tweens

`tween(field, to: value, time: duration[, ease: name])` interpolates a field on an entity, component, or `this` asynchronously.

```hor part=scripts/Door.hor
namespace Rules;

behaviour Door(height: f32 = 96) {
    var is_open: bool = false;

    on fixed_tick(dt) {
        if this.is_open || !input.pressed(interact) { return; }
        this.is_open = true;
        this.open();
    }

    func open() {
        await tween(me.position, to: me.position + vec2(0, this.height), time: 600ms, ease: out_back);
        await all(tween(me.scale, to: vec2(1, 0), time: 1s), tween(me.rotation, to: 90deg, time: 1s));
        destroy(me);
    }
}
```

- Supports numbers, vectors, angles, rotations, durations, colors, and sub-components (`me.position.x`).
- Easing: `linear` (default), or `in_`/`out_`/`in_out_` prefixed to `sine`, `quad`, `cubic`, `quart`, `quint`, `expo`, `circ`, `back`, `elastic`, `bounce`.
- Returns a `Task<bool>` supporting `await`, `all`, `race`, `within`, `running`, `paused`, and `stop()` (`true` on completion, `false` if superseded by another tween on the same field or if the entity is destroyed).

## Cutscenes

`cutscene.play(task, skip?: action, letterbox?: bool, controls?: bool)` plays an `async func` task (`T010` for non-tasks) while locking gameplay input.

```hor fragment
cutscene.play(this.crossing(), skip: confirm, letterbox: true);
```

- Gameplay `input` is suppressed and the pointer freezes unless `controls: true`; layout interactions and `input.next_button()` stay active.
- Controls, previous active camera, and letterbox bars restore automatically on completion, skip, cancellation, fault, or owner destruction.
- Pressing `skip` blanks the screen and fast-forwards simulation ticks without rendering (suppressing non-looping audio and blocking `skip` from gameplay; aborts with an error after 120 simulated seconds).
- Returns `Task<bool>` (`true` on full playback, `false` if skipped or aborted); stopping the inner task halts immediately, while stopping the `play` handle fast-forwards/skips and fails awaiters with a stopped-task error.
- Only one cutscene runs at a time (`cutscene.playing`); starting a second cutscene or calling `save(...)` during playback throws.
- Scene change or quit ends the cutscene first so final hooks can save.
- `camera.show(fade?: duration, ease?: choice)` transitions from the current view even mid-fade and returns `Task<bool>` (`false` if superseded; `stop()` snaps to end).
- `await animator.animation_event(name)` (also on `Locomotion3D`) waits for a named event in `<model>.clips.hor` (`time` in seconds regardless of `speed`), returning `false` if unreachable or interrupted.
- `on_animation_event(name)` fires on every event crossing unless the clip is faded out:

```hor part=assets/models/figure.clips.hor
let clips = {
    events: [{ clip: "wave", name: "arm_up", time: 0.6 }],
};
```

## Drawing for yourself

`debug` overlays geometry on 2D games during development (`line`, `arrow`, `circle`, `box`, `text`).

```hor part=scripts/Sight.hor
namespace Rules;

behaviour Sight(reach: f32 = 80) {
    on fixed_tick(dt) {
        let ahead = me.position + vec2(this.reach, 0);
        debug.line(me.position, ahead, color: 0x40ff40);
        debug.circle(ahead, 4);
        if input.pressed(interact) { debug.text(me.position, this.reach, time: 2s); }
    }
}
```

- Default `color` is white; default `time` is one tick.
- Published games strip `debug.*` statements completely (must be standalone statements; side effects inside arguments warn `W004`).

## Sounds

`AudioSource2D`/`AudioSource3D` attach audio to entities (`play()`, `stop()`, `autoplay: true`). `play_sound(path[, at, volume, pitch, bus])` plays fire-and-forget audio independent of entity lifetime:

```hor part=scripts/Coin.hor
namespace Rules;

behaviour Coin {
    var there: bool = true;

    on fixed_tick(dt) {
        if this.there && input.pressed(interact) {
            this.there = false;
            play_sound("assets/audio/coin.wav", at: me.position, volume: 0.8, pitch: 1.2, bus: effects);
            destroy(me);
        }
    }
}
```

- `at` enables spatialization when supplied; `volume` and `pitch` default to `1`; `bus` is `music`, `effects` (default), or `interface`.
- Paths resolve from project root (`T019` if missing).
- Dynamic asset paths (`$"assets/audio/step{n}.wav"`) warn `W005` because packaging can't discover them; enumerate paths statically or list them in [`keep`](build.md#the-project-file):

```hor part=scripts/Step.hor
namespace Rules;

func step(n: int): text => match n {
    0 => "assets/audio/step_left.wav",
    _ => "assets/audio/step_right.wav",
};
```

## What a game keeps

`save(key, value)` persists data across launches; `load(key)` restores it into the annotated type or returns `null`.

- Serializable types: primitives, unit types, vectors, and lists, maps, and structs of those (entities, components, functions, tasks, and classes are rejected with `T010` or runtime fault).
- `load` follows `json.parse` rules: requires nullable target or `??` fallback, fills missing fields with defaults, returns `null` on schema mismatch, and returns raw objects/lists if unannotated.
- `load` immediately reflects in-memory `save` writes (including in module initializers); `save(key, null)` deletes the key.
- Disk flushes run asynchronously after the tick at most once per second (flushing within the 1 s `on quit` window on exit) using atomic replacement so prior saves stay intact on failure.
- Storage location: user profile folder named `<name> (<authors>)` (or `<name> (game)` without `authors`), browser storage on web, or `.hex/save.json` in Hex.
- **Data-loss warning:** before renaming a published game or `authors`, pin the original directory in `save_folder` in `project.hor` or existing players lose access to their saves.
- Save errors log without crashing; corrupt files are renamed aside and the game starts fresh; Time Machine rewinds read historical save state without writing to disk.

```hor file=scenes/Main.scene.hor
scene 2d
entity Book { Book book {} }
```

```hor file=scripts/Book.hor
namespace Rules;

struct Progress { level: int = 1, found: list<text> = [] }

behaviour Book {
    on ready {
        let progress: Progress = load("progress") ?? Progress { };
        println(progress.level);
        save("progress", progress with { level: 2, found: ["rope"] });
        let now: Progress? = load("progress");
        println(now?.found);
        save("progress", null);
        println(load("progress"));
    }
}
```
```text
1
["rope"]
null
```

## A connection to a server

Games may call `ws.connect` (API in [library.md](library.md)) only when `project.hor` declares `uses: [net]`; no other networking APIs or servers are available in games.

- Incoming messages deliver in order at the start of the next tick (up to 1,024 per tick; excess waits for the next tick).
- Connections live as long as referenced (module variables survive `change_scene`; behaviour fields close on entity destruction) and stay open while paused at breakpoints.
- Time Machine replays recorded incoming messages without sending; resuming from an earlier tick marks connections `lost` unless nothing was sent since that tick (in which case messages replay live).
- On web, browser WebSockets omit custom `headers`, report generic connection failures, detect disconnects with delay, and fail the socket if unread buffered data exceeds 4 MB.

## Numbers by chance

`random` (`random.float`, `random.int`, `random.pick`) seeds uniquely per launch, is made deterministic by `random.seed(n)`, and replays identically after Time Machine rewinds.

## Painted maps

Tilemaps are `.tiles.hor` [data files](types.md#files-with-data) rendered by `Tilemap2D` (`asset: "..."`).

```hor part=assets/tiles/cave.tiles.hor
tiles {
    size: (16, 16),
    sets: {
        cave: {
            image: "assets/tiles/cave.png",
            kinds: {
                "#": { tile: (0, 0), solid: true },
                "~": { tile: (3, 0) },
                "<": { tile: (5, 1), flip_x: true },
            },
        },
    },
    layers: {
        ground: {
            at: (-4, 2),
            rows: [
                "",
                "..##......~~~",
                "##############",
            ],
        },
    },
}
```

- `size` is cell size in pixels; `sets` define tilesheet images (`margin`, `spacing`, optional oversized tile `size` anchored at bottom-left) and globally unique single-character `kinds` with `(col, row)` from top-left.
- Tile flags: `solid: true` generates collision; `flip_x`, `flip_y`, and counterclockwise `turn: 90deg` (applied after flips) transform rendering.
- `layers` render back to front; `.` is empty; rows run top to bottom starting at cell `at` (`(0, 0)` bottom-left aligns to entity position, `+Y` up).
- `front: true` renders above actors; `visible: false` hides visuals while keeping `solid` collision.
- Unknown tile characters, duplicate keys, invalid fields, and missing images fail at check time.

## Layouts

`.layout.hor` files define read-only overlays mounted by `CanvasLayer`.

```hor part=layouts/purse.layout.hor
layout
style warning { color: 0xff6b5e, bold }
@preview { scene.Ada.purse.coins: 5 }
stack hud {
    anchor: top_left,
    padding: 12,
    label coins {
        text: $"{scene.Ada.purse.coins} coins",
        if scene.Ada.purse.coins == 0 { ...warning },
    },
}
```

- Layouts read `scene` fields and compute expressions reactively without mutating state, calling script functions, or reading computed (`=>`) properties; enum variants use bare names.
- Elements declare `kind [name] { ... }` (bare flags like `bold` equal `true`); `if`/`else` and `for` control values and child elements.
- `style name { ... }` defines reusable property sets applied via `...name`; `include id { file: "hp.layout.hor" }` includes relative layout files.
- `on_pressed: "name"` and `on_changed: "name"` dispatch `on_pressed(name)` and `on_changed(name, value)` to enabled scene behaviours on the next tick; inputs consumed by a layout are blocked from game actions until released and pressed again.
- Without `menu: true`, game actions keep focus (`Tab` focuses a widget).
- With `menu: true` on `CanvasLayer`, the first control stays focused and arrows, Enter, Space, gamepad D-pad, left stick, and `Pad.A` route exclusively to the topmost visible menu (`order`), while mouse clicks work on all layers.
- `@preview { ... }` supplies editor-only preview values; `@design { size: (1600, 900), fit: contain|stretch }` scales layout coordinates from a reference resolution (default `contain`).
- Unrenderable expressions report `T011`, unknown scene references `T019`, and wrong property types `T010`.

## Tests in a scene

`@scene(scenes.Yard[, limit: 90s])` runs a headless [test](build.md#tests) inside a scene on tick 1 after `on ready` at maximum CPU speed.

```hor part=scenes/Yard.scene.hor
scene 2d
entity Gate { position: (40, 0), Door door {} }
```

```hor part=scripts/Tests.hor
namespace Rules;

@scene(scenes.Yard, limit: 90s)
test "the gate opens" {
    let gate = scene.Gate;
    input.press(interact);
    await 1s;
    input.release(interact);
    assert gate.position.y >= 90;
}
```

- Exposes `scene`, `world`, `prefabs`, `scenes`, and `spawn`; `me`, `nodes`, and `this` report `R001`.
- `input.press(action[, value])` and `input.release(action)` are test-only (`T019` outside tests); pressing and releasing between ticks registers `pressed` for one tick.
- Each test starts isolated with deterministic RNG, empty ephemeral saves, and deterministic worker-task delivery ticks.
- Timeout defaults to `run.test_limit` (`60s`) across simulated and wall-clock time.
- Fails on failed `assert`, any script error, unhandled async error, timeout, `quit()`, or `change_scene`.
- Requires `horizon-player` beside `hidl` or on `PATH` (otherwise `hidl test` skips the test and exits non-zero).

## Changing a game while it runs

Saving a script hot-reloads on the next tick:

- Existing instances preserve fields with matching names and compatible types; added fields take script defaults; removed fields drop.
- Module `var`s keep their values; modified `let`/`const` bindings (and their dependents) re-evaluate.
- In-flight `await` calls finish under previous code (aborting with a console message if removed); new calls run updated code.
- `on reload(old)` runs after reload with the prior behaviour state; compile errors keep the previous script active.
- Scenes, prefabs, layouts, and images also hot-reload; Hex updates the live viewport immediately, while `hidl run` applies saved scenes on next scene load, prefabs on next spawn, and `project.hor` on restart.
- Time Machine retains 30 s (or `run.history`) of world, script, task, and RNG state for deterministic rewind.

## When a script fails

Execution of the failing call aborts without rolling back prior mutations, logging code, location, and message.

- In Hex (with break-on-error enabled), scripts pause; saving a fix retries the failed tick.
- In published games, `hidl run`, or with break-on-error disabled, the failing call is skipped, logged once per source location (resetting on reload), and execution continues; a behaviour failing during construction is skipped entirely.

## The world in 3D

- 1 unit = 1 meter, `+Y` is up, forward is `-Z` (in 2D, `+Y` is up and camera `viewport` sets visible units).
- `me.rotation` is an `angle` (`90deg`) in 2D, and a `vec3` of bare degrees `(pitch, yaw, roll)` in 3D matching `quat.euler`; use `me.transform.orientation` for typed angle rotations.
- `Joint3D` `min`, `max`, and `motor_speed` are bare numbers (degrees for hinges, meters for sliders); all other angles require units such as `fov: 60deg`.
- 3D entities provide `me.transform.{forward,right,up}`; `size` exists on 2D entities only.
- 3D APIs such as `physics3d` exist only in 3D projects (`R001` in 2D).
