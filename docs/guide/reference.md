# What the engine gives a script

## Actions

Scripts ask for them with `input.axis`, `input.held` and `input.pressed`. The
engine has keys and buttons of a gamepad for these. A `project.hor` can give them
others and can have more of its own, in the same form:

```hor
project {
    // …
    actions: {
        open_map: [M, Pad.Y],
        zoom: { minus: [Q], plus: [E] },
    },
}
```

| Action | Keys |
| --- | --- |
| `move_x`, `steer` | `{ minus: [A, Left, Pad.LeftStickLeft, Pad.DPadLeft], plus: [D, Right, Pad.LeftStickRight, Pad.DPadRight] }` |
| `move_y` | `{ minus: [S, Down, Pad.LeftStickDown, Pad.DPadDown], plus: [W, Up, Pad.LeftStickUp, Pad.DPadUp] }` |
| `look_x`, `look_y` | The mouse and the right stick, in 3D |
| `pointer_x`, `pointer_y` | Where the pointer is. `input.pointer()` has both |
| `jump` | `[Space, W, Up, Z, K, Pad.A]`, in 3D `[Space, Pad.A]` |
| `sprint` | `[ShiftLeft, ShiftRight, Pad.LeftStick]`, in 3D |
| `run` | `[ShiftLeft, ShiftRight, X, J, Pad.B]` |
| `crouch` | `[ControlLeft, C, Pad.B]`, in 3D |
| `dash` | `[Space, ShiftLeft, ShiftRight, Pad.B]` |
| `fire`, `shoot` | `[J, Z, ControlLeft, Mouse.Left, Pad.X, Pad.RightTrigger]` |
| `attack` | `[J, Z, K, X, Mouse.Left, Pad.X]` |
| `interact` | `[E, Enter, F, Mouse.Right, Pad.Y]` |
| `throttle`, `accelerate` | `[W, Up, Pad.RightTrigger]` |
| `brake` | `[S, Down, Pad.LeftTrigger]` |
| `turbo` | `[Space, ShiftLeft, ShiftRight, Z, X, Pad.A]` |
| `toggle_view` | `[V, Pad.RightStick]`, in 3D |
| `sunset_toggle` | `[Tab, T]` |
| `render_toggle` | `[P]` |
| `quit` | `[Escape, Pad.Back]` |

- Any key of a list is enough, and what the project writes takes the place of all
  the keys the engine has for that action.
- Keys are named by where they are on an American keyboard: `A` to `Z`, `Number0`
  to `Number9`, `F1` to `F25`, `Space`, `Enter`, `Tab`, `Escape`, `Left`, `Right`,
  `Up`, `Down`, `ShiftLeft`, `ControlLeft`, `AltLeft` and so on.
- `Mouse.Left`, `Mouse.Right`, `Mouse.Middle`, `Mouse.Button4` and
  `Mouse.Button5` are the buttons of a mouse.
- `Pad.A`, `Pad.B`, `Pad.X`, `Pad.Y`, `Pad.Start`, `Pad.Back`, `Pad.LeftBumper`,
  `Pad.DPadUp`, `Pad.LeftTrigger`, `Pad.LeftStickUp` and so on are those of a
  gamepad, as an Xbox has them. For a trigger or a stick `input.axis` says how far
  it is pushed, and `input.held` is true from the middle on. `Pad.LeftStick` is the
  left stick pressed down like a button.

## What the engine calls

| In a behaviour | When |
| --- | --- |
| `on ready` | Once, when the entity is in the game |
| `on fixed_tick(dt)` | In every step of the game, sixty times a second unless the scene says otherwise |
| `on tick(dt)` | As often as `on fixed_tick`, after the physics and the animations. For what follows them, such as a camera |
| `on enable`, `on disable` | When the entity or the behaviour is switched on or off |
| `on destroy` | Before it leaves the game, also when the scene changes |
| `on quit` | Before the game ends, for all of them together at most a second |
| `on reload(old)` | After its script was changed in the running game. `old` has the values from before |
| `on change health(old)` | Each time that its variable `health` has got another value. `old` is the one from before. A class can have it too |

<!-- What follows is written by a test from the table that the checker and the editor use. -->

## 2D: scenes and prefabs

### The `settings` of a scene

| | Type | Without it | |
| --- | --- | --- | --- |
| `gravity` | vec2 | `(0, -980)` | What pulls bodies, in units a second in every second. `(0, 0)` for a game seen from above. |
| `clear` | color | `0x000000` | The color behind everything, as red, green and blue. |
| `tick_rate` | int | `60` | How often the game is worked out in a second, whatever the screen does. |

### What an entity has besides its components

| | Type | Without it | |
| --- | --- | --- | --- |
| `position` | vec2 | `(0, 0)` | Where it is, relative to its parent. X goes to the right and Y goes up. |
| `size` | vec2 | `(1, 1)` | Width and height, in world units. A sprite is this big. |
| `rotation` | angle | `0deg` | Counter-clockwise, such as `90deg`. |
| `scale` | vec2 | `(1, 1)` | Makes it and everything below it bigger or smaller. |
| `origin` | center, bottom, top, left, right, bottom_left, bottom_right, top_left, top_right | `center` | Which point of it is at its `position`. |
| `z_offset` | float | `0` | Draws it later than others of its layer and order the higher it is. |
| `inherit_parent` | bool | `true` | Whether it moves along with the entity it is in. |
| `layer` | layer | `default` | One of the `layers` of `project.hor`. It decides what is drawn first and what collides. |
| `tags` | tags | `[]` | Some of the `tags` of `project.hor`, by which scripts tell what it is. |
| `enabled` | bool | `true` | Whether it and everything below it takes part in the game. |
| `locked` | bool | `false` | Whether it is kept from being changed in the editor's view. |
| `spatial` | none | `none` | `none` for an entity without a place in the world, such as one that only runs a script. |

## 2D: names in a script

### `me`

The entity this behaviour is on.

| | Type | |
| --- | --- | --- |
| `position` | vec2 | Where it is, relative to its parent. Y goes up. |
| `world_position` | vec2 | Where it is in the world. |
| `rotation` | angle | Counter-clockwise, such as `90deg`. |
| `scale` | vec2 | Makes it and everything below it bigger or smaller. |
| `enabled` | bool | Whether it and everything below it takes part in the game. |
| `name` | text | What the document calls it. |
| `tags` | tags | Only to read. Its `tags` of `project.hor`. `player in other.tags` asks for one. |
| `id` | int | Only to read. A number no other entity has. |
| `pose` | Pose | Its place, rotation and scale in one. |

### `nodes`

The entities below `me`, by names that are there once. `me.Hand.Hat` is the way to one.

### `scene`

The entities at the top of the scene, by name.

### `world`

Everything that is there, to look for entities by their tag.

| | Type | |
| --- | --- | --- |
| `query(tag: tag): list<Entity>` |  | Every entity with this tag. |
| `all(kind: component): list` |  | Every component of this kind that a script declares, as in `world.all(SpawnPoint)`. The `entity` of each is what it is on. |

### `prefabs`

The project's prefabs, by name.

### `scenes`

The project's scenes, by name, for `change_scene`.

### `layers`

The project's layers.

### `tags`

The project's tags.

### `actions`

The project's input actions.

### `input`

What the player presses.

| | Type | |
| --- | --- | --- |
| `axis(action: action): float` |  | From -1 to 1. |
| `held(action: action): bool` |  | Whether it is held. |
| `pressed(action: action): bool` |  | Whether it went down in this tick. |
| `rumble(strength: float, time: duration)` |  | Shakes the gamepad of the player, as in `input.rumble(0.5, time: 200ms)`. `strength` goes from 0 to 1. |
| `next_button(): text?` |  | Waits for the next key or button, as in `let button = await input.next_button();`. It is spelled as in `actions` of `project.hor`, and `null` if the player pressed Escape. The game doesn't take notice of it otherwise. With `try await input.next_button() within 5s else null` it waits no longer than that. |
| `rebind(action: action, button: text?, way?: choice)` |  | Gives an action another key, or another button of the gamepad if that is what `button` names. Another action that had it loses it. `null` changes nothing. `way` is for an action with two, such as `zoom`, and is `plus` without it. |
| `reset(action: action)` |  | Gives an action the keys back that the project says. |
| `buttons_of(action: action, way?: choice): list<text>` |  | The keys and buttons an action has now, spelled as in `project.hor`. |
| `press(action: action, value?: float)` |  | Holds an action from the next tick on, as a player would, until `input.release` lets go of it. Of an axis `value` says how far, as in `input.press(move_x, -1)`, and without it that is 1. Only a test in a scene can do that. |
| `release(action: action)` |  | Lets go of an action that `input.press` holds. Only a test in a scene can do that. |
| `pointer(): vec2` |  | Where the pointer is in the viewport: `(0, 0)` is the middle, 1 up is the upper edge, and to the right counts in the same unit. `screen_to_world` of a `Camera2D` says where that is in the world. |

### `cutscene`

Scenes that play by themselves, while the player looks on.

| | Type | |
| --- | --- | --- |
| `play(task: Task, skip?: action, letterbox?: bool, controls?: bool): Task<bool>` |  | Takes the controls from the player while the task of an `async func` goes on, as in `cutscene.play(this.crossing(), skip: confirm)`. The controls, the camera and the bars of a `letterbox` go back when it ends, however it ends. With `controls: true` the player keeps them. The action of `skip` runs the rest at once behind a black screen, so that everybody stands where it would have left them, and so does `stop()`. `await` gives `true` when it played to its end, and `false` when it was skipped or its `task` broke off. |
| `playing` | bool | Only to read. Whether one plays now. A second `play` is a mistake as long as it does, and so is `save`. |

### `debug`

Draws over the game while you work on it, for one tick or as long as `time` says. A published game leaves these lines out.

| | Type | |
| --- | --- | --- |
| `line(from: vec2, to: vec2, color?: color, time?: duration)` |  | Draws a line between two places of the world. |
| `arrow(from: vec2, to: vec2, color?: color, time?: duration)` |  | Draws an arrow, such as `debug.arrow(me.position, me.position + me.body.velocity)`. |
| `circle(at: vec2, radius: float, color?: color, time?: duration)` |  | Draws the edge of a circle. |
| `box(at: vec2, size: vec2, color?: color, time?: duration)` |  | Draws the edge of a box. `at` is its middle. |
| `text(at: vec2, text: dynamic, color?: color, time?: duration)` |  | Writes a value beside something, such as `debug.text(me.position, this.speed)`. |

### `physics2d`

Questions to the physics world.

| | Type | |
| --- | --- | --- |
| `raycast(from: vec2, direction: vec2, distance: float, layer?: layers): Hit2D?` |  | The first thing a ray hits. The answer is the world as the last physics step left it. |
| `overlap(at: vec2, radius: float, layer?: layers): list<Entity>` |  | Everything that a circle touches. |

### `pipeline`

How the scene is lit and drawn, its `RenderPipeline2D`.

### `Pose`

| | Type | |
| --- | --- | --- |
| `position` | vec2 | Where it is, relative to its parent. Y goes up. |
| `rotation` | angle | Counter-clockwise, such as `90deg`. |
| `scale` | vec2 | Makes it and everything below it bigger or smaller. |

### `Hit2D`

What a ray hit.

| | Type | |
| --- | --- | --- |
| `point` | vec2 | Only to read. Where it was hit, in the world. |
| `normal` | vec2 | Only to read. Away from the surface, of length 1. |
| `distance` | float | Only to read. Units from the start. |
| `entity` | Entity | Only to read. What was hit. |

### `HitInfo2D`

What `on_hit` is told.

| | Type | |
| --- | --- | --- |
| `damage` | int | Only to read. What the `Hitbox2D` has as its `damage`. |
| `knockback` | vec2 | Only to read. Which way and how hard it pushes. |
| `source` | Entity? | Only to read. Who hits. `null` if it has left the game. |

### Functions of a behaviour that the engine calls

| | Type | |
| --- | --- | --- |
| `on_hit(hit: HitInfo2D)` |  | Called with each hit the entity takes. The hit has `damage`, `knockback` and `source`. |
| `on_finished(clip: text)` |  | Called once when an animation with `loop` off reaches its end, with its name. The `Animator2D` is on this entity or on one below it. |
| `on_pressed(name: text)` |  | Called when somebody presses a button of a layout over the scene. `name` is what the button has as its `on_pressed`. Every behaviour of the scene that has this function is told. |
| `on_changed(name: text, value: dynamic)` |  | Called when somebody changes a part of a layout over the scene, such as a slider, a switch or a list. `name` is what the part has as its `on_changed`, and `value` the number, the text, or whether it is on. |

## 2D: components

### `Sprite2D`

An image. Its size is the `size` of the entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `asset` | asset | `""` | The image, a file such as `assets/sprites/coin.png`. |
| `sprite_name` | text | `""` | Which image of a sprite sheet it shows. |
| `smooth` | bool | `false` | Whether it is smoothed when it is drawn bigger. Pixel art wants `false`. |
| `tint` | color | `0xffffff` | Multiplied into the image. |
| `sorting_layer` | layer | `0` | Layers are drawn from the lowest to the highest. A name from `layers` of `project.hor` or its number. |
| `order_in_layer` | int | `0` | Which is drawn first within a layer, the lowest. |
| `y_sort` | bool | `false` | Within a layer and order, what stands lower on the screen is drawn later. |
| `flip_x` | bool | `false` | Mirrors it left to right. |
| `flip_y` | bool | `false` | Mirrors it top to bottom. |
| `visible` | bool | `true` | Whether it is drawn. |
| `tiled` | bool | `false` | Repeats the image at its own size over the size of the entity, which would stretch it otherwise. |
| `blend_mode` | alpha, additive, multiply, premultiplied, replace | `alpha` | How it is put over what is behind it. |
| `nine_slice_border` | vec4 | `(0, 0, 0, 0)` | Left, top, right and bottom in pixels of the image. The corners keep their size when it is stretched. |
| `cast_shadows` | bool | `false` | Whether it stops light. |
| `shadow_footprint` | float | `1` | How much of it stops light, from its bottom edge up. `1` is all of it. |
| `flash_lights` | bool | `false` | Whether a flash of the sprite gives off light too. |
| `normal_map` | asset | `""` | A normal map, green up. |
| `orm_map` | asset | `""` | A map with occlusion in red, roughness in green and metal in blue. |
| `emissive_map` | asset | `""` | A map of the light the image gives off. |
| `roughness` | float | `1` | `0` is a mirror and `1` is chalk. Multiplied with the green of the ORM map. |
| `metallic` | float | `0` | How much of it is bare metal. Multiplied with the blue of the ORM map. |
| `normal_strength` | float | `1` | How far the normals of the normal map lean. `1` is as they were drawn. |
| `emissive` | color | `0x000000` | The color of the light the whole sprite gives off. `0xffffff` is its own colors. |
| `emissive_strength` | float | `1` | How bright that light is, up to `1`, and the one of `emissive_map`, up to `4`. |

### `Animator2D`

Plays the animations of the sheet or the Aseprite file that the `Sprite2D` beside it shows.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `clip` | text | `""` | The animation, by its name in the file. Without one it is that of the image the sprite shows, if it has several frames. Setting it changes the animation at once. |
| `speed` | float | `1` | `2` plays twice as fast. |
| `loop` | bool | `true` | Begins again at its end. Off, it keeps the last frame and `on_finished` is called. |
| `playing` | bool | `true` | Off, it holds the frame it is at. |
| `time` | float | | Seconds since the animation began. Setting it jumps there, and `0` begins again. |
| `play(clip: text)` |  | | Changes to an animation. The one it has already goes on, so a script may say this in each tick. |
| `stop()` |  | | Holds the frame it is at. `playing = true` goes on from there. |

### `Text2D`

A text in the world.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `text` | text | `""` | What it says. |
| `font` | asset | `""` | The file of a font. Without one it is the font of the engine. |
| `scale` | float | `1` | The size as a multiple of 16 units. `size` says the same directly. |
| `size` | float | `16` | Height of the letters in world units. |
| `color` | color | `0xffffff` | Red, green and blue, such as `0xff8a30`. |
| `alignment` | left, center, right | `center` | Which part of the text is at the entity. |
| `sorting_layer` | layer | `0` | Layers are drawn from the lowest to the highest. A name from `layers` of `project.hor` or its number. |
| `order_in_layer` | int | `0` | Which is drawn first within a layer, the lowest. |
| `offset` | vec2 | `(0, 0)` | Moves the text along the axes of the entity. Y goes up. |

### `CharacterBody2D`

A body that a script moves and that stops at walls and floors.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `velocity` | vec2 | | In units a second. |
| `size` | vec2 | `(1, 1)` | Width and height of the body. |
| `top_down` | bool | `false` | Seen from above: it moves in all directions and nothing pulls it down. |
| `mass` | float | `1` | How heavy it is, next to other bodies. |
| `max_speed` | float | `90` | How fast it runs, in units a second. |
| `acceleration` | float | `620` | How quickly it gets to its speed. |
| `deceleration` | float | `760` | How quickly it stops. |
| `jump_speed` | float | `215` | How fast it leaves the floor. |
| `gravity_scale` | float | `1` | How much of the gravity of the scene pulls it. |
| `on_floor(): bool` |  | | Whether it stands on something. |
| `on_wall(): bool` |  | | Whether it touches something beside it. |

