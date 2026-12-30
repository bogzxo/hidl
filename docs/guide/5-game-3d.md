# 5. 3D game

Build a 3D scene using `PrototypeBlock3D` geometry (no external models or textures required), then extend it with animation, ragdolls, navigation, locomotion, splines, camera grading, cutscenes, GPU particles, environment/weather/water, fracture, and surface footsteps.

In 3D, 1 unit equals 1 meter, `+Y` is up, and forward is `-Z`. A scene starting with `scene 3d` selects the 3D runtime. Create a folder `Lamps` and add the files below.

## 3D scene, character, and camera

```hor file=project.hor
project {
    name: "Lamps",
    namespace: Lamps,
    version: 0.1.0,
    typing: checked,
    entry_scene: "scenes/Main.scene.hor",
    layers: [world, actors],
    tags: [player, lamp],
}
```

```hor file=scenes/Main.scene.hor
scene 3d
settings {
    gravity: (0, -20, 0),
    tick_rate: 60,
}
entity Light {
    rotation: (-50, 30, 0),
    DirectionalLight3D sun {},
    Environment3D sky {
        fog: { density: 0.01 },
    },
}
entity Yard {
    entity Floor {
        position: (0, -0.1, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (120, 0.2, 120),
            material: "slate",
        },
    },
    entity WallLeft {
        position: (-10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallRight {
        position: (10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallBack {
        position: (0, 1.5, 10),
        layer: world,
        PrototypeBlock3D block {
            size: (20, 3, 0.4),
        },
    },
}
entity Hero: prefabs.hero {
    position: (0, 0.05, 7),
}
```

Entities nest hierarchically: `Yard` groups child walls and floor under one parent transform.

```hor file=prefabs/hero.prefab.hor
prefab 3d
entity Hero {
    position: (0, 0, 0),
    tags: [player],
    layer: actors,
    CharacterBody3D body {},
    Collider3D hull {
        shape: capsule,
        radius: 0.35,
        height: 1.8,
        offset: (0, 0.9, 0),
        layer: actors,
    },
    Hero hero {},
    entity Look {
        position: (0, 0.9, 0),
        PrototypeBlock3D block {
            shape: capsule,
            size: (0.6, 1.8, 0.6),
            material: "orange",
            collision: false,
        },
    },
    entity Pivot {
        position: (0, 1.6, 0),
        SpringArm3D arm {
            length: 4,
            layer: world,
        },
        entity Eye {
            Camera3D camera {},
            AudioListener3D ears {},
        },
    },
}
```

`SpringArm3D` offsets the camera behind the character and shortens automatically against colliders on `layer: world`. For a first-person player, set `length: 0` on `SpringArm3D` and set `cast_shadows: only` on the body's `Mesh3D` (`Mesh3D mesh { asset: "assets/models/hero.glb", cast_shadows: only }`) so the body casts a shadow on the ground without being drawn in cameras, reflections, or light probes.

```hor file=scripts/Hero.hor
namespace Lamps;

/// Walks where the camera looks, with W, A, S and D. Shift runs, Space jumps, Escape ends the game.
behaviour Hero(
    speed: f32 in 1 to 12 = 4.5,
    jump_height: f32 in 0 to 4 = 1.2,
    turning: f32 = 0.12,
) for prefabs.hero {
    expects { body: CharacterBody3D }

    const GRAVITY: f32 = 20.0;
    var lamps: int = 0;
    var yaw: f32 = 0;
    var pitch: f32 = -12;

    on ready { input.capture_mouse(true); }

    on fixed_tick(dt) {
        this.look();

        let sideways = input.axis(move_x);
        let forwards = input.axis(move_y);
        var way = quat.from_euler(0deg, this.yaw * 1deg, 0deg) * vec3(sideways, 0, -forwards);
        if length(way) > 1 { way = normalize(way); }
        let speed = input.held(sprint) ? this.speed * 1.6 : this.speed;

        var up = me.body.velocity.y - GRAVITY * dt;
        if me.body.on_floor() {
            up = 0;
            if input.pressed(jump) {
                up = sqrt(2 * GRAVITY * this.jump_height);
                me.body.leave_floor();
            }
        }
        me.body.velocity = vec3(way.x * speed, up, way.z * speed);
        if input.pressed(quit) { quit(); }
    }

    func look() {
        this.yaw -= input.axis(look_x) * this.turning;
        this.pitch = clamp(this.pitch - input.axis(look_y) * this.turning, -80, 80);
        nodes.Pivot.rotation = vec3(this.pitch, this.yaw, 0);
    }
}
```

- `quat.from_euler(...) * vec3(sideways, 0, -forwards)` transforms input into camera-relative world movement.
- `input.capture_mouse(true)` locks the cursor for mouselook; the first `Escape` releases capture, and the second triggers `quit`.
- `CharacterBody3D` handles steps and slopes automatically but doesn't integrate gravity; apply vertical acceleration in script.
- `nodes.Pivot` resolves any uniquely named descendant of `me`; use explicit paths (`me.Left.Sword`) when names collide.

## Sensor colliders and pickups

A `Collider3D` with `sensor: true` generates `on_contact(contact)` callbacks without physical collision response.

```hor file=prefabs/lamp.prefab.hor
prefab 3d
entity Lamp {
    position: (0, 0, 0),
    tags: [lamp],
    OmniLight3D light {
        color: 0xffc060,
        range: 6,
    },
    PrototypeBlock3D ball {
        shape: sphere,
        size: (0.4, 0.4, 0.4),
        material: "orange",
        collision: false,
    },
    Collider3D touch {
        shape: sphere,
        radius: 0.6,
        sensor: true,
    },
    Lamp lamp {},
}
```

```hor file=scripts/Lamp.hor
namespace Lamps;

/// Floats up and down until somebody takes it.
behaviour Lamp for prefabs.lamp {
    var time: f32 = 0;
    var start: vec3 = vec3(0, 0, 0);

    on ready { this.start = me.position; }

    on fixed_tick(dt) {
        this.time += dt;
        me.position = this.start + vec3(0, 0.15 * sin(this.time * 2), 0);
    }

    func on_contact(contact) {
        if !contact.began || !(player in contact.entity.tags) { return; }
        contact.entity.hero.lamps += 1;
        destroy(me);
    }
}
```

