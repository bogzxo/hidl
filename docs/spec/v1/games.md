# Games: scenes, behaviours, layouts

A game is a [project](build.md#the-project-file) containing scenes. Built-in components, globals, and actions are listed in the [Engine API reference](../../guide/reference.md).

## Scenes and prefabs

`.scene.hor` files define initial scene state, `.prefab.hor` files define reusable entity templates, and `.layout.hor` files define UI overlays. Scenes begin with `scene 2d` or `scene 3d`, and prefabs begin with `prefab 2d` or `prefab 3d`. A project is either 2D or 3D, and it is 3D if any of its scenes is 3D.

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

- **Document structure:** top-level items stand one under the other with no outer braces.
- Scenes hold optional `settings` first, followed by any number of top-level entities.
- Prefabs hold exactly one root entity and no `settings` (`P004`).
- **Entities:** `entity Name { ... }` holds comma-separated fields, components, behaviours, and child entities (which inherit parent transforms, enabled state, and destruction).
- Field overrides such as `purse.coins: 5` must appear after the component they modify.
- **Components:** written `Type name { ... }` and accessed by `name` in scripts, allowing multiple components of the same type on one entity.
- **Component groups:** nested engine field groups use block syntax (`fog: { density: 0.02, height: 4 }`), and omitted fields use defaults.
- Non-block group values report `T010`, and dotted keys inside a component such as `fog.density: 0.02` report `T003`.
- **Literal values:** numbers, strings, booleans, vectors, lists, maps, colors such as `0xff8800`, bare enums/layers/tags/actions, quoted file paths, and unit-qualified angles and durations (`T010` without a unit).
- An `int` has no fraction, and layers are a list such as `[world, 3]`, or `all`.
- Omitted fields use their defaults.
- Structs, classes, and payload union cases can't be written in scene or prefab files (`T010`).
- **Prefab instantiation:** `entity Ada : prefabs.guest` inherits the prefab, overrides component fields such as `purse.coins`, descendant fields such as `Hand.position`, or group fields such as `environment.fog.density`, removes items with `remove Name`, or adds new components and children.
- Overriding a single group field leaves the rest of the prefab's group intact, while replacing a whole group with `environment.fog: { ... }` reports `T010`.
- Prefabs may inherit other prefabs without cycles.
- `prefabs.guest` resolves a uniquely named `guest.prefab.hor` anywhere in the project, or `: "prefabs/guest.prefab.hor"` specifies an explicit path.
- **Entity and component names:** sibling entities and components can't share names, nor can a child entity share a name with a component on its parent (`P004`).
- Non-identifier names use non-empty quotes, such as `entity "Left Arm" { ... }`.
- **Scene `settings`:** `gravity`, `tick_rate`, and `clear` (the background color).
- **Environment presets:** `.environment.hor` files hold only `environment Name { ... }` with `Environment3D` groups, `time_of_day`, and `day_length` (scene-only fields like `lod_error` report `T003`).
- Single preset inheritance (`environment Storm: environments.rain { ... }`) merges per field including inside groups and forbids cycles with `T023`.
- `environments.<name>` resolves anywhere in the project and reports `T019` if missing.
- **Materials:** `.material.hor` files hold only `material Name { ... }` with the fields of `Material3D` except `enabled`, `slot`, `material` and `model_maps` (`T003`). Inheritance (`material Wet: materials.brick { ... }`), merging and cycles work as in environment presets.
- `Material3D.material` names a material file. Fields set in the component override those of the file, also inside groups. `materials.<name>` resolves anywhere in the project.
- A material reports `T010` for more than one of `coat`, `fabric`, `skin`, `brushed` and `glass`, for `orm` next to `occlusion`, `roughness` or `metallic`, for `uv_scale` next to `tile_size`, for `displacement` without a height map, for `sheer` without `fabric`, and for a `layer` whose material has a layer of its own.
- `Material3D.wear.effects` is a list of blocks with the fields of `WearEffect3D`, bottom first. Unknown fields in a block report `P007`, wrong values `T010`. Scripts can read the list, but not assign it. A material that sets `effects` replaces the whole list of its base.
- **Garments:** `.garment.hor` files hold only `let garment = { ... };` with `slot` and `model` (both required), `fabric`, `bone`, `layer`, `covers`, `covers_garments` and `support`. `layer` is a whole number from 0 to 9 and defaults to the layer of the garment slot. Higher layers are worn further out. `covers` lists hidden skin zones. An explicit empty list records a measure of the skin with no hidden zones. `covers_garments` maps each lower garment's model path to its hidden zones. A zone can name a region such as `belly`, or a band such as `buttocks.4` or `calves.left.2`. An empty list records a measured pair with no hidden zones. `garments.<name>` resolves anywhere in the project.
- Of several enabled `Garment3D` with the same slot and layer on one entity, the last one is worn. `full` shares its slot with `top` and `legs`. `Outfit3D.wear` adds or enables a `Garment3D` and disables those it replaces.
- Static validation reports `T003` for unknown fields, `T010` for type mismatches, and `T019` for missing files.

## Behaviours and components

`component` declares plain entity data (fields with defaults only). `behaviour` declares per-entity script logic with its own instance per entity.

- Parameters in `(...)` can be set by a scene, and each has a type and a default.
- A [range](types.md#ranges) behind a parameter type acts as a rule and renders as a slider in Hex.
- `@group("Name")` groups subsequent Inspector parameters in Hex.
- `@when(expr)` hides a parameter in Hex while false, supporting `==`, `!=`, `!`, `&&`, and `||` with a parameter name on the left and a literal, bare enum variant, or unit-qualified angle on the right.
- Hidden `@when` parameters keep their values at run time.
- Bodies declare `var`, `const`, `func`, and `event`, with member names resolving implicitly to `this.<member>` unless shadowed.
- Lifecycle hooks (`on ready`, `on fixed_tick(dt)`, and similar) come from a fixed set, and unknown hook names are errors.
- `on change field(old) { ... }` follows [When a variable changes](evaluation.md#when-a-variable-changes).
- `tween` updates fire `on change` before `on fixed_tick` in the same tick, while Hex Inspector edits fire at the start of the next tick (coalescing edits between ticks).
- `for prefabs.guest` binds the target prefab for static checking (`T021` if unattached) and enables named parameter passing in `spawn`.
- `for scenes.cave` binds the target scene and enables named parameter passing in [`change_scene`](#from-scene-to-scene).
- `expects { purse: Purse }` requires sibling components on the entity (`T022` if missing).

## What has to stay where it is

`@fixed` or `@fixed(condition)` on a `component` marks its entity as stationary.

```hor part=scripts/PostLamp.hor
namespace Rules;

@fixed(is_wired)
component PostLamp { is_wired: bool = true, wires: int = 2 }
```

- `hidl check` and Hex report `T024` if a script writes `position`, a `RigidBody3D` is attached, or an ancestor moves.
- Conditions use `@when` syntax over the component's own fields, and `@fixed` alone is unconditional.
- Only statically certain violations are reported (skipped for dynamic entity movement or while a script writes a condition field).
- `@fixed` has no runtime effect.

## Markers and tags

- `tags: [player, night]` assigns `project.hor` tags queried via `tag in entity.tags` and `world.query(tag)`.
- Scene `tags` replace prefab `tags` as a whole.
- `@marker(icon: ..., color: 0xRRGGBB, shape: point|figure|volume)` displays an editor icon or gizmo (`figure` shows a 1.8 m reference silhouette, and `volume` uses sensor colliders).
- `@needs(each: field)` warns (`W011`) in scenes containing any marker when an enum variant has no marker.
- Neither `@marker` nor `@needs` affects runtime execution.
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

- Module functions and classes receive only explicit arguments, and `me` and `nodes` exist in behaviours only.
- `spawn`, `destroy`, `change_scene`, `quit`, `play_sound`, `simulate_ahead`, `set_fullscreen`, `is_fullscreen`, `tween`, `save`, and `load` can be called anywhere.
- Entities and components pass by reference, while positions and transforms are values (`me.position += vec2(1, 0)`).
- Engine objects and classes have fixed members and disallow writing to read-only members such as `me.transform.forward` (only `new { ... }` accepts new names).
- Unknown member names report `T019` or `P007` statically, or `V004` dynamically, suggesting the closest name.

### Keys

`input.axis`, `input.held`, and `input.pressed` query built-in ([Actions](../../guide/reference.md#actions)) or `project.hor` `actions`:

- Button list (`open_map: [M, Tab, Mouse.Middle, Pad.Y]`): keys use bare names, `Mouse.` prefixes mouse buttons, and `Pad.` prefixes gamepad buttons.
- Any binding in a button list activates the action, with `axis` equal to `1` (`0` to `1` for analog triggers and sticks).
- Axis pair (`zoom: { minus: [Q], plus: [E] }`): `axis` spans `-1` to `1`.
- Declaring a built-in action in `project.hor` replaces all its default bindings.
- `look_x` and `look_y` track the mouse and right stick and have no key bindings.
- Unknown keys report `R001`, and unknown actions in scripts report `T019`.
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

- `await input.next_button()` waits for the next keyboard or gamepad input name (or `null` on Escape) without forwarding that key to gameplay, and works with `within` to time out.
- `input.rebind(action, button)` replaces that device's binding on `action` and removes it from any other action (`null` is a no-op).
- `input.buttons_of(action)` returns active binding names, and `input.reset(action)` restores `project.hor` defaults.
- Pass `way: minus` to target the negative half of a two-way axis (default `plus`).

## A tick

Simulation advances in fixed ticks (`tick_rate` Hz, default 60), decoupled from render frame rate:

1. Queued events and callbacks: `on ready` for new behaviours (at scene start or newly added, including on disabled entities), `on_hit`, `on_pressed`, `on_changed`, `on_contact`, `on_water`, `on_break`, `on_animation_event`, `on_finished`, `on_ragdoll`, `on_navigation`, `on_locomotion`, `on_day_phase`, and completed worker tasks.
2. Ready `await` continuations in FIFO order.
3. `on enable` and `on disable` for state changes (initially enabled entities don't receive `on enable`).
4. `on fixed_tick(dt)` with fixed step `dt` in seconds.
5. Deferred `spawn` (runs `on ready`) and `destroy` (runs `on disable` then `on destroy`).
6. Physics and animation step.
7. `on tick(dt)` with the same `dt` (for post-physics followers like cameras).

Behaviours execute in scene tree order (top to bottom, parent before children) with immediate visibility of mutations.

When a rendered frame is due to run several fixed ticks, the first runs before the time budget is checked. Set `fixed_update_budget_share` in `project.hor` to the fraction of the real frame interval available for those ticks. It defaults to `0.5` and accepts values from `0` to `1`. A value of `0` disables the time budget. If the budget runs out, the game drops the remaining catch-up ticks and simulation runs slower than real time. Fixed-time captures and debugger single-stepping keep their own tick counts.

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

- **`spawn(prefabs.leaf, at: pos[, param: val])`:** queues a root entity for step 5 and returns nothing (`let x = spawn(...)` reports `T010`).
- Named arguments initialize parameters of behaviours declared `for` that prefab (`T010` checked, overriding prefab values).
- Omitting a parameter that has no value in `spawn`, the prefab, or the behaviour reports `T010`.
- Calling `spawn` with a dynamic prefab expression such as `spawn(all[i], at: pos)` forbids extra parameter arguments.
- Dynamic prefab paths use `@asset("prefab")`: passing a string literal directly to `spawn` reports `T010` (use `prefabs.name`), and unannotated dynamic strings warn `W005`:

```hor part=scripts/Chest.hor
namespace Rules;

behaviour Chest(@asset("prefab") loot: text = "prefabs/leaf.prefab.hor") {
    on destroy { spawn(this.loot, at: me.position); }
}
```

- **`destroy(entity)`:** removes the entity and its descendants at step 5, while everything on it continues working until then.
- Stale handles to destroyed entities report `enabled == false` and ignore writes.
- **`quit()`:** finishes the current tick (preserving printed output), runs `on quit` instead of `on destroy`, and ends the game.
- `quit()` stops playback in Hex, freezes the last frame on web, and is undone if Time Machine rewinds past that tick.
- **`on quit`:** runs on enabled entities in scene order with a shared 1-second budget (paused during breakpoints).
- Exceeding the 1-second budget or hitting an `await` aborts `on quit`.
- Browsers may close tabs with little or no time for `on quit`, so save at checkpoints as well.
- **Suspending hooks:** any behaviour method may `await` without blocking other hooks, and if `on fixed_tick` awaits, the next tick starts a fresh invocation.
- Awaiting calls stop when their entity is destroyed, but continue while the entity is disabled.
- **`async func` tasks:** belong to the calling entity, persist in Time Machine and snapshots (not saves), and finish under old code across hot reloads:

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

- **`once` and `when`:** stored per behaviour instance on an entity, reset on spawn and scene load, and omitted from saves.
- Time Machine, snapshots, and hot reloads preserve `once` and `when` state while the function name and condition text match.
- Check specific conditions inside callbacks instead of using `once func on_contact`, because `once func on_contact` stops after the first contact of any kind:

```hor part=scripts/Bell.hor
namespace Rules;

behaviour Bell {
    func on_hit(hit) {
        once hit.damage > 20 { play_sound("assets/audio/coin.wav"); }
    }
}
```

- See [When a script fails](#when-a-script-fails) for runtime fault behavior.

## Full screen

`fullscreen: true` in `project.hor` starts a game in full screen. `set_fullscreen(on: bool)` switches while it runs, and `is_fullscreen()` returns the current state.

```hor part=scripts/Options.hor
namespace Rules;

behaviour Options {
    func toggle() {
        set_fullscreen(!is_fullscreen());
    }
}
```

- The default is `false`.
- Full screen covers the display the window is on at its current resolution. The display mode doesn't change.
- `is_fullscreen()` also changes when the player switches with the window's own button, for example the green button on macOS. After `set_fullscreen`, it changes from the next tick on.
- The state stays in effect across scenes and isn't saved. Use `save` and `load` to keep a player's choice.
- Browsers only allow full screen right after a click or key press.
- `fullscreen` in `project.hor` is ignored while an editor or a debugger is attached. `set_fullscreen` still works.
- Without a window, `set_fullscreen` has no effect and `is_fullscreen()` returns `false`.

## Simulating ahead

`simulate_ahead: true` in `project.hor` simulates the next frame while the last one is rendered. It adds up to one frame of input delay, for example 16.7 ms at 60 FPS. In return, a frame takes as long as the longer of simulation and rendering instead of both together. This raises the frame rate of games limited by the CPU, and doesn't help games limited by the GPU.

```hor fragment
project {
    name: "Arena",
    entry_scene: "scenes/Main.scene.hor",
    simulate_ahead: true,
}
```

- The default is `false`.
- At most one simulated frame waits for the renderer.
- `simulate_ahead(on: bool)` turns it off and on while the game runs, for example for an option in a menu. It stays in effect across scenes and isn't saved. In a game without the field in `project.hor`, `simulate_ahead(true)` only prints a warning.
- It is inactive in browsers, on phones, in headless runs and videos, while the window is hidden, and while the game is paused by a debugger or Time Machine.
- Ticks, `dt` and the results of scripts stay the same.

## From scene to scene

`change_scene(scenes.cave[, fade: 500ms][, param: val])` transitions scenes (`T019` on unknown scene).

- The current tick completes first, with the last `change_scene` call winning and `quit()` overriding all of them.
- `on disable` and `on destroy` then run on all entities, ending active tasks, sounds, and physics.
- The new scene loads fresh with `on ready`, and changing to the active scene restarts it.
- Module-level variables and RNG state persist across scenes, while behaviour state resets and stale entity handles have `enabled == false`.
- The last frame stays visible until the new scene loads, and load errors log while keeping the current scene running.
- `fade: 0s` cuts immediately, while omitting `fade` uses a brief default transition.
- Extra named arguments pass to behaviours declared `for` that scene (`T010` checked).
- Without named arguments (and when starting with that scene), parameters use the scene's or behaviour's default values.
- Calling `change_scene` with a dynamic scene value such as `levels[i]` forbids extra parameter arguments.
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

- `raycast` returns `Hit2D?` or `Hit3D?` (`point`, `normal`, `distance`, `entity`), or `null` on no hit.
- `overlap` returns all entities intersecting a circle or sphere.
- Queries exclude the calling entity and (in 2D) sensors.
- Optional `layer: name` or `layer: [a, b]` restricts queries to matching layers.
- `physics3d.explode(pos, radius, impulse)` and `Breakable3D.shatter()` apply during the current tick's physics step, so queries right after still see the previous world and `on_break` fires on the next tick.
- `HitInfo2D` is separate and delivered to `on_hit` when a `Hitbox2D` overlaps a `Hurtbox2D`.

## Tweens

`tween(field, to: value, time: duration[, ease: name])` begins immediately without blocking the script and interpolates a field on an entity, component, or `this`.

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

- Supports numbers, vectors, angles, rotations, durations, colors, and matching `to` values.
- Sub-components such as `me.position.x` move along with the whole field.
- Easing defaults to `linear`, with `in_`, `out_`, and `in_out_` prefixed to `sine`, `quad`, `cubic`, `quart`, `quint`, `expo`, `circ`, `back`, `elastic`, and `bounce`.
- Returns a `Task<bool>` supporting `await`, `all`, `race`, `within`, `running`, `paused`, and `stop()`.
- Resolves to `true` on completion, or `false` if superseded by another tween on the same field or if the entity is destroyed.

## Cutscenes

`cutscene.play(task, skip?: action, letterbox?: bool, controls?: bool)` plays an `async func` task (`T010` for non-tasks) while locking gameplay input.

```hor fragment
cutscene.play(this.crossing(), skip: confirm, letterbox: true);
```

- The task begins when called, before `cutscene.play` receives it.
- Gameplay `input` is suppressed and the pointer freezes unless `controls: true`.
- Layout interactions and `input.next_button()` stay active during a cutscene, and `letterbox: true` adds top and bottom bars.
- Controls, the previously active camera, and letterbox bars restore automatically on completion, skip, cancellation, fault, or owner destruction.
- Pressing `skip` blanks the screen and fast-forwards ticks without rendering, hiding the `skip` action from scripts.
- During a skip, only looping sounds are heard once the cutscene ends, and a cutscene still running after 120 simulated seconds aborts with a message.
- `cutscene.play` returns `Task<bool>`: `true` when finished normally, and `false` when skipped or aborted.
- Stopping the inner task ends the cutscene immediately, while calling `stop()` on the `play` handle skips to the end and fails awaiters with a stopped-task error.
- Only one cutscene runs at a time (`cutscene.playing`), and starting a second cutscene or calling `save(...)` during playback faults.
- Scene change or quit ends the cutscene first so final hooks can save.
- `camera.show(fade?: duration, ease?: choice)` on `Camera2D` or `Camera3D` switches off the previous camera and interpolates position, rotation, angle, and zoom from the current view even mid-fade.
- `camera.show` returns `Task<bool>`: `true` at completion, `false` if another camera is shown first, and `stop()` snaps to the end.
- `await animator.animation_event(name)` waits for a named event in `<model>.clips.hor` (`time` in seconds regardless of `speed`), and `Locomotion3D` provides the same for the model on its entity or below.
- `animation_event` returns `true` on the next crossing, or `false` if the clip has passed it without `loop`, another clip takes over, or the entity is gone.
- `on_animation_event(name)` fires on every crossing (including loops and backward playback), stopping once another clip takes over:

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

- Default `color` is white, and default `time` is one tick.
- Published games strip `debug.*` statements completely along with their arguments.
- `debug.*` calls must be standalone statements, and side effects inside their arguments warn `W004`.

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

- `at` enables spatialization when supplied, `volume` and `pitch` default to `1`, and `bus` is `music`, `effects` (default), or `interface`.
- Asset paths resolve from the project root, never relative to the script folder (`T019` if missing).
- Dynamic asset paths (`$"assets/audio/step{n}.wav"`) warn `W005` because packaging can't discover them, so enumerate paths statically or list them in [`keep`](build.md#the-project-file):

```hor part=scripts/Step.hor
namespace Rules;

func step(n: int): text => match n {
    0 => "assets/audio/step_left.wav",
    _ => "assets/audio/step_right.wav",
};
```

## What a game keeps

`save(key, value)` persists data across launches, and `load(key)` restores it into the annotated type or returns `null`.

- Serializable types are primitives, unit types, vectors, and lists, maps, and structs of those.
- Entities, components, functions, tasks, and class instances can't be saved (`T010`, or a runtime fault when dynamic).
- `load` follows `json.parse` typing rules: require a `T?` target or `??` fallback, fill added fields with defaults, and return `null` on schema mismatch.
- Without a target type, `load` returns vectors as lists and structs as untyped objects.
- `load` immediately reflects in-memory `save` writes (including in file-level variables), and `save(key, null)` deletes the key.
- Disk flushes run asynchronously after the tick at most once per second, flushing within the 1-second `on quit` window on exit with atomic replacement.
- Storage location is the user profile folder `<name> (<authors>)` (or `<name> (game)` without `authors`), browser storage on web, or `.hex/save.json` when launched from Hex.
- **Data-loss warning:** before renaming a published game or `authors`, pin the original directory in `save_folder` in `project.hor` or existing players lose access to their saves.
- Save errors log without crashing, and damaged save files are renamed aside so the game starts fresh.
- Time Machine rewinds read historical save state without writing to disk.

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

Games may call `ws.connect` (API in [library.md](library.md)) only when `project.hor` declares `uses: [net]`. No other networking functions or servers are available in games.

- Incoming messages deliver in order at the start of the next tick, up to 1,024 per tick (remaining messages deliver in the following tick).
- Connections stay open while referenced: module variables survive `change_scene`, while behaviour fields close on entity destruction.
- Connections stay open and buffer incoming messages while paused or at a breakpoint.
- Time Machine replays recorded incoming messages without sending.
- Resuming from an earlier tick marks connections `lost`, unless nothing was sent since that tick (in which case connections stay open and later messages replay).
- On web, browser WebSockets omit custom `headers`, report generic connection failures, detect disconnects with delay, and fail the socket if more than 4 MB wait unread.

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

- `size` sets cell size in pixels, and `sets` define tilesheet images with optional `margin`, `spacing`, and oversized tile `size` (anchored at bottom-left).
- `kinds` maps globally unique single-character keys to `(col, row)` coordinates counted from top-left.
- `solid: true` generates wall collision, and `flip_x`, `flip_y`, and counterclockwise `turn: 90deg` (applied after flips) transform tile rendering.
- `layers` draw back to front, with `.` marking empty cells and rows running top to bottom from cell `at`.
- Cell `(0, 0)` aligns its bottom-left corner to the entity's position, with `+Y` up.
- `front: true` draws a layer in front of actors, and `visible: false` hides visuals while keeping `solid` collision.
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

- Layouts read `scene` fields and compute expressions reactively without mutating state, calling script functions, or reading computed (`=>`) properties.
- Enum variants in layouts use bare names (`scene.Ada.mind.mood == angry`).
- Elements declare `kind [name] { ... }` where bare flags such as `bold` equal `true`.
- `if`/`else` and `for` control values and child elements.
- `style name { ... }` defines reusable property sets applied via `...name` (available in layouts only).
- `include id { file: "hp.layout.hor" }` includes another layout relative to the current file.
- `on_pressed: "name"` on buttons and `on_changed: "name"` on sliders, switches, lists, and text fields dispatch `on_pressed(name)` and `on_changed(name, value)` to enabled scene behaviours on the next tick.
- The layout itself changes no state, showing only what the game state holds.
- Keys or mouse buttons consumed by a layout don't reach game actions until released and pressed again.
- `Tab` focuses a control, and while nothing is focused, other keys go to the game.
- With `menu: true` on `CanvasLayer`, a control is always focused (starting with the first).
- Arrows, Enter, Space, and gamepad D-pad, left stick, and `Pad.A` route exclusively to the topmost visible menu (`order`), whether they trigger an action there or not.
- Other keys still reach the game while nothing in the menu wants them.
- No other layout receives keys while a menu is open, the menu below resumes its previous focus when the top menu closes, and the mouse works in all layers.
- `@preview { ... }` supplies editor-only preview values ignored by the game.
- `@design { size: (1600, 900), fit: contain|stretch }` scales layout coordinates from a reference resolution (default `contain`), and without `@design` a layout uses screen points directly.
- On another aspect ratio, `fit: contain` leaves the extra margin empty, while `fit: stretch` expands the layout into that extra space.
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

- Exposes `scene`, `world`, `prefabs`, `scenes`, and `spawn`, while `me`, `nodes`, and `this` report `R001`.
- `input.press(action[, value])` holds an action from the next tick on, and `input.release(action)` ends it (`T019` outside tests).
- Pressing and releasing an action between two ticks registers `pressed` for one tick.
- Each test starts isolated with deterministic RNG, empty ephemeral saves, and deterministic worker-task delivery ticks.
- Timeout defaults to `run.test_limit` (`60s`) across simulated and wall-clock time.
- Fails on failed `assert`, any script error, unhandled async error, timeout, `quit()`, or `change_scene`.
- Requires `horizon-player` beside `hidl` or on `PATH` (otherwise `hidl test` skips the test and exits non-zero).

## Changing a game while it runs

Saving a script hot-reloads on the next tick:

- Existing instances preserve fields with matching names and compatible types, new fields take script defaults, and removed fields drop.
- Module `var`s keep their values, while modified `let` or `const` bindings (and their dependents) re-evaluate.
- In-flight `await` calls finish under previous code (aborting with a console message if removed), while new calls run updated code.
- `on reload(old)` runs after reload with the prior behaviour state.
- Scripts with compile errors aren't loaded, keeping the previous version active.
- Scenes, prefabs, layouts, and images also hot-reload.
- Hex updates the live scene immediately, while `hidl run` applies saved scenes on next scene load, prefabs on next spawn, and `project.hor` on restart.
- Time Machine retains 30 s (or `run.history`) of world, script, task, and RNG state for deterministic rewind.

## When a script fails

Execution of the failing call aborts without rolling back prior mutations, logging code, location, and message.

- In Hex (with break-on-error enabled), all scripts pause, and saving a fix retries the failed tick.
- In published games, `hidl run`, or with break-on-error disabled, the failing call is skipped, logged once per source location (resetting on reload), and execution continues.
- A behaviour that fails during construction is skipped as a whole.

## The world in 3D

- In 3D, 1 unit equals 1 meter, `+Y` is up, and entities face `-Z`.
- In 2D, `+Y` is up and camera `viewport` sets visible units.
- `me.rotation` is an `angle` (`90deg`) in 2D, and a `vec3` of bare degrees `(pitch, yaw, roll)` in 3D matching `quat.euler`.
- Use `me.transform.orientation` for typed angle rotations in 3D, such as `quat.axis_angle(vec3(0, 1, 0), atan2(way.x, way.z))`.
- `Joint3D` `min`, `max`, and `motor_speed` are bare numbers (degrees for hinges, meters for sliders), while all other angles require units such as `fov: 60deg`.
- 3D entities expose `me.transform.forward`, `right`, and `up`, while `size` exists on 2D entities only.
- 3D APIs such as `physics3d` exist only in 3D projects (`R001` in 2D).
