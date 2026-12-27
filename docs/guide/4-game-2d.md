# 4. A small 2D game

We build a jump and run: a hero, coins, a slime that hurts, falling rocks, a
display of the coins, a gate that opens when the last coin is taken, and at the
end a menu, a second level and a save. After each section the game runs.

In Hex choose **New Project** and **2D Game**, and call it `CoinRun`, or write
`hidl new CoinRun --2d` in a terminal. You get a project that already runs with
F5 or `hidl run`, with three images in `assets/sprites`. We keep the images
and write the rest ourselves, file by file. If you want to start with an empty
folder instead, put images of these names there: `player_idle.png`, `coin.png`
and `tiles.png`. Without them nothing is there to see.

## A world with something to stand on

Four things make a game:

| File | What it is |
| --- | --- |
| `project.hor` | The name of the game and the words it uses |
| `scenes/*.scene.hor` | What is where |
| `prefabs/*.prefab.hor` | Something that can stand in a scene many times |
| `scripts/*.hor` | What it all does |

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

`layers` say what is drawn over what and what meets what. `tags` are names to
find things by, and an entity can have several.

A scene is made of entities. An entity has a place and components, and each
component does one thing: `Sprite2D` shows an image, `Collider2D` is something
to run into.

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

- `position` is the place of the middle, y goes up, and one unit is one pixel of an
  image.
- `Sprite2D sprite { ... }` is a component of the type `Sprite2D` with the name
  `sprite`. Scripts use the name.
- `Hero: prefabs.player` takes everything from the prefab `player` and changes
  what stands in its braces.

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

`CharacterBody2D` moves how a script says and stops at walls and floors.
`PlayerController` is ours. A component you write yourself is called a
**behaviour**:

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

Read it from the top:

- What stands in the brackets can be set in a scene, for each hero its own:
  `controller.speed: 250`. In Hex it is a slider.
- `in 10 to 600` is a rule: a speed of 5000 in a scene is refused, and a script that
  sets one stops the game and shows its line. A rule finds your own mistake. What a
  player does is no mistake, so that takes an `if`.
- `for prefabs.player` says where the behaviour is meant to be, so that Hex
  knows what `me` has. `expects` names the components it can't do without.
- `on fixed_tick(dt)` runs sixty times a second, and `dt` is the time that has
  passed. Everything that moves belongs there.
- `me` is the entity, and `this` is this behaviour on it, with what stands in its
  brackets.
- `input.axis(move_x)` is -1, 0 or 1. `input.pressed(jump)` is true only in the
  tick the key goes down. `move_x`, `jump` and `quit` are **actions**, and the
  engine has keys for them. The [reference](reference.md#actions) lists them all,
  and [further down](#keys-of-your-own) you make one yourself.
- `quit()` ends the game, as closing its window does.

Press F5 and walk, or write `hidl run` in the folder of the game. Then change `420` to `600` **while the game runs** and save.
The next jump is higher. You never have to start again for a change like that. With
`hidl run` the terminal says `Reloaded scripts/PlayerController.hor`, or what is
wrong in the script, and then the game goes on with the one it has.

## Coins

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

A `component` holds data that several scripts share, and does nothing itself.
`scene.Hero` finds an entity of the scene by its name, and `.purse` one of its
components. `destroy` takes an entity out of the game.

The hero needs a purse:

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

And the scene needs coins, and a block to jump on:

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

## A slime that hurts

`Hitbox2D` hurts what it touches, and `Hurtbox2D` is where something can be
hurt. The hero has one of the second kind already.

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
    var mood: Mood = Mood.strolling;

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
        this.mood = Mood.resting;
        this.direction = this.start > me.position.x ? 1 : -1;
        await 1s;
        this.mood = Mood.strolling;
    }
}
```

`on ready` runs once, when the entity comes into the game. `rest` waits a second
in the middle of a function while everything else goes on. A behaviour that has
several moods is easiest to read as an enum with a `match`.

When something hurts the hero, the engine calls `on_hit` of its behaviours:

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

## Rocks from the sky

`spawn` puts a prefab into the running game.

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
    every: f32 = 2,
    width: f32 = 240,
) {
    on ready {
        while true {
            await (this.every * 1s);
            let x = random.float(-this.width, this.width);
            spawn(prefabs.rock, at: vec2(x, 170), speed: random.float(110, 170) as f32);
        }
    }
}
```

What stands behind the place goes to the behaviour of the copy. `Rock` is written
`for prefabs.rock`, so each rock gets a `speed` of its own here, and a name that
`Rock` doesn't have is an error. `random.float` gives a `float`, and `as f32` makes it
the kind of number that `speed` is.

A `while true` with an `await` in it is fine: it does one turn and waits. A time
that is calculated stands in brackets.
`random` throws the dice differently in each new game. If you go back in time in
Hex and let the game run again, the same rocks fall in the same places.

## The gate, and all of it together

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

A routine like this reads from top to bottom like a story: wait for the coins,
rise, wait for the hero. `world.query(pickup)` gives every entity with that tag.
`tween` moves a field to another value by itself, and `await` waits until it is there.

What the player reads stands in a layout, over the scene:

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

