# Engine API reference

## Actions

Query built-in input actions with `input.axis`, `input.held`, and `input.pressed`. Override defaults or add custom actions in `project.hor`:

```hor fragment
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
| `look_x`, `look_y` | Mouse delta and right stick, in 3D |
| `pointer_x`, `pointer_y` | Pointer coordinates (`input.pointer()` returns both) |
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

- Any binding in an action's list activates it. Redefining an action in `project.hor` replaces all default bindings for that action.
- Keyboard keys use US layout positions: `A`–`Z`, `Number0`–`Number9`, `F1`–`F25`, `Space`, `Enter`, `Tab`, `Escape`, `Left`, `Right`, `Up`, `Down`, `ShiftLeft`, `ControlLeft`, `AltLeft`, etc.
- Mouse buttons: `Mouse.Left`, `Mouse.Right`, `Mouse.Middle`, `Mouse.Button4`, `Mouse.Button5`.
- Gamepad controls use Xbox naming (`Pad.A`, `Pad.B`, `Pad.X`, `Pad.Y`, `Pad.Start`, `Pad.Back`, `Pad.LeftBumper`, `Pad.DPadUp`, `Pad.LeftTrigger`, `Pad.LeftStickUp`, `Pad.LeftStick` for stick press). Analog sticks and triggers report magnitude via `input.axis` and become `input.held` past 50%.

## Lifecycle hooks

| Hook | When called |
| --- | --- |
| `on ready` | Once when the entity enters the active scene. |
| `on fixed_tick(dt)` | Every fixed simulation step (default 60 Hz, configurable via scene `tick_rate`). |
| `on tick(dt)` | Every step after physics and animation updates (for followers such as cameras). |
| `on enable`, `on disable` | When the entity or behaviour is enabled or disabled. |
| `on destroy` | Before the entity is destroyed or the scene unloads. |
| `on quit` | Before process exit (shared 1 s budget across all `on quit` hooks). |
| `on reload(old)` | After hot-reloading the script; `old` holds the previous state. |
| `on change field(old)` | After an assignment changes `field` (`!=`); also supported on classes. |

<!-- What follows is written by a test from the table that the checker and the editor use. -->

## 2D: scenes and prefabs

### The `settings` of a scene

| | Type | Without it | |
| --- | --- | --- | --- |
| `gravity` | vec2 | `(0, -980)` | Gravity in units/s². `(0, 0)` for a top-down game. |
| `clear` | color | `0x000000` | The background color. |
| `tick_rate` | int | `60` | Number of fixed updates per second, independent of the frame rate. |

### Entity fields

| | Type | Without it | |
| --- | --- | --- | --- |
| `position` | vec2 | `(0, 0)` | Position relative to its parent. X points right, Y points up. |
| `size` | vec2 | `(1, 1)` | Width and height in world units. The size of a sprite. |
| `rotation` | angle | `0deg` | Counterclockwise rotation, for example `90deg`. |
| `scale` | vec2 | `(1, 1)` | Scale of the entity and its children. |
| `origin` | center, bottom, top, left, right, bottom_left, bottom_right, top_left, top_right | `center` | The point of the entity that is at its `position`. |
| `z_offset` | float | `0` | Draw order within a layer and order. Higher values are drawn later. |
| `inherit_parent` | bool | `true` | Whether it moves with its parent entity. |
| `layer` | layer | `default` | One of the `layers` from `project.hor`. Determines draw order and collisions. |
| `tags` | tags | `[]` | `tags` from `project.hor`, used by scripts to identify entities. |
| `enabled` | bool | `true` | Whether the entity and its children are active in the game. |
| `locked` | bool | `false` | Prevents changes in the viewport of the editor. |
| `spatial` | none | `none` | `none` for an entity without a position, for example one that only runs a script. |

## 2D: names in a script

### `me`

The entity of this behaviour.

| | Type | |
| --- | --- | --- |
| `position` | vec2 | Position relative to its parent. Y points up. |
| `world_position` | vec2 | World position. |
| `rotation` | angle | Counterclockwise rotation, for example `90deg`. |
| `scale` | vec2 | Scale of the entity and its children. |
| `enabled` | bool | Whether the entity and its children are active in the game. |
| `name` | text | The name of the entity. |
| `tags` | tags | Only to read. The `tags` of the entity. Use `player in other.tags` to check for one. |
| `id` | int | Only to read. A unique number of the entity. |
| `pose` | Pose | Position, rotation and scale combined. |

### `nodes`

The entities below `me`, if their name is unique. Use a path for nested ones: `me.Hand.Hat`.

### `scene`

The top-level entities of the scene, by name.

### `world`

All entities in the scene, for searches by tag.

| | Type | |
| --- | --- | --- |
| `query(tag: tag): list<Entity>` |  | All entities with this tag. |
| `all(kind: component): list` |  | All components of a type declared in a script, for example `world.all(SpawnPoint)`. The `entity` of each is its owner. |

### `prefabs`

The prefabs of the project, by name.

### `scenes`

The scenes of the project, by name, for `change_scene`.

### `layers`

The project's layers.

### `tags`

The project's tags.

### `actions`

The project's input actions.

### `input`

The player's input.

| | Type | |
| --- | --- | --- |
| `axis(action: action): float` |  | From -1 to 1. |
| `held(action: action): bool` |  | Whether the action is held. |
| `pressed(action: action): bool` |  | Whether the action was pressed in this tick. |
| `rumble(strength: float, time: duration)` |  | Vibrates the player's gamepad, for example `input.rumble(0.5, time: 200ms)`. `strength` is 0 to 1. |
| `next_button(): text?` |  | Waits for the next key or button, for example `let button = await input.next_button();`. Returns its name as used in `actions` of `project.hor`, or `null` for Escape. The game ignores this key press. Use `try await input.next_button() within 5s else null` for a timeout. |
| `rebind(action: action, button: text?, way?: choice)` |  | Assigns another key to an action, or another gamepad button if `button` names one. It is removed from the action that used it before. `null` changes nothing. `way` selects the direction for an action with two, for example `zoom`. The default is `plus`. |
| `reset(action: action)` |  | Resets the keys of an action to the project defaults. |
| `buttons_of(action: action, way?: choice): list<text>` |  | The current keys and buttons of an action, with names as in `project.hor`. |
| `press(action: action, value?: float)` |  | Presses an action from the next tick until `input.release`, like a player. For an axis, `value` is the amount, for example `input.press(move_x, -1)`. The default is 1. Only available in tests with a scene. |
| `release(action: action)` |  | Releases an action pressed with `input.press`. Only available in tests with a scene. |
| `pointer(): vec2` |  | Pointer position in the viewport. `(0, 0)` is the center, Y 1 is the top edge, X uses the same unit. Use `screen_to_world` of a `Camera2D` for the world position. |

### `cutscene`

Plays cutscenes.

| | Type | |
| --- | --- | --- |
| `play(task: Task, skip?: action, letterbox?: bool, controls?: bool): Task<bool>` |  | Takes control from the player while the task of an `async func` runs, for example `cutscene.play(this.crossing(), skip: confirm)`. Controls, camera and `letterbox` bars are restored when it ends for any reason. With `controls: true`, the player keeps control. The `skip` action and `stop()` run the rest immediately behind a black screen, so everything ends in its final position. `await` returns `true` if it played to the end, or `false` if it was skipped or its `task` failed. |
| `playing` | bool | Only to read. Whether a cutscene is playing. Calling `play` or `save` during that time is an error. |

### `debug`

Draws over the game during development, for one tick or for `time`. Not included in published games.

| | Type | |
| --- | --- | --- |
| `line(from: vec2, to: vec2, color?: color, time?: duration)` |  | Draws a line between two world positions. |
| `arrow(from: vec2, to: vec2, color?: color, time?: duration)` |  | Draws an arrow, for example `debug.arrow(me.position, me.position + me.body.velocity)`. |
| `circle(at: vec2, radius: float, color?: color, time?: duration)` |  | Draws the outline of a circle. |
| `box(at: vec2, size: vec2, color?: color, time?: duration)` |  | Draws the outline of a box. `at` is its center. |
| `text(at: vec2, text: dynamic, color?: color, time?: duration)` |  | Draws a value as text, for example `debug.text(me.position, this.speed)`. |

### `physics2d`

Queries of the physics world.

| | Type | |
| --- | --- | --- |
| `raycast(from: vec2, direction: vec2, distance: float, layer?: layers): Hit2D?` |  | Returns the first hit of a ray, based on the last physics step. |
| `overlap(at: vec2, radius: float, layer?: layers): list<Entity>` |  | Returns everything that overlaps a circle. |

### `pipeline`

Lighting and rendering settings of the scene, its `RenderPipeline2D`.

### `Pose`

| | Type | |
| --- | --- | --- |
| `position` | vec2 | Position relative to its parent. Y points up. |
| `rotation` | angle | Counterclockwise rotation, for example `90deg`. |
| `scale` | vec2 | Scale of the entity and its children. |

### `Hit2D`

The hit of a ray.

| | Type | |
| --- | --- | --- |
| `point` | vec2 | Only to read. World position of the hit. |
| `normal` | vec2 | Only to read. Surface normal, with length 1. |
| `distance` | float | Only to read. Distance from the start in units. |
| `entity` | Entity | Only to read. The entity that was hit. |

### `HitInfo2D`

The argument of `on_hit`.

| | Type | |
| --- | --- | --- |
| `damage` | int | Only to read. The `damage` of the `Hitbox2D`. |
| `knockback` | vec2 | Only to read. Direction and strength of the knockback. |
| `source` | Entity? | Only to read. The attacking entity, or `null` if it no longer exists. |

### Event functions of a behaviour

| | Type | |
| --- | --- | --- |
| `on_hit(hit: HitInfo2D)` |  | Called for each hit on the entity. The hit has `damage`, `knockback` and `source`. |
| `on_finished(clip: text)` |  | Called when an animation with `loop` off ends, with its name. The `Animator2D` is on this entity or one below it. |
| `on_pressed(name: text)` |  | Called when a button of a layout over the scene is pressed. `name` is the value of its `on_pressed`. Called in all behaviours of the scene that have this function. |
| `on_changed(name: text, value: dynamic)` |  | Called when a control of a layout over the scene changes, for example a slider, a switch or a list. `name` is the value of its `on_changed`, `value` the new number, text or bool. |

## 2D: components

### `Sprite2D`

An image. Its size is the `size` of the entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `asset` | asset | `""` | The image file, for example `assets/sprites/coin.png`. |
| `sprite_name` | text | `""` | The frame of a sprite sheet to show. |
| `smooth` | bool | `false` | Whether the image is filtered when scaled. Use `false` for pixel art. |
| `tint` | color | `0xffffff` | Color multiplied with the image. |
| `sorting_layer` | layer | `0` | The draw layer, from lowest to highest. A name from `layers` in `project.hor` or a number. |
| `order_in_layer` | int | `0` | Draw order within a layer. The lowest is drawn first. |
| `y_sort` | bool | `false` | Within a layer and order, draws sprites lower on the screen later. |
| `flip_x` | bool | `false` | Flips the tile horizontally |
| `flip_y` | bool | `false` | Flips the tile vertically |
| `visible` | bool | `true` | Whether it is visible. |
| `tiled` | bool | `false` | Repeats the image at its own size instead of stretching it. |
| `blend_mode` | alpha, additive, multiply, premultiplied, replace | `alpha` | Blend mode. |
| `nine_slice_border` | vec4 | `(0, 0, 0, 0)` | Left, top, right and bottom margins in image pixels. Corners aren't scaled. |
| `cast_shadows` | bool | `false` | Whether it casts shadows. |
| `shadow_footprint` | float | `1` | Fraction of its height that casts shadows, from the bottom. `1` is the full height. |
| `flash_lights` | bool | `false` | Whether a flash of the sprite also emits light. |
| `normal_map` | asset | `""` | A normal map, green up. |
| `orm_map` | asset | `""` | A texture with occlusion in red, roughness in green and metallic in blue. |
| `emissive_map` | asset | `""` | A texture of the emitted light. |
| `roughness` | float | `1` | `0` is smooth, `1` is rough. Multiplied with green of the ORM map. |
| `metallic` | float | `0` | `0` is non-metal, `1` is metal. Multiplied with blue of the ORM map. |
| `normal_strength` | float | `1` | Strength of the normal map. `1` is unchanged. |
| `emissive` | color | `0x000000` | Color of the light the whole sprite emits. `0xffffff` uses its own colors. |
| `emissive_strength` | float | `1` | Brightness of the emitted light: up to `1` for `emissive`, up to `4` for `emissive_map`. |

### `Animator2D`

Plays animations of the sprite sheet or Aseprite file of the `Sprite2D` on the same entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `clip` | text | `""` | Name of the animation. By default, the animation of the sprite's image, if it has several frames. Setting it changes the animation immediately. |
| `speed` | float | `1` | `2` plays twice as fast. |
| `loop` | bool | `true` | Repeats the animation. If off, it keeps the last frame and calls `on_finished`. |
| `playing` | bool | `true` | If off, the current frame is held. |
| `time` | float | | Time since the start of the animation in seconds. Set it to seek, `0` to restart. |
| `play(clip: text)` |  | | Changes the animation. Has no effect if it is already playing, so it can be called in every tick. |
| `stop()` |  | | Pauses at the current frame. Resume with `playing = true`. |

### `Text2D`

Text in the world.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `text` | text | `""` | The text to show. |
| `font` | asset | `""` | The font file. By default, the engine font. |
| `scale` | float | `1` | Font size as a multiple of 16 units. Use `size` for units. |
| `size` | float | `16` | Font size in world units. |
| `color` | color | `0xffffff` | The color, for example `0xff8a30`. |
| `alignment` | left, center, right | `center` | The alignment of the text relative to the entity. |
| `sorting_layer` | layer | `0` | The draw layer, from lowest to highest. A name from `layers` in `project.hor` or a number. |
| `order_in_layer` | int | `0` | Draw order within a layer. The lowest is drawn first. |
| `offset` | vec2 | `(0, 0)` | Offset along the axes of the entity. Y points up. |

### `CharacterBody2D`

A body moved by a script. It collides with walls and floors.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `velocity` | vec2 | | In units per second. |
| `size` | vec2 | `(1, 1)` | Width and height of the body. |
| `top_down` | bool | `false` | For top-down games: moves in all directions without gravity. |
| `mass` | float | `1` | Mass relative to other bodies. |
| `max_speed` | float | `90` | Running speed in units per second. |
| `acceleration` | float | `620` | Acceleration. |
| `deceleration` | float | `760` | Deceleration. |
| `jump_speed` | float | `215` | Initial speed of a jump. |
| `gravity_scale` | float | `1` | Factor for the gravity of the scene. |
| `on_floor(): bool` |  | | Whether it stands on something. |
| `on_wall(): bool` |  | | Whether it touches something at its side. |

### `RigidBody2D`

A body moved by physics.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `mass` | float | `1` | Forces have no effect on a body without mass. |
| `restitution` | float | `0.3` | Bounciness. `1` keeps the full speed. |
| `linear_damping` | float | `0` | Air resistance. |
| `gravity_scale` | float | `1` | Factor for the gravity of the scene. |
| `max_fall_speed` | float | `0` | Maximum falling speed. `0` is unlimited. |
| `friction` | float | `0` | Friction on contact. |
| `kind` | static, dynamic, kinematic | `dynamic` | `static` never moves, `dynamic` is moved by physics and `kinematic` by a script. |
| `box_size` | vec2 | `(0, 0)` | Width and height of a collision box. Use `(0, 0)` if the body has its own colliders. |
| `offset` | vec2 | `(0, 0)` | Offset from the entity. |
| `character_contacts` | bool | `false` | Stops exactly at obstacles, like a character. |
| `continuous` | bool | `false` | For small, fast objects that could otherwise pass through a wall between two steps. |
| `ignore_one_way` | bool | `false` | Whether it can pass through one-way platforms. |
| `collision_group` | int | `0` | Bodies in the same group don't collide. `0` is no group. |
| `layer` | layers | `[1]` | The layers it is in: a name from `layers`, a list of names, or a bit mask. |
| `mask` | layers | `all` | The layers it collides with: a name from `layers`, a list of names, or a bit mask. |
| `fixtures` | list | | Only to read. Its colliders. |
| `apply_impulse(impulse: vec2)` |  | | Applies an impulse to a dynamic body. With twice the `mass`, it gains half the speed. |

### `Collider2D`

A shape for collisions, or a sensor that detects contacts.

| | Type | Without it | |
| --- | --- | --- | --- |
| `shape` | box, circle | `box` | Prevents a box from rotating. |
| `offset` | vec2 | `(0, 0)` | Offset of its center from the entity. |
| `size` | vec2 | `(1, 1)` | Width and height. |
| `sensor` | bool | `false` | Detects contacts without blocking. |
| `one_way` | bool | `false` | A platform that can be passed from below and stood on from above. |
| `tag` | text | `""` | A name to identify the collider. |
| `enabled` | bool | `true` | Whether it is active. |

### `Hitbox2D`

Damages what it touches, for example a blade, a fist or spikes.

| | Type | Without it | |
| --- | --- | --- | --- |
| `shape` | box, circle | `box` | Prevents a box from rotating. |
| `rect` | vec4 | `(-0.5, -0.5, 1, 1)` | x, y, width and height, instead of `offset` and `size`. |
| `offset` | vec2 | `(0, 0)` | Offset of its center from the entity. |
| `size` | vec2 | `(1, 1)` | Width and height. A circle uses the smaller value. |
| `layer` | layers | `[1]` | The layers it is in: a name from `layers`, a list of names, or a bit mask. |
| `mask` | layers | `all` | The layers it hits: a name from `layers`, a list of names, or a bit mask. |
| `active` | bool | `true` | Whether it is active. |
| `enabled` | bool | `true` | Whether it is active. |
| `damage` | int | `0` | Damage of a hit. |
| `knockback` | vec2 | `(0, 0)` | Knockback of a hit. |
| `one_shot` | bool | `false` | Whether it is disabled after the first hit. |
| `on_hit` | event | |  |

### `Hurtbox2D`

An area that can be damaged by a `Hitbox2D`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `shape` | box, circle | `box` | Prevents a box from rotating. |
| `rect` | vec4 | `(-0.5, -0.5, 1, 1)` | x, y, width and height, instead of `offset` and `size`. |
| `offset` | vec2 | `(0, 0)` | Offset of its center from the entity. |
| `size` | vec2 | `(1, 1)` | Width and height. A circle uses the smaller value. |
| `layer` | layers | `[1]` | The layers it is in: a name from `layers`, a list of names, or a bit mask. |
| `mask` | layers | `all` | The layers that can damage it: a name from `layers`, a list of names, or a bit mask. |
| `active` | bool | `true` | Whether it can be hit. |
| `enabled` | bool | `true` | Whether it is active. |
| `on_hurt` | event | |  |

### `Camera2D`

The camera of the player.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `active` | bool | `true` | Whether this is the active camera. |
| `position` | vec2 | `(0, 0)` | Center of the viewport in the world. By default, the camera starts at its entity. |
| `follow` | text | `""` | Name of the entity to follow. Empty to move the camera with a script or not at all. |
| `offset` | vec2 | `(0, 0)` | Offset from the followed entity. |
| `zoom` | float | `1` | Visible fraction of the view. `0.5` shows half of it at twice the size. |
| `rotation` | angle | `0deg` | Counterclockwise rotation, for example `90deg`. |
| `viewport` | vec2 | `(1280, 720)` | Visible world size at a zoom of 1, in units. |
| `world_bounds` | vec4 | `(0, 0, 0, 0)` | x, y, width and height of the area the camera stays in. `(0, 0, 0, 0)` is unlimited. |
| `pixel_snap` | float | `0` | Rounds the position to multiples of this many units. `0` is off. |
| `damping` | float | `8` | Speed of following. `0` is immediate, otherwise higher is faster. |
| `deadzone` | vec2 | `(0, 0)` | Distance the target can move before the camera follows. |
| `pixel_snap_anchor` | vec2 | `(0, 0)` | Origin of the `pixel_snap` grid. |
| `lookahead` | vec2 | `(0, 0)` | Distance the camera looks ahead of a moving target. |
| `shake_frequency` | float | `28` | Frequency of a shake. |
| `shake(strength: float, time: duration)` |  | | Shakes the view by up to `strength` units, fading out over `time`, for example `me.view.shake(4, time: 300ms)`. |
| `show(fade?: duration, ease?: choice): Task<bool>` |  | | Makes this camera active and deactivates the previous one. With `fade`, the view blends within that time, for example `scene.Door.eye.show(fade: 800ms)`. Without it, the view cuts. `await` returns `true` when finished, or `false` if another camera was shown first. |
| `world_to_screen(place: vec2): vec2?` |  | | Converts a world position to viewport coordinates. `(0, 0)` is the center and Y 1 the top edge, as in `input.pointer()`. Returns `null` if this camera isn't in use. |
| `screen_to_world(point: vec2): vec2?` |  | | Converts viewport coordinates to a world position, for example `me.view.screen_to_world(input.pointer())`. |

### `Tilemap2D`

A map created in Tiled.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `asset` | asset | `""` | The `.tmx` file. |
| `origin` | vec2 | `(0, 0)` | Offset from the entity. |
| `opacity` | float | `1` | `0` is transparent. |
| `snap_parallax` | bool | `false` | Moves parallax layers in whole units only. |
| `parallax_origin` | vec2 | | Only to read.  |
| `sorting_layer` | layer | `-1` | The draw layer, from lowest to highest. A name from `layers` in `project.hor` or a number. |
| `order_in_layer` | int | `0` | Draw order within a layer. The lowest is drawn first. |
| `foreground_layer` | layer | `1` | The sorting layer of foreground tiles. |
| `collision` | bool | `false` | Whether the tiles have colliders. |
| `cast_shadows` | bool | `true` | Whether the tiles cast shadows. |
| `silhouette_shadows` | bool | `true` | Shadows use the shape of the tile image instead of its square. |
| `emit_lights` | bool | `true` | Whether the lights of the map are on. |
| `animation_speed` | float | `1` | `2` plays animated tiles twice as fast. |
| `geometry_occlusion` | bool | | Only to read.  |
| `geometry_occlusion_reach` | float | | Only to read.  |
| `geometry_occlusion_strength` | float | | Only to read.  |

### `Light2D`

A light.

| | Type | Without it | |
| --- | --- | --- | --- |
| `type` | point, spot, directional | `point` | `point` shines in all directions, `spot` in a cone, and `directional` everywhere from one side, like the sun. |
| `offset` | vec2 | `(0, 0)` | Offset of the light from the entity. |
| `range` | float | `128` | Range in units. |
| `intensity` | float | `1` | Brightness. |
| `direction` | angle | `-90deg` | Direction of a spot or directional light. `0deg` is right, `-90deg` is down. |
| `outer_angle` | angle | `45deg` | Half angle of the cone, as for a `SpotLight3D`. `45deg` creates a cone of `90deg`. |
| `cone_softness` | float | `0.5` | Softness of the cone's edge, from `0` to `1`. |
| `shadow_distance` | float | `400` | Maximum shadow length of a directional light, in units. |
| `height` | float | `48` | Height above the scene. Low lights make normal maps more visible. |
| `softness` | float | `0` | Size of the light source. Larger sources have softer shadows. |
| `bounce` | float | `1` | Strength of its bounced light with path tracing. |
| `glow` | float | `0` | Light scattered in the air around it. |
| `flicker` | float | `0` | Strength of flickering, like a flame. |
| `falloff` | float | `2` | Falloff towards its range. |
| `sprite_shadow` | float | `1` | Darkness of sprite shadows, from `0` to `1`. |
| `enabled` | bool | `true` | Whether the light is on. |
| `cast_shadows` | bool | `true` | Whether it casts shadows. |
| `color` | color | `0xffffff` | The color, for example `0xff8a30`. |

### `ParticleEmitter2D`

Emits particles, for example sparks, smoke or rain.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `emitting` | bool | `true` | Whether it emits particles at its rate. Doesn't affect `burst`. |
| `rate` | float | `0` | Particles per second. With `0`, only `burst` emits particles. |
| `burst_at_start` | int | `0` | Number of particles emitted when the entity appears. |
| `lifetime` | float | `2.5` | Lifetime of a particle in seconds. |
| `speed` | float | `32` | In units per second. |
| `spread` | angle | `360deg` | Spread around `direction`. `360deg` is all directions. |
| `direction` | vec2 | `(0, 1)` | Direction of movement. |
| `gravity` | vec2 | `(0, 0)` | Gravity in units/s². |
| `particle_size` | float | `1` | Half the width of a particle, in units. |
| `max_particles` | int | `1024` | Maximum number of particles. |
| `asset` | asset | `""` | The particle image. By default, particles are dots. |
| `visible` | bool | `true` | Whether they are visible. |
| `steady` | bool | `false` | Uses the same speed for all particles. |
| `space` | world, local | `world` | `world` keeps particles in place when the entity moves, `local` moves them with it. |
| `stretch` | float | `0` | Stretches particles by their speed, as seconds of movement. |
| `max_stretch` | float | `32` | Maximum length with `stretch`, in units. |
| `start_color` | color | `0xffffff` | Color at the start of their lifetime. |
| `end_color` | color | `0xffffff` | Color at the end of their lifetime. |
| `start_emissive_strength` | float | `0` | Emitted light at the start of their lifetime. |
| `end_emissive_strength` | float | `0` | Emitted light at the end of their lifetime. |
| `lights` | bool | `true` | Whether glowing particles light their surroundings. |
| `sorting_layer` | layer | `0` | The draw layer, from lowest to highest. A name from `layers` in `project.hor` or a number. |
| `order_in_layer` | int | `0` | Draw order within a layer. The lowest is drawn first. |
| `blend_mode` | alpha, additive, multiply, premultiplied, replace | `alpha` | Blend mode. Use `additive` for fire and sparks. |
| `seed` | int | `24301` | Random seed. The same number creates the same particles. |
| `burst(count: int)` |  | | Emits a number of particles at once, independent of `rate` and `emitting`. |

### `AudioSource2D`

A sound with a position.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `audio` | asset | `""` | The sound file, for example `assets/audio/jump.wav`. |
| `bus` | music, effects, interface | `effects` | The volume setting that controls it. |
| `volume` | float | `1` | `0` is silent. |
| `pitch` | float | `1` | `2` is one octave higher and twice as fast. |
| `loop` | bool | `false` | Repeats the sound. |
| `autoplay` | bool | `false` | Starts with the scene. |
| `spatialize` | bool | `true` | Volume and stereo position depend on the distance and direction. Use `false` for music. |
| `min_distance` | float | `64` | Distance up to which it has full volume, in units. |
| `max_distance` | float | `800` | Distance from which it is silent. |
| `pan_spread` | float | `400` | Horizontal distance at which it is only heard on one side. |
| `rolloff` | linear, logarithmic | `linear` | Volume curve between the two distances. |
| `play()` |  | | Starts the sound. |
| `stop()` |  | | Stops the sound. |

### `AudioListener2D`

The position from which sounds are heard.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |

### `SpawnPoint2D`

A start position.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `slot` | int | `0` | The player that starts here. `0` is player one. |
| `facing` | int | `0` | `1` is right, `-1` is left, `0` is decided by the game. |
| `active` | bool | `true` | Whether it is used. |

### `RenderPipeline2D`

Lighting and rendering settings of the scene. The first enabled one is used.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `preset` | unlit, direct, pbr, pathtraced, cinematic | `pbr` | Sets lighting, shadows, rays, bloom and tone mapping together. Fields set after it override it. |
| `lighting_mode` | unlit, direct, pbr, pathtraced | `pbr` | `unlit` draws sprites without lighting, `direct` adds lights and shadows, `pbr` uses sprite material maps, and `pathtraced` adds bounced light. |
| `ambient` | color | `0xffffff` | The color of the ambient light. |
| `ambient_intensity` | float | `0.25` | Brightness of `ambient`. |
| `shadows` | bool | `true` | Whether shadows are cast. |
| `shadow_softness` | float | `0` | Increases the size of every light for softer shadows, in units. |
| `gi_rays` | int | `4` | Rays per point for path tracing: 4, 16 or 64. |
| `gi_bounces` | int | `4` | Number of light bounces for path tracing. |
| `gi_intensity` | float | `1` | Strength of path-traced light. |
| `gi_scale` | float | `0.5` | Resolution of path-traced light as a fraction of the viewport, from `0.1` to `1`. Lower is faster. |
| `bloom` | bool | `false` | Adds a glow to bright areas. |
| `bloom_intensity` | float | `0.35` | Strength of the bloom. |
| `bloom_threshold` | float | `0.8` | Minimum brightness for bloom. |
| `tonemap` | none, reinhard, aces, agx | `none` | The tone mapping curve. |
| `exposure` | float | `1` | Factor for the overall brightness. |
| `set_preset(name: choice): bool` |  | | Sets lighting, shadows, rays, bloom and tone mapping together. Returns `false` for an unknown name. |
| `is_preset(name: choice): bool` |  | | Whether this preset was set last. |
| `set_lighting_mode(mode: choice)` |  | | Same as setting `lighting_mode`. |
| `set_pathtracing(enabled: bool, rays: int, bounces: int)` |  | | Switches between `pathtraced` and `pbr`, and sets `gi_rays` and `gi_bounces`. |
| `set_shadows(enabled: bool, softness: float)` |  | | Sets `shadows` and `shadow_softness`. |
| `set_ambient(color: color, intensity: float)` |  | | Sets `ambient` and `ambient_intensity`. |
| `set_bloom(enabled: bool, intensity: float, threshold: float)` |  | | Sets `bloom`, `bloom_intensity` and `bloom_threshold`. |
| `set_tonemap(name: choice)` |  | | Same as setting `tonemap`. |
| `set_exposure(exposure: float)` |  | | Same as setting `exposure`. |

### `CanvasLayer`

A layout drawn over the game, for example a HUD.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `layout` | asset | `""` | The layout file, for example `layouts/hud.layout.hor`. |
| `order` | int | `0` | Higher values are drawn on top. |
| `visible` | bool | `true` | Whether it is visible. |
| `menu` | bool | `false` | While visible, arrow keys, Enter, Space and the gamepad control the layout instead of the game. |

## 3D: scenes and prefabs

### The `settings` of a scene

| | Type | Without it | |
| --- | --- | --- | --- |
| `gravity` | vec3 | `(0, -9.81, 0)` | Gravity in m/s². |
| `clear` | color | `0x000000` | The background color. |
| `tick_rate` | int | `60` | Number of fixed updates per second, independent of the frame rate. |

### Entity fields

| | Type | Without it | |
| --- | --- | --- | --- |
| `position` | vec3 | `(0, 0, 0)` | Position relative to its parent, in meters. Y points up, -Z is forward. |
| `rotation` | vec3 | `(0, 0, 0)` | Pitch, yaw and roll in degrees, as numbers without a unit. |
| `scale` | vec3 | `(1, 1, 1)` | Scale of the entity and its children. |
| `loading` | auto, always, near | `auto` | When it is in memory in a scene larger than 1 km. `auto` loads static objects near the camera, and always keeps objects that move, run a script or are named by one. `always` keeps it everywhere. `near` loads it near the camera even if it moves. |
| `layer` | layer | `default` | One of the `layers` from `project.hor`. Determines draw order and collisions. |
| `tags` | tags | `[]` | `tags` from `project.hor`, used by scripts to identify entities. |
| `enabled` | bool | `true` | Whether the entity and its children are active in the game. |
| `locked` | bool | `false` | Prevents changes in the viewport of the editor. |
| `spatial` | none | `none` | `none` for an entity without a position, for example one that only runs a script. |

## 3D: names in a script

### `me`

The entity of this behaviour.

| | Type | |
| --- | --- | --- |
| `position` | vec3 | Position relative to its parent. Short for `transform.position`. |
| `world_position` | vec3 | World position. |
| `rotation` | vec3 | Pitch, yaw and roll in degrees, as numbers. Short for `transform.rotation`. To rotate by an angle, use `transform.orientation`. |
| `scale` | vec3 | Short for `transform.scale`. |
| `transform` | Transform3D | Position, rotation and scale relative to its parent. |
| `pose` | Pose3D | The transform with the names used by 2D scripts. |
| `enabled` | bool | Whether the entity and its children are active in the game. |
| `name` | text | Only to read.  |
| `tags` | tags | Only to read. The tags of the entity. Use `player in other.tags` to check for one. |
| `id` | int | Only to read.  |

### `nodes`

The entities below `me`, if their name is unique. Use a path for nested ones: `me.Hand.Hat`.

### `scene`

The top-level entities of the scene, by name.

### `world`

Everything in the scene.

| | Type | |
| --- | --- | --- |
| `query(tag: tag): list<Entity>` |  | All entities with this tag. |
| `all(kind: component): list` |  | All components of a type declared in a script, for example `world.all(SpawnPoint)`. The `entity` of each is its owner. |
| `load_around(place: vec3): Task<bool>` |  | Loads the part of a large scene around a place before something goes there, for example `await world.load_around(scene.Gate.position);`. `await` returns `true` when it is loaded, or `false` if it couldn't be. Returns immediately in a scene that is loaded as a whole. |

### `prefabs`

The prefabs of the project, by name.

### `environments`

The environment presets of the project, by name, for `environment.blend_to`.

### `materials`

The material files of the project, by name, for `Material3D.material`.

### `garments`

The garments of the project, by name, for `Outfit3D.wear`.

### `scenes`

The scenes of the project, by name, for `change_scene`.

### `layers`

The project's layers.

### `tags`

The project's tags.

### `actions`

The project's input actions.

### `input`

The player's input.

| | Type | |
| --- | --- | --- |
| `axis(action: action): float` |  | From -1 to 1. `look_x` and `look_y` are the mouse movement since the last tick in pixels. |
| `held(action: action): bool` |  | Whether the action is held. |
| `pressed(action: action): bool` |  | Whether the action was pressed in this tick. |
| `rumble(strength: float, time: duration)` |  | Vibrates the player's gamepad, for example `input.rumble(0.5, time: 200ms)`. `strength` is 0 to 1. |
| `next_button(): text?` |  | Waits for the next key or button, for example `let button = await input.next_button();`. Returns its name as used in `actions` of `project.hor`, or `null` for Escape. The game ignores this key press. Use `try await input.next_button() within 5s else null` for a timeout. |
| `rebind(action: action, button: text?, way?: choice)` |  | Assigns another key to an action, or another gamepad button if `button` names one. It is removed from the action that used it before. `null` changes nothing. `way` selects the direction for an action with two, for example `zoom`. The default is `plus`. |
| `reset(action: action)` |  | Resets the keys of an action to the project defaults. |
| `buttons_of(action: action, way?: choice): list<text>` |  | The current keys and buttons of an action, with names as in `project.hor`. |
| `press(action: action, value?: float)` |  | Presses an action from the next tick until `input.release`, like a player. For an axis, `value` is the amount, for example `input.press(move_x, -1)`. The default is 1. Only available in tests with a scene. |
| `release(action: action)` |  | Releases an action pressed with `input.press`. Only available in tests with a scene. |
| `pointer(): vec2` |  | Pointer position in the viewport. `(0, 0)` is the center, Y 1 is the top edge, X uses the same unit. The center while the mouse is captured. |
| `capture_mouse(on: bool)` |  | Captures and hides the pointer. |

### `cutscene`

Plays cutscenes.

| | Type | |
| --- | --- | --- |
| `play(task: Task, skip?: action, letterbox?: bool, controls?: bool): Task<bool>` |  | Takes control from the player while the task of an `async func` runs, for example `cutscene.play(this.crossing(), skip: confirm)`. Controls, camera and `letterbox` bars are restored when it ends for any reason. With `controls: true`, the player keeps control. The `skip` action and `stop()` run the rest immediately behind a black screen, so everything ends in its final position. `await` returns `true` if it played to the end, or `false` if it was skipped or its `task` failed. |
| `playing` | bool | Only to read. Whether a cutscene is playing. Calling `play` or `save` during that time is an error. |

### `physics3d`

Queries of the physics world, and explosions.

| | Type | |
| --- | --- | --- |
| `raycast(from: vec3, direction: vec3, distance: float, layer?: layers): Hit3D?` |  | Returns the first hit of a ray, based on the last physics step. |
| `sweep_capsule(from: vec3, direction: vec3, distance: float, radius: float, height: float, layer?: layers): Hit3D?` |  | Returns the first hit of an upright capsule moved along a path. |
| `sweep_sphere(from: vec3, direction: vec3, distance: float, radius: float, layer?: layers): Hit3D?` |  | Returns the first hit of a sphere moved along a path. |
| `overlap(at: vec3, radius: float, layer?: layers): list<Entity>` |  | Returns everything that overlaps a sphere. |
| `explode(at: vec3, radius: float, impulse: float)` |  | Creates an explosion that pushes all bodies within the radius and breaks entities with a `Breakable3D`. `impulse` is the impulse per square meter at the center, in newton seconds. It decreases with the distance, so larger surfaces get more of it. |

### `pipeline3d`

How the scene is rendered.

| | Type | |
| --- | --- | --- |
| `soft_motion` | bool | Whether animated characters use soft motion. Switching off blends back to the plain skinned pose. The initial value comes from the project and defaults to true. |
| `soft_flashes` | bool | Fades lightning in and out instead of flashing. Fast flashes can trigger seizures in people with photosensitive epilepsy, so offer this as an option to players. |
| `debug_view` | lit, clusters, culling, triangles, lod, overdraw, normals, roughness_metallic, lighting | What is rendered. |
| `set_preset(name: choice): bool` |  |  |

### `environment`

The `Environment3D` of the scene: sky, light, fog, wind, weather and camera settings, for example `environment.fog.density = 0.02;`.

Has the same members as [`Environment3D`](#environment3d).

### `weather`

The current weather of the scene. The groups `weather` and `wind` of the `Environment3D` contain the target values.

| | Type | |
| --- | --- | --- |
| `wind` | float | Current wind strength, from 0 (none) to 1 (gale). Like all values here, changes apply immediately when set. |
| `wind_direction` | angle | Current wind direction around the y axis. |
| `gusts` | float | Current strength of gusts, from 0 (steady wind) to 1. |
| `rain` | float | Current rain, from 0 to 1. |
| `snow` | float | Current snowfall, from 0 to 1. |
| `clouds` | float | Current cloud cover, from 0 to 1. |
| `temperature` | float | Temperature in °C. |
| `fog` | float | Current density of ground mist, from 0 to 1. |
| `thunder` | float | Current frequency of automatic lightning, from 0 to 1. |
| `dry_time` | float | Time in seconds until soaked ground is dry. |
| `wetness` | float | Only to read. Wetness of the ground under the open sky, from 0 (dry) to 1 (soaked). |
| `puddles` | float | Only to read. Fill level of puddles, from 0 to 1. Changes more slowly than the wetness of the ground. |
| `snow_depth` | float | Only to read. Snow depth on the ground in meters. |
| `change(wind?: float, wind_direction?: angle, gusts?: float, rain?: float, snow?: float, clouds?: float, temperature?: float, fog?: float, thunder?: float, time?: duration): Task<bool>` |  | Changes the weather, for example `weather.change(rain: 0.8, clouds: 1, time: 20s)`. Values that aren't given stay unchanged. Without `time`, the change is immediate. `await` returns `true` when finished, or `false` if something else changed one of the values. |
| `lightning(at?: vec3)` |  | Triggers lightning at a position, or at a random position around the camera. At cloud height (about 1000 meters), it stays inside the clouds. Thunder follows with a delay of one second per 343 meters. See `pipeline3d.soft_flashes` for players who are sensitive to flashes. |
| `wind_at(place: vec3): vec3` |  | Wind at a world position in m/s, including gusts. Walls aren't taken into account. |
| `reaches(place: vec3): bool` |  | Whether a position is under the open sky, so rain and snow reach it. Moving objects don't count as a roof. Costs one ray cast. |

### `water3d`

Queries of the lakes, pools and rivers of the scene.

| | Type | |
| --- | --- | --- |
| `at(place: vec3): WaterAt?` |  | The water at a world position, or `null`. Positions above a lake don't count. |
| `surface_height(place: vec3): float?` |  | Height of the water surface at a position, including waves, as world `y`. Uses the water at the position or the next one below. `null` if there is none. |

### `Transform3D`

| | Type | |
| --- | --- | --- |
| `position` | vec3 | Position relative to its parent. |
| `rotation` | vec3 | Pitch, yaw and roll in degrees, as numbers. To rotate by an angle, use `orientation`. |
| `orientation` | quat | The rotation as a quaternion, for use with angles, for example `quat.axis_angle(vec3(0, 1, 0), 90deg)`. |
| `scale` | vec3 |  |
| `forward` | vec3 | Only to read. The -Z direction, with length 1. |
| `right` | vec3 | Only to read. The X direction, with length 1. |
| `up` | vec3 | Only to read. The Y direction, with length 1. |
| `matrix` | mat4 | Only to read. Position, rotation and scale combined. |

### `WearEffect3D`

One effect in `wear.effects` of a `Material3D`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `effect` | scratches, scuffs, worn_edges, creases, cracks, stains, dust, rust, peeling_paint | `scratches` | Kind of wear. |
| `preset` | light, used, old | `used` | Strength of the effect. Sets every field that isn't written. |
| `enabled` | bool | `true` | Whether the effect is visible. |
| `place` | everywhere, edges, joints, low, high, paint | `null` | Where the effect is: `edges` on convex edges, `joints` between two bones, `low` near the bottom of the object, `high` on surfaces that face up, `paint` only where wear is painted. By default, depends on `effect`. |
| `amount` | float? | `null` | Coverage at full wear, from 0 to 1. |
| `size` | float? | `null` | Width of a scratch, or distance between two cracks, creases or spots, in meters. |
| `length` | float? | `null` | Length of scratches and creases in meters. |
| `direction` | angle? | `null` | Direction of scratches and creases from the U direction of the UVs. |
| `spread` | float? | `null` | Random deviation from `direction`, from 0 to 1 (any direction). |
| `depth` | float? | `null` | Depth in meters. |
| `color` | color? | `null` | Color of the exposed surface. By default, depends on `effect` and the `surface` of the material. |
| `roughness` | float? | `null` | Roughness of the exposed surface, from 0 to 1. |
| `metallic` | float? | `null` | 1 if the exposed surface is metal, otherwise 0. By default, 1 for materials with `surface: metal`. |
| `opacity` | float? | `null` | Opacity, from 0 to 1. Metal is always opaque. |
| `seed` | int | `0` | Selects another random pattern. |
| `mask` | asset | `""` | Grayscale texture that covers one repeat. The effect is only visible where it is white. |

### `Pose3D`

| | Type | |
| --- | --- | --- |
| `position` | vec3 |  |
| `rotation` | vec3 |  |
| `scale` | vec3 |  |

### `Hit3D`

The hit of a ray or sweep.

| | Type | |
| --- | --- | --- |
| `point` | vec3 | Only to read. World position of the hit. |
| `normal` | vec3 | Only to read. Surface normal, with length 1. |
| `distance` | float | Only to read. Distance from the start in meters. |
| `entity` | Entity | Only to read. The entity that was hit. |
| `surface` | stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | Only to read. Surface type at that point, for example `metal`, or `null` if unknown. |

### `Ray3D`

The result of `screen_to_ray` of a `Camera3D`.

| | Type | |
| --- | --- | --- |
| `from` | vec3 | Only to read. The start in the world. |
| `direction` | vec3 | Only to read. The direction, with length 1. |

### `GroundUnder`

The ground at a position.

| | Type | |
| --- | --- | --- |
| `name` | text | Only to read. Name of the dominant `TerrainLayer3D`. Empty where the base layer has no name. |
| `paint` | base, red, green, blue | Only to read. The `paint` of that layer. |
| `weight` | float | Only to read. Weight of the layer, up to 1. |
| `surface` | stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | Only to read. Surface type of the layer, for example `gravel`, or `null` if unknown. |

### `Contact3D`

The argument of `on_contact`.

| | Type | |
| --- | --- | --- |
| `entity` | Entity | Only to read. The other entity, or `null` if the contact ended because it no longer exists. |
| `began` | bool | Only to read. Whether the contact begins. Off when it ends. |
| `sensor` | bool | Only to read. Whether one of the two is a sensor. |
| `point` | vec3 | Only to read. World position of the contact. |
| `normal` | vec3 | Only to read. Contact normal, away from the other entity, with length 1. |
| `surface` | stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | Only to read. Surface type of the other entity at that point, for example `metal`, or `null` if unknown. |

### `WaterAt`

The result of `at` of `water3d`.

| | Type | |
| --- | --- | --- |
| `depth` | float | Only to read. Distance from the position up to the surface, in meters. |
| `entity` | Entity | Only to read. The entity with the `Water3D` or `River3D`. |

### `WaterTouch3D`

The argument of `on_water`.

| | Type | |
| --- | --- | --- |
| `entity` | Entity | Only to read. The entity with the `Water3D` or `River3D`, or `null` if it no longer exists. |
| `began` | bool | Only to read. Whether it entered the water. Off when it left the water. |
| `point` | vec3 | Only to read. The world position. |
| `speed` | float | Only to read. Vertical speed at the surface in m/s, before the water slowed it down. |

### `Impact3D`

The argument of `on_break`.

| | Type | |
| --- | --- | --- |
| `entity` | Entity | Only to read. The entity that hit it, or `null` for an explosion or `shatter`. |
| `point` | vec3 | Only to read. The world position. |
| `impulse` | float | Only to read. Impulse in newton seconds. 0 for parts that fall later because they lost their support. |
| `chunks` | int | Only to read. Number of chunks that broke off. |

### Event functions of a behaviour

| | Type | |
| --- | --- | --- |
| `on_contact(contact: Contact3D)` |  | Called when a contact with the entity begins or ends. The contact has `entity` (the other one), `began`, `sensor`, `point`, `normal` and `surface`. |
| `on_water(touch: WaterTouch3D)` |  | Called when the entity enters or leaves water, not for each wave. The touch has `entity` (the water), `began`, `point` and `speed`. |
| `on_break(impact: Impact3D)` |  | Called when a part of a `Breakable3D` breaks off. Can be called several times. The impact has `entity` (the one that hit it), `point`, `impulse` and `chunks`. |
| `on_finished(clip: text)` |  | Called when an animation with `loop` off ends, with its name. The `Animator3D` is on this entity or one below it. |
| `on_animation_event(name: text)` |  | Called for each named event of an animation, listed in `events` of `figure.clips.hor`. The `Animator3D` is on this entity or one below it. |
| `on_ragdoll(state: choice)` |  | Called when the `state` of a `Ragdoll3D` changes: `falling`, `lying`, `rising` or `up`. It is on this entity or one below it. Without a clip for getting up, `up` follows immediately. |
| `on_navigation(state: choice)` |  | Called when the `state` of a `NavMeshAgent3D` changes: `standing`, `moving` or `stuck`. It is on this entity or one below it. |
| `on_locomotion(state: choice)` |  | Called when the `state` of a `Locomotion3D` changes: `standing`, `moving`, `stumbling` or `down`. It is on this entity or one below it. |
| `on_day_phase(phase: choice)` |  | Called on every entity when the phase of the day changes in an environment with `time_of_day`: `night`, `dawn`, `day` or `dusk`. `environment.day_phase` is the current one. |
| `on_pressed(name: text)` |  | Called when a button of a layout over the scene is pressed. `name` is the value of its `on_pressed`. Called in all behaviours of the scene that have this function. |
| `on_changed(name: text, value: dynamic)` |  | Called when a control of a layout over the scene changes, for example a slider, a switch or a list. `name` is the value of its `on_changed`, `value` the new number, text or bool. |

## 3D: components

### `Mesh3D`

A mesh from a `.glb`, `.gltf` or `.obj` file.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `asset` | asset | `""` | The mesh file. |
| `cast_shadows` | on, off, only | `on` | Whether it casts shadows. `only` casts shadows without drawing the mesh in cameras, reflections, or light probes. |
| `visible` | bool | `true` | Whether it is visible. |
| `lod_bias` | float | `0` | LOD bias in powers of two. 1 allows twice the error, -1 half of it. |
| `tint` | color | `0xffffff` | Color multiplied with its materials. |
| `wind` | none, grass, bush, tree | `none` | Movement in the `wind` of the `Environment3D`: like grass, a bush, or a tree with a stiff trunk. Its y axis must point up. No movement at a wind `strength` of 0. |
| `sway` | float | `1` | Strength of the movement in the `wind`, from 0 to 4. 1 is normal. |

### `Animator3D`

Plays animations of the model in the mesh of the same entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `clip` | text | `""` | Name of the animation in the model file. An unknown name shows the rest pose. Setting it changes the animation immediately. |
| `speed` | float | `1` | 1 is the original speed, 2 is twice as fast, negative values play backwards. |
| `loop` | bool | `true` | Repeats the animation. If off, it keeps the last pose and calls `on_finished`. |
| `playing` | bool | `true` | If off, the current pose is held. |
| `time` | float | | Time since the start of the animation in seconds. Set it to seek, `0` to restart. |
| `play(clip: text, fade?: duration, sync?: bool)` |  | | Changes the animation. Has no effect if it is already playing, so it can be called in every tick. Blends within `fade`, or changes immediately without it. With `sync`, the new animation continues at the same point of the cycle, for example from walking to running. |
| `stop()` |  | | Pauses at the current pose. Resume with `playing = true`. |
| `animation_event(name: text): Task<bool>` |  | | Waits for an event of an animation, for example `await guard.animator.animation_event("arm_up")`. Events are named times of a clip, listed in `figure.clips.hor` for `figure.glb`. Returns `false` if the event can no longer occur because another animation started or the entity was removed. |
| `blend` | text | `""` | A second animation blended with the first and kept in step with it, for example running with walking. Both should start with the same foot. `play` clears it. |
| `blend_weight` | float | `0` | Weight of `blend`, from 0 to 1. |
| `root_motion` | bool | `false` | For animations that move away from their start: keeps the model at its entity and reports the movement in `root_motion_delta`. |
| `root_motion_delta` | vec3 | | Only to read. Ground movement of the animation in the last tick in meters, relative to its entity. Requires `root_motion`. |
| `play_layer(bone: text, clip: text, fade?: duration, loop?: bool)` |  | | Plays an animation on a bone and its children over the main animation, for example waving while walking. Without `loop`, it ends automatically and calls `on_finished`. |
| `stop_layer(bone: text, fade?: duration)` |  | | Ends the animation started by `play_layer` within `fade`. |
| `rotate_bone(bone: text, by: quat)` |  | | Rotates a bone in addition to the animation, around the axes of the model: X to its right, Y up. Stays until the next `rotate_bone` or `release_bone`. |
| `look_at(bone: text, place: vec3, weight?: float)` |  | | Rotates a bone, for example the head, towards a world position within natural limits. `weight` is 0 to 1. Call it again when the position changes. |
| `ik_to(bone: text, place: vec3, ik_weight?: float)` |  | | Holds a bone, for example a hand, at a world position. The two bones above it bend accordingly. Call it again when the position changes. |
| `release_bone(bone: text)` |  | | Ends `rotate_bone`, `look_at` and `ik_to` of a bone, with a short blend. |
| `shape_names` | list<text> | | Only to read. Names of the shape keys in the current model, in the order of `shape_weights`. |
| `shape_weights` | list<float> | | Only to read. Current weights of the named shape keys, after animation and overrides. |
| `set_shape_weight(name: text, weight: float)` |  | | Overrides a shape key by its name in the model. The value can be negative or greater than one. An unknown name is reported without changing any weights. |
| `clear_shape_weight(name: text)` |  | | Returns a named shape key to its animated value or the default from the model. |

### `FootPlacement3D`

Places the feet of the animated model on the ground, for example on stairs and slopes. Also smooths the steps of the `CharacterBody3D` above it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `left` | text | `""` | Name of the left ankle bone in the model file. By default, common names are searched, for example `LeftFoot` or `foot_l`. |
| `right` | text | `""` | Name of the right ankle bone. |
| `max_offset` | float | `0.4` | Search distance for the ground above and below its own height, in meters. |
| `speed` | float | `15` | Speed at which a foot adapts to the ground. Half the value takes twice as long. |
| `slope_weight` | float | `1` | How much a foot is aligned with slopes, from 0 to 1. |
| `layer` | layers | `all` | Collision layers of the ground. |

### `SoftMotion3D`

Adjusts the secondary motion of a character: follow-through of trunk, head and arms, landing, breathing, soft tissue, hair and skirts. Every `Mesh3D` with an `Animator3D` and a known skeleton has it by default, so add this only to change it. Feet and aim stay exact.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `amount` | float | `1` | Strength of all of it, from 0 to 2. With 0 only the clips move the model. |
| `follow` | float | `1` | How far head, trunk and arms lag behind, how far the trunk leans when starting, stopping and turning, and how far the knees bend on landing. From 0 to 2. |
| `breathing` | float | `1` | Depth of breathing, from 0 to 2. |
| `breaths` | float | `15` | Breaths per minute at rest. Up to 2.4 times as many after running. |
| `weight_shift` | float | `1` | How far a standing character shifts its weight between its legs, from 0 to 2. |
| `tension` | float | `0.5` | How much muscles tighten while running and jumping, from 0 to 1. |
| `build` | auto, slim, muscular, heavy, older | `auto` | Body type. Sets how far soft tissue moves and how fast it oscillates. `auto` uses the waist of the model to tell `slim` from `heavy`. |
| `chest` | [a group](#softmotion3dchest) | | Soft tissue of the chest. |
| `belly` | [a group](#softmotion3dbelly) | | Soft tissue of the belly. |
| `buttocks` | [a group](#softmotion3dbelly) | | Soft tissue of the buttocks. |
| `thighs` | [a group](#softmotion3dbelly) | | Soft tissue of the thighs. |
| `calves` | [a group](#softmotion3dbelly) | | Soft tissue of the calves. |
| `arms` | [a group](#softmotion3dbelly) | | Soft tissue of the upper arms. |
| `cheeks` | [a group](#softmotion3dbelly) | | Soft tissue of the cheeks. |
| `neck` | [a group](#softmotion3dbelly) | | Skin below the neck of an animal. |

#### `SoftMotion3D.chest`

Soft tissue of the chest.

| | Type | Without it | |
| --- | --- | --- | --- |
| `amount` | float | `1` | Strength of this part, from 0 (firm) to 3. Multiplied by the `amount` of the component. |
| `stiffness` | float? | `null` | Oscillation frequency in hertz, 1 to 20. Higher values are stiffer. If not set, `build` decides. |
| `damping` | float? | `null` | Damping ratio, 0.05 to 1. With 1 it doesn't overshoot. If not set, the measured value is used. |
| `limit` | float? | `null` | Maximum displacement in meters. If not set, `build` and the size of the model decide. |
| `mass` | float? | `null` | Mass in kilograms. More mass oscillates slower and further. If not set, it is computed from the mesh. |
| `gravity` | float | `1` | How far it sags to another side when the body bends or lies down, from 0 to 2. |
| `cover` | float | `0.5` | Support by clothes, from 0 (none) to 1 (doesn't move). 0.5 is an everyday bra, 0.63 a sports bra. |
| `left` | float | `1` | Strength on the left side, from 0 to 2. |
| `right` | float | `1` | Strength on the right side, from 0 to 2. |

#### `SoftMotion3D.belly`

Soft tissue of the belly. The same fields apply to `buttocks`, `thighs`, `calves`, `arms`, `cheeks`, `neck`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `amount` | float | `1` | Strength of this part, from 0 (firm) to 3. Multiplied by the `amount` of the component. |
| `stiffness` | float? | `null` | Oscillation frequency in hertz, 1 to 20. Higher values are stiffer. If not set, `build` decides. |
| `damping` | float? | `null` | Damping ratio, 0.05 to 1. With 1 it doesn't overshoot. If not set, the measured value is used. |
| `limit` | float? | `null` | Maximum displacement in meters. If not set, `build` and the size of the model decide. |
| `mass` | float? | `null` | Mass in kilograms. More mass oscillates slower and further. If not set, it is computed from the mesh. |
| `gravity` | float | `1` | How far it sags to another side when the body bends or lies down, from 0 to 2. |
| `cover` | float | `0` | How firmly clothes or armor hold it, from 0 to 1. With 1 it doesn't move. |
| `left` | float | `1` | Strength on the left side, from 0 to 2. |
| `right` | float | `1` | Strength on the right side, from 0 to 2. |

### `Ragdoll3D`

Turns the model into a ragdoll that falls, starting with the pose and speed of the `Animator3D`. A `CharacterBody3D` on the entity or above it follows on the ground.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `active` | bool | `false` | Whether the ragdoll is active. If off, the animation takes over from the current pose. |
| `fade` | float | `0.4` | Blend time to the animation in seconds. |
| `up_from_back` | text | `""` | The clip for getting up from the back. Its first frame must show the figure on its back. Without a clip, the animation takes over immediately. |
| `up_from_front` | text | `""` | The clip for getting up from the front. |
| `mass` | float | `70` | Total mass in kilograms. |
| `motor_strength` | float | `0` | How strongly it keeps the pose of its animation while falling, from 0 (limp) to 1 (stiff). |
| `settle_strength` | float | `0.25` | How strongly it holds its last pose at the start, from 0 to 1. Fades within `settle_time` seconds, so the figure collapses at the knees and hips. |
| `settle_time` | float | `0.5` | Time in seconds until its muscles have relaxed. |
| `brace_strength` | float | `0.2` | How strongly it reaches for the ground with its arms while falling, from 0 to 1. |
| `buckle_strength` | float | `0.2` | How strongly knees and hips bend when it collapses while standing. With 0 it falls stiffly, with 1 the legs fold so fast that the feet leave the ground. |
| `damping` | float | `8` | Damping of the joints. Lower values make arms and legs swing more. |
| `max_angular_velocity` | float | `10` | Maximum angular speed of a limb at the start, in radians per second. The clip may have been faster. |
| `friction` | float | `0.6` | Friction with the ground. 0 is like ice. |
| `layer` | layers | `[1]` | Collision layers of its parts while the ragdoll is active. |
| `mask` | layers | `all` | The layers its parts collide with. |
| `state` | up, falling, lying, rising | | Only to read. The current state. `up` is animated, `falling` is active, `lying` is active and at rest, `rising` plays one of the clips for getting up. The character moves with that clip. |
| `face_up` | bool | | Only to read. Whether it lies on its back, to select the clip for getting up. |
| `apply_impulse(impulse: vec3, at?: vec3)` |  | | Applies an impulse at a world position, for example of a shot, or at its center. Parts near that position are affected most. Only has an effect while the ragdoll is active. |

### `Locomotion3D`

Controls a walking figure: selects clips for the actual movement of its `CharacterBody3D`, rotates the model, keeps balance when pushed and runs orders, for example `walk_to`. Belongs on the entity of the `CharacterBody3D`, with the model on the same entity or below it. A script only has to set the `velocity` of the body.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `idle_clip` | text | `""` | The clip for standing. If this or another clip field is empty, common names are searched, for example `Idle` or `Idle_Loop`. Speed and direction are read from the foot movement. |
| `walk_clip` | text | `""` | The clip for walking forward. |
| `run_clip` | text | `""` | The clip for running. |
| `sprint_clip` | text | `""` | The clip for sprinting. |
| `walk_back_clip` | text | `""` | The clip for walking backward. By default, the clip for walking forward is played in reverse. |
| `step_left_clip` | text | `""` | The clip for walking left while facing forward. By default, only the legs turn into the direction of movement. |
| `step_right_clip` | text | `""` | The clip for walking right while facing forward. |
| `crouch_clip` | text | `""` | The clip for standing crouched. |
| `crouch_walk_clip` | text | `""` | The clip for walking crouched. |
| `jump_clip` | text | `""` | The clip for jumping up. |
| `fall_clip` | text | `""` | The clip for falling. |
| `walk_speed` | float | `1.5` | Speed of `walk_to` in m/s. |
| `run_speed` | float | `4.5` | Speed of `run_to` in m/s. |
| `acceleration` | float | `10` | Acceleration and deceleration in m/s². |
| `turn_speed` | angle | `540deg` | Maximum turning speed towards its direction or target. With `0deg`, a script controls the rotation. |
| `balance` | float | `0.5` | Balance when pushed, from 0 (falls when a step would be needed) to 1. |
| `can_trip` | bool | `false` | Whether it can trip over loose objects. It steps over the edges of curbs, except when sprinting, or when running after a turn or while looking elsewhere. Never on stairs and slopes. |
| `crouching` | bool | `false` | Whether it is crouched. |
| `state` | standing, moving, stumbling, down | | Only to read. The current state. `standing` includes turning in place. `moving` includes jumps and movement by orders, scripts or pushes. `stumbling` takes steps to keep its balance. `down` is lying or getting up, see `state` of its `Ragdoll3D`. Use `running` of its task to check whether an order is still active. |
| `walk_to(place: place, facing?: place, within?: float): Task<bool>` |  | | Moves in a straight line to a world position or an entity, following it if it moves, until it is at most `within` meters away. The default is 0.1, or 1 for an entity with a `CharacterBody3D`. Looks at `facing`, or in the direction of movement. `await` returns `true` on arrival, or `false` if it is blocked for a second, falls, the target is removed or another order starts. |
| `run_to(place: place, facing?: place, within?: float): Task<bool>` |  | | Same as `walk_to`, at `run_speed`. |
| `turn_to(place: place, time?: duration): Task<bool>` |  | | Turns in place towards a world position or an entity. `time` is the duration. |
| `play(clip: text, fade?: duration): Task<bool>` |  | | Plays a clip of the model once, blending within `fade`. `await` waits for its end. |
| `animation_event(name: text): Task<bool>` |  | | Waits for an event of the current animation, for example `await guard.animation_event("arm_up")` after `guard.play("Shout")`. Same as `animation_event` of the `Animator3D`, including when it returns `false`. |
| `stumble(toward: place, strength?: float): Task<bool>` |  | | Loses its balance towards a position and catches itself with a few steps. Only the direction matters. `strength` is 0 to 1, where 1 is just before falling. The default is 0.5. |
| `trip(toward?: place): Task<bool>` |  | | Trips without an obstacle. A walking figure catches itself with a few steps, a running one continues bent over, and a standing one stumbles towards a position or forward. |
| `fall(): Task<bool>` |  | | Falls over if its model has a `Ragdoll3D`. `await` waits until it is lying. |
| `get_up(): Task<bool>` |  | | Gets up. `await` waits until it is standing. |
| `stop()` |  | | Cancels the current order and stands still. |
| `face(place?: place)` |  | | Keeps the body turned towards a position or an entity, also while moving. Without an argument, it faces its direction of movement again. |
| `look_at(place?: place)` |  | | Same as `face`, but only for the head, within natural limits. Looks at the face of an entity with a head. |
| `apply_impulse(impulse: vec3, at?: vec3)` |  | | Applies an impulse in newton seconds at a world position or at the chest. The figure sways, takes a few steps, or falls if its model has a `Ragdoll3D`, depending on `balance` and the `mass` of the `Ragdoll3D`. |

### `Hair3D`

Hair as strands on the head of a figure, on the entity with its `Mesh3D` and `Animator3D`. Replaces the hair cards of the model up to about 30 m from the camera. With the quality `performance` and in browsers, the hair cards are drawn.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `groom` | asset | `""` | The `.groom` file made for the model, for example `models/figure.groom`. It names the bones that the strands follow. |
| `color` | color | `0x3c2e25` | Color of the hair in neutral light, near the roots. |
| `tip_color` | color | `0x544032` | Color of the hair in neutral light, toward the tips. |
| `root_darkness` | float | `0.35` | How much darker the hair is where it leaves the scalp, from 0 to 1. The painted scalp of the model takes the same color. |
| `variation` | float | `0.3` | Difference in color from strand to strand, from 0 to 1. |
| `gloss` | float | `0.5` | Gloss, from 0 (dull) to 1 (narrow, bright highlights). |
| `density` | float | `1` | Amount of hair, from 0 to 2. Up to 1, it is the fraction of the strands in the file. Above 1, the strands are wider. |
| `length` | float | `1` | Length relative to the file, from 0.1 to 1.5. Hair tied into a ponytail keeps its length. |
| `thickness` | float | `0.12` | Thickness of a strand at the root in millimeters. |
| `tip_thickness` | float | `0.05` | Thickness of a strand at the tip in millimeters. |
| `clumping` | float | `0` | How much strands join into locks toward the tips, from 0 (as in the file) to 1. |
| `wave` | float | `0` | Strength of waves or curls, from 0 (as in the file) to 1. |
| `wave_length` | float | `0.08` | Distance between two waves in meters, from 0.02 to 1. Short waves are curls. |
| `frizz` | float | `0` | How far single strands stand off, from 0 to 1. |
| `fringe` | [a group](#hair3dfringe) | | Hair beside or over the face and the short hairs above the forehead. |
| `crown` | [a group](#hair3dfringe) | | Hair on top of the head. |
| `sides` | [a group](#hair3dfringe) | | Hair above and behind the ears. |
| `nape` | [a group](#hair3dfringe) | | Hair at the back of the neck. |
| `tail` | [a group](#hair3dfringe) | | The ponytail or braid: hair that hangs from bones of its own. |

#### `Hair3D.fringe`

Hair beside or over the face and the short hairs above the forehead. The same fields apply to `crown`, `sides`, `nape`, `tail`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `density` | float | `1` | Amount of hair in this region, from 0 to 2. Multiplied by the `density` of the component. |
| `length` | float | `1` | Length in this region, from 0.1 to 1.5. Multiplied by the `length` of the component. Hair tied into a ponytail can't be longer than in the file. |

### `Garment3D`

A garment on a figure, on the entity with its `Mesh3D` and `Animator3D`. A figure has one for each garment. If two use the same slot and layer, the last one is worn.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `garment` | asset | `""` | The garment, for example `clothes/jacket.garment.hor`. The file names the model, the slot and the material. It can set a layer from 0 to 9. |
| `tint` | color | `0xffffff` | Color multiplied with that of the fabric. |
| `denier` | float | `0` | Density of a sheer fabric, from 5 to 100. 0 uses the value of the material. |
| `wear` | float | `1` | How worn the garment is, from 0 (new) to 1. Multiplied with `wear.amount` of the material. |

### `Outfit3D`

Lets scripts change the clothes of a figure, on the entity with its `Mesh3D` and `Animator3D`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `hide_covered` | bool | `true` | Whether the parts of the body that the clothes cover are not drawn, so they can't come through the clothes. |
| `wear(garment: asset, tint?: color, denier?: float)` |  | | Puts on a garment, for example `me.outfit.wear(garments.jacket, tint: 0x443322)`. Replaces what is worn in the same slot and layer. A garment in the slot `full` also replaces `top` and `legs`. |
| `take_off(slot: choice)` |  | | Takes off all garments in a slot, on every layer. |

### `BoneAttachment3D`

Attaches its entity to a bone of the model on a parent entity, for example a hat to the head.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `bone` | text | `""` | Name of the bone in the model file. If it isn't found, the entity doesn't move. |

### `PrototypeBlock3D`

A simple shape for prototypes. Fields that a shape doesn't use are ignored.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `shape` | box, sphere, cylinder, capsule, wedge, linear_stairs, curved_stairs, archway, doorway_wall, window_wall, hollow_room, corridor, pillar | `box` |  |
| `size` | vec3 | `(1, 1, 1)` | Size along X, Y and Z in meters. |
| `material` | text | `"putty"` | `slate`, `putty`, `orange`, `red`, `blue` or `glass`. |
| `collision` | bool | `true` | Whether it has a static collider. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | Surface type for footstep sounds and the look in rain. `auto` uses words in the names of its material, tag and entity. |
| `steps` | int | `8` | Number of steps for stairs. |
| `open_below` | bool | `false` | Stairs with free space below, for stacked flights. If off, they are solid down to the ground. |
| `sides` | int | `32` | Number of segments for round shapes. |
| `thickness` | float | `0.3` | Wall thickness of an archway, room or corridor, and height of the base and capital of a pillar. |
| `opening` | vec4 | `(0, 0, 1, 2)` | x, y, width and height of an opening, from the center of the wall's bottom edge. |
| `opening_back` | vec4 | `(0, 0, 0, 0)` | The opening in the back wall of a room. None if the width is 0. |
| `opening_left` | vec4 | `(0, 0, 0, 0)` | The opening in the left wall. |
| `opening_right` | vec4 | `(0, 0, 0, 0)` | The opening in the right wall. |
| `opening_floor` | vec4 | `(0, 0, 0, 0)` | The opening in the floor. x is measured from the center, y from the front wall to the back. |
| `opening_ceiling` | vec4 | `(0, 0, 0, 0)` | The opening in the ceiling, measured like in the floor. |
| `angle` | angle | `90deg` | Angle of curved stairs. |
| `radius` | float | `1` | Inner radius of curved stairs. |
| `csg` | none, subtract, union | `none` | How it is combined with overlapping blocks. |

### `Material3D`

Replaces a material of the mesh on the same entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `slot` | text | `""` | Name of the material slot to replace. Empty for the first one. |
| `material` | asset | `""` | Material file, for example `materials/brick.material.hor`. Fields that are set here override those of the file. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | Surface type for mass, friction, footstep sounds and the look in rain. `auto` uses words in names. |
| `base_color` | color | `0xffffff` | Base color, or the reflection color of a metal. |
| `metallic` | float | `0` | 0 for paint, wood or stone, 1 for bare metal. |
| `roughness` | float | `0.6` | 0 is smooth, 1 is rough. |
| `normal_strength` | float | `1` | Strength of `maps.normal`. 0 is flat. |
| `occlusion` | float | `1` | Strength of the occlusion texture. 0 is off. |
| `translucency` | float | `0` | Light that shines through thin material, for example leaves, paper or cloth. |
| `alpha_cutout` | float | `0` | Alpha threshold. 0 turns the alpha test off. |
| `two_sided` | bool | `false` | Whether back faces are visible. |
| `unlit` | bool | `false` | Shows the color without light or shadow. |
| `uv_scale` | vec2 | `(1, 1)` | Tiling of the textures over the UVs of the mesh. |
| `tile_size` | float | `0` | Size of one texture repeat in meters. Projects the textures from three sides, so the mesh doesn't need UVs. 0 uses the UVs. |
| `model_maps` | bool | `false` | Keeps the textures of the model where none are set here. All other values are taken from here, so leaves still require `alpha_cutout` and `two_sided`. |
| `maps` | [a group](#material3dmaps) | | Textures. |
| `displacement` | [a group](#material3ddisplacement) | | Depth from the height map. |
| `emission` | [a group](#material3demission) | | Emitted light. |
| `coat` | [a group](#material3dcoat) | | Clear coat, for example on car paint. |
| `glass` | [a group](#material3dglass) | | Transparency and refraction. |
| `detail` | [a group](#material3ddetail) | | Fine textures that are visible up close. |
| `layer` | [a group](#material3dlayer) | | A second material on top, for example snow, mud or worn edges. |
| `fabric` | [a group](#material3dfabric) | | Threads and fuzz of cloth. |
| `sheer` | [a group](#material3dsheer) | | Transparency of thin fabric. Applies where the material is a `layer` on another one, for example tights on skin. |
| `skin` | [a group](#material3dskin) | | Subsurface scattering and oil of skin. |
| `brushed` | [a group](#material3dbrushed) | | Stretched highlights of brushed metal. |
| `weather` | [a group](#material3dweather) | | Behavior in rain. |
| `wear` | [a group](#material3dwear) | | Scratches, rust, cracks and other wear. |

#### `Material3D.maps`

Textures.

| | Type | Without it | |
| --- | --- | --- | --- |
| `base_color` | asset | `""` | Color texture, multiplied with `base_color`. |
| `normal` | asset | `""` | Normal map. By default, normals are derived from `height`. |
| `roughness` | asset | `""` | Roughness texture, multiplied with `roughness`. |
| `metallic` | asset | `""` | Metallic texture, multiplied with `metallic`. |
| `occlusion` | asset | `""` | Ambient occlusion texture. |
| `height` | asset | `""` | Height map. White is the highest point. |
| `emissive` | asset | `""` | Texture of the emitted light, multiplied with `emission.color`. |
| `orm` | asset | `""` | Occlusion in red, roughness in green, metallic in blue, instead of the three separate textures. |

#### `Material3D.displacement`

Depth from the height map.

| | Type | Without it | |
| --- | --- | --- | --- |
| `mode` | auto, bump, parallax | `auto` | `bump` only changes the lighting. `parallax` also shifts the textures. `auto` uses parallax near the camera and `bump` at a distance. |
| `depth` | float | `0` | Distance in meters between the lowest and the highest point of the height map. 0 is off. |

#### `Material3D.emission`

Emitted light.

| | Type | Without it | |
| --- | --- | --- | --- |
| `color` | color | `0x000000` | Color of the emitted light. |
| `strength` | float | `1` | Brightness of the emitted light. Within 30 cm of a light, it counts as its lampshade: it looks bright, but only the light illuminates the room. |

#### `Material3D.coat`

Clear coat, for example on car paint.

| | Type | Without it | |
| --- | --- | --- | --- |
| `strength` | float | `0` | Strength of the clear coat, from 0 to 1. |
| `roughness` | float | `0` | Roughness of the clear coat. |

#### `Material3D.glass`

Transparency and refraction.

| | Type | Without it | |
| --- | --- | --- | --- |
| `opacity` | float | `1` | 0 is transparent, 1 is opaque. |
| `ior` | float | `1.5` | Index of refraction. |

#### `Material3D.detail`

Fine textures that are visible up close.

| | Type | Without it | |
| --- | --- | --- | --- |
| `normal` | asset | `""` | Detail normal map. |
| `roughness` | asset | `""` | Detail roughness texture. |
| `tile_size` | float | `0.1` | Size of one texture repeat in meters. |
| `strength` | float | `1` | Strength of both textures, from 0 to 1. |

#### `Material3D.layer`

A second material on top, for example snow, mud or worn edges.

| | Type | Without it | |
| --- | --- | --- | --- |
| `material` | asset | `""` | Material file of the layer. Its own `layer`, `detail` and `displacement` aren't used. |
| `from` | above, below, edges, mask | `above` | Where the layer is: `above` on surfaces that face up, `below` from the bottom of the object, `edges` on convex edges, `mask` everywhere or where `mask` is white. |
| `amount` | float | `0.5` | Coverage, from 0 to 1. |
| `sharpness` | float | `0.5` | Sharpness of the transition, from 0 (soft) to 1. |
| `mask` | asset | `""` | Mask texture. The layer is only visible where it is white. |
| `reach` | float | `0` | Height in meters for `below`, or largest edge radius for `edges`. 0 uses 0.5 m and 0.02 m. |

#### `Material3D.fabric`

Threads and fuzz of cloth.

| | Type | Without it | |
| --- | --- | --- | --- |
| `weave` | none, plain, twill, satin, knit, rib, net | `none` | Weave pattern. |
| `thread` | float | `0.0005` | Distance between two threads in meters. |
| `uneven` | float | `0` | Lighter and darker stretches of yarn, from 0 to 1. Needs a `weave`. |
| `fuzz` | float | `0` | Amount of fuzz, which is visible at the silhouette, from 0 to 1. |
| `fuzz_tint` | float | `0` | 0 for fuzz in the color of the fabric, 1 for white fuzz. |

#### `Material3D.sheer`

Transparency of thin fabric. Applies where the material is a `layer` on another one, for example tights on skin.

| | Type | Without it | |
| --- | --- | --- | --- |
| `denier` | float | `0` | Thread weight, for example 15 for sheer tights, 40 for semi-opaque and 100 for opaque ones. 0 uses `coverage`. |
| `coverage` | float | `1` | Share of the surface that is covered by threads, from 0 to 1. |

#### `Material3D.skin`

Subsurface scattering and oil of skin.

| | Type | Without it | |
| --- | --- | --- | --- |
| `depth` | float | `0` | Scattering distance of light in meters, for example 0.002 for a face. 0 is off. |
| `oil` | float | `0` | Strength of the oily highlight, from 0 to 1. |

#### `Material3D.brushed`

Stretched highlights of brushed metal.

| | Type | Without it | |
| --- | --- | --- | --- |
| `angle` | angle | `0deg` | Angle between the scratches and the U direction of the UVs. |
| `strength` | float | `0` | Strength of the anisotropy, from 0 to 1. |

#### `Material3D.weather`

Behavior in rain.

| | Type | Without it | |
| --- | --- | --- | --- |
| `soaks` | float? | `null` | Water absorption, from 0 for steel to 1 for wool. By default, depends on `surface`. |

#### `Material3D.wear`

Scratches, rust, cracks and other wear.

| | Type | Without it | |
| --- | --- | --- | --- |
| `amount` | float | `1` | How worn the material is, from 0 (new) to 1. Doesn't rebuild any texture when a script changes it. |
| `tile_size` | float | `0.5` | Size of one repeat of the wear textures in meters. |
| `effects` | list<WearEffect3D> | `[]` | The effects, bottom first. All of them cost as much as one. |

### `Terrain3D`

Terrain with up to four materials, each a `TerrainLayer3D` on the same entity. Layers blend by height, so sand and grass fill the joints between stones first. Covers the mesh of the entity, or is a sculpted terrain of its own, see `heights`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `slot` | text | `""` | Name of the material slot that shows the terrain. Empty for the first one. |
| `mask` | asset | `""` | Texture with the layer weights: red, green and blue for the layers with these names, black for the base. X is right, Z is down. |
| `size` | vec2 | `(20, 20)` | Size of the mask along x and z of the entity, in meters. Rotates with the entity, but isn't scaled with it. With `heights`, also the size of the terrain. |
| `center` | vec2 | `(0, 0)` | Offset of the mask's center from the entity along x and z, in meters. Allows several pieces to share one mask. |
| `sharpness` | float | `0.7` | Sharpness of the edge between two layers, from 0 (soft) to 1. |
| `vertex_colors` | bool | `false` | Uses vertex colors instead of the mask, for models painted in another program. |
| `heights` | asset | `""` | Folder with the heights of a sculpted terrain, for example `terrain/Island`. The terrain has its own collisions and requires no mesh. It is flat if the folder has no file. |
| `cell` | float | `0.5` | Distance between two heights in meters. Smaller values show more detail and are slower. |
| `base_locked` | bool | `false` | Prevents sculpting the base in Hex. A layer can still be sculpted. |
| `under(place: vec3): GroundUnder?` |  | | The layer at a world position, for example for footstep sounds at `hit.point`. `null` until the mask is loaded. |

### `TerrainEditLayer3D`

`TerrainEditLayer3D` holds height differences for the sculpted `Terrain3D` on the same entity. `TerrainLayer3D` holds a surface material. Up to eight edit layers are summed before rivers, roads and holes are applied.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `heights` | asset | `""` | Folder with height differences in meters at the terrain's grid spacing. |
| `strength` | float | `1` | How much of the height difference to add, from 0 to 1. Set the strength before publishing a web build, which uses terrain geometry cooked at publish time. |
| `locked` | bool | `false` | Prevents sculpting the layer in Hex. |

### `TerrainLayer3D`

A layer of the `Terrain3D` on the same entity. An entity can have several.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `paint` | base, red, green, blue | `base` | Where the layer is used: the base where nothing is painted, the others where the mask has their color. If two layers use the same one, the first applies. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | Surface type for footstep sounds and the look in rain. `auto` uses words in its name, for example `gravel`. |
| `base_color` | color | `0xffffff` | Factor for its texture. |
| `roughness` | float | `1` | 0 is smooth, 1 is rough. |
| `normal_strength` | float | `1` | Strength of the normal map. |
| `tile_size` | float | `2` | Size of one texture repeat in meters. |
| `height` | float | `1` | Influence of its height where it meets another layer. 0 is flat. |
| `variation` | float | `1` | Large-scale variation of brightness and hue that hides texture repeats. 0 is off. |
| `slope_min` | angle | `0deg` | Also uses the layer on base ground steeper than this angle, for example `35deg` for rock. `0deg` only uses it where it is painted. |
| `altitude_min` | float | `0` | Also uses the layer on base ground above this height of the world in meters, for example `80` for snow. With `slope_min`, both must apply. `0` for both altitudes turns the rule off. |
| `altitude_max` | float | `0` | Highest ground for the rule of `altitude_min` in meters, for example `2` for a beach. There is no upper limit if it is below `altitude_min`. |
| `scatter` | bool | `true` | Offsets the texture in patches to hide repeats. Turn it off for regular patterns, for example cobbles or planks. |
| `variants` | int | `1` | Number of images in each texture, 1 or 4. With 4, each texture holds 2 x 2 variants of the ground, which are mixed in patches. The top left one covers about half of the ground. Each variant needs a border of 1/64 of its width that continues its opposite edge. Projected from above, so not suitable for steep rock. |
| `base_color_map` | asset | `""` | Color texture. |
| `normal_map` | asset | `""` | Normal map. |
| `orm_map` | asset | `""` | Occlusion in red, roughness in green and metallic in blue. |
| `height_map` | asset | `""` | Height texture, white is highest. Without one, the layer is flat. |

### `DirectionalLight3D`

Directional light along the entity's -Z, like the sun.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `color` | color | `0xffffff` | Light color. |
| `illuminance` | float | `90000` | Lux. |
| `angular_size` | angle | `0.53deg` | Apparent size in the sky. Larger values have softer shadows. |
| `cast_shadows` | bool | `true` | Whether it casts shadows. |

### `OmniLight3D`

Light in all directions.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `color` | color | `0xffffff` | Light color. |
| `intensity` | float | `800` | Candela. |
| `range` | float | `10` | Range in meters. |
| `source_radius` | float | `0.05` | Size in meters. Larger lights have softer shadows and larger highlights. Glowing objects within 30 cm count as its lampshade and emit no light of their own. |
| `cast_shadows` | bool | `false` | Whether it casts shadows. |

### `SpotLight3D`

Light in a cone along the entity's -Z.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `color` | color | `0xffffff` | Light color. |
| `intensity` | float | `800` | Candela. |
| `range` | float | `10` | Range in meters. |
| `source_radius` | float | `0.05` | Size in meters. Larger lights have softer shadows and larger highlights. Glowing objects within 30 cm count as its lampshade and emit no light of their own. |
| `cast_shadows` | bool | `false` | Whether it casts shadows. |
| `inner_angle` | angle | `20deg` | Angle from the axis at which the light starts to fall off. |
| `outer_angle` | angle | `35deg` | Angle from the axis at which the light ends. |

### `Environment3D`

Sky, ambient light, fog, wind, weather and camera settings of the scene. Related values are grouped, for example `fog: { density: 0.02 }`. If several are enabled, the first is used.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `time_of_day` | float? | `null` | Time of day in hours, 0 to 24. Controls position and brightness of sun, moon and stars. If not set, the `DirectionalLight3D` of the scene is the sun. |
| `day_length` | float | `0` | Length of a day in seconds. With 0, `time_of_day` doesn't change. |
| `day_phase` | night, dawn, day, dusk | | Only to read. The current phase of the day, or `null` without `time_of_day`. `on_day_phase` is called on each change. |
| `blend_to(preset: asset, time?: duration): Task<bool>` |  | | Blends to a preset of the project, for example `environment.blend_to(environments.storm, time: 20s)` for the file `storm.environment.hor`. Values that aren't in the preset stay unchanged. Without `time`, the change is immediate. `await` returns `true` when finished. Values set during the blend are kept. |
| `sky` | [a group](#environment3dsky) | | The sky and its light. |
| `gi` | [a group](#environment3dgi) | | Global illumination: bounced and ambient light. |
| `fog` | [a group](#environment3dfog) | | Volumetric fog in the whole scene. |
| `wind` | [a group](#environment3dwind) | | Wind for plants, smoke, light bodies, water and rain. |
| `weather` | [a group](#environment3dweather) | | Clouds, rain, snow, mist and thunder. Makes surfaces wet and adds drops to the camera. |
| `exposure` | [a group](#environment3dexposure) | | Exposure of the camera. |
| `bloom` | [a group](#environment3dbloom) | | Glow around bright areas. |
| `grading` | [a group](#environment3dgrading) | | Color grading of the final image. |
| `quality` | auto, performance, balanced, quality, cinematic | `auto` | Rendering quality. `auto` selects it for the GPU. The other fields override it, and `pipeline3d.set_preset` overrides all of them. |
| `shadows` | auto, performance, balanced, quality, cinematic | `auto` | Shadow quality. `auto` uses the quality of the scene. |
| `textures` | auto, performance, balanced, quality, cinematic | `auto` | Texture quality. `auto` uses the quality of the scene. |
| `foliage` | auto, performance, balanced, quality, cinematic | `auto` | Plant density for grass and painted plants. `auto` uses the quality of the scene. Plants of a lower quality have the same positions in a higher one. |
| `foliage_amount` | float | `1` | Factor for the plant density. `0.5` is half, `0` only keeps kinds with `scales_with_quality: false`. |
| `ambient_occlusion` | auto, on, off | `auto` | Ambient occlusion: darkens corners and gaps. `auto` uses `quality`. |
| `reflections` | auto, on, off | `auto` | Reflections on smooth surfaces. If off, only probes and the sky are reflected. `auto` uses `quality`. |
| `contact_shadows` | auto, on, off | `auto` | Short screen-space shadows from visible surfaces and leaves. |
| `ray_shadows` | auto, on, off | `auto` | Trace sunlight against nearby opaque meshes on supported devices. |
| `ray_local_shadows` | auto, on, off | `auto` | Trace soft shadows for nearby point and spot lights with shadows enabled. |
| `ray_occlusion` | auto, on, off | `auto` | Trace nearby opaque surfaces for ambient occlusion, falling back to screen depth. |
| `ray_reflections` | auto, on, off | `auto` | Trace reflected rays outside the image. Requires reflections. |
| `rtxgi` | auto, on, off | `auto` | Cache diffuse bounce light with NVIDIA RTXGI where available. |
| `upscaling` | auto, native, dlaa, dlss_quality, dlss_balanced, dlss_performance, dlss_ultra_performance, nis_sharpen, nis_quality, nis_performance, metalfx_quality, metalfx_performance, metalfx_denoised, metalfx_denoised_performance, metalfx_spatial, metalfx_spatial_performance | `auto` | How to reconstruct the output image. DLAA runs at native resolution. |
| `ray_reconstruction` | auto, on, off | `auto` | Use the neural ray reconstruction model in place of ordinary DLSS. |
| `dlss_model` | auto, j, k, l, m | `auto` | Model for Super Resolution and DLAA. |
| `ray_model` | auto, d, e, f | `auto` | Model for Ray Reconstruction. |
| `nis_sharpness` | float? | `null` | NVIDIA Image Scaling sharpening, from zero to one. |
| `dynamic_vibrance` | float? | `null` | RTX Dynamic Vibrance intensity after tone mapping. Zero disables it. |
| `saturation_boost` | float? | `null` | Extra saturation from Dynamic Vibrance, from zero to one. |
| `ray_distance` | float? | `null` | Radius of the ray scene in meters. |
| `ray_geometry_mib` | int? | `null` | Budget for ray geometry in MiB. |
| `ray_cache_mib` | int? | `null` | Radiance cache budget in MiB. |
| `ray_history` | int? | `null` | Number of frames to keep indirect light. |
| `ray_scene_scale` | float? | `null` | Spatial resolution of the radiance cache. |
| `antialiasing` | bool | `true` | Antialiasing. |
| `lod_error` | float? | `null` | Maximum LOD error of meshes in pixels. If not set, `quality` decides. |
| `triangle_budget` | int? | `null` | Maximum number of triangles. If not set, `quality` decides. |
| `lod_distance` | float? | `null` | Distance in meters from which the mesh LOD is reduced. If not set, `quality` decides. |

#### `Environment3D.sky`

The sky and its light.

| | Type | Without it | |
| --- | --- | --- | --- |
| `mode` | atmosphere, color, none | `atmosphere` | `atmosphere` depends on the sun, `color` is a single color. |
| `color` | color | `(0.4, 0.6, 0.9, 1)` | Sky color for `mode: color`. |
| `intensity` | float | `1` | Brightness of the sky. |
| `sun_color` | color | `0xffffff` | Color of the sun controlled by `time_of_day`. The atmosphere adds red automatically when it is low. |
| `sun_intensity` | float | `90000` | Brightness of that sun in lux. 90000 at noon, a few thousand on an overcast day. |

#### `Environment3D.gi`

Global illumination: bounced and ambient light.

| | Type | Without it | |
| --- | --- | --- | --- |
| `mode` | auto, off, sky, probes | `auto` | Method for bounced light. `auto` uses `quality`. |
| `intensity` | float | `1` | Strength of bounced light. |
| `ambient_color` | color | `0x000000` | Ambient light color for scenes without bounced light. |
| `ambient_intensity` | float | `10000` | Ambient light in lux. The sun has 90000. |

#### `Environment3D.fog`

Volumetric fog in the whole scene.

| | Type | Without it | |
| --- | --- | --- | --- |
| `density` | float | `0` | Density of the constant haze of the scene. 0 is off, 0.02 is light haze, 0.2 hides everything beyond 20 meters. `weather.fog` adds the mist of the weather. |
| `height` | float | `0` | Height up to which the fog has its full `density`. |
| `falloff` | float | `0.1` | Falloff of the fog above `height`. |
| `anisotropy` | float | `0.3` | Scattering direction of light in fog, from -1 (back to the light) to 1 (forward). |
| `color` | color | `0xffffff` | Color of the fog. |
| `shafts` | float | `1` | Strength of light shafts, from 0 (none) to 2. 1 is physically correct for the density of the air. |

#### `Environment3D.wind`

Wind for plants, smoke, light bodies, water and rain.

| | Type | Without it | |
| --- | --- | --- | --- |
| `strength` | float | `0` | Wind strength, from 0 (none) to 1 (gale, 17 m/s). |
| `direction` | angle | `0deg` | Wind direction around the y axis. `0deg` is along x, `90deg` along z. |
| `gusts` | float | `1` | Current strength of gusts, from 0 (steady wind) to 1. |

#### `Environment3D.weather`

Clouds, rain, snow, mist and thunder. Makes surfaces wet and adds drops to the camera.

| | Type | Without it | |
| --- | --- | --- | --- |
| `clouds` | float | `0` | Cloud cover, from 0 to 1. Clouds darken the scene and slow down drying. Rain doesn't add clouds automatically. |
| `rain` | float | `0` | Rain, from 0 (none) to 1 (cloudburst). Makes surfaces under the open sky wet. |
| `snow` | float | `0` | Snowfall, from 0 to 1. |
| `fog` | float | `0` | Mist that the weather adds to the haze of `fog.density`, from 0 (none) to 1 (nothing visible beyond 40 meters). Scripts can change it. |
| `thunder` | float | `0` | Frequency of automatic lightning, from 0 (none) to 1 (about every 5 seconds around the camera). |
| `temperature` | float | `15` | Temperature in °C. Warm air dries surfaces faster, and snow melts above 0. |
| `dry_time` | float | `180` | Time in seconds until soaked ground is dry, at 20 °C in the sun without wind. |
| `volume` | float | `1` | Volume of wind, rain and thunder, from 0 to 1. |

#### `Environment3D.exposure`

Exposure of the camera.

| | Type | Without it | |
| --- | --- | --- | --- |
| `mode` | auto, manual | `auto` | `auto` adapts to the brightness of the view, `manual` uses `ev100`. |
| `ev100` | float | `15` | Exposure value at ISO 100 for `manual`: 15 for full sun, 5 to 8 for a lit room. |
| `bias` | float | `0` | Exposure compensation in stops. 1 is twice as bright, -1 half as bright. |
| `speed_up` | float | `3` | Adaptation speed of `auto` when the view gets brighter. 3 reaches most of the change within a second. |
| `speed_down` | float | `1` | Adaptation speed when the view gets darker. Eyes adapt more slowly in this case. |
| `histogram_clip` | float | `0.05` | Fraction of the darkest and brightest pixels that `auto` ignores, from 0 to 0.45. |

#### `Environment3D.bloom`

Glow around bright areas.

| | Type | Without it | |
| --- | --- | --- | --- |
| `intensity` | float | `0.3` | Strength of the glow around bright areas. 0 is off. |
| `threshold` | float | `1` | Minimum brightness for bloom. |

#### `Environment3D.grading`

Color grading of the final image.

| | Type | Without it | |
| --- | --- | --- | --- |
| `tonemap` | none, aces, agx, reinhard | `aces` | The tone mapping curve. `reinhard` only compresses highlights, for manual grading. |
| `white_temperature` | float | `6500` | White balance in kelvin. |
| `white_tint` | float | `0` | Green tint of the white balance, from -1 to 1. |
| `lift` | vec3 | `(0, 0, 0)` | Offset for dark tones in red, green and blue. White stays unchanged. |
| `gamma` | vec3 | `(1, 1, 1)` | Midtones in red, green and blue. Values above 1 are brighter. |
| `gain` | vec3 | `(1, 1, 1)` | Factor for red, green and blue, applied before `tonemap`. |
| `saturation` | float | `1` | 0 is grayscale, 1 is unchanged. |
| `contrast` | float | `1` | 1 is unchanged. Higher values increase the difference between dark and bright. |
| `lut` | asset | `""` | A color lookup table for the final image, as a `.cube` file. |
| `lut_intensity` | float | `1` | Strength of the lookup table, from 0 to 1. |
| `storm_response` | float | `0.5` | How much clouds and rain desaturate and cool the colors, from 0 to 1. |

### `Water3D`

A lake, pool or pond with waves created by the wind. The entity is at the center of its surface.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `size` | vec3 | `(10, 2, 10)` | Width along x, depth, and length along z, in meters. |
| `shape` | box, disc | `box` | Shape from above. `disc` fills the rectangle of `size` with an ellipse. |
| `waves` | float | `1` | Height of the waves. 1 is natural for the wind and the size of the water, 0 is flat. |
| `visibility` | float | `1.25` | Visibility in the water in meters. |
| `color` | color | `(0.063, 0.103, 0.089, 1)` | Color of deep water. |
| `foam` | float | `1` | Amount of foam at the shore and around objects, from 0 to 1. |

### `Path3D`

A path through the scene, for example for a river, a patrol or a moving platform. One per entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `points` | list<vec3> | `[(-10, 0, 0), (10, 0, 0)]` | Control points in local coordinates, from start to end. |
| `widths` | list<float> | `[]` | Width at each of the `points` in meters, for example `[4, 2.5]`. Points without a value use `width`. |
| `width` | float | `4` | Width in meters where `widths` has no value. |
| `closed` | bool | `false` | Connects the last point to the first. Requires three points. |
| `corners` | smooth, sharp | `smooth` | Smooth interpolates a curve. Sharp connects points with straight segments. |
| `length` | float | | Only to read. Path length in meters. 0 if the points don't form a path. |
| `position_at(distance: float): vec3?` |  | | World position at a distance from the start in meters, for example `me.path.position_at(this.moved)`. Limited to the ends, or repeating for a `closed` path. `null` if the points don't form a path. |
| `distance_at(position: vec3): float?` |  | | Distance from the start to the nearest point on the path, in meters. `null` if the points don't form a path. |

### `River3D`

A river or stream along the `Path3D` of the same entity, from its first to its last point. Carries floating objects.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `depth` | float | `1` | Depth in meters. |
| `speed` | float | `1` | Speed at the center in m/s, where it is as wide as the `width` of its `Path3D`. It flows faster where it is narrower. |
| `turbulence` | float | `1` | Turbulence of the water. 0 is smooth, 1 a normal stream, 3 white water. |
| `rise` | float | `0` | Rise of the water level after minutes of maximum rain, in meters. |
| `visibility` | float | `1.25` | Visibility in the water in meters. |
| `color` | color | `(0.063, 0.103, 0.089, 1)` | Color of deep water. |
| `foam` | float | `1` | Amount of foam in fast water and around objects, from 0 to 1. |
| `carves_terrain` | bool | `true` | Carves a river bed into every `Terrain3D` it flows through. The sculpted terrain itself isn't changed, so the bed moves with the river and disappears without it. |
| `bank_width` | float | `2` | Width of the transition from the river bed to the terrain, in meters. |

### `Road3D`

A road along the `Path3D` of the same entity, as wide as the path. Levels and paints every `Terrain3D` below it. The sculpted and painted terrain itself isn't changed, so the ground follows the path and is as before without it.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `shoulder` | float | `1.5` | Width of the transition from the road to the terrain on each side, in meters. |
| `terrain_layer` | text | `""` | Name of the `TerrainLayer3D` that the road is painted with, for example `"earth"`. If empty, the road isn't painted. |
| `shapes_terrain` | bool | `true` | Levels the terrain below the road. It stays as it is below lakes and rivers. |
| `follows_terrain` | bool | `true` | Whether the road is at the smoothed height of the terrain. If `false`, it is at the height of the path, for example for an embankment. |
| `slope_limit` | angle | `10deg` | Maximum slope along the road, if it follows the terrain. |
| `surface` | asset | `""` | Material for the generated road surface. Empty leaves terrain grading and paint. |
| `surface_length` | float | `1` | Length of one surface repeat in meters. |
| `junction_surface` | asset | `""` | Material for junctions. Empty uses the road surface material. |
| `corner_radius` | float | `2` | Junction corner radius in meters. |

### `TerrainHole3D`

Cuts an opening into every `Terrain3D` above and below it, for example for a cellar or a tunnel entrance. The terrain isn't rendered there and has no collisions. The sculpted terrain itself isn't changed.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `shape` | rectangle, disc | `rectangle` | Shape of the opening. |
| `size` | vec2 | `(4, 4)` | Size along x and z of the entity, in meters. The edge follows the cells of the terrain, see its `cell`. |

### `PathMesh3D`

Places models along the `Path3D` of the same entity. Add several path meshes for curbs, walls or posts.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `model` | asset | `""` | The model of one section or post. Its longer side points along the path. |
| `side` | center, left, right, both | `center` | Position: on the path, or beside it in the direction of its points. |
| `edge_distance` | float | `0.5` | Distance to the edge of the path in meters. No effect with `side: center`. |
| `spacing` | float | `0` | Distance between the models in meters. With 0, sections are joined without gaps. |
| `ground_offset` | float | `0` | Height above the ground in meters. Negative values sink the models into it. |
| `follow_slope` | bool | `true` | Whether the models tilt with the ground. If `false`, they stay upright. |
| `collision` | bool | `true` | Whether objects collide with the models. |
| `fit` | repeat, bend | `repeat` | Repeat places instances. Bend deforms a static model along the path. |
| `start_model` | asset | `""` | Optional model at the start of an open path. |
| `end_model` | asset | `""` | Optional model at the end of an open path. |
| `at_points` | asset | `""` | Optional model at each control point. |

### `Tube3D`

Sweeps cables, ropes or pipes along the `Path3D` of the same entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `radius` | float | `0.05` | Tube radius in meters. |
| `sag` | float | `0` | Sag as a fraction of the distance between supports. |
| `count` | int | `1` | Number of parallel tubes. |
| `spacing` | float | `0.3` | Center-to-center spacing in meters. |
| `height` | float | `0` | Height offset in meters. |
| `follows_terrain` | bool | `false` | Measures the height offset from the terrain at each support. |
| `bend_radius` | float | `0` | Bend radius at sharp corners in meters. |
| `sides` | int | `12` | Number of sides around the tube. |
| `material` | asset | `""` | Tube surface material. |
| `collision` | bool | `true` | Generates a triangle collider. |

### `FloorPlan3D`

Builds a house from the closed, sharp-cornered Path3D on the same entity.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `height` | float | `3` | Floor-to-floor height in meters. |
| `thickness` | float | `0.25` | Wall thickness in meters. |
| `floors` | int | `1` | Number of floors. |
| `inner_walls` | list<vec4> | `[]` | Interior walls as pairs of XZ points in local coordinates. |
| `roof` | none, flat, gable, hip | `flat` | Roof shape. Pitched roofs use a flat roof when the outline has non-right angles. |
| `roof_pitch` | angle | `35deg` | Pitch of a gable or hip roof. |
| `roof_overhang` | float | `0.4` | Overhang beyond the walls in meters. |
| `roof_thickness` | float | `0.18` | Vertical depth at the eaves in meters, from 0.01 to 2. |
| `outer_material` | asset | `""` | Exterior wall material. |
| `inner_material` | asset | `""` | Interior wall material. |
| `floor_material` | asset | `""` | Floor material. |
| `roof_material` | asset | `""` | Roof surface material. Its tile size gives the repeat distance along the eaves and up the slope. |
| `roof_trim_material` | asset | `""` | Underside and fascia material. Empty uses the roof material. |
| `collision` | bool | `true` | Generates a triangle collider. |

### `Opening3D`

Cuts a door or window through a wall of the parent floor plan.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `wall` | int | `0` | Zero-based wall index. Outline walls precede interior walls. |
| `along` | float | `1` | Distance from the wall start to the opening center in meters. |
| `size` | vec2 | `(0.9, 2.1)` | Width and height of the opening in meters. |
| `sill` | float | `0` | Height of the lower edge above the floor in meters. |
| `floor` | int | `0` | Zero-based floor index. |
| `model` | asset | `""` | Optional model placed in the opening. |

### `BlockMesh3D`

Draws an edited block from polygon faces stored in a shape file.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `mesh` | asset | `""` | Project-relative .block.json file containing polygon vertices, faces and material slots. |
| `materials` | list<text> | `[]` | Material files in slot order. |
| `collision` | bool | `true` | Generates a triangle collider. |

### `KitPiece3D`

Names the connections on a prefab so Hex can snap kit pieces together.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `size` | vec3 | `(2, 3, 0.25)` | Dimensions along local X, Y and Z in meters. |
| `sides` | list<text> | `[]` | Connection names for +X, -X, +Y, -Y, +Z and -Z. |

### `Scatter3D`

Places many models or prefabs at random, for example rocks along a river. Hex and agents place them as ordinary entities below this one, so the game has nothing to do.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `models` | list<text> | `[]` | Model files and prefabs, for example `["assets/models/rock.glb"]`. |
| `weights` | list<float> | `[]` | How often each of the `models` is used compared to the others, for example `[1, 4]`. Models without a value use 1. |
| `shape` | area, along, around | `area` | Where they are placed: in `area`, along the `Path3D` of `target`, or around `target`. If `target` is a lake, distances start at its shore. |
| `target` | text | `""` | Path of the entity for `along` and `around`, for example `"Valley/Brook"`. If empty, `around` uses this entity. |
| `area` | list<vec3> | `[]` | Discs as `(x, z, radius)` relative to the entity. A negative radius removes the area below. Edit it by painting in Hex. |
| `side` | both, left, right | `both` | Sides of the path, in the direction of its points. |
| `from_edge` | bool | `true` | Whether distances start at the edge of the path or `target` instead of its center. |
| `min_distance` | float | `0.3` | Minimum distance in meters. Negative values allow positions inside of a river, lake or road. |
| `max_distance` | float | `5` | Maximum distance in meters. |
| `count` | int | `20` | Number of objects. Those without a free position are left out. |
| `spacing` | float | `0.2` | Minimum free distance between objects, and to everything that already exists, in meters. |
| `clumping` | float | `0.5` | Fraction of objects placed in clusters, from 0 to 1. |
| `scale` | float | `1` | Scale of the models. |
| `scale_spread` | float | `0.3` | Random variation of the scale, from 0 to 1. |
| `random_rotation` | angle | `360deg` | Range of the random rotation around the vertical axis. |
| `random_tilt` | angle | `5deg` | Maximum random tilt. |
| `follow_slope` | float | `1` | How far objects lean with the ground, from 0 to 1. `0` for trees and posts. |
| `slope_limit` | angle | `40deg` | Maximum slope of the ground. |
| `ground_offset` | float | `0` | Height above the ground in meters. Negative values sink objects in. |
| `max_water_depth` | float | `0` | Maximum depth of water to place objects in, in meters. |
| `avoid` | list<text> | `[]` | Paths of entities to keep clear, for example a road or a spawn point. Existing models and blocks are always avoided. |
| `collision` | auto, none, all | `auto` | Which models get a `Collider3D`. `auto` adds one above a height of 0.5 m. Prefabs keep their own. |
| `seed` | int | `1` | Seed for the random positions. |
| `placed` | text | `""` | Checksums of the placed objects, to keep the ones you have changed. Written by Hex. |

### `Growth3D`

Moss, lichen or ivy on the `Mesh3D` of the same entity, on walls and undersides too. An entity can have several, one for each kind of growth. The model file isn't changed.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `material` | asset | `""` | Material file of the cover, for example `materials/moss.material.hor`. |
| `plants` | list<text> | `[]` | Model files of plants that stand on the surface where the cover is dense, for example `["assets/models/tuft.glb"]`. They have no collisions. |
| `weights` | list<float> | `[]` | How often each of the `plants` is used compared to the others, for example `[1, 4]`. Plants without a value use 1. |
| `plant_density` | float | `0.5` | Fraction of positions with a plant where the cover is complete, from 0 to 1. |
| `plant_scale` | float | `1` | Scale of the plants. |
| `amount` | float | `0` | Fraction of the surface that is covered, from 0 to 1. With 0, only painted places are covered. |
| `max_height` | float | `2` | Maximum height above the lowest point of the model in meters. The upper edge is uneven. `0` for no limit. |
| `joints` | float | `0.6` | Preference for joints and other low places of the material below, from 0 to 1. |
| `top_faces` | float | `0.5` | Growth on surfaces that face up, at every height, from 0 to 1. |
| `damp_side` | float | `0.5` | How much less grows on the south side, from 0 to 1. |
| `patch_size` | float | `0.8` | Distance between patches in meters. `0` for a uniform cover. |
| `climbs` | bool | `false` | Whether the plants grow upward along the surface from `roots`, for example ivy. |
| `roots` | list<vec3> | `[]` | Positions where climbing plants start, relative to the model. If empty, they start at its lowest point. |
| `length` | float | `4` | Maximum length of climbing plants in meters. |
| `draw_distance` | float | `40` | Maximum distance of the plants from the camera in meters. The cover is always drawn. |
| `seed` | int | `1` | Seed for the patches and plants. |
| `painted` | text | `""` | File with the painted growth and the name of this kind in it, for example `growth/Yard_House.growth#moss`. Edit it by painting in Hex. |