Three lamp instances are placed in [Rigid bodies, HUD, and scene transitions](#rigid-bodies-hud-and-scene-transitions) below.

## Raycasts and interaction

`physics3d.raycast(origin, direction, max_distance, layer)` returns a nullable `Hit3D?`. Filtering to `world` excludes `actors` (including the player).

```hor file=scripts/Door.hor
namespace Lamps;

/// Opens for whoever has found enough lamps.
behaviour Door(needed: int = 3) {
    var open: bool = false;
    var news: text = "Find the lamps.";

    func knock(lamps: int) {
        if this.open { return; }
        if lamps < this.needed {
            this.news = $"{this.needed - lamps} more, please.";
            await 2s;
            this.news = "Find the lamps.";
            return;
        }
        this.open = true;
        this.news = "Come in!";
        for i in 0..90 {
            me.position -= vec3(0, 3.0 / 90, 0);
            await 1fr;
        }
    }
}
```

```hor file=scripts/Hands.hor
namespace Lamps;

/// Knocks at the door the hero looks at, with E.
behaviour Hands(reach: f32 = 2.5) for prefabs.hero {
    on fixed_tick(dt) {
        if !input.pressed(interact) { return; }
        let from = me.position + vec3(0, 1, 0);
        let hit = physics3d.raycast(from, nodes.Pivot.transform.forward, this.reach, world);
        if hit == null { return; }
        hit.entity.door?.knock(me.hero.lamps);
    }
}
```

Attach `Hands` alongside `Hero` on `prefabs/hero.prefab.hor` (behaviours compose independently on one entity):

```hor file=prefabs/hero.prefab.hor
prefab 3d
entity Hero {
    position: (0, 0, 0),
    tags: [player],
    layer: actors,
    CharacterBody3D body {},
    Collider3D hull {
        shape: capsule,
        radius: 0.35,
        height: 1.8,
        offset: (0, 0.9, 0),
        layer: actors,
    },
    Hero hero {},
    Hands hands {},
    entity Look {
        position: (0, 0.9, 0),
        PrototypeBlock3D block {
            shape: capsule,
            size: (0.6, 1.8, 0.6),
            material: "orange",
            collision: false,
        },
    },
    entity Pivot {
        position: (0, 1.6, 0),
        SpringArm3D arm {
            length: 4,
            layer: world,
        },
        entity Eye {
            Camera3D camera {},
            AudioListener3D ears {},
        },
    },
}
```

## Rigid bodies, HUD, and scene transitions

`RigidBody3D` simulates dynamic physics (`mass`) or script-driven kinematic motion (`kind: kinematic`, which pushes dynamic bodies out of its path).

```hor file=scenes/Main.scene.hor
scene 3d
settings {
    gravity: (0, -20, 0),
    tick_rate: 60,
}
entity Light {
    rotation: (-50, 30, 0),
    DirectionalLight3D sun {},
    Environment3D sky {
        fog: { density: 0.01 },
    },
    CanvasLayer hud {
        layout: "layouts/hud.layout.hor",
    },
}
entity Yard {
    entity Floor {
        position: (0, -0.1, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (120, 0.2, 120),
            material: "slate",
        },
    },
    entity WallLeft {
        position: (-10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallRight {
        position: (10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallBack {
        position: (0, 1.5, 10),
        layer: world,
        PrototypeBlock3D block {
            size: (20, 3, 0.4),
        },
    },
    entity FrontLeft {
        position: (-5.5, 1.5, -10),
        layer: world,
        PrototypeBlock3D block {
            size: (9, 3, 0.4),
        },
    },
    entity FrontRight {
        position: (5.5, 1.5, -10),
        layer: world,
        PrototypeBlock3D block {
            size: (9, 3, 0.4),
        },
    },
}
entity Door {
    position: (0, 1.5, -10),
    layer: world,
    PrototypeBlock3D block {
        size: (2, 3, 0.3),
        material: "blue",
        collision: false,
    },
    RigidBody3D body {
        kind: kinematic,
    },
    Collider3D hull {
        size: (2, 3, 0.3),
        layer: world,
    },
    Door door {},
}
entity Crate {
    position: (3, 0.6, 2),
    PrototypeBlock3D block {
        material: "red",
        collision: false,
    },
    RigidBody3D body {
        mass: 10,
    },
    Collider3D hull {},
}
entity LampA: prefabs.lamp {
    position: (-6, 1, 4),
}
entity LampB: prefabs.lamp {
    position: (6, 1, 0),
}
entity LampC: prefabs.lamp {
    position: (-5, 1, -6),
}
entity Hero: prefabs.hero {
    position: (0, 0.05, 7),
}
```

```hor file=layouts/hud.layout.hor
layout
@preview {
    scene.Hero.hero.lamps: 1,
    scene.Door.door.needed: 3,
    scene.Door.door.news: "Find the lamps.",
}
stack hud {
    anchor: bottom,
    padding: 24,
    spacing: 6,
    label news { text: scene.Door.door.news, align: center },
    label lamps {
        text: $"{scene.Hero.hero.lamps} of {scene.Door.door.needed}",
        align: center,
        color: 0xffc060,
    },
}
```

`change_scene`, `save`, `load`, and menus work identically to [2D games](4-game-2d.md#menus-multiple-scenes-and-saves). Menus may be `scene 2d`. Release cursor capture with `input.capture_mouse(false)` before showing interactive UI over a 3D level. The previous frame remains displayed until the target scene's models finish loading.

## Animated models, blending, and IK

Attach `Mesh3D` (`.glb`) and `Animator3D` to a child entity for skeletal animation:

```hor part=prefabs/dancer.prefab.hor
prefab 3d
entity Dancer {
    position: (0, 0, 0),
    CharacterBody3D body {},
    Dancer dancer {},
    entity Model {
        Mesh3D mesh {
            asset: "assets/models/dancer.glb",
        },
        Animator3D animator {
            clip: "Idle",
        },
    },
}
```

```hor part=scripts/Dancer.hor
namespace Lamps;

behaviour Dancer for prefabs.dancer {
    on fixed_tick(dt) {
        if input.pressed(interact) {
            nodes.Model.animator.loop = false;
            nodes.Model.animator.play("Wave", 200ms);
        }
    }

    func on_finished(clip: text) {
        nodes.Model.animator.loop = true;
        nodes.Model.animator.play("Idle", 200ms);
    }

    func on_animation_event(name: text) {
        if name == "arm_up" { println("Hello!"); }
    }
}
```

- `play(clip, fade)` cross-fades to `clip` (`play` on the active clip continues it; reset with `animator.time = 0`).
- `on_finished(clip)` fires when a non-looping clip ends, bubbling up to the nearest ancestor behaviour that implements it.
- Define named animation events in a sibling `<model>.clips.hor` file (`time` in seconds from clip start):

```text
let clips = {
    events: [{ clip: "Wave", name: "arm_up", time: 0.6 }],
};
```

Await an event inline with `await animator.animation_event("arm_up")` (returns `false` if interrupted by another clip).

Combine `blend`/`blend_weight`, `FootPlacement3D`, and `look_at`/`ik_to`/`play_layer` for locomotion and procedural IK:

```hor part=prefabs/guard.prefab.hor
prefab 3d
entity Guard {
    position: (0, 0, 0),
    CharacterBody3D body {},
    Guard guard {},
    entity Model {
        Mesh3D mesh {
            asset: "assets/models/guard.glb",
        },
        Animator3D animator {
            clip: "Walk",
            blend: "Run",
        },
        FootPlacement3D feet {},
    },
}
```

```hor part=scripts/Guard.hor
namespace Lamps;

/// Its legs go as fast as its body, and it looks at whoever comes near.
behaviour Guard(sees: f32 = 5) for prefabs.guard {
    expects { body: CharacterBody3D }

    on fixed_tick(dt) {
        let velocity = me.body.velocity;
        let speed = length(vec3(velocity.x, 0, velocity.z));
        let animator = nodes.Model.animator;
        animator.blend_weight = clamp((speed - 1.5) / 3, 0, 1);
        animator.speed = speed / (1.5 + 3 * animator.blend_weight);

        for hero in world.query(player) {
            let near = distance(hero.world_position, me.world_position) < this.sees;
            animator.look_at("Head", hero.world_position + vec3(0, 1.6, 0), near ? 1 : 0);
        }
    }
}
```

- `blend` synchronizes a second clip (start both clips on the same foot) weighted by `blend_weight` (`0`–`1`).
- `FootPlacement3D` adapts feet to slopes and stairs using standard bone names (override with `left` and `right`).
- `Hair3D hair { groom: "models/figure.groom" }` draws the hair as strands in place of the hair cards of the model. A `.groom` file is made for one model and names the bones that its strands follow. The strands are drawn with the qualities `cinematic`, `quality` and `balanced`, up to about 30 m from the camera. Set `density`, `length`, `clumping`, `wave` and `frizz` for the whole head, and `density` and `length` for one region: `fringe: { density: 1.3, length: 0.6 }`. The regions are `fringe`, `crown`, `sides`, `nape` and `tail`. All values can be changed while the game runs.
- `color` and `tip_color` of a `Hair3D` are the colors of the finished hair in white light, at the root and at the tip. `root_darkness` makes the roots darker, and `variation` sets how much the strands differ from each other. The hair cards and the hair painted on the scalp take the same color, so nothing changes with the distance. The strands move with the wind of the scene.
- `look_at`, `ik_to`, and `play_layer` control head aim, hand IK, and upper-body layered clips.

## Secondary motion

Every `Mesh3D` with an `Animator3D` and a known skeleton moves its body on top of its clips: trunk, head and arms follow through, the knees bend on landing, a standing character breathes and shifts its weight, and soft tissue, hair and skirts swing. Feet stay planted, and `look_at` and `ik_to` stay exact.

Add a `SoftMotion3D` to adjust it:

```hor fragment
entity Model {
    Mesh3D mesh {
        asset: "assets/models/guard.glb",
    },
    Animator3D animator {
        clip: "Walk",
    },
    SoftMotion3D soft {
        amount: 0.75,
        build: heavy,
        chest: { cover: 1 },
        belly: { amount: 1.5, damping: 0.4 },
    },
}
```

- `amount` scales all of it from `0` (clips only) to `2`.
- `build` selects a body type: `slim`, `muscular`, `heavy` or `older`. `auto` uses the waist of the model.
- `chest`, `belly`, `buttocks`, `thighs`, `calves`, `arms`, `cheeks` and `neck` change a single part, each with its own `amount`, `stiffness` (in hertz) and `damping`. `cover: 1` holds it still, for example below armor.
- Scripts change it at run time, for example `nodes.Model.soft.amount = 0.5`.

## Clothes

A garment is a model of its own with a `.garment.hor` file. The model needs the skeleton of the figure, so that its bones have the same names, but no animations:

```hor part=clothes/jacket.garment.hor
let garment = {
    slot: "outer",
    model: "assets/clothes/jacket.glb",
    fabric: "materials/wool.material.hor",
    covers: ["torso", "arms"],
    support: { chest: 0.15 },
};
```

- `slot` is `hat`, `neck`, `under`, `skin`, `top`, `outer`, `hands`, `waist`, `legs`, `full` or `shoes`. A figure wears one garment in each combination of slot and layer. `full` replaces `top` and `legs`.
- `layer` is a whole number from 0 to 9. Higher numbers are worn further out. The body is 0, and a layer 0 garment leaves the skin visible. The default layers are 1 for `under`, 2 for `skin`, 4 for `legs` and `shoes`, 5 for `top`, `full`, `hands` and `neck`, 6 for `waist`, and 7 for `outer` and `hat`. For example, write `layer: 3` on a tucked shirt so trousers go over it, or `layer: 6` on boots meant to go over the trousers.
- `fabric` is a material file for the first material of the model. Without it, the model keeps its own.
- A model without bones is rigid and follows one bone. `bone` names it, and a `hat`, `neck` or `waist` garment has a default.
- `covers` lists the parts of the body below the garment: `head`, `neck`, `chest`, `belly`, `hips`, `buttocks`, `upper_arms`, `forearms`, `hands`, `thighs`, `calves`, `feet`, or `torso`, `arms` and `legs` for several.
- `covers_garments` maps lower garment model paths to the zones they can leave out while this garment is drawn. Use Detect Covers in the Outfit page to measure the pairs. Garments on the same layer stay visible.
- `support` reduces the soft motion of a part of the body, from `0` to `1`.

A `Garment3D` puts it on the figure, and an `Outfit3D` lets scripts change it:

```hor part=prefabs/ada.prefab.hor
prefab 3d
entity Ada {
    Mesh3D mesh { asset: "assets/models/guard.glb" },
    Animator3D animator { clip: "Walk" },
    Garment3D jacket { garment: "clothes/jacket.garment.hor", tint: 0xb0a090 },
    Outfit3D outfit {},
}
```

`me.outfit.wear(garments.jacket, tint: 0x443322)` puts a garment on, and `me.outfit.take_off(outer)` takes off what is in a slot. `denier` sets how dense tights and other sheer fabrics are.

## Ragdolls

`Ragdoll3D` beside `Animator3D` converts a humanoid skeleton into physics bodies inheriting the current pose and velocity.

```hor part=prefabs/thief.prefab.hor
prefab 3d
entity Thief {
    position: (0, 0, 0),
    CharacterBody3D body {},
    Collider3D hull {
        shape: capsule,
        radius: 0.35,
        height: 1.8,
        offset: (0, 0.9, 0),
    },
    Thief thief {},
    entity Model {
        Mesh3D mesh {
            asset: "assets/models/thief.glb",
        },
        Animator3D animator {
            clip: "Idle",
        },
        Ragdoll3D ragdoll {
            up_from_back: "GetUpFromBack",
            up_from_front: "GetUpFromFront",
        },
    },
}
```

```hor part=scripts/Thief.hor
namespace Lamps;

/// Falls when it is hit, lies there for a while and gets up again.
behaviour Thief(rests: f32 = 2) for prefabs.thief {
    var lies: f32 = 0;

    func hit(impulse: vec3, place: vec3) {
        let ragdoll = nodes.Model.ragdoll;
        ragdoll.active = true;
        ragdoll.apply_impulse(impulse, place);
        this.lies = 0;
    }

    on fixed_tick(dt) {
        let ragdoll = nodes.Model.ragdoll;
        if ragdoll.state != lying { return; }
        this.lies += dt;
        if this.lies > this.rests {
            ragdoll.active = false;
        }
    }

    func on_ragdoll(state) {
        if state == up { nodes.Model.animator.play("Idle"); }
    }
}
```

- `state` transitions through `falling`, `lying`, `rising`, and `up`, invoking `on_ragdoll(state)` on each change.
- Humanoid bones map automatically from Mixamo/Blender naming; hinge limits constrain knees/elbows, and secondary chains (hair, fingers, cloth) follow parent bones.
- While ragdolled, the character capsule disables collision and tracks the ragdoll on the ground; raycasts hitting the ragdoll return the `Ragdoll3D` entity.
- Setting `active = false` aligns `up_from_back` or `up_from_front` to the ragdoll's facing, locks character movement during `rising`, and blends back into script animation over `fade` seconds (or transitions immediately to `up` if no get-up clips are configured).
- Tuning fields: `motor_strength` (retains animation drive), `settle_strength` and `settle_time` (initial muscle tone decay), `brace_strength` (`0`–`1`, arms reaching for ground), and `buckle_strength` (`0`–`1`, knee/hip collapse speed).

## Navigation meshes and agents

`NavMesh3D` builds walkable navigation geometry within its bounds; `NavMeshAgent3D` steers entities across it.

```hor part=prefabs/yard_ground.prefab.hor
prefab 3d
entity YardGround {
    position: (0, 3, 0),
    NavMesh3D nav_mesh {
        size: (40, 8, 40),
        layer: [world],
    },
}
```

```hor part=prefabs/hound.prefab.hor
prefab 3d
entity Hound {
    layer: actors,
    CharacterBody3D body {},
    Collider3D hull {
        shape: capsule,
        radius: 0.35,
        height: 1.2,
        offset: (0, 0.6, 0),
    },
    NavMeshAgent3D agent {
        speed: 4.5,
    },
    Hound hound {},
}
```

```hor part=scripts/Hound.hor
namespace Lamps;

/// Goes back and forth between two places.
behaviour Hound(way: vec3 = (6, 0, 0)) for prefabs.hound {
    on ready {
        let home = me.world_position;
        while true {
            await me.agent.move_to(home + this.way, within: 0.5);
            await 2s;
            await me.agent.move_to(home, within: 0.5);
            await 2s;
        }
    }

    func on_navigation(state) {
        if state == stuck { println($"{me.name} finds no path."); }
    }
}
```

- `await agent.move_to(target, within: dist)` returns `true` on arrival or `false` if unreachable. Calling `move_to` again replaces the active target seamlessly (safe to call every `fixed_tick` when chasing).
- `agent.follow(path, repeat: true)` loops a closed `Path3D` or ping-pongs an open one; without `repeat`, it completes at the end.
- `state` is `standing`, `moving`, or `stuck` (`on_navigation(state)` fires on transitions).
- With a sibling `CharacterBody3D`, the agent drives `velocity` and applies gravity while airborne (don't apply gravity twice; set `velocity.y` once to jump). Without a body, the agent translates directly over the navmesh without physics collision.
- Navmeshes rebuild dynamically when geometry breaks, doors move, water rises, or the `NavMesh3D` moves. Use separate `NavMesh3D` volumes for agents with different `radius`/`height`; `avoidance` works across volumes.
- `await nav_mesh.path(from, to)` returns waypoints (`list<vec3>?`), and `nav_mesh.nearest(pos, within: r)` returns the nearest navmesh point (`null` if none or before the initial build finishes).

## Automatic locomotion

`Locomotion3D` selects clips from actual `CharacterBody3D` velocity, rotates the mesh, places feet, and maintains balance under pushes.

```hor part=prefabs/porter.prefab.hor
prefab 3d
entity Porter {
    CharacterBody3D body {},
    Mesh3D mesh { asset: "assets/models/porter.glb" },
    Animator3D animator {},
    Ragdoll3D ragdoll {},
    Locomotion3D walk {
        balance: 0.7,
        can_trip: true,
    },
    Porter porter {},
}
```

Standard clip names (`Walk`, `Run_Loop`, etc.) resolve automatically; override with `walk_clip`, `run_clip`, etc. Scripts can either drive `body.velocity` directly or issue high-level commands:

```hor part=scripts/Porter.hor
namespace Lamps;

/// Goes over to somebody, waves, and goes back.
behaviour Porter for prefabs.porter {
    public:
    async func greet(guest: Entity) {
        let home = me.world_position;
        if await me.walk.walk_to(guest, within: 1.5) {
            await me.walk.play("Wave", fade: 200ms);
        }
        await me.walk.walk_to(home, facing: guest);
    }

    func on_locomotion(state) {
        if state == stumbling { play_sound("assets/audio/oops.wav", at: me.world_position); }
    }
}
```

- `walk_to`, `run_to`, `turn_to`, `face`, and `look_at` accept a world `vec3` or an `Entity` (tracking moving entities). Default `within` is `0.1` m for positions and `1` m for entities.
- Commands return `false` if blocked for 1 second, if the character falls, if the target entity is destroyed, or if superseded by another command.
- `await me.walk.animation_event(name)` awaits clip events after `me.walk.play(...)`.
- `state` is `standing`, `moving`, `stumbling`, or `down` (`on_locomotion(state)` fires on change).

## Spline paths

`Path3D` defines a smooth curve through `points` sampled by arc-length distance in meters.

```hor part=prefabs/ferry.prefab.hor
prefab 3d
entity Ferry {
    Path3D path {
        points: [(0, 0, 0), (8, 0, 2), (12, 2, 10), (2, 1, 12)],
        closed: true,
    },
    entity Deck {
        PrototypeBlock3D block {
            size: (2, 0.3, 2),
            collision: false,
        },
        RigidBody3D body {
            kind: kinematic,
        },
        Collider3D hull {
            size: (2, 0.3, 2),
        },
    },
    Ferry ferry {},
}
```

```hor part=scripts/Ferry.hor
namespace Lamps;

/// Takes whoever stands on its deck along its path.
behaviour Ferry(speed: f32 = 2) for prefabs.ferry {
    var moved: f32 = 0;

    on fixed_tick(dt) {
        this.moved += this.speed * dt;
        let place = me.path.position_at(this.moved);
        if place != null { nodes.Deck.world_position = place; }
    }
}
```

`position_at(dist)` clamps at open path ends and wraps when `closed: true`. `distance_at(pos)` returns the distance along the path to the closest point.

## Pointer raycasts and screen projection

With cursor capture off, convert pointer coordinates to a world ray via `camera.screen_to_ray(input.pointer())`:

```hor part=prefabs/overview.prefab.hor
prefab 3d
entity Overview {
    position: (0, 12, 8),
    rotation: (-55, 0, 0),
    Camera3D camera {},
    Pointing pointing {},
}
```

```hor part=scripts/Pointing.hor
namespace Lamps;

/// Pushes the crate that somebody clicks at.
behaviour Pointing(force: f32 = 40) for prefabs.overview {
    on fixed_tick(dt) {
        if !input.pressed(attack) { return; }
        let ray = me.camera.screen_to_ray(input.pointer());
        if ray == null { return; }
        let hit = physics3d.raycast(ray.from, ray.direction, 100, world);
        if hit == null { return; }
        hit.entity.body?.apply_impulse(ray.direction * this.force, hit.point);
    }
}
```

`input.pointer()` uses normalized viewport coordinates centered at `(0, 0)` with `+1` at the top edge. `camera.world_to_screen(pos)` projects a world position into viewport coordinates.

## Camera lens and color grading

`Camera3D` supports physical lens parameters (`focal_length` in millimeters instead of `fov`, `aperture` f-stop, `focus_distance`, `vignette`), all animatable at run time:

```hor part=prefabs/portrait.prefab.hor
prefab 3d
entity Portrait {
    Camera3D camera {
        focal_length: 85,
        aperture: 1.8,
        focus_distance: 2,
        vignette: 0.2,
    },
    Focus focus {},
}
```

```hor part=scripts/Focus.hor
namespace Lamps;

/// Moves the plane that is sharp.
behaviour Focus for prefabs.portrait {
    /// Goes over to a place within a second.
    async func pull_to(place: vec3) {
        await tween(me.camera.focus_distance, to: distance(me.world_position, place), time: 1s, ease: in_out_quad);
    }
}
```

Scene-wide color grading lives in `Environment3D.grading` (`saturation`, `contrast`, RGB `lift`/`gamma`/`gain`, and `.cube` `lut`); see [`Environment3D.grading`](reference.md#environment3dgrading).

## Cutscenes

`cutscene.play(task, ...)` locks player input and runs an `async func` cutscene.

```hor part=prefabs/door_scene.prefab.hor
prefab 3d
entity DoorScene {
    layer: world,
    Collider3D area { size: (6, 3, 6), sensor: true },
    DoorScene play {},
    entity Eye {
        position: (0, 2, 6),
        Camera3D camera { active: false },
    },
}
```

```hor part=scripts/DoorScene.hor
namespace Lamps;

/// Shows the door when somebody comes near for the first time.
behaviour DoorScene for prefabs.door_scene {
    func on_contact(contact) {
        once contact.entity == scene.Hero { cutscene.play(this.showing(), skip: jump, letterbox: true); }
    }

    async func showing() {
        await me.Eye.camera.show(fade: 800ms, ease: in_out_sine);
        await tween(me.Eye.position, to: me.Eye.position + vec3(0, 0, -2), time: 2s);
        await 1s;
    }
}
```

- `camera.show(fade: ...)` blends to that camera (cuts immediately without `fade`).
- Controls, camera, and letterbox bars restore automatically on completion, skip, cancellation, or script error.
- Pressing the `skip` action fast-forwards the remaining task behind a brief black screen so all end-of-cutscene state changes still apply.
- `await cutscene.play(...)` returns `true` if completed unskipped; `cutscene.playing` reports whether a cutscene is active.
- **Limit:** `save(...)` is disallowed while a cutscene is playing; save after `cutscene.play` completes.

## GPU particles

`ParticleEmitter3D` simulates particles on the GPU.

```hor part=prefabs/campfire.prefab.hor
prefab 3d
entity Campfire {
    position: (0, 0, 0),
    Campfire fire {},
    ParticleEmitter3D flames {
        rate: 46,
        lifetime: 0.6,
        lifetime_spread: 0.5,
        shape: disc,
        size: (0.42, 0, 0.42),
        spread: 20deg,
        speed: 0.9,
        gravity: (0, 1.3, 0),
        drag: 0.5,
        turbulence: 0.5,
        turbulence_size: 0.8,
        sprite: smoke,
        start_size: 0.28,
        end_size: 0.08,
        size_spread: 0.35,
        stretch: 0.18,
        start_color: (1, 0.69, 0.25, 0.8),
        end_color: (0.94, 0.25, 0.03, 0.4),
        start_emissive_strength: 30000,
        end_emissive_strength: 8000,
        fade_in: 0.1,
        fade_out: 0.5,
        lit: 0,
    },
    ParticleEmitter3D sparks {
        rate: 6,
        lifetime: 1.6,
        spread: 60deg,
        speed: 2.5,
        gravity: (0, -2, 0),
        drag: 0.6,
        turbulence: 0.8,
        sprite: spark,
        start_size: 0.02,
        end_size: 0.01,
        stretch: 0.04,
        start_color: 0xffc070,
        end_color: 0xff5010,
        start_emissive_strength: 20000,
        lit: 0,
        blend_mode: additive,
        collision: bounces,
    },
    entity Smoke {
        position: (0, 0.7, 0),
        ParticleEmitter3D smoke {
            rate: 8,
            lifetime: 6,
            prewarm: true,
            speed: 0.6,
            gravity: (0, 0.15, 0),
            drag: 0.4,
            wind: 1,
            turbulence: 0.3,
            sprite: smoke,
            start_size: 0.3,
            end_size: 1.8,
            max_spin_speed: 20deg,
            start_color: (0.25, 0.25, 0.25, 0.5),
            end_color: (0.44, 0.44, 0.44, 0),
        },
    },
}
```

- Set `lit: 0` for self-emissive effects (flames, sparks); lit emitters receive sun, point lights, and probes. Alpha-blended stretched smoke sprites keep flame saturation over bright backgrounds where `blend_mode: additive` washes out; `softness` fades depth intersections with geometry.
- Control emission from scripts with `burst(count)`, `emitting`, or `burst_at_start`:

```hor part=scripts/Campfire.hor
namespace Lamps;

/// Throws sparks now and then.
behaviour Campfire(pause: f32 = 4) {
    expects { sparks: ParticleEmitter3D }

    var left: f32 = 2;

    on tick(dt) {
        this.left -= dt;
        if this.left > 0 { return; }
        this.left = this.pause;
        me.sparks.burst(40);
    }
}
```

Use `follows_camera: true` and `collision: splashes` for weather emitters anchored to the viewer:

```hor part=prefabs/rain.prefab.hor
prefab 3d
entity Rain {
    position: (0, 9, 0),
    ParticleEmitter3D rain {
        rate: 3000,
        lifetime: 1.6,
        prewarm: true,
        shape: box,
        size: (30, 2, 30),
        direction: (0, -1, 0),
        spread: 2deg,
        speed: 9,
        sprite: drop,
        start_size: 0.012,
        end_size: 0.012,
        stretch: 0.03,
        start_color: (0.75, 0.82, 0.88, 0.5),
        end_color: (0.75, 0.82, 0.88, 0.5),
        collision: splashes,
        follows_camera: true,
        max_particles: 6000,
    },
}
```

In Hex's Add menu, particle presets appear under **Fire and Smoke** (Fire, Smoke, Sparks, Dust) and **Weather and Water** (Wind, Rain, Snow).

## Environment, weather, and water

One scene entity carries `Environment3D`, grouped into eight blocks:

| Group | Controls |
| --- | --- |
| `sky` | Sky backdrop and intensity |
| `gi` | Indirect bounce lighting and ambient light |
| `fog` | Constant haze: density, height falloff, and color |
| `wind` | Strength, direction, and gusts |
| `weather` | Clouds, rain, snow, mist, and thunder |
| `exposure` | Camera exposure and auto-exposure |
| `bloom` | Highlight glow |
| `grading` | Final color grading and LUT |

```hor part=prefabs/sky.prefab.hor
prefab 3d
entity Sky {
    Environment3D environment {
        fog: { density: 0.02, height: 4 },
        wind: { strength: 0.4, direction: 30deg },
        weather: { rain: 0.3, clouds: 0.8, fog: 0.2, dry_time: 60 },
    },
}
```

```hor part=scenes/Shore.scene.hor
scene 3d
entity Sky : prefabs.sky {
    environment.wind.strength: 0.7,
    environment.fog.density: 0.05,
}
```

- `fog.density` is the constant haze of the scene. `weather.fog` is the mist that the weather adds to it, from `0` to `1`, and scripts can change it with `weather.change`.
- `wind.strength`, `rain`, `snow`, and `clouds` range from `0` to `1` (`1` wind is a gale; `rain` doesn't add clouds automatically; `gusts: 0` disables gusts).
- Foliage responds when `Mesh3D` sets `wind: tree`; particles respond via `wind`; `RigidBody3D` responds by mass (set `wind: 0` to opt out).
- Scripts access the active `Environment3D` via `environment` and transition weather via `weather`:

```hor part=scripts/Hollow.hor
namespace Lamps;

/// Lets the fog get thicker while the player is in here.
behaviour Hollow(density: float = 0.15) {
    var _usual = 0.0;

    on ready {
        this._usual = environment.fog.density;
    }

    func on_contact(contact) {
        if !(player in contact.entity.tags) { return; }
        let wanted = contact.began ? this.density : this._usual;
        tween(environment.fog.density, to: wanted, time: 3s);
    }
}
```

```hor part=scripts/Showers.hor
namespace Lamps;

/// Lets it rain now and then.
behaviour Showers(every: duration = 60s, lasts: duration = 20s) {
    on ready {
        while true {
            await this.every;
            await weather.change(rain: 0.8, clouds: 1, wind: 0.6, time: 10s);
            await this.lasts;
            await weather.change(rain: 0, clouds: 0.2, wind: 0.2, time: 15s);
        }
    }
}
```

Query surface state with `weather.wetness`, `weather.puddles`, `weather.reaches(pos)`, and `weather.wind_at(pos)`:

```hor part=scripts/Windmill.hor
namespace Lamps;

/// Turns the sails with the wind that comes from the front.
behaviour Windmill(speed: float = 40) {
    on fixed_tick(dt) {
        let wind = weather.wind_at(me.world_position);
        let turn = dot(wind, me.transform.forward) * this.speed * dt * 1deg;
        me.transform.orientation = me.transform.orientation * quat.axis_angle(vec3(0, 0, 1), turn);
    }
}
```

- `thunder: 1` triggers automatic lightning roughly every 5 seconds; `weather.lightning(at: pos)` strikes on demand (at cloud height such as `vec3(0, 1000, -3000)` it illuminates inside clouds; thunder delays by 1 s per 343 m).
- Offer `pipeline3d.soft_body_motion` in the graphics settings so players can turn off character soft motion while the game runs.
- **Photosensitivity warning:** expose `pipeline3d.soft_flashes = true` in game settings so lightning swells and fades smoothly for players with epilepsy. Rate-limit scripted `weather.lightning` calls to at most 3 strikes per second.

`Water3D` creates a box or disc lake centered on its surface; `River3D` flows along a sibling `Path3D`:

```hor part=prefabs/lake.prefab.hor
prefab 3d
entity Lake {
    position: (0, 0.2, 0),
    Water3D water {
        size: (30, 3, 18),
        shape: disc,
        visibility: 4,
    },
}
```

```hor part=prefabs/brook.prefab.hor
prefab 3d
entity Brook {
    position: (-20, 0.4, 6),
    Path3D path {
        points: [(0, 0, 0), (12, -0.2, 3), (26, -0.5, -2)],
        widths: [4, 2.5],
    },
    River3D water {
        depth: 0.8,
        speed: 1.5,
        rise: 0.3,
    },
}
```

- `widths` sets river width per path point in meters (`width` applies to remaining points); narrower segments flow faster, rain raises the level up to `rise` meters, and ending at a lake connects flow into it. `speed` and `turbulence` (`0` smooth, `1` brook, `3` white water) are mutable at run time.
- **Volume limit:** a `Water3D` box fills its entire volume, including underground—don't let it intersect adjacent subterranean rooms or cellars.
- `on_water(touch)` fires for rigid bodies, characters, kinematic platforms, and ragdolls (once per ragdoll) entering or exiting water, firing twice when moving directly between two bodies of water. Entities starting or spawning inside water receive an initial callback (`speed` ≈ `0` in still water). If the water entity is destroyed, `began` is `false` and `touch.entity` is `null`. Query depth at any point with `water3d.at(pos)`:

```hor part=scripts/Splash.hor
namespace Lamps;

/// Makes drops where it falls into the water, more of them the faster it is.
behaviour Splash {
    expects { drops: ParticleEmitter3D }

    func on_water(touch) {
        if touch.began && touch.speed > 1 { me.drops.burst((touch.speed * 10) as int); }
    }

    on fixed_tick(dt) {
        let water = water3d.at(me.position);
        me.drops.emitting = water != null && water.depth < 0.5;
    }
}
```

## Roads, path meshes, and tubes

`Road3D` and `PathMesh3D` use the `Path3D` of the same entity. `Road3D` levels and paints the `Terrain3D` below it, and `PathMesh3D` repeats a model along the path. Neither changes the sculpted terrain, so the ground follows a moved point and returns to its original shape without the component.

```hor part=prefabs/road.prefab.hor
prefab 3d
entity Road {
    Path3D path {
        points: [(0, 0, 0), (20, 0, 4), (45, 0, -6)],
        width: 4,
    },
    Road3D surface {
        shoulder: 2,
        slope_limit: 8deg,
    },
}
```

- `terrain_layer` names the `TerrainLayer3D` that the road is painted with. If empty, the road isn't painted.
- The road follows the smoothed terrain up to `slope_limit`. With `follows_terrain: false` it is at the height of the path, for example for an embankment.
- Terrain below lakes and rivers isn't changed.
- `PathMesh3D` places `model` in the center of the path, or beside it with `side: left`, `right` or `both`. `spacing: 0` joins sections without gaps, a larger value places single models such as street lamps.
- Set `Path3D.corners` to `sharp` to connect its points with straight segments.
- Set `Road3D.surface` to a material file to generate a road surface with skirts at its edges. Crossings of 20° or more can use a separate `junction_surface`.
- Set `PathMesh3D.fit` to `bend` for a static model such as a curb. Add several path meshes to the same path, or set `at_points` to place a model at each control point.
- Add `Tube3D` for cables, ropes or pipes. Use `sag` between cables' supports, or `bend_radius` on a sharp path for a pipe.
- `TerrainHole3D` cuts a rectangular or round opening into the terrain, without rendering and collisions, for example for a cellar.
- `slope_min`, `altitude_min` and `altitude_max` of a `TerrainLayer3D` cover the terrain by slope and height, for example with rock or snow.
- `Scatter3D` holds the settings with which Hex places many models at random. The placed models are ordinary entities below it.

## Day/night cycle and environment presets

Setting `time_of_day` (0–24, e.g. `18.5` for 18:30) drives sun, moon, and stars automatically (replacing a manual `DirectionalLight3D`). `day_length` sets the full-day duration in seconds; omit it for a static time.

```hor part=scenes/Evening.scene.hor
scene 3d
entity Sky : prefabs.sky {
    environment.time_of_day: 18.5,
    environment.day_length: 1200,
}
```

`environment.day_phase` is `night`, `dawn`, `day`, or `dusk`; `on_day_phase(phase)` fires on transitions:

```hor part=scripts/StreetLamp.hor
namespace Lamps;

/// Shines while it is dark outside.
behaviour StreetLamp {
    expects { light: OmniLight3D }

    on ready { this.follow(); }

    func on_day_phase(phase) { this.follow(); }

    func follow() { me.light.enabled = environment.day_phase == dusk || environment.day_phase == night; }
}
```

`.environment.hor` files define reusable presets with single inheritance:

```hor part=environments/rain.environment.hor
environment Rain {
    fog: { density: 0.02 },
    weather: { rain: 0.6, clouds: 0.9 },
}
```

```hor part=environments/storm.environment.hor
environment Storm: environments.rain {
    fog: { density: 0.05 },
    wind: { strength: 0.9 },
    weather: { rain: 1, thunder: 1 },
    exposure: { bias: -0.5 },
}
```

Blend to a preset from a script with `environment.blend_to(environments.name, time: ...)` (explicit field writes during a blend aren't overwritten):

```hor part=scripts/StormFront.hor
namespace Lamps;

/// Lets a storm come up after a while.
behaviour StormFront(after: duration = 90s) {
    on ready {
        await this.after;
        await environment.blend_to(environments.storm, time: 20s);
        println("There it is.");
    }
}
```

`EnvironmentVolume3D` overrides fog, exposure, bloom, and grading inside a sibling sensor `Collider3D`, fading over `blend` meters outside the bounds:

```hor part=environments/cellar.environment.hor
environment Cellar {
    fog: { density: 0.12, color: 0x8a9080 },
    exposure: { bias: 0.7 },
}
```

```hor part=prefabs/cellar.prefab.hor
prefab 3d
entity Cellar {
    EnvironmentVolume3D air { preset: "environments/cellar.environment.hor", blend: 1.5 },
    Collider3D room { size: (8, 3, 6), sensor: true },
}
```

`FogVolume3D` adds fog in one place, for example mist over a pond. The sun, lights and shadows affect it like the fog of the scene, and it can be animated from a script. `fog.shafts` sets the strength of light shafts in the whole scene, from `0` to `2`:

```hor part=scenes/Pond.scene.hor
scene 3d
entity Sky {
    Environment3D environment { time_of_day: 7, fog: { density: 0.004, shafts: 1.4 } },
}
entity Pond {
    position: (0, 0.6, -8),
    FogVolume3D mist { shape: sphere, size: (14, 2, 10), density: 0.15, edge_fade: 0.8 },
}
entity Camera {
    position: (0, 2, 4),
    Camera3D view {},
}
```

```hor part=scripts/Mist.hor
namespace Lamps;

/// Lets the mist on its entity lift slowly.
behaviour Mist(after: duration = 30s, time: duration = 60s) {
    expects { mist: FogVolume3D }

    on ready {
        await this.after;
        await tween(me.mist.density, to: 0, time: this.time);
    }
}
```

## Large scenes

Scenes larger than 1 km on an axis are loaded in cells of 128 m around the camera. Cells further away are displayed as simplified meshes. Smaller scenes are loaded as a whole.

By default, static models, lights, plants and terrain are loaded near the camera. Entities that run a script, move, or are named by a script, a tag query or a layout are always loaded. `loading` overrides this for an entity and its children:

```hor part=scenes/Valley.scene.hor
scene 3d
entity Lighthouse {
    position: (900, 0, -400),
    loading: always,
    Mesh3D mesh { asset: "assets/models/lighthouse.glb" },
}
entity Camera {
    position: (0, 2, 0),
    Camera3D view {},
    Streaming3D streaming { distance: 384 },
}
```

| `loading` | |
| --- | --- |
| `auto` | Decides by what the entity does (default). |
| `always` | Loaded wherever the camera is. |
| `near` | Loaded with its cell, unless a script needs it. |

`Streaming3D` changes the distance within which cells are loaded. Without it, the quality preset determines the distance.

Before something is moved far away, load the destination with `await world.load_around(place)`. It returns `false` if the place couldn't be loaded:

```hor part=scripts/Portal.hor
namespace Lamps;

/// Takes whoever enters its sensor to another place.
behaviour Portal(destination: vec3 = (900, 1, -400)) {
    func on_contact(contact) {
        if contact.began { this.carry(contact.entity); }
    }

    async func carry(guest: Entity) {
        if await world.load_around(this.destination) {
            guest.world_position = this.destination;
        }
    }
}
```

### Areas

A part of a large scene can be a scene file of its own, so that two people can work on two parts. `Area3D` adds the file to the scene. Its entities are children of the entity with the `Area3D` and move with it:

```hor part=scenes/Coast.scene.hor
scene 3d
entity Harbor {
    position: (1200, 0, 300),
    Area3D area { scene: "scenes/Harbor.scene.hor" },
}
entity Camera {
    position: (0, 2, 0),
    Camera3D view {},
}
```

```hor part=scenes/Harbor.scene.hor
scene 3d
entity Crane {
    position: (12, 0, 0),
    Mesh3D mesh { asset: "assets/models/crane.glb" },
}
entity Preview {
    position: (0, 4, 20),
    Camera3D view {},
}
```

`Harbor.scene.hor` can also be opened and played alone. Entities at its root with a `Camera3D`, `DirectionalLight3D`, `Environment3D` or `Streaming3D` are used only then. `Area3D` requires an entity at the root of the scene, and an area can't contain another one. Cells don't depend on areas: each child of an area is loaded with the cell it is in.

## Landscapes

`Landscape3D` generates hills, rivers, forest and meadows from a seed and loads them in cells around the camera. Its `biome` is a prefab with the plants and the ground. All other fields have defaults:

```hor part=scenes/Forest.scene.hor
scene 3d
entity Land {
    Landscape3D land { biome: "prefabs/forest.prefab.hor", seed: 7 },
}
entity Sun {
    rotation: (-40, 30, 0),
    DirectionalLight3D light {},
}
entity Camera {
    position: (0, 30, 0),
    Camera3D view {},
}
```

A biome contains one entity with a `Terrain3D` and its `TerrainLayer3D`, a `TreeStand3D` for each group of trees, and a `GroundCover3D` for each plant or stone on the ground:

```hor part=prefabs/forest.prefab.hor
prefab 3d
entity Forest {
    entity Ground {
        PrototypeBlock3D block { size: (20, 0.2, 20) },
        Terrain3D ground { vertex_colors: true },
        TerrainLayer3D grass { paint: base, base_color: (0.3, 0.45, 0.2, 1) },
        TerrainLayer3D earth { paint: red, base_color: (0.35, 0.27, 0.2, 1) },
    },
    entity Wood {
        position: (30, 0, 0),
        TreeStand3D stand { habitat: mixed },
        entity Oak {
            Mesh3D mesh { asset: "assets/models/oak.glb", wind: tree },
        },
        entity Birch {
            position: (6, 0, 3),
            Mesh3D mesh { asset: "assets/models/birch.glb", wind: tree },
        },
    },
    entity Fern {
        position: (0, 0, 20),
        GroundCover3D cover { kind: fern },
        Mesh3D mesh { asset: "assets/models/fern.glb", wind: grass },
    },
}
```

The landscape repeats each stand, turned and scaled. The trees keep the positions they have around the origin of the stand. At a distance, a stand is drawn as one merged mesh, which is cooked from its trees. This requires trees whose `Mesh3D` fields are equal except for `asset`; other stands are drawn tree by tree. `habitat` determines where a stand grows:

| `habitat` | |
| --- | --- |
| `mixed` | In the forest (default). A biome requires at least one. |
| `bank` | On the banks of rivers and lakes. |
| `edge` | Where the forest meets a meadow. |
| `snag` | Occasionally in the forest, for dead trees. |

`kind` determines where a `GroundCover3D` lies and how dense it is. A biome can have several with `flower`, `bush`, `debris` and `rock`, and one of each other kind.

A scene uses its first `Landscape3D`.

## Materials

`Material3D` replaces a material of the mesh or block on the same entity. Related values are grouped, for example `coat: { strength: 1 }`. `.material.hor` files define reusable materials with single inheritance:

```hor part=materials/wool.material.hor
material Wool {
    base_color: 0x39424f,
    roughness: 0.9,
    fabric: { weave: twill, thread: 0.0012, fuzz: 0.4 },
}
```

```hor part=materials/red_wool.material.hor
material RedWool: materials.wool {
    base_color: 0x7a2024,
}
```

`material` uses such a file. Fields that are set next to it override those of the file for this object:

```hor part=prefabs/cushion.prefab.hor
prefab 3d
entity Cushion {
    PrototypeBlock3D block { size: (0.5, 0.2, 0.5) },
    Material3D cover { material: "materials/red_wool.material.hor", fabric: { fuzz: 0.8 } },
    Aging aging {},
}
```

A script changes the material with `me.cover.material = materials.wool`.

- **Textures** are in `maps`: `base_color`, `normal`, `roughness`, `metallic`, `occlusion`, `height`, `emissive`, or `orm` for occlusion, roughness and metallic in one texture. Without a normal map, normals are derived from the height map.
- **`tile_size`** projects the textures from three sides and repeats them every so many meters, so the mesh doesn't need UVs. `uv_scale` tiles them over the UVs instead.
- **`displacement: { depth: 0.03 }`** shifts the textures near the camera according to the height map.
- **`layer`** adds a second material on top, `from: above` for snow, `below` for mud, `edges` for wear or `mask` for a texture. When a material is used as a layer, its own `layer`, `detail`, `displacement` and `wear` are ignored.
- A surface has one of `coat`, `fabric`, `skin`, `brushed` and `glass`.

### Wear

`wear` adds scratches, rust and other traces of use to any opaque material. Each entry of `effects` is a block, and the last one is on top:

```hor part=materials/worn_paint.material.hor
material WornPaint {
    base_color: 0x2f6f8f,
    roughness: 0.4,
    surface: metal,
    wear: {
        effects: [
            { effect: rust, preset: light, place: low },
            { effect: worn_edges },
            { effect: scratches, preset: old, amount: 0.6, direction: 20deg, spread: 0.3 },
        ],
    },
}
```

- **`effect`** is `scratches`, `scuffs`, `worn_edges`, `creases`, `cracks`, `stains`, `dust`, `rust` or `peeling_paint`.
- **`preset`** is `light`, `used` or `old` and sets every field that isn't written.
- **`place`** is `everywhere`, `edges`, `joints`, `low`, `high` or `paint`. `joints` requires a mesh with bones. `edges` requires rounded edges in the mesh: a surface that doesn't bend has no edge to wear, and a sharp corner between two flat faces counts as flat.
- The color, roughness and metalness of the exposed surface depend on `surface`: bare metal below paint, raw leather below leather.
- All effects are combined into three textures, so ten effects cost as much per frame as one. Changing an effect rebuilds these textures. Changing `wear.amount` doesn't.

`amount` in `wear` sets how worn the material is, from 0 (new) to 1. Scratches appear one after the other when it rises. A script can change it for one object:

```hor part=scripts/aging.hor
behaviour Aging for prefabs.cushion {
    on fixed_tick(dt) {
        me.cover.wear.amount += 0.01 * dt;
    }
}
```

`Garment3D.wear` does the same for one garment.

## Material mass and friction

Without an explicit `mass`, `RigidBody3D` computes mass from collider volume and `surface` (inferred from `Collider3D.surface` or entity/material names; defaults to wood). `hollow` specifies the hollow fraction (`0`–`1`), and `mass: null` restores computed mass when overriding a prefab. `friction` derives from `surface` the same way unless overridden.

```hor part=prefabs/barrel.prefab.hor
prefab 3d
entity Barrel {
    position: (0, 0.5, 0),
    RigidBody3D body { hollow: 0.8 },
    Collider3D hull {
        shape: cylinder,
        radius: 0.3,
        height: 0.9,
        surface: wood,
    },
}
```

## Fracture and explosions

`Breakable3D` fractures a block or mesh into pre-cut physics chunks on impact.

```hor part=prefabs/pane.prefab.hor
prefab 3d
entity Pane {
    layer: world,
    PrototypeBlock3D block {
        size: (2, 2, 0.03),
        material: "glass",
        surface: glass,
    },
    Breakable3D breaks {
        chunks: 60,
        seed: 3,
    },
}
```

- `surface` determines fracture pattern (lumps for stone/brick, boards/splinters for wood, shards for glass/clay/ice). Chunks are pre-cut during cooking; higher `chunks` increases memory and physics cost.
- Increase `strength` above `1` for tougher walls; assign an `interior` texture for exposed inner faces.
- `pattern` overrides the pattern of the surface type: `even`, `point` (smallest chunks at `center`), `grain` (splinters along the longest side) or `slabs` (flat layers). `anchored: [(0, 0, 0)]` keeps the chunks at these positions in place; chunks on a static collider hold by themselves. `lifetime: 20` removes loose chunks after 20 seconds.
- `on_break(impact)` reports attacker, hit position, force, and detached `chunks`. `me.breaks.broken` ranges from `0` (intact) to `1`; for `RigidBody3D` breakables, the largest remaining fragment stays as the entity, so check `broken > 0.5` rather than `== 1`. `me.breaks.shatter()` fractures immediately; `destroy(me)` removes the entity and its chunks.
- `physics3d.explode(pos, radius, impulse)` applies radial impulse in N·s per m² at the center (quarter strength at `radius / 2`; rough break thresholds: glass ~hundreds, brick ~1,000, stone >1,000):

```hor part=scripts/PowderBarrel.hor
namespace Lamps;

/// Goes off when it breaks. It needs a `Breakable3D` beside it.
behaviour PowderBarrel(power: f32 = 6000) {
    func on_break(impact) {
        physics3d.explode(me.world_position, radius: 6, impulse: this.power);
        destroy(me);
    }
}
```

### Break an imported model

A model needs a closed surface to be cut. If it has holes or flat parts, the engine reports the number of open edges and the model doesn't break. `repair: true` welds the vertices, closes the holes and gives flat parts a `thickness`:

```hor part=prefabs/crate.prefab.hor
prefab 3d
entity Crate {
    layer: world,
    Mesh3D mesh { asset: "assets/models/crate.glb" },
    Collider3D hull { shape: convex, surface: wood },
    RigidBody3D body {},
    Breakable3D breaks { chunks: 40, repair: true, thickness: 0.03 },
}
```

In Hex, right-click the entity and choose **Break…**. The panel stays open while the entity is selected:

1. **Cut** shows the chunks. **Explode** moves them apart, **Pick Center** sets the center of the `point` pattern, **Anchor Chunks** keeps chunks in place, and **Repair** appears for an open model.
2. **Simulate** hits, drops or blasts a copy in a physics world of its own. The scene doesn't change.
3. **Bake Chunks** writes `crate.chunks.glb` and sets `baked`. The game then loads the chunks instead of cutting the model. **Bake Rubble** writes the current state of the simulation as `crate.rubble.glb` and adds it to the scene as one static mesh, for ruins and debris.

Baked chunks don't follow later changes. Hex shows **Outdated** when the model or a setting has changed since the bake.

## Footsteps and surface detection

`Footsteps3D` triggers step and jump-landing sounds synced to animation footfalls, scaled by movement speed. Sibling `FootstepSound3D` components map each `surface` (from `TerrainLayer3D`, `Material3D`, `PrototypeBlock3D`, `Collider3D`, or inferred from names like `wet_gravel` or `GravelBridge`) to audio clips, cycling multiple clips for the same surface and falling back to an untagged clip.

```hor part=prefabs/walker.prefab.hor
prefab 3d
entity Walker {
    position: (0, 0, 0),
    CharacterBody3D body {},
    Footsteps3D steps { audio: "assets/sounds/stone.ogg" },
    FootstepSound3D gravel { surface: gravel, audio: "assets/sounds/gravel.ogg" },
    entity Model {
        Mesh3D mesh { asset: "assets/models/guard.glb" },
        Animator3D animator { clip: "Walk" },
    },
}
```

For manual surface queries (footsteps, impact sparks, painted terrain layers), read `hit.surface` (`null` if unknown) or `hit.entity.ground?.under(hit.point)?.name` from `physics3d.raycast`:

```hor part=scripts/Steps.hor
namespace Lamps;

/// The sound of a step, each time the feet have gone far enough. It goes beside a body and a sound.
behaviour Steps(stride: f32 = 1.6) {
    expects { body: CharacterBody3D, step: AudioSource3D }

    var gone: f32 = 0;

    on fixed_tick(dt) {
        if !me.body.on_floor() { return; }
        let velocity = me.body.velocity;
        this.gone += length(vec3(velocity.x, 0, velocity.z)) * dt;
        if this.gone < this.stride { return; }
        this.gone = 0;

        let hit = physics3d.raycast(me.position + vec3(0, 0.3, 0), vec3(0, -1, 0), 1, world);
        if hit == null { return; }
        me.step.audio = hit.surface == gravel ? "assets/sounds/gravel.ogg" : "assets/sounds/stone.ogg";
        me.step.pitch = random.float(0.9, 1.1);
        me.step.play();
    }
}
```

Next: [6. Debugging, hot reload, and publishing](6-debug-and-publish.md).
