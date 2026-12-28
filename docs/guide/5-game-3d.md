# 5. A small 3D game

A yard with a wall around it, three lamps to collect, a crate to push and a
door to open. It needs no textures and no models: the engine has blocks to
build with, and you can put models in their place later.

In 3D one unit is a metre, y goes up, and an entity looks along its -Z. A
project is 3D when its scenes start with `scene 3d`.

Make a folder `Lamps`, open it in Hex, and put these files in it.

## A yard and somebody in it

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

Entities can stand in each other. `Yard` has no components, it only holds its
parts together: move it and everything moves. The floor goes on behind the walls,
because one of them gets a door later.

The hero is a capsule that collides, a capsule that is seen, and a camera on an
arm:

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

`SpringArm3D` holds the camera behind the hero and pulls it in when a wall is
in between.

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

- `vec3(sideways, 0, -forwards)` is where the keys point, and the rotation in
  front of it turns that to where the camera looks.
- `input.capture_mouse(true)` takes the mouse for looking around. While the game
  holds the mouse, Escape gives it back first. Pressed again it ends the game.
- A `CharacterBody3D` goes up steps and slopes by itself, but it falls only as
  fast as the script says. That is why gravity stands here.
- `nodes.Pivot` is an entity somewhere below `me`, by its name. If two have the
  same name, such as a sword in each hand, write the way to one instead:
  `me.Left.Sword`.

## Lamps to collect

A collider with `sensor` stops nothing and notices what touches it. The engine
then calls `on_contact` of the behaviours on both sides.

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