### `ReflectionProbe3D`

Reflections for everything inside its box.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `size` | vec3 | `(10, 10, 10)` | Size of the box around the entity. |
| `blend` | float | `1` | Fade distance inside the edge of the box. |
| `refresh` | once, always | `once` | `once` updates it when it is placed or moved. |
| `priority` | int | `0` | The highest priority applies where boxes overlap. |

### `LightProbeVolume3D`

Bounced light for everything inside its box, including walls at its edge.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `size` | vec3 | `(10, 4, 10)` | Size of the box around the entity. |
| `spacing` | float | `1` | Distance between two probes in meters. |
| `blend` | float | `0.5` | Fade distance outside the box. |
| `priority` | int | `0` | The highest priority applies where boxes overlap. |

### `EnvironmentVolume3D`

An area with its own fog, exposure, bloom and color grading. Uses the shape of the `Collider3D` on the same entity: box, sphere, capsule or cylinder.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `preset` | asset | `""` | The preset for this area, for example `environments/cave.environment.hor`. Only its fog, exposure, bloom and color grading are used. |
| `blend` | float | `2` | Fade distance outside the shape in meters. |
| `priority` | int | `0` | Higher priorities override lower ones. Areas with the same priority are blended where they overlap. |
| `intensity` | float | `1` | Weight of the preset, from 0 to 1. |