### `RigidBody2D`

A body that the physics move.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `mass` | float | `1` | Nothing can push a body without a mass. |
| `restitution` | float | `0.3` | How much it bounces. `1` keeps all of its speed. |
| `linear_damping` | float | `0` | How much the air slows it down. |
| `gravity_scale` | float | `1` | How much of the gravity of the scene pulls it. |
| `max_fall_speed` | float | `0` | It never falls faster than this. `0` is no limit. |
| `friction` | float | `0` | How much it slows down along what it touches. |
| `kind` | static, dynamic, kinematic | `dynamic` | `static` never moves, `dynamic` is moved by the physics and `kinematic` by a script. |
| `box_size` | vec2 | `(0, 0)` | Width and height of a box it collides with. `(0, 0)` is none, for a body with colliders of its own. |
| `offset` | vec2 | `(0, 0)` | Where the body is, seen from the entity. |
| `character_contacts` | bool | `false` | Stops exactly at what it meets, as characters do. |
| `continuous` | bool | `false` | For small fast things, which would pass through a wall between two steps. |
| `ignore_one_way` | bool | `false` | Whether one way platforms let it through. |
| `collision_group` | int | `0` | Bodies with the same number do not collide. `0` is no group. |
| `layer` | layers | `[1]` | The layers it is in. A name from `layers`, a list of names, or a number whose bits are the layers. |
| `mask` | layers | `all` | The layers it collides with. A name from `layers`, a list of names, or a number whose bits are the layers. |
| `fixtures` | list | | Only to read. The shapes it collides with. |
| `apply_impulse(impulse: vec2)` |  | | Gives a dynamic body an impulse. One with twice the `mass` gets half the speed from it. |

### `Collider2D`

What others run into, or a sensor that notices them.

| | Type | Without it | |
| --- | --- | --- | --- |
| `shape` | box, circle | `box` | A box stays upright. |
| `offset` | vec2 | `(0, 0)` | Where its middle is, seen from the entity. |
| `size` | vec2 | `(1, 1)` | Width and height. |
| `sensor` | bool | `false` | Notices what touches it and lets it through. |
| `one_way` | bool | `false` | Can be passed from below and stood on from above. |
| `tag` | text | `""` | A name of its own, to tell the colliders of an entity apart. |
| `enabled` | bool | `true` | Whether it takes part in the game. |

### `Hitbox2D`

Hurts what it touches: the blade, the fist, the spikes.

| | Type | Without it | |
| --- | --- | --- | --- |
| `shape` | box, circle | `box` | A box stays upright. |
| `rect` | vec4 | `(-0.5, -0.5, 1, 1)` | x, y, width and height, in place of `offset` and `size`. |
| `offset` | vec2 | `(0, 0)` | Where its middle is, seen from the entity. |
| `size` | vec2 | `(1, 1)` | Width and height. A circle takes the smaller of the two. |
| `layer` | layers | `[1]` | The layers it is in. A name from `layers`, a list of names, or a number whose bits are the layers. |
| `mask` | layers | `all` | The layers it hits. A name from `layers`, a list of names, or a number whose bits are the layers. |
| `active` | bool | `true` | Whether it is armed right now. |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `damage` | int | `0` | What a hit costs. |
| `knockback` | vec2 | `(0, 0)` | How a hit pushes the other away. |
| `one_shot` | bool | `false` | Whether it is over after the first hit. |
| `on_hit` | event | |  |

### `Hurtbox2D`

Where something can be hurt by a `Hitbox2D`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `shape` | box, circle | `box` | A box stays upright. |
| `rect` | vec4 | `(-0.5, -0.5, 1, 1)` | x, y, width and height, in place of `offset` and `size`. |
| `offset` | vec2 | `(0, 0)` | Where its middle is, seen from the entity. |
| `size` | vec2 | `(1, 1)` | Width and height. A circle takes the smaller of the two. |
| `layer` | layers | `[1]` | The layers it is in. A name from `layers`, a list of names, or a number whose bits are the layers. |
| `mask` | layers | `all` | The layers that can hurt it. A name from `layers`, a list of names, or a number whose bits are the layers. |
| `active` | bool | `true` | Whether it can be hit right now. |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `on_hurt` | event | |  |

### `Camera2D`

What the player sees.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `active` | bool | `true` | Whether the scene is seen through it. |
| `position` | vec2 | `(0, 0)` | The middle of the viewport in the world. Without it the camera starts at its entity. |
| `follow` | text | `""` | The name of the entity it follows. Without one a script moves it, or nothing does. |
| `offset` | vec2 | `(0, 0)` | How far it stays away from what it follows. |
| `zoom` | float | `1` | Part of the view that is shown. `0.5` shows half of it, twice as big. |
| `rotation` | angle | `0deg` | Counter-clockwise, such as `90deg`. |
| `viewport` | vec2 | `(1280, 720)` | How much of the world is seen at a zoom of 1, in units. |
| `world_bounds` | vec4 | `(0, 0, 0, 0)` | x, y, width and height of the part of the world it never leaves. `(0, 0, 0, 0)` is no limit. |
| `pixel_snap` | float | `0` | Rounds the position to steps of this many units. `0` is off. |
| `damping` | float | `8` | How quickly it catches up with what it follows. `0` is at once, and else more is quicker. |
| `deadzone` | vec2 | `(0, 0)` | How far what it follows can move before it comes along. |
| `pixel_snap_anchor` | vec2 | `(0, 0)` | Where the steps of `pixel_snap` start. |
| `lookahead` | vec2 | `(0, 0)` | How far it looks ahead of something that moves. |
| `shake_frequency` | float | `28` | How quick a shake goes to and fro. |
| `shake(strength: float, time: duration)` |  | | Shakes the view by up to `strength` units, less and less until `time` is over, as in `me.view.shake(4, time: 300ms)`. |
| `show(fade?: duration, ease?: choice): Task<bool>` |  | | Shows the game through this camera, and switches off the one that was `active`. With a `fade` the view goes over from there within that time, as in `scene.Door.eye.show(fade: 800ms)`, and without one it is a cut. `await` gives `true` once it is there, or `false` if another camera was shown before that. |
| `world_to_screen(place: vec2): vec2?` |  | | Where a place in the world is in the viewport: `(0, 0)` is the middle and 1 up is the upper edge, as `input.pointer()` has it. `null` if nothing is seen through this camera. |
| `screen_to_world(point: vec2): vec2?` |  | | Where a point of the viewport is in the world, in the same numbers, as in `me.view.screen_to_world(input.pointer())`. |

### `Tilemap2D`

A map made in Tiled.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `asset` | asset | `""` | The `.tmx` file. |
| `origin` | vec2 | `(0, 0)` | Moves the map, seen from the entity. |
| `opacity` | float | `1` | `0` is clear. |
| `snap_parallax` | bool | `false` | Moves layers with parallax by whole units only. |
| `parallax_origin` | vec2 | | Only to read.  |
| `sorting_layer` | layer | `-1` | Layers are drawn from the lowest to the highest. A name from `layers` of `project.hor` or its number. |
| `order_in_layer` | int | `0` | Which is drawn first within a layer, the lowest. |
| `foreground_layer` | layer | `1` | The sorting layer of the tiles that are in front. |
| `collision` | bool | `false` | Whether the tiles are walls and floors. |
| `cast_shadows` | bool | `true` | Whether the tiles stop light. |
| `silhouette_shadows` | bool | `true` | Shadows follow the image of a tile and not its square. |
| `emit_lights` | bool | `true` | Whether the lamps of the map are lit. |
| `animation_speed` | float | `1` | `2` plays animated tiles twice as fast. |
| `geometry_occlusion` | bool | | Only to read.  |
| `geometry_occlusion_reach` | float | | Only to read.  |
| `geometry_occlusion_strength` | float | | Only to read.  |

### `Light2D`

A lamp.

| | Type | Without it | |
| --- | --- | --- | --- |
| `type` | point, spot, directional | `point` | `point` shines in all directions, `spot` in a cone and `directional` everywhere from one side, like the sun. |
| `offset` | vec2 | `(0, 0)` | Where the lamp is, seen from the entity. |
| `range` | float | `128` | How far it shines, in units. |
| `intensity` | float | `1` | How bright it is. |
| `direction` | angle | `-90deg` | Where a spot or a sun shines. `0deg` is to the right and `-90deg` down. |
| `outer_angle` | angle | `45deg` | From the axis of the cone of a spot to its edge, as with a `SpotLight3D`. With `45deg` the cone is `90deg` wide. |
| `cone_softness` | float | `0.5` | How much of the edge of the cone fades, from `0` to `1`. |
| `shadow_distance` | float | `400` | How long the shadows of a sun are at most, in units. |
| `height` | float | `48` | How high it hangs over the scene. Low lamps bring out a normal map. |
| `softness` | float | `0` | How big the lamp itself is. The edges of its shadows get softer with it. |
| `bounce` | float | `1` | How much of its light goes on from what it falls on, when the scene is path traced. |
| `glow` | float | `0` | Light in the air around it. |
| `flicker` | float | `0` | How much it flickers, like a flame. |
| `falloff` | float | `2` | How steeply it gets darker towards its range. |
| `sprite_shadow` | float | `1` | How dark the shadows of sprites are, from `0` to `1`. |
| `enabled` | bool | `true` | Whether it is lit. |
| `cast_shadows` | bool | `true` | Whether things throw shadows in its light. |
| `color` | color | `0xffffff` | Red, green and blue, such as `0xff8a30`. |

### `ParticleEmitter2D`

Sparks, smoke, rain: many small things that are born here and fade.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `emitting` | bool | `true` | Whether it makes particles by its rate. `burst` does not depend on it. |
| `rate` | float | `0` | How many are born in a second. With `0` it only makes what `burst` asks for. |
| `burst_at_start` | int | `0` | How many it makes at once when its entity appears. |
| `lifetime` | float | `2.5` | How many seconds each lives. |
| `speed` | float | `32` | In units a second. |
| `spread` | angle | `360deg` | How wide they spread around `direction`. `360deg` is all around. |
| `direction` | vec2 | `(0, 1)` | Where they fly. |
| `gravity` | vec2 | `(0, 0)` | What pulls them, in units a second in every second. |
| `particle_size` | float | `1` | Half the width of each, in units. |
| `max_particles` | int | `1024` | How many there can be at once. |
| `asset` | asset | `""` | An image for each. Without one they are dots. |
| `visible` | bool | `true` | Whether they are drawn. |
| `steady` | bool | `false` | Gives all of them the same speed. |
| `space` | world, local | `world` | In `world` they stay behind when the entity moves, in `local` they come along. |
| `stretch` | float | `0` | Draws them longer the faster they are, by this many seconds of their way. |
| `max_stretch` | float | `32` | How long `stretch` makes them at most, in units. |
| `start_color` | color | `0xffffff` | When they are born. |
| `end_color` | color | `0xffffff` | When they fade. |
| `start_emissive_strength` | float | `0` | How much light they give off when they are born. |
| `end_emissive_strength` | float | `0` | How much light they give off when they fade. |
| `lights` | bool | `true` | Whether particles that give off light shine on what is around them. |
| `sorting_layer` | layer | `0` | Layers are drawn from the lowest to the highest. A name from `layers` of `project.hor` or its number. |
| `order_in_layer` | int | `0` | Which is drawn first within a layer, the lowest. |
| `blend_mode` | alpha, additive, multiply, premultiplied, replace | `alpha` | How they are put over what is behind them. `additive` is good for fire and sparks. |
| `seed` | int | `24301` | The same number gives the same particles. |
| `burst(count: int)` |  | | Makes so many particles at once, whatever the `rate` is and also while `emitting` is off. |

### `AudioSource2D`

A sound with a place.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `audio` | asset | `""` | The sound, a file such as `assets/audio/jump.wav`. |
| `bus` | music, effects, interface | `effects` | Which of the volume settings of the player it follows. |
| `volume` | float | `1` | `0` is silent. |
| `pitch` | float | `1` | `2` is an octave higher and twice as fast. |
| `loop` | bool | `false` | Starts again when it is over. |
| `autoplay` | bool | `false` | Starts with the scene. |
| `spatialize` | bool | `true` | Gets quieter with the distance and comes from its side. Music wants `false`. |
| `min_distance` | float | `64` | Closer than this it is as loud as it gets, in units. |
| `max_distance` | float | `800` | Farther than this it is silent. |
| `pan_spread` | float | `400` | How far beside the listener it comes from one side only. |
| `rolloff` | linear, logarithmic | `linear` | How it gets quieter between the two distances. |
| `play()` |  | | Starts the sound. |
| `stop()` |  | | Stops the sound. |

### `AudioListener2D`

The ears of the player.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |

### `SpawnPoint2D`

Where somebody starts.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `slot` | int | `0` | Who starts here. Player one is `0`. |
| `facing` | int | `0` | `1` is to the right, `-1` to the left and `0` is up to the game. |
| `active` | bool | `true` | Whether it is used. |

### `RenderPipeline2D`

How the scene is lit and drawn. The first enabled one counts.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `preset` | unlit, direct, pbr, pathtraced, cinematic | `pbr` | Sets the lighting, the shadows, the rays, the bloom and the film curve in one. What is written after it wins. |
| `lighting_mode` | unlit, direct, pbr, pathtraced | `pbr` | `unlit` draws sprites as they are, `direct` adds lamps and shadows, `pbr` the maps of the sprites and `pathtraced` light that bounces. |
| `ambient` | color | `0xffffff` | The light that is everywhere. |
| `ambient_intensity` | float | `0.25` | How bright `ambient` is. |
| `shadows` | bool | `true` | Whether anything casts shadows. |
| `shadow_softness` | float | `0` | Makes every lamp bigger for its shadows, in units. |
| `gi_rays` | int | `4` | Rays that leave a point when it is path traced: 4, 16 or 64. |
| `gi_bounces` | int | `4` | How often traced light is thrown back. |
| `gi_intensity` | float | `1` | How much the traced light counts. |
| `gi_scale` | float | `0.5` | The resolution of the traced light, as a share of the viewport, from `0.1` to `1`. Smaller is quicker. |
| `bloom` | bool | `false` | Lets bright things glow. |
| `bloom_intensity` | float | `0.35` | How strong the glow is. |
| `bloom_threshold` | float | `0.8` | How bright something has to be to glow. |
| `tonemap` | none, reinhard, aces, agx | `none` | The film curve that brings bright light onto the screen. |
| `exposure` | float | `1` | What all light is multiplied by. |
| `set_preset(name: choice): bool` |  | | Sets the lighting, the shadows, the rays, the bloom and the film curve in one. `false` for a name nobody knows. |
| `is_preset(name: choice): bool` |  | | Whether this preset is the one that was set last. |
| `set_lighting_mode(mode: choice)` |  | | The same as setting `lighting_mode`. |
| `set_pathtracing(enabled: bool, rays: int, bounces: int)` |  | | Switches between `pathtraced` and `pbr`, and sets `gi_rays` and `gi_bounces`. |
| `set_shadows(enabled: bool, softness: float)` |  | | Sets `shadows` and `shadow_softness`. |
| `set_ambient(color: color, intensity: float)` |  | | Sets `ambient` and `ambient_intensity`. |
| `set_bloom(enabled: bool, intensity: float, threshold: float)` |  | | Sets `bloom`, `bloom_intensity` and `bloom_threshold`. |
| `set_tonemap(name: choice)` |  | | The same as setting `tonemap`. |
| `set_exposure(exposure: float)` |  | | The same as setting `exposure`. |

### `CanvasLayer`

A layout drawn over the game, such as a HUD.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `layout` | asset | `""` | The layout, a file such as `layouts/hud.layout.hor`. |
| `order` | int | `0` | A higher one is drawn over a lower one. |
| `visible` | bool | `true` | Whether it is drawn. |
| `menu` | bool | `false` | Whether the arrows, Enter, Space and the gamepad are for it and not for the game while it is visible. |

## 3D: scenes and prefabs

### The `settings` of a scene

| | Type | Without it | |
| --- | --- | --- | --- |
| `gravity` | vec3 | `(0, -9.81, 0)` | What pulls bodies, in metres a second in every second. |
| `clear` | color | `0x000000` | The color behind everything, as red, green and blue. |
| `tick_rate` | int | `60` | How often the game is worked out in a second, whatever the screen does. |

### What an entity has besides its components