A layout reads the game and never changes it. `if` changes a part while
something is true. The values in `@preview` are for Hex, which shows the layout
without a running game. How a layout has buttons is shown [below](#a-menu-and-a-second-level).

Now the whole scene:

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

That is a game. Things to try, all of them while it runs:

- Give the hero a second jump in the air. You need a `var` that counts.
- Let a slime disappear when the hero lands on it. `scene.Hero.body.velocity.y`
  is below 0 while the hero falls.
- Let the slime rest for three seconds.

## A test that plays

Does the game still work after a change? A test can try it for you. With `@scene`
in front of it, it runs inside a scene and does what a player does:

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

`hidl test` in the folder of the game starts the scene without a window and plays it:

```text
ok scripts/Tests.hor: the hero takes a coin (scenes.Main)
1 passed
```

- **`input.press(jump)`** holds an action down until **`input.release(jump)`**. An action
  that goes two ways can be pushed a part of the way, as with a stick:
  `input.press(move_x, -0.5)`. Only a test has these two.
- **`await 1s`** is a second of the game, sixty ticks here. The computer goes through them
  as fast as it can, so a test of ten seconds is over in a moment.
- `scene`, `world` and `spawn` are what they are in a behaviour. A test is on no
  entity, so it has no `me`.
- `assert` ends the test where something isn't so, and shows both sides of the comparison. A text
  behind it says more, `assert coins == 1, "the coin is still there";`.

Let the hero walk at `speed: 18`, and it says:

```text
FAIL scripts/Tests.hor: the hero takes a coin (scenes.Main)
  scripts/Tests.hor:9: `scene.Hero.purse.coins == 1` isn't so
    left:  0
    right: 1
```

Other engines call this a play mode test. Each one starts its scene anew, chance falls
the same way every time, and nothing is saved. An error in any script of the scene fails the test
too. It is over with its scene, so where the game goes to another one before the end,
it has failed. How many frames a second the game has is nothing that a test can ask, since
it doesn't run in real time.

A test that isn't done after 60 seconds fails and says the line it is on.
`@scene(scenes.Main, limit: 90s)` gives one more time.

## A menu and a second level

A game has more than one scene. `change_scene` goes to another one, and what
stands in a file outside of a behaviour stays: **a file belongs to the game, a
behaviour belongs to its scene.** So the progress of the player goes into a file:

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

- `scenes` has all scenes of the project by name, and a wrong name is an error
  while you type. A scene is a value, so a list of them is a list of levels.
- What has a name in the call goes along: `won: true` is the parameter of the
  behaviour that is written `for scenes.Menu`. When the game starts with the menu,
  it is `false`, its default.
- `fade` is how long the transition takes. Without it, it is a moment, and
  with `0s` it is at once.
- `save` keeps a value for the next time the game is played, and `load` gives it
  back, or `null` if there is none. The type in front says what it is.
- The engine calls `on_pressed` when somebody presses a button of a layout, with the name
  that the layout gives it. Every behaviour of the scene that has the function is told.
- `forget` is an action the engine doesn't know. `project.hor` gives it a key,
  see below.

The gate tells it when the level is done:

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

`on quit` runs when the game ends, also when somebody closes the window. It has
one second. A web page that is closed may not give it any, and a computer that
goes off gives none. So the game saves after every level as well, and here only
the seconds since then.

Now the menu, the second level, and a project that begins with the menu:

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

A slider, a switch or a list has `on_changed` in place of `on_pressed`. For it the engine
calls `func on_changed(name, value)`, with the number, `true` or `false`, or the text that
the part has now.

`menu: true` in the scene below makes it a menu. The first button is chosen from the start,
the arrows go from button to button, and Space or Enter presses the one that is chosen. On a
gamepad the arrows or the left stick and `A` do the same. As long as a menu is visible these
keys are for it and not for the actions. With two of them the upper one has the keys, such as
a question over the menu, and when it goes they are for the lower one again.

Without `menu: true`, as in the level, the keys are the game's, so a button over it doesn't
keep the arrows from the hero. Tab chooses the first button there. From then on the arrows
and Tab go from button to button, and Escape lets go of it. A click on a button leaves nothing
chosen. A key that did something in a layout isn't given to the actions as well, and the same
goes for a click on a button and for what is typed into a field.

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
        every: 1,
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

### Keys of your own

`actions` say what the player can do and with which keys. Any of them is enough.
`Mouse.Left` is a button of the mouse and `Pad.A` one of a gamepad, and in Hex
the names are offered while you type. A script can ask for nothing that has no
keys: `input.pressed(forgt)` is an error with the name you meant.

`move_x` and `jump` need no line, since the engine has
[keys and buttons for them](reference.md#actions). So this game is played with a
gamepad already, with the left stick and `Pad.A`. A line for one of them takes the
place of all it has.

What goes two ways has keys for both, and a stick of a gamepad says how far it is
pushed:

```hor
    actions: {
        zoom: {
            minus: [Q, Pad.RightStickDown],
            plus: [E, Pad.RightStickUp],
        },
    },
```

Things to try:

- Go back to the menu when the hero has no lives left, with
  `change_scene(scenes.Menu)`.
- Make a third level and put it into the list.
- Let the hero jump with a key of your own choice.

Next: [a small 3D game](5-game-3d.md).