### `FogVolume3D`

Fog in one place, for example mist over a pond or dust in a beam of light. Adds to the `fog` of the `Environment3D` and is lit by the sun and all lights.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `shape` | box, sphere | `box` | Outline of the fog. `sphere` fills `size`, so three different sizes give an ellipsoid. |
| `size` | vec3 | `(10, 4, 10)` | Size around the entity in meters. Rotates and scales with the entity. |
| `density` | float | `0.1` | Density, as for `fog.density` of the `Environment3D`. 0 is off. |
| `color` | color | `0xffffff` | Color of the fog. |
| `edge_fade` | float | `0.25` | Part of the volume over which the fog thins out toward the edge, from 0 (hard edge) to 1 (from the center on). |

### `PlantField3D`

Grass inside its box, plus the plants of every `PlantKind3D` on the same entity. Grows on static colliders.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `size` | vec3 | `(20, 10, 20)` | Size of the box around the entity. The ground is searched from top to bottom. |
| `spacing` | float | `0.5` | Distance between two ground samples in meters. |
| `slope_limit` | angle | `40deg` | Maximum slope for growth. |
| `layer` | layers | `all` | Collision layers of the ground. |
| `grows_on` | any, base, red, green, blue | `any` | The `Terrain3D` layer it grows on, thinner at the border to another one. `any` includes ground without layers. |
| `density` | float | `1` | Density where nothing is painted, from 0 to 1. |
| `blades` | float | `600` | Blades per square meter at full density. `0` for a field with only `PlantKind3D` plants. |
| `leaf_share` | float | `0.375` | Fraction of broad leaves near the ground, from 0 to 1, for example clover. They cover the ground. |
| `blade_height` | float | `0.35` | Average height in meters. Individual blades have 0.5 to 1.5 times this height. |
| `blade_width` | float | `0.010` | Width of a blade in meters. |
| `full_density_distance` | float | `8` | Distance up to which all blades are drawn, in meters. |
| `draw_distance` | float | `80` | Distance of the last blades in meters. |
| `root_color` | color | `0x30421f` | Color of a blade at the ground. By default, the color of a `Terrain3D` or textured ground. |
| `tip_color` | color | `0x597335` | Color of a blade at the tip. By default, `ground_color` mixes in the color of a `Terrain3D` or texture. |
| `ground_color` | float | `0.7` | How far the ground color reaches up the blade, from 0 to 1. If changed, plain-colored ground is used too. |
| `patch_size` | float | `0` | Distance between patches of the meadow in meters, for example `12`. Grass is tall and green in patches, shorter and drier between them. `0` for uniform grass. |
| `patch_height` | float | `0.5` | How much shorter the grass is between patches, from 0 to 1. |
| `patch_color` | float | `0.5` | Color variation between patches, from 0 to 1. |
| `painted` | text | `""` | The painted density. Edit it by painting in Hex. |