`contact.entity` is the other one, and `hero` is the script on it, which counts.
Three lamps get into the scene [further down](#the-whole-yard). To see one now,
write `entity LampA: prefabs.lamp { position: (-6, 1, 4) }` at the end of the scene.

## A door that listens

The hero looks at the door and presses E. A ray finds out what is in front of
the hero:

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

`raycast` gives `null` if there is nothing, and HIDL reminds you to check. The
last word, `world`, is the layer to look in, so the ray doesn't find the hero.
`door?.` does nothing if what was hit has no door.

One entity can have several behaviours. `Hands` doesn't know how the hero
walks, and `Hero` doesn't know that there are doors. The prefab puts the two
together:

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

## The whole yard

`RigidBody3D` gives a thing to the physics. It falls, and the hero can push it.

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

What the player reads stands in a layout, as in the 2D game. `CanvasLayer` in
`Light` shows it:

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

The door is a body too, one of the kind `kinematic`: a script moves it, and
what it meets makes way.

A menu and more levels work as in [the 2D game](4-game-2d.md#a-menu-and-a-second-level):
`change_scene(scenes.Cave)`, `save` and `load` are the same here, and a menu may even
be a `scene 2d`. While the game holds the mouse nobody can press a button, so a
menu over a running level begins with `input.capture_mouse(false)`. The last frame stays until all models of the new scene are
there.

## Models that move

If you have a model with animations, a `.glb`, put it into the hero in place of
the capsule:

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

`play` changes to a clip by its name in the file and takes 200 milliseconds to go
over to it. The clip it has already goes on. To begin it again, write
`nodes.Model.animator.time = 0`. When a clip that doesn't loop is over, the engine calls `on_finished`. The
animator sits on `Model` here and the script on the entity above. That works:
if nothing beside the animator has an `on_finished`, the nearest entity above
that has one is told.

`on_animation_event` is for a moment in the middle of a clip. Such a moment gets its name in a list beside the model,
here `assets/models/dancer.clips.hor`, with its time in seconds from where the clip begins:

```text
let clips = {
    events: [{ clip: "Wave", name: "arm_up", time: 0.6 }],
};
```

A function can also wait for it, with `await nodes.Model.animator.animation_event("arm_up")`. That gives `false` if the
moment can't come any more, for example because another clip plays now.

A figure that walks needs a little more:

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

- `blend` is a second animation in step with the first, and `blend_weight` how much of it there is. This walk was
  made for 1.5 metres a second and the run for 4.5, so at 3 the guard does half of each. Both should begin with the
  same foot.
- `FootPlacement3D` puts each foot on the ground that is there, such as on the steps of a stair. It finds the feet by
  their usual names, and otherwise `left` and `right` say which bones they are.
- `look_at` turns a head, `ik_to` puts a hand somewhere, and `play_layer` plays an animation on a part of the body, such as
  a wave with one arm while walking.

## Somebody who falls

With a `Ragdoll3D` beside its animator a model goes limp when a script says so. Its bones become bodies that hang
together and fall over whatever is there, from the pose and at the speed they have:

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

- `state` of the figure is `falling` while it is limp and moves, `lying` once it has been still for a moment, `rising` while
  it gets up and `up` when it stands. `on_ragdoll` is called with each new one.
- The bones are found by the names that Mixamo, Blender and most other tools give them. Knees and elbows bend one way
  only, and hair, fingers and clothes go with what they hang on.
- The character of a limp figure doesn't walk and stands in nobody's way. It goes along on the ground below, so it gets up
  where it lies. A ray that hits a limp figure finds the entity with the `Ragdoll3D`.
- When `active` goes off, the figure gets up with `up_from_back` or `up_from_front`, whichever goes with the way it lies.
  The clip is turned the way the figure lies, and the character goes along with it, so no hand and no foot slides. As
  long as it is `rising` the character takes no steps of its own, whatever its script asks for. Then it is `up`, and the
  animation of the script takes over within `fade` seconds. Without such a clip it is `up` at once.
- `motor_strength` keeps some of the animation, such as 0.2 for somebody who falls with their arms up.
- `settle_strength` is how much somebody still holds themselves up at first, and `settle_time` how soon that is over. With 0 they drop
  at once.
- `brace_strength` is how hard somebody reaches for the ground with their arms while they fall, from 0 for not at all to 1.
- `buckle_strength` is how hard their knees and hips bend as they go down. With 0 somebody who is pushed over falls stiffly like
  a board, and with 1 their legs fold up so fast that the feet leave the ground.

## Somebody who finds their path

A `NavMeshAgent3D` takes a figure to a place, around walls and up stairs. The ground it can walk on comes from a
`NavMesh3D`, which stands once in the scene and covers all that lies in its box:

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

- `await me.agent.move_to(…)` gives `true` once the figure is there and `false` if it can't get there. A second `move_to`
  takes over from the first without a stop, so a figure that hunts somebody calls it in each `fixed_tick`.
- `me.agent.follow(scene.Round.path, repeat: true)` goes round and round on a `Path3D` whose `closed` is on, and to and fro
  on another one. Without `repeat` it ends once at the last point, and `await` gives `true`.
- `state` is `standing`, `moving` or `stuck`, and `on_navigation` is called with each new one.
- The agent sets the `velocity` of the `CharacterBody3D` beside it, and it adds the gravity while the figure is in the air.
  A script that adds gravity as well makes it fall twice as fast. For a jump it sets `velocity.y` once.
- Without a body the figure is moved over the ground. That costs less, but it runs into nothing and never falls.
- The paths change when a wall breaks, a door opens or water rises. A `NavMesh3D` that moves makes its ground again.
- `radius` and `height` of the `NavMesh3D` are those of the figures. Larger ones need a second `NavMesh3D`. With `avoidance`
  the agents of both go around each other.
- `await nav_mesh.path(from, to)` gives the path as a list of places, and `nav_mesh.nearest(position, within: 2)` the nearest
  place on the ground. Both give `null` where there is none. `nearest` gives it right after a scene begins too, since the
  ground isn't ready then.

## Somebody who walks by themselves

A `Locomotion3D` beside a `CharacterBody3D` picks the clips by itself. It sees how fast and where the body really moves,
turns the model, sets its feet, and keeps it upright when something pushes it:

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

It finds the clips by their usual names, such as `Walk` or `Run_Loop`. Where a model calls them otherwise, `walk_clip`,
`run_clip` and the others say it. A script that moves the body with `velocity` needs nothing else. It can also give
orders and wait for them:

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

- `walk_to`, `run_to`, `turn_to`, `face` and `look_at` take a place in the world or an entity, and follow an entity that
  moves. Without `within` a figure stops 0.1 m from a place and 1 m from somebody.
- An order gives `false` if something is in the way for a second, if the figure falls, if the entity goes, or if another
  order takes over.
- `await me.walk.animation_event("arm_up")` behind `me.walk.play("Wave")` waits for a moment of the clip that has a name,
  as the `animator` of the model does.
- `state` is `standing`, `moving`, `stumbling` or `down`, and `on_locomotion` is called when it changes.

## Things that move along a path

A `Path3D` is a curve through its `points`. A script asks it for the place that is so many metres from its start:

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

`position_at` stops at the ends of a path, and a `closed` one goes round and round. `distance_at(position)` is the way back: how
many metres from the start the nearest point of the path is.

## Pointing at things

Without `input.capture_mouse(true)` the pointer is free, for a game that is played from above. A ray from the camera
through the pointer finds what is under it:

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

`input.pointer()` counts from the middle of the viewport, and 1 is its upper edge. `me.camera.world_to_screen(place)` goes the
other way: it says where in the viewport a place is, such as for a name over a head.

## The lens and the colors

A camera in a scene has a lens. `focal_length` stands in for `fov` and counts in millimetres, as on a real one, and with
an `aperture` only that is sharp which lies at `focus_distance`:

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

A script can change all of it while the game runs, so the focus can go from one face to another:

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

The colors of the whole image stand in the group `grading` of the `Environment3D`, as in
`grading: { saturation: 0.9, contrast: 1.1 }`. `saturation` and `contrast` go around 1, `lift`, `gamma` and
`gain` change the dark, the middle and the bright parts in red, green and blue, and `lut` takes a `.cube` file from a
program for grading. The [reference](reference.md#environment3dgrading) has all of them.

## A scene that plays by itself

A cutscene is an `async func`. `cutscene.play` takes its task, and the player has no controls until it ends. This prefab stands
at a door, has a camera of its own and shows the door once:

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

- `show` goes over to a camera within the time of its `fade`. Without one it is a cut.
- When the scene ends, the controls, the camera and the bars at the top and at the bottom go back by themselves. That also holds if
  somebody skips it, if its task is stopped and if there is a mistake in it.
- Who presses the action of `skip` sees a black screen for a moment, in which the rest runs. So everybody stands where the
  scene would have left them, and the script needs no second ending.
- `await cutscene.play(…)` gives `true` if it played to its end. `cutscene.playing` tells other scripts that one is going on.
- Nothing can be saved while it plays. Save once `play` is over.

## Smoke, sparks and rain

A `ParticleEmitter3D` makes many small things that are born, fly and fade. The GPU counts and moves them, so
thousands of them cost the game nothing. A fire has one for its flames and one for its smoke:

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

Smoke and dust are lit by the sun, the lamps and the light probes. What glows by itself has `lit: 0`. Smoke with a `stretch`
becomes tongues that point where they fly, and that is what flames are. They hide what is behind them, so they stay orange
before a bright ground, where `blend_mode: additive` would make them pale. `softness` keeps
an edge from showing where a cloud touches the ground.

A script makes some at once with `burst`, and turns the rest on and off with `emitting`. With `burst_at_start: 40` the
entity brings them along when it appears:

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

Rain belongs to nobody in the scene. With `follows_camera: true` its place is counted from the camera, so the box it
falls from stays above whoever looks. With `collision: splashes` it ends on roofs and on the ground:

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

In Hex, the menu for new entities has presets: Fire, Smoke, Sparks and Dust under **Fire and Smoke**, Wind, Rain and
Snow under **Weather and Water**.

## Sky, fog and weather

One entity of the scene has an `Environment3D`, and everything about the air, the sky and the look of the scene is in it. Its
fields stand in groups, each in a block of its own:

| Group | What is in it |
| --- | --- |
| `sky` | What is behind everything and how bright it is |
| `gi` | Light that bounced off something, and light from everywhere |
| `fog` | How thick the fog is, how high it lies and what color it has |
| `wind` | How strong it is, where it blows to and how much it comes and goes |
| `weather` | Clouds, rain, snow and thunder |
| `exposure` | How bright the camera shows what it sees |
| `bloom` | The glow around bright things |
| `grading` | The look of the finished colors |

Trees, grass, smoke and light things all go with the wind, rain falls around whoever looks, and the ground under the open sky
gets dark and shiny and dries again:

```hor part=prefabs/sky.prefab.hor
prefab 3d
entity Sky {
    Environment3D environment {
        fog: { density: 0.02, height: 4 },
        wind: { strength: 0.4, direction: 30deg },
        weather: { rain: 0.3, clouds: 0.8, dry_time: 60 },
    },
}
```

A scene that uses this prefab changes one value by the way to it, and the others stay as they are:

```hor part=scenes/Shore.scene.hor
scene 3d
entity Sky : prefabs.sky {
    environment.wind.strength: 0.7,
    environment.fog.density: 0.05,
}
```

The `strength` of the wind and `rain`, `snow` and `clouds` go from 0 to 1, where a wind of 1 is a gale. Rain brings no clouds by
itself, so a shower needs both. `gusts: 0` makes the wind steady. A plant takes part when its `Mesh3D` says how it is built, as
in `wind: tree`, and smoke by the `wind` of its emitter. Bodies feel it by themselves, the lighter the more. `wind: 0`
on a `RigidBody3D` keeps one where it is, such as a crate that somebody has to push to a certain place.

In a script the one of the scene is called `environment`, with the same names. This one brings fog while somebody stands in a
hollow. A `tween` changes a value over time, and `let fog = environment.fog;` is a shorter way to several of them:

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

The weather doesn't change at once. `weather` says how it is now, and `weather.change` takes it somewhere else within a time.
This one lets it rain now and then, and waits until the shower is there:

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

`weather.wetness` says how wet the ground is and `weather.puddles` how full its puddles are, `weather.reaches(place)`
whether rain gets there or a roof is above, and `weather.wind_at(place)` which way the air goes and how fast. A windmill
turns by that:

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

`thunder: 1` in the scene brings lightning about every 5 seconds, and `weather.lightning(at: place)` calls it down where
you want it. High up, as at `vec3(0, 1000, -3000)`, it stays in the clouds and lights them from inside. Its thunder is heard
a second later for each 343 metres. Put `pipeline3d.soft_flashes = true` on a switch in
your settings: lightning then swells and fades softly, because quick flashes can harm people with epilepsy.
A script can call `lightning` as often as it likes, so keep it to three strikes in a second at most.

A lake is a box or a disc, and its entity stands in the middle of the surface:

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

A river or a brook flows along the `Path3D` beside it, from the first of its points to the last. The `points` are seen from
the entity:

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

`widths` are metres at the points, one after the other, and `width` counts for the rest. Where it is narrow it flows
faster. It takes along what floats, and after a long rain it stands up to `rise` metres higher. If its last point is at
a lake, it flows into that.

`speed` says how fast it flows, and `turbulence` how wild it is on its way: 1 is a usual brook, 0 a smooth sheet, and 3
is white water with high ripples that breaks on every small step of its bed. A script can change both while the game
runs, as in `me.water.turbulence = 2.5` after a storm. All that follows here holds for a lake and for a river.

The water of a lake fills all of its box, also inside the ground. So it may not reach into a cellar beside the lake. What falls in is
told by `on_water`, and so is somebody who walks in, a platform that is moved into the water, and somebody limp, once
for the whole body. From one lake into the next it is told twice, first that the one is over. What lies in the water
when the scene begins, or is spawned there, is told once at the start, with a `speed` of about 0 in still water. If the
water itself leaves the game, `began` is `false` and `touch.entity` is `null`. `water3d.at(place)` gives the water at a
place, or `null`:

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

## The hour of the day, and a storm that comes up

`time_of_day` gives a scene its hour, 18.5 for half past six in the evening. It then has a sun, a moon and stars that stand
where they belong, and a `DirectionalLight3D` doesn't shine beside them. `day_length` says how many seconds a whole day takes.
Without it the hour stays as it is:

```hor part=scenes/Evening.scene.hor
scene 3d
entity Sky : prefabs.sky {
    environment.time_of_day: 18.5,
    environment.day_length: 1200,
}
```

`environment.day_phase` is `night`, `dawn`, `day` or `dusk`, and `on_day_phase` is called when another one begins. So the lamps
of a street go on by themselves:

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

A file that ends in `.environment.hor` is a **preset**. It has the groups of an `Environment3D` and the hour, as far as they are
to change, and it can build on another preset:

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

This storm has the clouds of the rain, since it says nothing about them. A script calls a preset by the name of its file and
goes over to it in one line. Who sets one of its values on the way keeps that value:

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

One place can have an air of its own. An `EnvironmentVolume3D` takes fog, exposure, bloom and colors from a preset, and the
`Collider3D` beside it says where. `blend` is how many metres outside of it that begins:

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

## What things weigh

A `RigidBody3D` without a `mass` weighs what its size and its material make it. The material is the `surface` of its
collider, or a word in a name, such as `OldPlanks`. A solid cube of stone of one metre weighs two and a half tons, and
nobody pushes that. `hollow` says how much of it is air:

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

What nothing is known of weighs as much as wood. With `mass: 10` it is ten kilograms, whatever it is made of. An entity
goes back to what the engine works out with `null`, as in `body.mass: null` where its prefab has a number. `friction` works the
same way: ice is slippery and brick is not, unless a number says something else.

## Things that break

With a `Breakable3D` beside it a block or a model breaks when something hits it hard enough. This pane gives way when
somebody runs into it or a barrel falls on it:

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

It breaks where it is hit, and what nothing holds any more falls. `surface` says how: stone and brick break into lumps, wood
into boards and splinters, glass, clay and ice into shards. The chunks are bodies of their own, so they lie about and can be
kicked. They are cut while you work on the game and not when it breaks, and more `chunks` cost more. A wall that should bear
more gets a `strength` above 1. Bricks and stone look better with a texture as `interior`, for the surfaces inside.

`on_break` tells a script each time something came loose, and `physics3d.explode` makes an explosion. Both together are a
barrel of powder. The explosion of one breaks the next one, and that goes off a moment later:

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

`impact` says who hit it, where and how hard, and how many `chunks` came loose. The broken thing stays in the game, and
`destroy` takes its chunks away too. How much of it is gone says `me.breaks.broken`, from 0 for whole to 1. The largest part of
something with a `RigidBody3D` goes on as the thing itself, so ask whether it is more than 0.5 and not whether it is 1.
`me.breaks.shatter()` breaks all of it, also without an impact.

`impulse` is what a square metre right beside the explosion gets, in newton seconds, and at half the `radius` it is a quarter
of that. Glass gives way to a few hundred, brick to about a thousand and stone to more than that, so 6000 is a barrel that
nobody should stand beside.

## Steps that sound like the ground

`Footsteps3D` on whoever walks is all it takes. A step is heard each time a foot
of the model comes down, louder the faster it goes, and so is the landing after
a jump. Each `FootstepSound3D` beside it is for one kind of ground:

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

What is walked on says it with its `surface`, a field of `TerrainLayer3D`,
`Material3D`, `PrototypeBlock3D` and `Collider3D`. Left out it is found by a word
in a name, so a layer called `wet_gravel` and a bridge called `GravelBridge` sound
like gravel by themselves. Several sounds for the same ground take turns, and one
without a `surface` is for whatever no other is for.

A script can do the same by hand. What a ray hits tells what it is made of there,
also on a floor with a `Terrain3D` that is stone, gravel and grass in one piece:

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

Where nothing tells what it is, `surface` is `null`, and the step sounds like
stone. A bullet finds its sparks or splinters in the same way. Which layer of a
painted floor it is tells `hit.entity.ground?.under(hit.point)?.name`.

Next: [finding mistakes, and giving the game away](6-debug-and-publish.md).