| | Type | Without it | |
| --- | --- | --- | --- |
| `position` | vec3 | `(0, 0, 0)` | Where it is, relative to its parent, in metres. Y goes up and -Z is forward. |
| `rotation` | vec3 | `(0, 0, 0)` | Three plain numbers: pitch, yaw and roll in degrees. |
| `scale` | vec3 | `(1, 1, 1)` | Makes it and everything below it bigger or smaller. |
| `layer` | layer | `default` | One of the `layers` of `project.hor`. It decides what is drawn first and what collides. |
| `tags` | tags | `[]` | Some of the `tags` of `project.hor`, by which scripts tell what it is. |
| `enabled` | bool | `true` | Whether it and everything below it takes part in the game. |
| `locked` | bool | `false` | Whether it is kept from being changed in the editor's view. |
| `spatial` | none | `none` | `none` for an entity without a place in the world, such as one that only runs a script. |

## 3D: names in a script

### `me`

The entity this behaviour is on.

| | Type | |
| --- | --- | --- |
| `position` | vec3 | Where it is, relative to its parent. Short for `transform.position`. |
| `world_position` | vec3 | Where it is in the world. |
| `rotation` | vec3 | Three numbers: pitch, yaw and roll in degrees. Short for `transform.rotation`. To turn it by an angle, use `transform.orientation`. |
| `scale` | vec3 | Short for `transform.scale`. |
| `transform` | Transform3D | Its pose, relative to its parent. |
| `pose` | Pose3D | The pose under the names that 2D scripts use. |
| `enabled` | bool | Whether it and everything below it takes part in the game. |
| `name` | text | Only to read.  |
| `tags` | tags | Only to read. Its tags. `player in other.tags` asks for one. |
| `id` | int | Only to read.  |

### `nodes`

The entities below `me`, by names that are there once. `me.Hand.Hat` is the way to one.

### `scene`

The entities at the top of the scene, by name.

### `world`

Everything in the scene.

| | Type | |
| --- | --- | --- |
| `query(tag: tag): list<Entity>` |  | Every entity with this tag. |
| `all(kind: component): list` |  | Every component of this kind that a script declares, as in `world.all(SpawnPoint)`. The `entity` of each is what it is on. |

### `prefabs`

The project's prefabs, by name.

### `environments`

The project's presets for the environment, by name, for `environment.blend_to`.

### `scenes`

The project's scenes, by name, for `change_scene`.

### `layers`

The project's layers.

### `tags`

The project's tags.

### `actions`

The project's input actions.

### `input`

What the player presses.

| | Type | |
| --- | --- | --- |
| `axis(action: action): float` |  | From -1 to 1. `look_x` and `look_y` are the mouse's way since the last tick, in pixels. |
| `held(action: action): bool` |  | Whether it is held. |
| `pressed(action: action): bool` |  | Whether it went down in this tick. |
| `rumble(strength: float, time: duration)` |  | Shakes the gamepad of the player, as in `input.rumble(0.5, time: 200ms)`. `strength` goes from 0 to 1. |
| `next_button(): text?` |  | Waits for the next key or button, as in `let button = await input.next_button();`. It is spelled as in `actions` of `project.hor`, and `null` if the player pressed Escape. The game doesn't take notice of it otherwise. With `try await input.next_button() within 5s else null` it waits no longer than that. |
| `rebind(action: action, button: text?, way?: choice)` |  | Gives an action another key, or another button of the gamepad if that is what `button` names. Another action that had it loses it. `null` changes nothing. `way` is for an action with two, such as `zoom`, and is `plus` without it. |
| `reset(action: action)` |  | Gives an action the keys back that the project says. |
| `buttons_of(action: action, way?: choice): list<text>` |  | The keys and buttons an action has now, spelled as in `project.hor`. |
| `press(action: action, value?: float)` |  | Holds an action from the next tick on, as a player would, until `input.release` lets go of it. Of an axis `value` says how far, as in `input.press(move_x, -1)`, and without it that is 1. Only a test in a scene can do that. |
| `release(action: action)` |  | Lets go of an action that `input.press` holds. Only a test in a scene can do that. |
| `pointer(): vec2` |  | Where the pointer is in the viewport: `(0, 0)` is the middle, 1 up is the upper edge, and to the right counts in the same unit. The middle while the game holds the mouse. |
| `capture_mouse(on: bool)` |  | Locks and hides the pointer. |

### `cutscene`

Scenes that play by themselves, while the player looks on.

| | Type | |
| --- | --- | --- |
| `play(task: Task, skip?: action, letterbox?: bool, controls?: bool): Task<bool>` |  | Takes the controls from the player while the task of an `async func` goes on, as in `cutscene.play(this.crossing(), skip: confirm)`. The controls, the camera and the bars of a `letterbox` go back when it ends, however it ends. With `controls: true` the player keeps them. The action of `skip` runs the rest at once behind a black screen, so that everybody stands where it would have left them, and so does `stop()`. `await` gives `true` when it played to its end, and `false` when it was skipped or its `task` broke off. |
| `playing` | bool | Only to read. Whether one plays now. A second `play` is a mistake as long as it does, and so is `save`. |

### `physics3d`

Questions to the physics world, and explosions.

| | Type | |
| --- | --- | --- |
| `raycast(from: vec3, direction: vec3, distance: float, layer?: layers): Hit3D?` |  | The first thing a ray hits. The answer is the world as the last physics step left it. |
| `sweep_capsule(from: vec3, direction: vec3, distance: float, radius: float, height: float, layer?: layers): Hit3D?` |  | The first thing an upright capsule hits on its way. |
| `sweep_sphere(from: vec3, direction: vec3, distance: float, radius: float, layer?: layers): Hit3D?` |  | The first thing a sphere hits on its way. |
| `overlap(at: vec3, radius: float, layer?: layers): list<Entity>` |  | Everything a sphere touches. |
| `explode(at: vec3, radius: float, impulse: float)` |  | An explosion. It pushes every body within the radius and breaks what has a `Breakable3D`. `impulse` is what a square metre right beside it gets, in newton seconds, and it gets less with the distance. So a wall gets more than a can. |

### `pipeline3d`

How the scene is rendered.

| | Type | |
| --- | --- | --- |
| `soft_flashes` | bool | Whether lightning swells and fades softly instead of flashing. Quick flashes can harm people with epilepsy, so let the player choose it. |
| `debug_view` | lit, clusters, culling, triangles, lod, overdraw, normals, roughness_metallic, lighting | What is rendered. |
| `set_preset(name: choice): bool` |  |  |

### `environment`

The `Environment3D` of the scene: sky, light, fog, wind, weather and how the camera shows it all, as in `environment.fog.density = 0.02;`.