### `PlantKind3D`

Plants or stones that grow in the `PlantField3D` of the same entity, for example ferns, flowers or bushes. An entity can have several, each with its own model. They have no collisions.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `asset` | asset | `""` | The model file. |
| `density` | float | `1` | Density where nothing is painted, from 0 to 1. |
| `spacing` | float | `0.6` | Distance between two possible positions in meters. |
| `weight` | float | `0.5` | Fraction of positions that are used at full density, from 0 to 1. |
| `scale` | float | `1` | Scale of the model. |
| `scale_spread` | float | `0.25` | Random variation of the scale, from 0 to 1. |
| `slope_limit` | angle | `40deg` | Maximum slope of the ground. |
| `slope_min` | angle | `0deg` | Minimum slope of the ground, for example for stones and dry grass on hillsides. |
| `random_tilt` | angle | `8deg` | Maximum random tilt. |
| `ground_offset` | float | `0` | Height above the ground in meters. Negative values sink it in, for example `-0.2` for a stone. |
| `patch_size` | float | `0` | Distance between groups in meters, for example `8` for flowers. `0` distributes them evenly. Each kind has its own groups. |
| `patch_cover` | float | `0.4` | Fraction of the ground covered by groups, from 0 to 1. `weight` applies inside of them. |
| `draw_distance` | float | `60` | Maximum distance from the camera in meters. Some disappear earlier to avoid a visible line. |
| `wind` | none, grass, bush, tree | `none` | Movement in the `wind` of the `Environment3D`, as for a `Mesh3D`. |
| `cast_shadows` | bool | `true` | Whether it casts shadows. |
| `scales_with_quality` | bool | `true` | Whether lower quality settings show fewer of them. Turn it off for bushes that hide players, so they are visible at every quality, distance and `foliage_amount`. |
| `painted` | text | `""` | The painted density. Edit it by painting in Hex. |

