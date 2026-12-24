# 5. A small 3D game

A yard with a wall around it, three lamps to collect, a crate to push and a
door to open. It needs no pictures and no models: the engine has blocks to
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
    WorldEnvironment3D sky {
        fog_density: 0.01,
    },
}
entity Yard {
    entity Floor {
        at: (0, -0.1, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (120, 0.2, 120),
            material: "slate",
        },
    },
    entity WallLeft {
        at: (-10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallRight {
        at: (10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallBack {
        at: (0, 1.5, 10),
        layer: world,
        PrototypeBlock3D block {
            size: (20, 3, 0.4),
        },
    },
}
entity Hero: prefabs.hero {
    at: (0, 0.05, 7),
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
    at: (0, 0, 0),
    tag: player,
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
        at: (0, 0.9, 0),
        PrototypeBlock3D block {
            shape: capsule,
            size: (0.6, 1.8, 0.6),
            material: "orange",
            collide: false,
        },
    },
    entity Pivot {
        at: (0, 1.6, 0),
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
    @range(1, 12) speed: f32 = 4.5,
    @range(0, 4) jump_height: f32 = 1.2,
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
    at: (0, 0, 0),
    tag: lamp,
    OmniLight3D light {
        color: 0xffc060,
        range: 6,
    },
    PrototypeBlock3D ball {
        shape: sphere,
        size: (0.4, 0.4, 0.4),
        material: "orange",
        collide: false,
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
behaviour Lamp() for prefabs.lamp {
    var time: f32 = 0;
    var start: vec3 = vec3(0, 0, 0);

    on ready { this.start = me.at; }

    on fixed_tick(dt) {
        this.time += dt;
        me.at = this.start + vec3(0, 0.15 * sin(this.time * 2), 0);
    }

    func on_contact(contact) {
        if !contact.began || contact.entity.tag != player { return; }
        contact.entity.hero.lamps += 1;
        destroy(me);
    }
}
```

`contact.entity` is the other one, and `hero` is the script on it, which counts.
Three lamps get into the scene [further down](#the-whole-yard). To see one now,
write `entity LampA: prefabs.lamp { at: (-6, 1, 4) }` at the end of the scene.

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
            me.at -= vec3(0, 3.0 / 90, 0);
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
        let from = me.at + vec3(0, 1, 0);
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
    at: (0, 0, 0),
    tag: player,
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
        at: (0, 0.9, 0),
        PrototypeBlock3D block {
            shape: capsule,
            size: (0.6, 1.8, 0.6),
            material: "orange",
            collide: false,
        },
    },
    entity Pivot {
        at: (0, 1.6, 0),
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
    WorldEnvironment3D sky {
        fog_density: 0.01,
    },
    CanvasLayer hud {
        layout: "layouts/hud.layout.hor",
    },
}
entity Yard {
    entity Floor {
        at: (0, -0.1, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (120, 0.2, 120),
            material: "slate",
        },
    },
    entity WallLeft {
        at: (-10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallRight {
        at: (10, 1.5, 0),
        layer: world,
        PrototypeBlock3D block {
            size: (0.4, 3, 20),
        },
    },
    entity WallBack {
        at: (0, 1.5, 10),
        layer: world,
        PrototypeBlock3D block {
            size: (20, 3, 0.4),
        },
    },
    entity FrontLeft {
        at: (-5.5, 1.5, -10),
        layer: world,
        PrototypeBlock3D block {
            size: (9, 3, 0.4),
        },
    },
    entity FrontRight {
        at: (5.5, 1.5, -10),
        layer: world,
        PrototypeBlock3D block {
            size: (9, 3, 0.4),
        },
    },
}
entity Door {
    at: (0, 1.5, -10),
    layer: world,
    PrototypeBlock3D block {
        size: (2, 3, 0.3),
        material: "blue",
        collide: false,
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
    at: (3, 0.6, 2),
    PrototypeBlock3D block {
        material: "red",
        collide: false,
    },
    RigidBody3D body {
        mass: 10,
    },
    Collider3D hull {},
}
entity LampA: prefabs.lamp {
    at: (-6, 1, 4),
}
entity LampB: prefabs.lamp {
    at: (6, 1, 0),
}
entity LampC: prefabs.lamp {
    at: (-5, 1, -6),
}
entity Hero: prefabs.hero {
    at: (0, 0.05, 7),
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
menu over a running level begins with `input.capture_mouse(false)`. The old picture stays until all models of the new scene are
there.

## Models that move

If you have a model with animations, a `.glb`, put it into the hero in place of
the capsule:

```hor part=prefabs/dancer.prefab.hor
prefab 3d
entity Dancer {
    at: (0, 0, 0),
    CharacterBody3D body {},
    Dancer dancer {},
    entity Model {
        NaniteMesh3D mesh {
            asset: "models/dancer.glb",
        },
        Animator3D animator {
            clip: "Idle",
        },
    },
}
```

```hor part=scripts/Dancer.hor
namespace Lamps;

behaviour Dancer() for prefabs.dancer {
    on fixed_tick(dt) {
        if input.pressed(interact) {
            nodes.Model.animator.loop = false;
            nodes.Model.animator.play("Wave", 0.2);
        }
    }

    func on_finished(clip: text) {
        nodes.Model.animator.loop = true;
        nodes.Model.animator.play("Idle", 0.2);
    }
}
```

`play` starts a clip by its name in the file and takes 0.2 seconds to go over to
it. When a clip that doesn't loop is over, the engine calls `on_finished`. The
animator sits on `Model` here and the script on the entity above. That works:
if nothing beside the animator has an `on_finished`, the nearest entity above
that has one is told.

## Steps that sound like the ground

A floor with a `Ground3D` can be stone, gravel and grass in one piece. Its
`under` tells which layer lies at a place, by the name of the `GroundLayer3D`:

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

        let hit = physics3d.raycast(me.at + vec3(0, 0.3, 0), vec3(0, -1, 0), 1, world);
        if hit == null { return; }
        let layer = hit.entity.ground?.under(hit.point)?.name ?? "";
        me.step.audio = layer == "gravel" ? "sounds/gravel.ogg" : "sounds/stone.ogg";
        me.step.pitch = random.float(0.9, 1.1);
        me.step.play();
    }
}
```

What was hit has a `ground` only if it is such a floor, and `under` gives `null`
for a moment at the start, until the painted picture is read. `?.` and `??` take
care of both, and the step sounds like stone then.

Next: [finding mistakes, and giving the game away](6-debug-and-publish.md).