It has what an [`Environment3D`](#environment3d) has.

### `weather`

The weather of the scene as it is now. The groups `weather` and `wind` of the `Environment3D` say where it is going.

| | Type | |
| --- | --- | --- |
| `wind` | float | How strong the wind is now, from 0 for none to 1 for a gale. Set, it is there at once, as all that can be set here. |
| `wind_direction` | angle | Where the wind blows to now, around the y axis. |
| `gusts` | float | How much the wind comes and goes, from 0 for a steady one to 1. |
| `rain` | float | How much it rains now, from 0 to 1. |
| `snow` | float | How much it snows now, from 0 to 1. |
| `clouds` | float | How much of the sky clouds cover now, from 0 to 1. |
| `temperature` | float | Degrees Celsius. |
| `fog` | float | How thick the mist over the whole land is now, from 0 for none to 1. |
| `thunder` | float | How much lightning comes by itself now, from 0 for none to 1. |
| `dry_time` | float | Seconds after which soaked ground is dry again. |
| `wetness` | float | Only to read. How wet the ground under the open sky is, from 0 for dry to 1 for soaked. |
| `puddles` | float | Only to read. How full the puddles are, from 0 to 1. They fill and dry more slowly than the ground gets wet and dry. |
| `snow_depth` | float | Only to read. Metres of snow that lie on the ground. |
| `change(wind?: float, wind_direction?: angle, gusts?: float, rain?: float, snow?: float, clouds?: float, temperature?: float, fog?: float, thunder?: float, time?: duration): Task<bool>` |  | Goes over into another weather, as in `weather.change(rain: 0.8, clouds: 1, time: 20s)`. What isn't named stays as it is. It begins at once, and without `time` it is there at once. `await` waits for it and gives `true` when the weather got there, or `false` when something else changed one of its values. |
| `lightning(at?: vec3)` |  | Lightning strikes at this place, or somewhere around the camera without one. A place as high as the clouds, about 1000 metres up, has it stay in them and light them from inside. Its thunder comes later, by a second for each 343 metres. A player who wants soft flashes sees it swell and fade instead, see `pipeline3d.soft_flashes`. |
| `wind_at(place: vec3): vec3` |  | The wind at a place in the world, in metres a second, with the gust that is there. It knows no walls: in a house it is the same. |
| `reaches(place: vec3): bool` |  | Whether the open sky is right above a place, so that rain and snow reach it. What moves doesn't count as a roof. It costs a ray. |

### `water3d`

Questions to the lakes, pools and rivers of the scene.

| | Type | |
| --- | --- | --- |
| `at(place: vec3): WaterAt?` |  | The water at a place in the world, or `null` if none is there. A place above a lake isn't in it. |
| `surface_height(place: vec3): float?` |  | How high the surface stands above or below a place, waves included, as the `y` of the world. Of the water the place is in, or else of the next one below. `null` if there is none. |

### `Transform3D`

| | Type | |
| --- | --- | --- |
| `position` | vec3 | Where it is, relative to its parent. |
| `rotation` | vec3 | Three numbers: pitch, yaw and roll in degrees. To turn it by an angle, use `orientation`. |
| `orientation` | quat | The same rotation as a quaternion, which angles go into, as in `quat.axis_angle(vec3(0, 1, 0), 90deg)`. |
| `scale` | vec3 |  |
| `forward` | vec3 | Only to read. Its -Z, of length 1. |
| `right` | vec3 | Only to read. Its X, of length 1. |
| `up` | vec3 | Only to read. Its Y, of length 1. |
| `matrix` | mat4 | Only to read. Position, rotation and scale in one. |

### `Pose3D`

| | Type | |
| --- | --- | --- |
| `position` | vec3 |  |
| `rotation` | vec3 |  |
| `scale` | vec3 |  |

### `Hit3D`

What a ray or a sweep hit.

| | Type | |
| --- | --- | --- |
| `point` | vec3 | Only to read. Where it was hit, in the world. |
| `normal` | vec3 | Only to read. Away from the surface, of length 1. |
| `distance` | float | Only to read. Metres from the start. |
| `entity` | Entity | Only to read. What was hit. |
| `surface` | stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | Only to read. What it is made of there, such as `metal`. `null` if nothing tells. |

### `Ray3D`

What `screen_to_ray` of a `Camera3D` gives.

| | Type | |
| --- | --- | --- |
| `from` | vec3 | Only to read. Where it begins, in the world. |
| `direction` | vec3 | Only to read. Which way it goes, of length 1. |

### `GroundUnder`

What lies at a place of a ground.

| | Type | |
| --- | --- | --- |
| `name` | text | Only to read. The name of the `TerrainLayer3D` that there is most of. Empty where the base has none. |
| `paint` | base, red, green, blue | Only to read. The `paint` of that layer. |
| `weight` | float | Only to read. How much of it there is, up to 1. |
| `surface` | stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | Only to read. What that layer is made of, such as `gravel`. `null` if nothing tells. |

### `Contact3D`

What `on_contact` is told.

| | Type | |
| --- | --- | --- |
| `entity` | Entity | Only to read. The other one. `null` if they let go because it left the game. |
| `began` | bool | Only to read. Whether they touch from now on. Off when they let go. |
| `sensor` | bool | Only to read. Whether one of the two only notices the other. |
| `point` | vec3 | Only to read. Where they touch, in the world. |
| `normal` | vec3 | Only to read. Away from the other one, of length 1. |
| `surface` | stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | Only to read. What the other one is made of there, such as `metal`. `null` if nothing tells. |

### `WaterAt`

What `at` of `water3d` gives.

| | Type | |
| --- | --- | --- |
| `depth` | float | Only to read. Metres from the place up to the surface. |
| `entity` | Entity | Only to read. The one with the `Water3D` or the `River3D`. |

### `WaterTouch3D`

What `on_water` is told.

| | Type | |
| --- | --- | --- |
| `entity` | Entity | Only to read. The one with the `Water3D` or the `River3D`. `null` if they are apart because it left the game. |
| `began` | bool | Only to read. Whether it got into the water. Off when it is out again. |
| `point` | vec3 | Only to read. Where, in the world. |
| `speed` | float | Only to read. Metres a second at which it met the surface, up or down, before the water slowed it. |

### `Impact3D`

What `on_break` is told.

| | Type | |
| --- | --- | --- |
| `entity` | Entity | Only to read. Who hit it. `null` for an explosion and for `shatter`. |
| `point` | vec3 | Only to read. Where, in the world. |
| `impulse` | float | Only to read. How hard, in newton seconds. 0 for what falls later because nothing holds it any more. |
| `chunks` | int | Only to read. How many chunks came loose. |

### Functions of a behaviour that the engine calls

| | Type | |
| --- | --- | --- |
| `on_contact(contact: Contact3D)` |  | Called when something touches the entity and when it lets go. The contact has `entity`, the other one, `began`, `sensor`, `point`, `normal` and `surface`. |
| `on_water(touch: WaterTouch3D)` |  | Called when the entity gets into water and when it is out again, not for each wave. It doesn't matter whether it falls, walks or is moved there. The touch has `entity`, the water, `began`, `point` and `speed`. |
| `on_break(impact: Impact3D)` |  | Called when a part of it came loose, for something with a `Breakable3D`. That can happen again and again until nothing is left. The impact has `entity`, who hit it, `point`, `impulse` and `chunks`. |
| `on_finished(clip: text)` |  | Called once when an animation with `loop` off reaches its end, with its name. The `Animator3D` is on this entity or on one below it. |
| `on_animation_event(name: text)` |  | Called each time an animation comes past a moment that has a name in the list beside the model, `events` of `figure.clips.hor`. The `Animator3D` is on this entity or on one below it. |
| `on_ragdoll(state: choice)` |  | Called when the figure does something else, with the new `state` of its `Ragdoll3D`: `falling`, `lying`, `rising` or `up`. That is on this entity or on one below it. Without a clip for getting up it is told `up` at once. |
| `on_navigation(state: choice)` |  | Called when a `NavMeshAgent3D` does something else, with its new `state`: `standing`, `moving` or `stuck`. That is on this entity or on one below it. |
| `on_locomotion(state: choice)` |  | Called when a `Locomotion3D` does something else, with its new `state`: `standing`, `moving`, `stumbling` or `down`. That is on this entity or on one below it. |
| `on_day_phase(phase: choice)` |  | Called on every entity when another part of the day begins in an environment with a `time_of_day`: `night`, `dawn`, `day` or `dusk`. `environment.day_phase` is the one it is now. |
| `on_pressed(name: text)` |  | Called when somebody presses a button of a layout over the scene. `name` is what the button has as its `on_pressed`. Every behaviour of the scene that has this function is told. |
| `on_changed(name: text, value: dynamic)` |  | Called when somebody changes a part of a layout over the scene, such as a slider, a switch or a list. `name` is what the part has as its `on_changed`, and `value` the number, the text, or whether it is on. |

## 3D: components

### `Mesh3D`

A mesh from a `.glb`, `.gltf` or `.obj`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `asset` | asset | `""` | The file of the mesh. |
| `cast_shadows` | bool | `true` | Whether it casts shadows. |
| `visible` | bool | `true` | Whether it is drawn. |
| `lod_bias` | float | `0` | In powers of two: 1 allows twice the error, -1 half of it. |
| `tint` | color | `0xffffff` | Multiplied into the color of its materials. |
| `wind` | none, grass, bush, tree | `none` | How it moves in the `wind` of the `Environment3D`: like blades from the ground up, like a bush, or like a tree with a stiff trunk. Its y axis has to point up. Nothing moves while the wind has a `strength` of 0. |
| `sway` | float | `1` | How far `wind` moves it, from 0 for not at all to 4. 1 is usual, 2 twice as far. |

### `Animator3D`

Plays the animations of the model in the mesh beside it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `clip` | text | `""` | The animation, by its name in the file of the model. One that isn't there leaves the model at rest. Setting it changes the animation at once. |
| `speed` | float | `1` | 1 is as it was made, 2 is twice as fast, below 0 goes backwards. |
| `loop` | bool | `true` | Begins again at its end. Off, it keeps the last pose and `on_finished` is called. |
| `playing` | bool | `true` | Off, it holds the pose it has. |
| `time` | float | | Seconds since the animation began. Setting it jumps there, and `0` begins again. |
| `play(clip: text, fade?: duration, sync?: bool)` |  | | Changes to an animation. The one it has already goes on, so a script may say this in each tick. Another one takes over within `fade`, or at once without it. With `sync` it goes on where the one before is in its round, as from a walk to a run. |
| `stop()` |  | | Holds the pose it has. `playing = true` goes on from there. |
| `animation_event(name: text): Task<bool>` |  | | Waits until an animation comes past an event of this name, as in `await guard.animator.animation_event("arm_up")`. An event is a moment of a clip that has a name in the list beside the model, `figure.clips.hor` for `figure.glb`. `await` gives `false` if none can come any more, because another animation has taken over or the entity is gone. |
| `blend` | text | `""` | A second animation that is mixed into the first and keeps step with it, such as a run into a walk. Both should begin with the same foot. `play` empties it. |
| `blend_weight` | float | `0` | How much of `blend` there is, from 0 to 1. |
| `root_motion` | bool | `false` | For an animation that walks away from where it began: keeps the model at its entity, and `root_motion_delta` says how far it went. |
| `root_motion_delta` | vec3 | | Only to read. Metres that the animation went over the ground in the last tick, seen from its entity. Only with `root_motion`. |
| `play_layer(bone: text, clip: text, fade?: duration, loop?: bool)` |  | | Plays an animation on one bone and everything that hangs on it, over what the rest does, such as a wave while walking. One that doesn't `loop` ends by itself, and `on_finished` is called. |
| `stop_layer(bone: text, fade?: duration)` |  | | Ends within `fade` what `play_layer` began. |
| `rotate_bone(bone: text, by: quat)` |  | | Turns a bone beside what the animation does, about the axes of the model: X to its right, Y up. It stays so until another `rotate_bone` or `release_bone`. |
| `look_at(bone: text, place: vec3, weight?: float)` |  | | Turns a bone, such as a head, to a place in the world, as far as a neck goes. `weight` is how much, up to 1. Call it again when the place moves. |
| `ik_to(bone: text, place: vec3, ik_weight?: float)` |  | | Holds a bone, such as a hand, at a place in the world. The two bones above it bend for that. Call it again when the place moves. |
| `release_bone(bone: text)` |  | | Ends `rotate_bone`, `look_at` and `ik_to` of a bone, within a moment. |

### `FootPlacement3D`

Puts the feet of the animated model beside it on the ground that is there: each on its own step of a stair, and flat on a slope. It also takes the jerk out of the steps of a `CharacterBody3D` above it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `left` | text | `""` | The bone of the left ankle, by its name in the file of the model. Without one it is looked for by the usual names, such as `LeftFoot` or `foot_l`. |
| `right` | text | `""` | The bone of the right ankle. |
| `max_offset` | float | `0.4` | Metres above and below its own height in which it looks for the ground. |
| `speed` | float | `15` | How fast a foot finds its height. Half of it takes twice as long. |
| `slope_weight` | float | `1` | How much a foot is laid on a slope, from 0 to 1. |
| `layer` | layers | `all` | The layers of the colliders it stands on. |

### `Ragdoll3D`

Lets the model beside it go limp and fall, with the bones it has. It goes on from the pose and the speed of the `Animator3D`. A `CharacterBody3D` on it or above it goes along on the ground.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `active` | bool | `false` | Whether it falls or lies. Off, the animation takes over again from the way it lies. |
| `fade` | float | `0.4` | Seconds in which the animation takes over. |
| `up_from_back` | text | `""` | The clip with which it gets up after it lay on its back. In its first frame the figure lies on its back, and it is planted where the figure lies. Without one the animation takes over at once. |
| `up_from_front` | text | `""` | The same for one that lay on its belly. |
| `mass` | float | `70` | Kilograms of all of it. |
| `motor_strength` | float | `0` | How hard it tries to keep the pose of its animation while it falls, from 0 for limp to 1 for stiff. |
| `settle_strength` | float | `0.25` | How hard it holds the pose it had when it went limp, from 0 to 1. Its muscles give way within `settle_time` seconds, so that it goes down at its knees and hips instead of dropping like a sack. |
| `settle_time` | float | `0.5` | Seconds in which its muscles give way. |
| `brace_strength` | float | `0.2` | How hard it reaches for the ground with its arms while it falls, from 0 for not at all to 1. |
| `buckle_strength` | float | `0.2` | How hard its knees and hips bend when it goes limp while it stands. With 0 somebody who is pushed over falls stiffly like a board, and with 1 their legs fold up so fast that the feet leave the ground. |
| `damping` | float | `8` | How quickly its joints stop turning. With less of it the arms and legs fly about. |
| `max_angular_velocity` | float | `10` | How fast a limb turns at most when it goes limp, in radians a second. The clip may have moved it faster. |
| `friction` | float | `0.6` | How much it holds on to what it lies on. 0 slides like on ice. |
| `layer` | layers | `[1]` | The layers its parts are on while it is limp. |
| `mask` | layers | `all` | The layers its parts touch. |
| `state` | up, falling, lying, rising | | Only to read. What it does. `up` moves by its animation. `falling` is limp, and `lying` once it has been still for a moment. `rising` gets up with one of its two clips, and the character goes along with that clip and takes no steps of its own. |
| `face_up` | bool | | Only to read. Whether it is limp with its front to the sky, for the animation with which it gets up. |
| `apply_impulse(impulse: vec3, at?: vec3)` |  | | Gives it an impulse, at a point in the world such as where a shot hit, or in its middle. All of it goes along, and the parts near that point most. It counts only while it is limp. |

### `Locomotion3D`

Walks a figure: it picks the clips that go with how fast its `CharacterBody3D` really moves and where, turns the model, keeps it on its feet when something pushes it, and carries out orders such as `walk_to`. It stands beside the `CharacterBody3D`, with the model on the same entity or below it. A script that sets the `velocity` of the body needs nothing else.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `idle_clip` | text | `""` | The clip for standing. Empty takes one with a usual name, such as `Idle` or `Idle_Loop`, as for all of these. How fast and which way a clip goes is seen from its feet. |
| `walk_clip` | text | `""` | The clip for walking ahead. |
| `run_clip` | text | `""` | The clip for running. |
| `sprint_clip` | text | `""` | The clip for running as fast as it can. |
| `walk_back_clip` | text | `""` | The clip for walking backwards. Without one the clip for walking ahead is played backwards. |
| `step_left_clip` | text | `""` | The clip for walking to the left while looking ahead. Without one the legs turn into the way and the trunk stays. |
| `step_right_clip` | text | `""` | The clip for walking to the right while looking ahead. |
| `crouch_clip` | text | `""` | The clip for standing crouched. |
| `crouch_walk_clip` | text | `""` | The clip for walking crouched. |
| `jump_clip` | text | `""` | The clip for going up in the air. |
| `fall_clip` | text | `""` | The clip for coming down again. |
| `walk_speed` | float | `1.5` | Metres a second at which `walk_to` goes. |
| `run_speed` | float | `4.5` | Metres a second at which `run_to` goes. |
| `acceleration` | float | `10` | How quickly it gets faster and slower on such a way, in metres a second for each second. |
| `turn_speed` | angle | `540deg` | How far it turns in a second at most to where it goes or looks. With `0deg` a script turns it. |
| `balance` | float | `0.5` | How sure-footed it is when something pushes it, from 0 for somebody who falls as soon as a step is needed, to 1. |
| `can_trip` | bool | `false` | Whether it trips over loose things in its way. It sees the edge of a kerb and steps over it, unless it sprints, or runs and has just turned or looks elsewhere. Never on stairs and slopes. |
| `crouching` | bool | `false` | Whether it stands and walks crouched. |
| `state` | standing, moving, stumbling, down | | Only to read. What it does. `standing` may turn on the spot. `moving` is on its way or in the air, whether an order, a script or a push does that. `stumbling` takes steps against falling over, or runs on bent over after it has tripped. `down` lies or gets up, and the `state` of its `Ragdoll3D` says which. Whether an order still goes on is told by `running` of its task. |
| `walk_to(place: place, facing?: place, within?: float): Task<bool>` |  | | Goes straight to a place in the world or to an entity, also to one that moves, until it is at most `within` metres away. Without that it is 0.1, or 1 from somebody with a `CharacterBody3D`. It looks at `facing` on its way, or where it goes, also when that entity has left the game. `await` gives `true` once it is there, or `false` if something is in the way for a second, it falls, the entity that it goes to leaves the game, or another order takes over. |
| `run_to(place: place, facing?: place, within?: float): Task<bool>` |  | | The same at `run_speed`. |
| `turn_to(place: place, time?: duration): Task<bool>` |  | | Turns on the spot to a place in the world or to an entity, with steps. `time` says how long it takes. |
| `play(clip: text, fade?: duration): Task<bool>` |  | | Plays a clip of the model once, and changes to it within `fade`. `await` waits for its end. |
| `animation_event(name: text): Task<bool>` |  | | Waits until the model it walks with comes past an event of this name, as in `await guard.animation_event("arm_up")` after `guard.play("Shout")`. It is the `animation_event` of the `Animator3D` there, which also says when it gives `false`. |
| `stumble(toward: place, strength?: float): Task<bool>` |  | | Loses its balance toward a place and catches itself with a few steps. Only the direction to the place counts. With a `strength` of 1 it only just does, and with 0 it hardly has to step. 0.5 without it. |
| `trip(toward?: place): Task<bool>` |  | | Catches a foot on nothing. Somebody who walks catches themselves with a few steps, one who runs goes on bent over, and one who stands does it toward a place, or ahead. |
| `fall(): Task<bool>` |  | | Falls over, if its model has a `Ragdoll3D`. `await` waits until it lies there. |
| `get_up(): Task<bool>` |  | | Gets up again. `await` waits until it stands. |
| `stop()` |  | | Ends the order it has, and stands. |
| `face(place?: place)` |  | | Keeps the body turned to a place or an entity from now on, also while it goes somewhere else. Without one it looks where it goes again. |
| `look_at(place?: place)` |  | | The same with the head alone, as far as a neck can. At an entity that has a head it looks into the face. |
| `apply_impulse(impulse: vec3, at?: vec3)` |  | | Pushes it, in newton seconds, at a place in the world or at its chest. The limbs there give way, and it sways, takes a few steps, or falls if its model has a `Ragdoll3D`. How much it bears goes by `balance` and the `mass` of the `Ragdoll3D`. |

### `BoneAttachment3D`

Lets its entity follow a bone of the model on an entity above it, as a hat follows the head.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `bone` | text | `""` | The bone, by its name in the file of the model. Without one of that name the entity stays where it is. |

### `PrototypeBlock3D`

A block of the prototype kit. A shape ignores the fields it has no use for.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `shape` | box, sphere, cylinder, capsule, wedge, linear_stairs, curved_stairs, archway, doorway_wall, window_wall, hollow_room, corridor, pillar | `box` |  |
| `size` | vec3 | `(1, 1, 1)` | Metres along X, Y and Z. |
| `material` | text | `"putty"` | `slate`, `putty`, `orange`, `red`, `blue` or `glass`. |
| `collision` | bool | `true` | Whether it gets a static collider. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | What it is made of: how a step on it sounds, how it looks in the rain. `auto` goes by a word in the names of its material, its tag and its entity. |
| `steps` | int | `8` | Of stairs. |
| `open_below` | bool | `false` | Stairs with room below, so a flight can stand over another. Without it they are solid to the ground. |
| `sides` | int | `32` | Of everything round. |
| `thickness` | float | `0.3` | Of the walls of an archway, room or corridor, and the height of a pillar's base and capital. |
| `opening` | vec4 | `(0, 0, 1, 2)` | x, y, width and height of a hole, from the middle of the wall's bottom edge. |
| `opening_back` | vec4 | `(0, 0, 0, 0)` | The same in the back wall of a room. None without a width. |
| `opening_left` | vec4 | `(0, 0, 0, 0)` | In its left wall. |
| `opening_right` | vec4 | `(0, 0, 0, 0)` | In its right wall. |
| `opening_floor` | vec4 | `(0, 0, 0, 0)` | In its floor. x counts from the middle, and y from the front wall to the back. |
| `opening_ceiling` | vec4 | `(0, 0, 0, 0)` | In its ceiling, measured as in the floor. |
| `angle` | angle | `90deg` | How far curved stairs turn. |
| `radius` | float | `1` | Inner radius of curved stairs. |
| `csg` | none, subtract, union | `none` | What it does to the blocks it overlaps. |

### `Material3D`

Replaces a material of the mesh beside it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `slot` | text | `""` | Name of the slot to replace. Empty for the first. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | What it stands for: weight, grip, the sound of a step on it and how it looks in the rain go by that. `auto` goes by a word in a name. |
| `base_color` | color | `0xffffff` | The color of the surface, of a metal the color of its reflections. |
| `metallic` | float | `0` | 0 for paint, wood or stone, 1 for bare metal. |
| `roughness` | float | `0.6` | 0 is a mirror, 1 is chalk. |
| `emissive` | color | `0x000000` | The color of the light it gives off by itself. |
| `emissive_strength` | float | `1` | How bright that light is. Within 30 cm of a lit lamp it counts as the lamp's shade: it looks bright, but only the lamp lights the room. |
| `normal_strength` | float | `1` | How deep the bumps of `normal_map` look. 0 is flat. |
| `occlusion` | float | `1` | How much the occlusion of `orm_map` darkens. 0 is not at all. |
| `clearcoat` | float | `0` | A clear layer on top, as on the paint of a car, from 0 to 1. |
| `clearcoat_roughness` | float | `0` | How rough that layer is. |
| `opacity` | float | `1` | 0 can not be seen, 1 is solid. |
| `ior` | float | `1.5` | Index of refraction. |
| `translucency` | float | `0` | Of leaves, paper and cloth: how much of the light behind comes through. |
| `alpha_cutout` | float | `0` | 0 for no alpha test. |
| `two_sided` | bool | `false` | Whether it is seen from behind as well. |
| `unlit` | bool | `false` | Whether it shows its color without light or shadow. |
| `uv_scale` | vec2 | `(1, 1)` | How often the textures repeat across it. |
| `triplanar` | bool | `false` | Whether the textures are laid on from three sides, so that a mesh needs no UVs. |
| `model_maps` | bool | `false` | Whether the textures of the model stay where this has none of its own. Only the textures: all numbers are the ones here, so leaves still need their `alpha_cutout` and `two_sided`. |
| `base_color_map` | asset | `""` | A texture with the color, multiplied with `base_color`. |
| `normal_map` | asset | `""` | A texture with the bumps of the surface. |
| `orm_map` | asset | `""` | Occlusion in red, roughness in green, metallic in blue. |
| `emissive_map` | asset | `""` | A texture with the light it gives off, multiplied with `emissive`. |

### `Terrain3D`

Ground of up to four materials, each a `TerrainLayer3D` of the same entity. Where two meet the higher one wins, so that sand and grass fill the joints between stones first. It lies over the mesh beside it, or it is terrain of its own that is sculpted, see `heights`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `slot` | text | `""` | Name of the slot of the model that gets the ground. Empty for the first one. |
| `mask` | asset | `""` | Texture that says where each layer lies: red, green and blue for the layers of these names, and black for the base. To the right is along x, and down is along z. |
| `size` | vec2 | `(20, 20)` | Metres that the mask covers along x and z of the entity. It turns with the entity, but doesn't grow with its scale. With `heights` it is also how large the terrain is. |
| `center` | vec2 | `(0, 0)` | Where the middle of the mask is, in metres from the entity along its x and z. So several pieces can share one mask. |
| `sharpness` | float | `0.7` | How hard the edge between two layers is, from 0 for soft to 1. |
| `vertex_colors` | bool | `false` | Takes the colors of the vertices in place of the mask, for a model that was painted in another program. |
| `heights` | asset | `""` | Folder with the heights of terrain that is sculpted, such as `terrain/Island`. Then it is a surface of its own that things collide with, and needs no mesh beside it. Without a file in there it is flat. |
| `cell` | float | `0.5` | Metres from one height to the next. Smaller ones show more and cost more. |
| `under(place: vec3): GroundUnder?` |  | | Which layer lies at a place in the world, as for the sound of a step at `hit.point`. `null` until the mask is read. |

### `TerrainLayer3D`

One layer of the `Terrain3D` beside it. There can be several on an entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `paint` | base, red, green, blue | `base` | Where it lies: the base wherever nothing is painted, the others where the mask has their color. Of two layers with the same one the first counts. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | What it is: how a step on it sounds, and how it looks in the rain. `auto` goes by a word in its name, such as `gravel`. |
| `base_color` | color | `0xffffff` | Multiplied with its map. |
| `roughness` | float | `1` | 0 mirrors, 1 is dull. |
| `normal_strength` | float | `1` | How deep the bumps of the normal map look. |
| `tile_size` | float | `2` | That one repeat of the textures covers. |
| `height` | float | `1` | How much its height counts where it meets another layer. At 0 it is flat. |
| `variation` | float | `1` | How much its brightness and hue change over many metres, so that nobody sees the textures repeat. 0 for not at all. |
| `slope_min` | angle | `0deg` | It also lies on ground of the base that is steeper than this, such as `35deg` for rock, without anybody painting it there. `0deg` for only where it is painted. |
| `scatter` | bool | `true` | Moves the textures about in patches, so that nobody sees them repeat. Off for what lies in rows, such as cobbles or planks. |
| `base_color_map` | asset | `""` | Its color. |
| `normal_map` | asset | `""` | Its bumps. |
| `orm_map` | asset | `""` | Occlusion in red, roughness in green and metallic in blue. |
| `height_map` | asset | `""` | How high each spot is, white for the highest. Without one the layer is flat. |

### `DirectionalLight3D`

Shines along the entity's -Z, like the sun.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `color` | color | `0xffffff` | The color of its light. |
| `illuminance` | float | `90000` | Lux. |
| `angular_size` | angle | `0.53deg` | How large it looks in the sky, which softens its shadows. |
| `cast_shadows` | bool | `true` | Whether it casts shadows. |

### `OmniLight3D`

Shines in every direction.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `color` | color | `0xffffff` | The color of its light. |
| `intensity` | float | `800` | Candela. |
| `range` | float | `10` | Metres its light reaches. |
| `source_radius` | float | `0.05` | Metres. A larger lamp has softer shadows and a larger highlight. What glows within 30 cm of it counts as its shade and lights nothing itself. |
| `cast_shadows` | bool | `false` | Whether it casts shadows. |

### `SpotLight3D`

Shines in a cone along the entity's -Z.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `color` | color | `0xffffff` | The color of its light. |
| `intensity` | float | `800` | Candela. |
| `range` | float | `10` | Metres its light reaches. |
| `source_radius` | float | `0.05` | Metres. A larger lamp has softer shadows and a larger highlight. What glows within 30 cm of it counts as its shade and lights nothing itself. |
| `cast_shadows` | bool | `false` | Whether it casts shadows. |
| `inner_angle` | angle | `20deg` | The angle from the axis to where the light starts to fall off. |
| `outer_angle` | angle | `35deg` | The angle from the axis to where it ends. |

### `Environment3D`

Sky, light from everywhere, fog, wind, weather, and how the camera shows it all, for the whole scene. What belongs together stands in a block, as in `fog: { density: 0.02 }`. A scene has one: of several that are switched on, the first counts.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `time_of_day` | float? | `null` | Hours from 0 to 24, which say where sun, moon and stars are and how bright they are. Left out, the `DirectionalLight3D` of the scene is the sun. |
| `day_length` | float | `0` | Seconds that a whole day takes. With 0 it stays the `time_of_day` that it is. |
| `day_phase` | night, dawn, day, dusk | | Only to read. What part of the day it is, or `null` without a `time_of_day`. `on_day_phase` is told of each new one. |
| `blend_to(preset: asset, time?: duration): Task<bool>` |  | | Goes over to a preset of the project, as in `environment.blend_to(environments.storm, time: 20s)`, which is the file `storm.environment.hor`. What the preset doesn't name stays as it is. Without `time` it is there at once. `await` waits for it and gives `true` when all of it is there. Whoever sets one of its values on the way keeps that value. |
| `sky` | [a group](#environment3dsky) | | What is behind everything, and the light that comes from there. |
| `gi` | [a group](#environment3dgi) | | Global illumination: light that bounced off something, or comes from everywhere. |
| `fog` | [a group](#environment3dfog) | | Fog over the whole scene, which light shines through. |
| `wind` | [a group](#environment3dwind) | | The wind. Plants, smoke, light bodies, water and rain go by it. |
| `weather` | [a group](#environment3dweather) | | Clouds, rain, snow and thunder. They make the ground wet and fall as drops on the camera. |
| `exposure` | [a group](#environment3dexposure) | | How bright the camera shows what it sees. |
| `bloom` | [a group](#environment3dbloom) | | The glow around bright things. |
| `grading` | [a group](#environment3dgrading) | | The look of the finished colors. |
| `quality` | auto, performance, balanced, quality, cinematic | `auto` | How much of the GPU the scene may use. `auto` takes what suits the GPU. The other fields go before it, and `pipeline3d.set_preset` before all of them. |
| `shadows` | auto, performance, balanced, quality, cinematic | `auto` | Shadows as this quality has them. `auto` for that of the scene. |
| `textures` | auto, performance, balanced, quality, cinematic | `auto` | How sharp textures are, in the same way. |
| `foliage` | auto, performance, balanced, quality, cinematic | `auto` | How many plants there are, in the same way: blades of grass and what is painted among them. Those of a lower quality stand at the same places in a higher one. |
| `foliage_amount` | float | `1` | More or fewer plants than the quality has. `0.5` is half of them, and `0` leaves only the kinds with `scales_with_quality: false`. |
| `ambient_occlusion` | auto, on, off | `auto` | Whether corners and gaps are darker. `auto` leaves it to `quality`. |
| `reflections` | auto, on, off | `auto` | Whether smooth surfaces mirror what the screen shows. Without it only probes and the sky. `auto` leaves it to `quality`. |
| `antialiasing` | bool | `true` | Whether edges are smoothed. |
| `lod_error` | float? | `null` | How far, in pixels, the drawn meshes may be from the finest ones. Left out, `quality` decides. |
| `triangle_budget` | int? | `null` | The triangles to draw at most. Left out, `quality` decides. |
| `lod_distance` | float? | `null` | Metres from which on meshes get coarser with the distance. Left out, `quality` decides. |

#### `Environment3D.sky`

What is behind everything, and the light that comes from there.

| | Type | Without it | |
| --- | --- | --- | --- |
| `mode` | atmosphere, color, none | `atmosphere` | `atmosphere` goes by the sun, and `color` is the same everywhere. |
| `color` | color | `(0.4, 0.6, 0.9, 1)` | The color of a sky with the `mode: color`. |
| `intensity` | float | `1` | How bright the sky is. |
| `sun_color` | color | `0xffffff` | The color of the sun that a `time_of_day` moves. The air makes it red by itself when it is low. |
| `sun_intensity` | float | `90000` | How bright that sun is, in lux. At noon it has 90000, and an overcast day a few thousand. |

#### `Environment3D.gi`

Global illumination: light that bounced off something, or comes from everywhere.

| | Type | Without it | |
| --- | --- | --- | --- |
| `mode` | auto, off, sky, probes | `auto` | How light that bounced is worked out. `auto` leaves it to `quality`. |
| `intensity` | float | `1` | How strong bounced light is. |
| `ambient_color` | color | `0x000000` | The color of light from everywhere, for a scene without bounced light. |
| `ambient_intensity` | float | `10000` | How strong that light is, in lux. The sun has 90000. |

#### `Environment3D.fog`

Fog over the whole scene, which light shines through.

| | Type | Without it | |
| --- | --- | --- | --- |
| `density` | float | `0` | How thick it is. 0 is no fog, 0.02 a haze over the land, and 0.2 hides what is 20 metres away. |
| `height` | float | `0` | Up to here the fog is as thick as `density` says. |
| `falloff` | float | `0.1` | How fast the fog gets thinner above `height`. |
| `anisotropy` | float | `0.3` | Where fog sends the light that falls into it, from -1, back towards the light, to 1, straight on. |
| `color` | color | `0xffffff` | The color of the fog. |

#### `Environment3D.wind`

The wind. Plants, smoke, light bodies, water and rain go by it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `strength` | float | `0` | How strong the wind is, from 0 for none to 1 for a gale of 17 metres a second. |
| `direction` | angle | `0deg` | Where the wind blows to, around the y axis. `0deg` is along x, `90deg` along z. |
| `gusts` | float | `1` | How much the wind comes and goes, from 0 for a steady one to 1. |

#### `Environment3D.weather`

Clouds, rain, snow and thunder. They make the ground wet and fall as drops on the camera.

| | Type | Without it | |
| --- | --- | --- | --- |
| `clouds` | float | `0` | How much of the sky clouds cover, from 0 to 1. Under them it is darker, and everything dries more slowly. Rain doesn't bring any by itself. |
| `rain` | float | `0` | How much it rains, from 0 for not at all to 1 for a cloudburst. What lies under the open sky gets wet. |
| `snow` | float | `0` | How much it snows, from 0 for not at all to 1. |
| `thunder` | float | `0` | How much lightning comes by itself, from 0 for none to 1, where it strikes about every 5 seconds somewhere around the camera. |
| `temperature` | float | `15` | Degrees Celsius. Warm air dries faster, and snow melts above 0. |
| `dry_time` | float | `180` | Seconds after which soaked ground is dry again, at 20 degrees in the sun and without wind. |
| `volume` | float | `1` | How loud wind, rain and thunder are heard, from 0 for not at all to 1. |

#### `Environment3D.exposure`

How bright the camera shows what it sees.

| | Type | Without it | |
| --- | --- | --- | --- |
| `mode` | auto, manual | `auto` | `auto` goes by how bright the view is, as eyes do, and `manual` by `ev100`. |
| `ev100` | float | `15` | Of a `manual` exposure, as a camera has it at ISO 100: 15 for full sun, 5 to 8 for a lit room. |
| `bias` | float | `0` | Makes the view brighter above 0 and darker below. 1 is twice as bright. |
| `speed_up` | float | `3` | How fast an `auto` exposure follows when it gets brighter. With 3 it is most of the way there in a second. |
| `speed_down` | float | `1` | How fast it follows when it gets darker. Eyes take longer for that. |
| `histogram_clip` | float | `0.05` | The share of the darkest and of the brightest pixels that doesn't count for an `auto` exposure, from 0 to 0.45. |

#### `Environment3D.bloom`

The glow around bright things.

| | Type | Without it | |
| --- | --- | --- | --- |
| `intensity` | float | `0.3` | How strong the glow around bright things is. 0 is none. |
| `threshold` | float | `1` | How bright something has to be to glow. |

#### `Environment3D.grading`

The look of the finished colors.

| | Type | Without it | |
| --- | --- | --- | --- |
| `tonemap` | none, aces, agx, reinhard | `aces` | How bright light is brought into what a screen can show. `reinhard` only softens the brightest, for a look that is graded by hand. |
| `white_temperature` | float | `6500` | The color of light that looks white, in kelvin. |
| `white_tint` | float | `0` | How much greener that light is, from -1 to 1. |
| `lift` | vec3 | `(0, 0, 0)` | What black becomes in red, green and blue. White stays as it is. |
| `gamma` | vec3 | `(1, 1, 1)` | Above 1, what lies between black and white gets brighter, in red, green and blue. |
| `gain` | vec3 | `(1, 1, 1)` | Times the light in red, green and blue, before `tonemap`. |
| `saturation` | float | `1` | 0 is grey, and 1 leaves colors as they are. |
| `contrast` | float | `1` | How much further apart dark and bright get. 1 leaves them. |
| `lut` | asset | `""` | A `.cube` file with a table for the finished colors, from any program for grading. |
| `lut_intensity` | float | `1` | How much of that table counts, from 0 to 1. |
| `storm_response` | float | `0.5` | How much clouds and rain make the colors duller and cooler, from 0 for not at all to 1. |

### `Water3D`

A lake, a pool or a pond with the waves the wind makes. The entity stands in the middle of its surface.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `size` | vec3 | `(10, 2, 10)` | Metres along x, down to its bottom, and along z. |
| `shape` | box, disc | `box` | Seen from above. A `disc` fills the rectangle of `size`, so it is an oval where the sides differ. |
| `waves` | float | `1` | How high the waves are. 1 is as the wind makes them on a water of this size, 0 is flat. |
| `visibility` | float | `5` | Metres that one can see into it. |
| `color` | color | `(0.19, 0.44, 0.41, 1)` | The color of deep water. |
| `foam` | float | `1` | How much foam there is at the shore and around what lies in it, from 0 to 1. |

### `Path3D`

A curve through a scene, for a river, a patrol or a platform that moves. An entity has only one.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `points` | list<vec3> | `[(-10, 0, 0), (10, 0, 0)]` | The places it goes through, seen from the entity, from its start to its end. A smooth curve connects them. |
| `widths` | list<float> | `[]` | Metres from side to side at each of the `points`, as in `[4, 2.5]`. `width` counts where nothing stands. |
| `width` | float | `4` | Metres from side to side where `widths` says nothing. |
| `closed` | bool | `false` | Whether it goes on from its last point to its first one. It needs three points then. |
| `length` | float | | Only to read. Metres from its start to its end along the curve, in the world. 0 if its points don't make a curve. |
| `position_at(distance: float): vec3?` |  | | The place in the world that is this many metres from the start, as in `me.path.position_at(this.moved)`. It stops at the ends, and a `closed` one goes round and round. `null` if its points don't make a curve. |
| `distance_at(position: vec3): float?` |  | | How many metres from the start the point of the curve is that is nearest to this place in the world. `null` if its points don't make a curve. |

### `River3D`

A river or a brook. It flows along the `Path3D` beside it, from its first point to its last one, and takes along what floats in it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `depth` | float | `1` | Metres down to its ground. |
| `speed` | float | `1` | Metres a second in the middle, where it is as wide as the `width` of its `Path3D`. Where it is narrower it flows faster. |
| `turbulence` | float | `1` | How wild its water is. 1 is a usual brook, 0 a smooth sheet without ripples, and 3 white water that breaks where it hardly goes down. |
| `rise` | float | `0` | Metres by which it is higher after minutes of the strongest rain. |
| `visibility` | float | `3` | Metres that one can see into it. |
| `color` | color | `(0.19, 0.44, 0.41, 1)` | The color of deep water. |
| `foam` | float | `1` | How much foam there is where it is fast and around what lies in it, from 0 to 1. |
| `carves_terrain` | bool | `true` | Whether it digs its bed into every `Terrain3D` it flows through. What you have sculpted stays as it is, so the bed goes along when the river moves, and is gone without it. |
| `bank_width` | float | `2` | Metres beside the water over which the ground goes from the edge of the bed to where it was. |

### `ReflectionProbe3D`

Reflections for everything inside its box.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `size` | vec3 | `(10, 10, 10)` | Of its box, around the entity. |
| `blend` | float | `1` | How far inside the box's edge it fades. |
| `refresh` | once, always | `once` | `once` is when it is placed or moved. |
| `priority` | int | `0` | The higher one wins where boxes overlap. |

### `LightProbeVolume3D`

Bounced light for everything inside its box, also the walls at its edge.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `size` | vec3 | `(10, 4, 10)` | Of its box, around the entity. |
| `spacing` | float | `1` | Metres from one probe to the next. |
| `blend` | float | `0.5` | How far outside the box it fades. |
| `priority` | int | `0` | The higher one wins where boxes overlap. |

### `EnvironmentVolume3D`

A place with fog, exposure, bloom and color grading of its own. Its shape is that of the `Collider3D` beside it: a box, a sphere, a capsule or a cylinder.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `preset` | asset | `""` | The preset that counts in there, as in `environments/cave.environment.hor`: what it says about fog, exposure, bloom and color grading. |
| `blend` | float | `2` | Metres outside of the shape over which it fades in. |
| `priority` | int | `0` | One with a higher number lies over the others. Those with the same number share the place where they overlap. |
| `intensity` | float | `1` | How much of the preset counts, from 0 to 1. |

### `PlantField3D`

Grass on the ground inside its box, and what every `PlantKind3D` beside it adds. It grows on colliders that stand still.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `size` | vec3 | `(20, 10, 20)` | Size of the box around the entity. The ground is looked for from its top to its bottom. |
| `spacing` | float | `0.5` | Metres between the places where the ground is looked for. |
| `slope_limit` | angle | `40deg` | Nothing grows on ground that is steeper. |
| `layer` | layers | `all` | The layers of the colliders it grows on. |
| `grows_on` | any, base, red, green, blue | `any` | The layer of a `Terrain3D` it grows on, thinner where another one begins. With `any` it grows on all ground, also on what has no layers. |
| `density` | float | `1` | How much there is where nothing was painted, from 0 to 1. |
| `blades` | float | `600` | Blades on a square metre where it is densest. `0` for a field with nothing but a `PlantKind3D`. |
| `leaf_share` | float | `0.375` | How many of the blades are broad leaves close to the ground, from 0 to 1: clover, plantain and old blades. They hide the floor. |
| `blade_height` | float | `0.35` | Metres. Each blade is half to one and a half times as tall. |
| `blade_width` | float | `0.010` | Width of a blade in metres. |
| `full_density_distance` | float | `8` | Metres up to which every blade is there. |
| `draw_distance` | float | `80` | Metres to the last blade. |
| `root_color` | color | `0x30421f` | The color of a blade at the ground. Without it a blade has the color of the ground there if that is a `Terrain3D` or has a texture. |
| `tip_color` | color | `0x597335` | The color of a blade at its tip. Without it `ground_color` mixes that of a `Terrain3D` or of a texture into it. |
| `ground_color` | float | `0.7` | How much of the ground's color goes up to the tips, from 0 to 1. Once it is another number, blocks and plain colors give theirs too. |
| `patch_size` | float | `0` | Metres from one patch of the meadow to the next, such as `12`. In them the grass is tall and green, and between them shorter and drier. `0` for the same grass everywhere. |
| `patch_height` | float | `0.5` | How much shorter the grass between the patches is, from 0 to 1. |
| `patch_color` | float | `0.5` | How much the color changes from one patch to the next, from 0 to 1. |
| `painted` | text | `""` | Where it was painted in Hex. Paint it there instead of writing it. |

### `PlantKind3D`

Ferns, flowers, bushes or stones that grow in the `PlantField3D` beside it. An entity can have several, each with a model of its own. Nothing collides with them.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `asset` | asset | `""` | The file of the model. |
| `density` | float | `1` | How much there is where nothing was painted, from 0 to 1. |
| `spacing` | float | `0.6` | Metres from one place where one can stand to the next. |
| `weight` | float | `0.5` | How many of these places have one where the density is full, from 0 to 1. |
| `scale` | float | `1` | A multiple of the size of the model. |
| `scale_spread` | float | `0.25` | How much smaller or larger than that some are, from 0 to 1. |
| `slope_limit` | angle | `40deg` | None grow on ground that is steeper. |
| `slope_min` | angle | `0deg` | None grow on ground that is flatter. For stones and dry grass on a slope. |
| `random_tilt` | angle | `8deg` | How far they lean at most, each to a side of its own. |
| `ground_offset` | float | `0` | Metres that they stand above the ground. Below 0 they are in it, such as `-0.2` for a stone. |
| `patch_size` | float | `0` | Metres from one group of them to the next, such as `8` for flowers. `0` spreads them evenly. Each kind has its groups in other places. |
| `patch_cover` | float | `0.4` | How much of the ground lies in these groups, from 0 to 1. `weight` counts inside of them. |
| `draw_distance` | float | `60` | Metres from the camera after which none are left. Some end before that, so there is no line. |
| `wind` | none, grass, bush, tree | `none` | How they move in the `wind` of the `Environment3D`, as on a `Mesh3D`. |
| `cast_shadows` | bool | `true` | Whether it casts shadows. |
| `scales_with_quality` | bool | `true` | Whether a lower quality leaves some of them out. Turn it off for bushes that hide a player: they stand at every quality, distance and `foliage_amount` then. |
| `painted` | text | `""` | Where it was painted in Hex. Paint it there instead of writing it. |

### `ParticleEmitter3D`

Smoke, sparks, dust, rain: many small things that are born here and fade.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `emitting` | bool | `true` | Whether it makes particles by its rate. `burst` does not depend on it. |
| `rate` | float | `20` | How many are born in a second. |
| `burst_at_start` | int | `0` | How many it makes at once when its entity appears. |
| `duration` | float | `0` | Seconds for which it makes particles by its rate. With `0` it goes on for ever. |
| `lifetime` | float | `2` | How many seconds each lives. |
| `lifetime_spread` | float | `0.2` | How much shorter or longer some of them live, from 0 to 1. |
| `prewarm` | bool | `false` | Whether it begins as if it had been there for long, with all its particles in the air. |
| `shape` | point, box, ball, disc | `point` | Where they are born: at the place of the entity, or anywhere in a shape around it. A `disc` lies flat. |
| `size` | vec3 | `(1, 1, 1)` | Metres of the shape from side to side. |
| `direction` | vec3 | `(0, 1, 0)` | Where they fly, as seen from the entity. |
| `spread` | angle | `30deg` | How wide they spread around `direction`. `360deg` is all around. |
| `speed` | float | `1` | Metres a second. |
| `speed_spread` | float | `0.3` | How much slower or faster some of them are, from 0 to 1. |
| `gravity` | vec3 | `(0, 0, 0)` | What pulls them, in metres a second in every second. `(0, -9.81, 0)` is what things fall with, and warm smoke rises by a little. |
| `drag` | float | `0` | How fast the air slows them down. `1` takes about two thirds of their speed in a second. |
| `wind` | float | `0` | How much of the `wind` of the `Environment3D` they feel, from 0 to 1. It needs some `drag`. |
| `turbulence` | float | `0` | Metres a second in which the air turns around them. It needs some `drag`. |
| `turbulence_size` | float | `1` | Metres from one turn of the air to the next. |
| `sprite` | dot, smoke, spark, drop | `dot` | How each looks as long as it has no image. |
| `asset` | asset | `""` | An image for each. |
| `start_size` | float | `0.1` | Metres from side to side when they are born. |
| `end_size` | float | `0.1` | Metres from side to side when they fade. |
| `size_spread` | float | `0.2` | How much smaller or larger some of them are, from 0 to 1. |
| `stretch` | float | `0` | Draws them longer the faster they are, by this many seconds of their way. Smoke becomes tongues then, as of a fire. |
| `max_spin_speed` | angle | `0deg` | How far they turn in a second at most, one way or the other. |
| `start_color` | color | `0xffffff` | When they are born. |
| `end_color` | color | `0xffffff` | When they fade. |
| `start_emissive_strength` | float | `0` | How much light they give off when they are born. Flames that show by day need some thousand. |
| `end_emissive_strength` | float | `0` | How much light they give off when they fade. |
| `fade_in` | float | `0.05` | The part of their life in which they come out of nothing, from 0 to 1. |
| `fade_out` | float | `0.3` | The part of their life in which they fade, from 0 to 1. |
| `lit` | float | `1` | How much of the light around them falls on them, from 0 to 1. Fire and sparks take `0`. |
| `blend_mode` | alpha, additive | `alpha` | How they are put over what is behind them. `additive` is good for fire and sparks. |
| `softness` | float | `0.2` | Metres in front of a surface in which they get thinner, so that no edge shows where they touch it. |
| `collision` | passes, ends, bounces, stays, splashes | `passes` | What becomes of one that comes down on the ground. Only colliders that stand still count, seen from above. With `space: local` they fall through. |
| `bounce` | float | `0.4` | How high they hop with `collision: bounces`, from 0 to 1. |
| `layer` | layers | `all` | The layers of the colliders they land on. |
| `space` | world, local | `world` | In `world` they stay behind when the entity moves, in `local` they come along. |
| `follows_camera` | bool | `false` | Takes the shape along with the camera, for rain and dust that are everywhere. The place of the entity is counted from the camera then. |
| `max_particles` | int | `1024` | How many there can be at once. |
| `seed` | int | `1` | The same number gives the same particles. |
| `burst(count: int)` |  | | Makes so many particles at once, whatever the `rate` is and also while `emitting` is off. |

### `Camera3D`

Looks along the entity's -Z.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `fov` | angle | `70deg` | Vertical, for a perspective camera. |
| `near` | float | `0.05` | Metres. What is closer is not drawn. |
| `active` | bool | `true` | Whether the game is seen through it. |
| `projection` | perspective, orthographic | `perspective` |  |
| `height` | float | `10` | From the bottom of the view to its top, for an orthographic camera. |
| `focal_length` | float? | `null` | Millimetres, as on a camera for 35 mm film: 24 for a wide view, 50 as the eye sees, 85 for a face. It stands in for `fov`, so a camera has one of the two. |
| `aperture` | float? | `null` | The f-number: 1.4 blurs much of what is out of focus and 16 hardly any. Left out, everything is sharp. |
| `focus_distance` | float | `10` | Metres to what is sharp, for a camera with an `aperture`. |
| `bokeh_blades` | int | `0` | The blades of the aperture, which give lamps out of focus their shape: 5 to 12, or 0 for a round one. |
| `motion_blur` | float | `0` | The share of a frame for which the shutter is open, from 0 to 1. What moves is blurred along its way. Film has 0.5. |
| `vignette` | float | `0` | How much darker the corners are, from 0 to 1. |
| `chromatic_aberration` | float | `0` | How far red and blue lie apart towards the edge of the image, from 0 to 1. |
| `lens_dirt_intensity` | float | `0` | How much dirt on the glass catches of what glows, from 0 to 1. It needs the `bloom` of the `Environment3D`. |
| `lens_dirt_texture` | asset | `""` | An image that is bright where the lens is dirty. Without one there is dust, and spots that dried. |
| `show(fade?: duration, ease?: choice): Task<bool>` |  | | Shows the game through this camera, and switches off the one that was `active`. With a `fade` the view goes over from there within that time, as in `scene.Door.eye.show(fade: 800ms)`, and without one it is a cut. `await` gives `true` once it is there, or `false` if another camera was shown before that. |
| `look_at(place?: place)` |  | | Keeps it turned to a place in the world or to an entity from now on, as the head of a `Locomotion3D`. Without one it stays as it is. |
| `screen_to_ray(point: vec2): Ray3D?` |  | | Where a point of the viewport looks from, and which way, as for `physics3d.raycast`. `(0, 0)` is the middle and 1 up is the upper edge, as `input.pointer()` has it. |
| `world_to_screen(place: vec3): vec2?` |  | | Where a place in the world is in the viewport, in the same numbers. `null` behind the camera. |

### `SpringArm3D`

Holds a camera behind its pivot and pulls it in when something is in between.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `length` | float | `4` | Metres from the pivot to the camera, when nothing is in between. |
| `radius` | float | `0.2` | Metres of room the camera keeps to walls. |
| `layer` | layers | `all` | The layers that stop it. |
| `return_speed` | float | `8` | Metres a second at which it gets longer again. |

### `Breakable3D`

Lets the model or the block beside it break into chunks when something hits it hard enough. What it is made of says how: stone and brick into lumps, wood into boards and splinters, glass, clay and ice into shards.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `chunks` | int | `24` | About how many it breaks into. |
| `strength` | float | `1` | How much it bears, as a multiple of what is usual for what it is made of. With 2 it takes an impact twice as hard. |
| `seed` | int | `0` | Another number gives other chunks. |
| `interior` | asset | `""` | The texture on the fracture surfaces, one repeat to a metre. Without one they look like the thing itself. A `Material3D` with the slot `interior` can say more, and goes before it. |
| `broken` | float | | Only to read. How much of it has come loose, from 0 for whole to 1 for nothing left standing. Of something with a `RigidBody3D` the largest part counts as what is left, so ask for `broken > 0.5` and not for 1. |
| `shatter(at?: vec3, impulse?: float)` |  | | Breaks it. Without `impulse` all of it falls apart. With one, in newton seconds, as much breaks as an impact of that size breaks at that place, which can be nothing. Without `at` that is its middle. |

### `Joint3D`

Holds the body beside it to another one, or to the world, as the two stand in the scene.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `kind` | hinge, ball, slider, fixed | `hinge` | A hinge turns about the axis, a ball turns any way, a slider goes along the axis. |
| `to` | text | `""` | The name of the entity it is held to. Without one it is the next body above, or else the world. |
| `anchor` | vec3 | `(0, 0, 0)` | Where the joint is, seen from its own entity. |
| `axis` | vec3 | `(0, 1, 0)` | What a hinge turns about and a slider goes along. |
| `limited` | bool | `false` | Stops at min and max. |
| `min` | float | `-90` | A plain number from where it stood at first: degrees for a hinge, metres for a slider. |
| `max` | float | `90` | The other end, in the same unit: degrees for a hinge, metres for a slider. |
| `motor_speed` | float | `0` | A plain number: degrees a second for a hinge, metres a second for a slider. |
| `motor_force` | float | `0` | The most the motor pushes with. Without any there is no motor. |
| `spring` | float | `0` | How strongly it goes back to where it stood at first. |
| `damping` | float | `0` | How strongly that is slowed down. |
| `collision` | bool | `false` | Whether the two bodies can hit each other. |

### `RigidBody3D`

Moved by physics.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `kind` | dynamic, kinematic | `dynamic` | A kinematic body is moved by its pose, and pushes others. |
| `mass` | float? | `null` | Kilograms. Left out, it comes from the size of the colliders, from what they are `surface` and from `hollow`. |
| `total_mass` | float | | Only to read. Kilograms it really has, whether `mass` says them or they were worked out. |
| `hollow` | float | `0` | How much of it is air, from 0 to 1, for a crate or a barrel. It counts only without a `mass`. |
| `wind` | float | `1` | How much of the `wind` of the `Environment3D` it feels. With 0 it stays where it is in a storm. |
| `velocity` | vec3 | `(0, 0, 0)` | Metres a second. |
| `angular_velocity` | vec3 | `(0, 0, 0)` | Radians a second. |
| `friction` | float? | `null` | How much it holds on to what it touches. 0 slides. Left out, it comes from what the collider is `surface`, and is 0.5 where nothing tells that. |
| `restitution` | float | `0` | How much it bounces. |
| `linear_damping` | float | `0` | How fast it loses speed by itself. |
| `angular_damping` | float | `0` | How fast it stops turning by itself. |
| `gravity_scale` | float | `1` | How much gravity pulls it. 0 floats. |
| `lock_rotation` | bool | `false` | Whether it can not be turned over. |
| `continuous` | bool | `false` | Continuous collision detection, for small fast bodies. |
| `apply_impulse(impulse: vec3, at?: vec3)` |  | | Gives a dynamic body an impulse, in its middle or at a point in the world. |

### `CharacterBody3D`

Walks: slopes, steps, platforms and walls.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `slope_limit` | angle | `46deg` | The steepest floor it can stand on. |
| `step_height` | float | `0.35` | Metres. The highest step it walks up without a jump. |
| `snap_distance` | float | `0.25` | Metres. How far below its feet the floor may be for it to stay on it, on stairs and slopes. |
| `skin_width` | float | `0.02` | Metres of room it keeps to what it runs into. |
| `push_force` | float | `600` | Newtons. How hard it pushes what stands in its way. A wooden crate of one metre needs 520 on a stone floor. |
| `inherit_platform` | bool | `true` | Whether it moves with the platform it stands on. |
| `velocity` | vec3 | `(0, 0, 0)` | Metres a second. |
| `floor_normal` | vec3 | | Only to read. Of the floor it stands on. |
| `platform_velocity` | vec3 | | Only to read. Of the platform it stands on. |
| `on_floor(): bool` |  | | Whether it stood on a floor after the last step. |
| `on_wall(): bool` |  | | Whether it touched a wall in the last step. |
| `on_ceiling(): bool` |  | | Whether it touched a ceiling in the last step. |
| `leave_floor()` |  | | Lets go of the floor, for a jump. |

### `NavMesh3D`

The ground on which each `NavMeshAgent3D` in this box finds its path. The entity is the middle of the box, which doesn't turn with it. The ground is every collider that stands still, and a body at rest is an obstacle. When a wall breaks, a door opens or water rises, the paths change with it. Somebody larger than `radius` and `height` needs a `NavMesh3D` of their own.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `size` | vec3 | `(60, 12, 60)` | Metres from one side to the other. It has to be high enough for every floor in it. |
| `radius` | float | `0.4` | Metres from the middle of an agent to its side. They keep that far from walls. |
| `height` | float | `1.8` | Metres an agent needs above the ground. |
| `step_height` | float | `0.35` | Metres. The highest step they take. It should be the one of their `CharacterBody3D`. |
| `slope_limit` | angle | `46deg` | The steepest ground they walk on. It should be the one of their `CharacterBody3D`. |
| `wade_depth` | float | `0.6` | Metres of water in which they still walk. They go around what is deeper. With 0 they go around all water. |
| `layer` | layers | `all` | The layers of the colliders that are ground or obstacles. |
| `path(from: vec3, to: vec3): Task<list<vec3>?>` |  | | Finds the shortest path between two places in the world, as in `await scene.Ground.nav_mesh.path(me.world_position, to: goal)`. The list ends with the goal, and the place it begins at isn't in it. `null` if no path leads there. Right after a scene begins it waits until the ground is ready. |
| `nearest(position: vec3, within: float): vec3?` |  | | The place on the ground that is nearest to this one, at most `within` metres away. `null` if there is none, and also right after a scene begins, as long as the ground isn't ready. |

### `NavMeshAgent3D`

Lets a figure move by itself to where a script sends it, by a path of the `NavMesh3D` it is in. It belongs beside the `CharacterBody3D`, sets its `velocity` while it moves and lets it fall. Without a body it is moved over the ground, which costs less, runs into nothing and never falls.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `speed` | float | `3.5` | Metres a second. |
| `acceleration` | float | `12` | How quickly it gets faster and slower, in metres a second for each second. |
| `turn_speed` | angle | `540deg` | How far it turns in a second towards where it goes. With 0 it doesn't turn by itself, for a figure that looks at its enemy while it goes around. |
| `avoidance` | bool | `true` | Whether it goes around other `NavMeshAgent3D` that move or stand in its way. |
| `state` | standing, moving, stuck | | Only to read. What it does. `standing` has no goal, or is there. `stuck` means that no path leads to its goal, or that it no longer comes nearer. It stays that until the next `move_to` or `stop`. |
| `goal` | vec3? | | Only to read. Where it is going. `null` when it isn't moving. |
| `move_to(position: vec3, within?: float): Task<bool>` |  | | Goes to a place in the world, as in `await me.agent.move_to(scene.Player.world_position, within: 1.5)`. `await` waits for it and gives `true` once it is at most `within` metres away, or `false` if it can't get there, `stop` was called or it was sent somewhere else. Without `within` it goes as near as it can stand. It can be called in every tick with a goal that moves. |
| `follow(path: Path3D, repeat?: bool): Task<bool>` |  | | Goes along a `Path3D` of the scene, as in `me.agent.follow(scene.Round.path, repeat: true)`. It begins at the point of it that is nearest. `await` gives `true` at its end. With `repeat` it goes round and round on a `closed` one, turns back at the ends of another one, and never gives `true`. |
| `stop()` |  | | Stops where it is. Who waits for its `move_to` or `follow` gets `false`. |

### `Collider3D`

Static, unless a `RigidBody3D` or `CharacterBody3D` stands beside it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `shape` | box, sphere, capsule, cylinder, convex, mesh | `box` | `convex` and `mesh` take the shape of the mesh beside it. |
| `size` | vec3 | `(1, 1, 1)` | Of a box. |
| `radius` | float | `0.5` | Metres, of a sphere or a capsule. |
| `height` | float | `2` | Whole height of a capsule or cylinder. |
| `offset` | vec3 | `(0, 0, 0)` | Where its middle is, from the entity. |
| `sensor` | bool | `false` | Reports what touches it, and stops nothing. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | What it is made of: weight, grip, the sound of a step on it and how it looks in the rain go by that. `auto` goes by the painted ground, the material or a word in a name. |
| `layer` | layers | `[1]` | The layers this collider is on. |
| `mask` | layers | `all` | The layers it touches. |

### `AudioSource3D`

A sound with a place.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `audio` | asset | `""` | The file of the sound. |
| `bus` | music, effects, interface | `effects` | The bus whose volume it follows. |
| `volume` | float | `1` | From 0, which is silent, to 1. |
| `pitch` | float | `1` | How fast it plays. 2 is an octave higher. |
| `loop` | bool | `false` | Begins again at its end. |
| `autoplay` | bool | `false` | Starts with the scene. |
| `spatialize` | bool | `true` | Heard from where the entity is. Without it, the same everywhere. |
| `min_distance` | float | `1` | Full volume up to here. |
| `max_distance` | float | `40` | Silent from here on. |
| `rolloff` | linear, logarithmic | `linear` | How it fades between min_distance and max_distance. |
| `fade_in` | float | `0` | Seconds a started sound takes to come up from silence. |
| `cone_angle` | angle | `360deg` | Whole angle of the cone along -Z it is heard in. |
| `occlusion` | float | `1` | How much walls between it and whoever listens muffle it, from 0 to 1. |
| `reverb` | float | `1` | How much the room around whoever listens sends it back, from 0 to 1. |
| `play()` |  | | Starts the sound. |
| `stop()` |  | | Stops the sound. |

### `Footsteps3D`

The sounds of steps, beside a `CharacterBody3D` or on anything else that moves over the ground. With an `Animator3D` below it a step is heard when a foot of the model comes down, and without one by the way it goes. The `FootstepSound3D` beside it say what each ground sounds like.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `audio` | asset | `""` | The sound of a step wherever no `FootstepSound3D` beside it fits. |
| `volume` | float | `0.6` | How loud a step at full speed is, from 0 for silent to 1. |
| `full_speed` | float | `6` | Metres a second from which on steps are as loud as they get. Slower ones are quieter. |
| `variation` | float | `0.08` | How much higher or lower each step sounds than the one before, from 0 to 0.5. |
| `stride` | float | `1` | How long a step is where no model shows its feet, against what is usual at that speed. |
| `landing` | float | `1.3` | How loud a landing after a jump or a fall is, against a step at full speed. 0 for none. |
| `max_distance` | float | `25` | Silent from here on. |
| `layer` | layers | `all` | The layers of the colliders it walks on. |

### `FootstepSound3D`

The sound of `Footsteps3D` for one kind of ground. Several for the same ground take turns, so that not every step is the same.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `surface` | any, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `any` | What it is that is walked on, and `any` for whatever no other sound is for. A ground says it with its `surface`, or with a word in the name of the painted layer, the material or the entity, such as `gravel`. Where nobody has a sound for brick, that for stone is heard. |
| `audio` | asset | `""` | The sound of a step on it. |

### `AudioListener3D`

The ears of the player.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it takes part in the game. |
| `active` | bool | `true` | Whether the game is heard from here. |

## Layouts: the parts

A file `*.layout.hor` shows these over a scene, as in `button play { label: "Play", on_pressed: "play" }`.

### What every part has

| | Type | |
| --- | --- | --- |
| `anchor` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | which point of the parent it hangs off, center, top_left, bottom and so on |
| `pivot` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | which point of the component is put on the anchor, left alone it is the same point as the anchor |
| `pos` | vec2 | where it is, measured from its anchor in the parent, x to the right and y up |
| `size` | vec2 | how big it is, 0 either way for as big as what is in it needs |
| `fill` | none, horizontal, vertical, both | stretches it to the width, the height or both of what its parent has room for, whatever its size says |
| `padding` | insets | room kept free inside its edges before what is in it starts, one number for all four or left, top, right, bottom |
| `visible` | bool | whether it is drawn at all, a hidden component takes no room either |
| `enabled` | bool | whether it can be used, a disabled control is drawn greyed out and ignores the pointer and the pad |
| `glass` | bool | a blur of whatever is behind it laid under it, how far it smears in pixels, 0 for none, its background goes see through over it |
| `grip_reach` | number | how far outside its edge the pointer still finds the resize strip, in pixels |
| `grip_size` | number | how thick the strip along an edge is that the pointer drags to resize it, in pixels |
| `hover` | none, grow, shrink, lift, nudge, pulse, glow | what it does while the pointer is over it or anything in it, or a pad is on it, grow, shrink, lift, nudge, pulse or glow, none for nothing |
| `hover_amount` | number | how much of the hover, 0 for what suits it, a fraction of its size for grow, shrink and pulse, units for lift and nudge, times the skin's hover color for glow |
| `hover_time` | number | how many seconds the hover takes to come on, and to go off again |
| `intro` | none, pop, fade, slide | how it makes its entrance when the layout is shown, a fade, a pop or a slide, none for just being there |
| `intro_delay` | number | how many seconds after the layout appears its entrance starts, add it up down a list for one after the other |
| `intro_easing` | linear, out_quad, out_cubic, in_out_cubic, out_back, out_elastic, out_bounce | how the entrance is timed, out_cubic, out_back and the rest of them, empty for what the entrance does by itself |
| `intro_offset` | vec2 | where a slide comes in from, measured from where it belongs, (-300, 0) is from the left |
| `intro_time` | number | how many seconds its entrance takes |
| `layer` | text | a name it shares with other parts of the layout so the program can show and hide them together, compositor.hidden_layers says which start out hidden |
| `lift` | number | how far the shadow under it reaches, in pixels, 0 for none, a card or a dialog lifted off what's behind it |
| `max_size` | vec2 | the biggest a drag on its edges can make it, 0 either way for no limit |
| `min_size` | vec2 | the smallest a drag on its edges can make it |
| `preserve_focus` | bool | whether a press on it, or on anything inside it, leaves the keyboard with whatever has it now, for a toolbar over a text one is typing in |
| `resizable` | left, right, top, bottom, horizontal, vertical, all | whether the pointer can drag its edges to make it bigger or smaller, the edges that can be dragged are the ones resize names |
| `resize` | left, right, top, bottom, horizontal, vertical, all | which of its edges the pointer can drag to make it bigger or smaller, each gets a tab in its middle |
| `scale` | vec2 | multiplies the size it works out for itself, for when it has no size of its own |
| `shown` | bool | whether it's wanted on screen, set it and it slides in or out the way slide says, at once without one |
| `slide` | none, left, right, up, down | which way it goes when it's put away (shown set to false), left, right, up or down, the room it takes going with it, none for at once |
| `slide_as_unit` | bool | whether its whole surface (shadow, glass and lining) slides with what's in it, cut off at its edge rather than fading, the way a drawer does |
| `slide_time` | number | how many seconds sliding in or out takes |
| `tooltip` | text | what comes up when the pointer rests on it, like this |
| `z` | number | above 0 it is drawn after everything else in the layout, the higher the more on top, and nothing it is inside of cuts it off (a badge over a card) |

### `label` in a layout

A piece of text, which can wrap. A value without a name is its `text`.

| | Type | |
| --- | --- | --- |
| `text` | text | the words it shows |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `align` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | where in its box the text sits, left, center, right, top_left and so on |
| `bold` | bool | whether its line of text is written in bold, a heading's |
| `code_language` | text | what a block of code in the markdown is colored as when its fence names no language, hidl or cs the way a fence would say it, nothing for code in one color |
| `dim` | bool | whether its text is in the dim color of the theme when it has no color of its own, a heading of a side bar or a caption |
| `ink_role` | default, muted, accent, success, warning, danger, info, on_accent | the semantic foreground ink token (default, muted, accent, success, warning, danger, info, on_accent) resolved from the live skin |
| `markdown` | bool | reads the text as markdown, **bold**, *italic*, `code`, # headings, - lists, > quotes, --- rules and [links](https://example.com). The [b], [i], [color:#ff8040] and [size:1.5] tags work whether it is on or not |
| `selectable` | bool | whether the pointer can select its text and the keyboard copy it, a selectable label takes the keyboard when it is pressed |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `wrap` | bool | breaks text that is wider than the label into more lines instead of running off the edge |
| `wrap_around` | list | a component, or a list of them, that wrapped text runs round instead of over, a line cut short where one is in its way. An image of a file goes by the shape of what is drawn in it, anything else by its box |

### `button` in a layout

A button with a label, pressed by a click or the navigator. Other parts can stand in it. A value without a name is its `label`.

| | Type | |
| --- | --- | --- |
| `label` | text | the words on it |
| `align` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | where in its box the text sits, left, center, right, top_left and so on |
| `animated` | bool | whether it gives a little, a bump when it lights up and a squeeze when it is pressed |
| `danger` | bool | whether what it does can't be taken back (Delete, Don't save), filled with the skin's error red where it has no art for a button, and a dialog never starts the keyboard on it |
| `flat` | bool | draws it without a body or a border until the pointer is on it, chosen it gets a light tint of the accent |
| `icon` | text | one of the icons every skin has, VS Code's Codicons by name (save, folder, git-branch, play), in front of the words or on its own with none. $(name) does the same in any text |
| `indicator` | none, left, right, top, bottom, horizontal, vertical, all | an edge that gets a line in the accent while it is selected, the bar down the left of an activity bar, "left" |
| `lbl_scale` | number | how big the words on it are, 0 for the skin's size |
| `primary` | bool | whether it's the one to press, a dialog's default, filled with the accent where the skin has no art for a button |
| `selected` | bool | draws it as the chosen one of a group, the way a pad sees which button it is on |
| `spr_scale` | vec2 | the old name of scale, still read so old layouts load |
| `style` | text | which piece of the skin's art it wears, the ... button shows them all to pick one by eye. A style is the name less what its pieces end in (_hover, _on, _frame) |
| `suppress_selected_fill` | bool | leaves out the tint and the border a flat button gets while it is chosen, for a layout that marks the chosen one itself |
| `tinted` | bool | whether the button wears a soft tinted pill background and outline in its tone |
| `tone` | neutral, accent, success, warning, danger, info | the semantic color role (neutral, accent, success, warning, danger, info), resolved through the skin's palette |
| `on_pressed` | text | the name that `on_pressed` of every behaviour of the scene gets when it is pressed |

### `toggle` in a layout

A box that is ticked or isn't. A value without a name is its `label`.

| | Type | |
| --- | --- | --- |
| `label` | text | the words on it |
| `lbl_scale` | number | how big the words on it are, 0 for the skin's size |
| `spr_scale` | vec2 | the old name of scale, still read so old layouts load |
| `state` | bool | whether it is on |
| `style` | text | which pair of the skin's art its box wears, the name less the _on and _off its two pieces end in |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `progress_bar` in a layout

How full something is, a health bar say. A value without a name is its `progress`.

| | Type | |
| --- | --- | --- |
| `progress` | number | how full it is, from 0 to 1 |
| `fill_color` | color | the color of the fill, nothing for the skin's art or accent |
| `ghost` | number | how full the fill behind the fill is, 0 to 1, what a hit took off showing for a moment before it catches up. The program tweens it, the bar doesn't by itself |
| `ghost_color` | color | the color of the ghost behind the fill |
| `reverse` | bool | fills from the right instead of the left, for the bar of the player on the right |
| `segment_gap` | number | how many pixels of gap there are between the segments of a bar that is cut into segments |
| `segments` | number | how many pieces the fill is cut into, 1 for one bar, 4 for a meter that is spent a quarter at a time |
| `show_text` | bool | writes the percentage on the bar |
| `style` | text | which set of the skin's art the bar wears, the name less the _frame and _fill its pieces end in |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `track_color` | color | the color of the part of the bar with nothing in it |

### `slider` in a layout

A number between two ends, slid along.

| | Type | |
| --- | --- | --- |
| `value` | number | where the handle is, between min and max |
| `min` | number | the value at the left end |
| `max` | number | the value at the right end |
| `handle` | text | which piece of the skin's art the handle wears, the bar under it goes by style |
| `step` | number | what the value goes up and down in, 0 for anything in between |
| `style` | text | which set of the skin's art the bar under the handle wears, the name less _frame and _fill |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `textbox` in a layout

A line somebody types into.

| | Type | |
| --- | --- | --- |
| `text` | text | what is in it at the start |
| `button` | text | the words on a button inside the box at one end, nothing for no button |
| `button_side` | text | which end of the box its button sits at, left or right |
| `button_width` | number | how wide the button in the box is |
| `max_length` | number | the most characters it takes, typing past it does nothing |
| `placeholder` | text | the faint text shown while it is empty, to say what goes in it |
| `secret` | bool | whether a dot is shown for each letter, as for a password, and nothing of it is copied or kept |
| `style` | text | which piece of the skin's art the box wears, the name less the _focused its typed-in piece ends in, textbox for the skin's own |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `panel` in a layout

A box to put things in, or a backdrop. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `background` | text | a piece of the skin's art to draw behind it as a frame, the ... button shows them all |
| `clip` | bool | whether what is in it is cut off at its edges rather than spilling over what's next to it |
| `inset` | number | how far in from its edges its background is drawn, a card with a margin round it, what's in it laid out as ever |
| `outline` | color | a thin line round it in this color, the edge of a card, nothing for none |
| `preview_count` | number | how many items of the template are shown here to stand in for the real ones, the program never sees them |
| `radius` | number | how round the corners of the box behind it are, 0 for the skin's |
| `stagger` | number | how many seconds later each child makes its entrance than the one before, so a list pops up a row at a time |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | the semantic surface token (canvas, panel, raised, card, overlay, field, control, tint) resolved dynamically from the live skin |
| `template` | text | a layout file every item (or page of tabs) the program adds is made from, for what it only knows about when it runs (a row per save game) |

### `group` in a layout

Holds others without a look of its own, to move or hide them together. Other parts can stand in it.

### `stack` in a layout

A row or a column of things, with a gap between them. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `background` | text | a piece of the skin's art to draw behind it as a frame, the ... button shows them all |
| `clip` | bool | whether what is in it is cut off at its edges rather than spilling over what's next to it |
| `direction` | vertical, horizontal | which way the children go, vertical is down, horizontal is across |
| `inset` | number | how far in from its edges its background is drawn, a card with a margin round it, what's in it laid out as ever |
| `outline` | color | a thin line round it in this color, the edge of a card, nothing for none |
| `preview_count` | number | how many items of the template are shown here to stand in for the real ones, the program never sees them |
| `radius` | number | how round the corners of the box behind it are, 0 for the skin's |
| `spacing` | number | the gap between one child and the next, below 0 for the skin's own |
| `stagger` | number | how many seconds later each child makes its entrance than the one before, so a list pops up a row at a time |
| `stretch` | bool | makes every child as wide as a vertical stack, or as tall as a horizontal one |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | the semantic surface token (canvas, panel, raised, card, overlay, field, control, tint) resolved dynamically from the live skin |
| `template` | text | a layout file every item (or page of tabs) the program adds is made from, for what it only knows about when it runs (a row per save game) |

### `grid` in a layout

Cells in rows and columns, so many across. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `background` | text | a piece of the skin's art to draw behind it as a frame, the ... button shows them all |
| `clip` | bool | whether what is in it is cut off at its edges rather than spilling over what's next to it |
| `columns` | number | how many children go side by side before a new row starts |
| `inset` | number | how far in from its edges its background is drawn, a card with a margin round it, what's in it laid out as ever |
| `outline` | color | a thin line round it in this color, the edge of a card, nothing for none |
| `preview_count` | number | how many items of the template are shown here to stand in for the real ones, the program never sees them |
| `radius` | number | how round the corners of the box behind it are, 0 for the skin's |
| `spacing` | number | the gap between one child and the next, below 0 for the skin's own |
| `stagger` | number | how many seconds later each child makes its entrance than the one before, so a list pops up a row at a time |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | the semantic surface token (canvas, panel, raised, card, overlay, field, control, tint) resolved dynamically from the live skin |
| `template` | text | a layout file every item (or page of tabs) the program adds is made from, for what it only knows about when it runs (a row per save game) |

### `scroll` in a layout

A panel that scrolls when there is more than fits. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `background` | text | a piece of the skin's art to draw behind it as a frame, the ... button shows them all |
| `bar_gap` | number | the room between the scroll bar and what is in it |
| `bar_width` | number | how wide a bar is with the gap after it, 0 for as wide as it takes to fill the graph |
| `clip` | bool | whether what is in it is cut off at its edges rather than spilling over what's next to it |
| `fade` | number | how far in from its top and bottom what is in it fades out while there is more of it past that edge, 0 for a hard edge |
| `inset` | number | how far in from its edges its background is drawn, a card with a margin round it, what's in it laid out as ever |
| `offset` | number | how far down it is scrolled |
| `outline` | color | a thin line round it in this color, the edge of a card, nothing for none |
| `preview_count` | number | how many items of the template are shown here to stand in for the real ones, the program never sees them |
| `radius` | number | how round the corners of the box behind it are, 0 for the skin's |
| `stagger` | number | how many seconds later each child makes its entrance than the one before, so a list pops up a row at a time |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | the semantic surface token (canvas, panel, raised, card, overlay, field, control, tint) resolved dynamically from the live skin |
| `template` | text | a layout file every item (or page of tabs) the program adds is made from, for what it only knows about when it runs (a row per save game) |
| `wheel_step` | number | how far one notch of the mouse wheel scrolls it |

### `divider` in a layout

A line between things.

| | Type | |
| --- | --- | --- |
| `color` | color | the color of the line, the skin's if it is left at nothing |
| `direction` | vertical, horizontal | which way the line runs, horizontal across or vertical up and down |
| `thickness` | number | how thick the line is |

### `spacer` in a layout

Nothing, of a size, for a gap.

| | Type | |
| --- | --- | --- |
| `space` | vec2 | how much room it takes up, both ways, the skin's spacing if it is left at 0 |

### `list` in a layout

A list of texts in a box, one chosen.

| | Type | |
| --- | --- | --- |
| `value` | list | the item that is picked |
| `index` | number | which row is picked, counted from 0, -1 for none |
| `items` | list | the rows of the list |
| `row_height` | number | how tall a row is, 0 for as tall as a line of its text and a little |
| `rows` | number | how many rows are in sight at once, the rest scroll |
| `style` | text | a piece of the skin's art to draw behind the rows, nothing for the plain box of a field |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `dropdown` in a layout

One of a list, which drops down.

| | Type | |
| --- | --- | --- |
| `value` | text | which of the options is picked |
| `index` | number | which row is picked, counted from 0, -1 for none |
| `items` | list | the rows of the list |
| `max_rows` | number | how many options the open list shows at once, the mouse wheel gets to the rest |
| `options` | list | what it can be set to, in the order it steps through them |
| `style` | text | which piece of the skin's art it wears, the ... button shows them all to pick one by eye. A style is the name less what its pieces end in (_hover, _on, _frame) |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `selector` in a layout

One of a few options, stepped through with arrows.

| | Type | |
| --- | --- | --- |
| `value` | text | which of the options it shows |
| `index` | number | which row is picked, counted from 0, -1 for none |
| `items` | list | the rows of the list |
| `options` | list | what it can be set to, in the order it steps through them |
| `style` | text | which piece of the skin's art it wears, the ... button shows them all to pick one by eye. A style is the name less what its pieces end in (_hover, _on, _frame) |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `number_box` in a layout

A number, dragged across or typed.

| | Type | |
| --- | --- | --- |
| `value` | number | the number in it |
| `min` | number | the value at the left end |
| `max` | number | the value at the right end |
| `allow_decimals` | bool | whether the box takes fractional numbers with a decimal point rather than rounding to whole numbers |
| `drag_step` | number | how much dragging across the box by a unit changes the number |
| `empty` | bool | whether it is left empty and shows nothing until somebody types a number, rather than always holding one |
| `is_integer` | bool | whether the box only takes whole numbers, rounding anything else |
| `precision` | number | how many digits after the point its number is written with |
| `step` | number | what the value goes up and down in, 0 for anything in between |
| `style` | text | which piece of the skin's art the text in the box wears, the name less the _focused its typed-in piece ends in, textbox for the skin's own |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `tabs` in a layout

Pages with a strip of tabs along the top. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `accent` | color | the color of the open tab's name and the line under it, nothing for the skin's accent |
| `header_align` | left, center, right | where the tabs sit across their strip, left, center or right, at the left unless it says |
| `header_height` | number | how tall the strip of tabs is, 0 for as tall as a line of text needs |
| `next_hint` | text | text at the right end of the strip, the button that goes to the next tab (RB) |
| `prev_hint` | text | text at the left end of the strip, the button that goes to the tab before (LB) |
| `selected` | number | which page is open, counted from 0 |
| `spacing` | number | the gap between one child and the next, below 0 for the skin's own |
| `tab_padding` | number | room inside each tab either side of its title, so the pill under the open one isn't tight round its words |
| `tabs` | list | the names of the tabs, in order, one page for each, the children of the tabs being the pages |
| `template` | text | a layout file every item (or page of tabs) the program adds is made from, for what it only knows about when it runs (a row per save game) |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `collapsible` in a layout

A stack under a bar with a title, which folds it away. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `background` | text | a piece of the skin's art to draw behind it as a frame, the ... button shows them all |
| `clip` | bool | whether what is in it is cut off at its edges rather than spilling over what's next to it |
| `collapse_time` | number | how many seconds it takes to fold away or out, 0 to snap |
| `expanded` | bool | whether what is below the bar is showing, a click on the bar folds it away and back out |
| `header_height` | number | how tall the bar is, 0 for as tall as a line of text needs |
| `inset` | number | how far in from its edges its background is drawn, a card with a margin round it, what's in it laid out as ever |
| `outline` | color | a thin line round it in this color, the edge of a card, nothing for none |
| `preview_count` | number | how many items of the template are shown here to stand in for the real ones, the program never sees them |
| `radius` | number | how round the corners of the box behind it are, 0 for the skin's |
| `spacing` | number | the gap between one child and the next, below 0 for the skin's own |
| `stagger` | number | how many seconds later each child makes its entrance than the one before, so a list pops up a row at a time |
| `stretch` | bool | makes every child as wide as a vertical stack, or as tall as a horizontal one |
| `style` | text | which piece of the skin's art the bar wears, with _hover on the end under the pointer, a flat bar if the skin has none |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | the semantic surface token (canvas, panel, raised, card, overlay, field, control, tint) resolved dynamically from the live skin |
| `template` | text | a layout file every item (or page of tabs) the program adds is made from, for what it only knows about when it runs (a row per save game) |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `title` | text | what the bar over it says |
| `title_color` | color | the color of the title and the arrow, nothing for the skin's |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `readout` in a layout

A number that changes all the time, and what it is counted in.

| | Type | |
| --- | --- | --- |
| `text` | text | the number it shows, as text |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `align` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | where in its box the text sits, left, center, right, top_left and so on |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `unit` | text | written after the number, smaller (ms, fps, %) |
| `unit_color` | color | the color of the unit, the number's fainter if it is left at nothing |
| `unit_scale` | number | how big the unit is written, 0 for the skin's size, which next to a big number is smaller than it |

### `meter` in a layout

A thin line that says how full something is.

| | Type | |
| --- | --- | --- |
| `value` | number | how full it is, from 0 to 1 |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `track_color` | color | the color of the part of the bar with nothing in it |

### `graph` in a layout

The last so many of something as bars.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `bar_width` | number | how wide a bar is with the gap after it, 0 for as wide as it takes to fill the graph |
| `bars` | number | how many bars it has room for |
| `boxed` | bool | sits it in a box with a line halfway up, the way a graph on a card does |
| `budget` | number | what a bar may come to before it changes color, 0 for bars that never do |
| `line` | number | where a dashed line is drawn across, 0 for none |
| `peaks_only` | bool | draws only the worst of every bar, as one solid bar |
| `top` | number | the value the top of the graph stands for |
| `unit` | text | what the values are counted in, written after the top of the graph in its corner |

### `segments` in a layout

One bar cut up by how much of a whole things are.

| | Type | |
| --- | --- | --- |
| `ahead_opacity` | number | how much of itself what is past the marker is drawn with, less to have it fill up as the marker goes |
| `marker` | number | a line across the bar this far along, in what its pieces are measured in, below 0 for none |
| `track_color` | color | the color of the part of the bar with nothing in it |
| `whole` | number | how much the whole bar stands for, 0 for everything in it added up |

### `badge` in a layout

A few letters or a number in a small rounded box. A value without a name is its `text`.

| | Type | |
| --- | --- | --- |
| `text` | text | the letters or the number in it |
| `dot` | bool | whether a dot is drawn in front of what it says |
| `icon` | text | one of the icons every skin has, VS Code's Codicons by name (save, folder, git-branch, play), in front of the words or on its own with none. $(name) does the same in any text |
| `pulse` | bool | whether its dot swells and fades again and again to ask for a look |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `tone` | neutral, accent, info, success, warning, danger | the semantic color role (neutral, accent, success, warning, danger, info), resolved through the skin's palette |

### `symbol` in a layout

One of the icons every skin has, on its own.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `icon` | text | one of the icons every skin has, VS Code's Codicons by name (save, folder, git-branch, play), in front of the words or on its own with none. $(name) does the same in any text |

### `notifications` in a layout

Messages that come up in a corner and go again.

| | Type | |
| --- | --- | --- |
| `most_shown` | number | the most cards up at once, the oldest goes when another comes |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `width` | number | how wide a card is |

### `sparks` in a layout

The last few numbers of something as a small line chart.

### `tab_strip` in a layout

A row of tabs for documents, with an x on each.

| | Type | |
| --- | --- | --- |
| `max_tab_width` | number | the most a tab is wide, a longer title cut short in the middle with dots, 0 for as wide as its title |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |

### `image` in a layout

An image, a sprite of the skin or a file. A value without a name is its `file`.

| | Type | |
| --- | --- | --- |
| `file` | text | a PNG to show instead of a piece of the skin, the path from the game's folder |
| `animated` | bool | whether it gives a little, a bump when it lights up and a squeeze when it is pressed |
| `region` | text | which piece of the skin's art it shows, the ... button shows them all |
| `tint` | color | a color the image is multiplied by, white for as it is |

### `window` in a layout

A floating window with a title bar, close button and resize grip. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `closable` | bool | whether its title bar has an x that closes it |
| `icon` | text | one of the icons every skin has, VS Code's Codicons by name (save, folder, git-branch, play), in front of the words or on its own with none. $(name) does the same in any text |
| `movable` | bool | whether its title bar drags it about |
| `resize_grip` | bool | whether it has a grip in its bottom right corner that drags it bigger and smaller |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `title` | text | what its title bar says |
| `title_height` | number | how tall its title bar is |

### `tree_view` in a layout

A collapsible tree of rows with icons.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `focus_line` | bool | whether a thin line of the accent runs along its top while it has the keyboard |
| `guides` | bool | whether lines run down the levels of the tree |
| `indent` | number | how far in a level of the tree is |
| `key_events` | bool | whether the keys pressed on the row that is picked are handed to the program as events, on_tree_key says what to run |
| `radius` | number | how round the corners of the box behind it are, 0 for the skin's |
| `row_height` | number | how tall a row is, 0 for as tall as a line of its text and a little |
| `takes_keys` | bool | whether it takes the keyboard when it is clicked, its arrows walking the rows |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `toggle_on_click` | bool | whether a click on a row that opens opens it, not only a click on its chevron |

### `code_editor` in a layout

Code or text to write in, with line numbers and colors.

| | Type | |
| --- | --- | --- |
| `text` | text | what is in it at the start |
| `color` | color | what it is filled with behind the code, nothing for the skin's field color |
| `check_syntax` | bool | whether the code is parsed a moment after every change and what the parser doesn't like is underlined |
| `highlight` | bool | whether the code is colored as HIDL, off for any other kind of text |
| `line_numbers` | bool | numbers the lines down the left |
| `read_only` | bool | whether the code can only be read, the caret and the selection still go about it |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `breadcrumbs` in a layout

Where something is, as a path of pieces.

| | Type | |
| --- | --- | --- |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |

### `drawing` in a layout

An empty area the program or the layout draws on itself.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `navigable` | bool | whether the wheel zooms and the middle and right buttons pan by themselves |
| `pan` | vec2 | where the middle of the drawing is from the middle of the component, in units on screen |
| `zoom` | number | how many units on screen a unit of the drawing is |

### `dock_workspace` in a layout

Dockable panes with tabs and splitters. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `chrome` | auto, none, flat, embedded, carded | show dock chrome with true, hide with false, or choose auto, none, embedded, carded or flat |
| `chrome_style` | auto, none, flat, embedded, carded | named style of docked pane chrome: auto, none, embedded, carded or flat |
| `header_height` | number | how tall each docked or floating pane header and tab strip is |
| `splitter_size` | number | how thick interactive splitters between docked panes are |

### `code` in a layout

A piece of code in its colors, to read.

| | Type | |
| --- | --- | --- |
| `text` | text | the code it shows |
| `line_numbers` | bool | numbers the lines down the left |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |

### `color_picker` in a layout

A color, picked by hue, shade and how solid it is.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `intensity` | number | the HDR brightness multiplier applied to the color, from 1 for standard range up to 4 |
| `show_alpha` | bool | whether it has a strip for how see-through the color is |
| `show_intensity` | bool | whether it shows the HDR intensity strip and gamut readout even for a standard range color |
| `on_changed` | text | the name that `on_changed` of every behaviour of the scene gets with its new value |

### `menu_bar` in a layout

A strip of menus along the top of a window.

| | Type | |
| --- | --- | --- |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |

### `status_bar` in a layout

The strip along the bottom of an editor, pieces on the left and the right.

| | Type | |
| --- | --- | --- |
| `color` | color | the color it is drawn in, the skin's own if it is left at nothing |
| `text_color` | color | the color of the words on it, the skin's own if it is left at nothing |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |

### `title_bar` in a layout

The strip along the top of a window, with its title and buttons. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `caption` | text | smaller quieter words after the title of a title bar, cut short and then left out when there isn't room |
| `document_modified` | bool | whether a dot of the accent after the title says the document has changes that are not saved |
| `height` | number | how tall the bar is when nothing in it is taller |
| `icon` | text | one of the icons every skin has, VS Code's Codicons by name (save, folder, git-branch, play), in front of the words or on its own with none. $(name) does the same in any text |
| `icon_color` | color | the color of its icon, the skin's accent if it is left at nothing |
| `icon_file` | text | an image in place of the icon, tinted with icon_color or the theme's accent |
| `pixel_sized` | bool | whether its height, title and buttons are in the window's pixels, so it doesn't grow when the UI is drawn bigger |
| `proxy_icon` | text | the icon the bar shows for the file the window stands for |
| `proxy_icon_color` | color | the color of that icon, the theme's own if it is left at nothing |
| `proxy_path` | text | the path of the file the window stands for, its proxy icon is the file when it is dragged out of the bar |
| `spacing` | number | the gap between one child and the next, below 0 for the skin's own |
| `stretch` | bool | makes every child as wide as a vertical stack, or as tall as a horizontal one |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `title` | text | what the bar says, the window's own title when it is left empty |
| `window_buttons` | bool | whether it has the window's minimise, maximise and close at its right end |

### `table` in a layout

Rows and columns of values or data.

| | Type | |
| --- | --- | --- |
| `columns` |  | how many children go side by side before a new row starts |
| `freeze_first` | bool | whether the first column stays on the left as the rest scroll across |
| `row_height` | number | how tall a row is, 0 for as tall as a line of its text and a little |
| `rows` |  | how many rows are in sight at once, the rest scroll |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |

### `form` in a layout

Names on the left and something to fill in on the right, row by row. Other parts can stand in it.

| | Type | |
| --- | --- | --- |
| `caption_width` | number | how wide the name of a field is |
| `fields` | list | what the form has a row for, a list of { key, title, kind, choices, default, unset, help, group } |
| `row_width` | number | how wide a row of it is, the name and what sets it |
| `text_scale` | number | how big its text is written, 0 for the skin's size, numbers mean sizes in Dead Revolver's font whatever the skin |
| `values` |  | what every field is set to, an object by key, a field it hasn't got unset |

### `include` in a layout

Another layout file built in here, its parts yours by name. A value without a name is its `file`.

| | Type | |
| --- | --- | --- |
| `file` | text | the layout file to build in here, from the folder of this layout, its parts found by name as if they were written here |

It has no `anchor`, `pivot`, `pos`, `size`, `fill`, `padding`, `visible`, `enabled`, `glass`, `grip_reach`, `grip_size`, `hover`, `hover_amount`, `hover_time`, `intro`, `intro_delay`, `intro_easing`, `intro_offset`, `intro_time`, `layer`, `lift`, `max_size`, `min_size`, `parent`, `preserve_focus`, `resizable`, `resize`, `scale`, `shown`, `slide`, `slide_as_unit`, `slide_time`, `tooltip`, `z`.