### `ParticleEmitter3D`

Emits particles, for example smoke, sparks, dust or rain.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `emitting` | bool | `true` | Whether it emits particles at its rate. Doesn't affect `burst`. |
| `rate` | float | `20` | Particles per second. |
| `burst_at_start` | int | `0` | Number of particles emitted when the entity appears. |
| `duration` | float | `0` | Duration of emission in seconds. `0` is unlimited. |
| `lifetime` | float | `2` | Lifetime of a particle in seconds. |
| `lifetime_spread` | float | `0.2` | Random variation of the lifetime, from 0 to 1. |
| `prewarm` | bool | `false` | Starts with all particles already in the air. |
| `shape` | point, box, ball, disc | `point` | Where particles are emitted: at the entity or in a shape around it. `disc` is horizontal. |
| `size` | vec3 | `(1, 1, 1)` | Size of the shape in meters. |
| `direction` | vec3 | `(0, 1, 0)` | Direction of movement relative to the entity. |
| `spread` | angle | `30deg` | Spread around `direction`. `360deg` is all directions. |
| `speed` | float | `1` | Speed in m/s. |
| `speed_spread` | float | `0.3` | Random variation of the speed, from 0 to 1. |
| `gravity` | vec3 | `(0, 0, 0)` | Gravity in m/s². `(0, -9.81, 0)` is natural, a small positive y suits warm smoke. |
| `drag` | float | `0` | Air resistance. `1` reduces the speed by about two thirds per second. |
| `wind` | float | `0` | Influence of the `wind` of the `Environment3D`, from 0 to 1. Requires `drag`. |
| `turbulence` | float | `0` | Speed of turbulence in m/s. Requires `drag`. |
| `turbulence_size` | float | `1` | Size of the turbulence in meters. |
| `sprite` | dot, smoke, spark, drop | `dot` | Shape of a particle without an image. |
| `asset` | asset | `""` | The particle image. |
| `start_size` | float | `0.1` | Size at the start of the lifetime in meters. |
| `end_size` | float | `0.1` | Size at the end of the lifetime in meters. |
| `size_spread` | float | `0.2` | Random variation of the size, from 0 to 1. |
| `stretch` | float | `0` | Stretches particles by their speed, as seconds of movement. Smoke then looks like flames. |
| `max_spin_speed` | angle | `0deg` | Maximum rotation speed, in both directions. |
| `start_color` | color | `0xffffff` | Color at the start of their lifetime. |
| `end_color` | color | `0xffffff` | Color at the end of their lifetime. |
| `start_emissive_strength` | float | `0` | Emitted light at the start of the lifetime. Flames visible in daylight require several thousand. |
| `end_emissive_strength` | float | `0` | Emitted light at the end of their lifetime. |
| `fade_in` | float | `0.05` | Fraction of the lifetime for fading in, from 0 to 1. |
| `fade_out` | float | `0.3` | Fraction of the lifetime for fading out, from 0 to 1. |
| `lit` | float | `1` | How much surrounding light affects them, from 0 to 1. Use `0` for fire and sparks. |
| `blend_mode` | alpha, additive | `alpha` | Blend mode. Use `additive` for fire and sparks. |
| `softness` | float | `0.2` | Distance to a surface in meters at which they fade, to avoid hard edges. |
| `collision` | passes, ends, bounces, stays, splashes | `passes` | What happens when a particle reaches the ground. Only static colliders count, seen from above. With `space: local`, particles fall through. |
| `bounce` | float | `0.4` | Bounce height with `collision: bounces`, from 0 to 1. |
| `layer` | layers | `all` | Collision layers of the ground. |
| `space` | world, local | `world` | `world` keeps particles in place when the entity moves, `local` moves them with it. |
| `follows_camera` | bool | `false` | Moves the shape with the camera, for rain and dust that are everywhere. The position of the entity is then relative to the camera. |
| `max_particles` | int | `1024` | Maximum number of particles. |
| `seed` | int | `1` | Random seed. The same number creates the same particles. |
| `burst(count: int)` |  | | Emits a number of particles at once, independent of `rate` and `emitting`. |

### `Camera3D`

Looks along the entity's -Z.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `fov` | angle | `70deg` | Vertical field of view of a perspective camera. |
| `near` | float | `0.05` | Near plane in meters. Anything closer isn't drawn. |
| `active` | bool | `true` | Whether this is the active camera. |
| `projection` | perspective, orthographic | `perspective` |  |
| `height` | float | `10` | Height of the view of an orthographic camera. |
| `focal_length` | float? | `null` | Focal length in millimeters for 35 mm film: 24 for wide angle, 50 for normal, 85 for portraits. An alternative to `fov`, so only one of the two can be set. |
| `aperture` | float? | `null` | The f-number. 1.4 blurs strongly out of focus, 16 hardly. If not set, everything is in focus. |
| `focus_distance` | float | `10` | Focus distance in meters. Requires `aperture`. |
| `bokeh_blades` | int | `0` | Number of aperture blades, which shape blurred lights: 5 to 12, or 0 for a round aperture. |
| `motion_blur` | float | `0` | Motion blur as the fraction of a frame the shutter is open, from 0 to 1. Film uses 0.5. |
| `vignette` | float | `0` | Strength of darker corners, from 0 to 1. |
| `chromatic_aberration` | float | `0` | Offset of red and blue towards the edge of the image, from 0 to 1. |
| `lens_dirt_intensity` | float | `0` | Strength of lens dirt in glowing areas, from 0 to 1. Requires `bloom` of the `Environment3D`. |
| `lens_dirt_texture` | asset | `""` | Texture of the lens dirt, bright where the lens is dirty. By default, dust and dried spots. |
| `show(fade?: duration, ease?: choice): Task<bool>` |  | | Makes this camera active and deactivates the previous one. With `fade`, the view blends within that time, for example `scene.Door.eye.show(fade: 800ms)`. Without it, the view cuts. `await` returns `true` when finished, or `false` if another camera was shown first. |
| `look_at(place?: place)` |  | | Keeps the camera turned towards a world position or an entity, like the head of a `Locomotion3D`. Without an argument, it stops following. |
| `screen_to_ray(point: vec2): Ray3D?` |  | | Converts viewport coordinates to a ray for `physics3d.raycast`. `(0, 0)` is the center and Y 1 the top edge, as in `input.pointer()`. |
| `world_to_screen(place: vec3): vec2?` |  | | Converts a world position to viewport coordinates. Returns `null` behind the camera. |

### `SpringArm3D`

Keeps a camera at a distance behind its pivot and moves it closer if something is in between.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `length` | float | `4` | Maximum distance from the pivot to the camera in meters. |
| `radius` | float | `0.2` | Minimum distance to walls in meters. |
| `layer` | layers | `all` | The layers that block it. |
| `return_speed` | float | `8` | Speed at which it returns to its full length, in m/s. |

### `Breakable3D`

Breaks the model or block of the same entity into chunks on a strong impact. The shape of the chunks depends on the surface type: lumps for stone and brick, splinters for wood, shards for glass, clay and ice.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `chunks` | int | `24` | Approximate number of chunks. |
| `strength` | float | `1` | Strength relative to the default of its surface type. 2 withstands an impact twice as strong. |
| `seed` | int | `0` | Random seed for the shape of the chunks. |
| `interior` | asset | `""` | Texture of the fracture surfaces, repeated every meter. By default, the look of the object itself. A `Material3D` with the slot `interior` overrides it. |
| `pattern` | auto, even, point, grain, slabs | `auto` | Fracture pattern. `auto` follows the surface type, `even` makes chunks of similar size, `point` makes them smaller towards `center`, `grain` cuts long splinters along the longest side, `slabs` cuts flat layers. |
| `center` | vec3 | `(0, 0, 0)` | Position of the smallest chunks with `pattern: point`, in the space of the model. |
| `repair` | bool | `false` | Closes an open or flat model before it is cut. The model itself doesn't change. Without it, an open model doesn't break and the engine reports the number of open edges. |
| `thickness` | float | `0.02` | Thickness in meters that `repair` gives to flat surfaces. |
| `anchored` | list<vec3> | `[]` | Positions in the space of the model. The chunks that contain them never come loose. Chunks that touch a static collider at the start hold without it. |
| `baked` | asset | `""` | Baked chunks (`.chunks.glb`) from Hex. The game loads them and cuts nothing, and `chunks`, `seed`, `pattern`, `center`, `repair` and `thickness` have no effect. |
| `lifetime` | float | `0` | Time in seconds after which loose chunks disappear. With 0, they stay until the limit of the scene is reached. |
| `broken` | float | | Only to read. Fraction that has broken off, from 0 (intact) to 1. The largest part of a `RigidBody3D` counts as remaining, so check for `broken > 0.5` instead of 1. |
| `shatter(at?: vec3, impulse?: float)` |  | | Breaks it. Without `impulse`, it breaks completely. With `impulse` in newton seconds, it breaks like after an impact of that strength at `at`, possibly not at all. The default for `at` is its center. |

### `Cut3D`

Removes a part of the model or block of the same entity, for example a corner of a wall. Hex applies the cut and stores the result in a file, so it has no cost in the game. An entity can have several.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `shape` | sphere, box, stroke | `sphere` | Shape of the region. `stroke` follows `points`. |
| `center` | vec3 | `(0, 0, 0)` | Center of the region in the space of the model. |
| `size` | vec3 | `(1, 1, 1)` | Size of the region in meters. A stroke only uses x, its width. |
| `rotation` | vec3 | `(0, 0, 0)` | Pitch, yaw and roll of the region in degrees. |
| `points` | list<vec3> | `[]` | Points of a stroke in the space of the model. |
| `jaggedness` | float | `0.5` | Roughness of the fracture surface, from 0 (smooth) to 1. |
| `interior` | asset | `""` | Texture of the fracture surface, repeated every meter. A file with the same name and the ending `_normal` adds relief. By default, the look of the model. |
| `thickness` | float | `0.2` | Thickness in meters of walls that are modeled as flat surfaces. |
| `support_width` | float | `0.25` | Minimum width in meters of a connection at the cut. Zero leaves any piece that is still connected. |
| `masonry` | vec3 | `(0, 0, 0)` | Repeating joint spacing in world meters along x, y (course height), and z, each between 0.025 and 0.6 m. For an upright sphere or box, this follows a running bond aligned with the region's rotation, with alternate courses offset by half a unit. With masonry on, `chunks` shifts how many bricks stay joined per rubble piece (up to 256 pieces). Zero uses the rough fracture. |
| `masonry_origin` | vec3 | `(0, 0, 0)` | The starting joint of an even course in model space. Match it to the brick or stone pattern on the wall. |
| `removed` | vanish, rubble | `vanish` | What happens to the removed part. `rubble` leaves it on the ground in pieces. |
| `chunks` | int | `24` | Approximate number of pieces with `removed: rubble`. |
| `seed` | int | `0` | Random seed for the fracture surface and the pieces. |
| `model` | asset | `""` | The model before the first cut. Set by Hex. |
| `baked` | asset | `""` | The model after all cuts (`.glb`). Set by Hex. |

### `Ruin3D`

A recipe for turning the model or block beside it into a ruin. Hex applies the recipe and stores the result in a file.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `amount` | float | `0.5` | Overall degree of damage, from 0 to 1. |
| `missing` | float | `0.5` | Amount of large missing parts, from 0 to 1. |
| `chips` | float | `0.5` | Amount of chipped edges, from 0 to 1. |
| `cracks` | float | `0.3` | Amount of cracks across the surface, from 0 to 1. |
| `lean` | float | `0` | How far a broken section leans, from 0 to 1. |
| `rubble` | float | `0.5` | Amount of settled rubble, from 0 to 1. |
| `growth` | float | `0.4` | Amount of growth where a preset is chosen in Hex, from 0 to 1. |
| `seed` | int | `1` | Random seed of the ruin. |
| `model` | asset | `""` | The original model. Set by Hex. |
| `baked` | asset | `""` | The model after the ruin is applied (`.glb`). Set by Hex. |

### `Joint3D`

Connects the body to another one or to the world, in their current position.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `kind` | hinge, ball, slider, fixed | `hinge` | `hinge` rotates around the axis, `ball` rotates freely, `slider` moves along the axis. |
| `to` | text | `""` | Name of the connected entity. By default, the next body above, otherwise the world. |
| `anchor` | vec3 | `(0, 0, 0)` | Position of the joint relative to its entity. |
| `axis` | vec3 | `(0, 1, 0)` | Rotation axis of a hinge or direction of a slider. |
| `limited` | bool | `false` | Limits the movement to min and max. |
| `min` | float | `-90` | Minimum relative to the initial position, as a number: degrees for a hinge, meters for a slider. |
| `max` | float | `90` | Maximum relative to the initial position, as a number: degrees for a hinge, meters for a slider. |
| `motor_speed` | float | `0` | Target speed as a number: degrees per second for a hinge, m/s for a slider. |
| `motor_force` | float | `0` | Maximum force of the motor. 0 turns the motor off. |
| `spring` | float | `0` | Strength of the spring towards the initial position. |
| `damping` | float | `0` | Damping of the spring. |
| `collision` | bool | `false` | Whether the two bodies can collide with each other. |

### `RigidBody3D`

A body moved by physics.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `kind` | dynamic, kinematic | `dynamic` | A kinematic body is moved by its transform and pushes others. |
| `mass` | float? | `null` | Mass in kilograms. By default, calculated from the size of the colliders, their `surface` and `hollow`. |
| `total_mass` | float | | Only to read. Actual mass in kilograms, whether set or calculated. |
| `hollow` | float | `0` | Fraction of air, from 0 to 1, for example for a crate or barrel. Only applies without `mass`. |
| `wind` | float | `1` | Influence of the `wind` of the `Environment3D`. With 0, wind has no effect. |
| `velocity` | vec3 | `(0, 0, 0)` | Speed in m/s. |
| `angular_velocity` | vec3 | `(0, 0, 0)` | In radians per second. |
| `friction` | float? | `null` | Friction. 0 slides. By default, taken from the `surface` of the collider, or 0.5 if unknown. |
| `restitution` | float | `0` | Bounciness. |
| `linear_damping` | float | `0` | Damping of the speed. |
| `angular_damping` | float | `0` | Damping of the rotation. |
| `gravity_scale` | float | `1` | Factor for gravity. 0 floats. |
| `lock_rotation` | bool | `false` | Prevents rotation. |
| `continuous` | bool | `false` | Continuous collision detection, for small, fast bodies. |
| `apply_impulse(impulse: vec3, at?: vec3)` |  | | Applies an impulse to a dynamic body, at its center or at a world position. |

### `CharacterBody3D`

A character that handles slopes, steps, platforms and walls.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `slope_limit` | angle | `46deg` | Maximum slope it can stand on. |
| `step_height` | float | `0.35` | Maximum step height without a jump, in meters. |
| `snap_distance` | float | `0.25` | Maximum distance to the floor at which it stays on the ground, in meters, for stairs and slopes. |
| `skin_width` | float | `0.02` | Minimum distance to obstacles in meters. |
| `push_force` | float | `600` | Force for pushing objects, in newtons. A wooden crate of one meter requires 520 on a stone floor. |
| `inherit_platform` | bool | `true` | Whether it moves with the platform it is on. |
| `velocity` | vec3 | `(0, 0, 0)` | Speed in m/s. |
| `floor_normal` | vec3 | | Only to read. Normal of the floor. |
| `platform_velocity` | vec3 | | Only to read. Velocity of the platform. |
| `on_floor(): bool` |  | | Whether it was on a floor after the last step. |
| `on_wall(): bool` |  | | Whether it touched a wall in the last step. |
| `on_ceiling(): bool` |  | | Whether it touched a ceiling in the last step. |
| `leave_floor()` |  | | Detaches from the floor, for a jump. |

### `NavMesh3D`

The walkable area for every `NavMeshAgent3D` in this box. The entity is the center of the box, which doesn't rotate with it. Static colliders are ground, and bodies at rest are obstacles. Paths update when walls break, doors open or water rises. Agents larger than `radius` and `height` require their own `NavMesh3D`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `size` | vec3 | `(60, 12, 60)` | Size in meters. Must be high enough to include every floor. |
| `radius` | float | `0.4` | Radius of an agent in meters. Agents keep this distance from walls. |
| `height` | float | `1.8` | Height of an agent in meters. |
| `step_height` | float | `0.35` | Maximum step height in meters. Should match the `CharacterBody3D` of the agents. |
| `slope_limit` | angle | `46deg` | Maximum slope. Should match the `CharacterBody3D` of the agents. |
| `wade_depth` | float | `0.6` | Maximum water depth for walking, in meters. Agents avoid deeper water. With 0, they avoid all water. |
| `layer` | layers | `all` | Collision layers of ground and obstacles. |
| `path(from: vec3, to: vec3): Task<list<vec3>?>` |  | | Finds the shortest path between two world positions, for example `await scene.Ground.nav_mesh.path(me.world_position, to: goal)`. The list includes the goal, but not the start. `null` if there is no path. After a scene starts, it waits until the navigation mesh is ready. |
| `nearest(position: vec3, within: float): vec3?` |  | | The nearest walkable position, at most `within` meters away. `null` if there is none, or if the navigation mesh isn't ready yet after a scene starts. |

### `NavMeshAgent3D`

Moves a figure to a target along a path of its `NavMesh3D`. Belongs on the entity of the `CharacterBody3D`, whose `velocity` it sets while moving. Without a body, it is moved over the ground directly, which is faster but has no collisions or falling.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `speed` | float | `3.5` | Speed in m/s. |
| `acceleration` | float | `12` | Acceleration and deceleration in m/s². |
| `turn_speed` | angle | `540deg` | Maximum turning speed towards its direction. With 0, it doesn't turn automatically, for example to keep facing an enemy. |
| `avoidance` | bool | `true` | Whether it avoids other `NavMeshAgent3D`. |
| `state` | standing, moving, stuck | | Only to read. The current state. `standing` has no goal or has reached it. `stuck` has no path or makes no progress, until the next `move_to` or `stop`. |
| `goal` | vec3? | | Only to read. The current goal, or `null` if it isn't moving. |
| `move_to(position: vec3, within?: float): Task<bool>` |  | | Moves to a world position, for example `await me.agent.move_to(scene.Player.world_position, within: 1.5)`. `await` returns `true` when it is at most `within` meters away, or `false` if it can't get there, is stopped or gets another goal. Without `within`, it moves as close as possible. Can be called in every tick for a moving goal. |
| `follow(path: Path3D, repeat?: bool): Task<bool>` |  | | Moves along a `Path3D` of the scene, for example `me.agent.follow(scene.Round.path, repeat: true)`. Starts at the nearest point. `await` returns `true` at the end. With `repeat`, it loops on a `closed` path, turns around at the ends of an open one, and never returns `true`. |
| `stop()` |  | | Stops. A waiting `move_to` or `follow` returns `false`. |

### `Collider3D`

Static, unless the same entity has a `RigidBody3D` or `CharacterBody3D`.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `shape` | box, sphere, capsule, cylinder, convex, mesh | `box` | `convex` and `mesh` use the mesh of the same entity. |
| `size` | vec3 | `(1, 1, 1)` | Size of a box. |
| `radius` | float | `0.5` | Radius of a sphere or capsule in meters. |
| `height` | float | `2` | Total height of a capsule or cylinder. |
| `offset` | vec3 | `(0, 0, 0)` | Offset of its center from the entity. |
| `sensor` | bool | `false` | Reports contacts without blocking. |
| `surface` | auto, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `auto` | Surface type for mass, friction, footstep sounds and the look in rain. `auto` uses the painted ground, the material or words in a name. |
| `layer` | layers | `[1]` | The layers this collider is in. |
| `mask` | layers | `all` | The layers it collides with. |

### `AudioSource3D`

A sound with a position.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `audio` | asset | `""` | The sound file. |
| `bus` | music, effects, interface | `effects` | The audio bus that controls its volume. |
| `volume` | float | `1` | From 0 (silent) to 1. |
| `pitch` | float | `1` | Playback speed. 2 is one octave higher. |
| `loop` | bool | `false` | Repeats the sound. |
| `autoplay` | bool | `false` | Starts with the scene. |
| `spatialize` | bool | `true` | Plays at the position of the entity. If off, it is the same everywhere. |
| `min_distance` | float | `1` | Distance up to which it has full volume. |
| `max_distance` | float | `40` | Distance from which it is silent. |
| `rolloff` | linear, logarithmic | `linear` | Volume curve between min_distance and max_distance. |
| `fade_in` | float | `0` | Fade-in time in seconds. |
| `cone_angle` | angle | `360deg` | Full angle of the cone along -Z in which it is heard. |
| `occlusion` | float | `1` | How much walls between it and the listener muffle it, from 0 to 1. |
| `reverb` | float | `1` | Reverb of the room around the listener, from 0 to 1. |
| `play()` |  | | Starts the sound. |
| `stop()` |  | | Stops the sound. |

### `AudioArea3D`

Plays a sound where the listener is inside an area. The sound and room reverb fade outside the area.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `shape` | box, sphere | `box` | Shape of the area. A sphere with different dimensions is an ellipsoid. |
| `size` | vec3 | `(6, 6, 6)` | Full dimensions of the area in meters, before entity scale. |
| `sound` | asset | `""` | Sound file for the area. May be empty for a reverb-only area. |
| `volume` | float | `1` | Volume inside the area, from 0 to 2. |
| `fade` | float | `1` | Meters outside the area over which the sound and reverb fade to silence. |
| `loop` | bool | `true` | Repeat the sound while the listener is inside. |
| `bus` | music, effects, interface | `effects` | The audio bus that controls the volume. |
| `reverb` | [a group](#audioarea3dreverb) | | Reverb of the area. |

#### `AudioArea3D.reverb`

Reverb of the area.

| | Type | Without it | |
| --- | --- | --- | --- |
| `preset` | off, room, hall, cave, valley | `off` | The decay used when the value below is zero. |
| `wet` | float | `0.25` | Amount of reverb applied to sounds heard inside. |
| `decay` | float | `0` | Seconds for the reverb to decay by 60 dB. Zero uses the preset. |

### `Footsteps3D`

Footstep sounds for a `CharacterBody3D` or anything else that moves on the ground. With an `Animator3D` below it, steps follow the feet of the model, otherwise the distance moved. Add a `FootstepSound3D` for each surface type.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `audio` | asset | `""` | The step sound for ground without a matching `FootstepSound3D`. |
| `volume` | float | `0.6` | Volume of a step at full speed, from 0 to 1. |
| `full_speed` | float | `6` | Speed at which steps have full volume, in m/s. Slower steps are quieter. |
| `variation` | float | `0.08` | Random variation of the pitch, from 0 to 0.5. |
| `stride` | float | `1` | Length of a step without a visible model, relative to the default for that speed. |
| `landing` | float | `1.3` | Volume of a landing relative to a step at full speed. 0 is off. |
| `max_distance` | float | `25` | Distance from which it is silent. |
| `layer` | layers | `all` | Collision layers of the ground. |

### `FootstepSound3D`

The sound of `Footsteps3D` for a surface type. Several for the same type alternate.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `surface` | any, stone, brick, gravel, sand, earth, mud, grass, wood, metal, glass, clay, cloth, ice, snow, flesh, plastic | `any` | The surface type, or `any` for all without a sound of their own. The ground sets it with `surface` or a word in the name of the painted layer, the material or the entity, for example `gravel`. Brick uses the sound for stone if it has none. |
| `audio` | asset | `""` | The step sound. |

### `Streaming3D`

How much of a scene larger than 1 km is loaded around the camera. The scene is loaded in cells even without it. One per scene is enough.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `distance` | float | `0` | Distance from the camera within which cells are loaded, in meters. Simplified meshes are displayed behind it. `0` uses the distance of the quality preset. |

### `Area3D`

A part of the scene in its own scene file, which can also be opened alone. The entities of the file are children of this entity. Only an entity at the root of the scene can have an area.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `scene` | asset | `""` | The 3D scene file. Its `Camera3D`, `DirectionalLight3D`, `Environment3D` and `Streaming3D` at the root are used only when it is opened alone. |

### `Landscape3D`

A generated landscape around the origin with hills, rivers, forest and meadows, loaded in cells around the camera. Its plants and ground come from a `biome` prefab. One per scene.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `biome` | asset | `""` | The prefab with the plants and the ground: an entity with a `TreeStand3D` for each group of trees, one with a `GroundCover3D` for each plant on the ground, and one with a `Terrain3D` and its layers. |
| `seed` | int | `1` | Random seed. The same number creates the same landscape. |
| `size` | float | `4096` | Length of a side in meters. Rounded to a multiple of 256. |
| `tree_density` | float | `480` | Trees per hectare, averaged over the landscape including water and meadows. |
| `bush_density` | float | `48` | Bushes per hectare, averaged over the landscape including water and meadows. |
| `edits` | asset | `""` | Folder with the changes made by hand in Hex: painted ground, and removed or added plants. |

### `TreeStand3D`

A group of trees in the biome of a `Landscape3D`, repeated all over the landscape. Every entity below it with a `Mesh3D` is a tree.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `habitat` | mixed, bank, edge, snag | `mixed` | Where it grows: in the forest, on banks, at the edge of meadows, or rarely in the forest for a stand with dead trees. A biome needs a `mixed` one. |

### `GroundCover3D`

A plant or stone on the ground of a `Landscape3D`, with the model of the `Mesh3D` on the same entity. Belongs in the biome.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `kind` | grass, flower, fern, small_fern, scrub, bush, sapling, roots, debris, branch, deadwood, rock, gravel, reed, cattail, sedge | `grass` | What it is, which decides where and how densely it is placed. A biome can have several of `flower`, `bush`, `debris` and `rock`, and one of each other kind. |
| `moisture` | float | `0.5` | Preferred moisture of the ground for a `bush`, from 0 to 1. The other kinds ignore it. |

### `AudioListener3D`

The position from which sounds are heard.

| | Type | Without it | |
| --- | --- | --- | --- |
| `enabled` | bool | `true` | Whether it is active. |
| `active` | bool | `true` | Whether this is the active listener. |

## Layouts: elements

A `*.layout.hor` file displays these elements over a scene, for example `button play { label: "Play", on_pressed: "play" }`, or in the window of an app, for example `button play { label: "Play", on_pressed: play() }`. The events of an app are listed below each element, with the type of `value`.

### Properties of every element

| | Type | |
| --- | --- | --- |
| `anchor` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | Point of the parent that the component is attached to: center, top_left, bottom ... |
| `pivot` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | Point of the component that is placed on the anchor. Default: same as the anchor |
| `pos` | vec2 | Position relative to the anchor in the parent. x points right, y points up |
| `size` | vec2 | Width and height. 0 fits the content |
| `fill` | none, horizontal, vertical, both | Fills the available width, height or both of the parent. Overrides size |
| `padding` | insets | Space between the edges and the content. One number for all sides, or left, top, right, bottom |
| `visible` | bool | Whether the component is drawn. A hidden component takes no space |
| `enabled` | bool | Whether the component accepts input. Disabled controls are dimmed |
| `glass` | bool | Background blur radius in pixels. 0: no blur. The background becomes translucent |
| `grip_reach` | number | Distance outside the edge at which the resize handle still reacts, in pixels |
| `grip_size` | number | Thickness of the resize handle along an edge in pixels |
| `hover` | none, grow, shrink, lift, nudge, pulse, glow | Animation on hover or gamepad focus: grow, shrink, lift, nudge, pulse, glow or none |
| `hover_amount` | number | Strength of the hover animation. 0 uses the default. A fraction of the size for grow, shrink and pulse, units for lift and nudge, a factor of the hover color for glow |
| `hover_time` | number | Duration of the hover animation in seconds, for both directions |
| `intro` | none, pop, fade, slide | Entrance animation when the layout is shown: fade, pop, slide or none |
| `intro_delay` | number | Delay of the entrance animation in seconds. Increase it per item for a staggered list |
| `intro_easing` | linear, out_quad, out_cubic, in_out_cubic, out_back, out_elastic, out_bounce | Easing of the entrance animation, such as out_cubic or out_back. Empty uses the default of the animation |
| `intro_offset` | vec2 | Start offset of a slide animation. (-300, 0) starts on the left |
| `intro_time` | number | Duration of the entrance animation in seconds |
| `layer` | text | Layer name. The program shows and hides all components of a layer together. compositor.hidden_layers sets the layers hidden at start |
| `lift` | number | Size of the drop shadow in pixels. 0: no shadow |
| `max_size` | vec2 | Maximum size when resized. 0: no limit |
| `min_size` | vec2 | Minimum size when resized |
| `preserve_focus` | bool | Whether a click on the component or its content keeps the current keyboard focus, for example for a toolbar above an editor |
| `resizable` | left, right, top, bottom, horizontal, vertical, all | Whether the edges listed in `resize` can be dragged |
| `resize` | left, right, top, bottom, horizontal, vertical, all | Edges that can be dragged to resize the component |
| `scale` | vec2 | Scale factor for the automatic size. Only used without an explicit size |
| `shown` | bool | Whether the component is on screen. A change plays the slide animation if one is set |
| `slide` | none, left, right, up, down | Direction in which the component slides out when shown is false: left, right, up, down or none. Its space collapses with it |
| `slide_as_unit` | bool | Whether surface, shadow and content slide as a unit and are clipped at the edge, like a drawer |
| `slide_time` | number | Duration of the slide animation in seconds |
| `tooltip` | text | Text of the tooltip |
| `z` | number | Draw order. Values above 0 are drawn on top of the layout and aren't clipped by the parent |

### `label` in a layout

Static text, optionally wrapped. A value without a name sets `text`.

| | Type | |
| --- | --- | --- |
| `text` | text | Text of the label |
| `color` | color | Color. Default: color of the skin |
| `align` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | Alignment of the text: left, center, right, top_left ... |
| `bold` | bool | Whether the text is bold |
| `code_language` | text | Default language for Markdown code blocks without one, such as hidl or cs. Empty: no highlighting |
| `dim` | bool | Whether the text uses the muted color of the theme. Ignored if color is set |
| `ink_role` | default, muted, accent, success, warning, danger, info, on_accent | Text color role: default, muted, accent, success, warning, danger, info or on_accent |
| `markdown` | bool | Renders the text as Markdown: **bold**, *italic*, `code`, # headings, - lists, > quotes, --- rules and [links](https://example.com). The tags [b], [i], [color:#ff8040] and [size:1.5] always work |
| `selectable` | bool | Whether the text can be selected and copied. A click focuses the label |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `wrap` | bool | Whether long text wraps. Otherwise it overflows |
| `wrap_around` | list | Component or list of components that wrapped text flows around. Images from files use their visible shape, others their bounds |

### `button` in a layout

Button, activated by pointer, keyboard or gamepad. Can contain other elements. A value without a name sets `label`.

| | Type | |
| --- | --- | --- |
| `label` | text | Text of the button |
| `align` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | Alignment of the text: left, center, right, top_left ... |
| `animated` | bool | Whether the button animates on hover and press |
| `danger` | bool | Whether the action is destructive (Delete, Don't Save). Filled with the error color. Never focused first in a dialog |
| `flat` | bool | Whether the button has no background and border until hovered. Selected, it has an accent tint |
| `icon` | text | Codicon in front of the text, such as save, folder, git-branch or play. $(name) inserts an icon in any text |
| `indicator` | none, left, right, top, bottom, horizontal, vertical, all | Edges with an accent line while selected, for example "left" |
| `lbl_scale` | number | Text size. 0 uses the size of the skin |
| `primary` | bool | Whether this is the default button. Filled with the accent color |
| `selected` | bool | Whether the button is selected |
| `spr_scale` | vec2 | Deprecated name of scale |
| `style` | text | Skin sprite of the component. The ... button opens a list. The name excludes suffixes such as _hover, _on and _frame |
| `suppress_selected_fill` | bool | Whether a selected flat button has no tint and border, for layouts with their own selection style |
| `tinted` | bool | Whether the button has a tinted background and an outline in its tone |
| `tone` | neutral, accent, success, warning, danger, info | Color role: neutral, accent, success, warning, danger or info |
| `on_pressed` | text | Name passed to `on_pressed` of all behaviours in the scene when the element is pressed |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_pressed` | none | called on press, as in `on_pressed: add()` |

### `toggle` in a layout

Check box. A value without a name sets `label`.

| | Type | |
| --- | --- | --- |
| `label` | text | Text of the button |
| `lbl_scale` | number | Text size. 0 uses the size of the skin |
| `spr_scale` | vec2 | Deprecated name of scale |
| `state` | bool | Whether the control is on |
| `style` | text | Skin sprites of the box, without the suffixes _on and _off |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | bool | called on toggle, `value` is the new state |

### `progress_bar` in a layout

Progress bar, such as a health bar. A value without a name sets `progress`.

| | Type | |
| --- | --- | --- |
| `progress` | number | Fill level from 0 to 1 |
| `fill_color` | color | Color of the fill. Default: sprite or accent color of the skin |
| `ghost` | number | Level of the ghost fill behind the fill, from 0 to 1. Shows recent damage, for example. The program animates it |
| `ghost_color` | color | Color of the ghost fill |
| `reverse` | bool | Whether the bar fills from right to left |
| `segment_gap` | number | Gap between segments in pixels |
| `segments` | number | Number of segments. 1: one continuous bar |
| `show_text` | bool | Whether the percentage is shown on the bar |
| `style` | text | Skin sprites of the bar, without the suffixes _frame and _fill |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `track_color` | color | Color of the empty part of the bar |

### `slider` in a layout

Slider with a minimum and a maximum.

| | Type | |
| --- | --- | --- |
| `label` | text | Label above the field |
| `value` | number | Value between min and max |
| `min` | number | Value at the left end |
| `max` | number | Value at the right end |
| `error` | text | Error message below the field, in red. Empty: no error |
| `handle` | text | Skin sprite of the handle. `style` sets the track |
| `step` | number | Step size. 0: continuous |
| `style` | text | Skin sprites of the track, without the suffixes _frame and _fill |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | what it holds | called when the user changes the number, `value` is the new number |

### `textbox` in a layout

Single-line text input.

| | Type | |
| --- | --- | --- |
| `text` | text | Initial text |
| `label` | text | Label above the field |
| `button` | text | Text of a button inside the box. Empty: no button |
| `button_side` | text | Side of the button inside the box: left or right |
| `button_width` | number | Width of the button inside the box |
| `error` | text | Error message below the field, in red. Empty: no error |
| `max_length` | number | Maximum number of characters |
| `placeholder` | text | Placeholder text while empty |
| `secret` | bool | Whether the text is masked, as for a password. Masked text can't be copied and isn't recorded with the input |
| `style` | text | Skin sprite of the box, without the suffix _focused. Default: textbox |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | text | called on every change, `value` is the current text |
| `on_submitted` | text | called on Enter, `value` is the current text |
| `on_button` | none | called when the button in the box is pressed |

### `panel` in a layout

Container with an optional background. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `background` | text | Skin sprite for the frame. The ... button opens a list |
| `clip` | bool | Whether the content is clipped at the edges |
| `inset` | number | Distance between the edges and the background. Doesn't affect the content |
| `outline` | color | Border color. Empty: no border |
| `preview_count` | number | Number of placeholder items in the preview. The program doesn't see them |
| `radius` | number | Corner radius of the background. 0 uses the radius of the skin |
| `stagger` | number | Delay between the entrance animations of consecutive children in seconds |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | Background color role: canvas, panel, raised, card, overlay, field, control or tint |
| `template` | text | Layout file used as a template for items or tab pages that the program adds |

### `group` in a layout

Group without visuals, for moving or hiding children together. Can contain other elements.

### `stack` in a layout

Arranges children in a row or column. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `background` | text | Skin sprite for the frame. The ... button opens a list |
| `clip` | bool | Whether the content is clipped at the edges |
| `direction` | vertical, horizontal | Direction of the children: vertical or horizontal |
| `inset` | number | Distance between the edges and the background. Doesn't affect the content |
| `outline` | color | Border color. Empty: no border |
| `preview_count` | number | Number of placeholder items in the preview. The program doesn't see them |
| `radius` | number | Corner radius of the background. 0 uses the radius of the skin |
| `spacing` | number | Space between children. Negative: use the spacing of the skin |
| `stagger` | number | Delay between the entrance animations of consecutive children in seconds |
| `stretch` | bool | Whether children fill the cross axis: the width of a vertical stack, the height of a horizontal one |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | Background color role: canvas, panel, raised, card, overlay, field, control or tint |
| `template` | text | Layout file used as a template for items or tab pages that the program adds |

### `grid` in a layout

Arranges children in a grid with a fixed column count. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `background` | text | Skin sprite for the frame. The ... button opens a list |
| `clip` | bool | Whether the content is clipped at the edges |
| `columns` | number | Number of children per row |
| `inset` | number | Distance between the edges and the background. Doesn't affect the content |
| `outline` | color | Border color. Empty: no border |
| `preview_count` | number | Number of placeholder items in the preview. The program doesn't see them |
| `radius` | number | Corner radius of the background. 0 uses the radius of the skin |
| `spacing` | number | Space between children. Negative: use the spacing of the skin |
| `stagger` | number | Delay between the entrance animations of consecutive children in seconds |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | Background color role: canvas, panel, raised, card, overlay, field, control or tint |
| `template` | text | Layout file used as a template for items or tab pages that the program adds |

### `scroll` in a layout

Scrollable container. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `background` | text | Skin sprite for the frame. The ... button opens a list |
| `bar_gap` | number | Space between the content and the scroll bar |
| `bar_width` | number | Width of a bar with its gap. 0 fills the width of the graph |
| `clip` | bool | Whether the content is clipped at the edges |
| `fade` | number | Height of the fade at the top and bottom edge while more content follows. 0: no fade |
| `inset` | number | Distance between the edges and the background. Doesn't affect the content |
| `offset` | number | Scroll offset from the top |
| `outline` | color | Border color. Empty: no border |
| `preview_count` | number | Number of placeholder items in the preview. The program doesn't see them |
| `radius` | number | Corner radius of the background. 0 uses the radius of the skin |
| `stagger` | number | Delay between the entrance animations of consecutive children in seconds |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | Background color role: canvas, panel, raised, card, overlay, field, control or tint |
| `template` | text | Layout file used as a template for items or tab pages that the program adds |
| `wheel_step` | number | Scroll distance per mouse wheel step |

### `divider` in a layout

Separator line.

| | Type | |
| --- | --- | --- |
| `color` | color | Color of the line. Default: color of the skin |
| `direction` | vertical, horizontal | Direction of the line: horizontal or vertical |
| `thickness` | number | Thickness of the line |

### `spacer` in a layout

Empty space of a fixed size.

| | Type | |
| --- | --- | --- |
| `space` | vec2 | Size of the space in both directions. 0 uses the spacing of the skin |

### `list` in a layout

List box with single selection.

| | Type | |
| --- | --- | --- |
| `value` | list | Selected item |
| `index` | number | Index of the selected row, starting at 0. -1: none |
| `items` | list | Rows of the list |
| `row_height` | number | Row height. 0 fits one line of text |
| `rows` | number | Number of visible rows. The rest scrolls |
| `style` | text | Skin sprite behind the rows. Default: the background of a field |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | text | called on selection, `value` is the selected entry |
| `on_opened` | text | called on double-click, `value` is the row |

### `dropdown` in a layout

Drop-down list.

| | Type | |
| --- | --- | --- |
| `label` | text | Label above the field |
| `value` | text | Selected option |
| `error` | text | Error message below the field, in red. Empty: no error |
| `index` | number | Index of the selected row, starting at 0. -1: none |
| `items` | list | Rows of the list |
| `max_rows` | number | Maximum number of options shown in the open list. The rest scrolls |
| `options` | list | Available options, in order |
| `style` | text | Skin sprite of the component. The ... button opens a list. The name excludes suffixes such as _hover, _on and _frame |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | text | called on selection, `value` is the selected entry |

### `selector` in a layout

Selects one option with previous and next arrows.

| | Type | |
| --- | --- | --- |
| `label` | text | Label above the field |
| `value` | text | Selected option |
| `error` | text | Error message below the field, in red. Empty: no error |
| `index` | number | Index of the selected row, starting at 0. -1: none |
| `items` | list | Rows of the list |
| `options` | list | Available options, in order |
| `style` | text | Skin sprite of the component. The ... button opens a list. The name excludes suffixes such as _hover, _on and _frame |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | text | called on selection, `value` is the selected entry |

### `number_box` in a layout

Numeric input, by dragging or typing.

| | Type | |
| --- | --- | --- |
| `label` | text | Label above the field |
| `value` | number | Value of the number box |
| `min` | number | Value at the left end |
| `max` | number | Value at the right end |
| `allow_decimals` | bool | Whether the box accepts decimals. Otherwise values are rounded |
| `drag_step` | number | Change of the number per unit dragged |
| `empty` | bool | Whether the box can be empty. Otherwise it always has a number |
| `error` | text | Error message below the field, in red. Empty: no error |
| `is_integer` | bool | Whether the box only accepts integers. Other values are rounded |
| `precision` | number | Number of decimal places |
| `step` | number | Step size. 0: continuous |
| `style` | text | Skin sprite of the text area, without the suffix _focused. Default: textbox |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | what it holds | called when the user changes the number, `value` is the new number |

### `tabs` in a layout

Tab control. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `accent` | color | Color of the active tab. Default: accent color of the skin |
| `header_align` | left, center, right | Alignment of the tabs: left (default), center or right |
| `header_height` | number | Height of the tab strip. 0 fits one line of text |
| `next_hint` | text | Text at the right end of the tab strip, for the next tab button (RB) |
| `prev_hint` | text | Text at the left end of the tab strip, for the previous tab button (LB) |
| `selected` | number | Index of the open page, starting at 0 |
| `spacing` | number | Space between children. Negative: use the spacing of the skin |
| `tab_padding` | number | Horizontal padding inside each tab |
| `tabs` | list | Tab titles in order. The children of the component are the pages |
| `template` | text | Layout file used as a template for items or tab pages that the program adds |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | int | called when another page is selected, `value` is its index from 0 |

### `collapsible` in a layout

Collapsible section with a header. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `background` | text | Skin sprite for the frame. The ... button opens a list |
| `clip` | bool | Whether the content is clipped at the edges |
| `collapse_time` | number | Duration of the expand animation in seconds. 0: no animation |
| `expanded` | bool | Whether the section is expanded. A click on the header toggles it |
| `header_height` | number | Height of the header. 0 fits one line of text |
| `inset` | number | Distance between the edges and the background. Doesn't affect the content |
| `outline` | color | Border color. Empty: no border |
| `preview_count` | number | Number of placeholder items in the preview. The program doesn't see them |
| `radius` | number | Corner radius of the background. 0 uses the radius of the skin |
| `spacing` | number | Space between children. Negative: use the spacing of the skin |
| `stagger` | number | Delay between the entrance animations of consecutive children in seconds |
| `stretch` | bool | Whether children fill the cross axis: the width of a vertical stack, the height of a horizontal one |
| `style` | text | Skin sprite of the header, with the suffix _hover while hovered. Default: a flat header |
| `surface_role` | none, canvas, panel, raised, card, overlay, field, control, control_hover, control_pressed, control_disabled, accent_tint, success_tint, warning_tint, danger_tint, info_tint, selection, embedded, pane_header, splitter, tab, menu, tooltip, scroll_thumb, scroll_track, status | Background color role: canvas, panel, raised, card, overlay, field, control or tint |
| `template` | text | Layout file used as a template for items or tab pages that the program adds |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `title` | text | Title of the header |
| `title_color` | color | Color of the title and the arrow. Default: color of the skin |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | bool | called on expand and collapse, `value` is true when expanded |

### `readout` in a layout

Live value with a unit.

| | Type | |
| --- | --- | --- |
| `text` | text | Displayed number as text |
| `color` | color | Color. Default: color of the skin |
| `align` | center, top_left, top, top_right, left, right, bottom_left, bottom, bottom_right | Alignment of the text: left, center, right, top_left ... |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `unit` | text | Unit shown after the number in smaller text (ms, fps, %) |
| `unit_color` | color | Color of the unit. Default: muted color of the number |
| `unit_scale` | number | Text size of the unit. 0 uses the size of the skin |

### `meter` in a layout

Thin progress line.

| | Type | |
| --- | --- | --- |
| `value` | number | Fill level from 0 to 1 |
| `color` | color | Color. Default: color of the skin |
| `track_color` | color | Color of the empty part of the bar |

### `graph` in a layout

Bar chart of recent samples.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `bar_width` | number | Width of a bar with its gap. 0 fills the width of the graph |
| `bars` | number | Maximum number of bars |
| `boxed` | bool | Whether the graph has a frame and a line at half height |
| `budget` | number | Threshold above which a bar changes color. 0: no threshold |
| `line` | number | Position of a dashed line. 0: no line |
| `peaks_only` | bool | Whether each bar only shows its maximum as a solid bar |
| `top` | number | Value at the top of the graph |
| `unit` | text | Unit of the values, shown at the top of the graph |

### `segments` in a layout

Stacked bar of shares.

| | Type | |
| --- | --- | --- |
| `ahead_opacity` | number | Opacity of the segments past the marker |
| `marker` | number | Position of the marker line, in units of the segments. Negative: no marker |
| `track_color` | color | Color of the empty part of the bar |
| `whole` | number | Value of the full bar. 0 uses the sum of the segments |

### `badge` in a layout

Badge with a short text or number. A value without a name sets `text`.

| | Type | |
| --- | --- | --- |
| `text` | text | Text of the badge, letters or a number |
| `dot` | bool | Whether a dot is shown before the text |
| `icon` | text | Codicon in front of the text, such as save, folder, git-branch or play. $(name) inserts an icon in any text |
| `pulse` | bool | Whether the dot pulses to draw attention |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `tone` | neutral, accent, info, success, warning, danger | Color role: neutral, accent, success, warning, danger or info |

### `symbol` in a layout

Icon from the skin.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `icon` | text | Codicon in front of the text, such as save, folder, git-branch or play. $(name) inserts an icon in any text |

### `notifications` in a layout

Toast notifications.

| | Type | |
| --- | --- | --- |
| `most_shown` | number | Maximum number of visible notifications. New ones replace the oldest |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `width` | number | Width of a card |

### `sparks` in a layout

Sparkline of recent values.

### `tab_strip` in a layout

Document tabs with close buttons.

| | Type | |
| --- | --- | --- |
| `max_tab_width` | number | Maximum tab width. Longer titles are shortened in the middle. 0: no limit |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |

### `image` in a layout

Image from a skin sprite or a file. A value without a name sets `file`.

| | Type | |
| --- | --- | --- |
| `file` | text | Image file (PNG) to show instead of a skin sprite, relative to the game folder |
| `animated` | bool | Whether the button animates on hover and press |
| `region` | text | Skin sprite to show. The ... button opens a list |
| `tint` | color | Tint color, multiplied with the image. White: no change |

### `window` in a layout

Floating window with title bar, close button and resize grip. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `closable` | bool | Whether the title bar has a close button |
| `icon` | text | Codicon in front of the text, such as save, folder, git-branch or play. $(name) inserts an icon in any text |
| `movable` | bool | Whether the title bar can be dragged to move the window |
| `resize_grip` | bool | Whether the window has a resize grip in the bottom right corner |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `title` | text | Title of the title bar |
| `title_height` | number | Height of the title bar |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_closed` | none | called when the close button is pressed |

### `tree_view` in a layout

Tree view with icons.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `focus_line` | bool | Whether an accent line is shown at the top edge while focused |
| `guides` | bool | Whether the tree shows indent guides |
| `indent` | number | Indentation per tree level |
| `key_events` | bool | Whether key presses in the selected row are sent to on_tree_key |
| `radius` | number | Corner radius of the background. 0 uses the radius of the skin |
| `row_height` | number | Row height. 0 fits one line of text |
| `takes_keys` | bool | Whether a click focuses the tree. Arrow keys then move the selection |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `toggle_on_click` | bool | Whether a click anywhere on a row expands it, not only a click on the arrow |

### `code_editor` in a layout

Code editor with line numbers and syntax highlighting.

| | Type | |
| --- | --- | --- |
| `text` | text | Initial text |
| `label` | text | Label above the field |
| `color` | color | Background color of the code. Default: field color of the skin |
| `check_syntax` | bool | Whether the code is checked while typing and syntax errors are underlined |
| `error` | text | Error message below the field, in red. Empty: no error |
| `highlight` | bool | Whether the code has HIDL syntax highlighting |
| `line_numbers` | bool | Whether line numbers are shown |
| `read_only` | bool | Whether the code is read-only. Caret and selection still work |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | text | called on every change, `value` is the current text |

### `text_area` in a layout

Multiline text field.

| | Type | |
| --- | --- | --- |
| `text` | text | Initial text |
| `label` | text | Label above the field |
| `error` | text | Error message below the field, in red. Empty: no error |
| `placeholder` | text | Placeholder text while empty |
| `read_only` | bool | Whether the text is read-only: it can be selected and copied |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | text | called on every change, `value` is the current text |

### `breadcrumbs` in a layout

Breadcrumb path.

| | Type | |
| --- | --- | --- |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |

### `drawing` in a layout

Canvas for custom drawing.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `navigable` | bool | Whether the mouse wheel zooms and the middle and right buttons pan |
| `pan` | vec2 | Pan: offset of the drawing center from the component center in screen units |
| `zoom` | number | Zoom: screen units per drawing unit |

### `dock_workspace` in a layout

Dockable panes with tabs and splitters. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `chrome` | auto, none, flat, embedded, carded | Style of the pane frames: true, false, auto, none, embedded, carded or flat |
| `chrome_style` | auto, none, flat, embedded, carded | Style of the pane frames: auto, none, embedded, carded or flat |
| `header_height` | number | Height of the header and tab strip of a pane |
| `splitter_size` | number | Thickness of the splitters between panes |

### `code` in a layout

Read-only code with syntax highlighting.

| | Type | |
| --- | --- | --- |
| `text` | text | Code to show |
| `line_numbers` | bool | Whether line numbers are shown |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |

### `color_picker` in a layout

Color picker with hue, saturation, value and alpha.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `intensity` | number | HDR intensity as a factor of the color, 1 (SDR) to 4 |
| `show_alpha` | bool | Whether the color picker has an alpha slider |
| `show_intensity` | bool | Whether HDR intensity and gamut are always shown, also for SDR colors |
| `on_changed` | text | Name passed to `on_changed` of all behaviours in the scene, together with the new value |

| Event in an app | `value` | |
| --- | --- | --- |
| `on_changed` | what it holds | called on every color change, `value` is the new color |

### `menu_bar` in a layout

Menu bar.

| | Type | |
| --- | --- | --- |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |

### `status_bar` in a layout

Status bar with left and right items.

| | Type | |
| --- | --- | --- |
| `color` | color | Color. Default: color of the skin |
| `text_color` | color | Text color. Default: color of the skin |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |

### `title_bar` in a layout

Window title bar. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `caption` | text | Secondary text after the title. Shortened or hidden when space is limited |
| `document_modified` | bool | Whether a dot after the title marks unsaved changes |
| `height` | number | Minimum height of the bar |
| `icon` | text | Codicon in front of the text, such as save, folder, git-branch or play. $(name) inserts an icon in any text |
| `icon_color` | color | Color of the icon. Default: accent color of the skin |
| `icon_file` | text | Image file for the icon, tinted with icon_color or the accent color |
| `pixel_sized` | bool | Whether height, title and buttons use physical pixels and ignore the UI scale |
| `proxy_icon` | text | Icon of the file in the title bar |
| `proxy_icon_color` | color | Color of the file icon. Default: color of the theme |
| `proxy_path` | text | File path of the window. Its icon can be dragged out of the title bar as the file |
| `spacing` | number | Space between children. Negative: use the spacing of the skin |
| `stretch` | bool | Whether children fill the cross axis: the width of a vertical stack, the height of a horizontal one |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `title` | text | Title of the bar. Empty uses the window title |
| `window_buttons` | bool | Whether the title bar has minimize, maximize and close buttons |

### `table` in a layout

Table of values.

| | Type | |
| --- | --- | --- |
| `columns` |  | Number of children per row |
| `freeze_first` | bool | Whether the first column stays visible when scrolling horizontally |
| `row_height` | number | Row height. 0 fits one line of text |
| `rows` |  | Number of visible rows. The rest scrolls |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |

### `form` in a layout

Form with labels on the left and fields on the right. Can contain other elements.

| | Type | |
| --- | --- | --- |
| `caption_width` | number | Width of the name column |
| `fields` | list | Fields of the form: a list of { key, title, kind, choices, default, unset, help, group } |
| `row_width` | number | Width of a row, name and control included |
| `text_scale` | number | Text size as a multiple of the size of the skin. 0 uses the size of the skin |
| `values` |  | Values of the fields: an object with one entry per key. Missing keys are unset |

### `include` in a layout

Embeds another layout file, its components are accessible by name. A value without a name sets `file`.

| | Type | |
| --- | --- | --- |
| `file` | text | Layout file to include, relative to this layout. Its components are accessible by name |

Not supported: `anchor`, `pivot`, `pos`, `size`, `fill`, `padding`, `visible`, `enabled`, `glass`, `grip_reach`, `grip_size`, `hover`, `hover_amount`, `hover_time`, `intro`, `intro_delay`, `intro_easing`, `intro_offset`, `intro_time`, `layer`, `lift`, `max_size`, `min_size`, `parent`, `preserve_focus`, `resizable`, `resize`, `scale`, `shown`, `slide`, `slide_as_unit`, `slide_time`, `tooltip`, `z`.
