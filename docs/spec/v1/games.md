# Games: scenes, behaviours, layouts

A game is a [project](build.md#the-project-file) with scenes. What each component has, and which
functions there are, stands in [what the engine gives a script](../../guide/reference.md).

## Scenes and prefabs

`.scene.hor` holds what is there when a scene begins, `.prefab.hor` something
that can be put into scenes and into a running game, `.layout.hor` what is
written over the scene. Scenes begin with `scene 2d` or `scene 3d`, prefabs
with `prefab 2d` or `prefab 3d`. A project is one or the other, and it is 3D if
one of its scenes is.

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

- **The first line** says whether it is a scene or a prefab and whether it is flat,
  `scene 2d` or `scene 3d`. What is in it stands below, one under the other, with
  no braces around it. A scene has its `settings` first and then any number of
  entities. A prefab has one entity at its top and no settings, and everything
  else that belongs to it stands inside of that one (P004).
- **`entity Name { … }`** holds, with commas between them, its place and other
  values, its components, its behaviours, and entities inside it. Those move,
  turn, switch off and go away with it. The order counts only where one line is
  about another one: `purse.coins: 5` stands behind the `purse` it changes.
- **A component** is written as its type, a name of your own and its values.
  Scripts reach it by that name, so an entity can have two of a type.
- **A group** is some fields of a component of the engine that belong together. They stand in a block,
  `fog: { density: 0.02, height: 4 }`, and what isn't in it has its default. `fog.density: 0.02` is no line of a
  component (T003), and a group takes no other value than a block (T010).
- **Values** are plain ones: numbers, texts, `true`, `(1, 2)`, `[a, b]`, colors
  such as `0xff8800`. An angle and a duration have their unit, `rotation: 90deg`
  and `wait: 0.5s`, and a number alone is T010 there. A name from a fixed set, a case of an `enum`, a layer, a tag
  and an action stand without quotes, and the path of a file has them. A list and a map have such values in them,
  `stops: [(1, 2), (3, 4)]` and `prices: { bread: 2, wine: 3.5 }`. An `int` has no fraction, and layers are a list,
  `[world, 3]`, or `all`. A `struct`, an object of a class, or a case of a `union` that carries something can't
  be written here, so a script makes them (T010). What isn't written has its default.
- **`entity Ada : prefabs.guest`** is everything the prefab has, with changes.
  `purse.coins` changes a value of a component, `Hand.position` one of an entity inside
  it, and `environment.fog.density` one in a group. The other values of the group stay as the prefab has them, so
  `environment.fog: { … }` is T010. `remove` takes a component or an entity out. A new component or entity
  is added as usual. A prefab can be made from another one like this, but not
  from itself. `prefabs.guest` finds the file `guest.prefab.hor` in whichever
  folder it lies, so no two prefabs have the same name.
  `: "prefabs/guest.prefab.hor"` names the file itself.
- **Names.** Two entities or components next to each other can't have the same
  name, and neither can an entity and a component of the entity it is in (P004).
  A name that isn't a word stands in quotes, `entity "Left Arm" { … }`, but it
  can't be empty.
- **`settings`** are `gravity`, `tick_rate` and `clear`, the color behind
  everything.
- **A preset** is a file that ends in `.environment.hor` and holds `environment Storm { … }` and nothing else. In it stand the
  groups of an `Environment3D` as a scene writes them, `time_of_day` and `day_length`. The other fields, such as `lod_error`,
  belong to the scene (T003). `environment Storm: environments.rain { … }` builds on another preset: what this one doesn't say
  it has from there, value by value, also inside of a group. `environments.rain` finds `rain.environment.hor` in whichever
  folder it lies (T019), and a preset doesn't build on itself, by others either (T023).

`hidl check` and Hex know all fields and say so when one doesn't exist (T003),
has the wrong kind of value (T010), or names a file that isn't there (T019).

## Behaviours and components

**`component`** is data that belongs to an entity: fields with defaults, nothing
else. **`behaviour`** is a script for one. Each entity it stands on has its own
object of it.

- **Parameters** in the brackets are what a scene can set. Each has a type and a
  default. A [range](types.md#ranges) behind the type, `speed: f32 in 1 to 10`, is a
  rule, and a slider in Hex.
- **Many parameters** are easier to find in groups, and with those hidden that do
  nothing at the moment: `@group("Jump")` begins a group, `@when(jumps)` shows the
  one behind it only while `jumps` is `true`. `==`, `!=`, `!`, `&&` and `||` work as
  in `@when(kind == ranged && !jumps)`. The other value stands on the left of `==`,
  and on the right what it is compared with, written out: a case by its name alone,
  an angle with its unit. This is about Hex alone. A value that is hidden stays as
  it is, and the game uses it.
- **Inside** stand `var`, `const`, `func` and `event`, as in a class. Its own
  members are `this.speed`. Without `this` a name means the member as well, unless
  there is something of that name nearer by.
- **`on ready { … }`** and the others below are what the engine calls. There is
  a fixed set of them, and another name is an error.
- **`on change speed(old) { … }`** is a hook of its own kind. It runs when a
  variable of the behaviour gets [another value](evaluation.md#when-a-variable-changes).
  For what a `tween` sets it runs in the same tick, before `on fixed_tick`, and for
  what somebody sets in Hex's Inspector while the game runs, at the start of the
  next tick. Several values from there between two ticks are one change.
- **`for prefabs.guest`** behind the head says where it is meant to be. Then the
  checker knows all that is on that entity. T021 tells you if it is nowhere.
  Its parameters are what `spawn` can bring along. `for scenes.cave` says the same
  of a scene, with what [`change_scene`](#from-scene-to-scene) can bring along.
- **`expects { purse: Purse }`** says what has to be on the entity next to it.
  Without it the entity isn't right (T022).

## What has to stay where it is

Some things are worked out once and are wrong as soon as their entity moves, such as the wires that a script lays from
lamp to lamp when the scene begins. **`@fixed`** in front of a component says that its entity stays where it is:

```hor part=scripts/PostLamp.hor
namespace Rules;

@fixed(is_wired)
component PostLamp { is_wired: bool = true, wires: int = 2 }
```

`hidl check` and Hex tell as T024 what moves such an entity all the same: a script that sets its `position`, a
`RigidBody3D` beside it, or either of them on an entity above it. The condition is written like that of `@when`, with the
values of the component itself, and `@fixed` alone is always so. It is told only where it is sure, so not for a script
that moves whatever it touches, and not while a script sets a value of the condition. The game takes no notice of `@fixed`.

## Markers and tags

An entity with nothing to see can still say something: where the player begins, where a sound comes from, what
ends a round. Two things say what such an entity is.

- **`tags: [player, night]`** are names of `project.hor`, as many as fit. A script asks `player in other.tags`, and
  `world.query(player)` gives every entity with that tag. A prefab's tags are replaced as a whole by those that the
  scene writes.
- **A component with `@marker`** is a kind of marker with values of its own:

```hor part=scripts/SpawnPoint.hor
namespace Rules;

enum Team { red, blue }

/// Where a team begins.
@marker(icon: person, color: 0x5AA9E6, shape: figure) @needs(each: team)
component SpawnPoint { team: Team = red, wait: int in 0 to 10 = 0 }
```

`icon` is one of a fixed set that Hex shows, `color` has six digits. `shape` is `point`, or `figure` for somebody of
1.8 m who stands there and looks ahead, or `volume` for the colliders of the entity, which then are `sensor: true`.
`@needs(each: team)` lets `hidl check` and the checks of Hex say which team has no place to begin in a scene that has
some, as the warning W011. The game takes no notice of either annotation.

`world.all(SpawnPoint)` gives the component of every such entity, and the `entity` of each is what it is on:

```hor fragment
for point in world.all(SpawnPoint) {
    if point.team == red { spawn(prefabs.guest, at: point.entity.world_position); }
}
```

## What a script reaches

| | |
| --- | --- |
| `me` | The entity the behaviour is on. `me.position` is its place and `me.purse` a component by its name, `me.Hand` an entity directly inside it |
| `nodes` | Any entity below `me`, however deep, by its name |
| `scene` | The entities at the top of the scene. `scene.Hero` is `null` if none has that name, so `scene.Hero?.purse` and `if scene.Hero != null { … }` ask for one that may be gone |
| `world.query(guest)` | All entities with a tag, also those that are switched off |
| `world.all(SpawnPoint)` | All components of one kind that a script declares. The `entity` of each is what it is on |
| `input` | What the player presses, for the actions of the project |
| `prefabs`, `scenes`, `layers`, `tags`, `actions` | What the project has, by name |
| `physics2d`, `physics3d`, `pipeline`, `pipeline3d` | Questions to the physics, and how a frame is rendered |
| `environment` | The `Environment3D` of the scene. A script sets what is in its groups, `environment.fog.density = 0.4;`, and never a group itself (T010) |
| `cutscene` | [Plays a scene by itself](#cutscenes) and gives the controls back |
| `debug` | [Draws over a 2D game](#drawing-for-yourself) while you work on it |

Functions of a file and of classes have only what they are given. `me` and
`nodes` exist in behaviours alone. `spawn`, `destroy`, `change_scene`, `quit`,
`play_sound`, `tween`, `save` and `load` can be called everywhere.

`nodes.Ring` works if one entity below `me` has that name. If several have it,
the error names the ways to them, such as `me.Hand.Ring`, and this is the way to
write it. `me.Hand` takes only what is directly inside, so it always means one.

Entities and components are no copies. `let hand = me.Hand; hand.position = …` moves it.
A place is a value and is given as a whole, `me.position += vec2(1, 0)`.

What the engine hands out has the names it has, and a script can't add any or
change what can only be read, such as `me.transform.forward`. Where
the type is known, as for `me`, a wrong name is an error before the game runs
(T019, or P007 for one that is called something else here). Elsewhere, as for an
entity from a query, the line fails when it runs (V004). Both name the closest
one: `'me' has no member 'positon'. Did you mean 'position'?` The same goes for
objects of a class. Only `new { … }` takes new names.

### Keys

`input.axis`, `input.held` and `input.pressed` take an action. The
[engine has some](../../guide/reference.md#actions) with their keys and buttons of a
gamepad, and `actions` of `project.hor` adds others or gives those of the engine
other keys:

- **`open_map: [M, Tab, Mouse.Middle, Pad.Y]`** is done by any of them. A key has
  its bare name, `Mouse.` stands in front of a button of the mouse and `Pad.` in
  front of one of a gamepad. Its axis is 1 while one of them is held. For a trigger
  or a stick it is between 0 and 1.
- **`zoom: { minus: [Q], plus: [E] }`** has keys for two ways, and its axis goes from
  -1 to 1.

What the project writes takes the place of all the keys of the engine. `look_x` and
`look_y` follow the mouse and the right stick and have none. A key that doesn't exist is an error (R001),
and so is an action in a script that neither has (T019).

A player can choose other keys, and the game keeps them for the next time:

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

- **`input.next_button()`** waits for a key or a button of a gamepad and gives its
  name as `project.hor` spells it, or `null` after Escape. The game doesn't get
  this key. `try await input.next_button() within 5s else null` waits no longer
  than that, and the keys are for the game again.
- **`input.rebind(jump, button)`** puts it in the place of the one the same device
  had, and takes it away from any other action. `null` changes nothing.
- **`input.buttons_of(jump)`** are the names of all an action has, and
  **`input.reset(jump)`** gives back those of the project.
- **`way: minus`** behind the others is for the first half of an action with two,
  such as `zoom: { minus: [Q], plus: [E] }`. Without it `plus` is meant.

## A tick

The game goes in steps, sixty in a second or as many as `tick_rate` says. In each
one happens this, in this order:

1. What arrived since the last one: `on ready` of behaviours that are new, also
   of entities that are switched off,
   `on_hit(hit)`, `on_pressed(name)`, `on_changed(name, value)`, `on_contact(contact)`,
   `on_water(touch)`, `on_break(impact)`, `on_animation_event(name)`, `on_finished(clip)`, `on_ragdoll(state)`,
   `on_navigation(state)`, `on_locomotion(state)`, `on_day_phase(phase)`, and tasks of other threads that are done.
2. Functions whose `await` is over go on, the one that waited longest first.
3. `on enable` and `on disable`, if an entity was switched on or off. Those that
   are on from the beginning get no `on enable`.
4. `on fixed_tick(dt)`. `dt` is the length of a step in seconds.
5. What was spawned comes into the game, and its `on ready` runs. What was
   destroyed gets `on disable` and `on destroy`, and is gone.
6. The physics and the animations move.
7. `on tick(dt)`, with the same `dt`. Everything is where it has come to in this
   step, so this is for what follows it, such as a camera or a bar over a head.

A step isn't a frame. A slow computer does several steps for one frame, and
a fast one renders several frames for one step.

Behaviours run in the order of the scene, from top to bottom, and an entity
before what is inside it. All see at once what another one has changed.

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

**`spawn(prefabs.leaf, at: place)`** puts a copy of a prefab at the top of the
scene, at the end of the tick. It gives nothing back, as nothing is there yet, and
`let leaf = spawn(…)` is an error (T010).
What the copy has to know goes along: in `spawn(prefabs.leaf, at: place, way: up)`
`way` is a parameter of a behaviour that is written `for prefabs.leaf`. Names and
types are checked as in a call (T010), and so is a parameter that has a value
neither here nor in the prefab nor in the behaviour. The value counts before that of
the prefab. If the prefab isn't named in the call, as in `spawn(all[i], at: place)`,
no values can go along.

A scene can choose what a script makes. The parameter is a `text` with
[`@asset("prefab")`](types.md) then, and Hex offers the prefabs for it:

```hor part=scripts/Chest.hor
namespace Rules;

behaviour Chest(@asset("prefab") loot: text = "prefabs/leaf.prefab.hor") {
    on destroy { spawn(this.loot, at: me.position); }
}
```

A path that is written at the call is an error (T010), as `prefabs.coin` says the same
and is checked. For any other `text` nobody knows whether it names a prefab, and the
checker warns of it (W005).

**`destroy(entity)`**
takes an entity and all inside it out at the end of the tick. Until then
everything in it still works. A script may hold an entity that is gone. Its
`enabled` is `false` then, and setting something there does nothing.

**`quit()`** ends the game. The tick runs to its end first, and what was printed
is there. It is the same as closing the window: `on quit` runs, and no
`on destroy`. In Hex the running game stops, and a game in a web page shows its
last page. When somebody goes back in time over that tick, nothing ends.

**`on quit`** is the last thing a behaviour does before the game ends, whether by
`quit()`, by a closed window or by Stop in Hex. It runs on everything that is
switched on, in the order of the scene. All of them together have one second,
which stands still while a breakpoint holds one of them.
Whoever takes longer is stopped, and an `await` ends the function. A web page
that is closed gives less time or none, so save where something is reached, and
not only here.

**Waiting.** Every function of a behaviour may `await`, and only this function
waits. If `on fixed_tick` waits, the next tick begins another one all the same.
A function that waits ends when its entity is destroyed. If the entity is only
switched off, it goes on.

An `async func` goes on beside the script that calls it, and its [task](evaluation.md#waiting-and-faults) can be paused and
stopped. Here someone walks to and fro, and stands still while the key is held:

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

The task ends with the entity whose script called the function. Time Machine and
Hex's snapshots keep it with all it has left. A saved game doesn't, since that has
only what the script writes into it. After a change of the script a function that
runs already ends with its old code, and the next call takes the new one.

**Once.** What [`once` and `when`](evaluation.md#waiting-and-faults) remember belongs to the behaviour on this entity. A
copy that `spawn` makes and a scene that begins again know nothing of it. Time Machine and Hex's snapshots keep it, and
so does a change of the script, as long as the function has its name and the condition its words. A saved game doesn't
have it. For the first contact with the player, ask in the hook, since a `once func on_contact` ends with the first
contact of all, and that may be the floor:

```hor part=scripts/Bell.hor
namespace Rules;

behaviour Bell {
    func on_hit(hit) {
        once hit.damage > 20 { play_sound("assets/audio/coin.wav"); }
    }
}
```

**When a script fails**, see [there](#when-a-script-fails).

## From scene to scene

**`change_scene(scenes.cave)`** goes to another scene of the project. A name that
no scene has is an error before the game runs (T019).

- **The tick runs to its end first.** Of several calls in a tick the last one
  counts, and `quit()` counts more than any of them. Then `on disable` and
  `on destroy` run for all entities, and everything of the scene ends: what
  waits, tasks, sounds and the physics.
- **The new scene begins** as the first one did, with new entities and `on ready`.
  To go to the scene one is in is to start it again.
- **A file belongs to the game, a behaviour to the scene.** What a file has
  outside of a behaviour stays: its variables, and also the numbers by chance.
  This is the place for the score and for settings. An entity of the old scene in
  such a variable is gone, and its `enabled` is `false`.
- **The last frame stays** until the new scene is whole. If it can't be read, the
  console says why, and the old scene goes on.
- **`fade: 500ms`** is how long the transition takes. `fade: 0s` is at once.
  Without it the player takes a short one.
- **Values can go along.** Whatever else has a name in the call, as in
  `change_scene(scenes.cave, door: "west")`, is a parameter of a behaviour that is
  written `for scenes.cave`. Names and types are checked as in a call (T010).
  Without them, also when the game starts with this scene, the parameters have
  what the scene or the default says.
- **A scene is a value.** `let levels = [scenes.first, scenes.second];` is a list
  of them, for `change_scene(levels[i])`. Then nobody knows which one it is, and
  no values can go along.

A game that is published has every scene that a script names and the first one.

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

`physics2d` and `physics3d` answer questions about the world as the last step of the
physics left it.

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

`physics3d.explode(place, radius: 6, impulse: 6000)` is no question. It asks for an explosion, which is part of the physics
of the same step, after everything that scripts did in it. So a question behind it still finds the world as it was, and
what broke is told by `on_break` in the next step. The same goes for `shatter` of a `Breakable3D`.

- **A ray** gives the first thing it meets as a `Hit2D` or `Hit3D` with `point`,
  `normal`, `distance` and `entity`, or `null`.
- **`overlap`** gives every entity that a circle or a ball touches.
- **The entity that asks** is never in the answer, and neither is a sensor in 2D.
- **`layer: walls`** behind the others looks only at what is on this layer, or on one
  of `[walls, doors]`.

`HitInfo2D` is something else: what `on_hit` is told when a `Hitbox2D` meets a
`Hurtbox2D`.

## Tweens

**`tween(field, to: value, time: duration)`** moves a field to another value by
itself. It begins at once, and the script goes on.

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

- **What moves** is a field of an entity, of one of its components or of `this`. It
  holds a number, a vector, an angle, a rotation, a time or a color, and `to` is
  the same. A part of one, such as `me.position.x`, moves along with the whole.
- **`ease`** says how it goes there. Without it that is `linear`. There are `in_`,
  `out_` and `in_out_` with `sine`, `quad`, `cubic`, `quart`, `quint`, `expo`,
  `circ`, `back`, `elastic` and `bounce`.
- **It is a task**, so `await`, `all`, `race` and `within` work with it, and it has
  `running`, `paused` and `stop()`. It gives `true` when the field got there.
- **A second tween of the same field** ends the first, which gives `false`. So does
  one whose entity is gone.

## Cutscenes

**`cutscene.play(task, skip?: action, letterbox?: bool, controls?: bool)`** takes the controls from the player while
a task goes on. An `async func` gives one:

```hor fragment
cutscene.play(this.crossing(), skip: confirm, letterbox: true);
```

- The task began at its call, before `play` has it. Something else than a task is T010.
- Until the end no `input` of the game is held or pressed, and the pointer stays where it
  was. With `controls: true` the player keeps all of it. What somebody chooses in a
  layout and the key that `input.next_button()` waits for come as always, so a scene
  can ask for something. `letterbox` puts bars at the top and at the bottom.
- **The end** is that of the task: it is through, it was stopped, it had a mistake, or
  the entity of its script is gone. The controls, the camera that was `active` before,
  and the bars go back in each of these cases.
- **Skipping** makes the screen black and runs the rest in ticks as always, without
  drawing them, as fast as the computer can. So nothing in the script has to be
  written a second time for somebody who doesn't look on. Scripts don't hear of the
  action of `skip`, or a hero would jump with it. Of the sounds only those that loop
  are heard, once the scene is over. If it still goes on after 120 seconds of the
  game, it waits for something that doesn't come, and is stopped with a message.
- `play` gives a `Task<bool>`: `true` when the task was through, and `false` when the
  scene was skipped or its task broke off. The `stop()` of that task ends the scene right
  there. The `stop()` of what `play` gave skips the scene, so that no door is left half
  open. It is over at once then, and whoever waits for it gets the mistake of a stopped
  task, as everywhere.
- One plays at a time. A second `play` and a `save` meanwhile are faults, because a
  stored game can't go on in the middle of a scene. `cutscene.playing` tells it before.
  When the game ends or goes to another scene the cutscene is over, so the last hooks
  can save.

**`show(fade?: duration, ease?: choice)`** of a `Camera2D` or a `Camera3D` goes over
to that camera and switches off the one before, as `active` does. Place, turn, angle
and zoom go from where the view is just then, also in the middle of another `fade`.
`await` gives `true` at the end of it, and `false` if another camera was shown before.
Its `stop()` goes to the end at once.

**`animation_event(name)`** of an `Animator3D` waits for a moment of a clip that has a
name. A `Locomotion3D` has the same for the model it walks with, on its entity or below
it. The list of clips beside the model names them, for `figure.glb` that is
`figure.clips.hor`:

```hor part=assets/models/figure.clips.hor
let clips = {
    events: [{ clip: "wave", name: "arm_up", time: 0.6 }],
};
```

- `time` is in seconds from where the clip begins, whatever the `speed` of the animator.
- `await` gives `true` when the animation comes past it the next time. It gives `false`
  if none of that name can come any more: the clip is past it and doesn't `loop`,
  another one has taken over, or the entity is gone.
- `on_animation_event(name)` is called each time a clip comes past one, also in a loop
  and backwards. Of a clip that another one takes over from nobody hears any more.

## Drawing for yourself

`debug` shows what a script has in mind, in the world of a 2D game and over
everything else in it:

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

- **There is** `line(from, to)`, `arrow(from, to)`, `circle(at, radius)`,
  `box(at, size)` and `text(at, value)`.
- **`color`** is white when nothing is said, and **`time`** says how long it stays.
  Without it that is one tick, so what is drawn in each tick moves along.
- **A published game has none of it.** The whole line is left out with all it works
  out, so it costs nothing there. That is why it has to be a statement of its own,
  and why the checker says so when something in it changes the game (W004).

## Sounds

An `AudioSource2D` or `AudioSource3D` is a sound that belongs to an entity.
`me.jump_sound.play()` starts it from its beginning, `me.jump_sound.stop()` ends it,
and with `autoplay: true` it starts with its scene.

**`play_sound("assets/audio/coin.wav")`** plays a sound once and needs no entity, so
the coin can be gone while it is still heard. What isn't needed is left out, and
what is given has its name:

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

- **`at`** is where it is heard from. Without it the sound is the same everywhere.
- **`volume`** and **`pitch`** are 1 when nothing else is said.
- **`bus`** is `music`, `effects` or `interface`, whose volume the player sets.
  Without it it is `effects`.

A file is named by its path in the project, as in a scene. The folder of the script
doesn't matter, and no other folder is tried. One that isn't there is an error
before the game runs (T019).

A published game has the files that are named somewhere. One whose path a script puts
together, as in `$"assets/audio/step{n}.wav"`, would be missing, and the checker
warns of it (W005). Write the paths out, or list the files under
[`keep`](build.md#the-project-file):

```hor part=scripts/Step.hor
namespace Rules;

func step(n: int): text => match n {
    0 => "assets/audio/step_left.wav",
    _ => "assets/audio/step_right.wav",
};
```

## What a game keeps

**`save("progress", value)`** keeps a value under a name, also for the next time
the game is played. **`load("progress")`** gives it back, or `null` if there is
none.

- **What can be kept** is a number, a text, a `bool`, a time or another measure, a
  vector, and lists, maps and structs of them. An entity, a part of one, a
  function, a task and an object of a class can't (T010, or a fault where nobody
  knew the type).
- **The type it goes to** says what `load` gives, as with `json.parse`. `null` has to
  be allowed for, with `Progress?` or with `?? Progress { }` behind it. A field
  that a struct got later has its default value. Data that doesn't fit the type
  is `null` too. Without a type a vector is a list and a struct an object.
- **`load` knows at once** what `save` was given, and it works in a variable of a
  file as well. `save("progress", null)` takes the name away.
- **It is written** after the tick, while the game goes on, and at most once a
  second. When the game ends, it waits for that, within the second of `on quit`.
  An old save stays whole until the new one is.
- **Where:** in the folder of the user, in one that is named after `name` and
  `authors` of `project.hor`, such as `Coin Run (Ann Lee)`, so another version of the
  game finds it. In a web page it is the storage of the browser. A game that Hex
  starts has its own.
- **Before a game or its maker gets another name,** say in `project.hor` where its
  players have their progress, with `save_folder: "Coin Run (Ann Lee)"`. Without it
  they begin anew. Without `authors` the folder is `Coin Run (game)`.
- **If it goes wrong,** the game goes on and the console says so. A damaged file is
  put aside under another name, and the game begins without it.
- **Going back in time** gives what was saved then, and writes nothing.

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

`ws.connect` opens a web socket, and `WebSocket` has what [the library](library.md) says.
Only a game whose `project.hor` has `uses: [net]` may do that. It has no other
function of the network, and no server of its own.

- **What came** since the last tick is there at the start of the next one, in its
  order, and never in the middle. A tick gives at most 1,024 messages, and the
  others come in the next one.
- **It stays** for as long as something in the game holds the `WebSocket`. In a
  variable of a file it outlives a change of scene. In a behaviour it ends with the
  entity.
- **A game that is paused** or stands at a breakpoint keeps it, and what comes waits.
- **Going back in time** gives each tick what came in it the first time, and sends
  nothing. Whoever goes on from an earlier tick finds each connection `lost`,
  because the server can't go back too. Only if the game has sent nothing since
  then, the connections stay and what came since comes again.
- **In a web page** the browser does the work. It sends no `headers`, says only that a
  connection didn't come about and not why, and notices later when the other side is
  gone. If more than 4 MB wait for the game, the connection is `failed`, because a
  page can't ask the other side to wait.

## Numbers by chance

`random` of the library belongs to the game: `random.float(0, 1)`,
`random.int(1, 6)`, `random.pick(list)`. Every new game has others. After
`random.seed(7)` they are the same in every game. Going back in time and
playing again gives the same numbers as the first time.

## Painted maps

A map of tiles is a [file with data](types.md#files-with-data) that ends with
`.tiles.hor`. Hex paints it, and it can be written by hand as well. An entity shows it
with a `Tilemap2D` whose `asset` is the path of the file.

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

- **`size`** is how many pixels a cell has. **`sets`** are the images with the tiles.
  Under `kinds` each tile stands behind a sign of its own, which is the same in the
  whole file. `tile` is its column and row in the image, from the top left.
  `margin` and `spacing` are the pixels around all tiles and between two of them. A
  set whose tiles are larger than a cell has a `size` too, and a tile then stands with
  its lower left corner in its cell.
- **A tile** with `solid: true` is a wall. `flip_x` and `flip_y` mirror it, and
  `turn: 90deg` turns it to the left after that.
- **`layers`** are drawn one over the other, the last in front. Each row is a text with
  a sign for every cell, and `.` is an empty one. The uppermost row comes first, and
  `at` is the cell of its first sign. The lower left corner of `(0, 0)` is the place of
  the entity, and y goes up as everywhere in 2D.
- **`front: true`** draws a layer in front of what moves. **`visible: false`** doesn't
  draw it, and its walls are there all the same.

A sign without a tile, a sign that two tiles have, a field that doesn't exist and an
image that isn't there are errors before the game runs.

## Layouts

A layout is what stands over the scene. A `CanvasLayer` in the scene has its
file as `layout`.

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

- **It reads** `scene`, and what it shows follows the game by itself. It can't
  change anything, and it calls no functions of scripts. So it reads no member that
  a script works out with `=>`, but it can calculate by itself. A case of an enum is its
  name alone, `if scene.Ada.mind.mood == angry { bold }`.
- **An element** is its kind, a name if you like, and what it has: values, and
  other elements in kinds that hold some, such as `stack`, `panel` and `grid`. A
  value without a colon, such as `bold`, is `true`.
- **`if condition { … } else { … }`** is what counts while the condition is true, and what counts otherwise, which can be
  left out. Values and elements can stand in it. `for item in items { … }` has an element for each item.
- **`style name { … }`** is a set of values, and `...name` puts it into an element.
  Only layouts have these two.
- **`include hp { file: "hp.layout.hor" }`** puts another layout there. The path begins at
  this file.
- **`on_pressed: "name"`** at a button, and `on_changed: "name"` at a slider, a switch, a
  list or a field for text, tell the scripts what somebody does. In the next step the
  engine calls `func on_pressed(name)` or `func on_changed(name, value)` of every
  behaviour of the scene that has it and is switched on. The layout itself changes
  nothing: what it shows is still what the game says. A key or a mouse button that did
  something in a layout doesn't reach the actions until it is let go and pressed again.
  Tab chooses something in it. While nothing is chosen, the other keys are the game's.
- **`menu: true`** at the `CanvasLayer` is for a menu. While it is visible, something in it
  is always chosen, at first what comes first. The arrows, Enter, Space, and the arrows, the
  left stick and `A` of a gamepad are for it and reach no action, whether they do something
  in it or not. All other keys are still the game's while nothing in it wants them. With
  several visible menus the one with the highest `order` has all this, no other layout gets a
  key, and when it goes, the one below goes on with what was chosen there. The mouse works in
  each of them.
- **`@preview { … }`** are values for Hex, which shows a layout without a game. The
  game doesn't look at them.

- **`@design { size: (1600, 900), fit: stretch }`** is the screen a layout is made for. On
  another one it is scaled as a whole, so its numbers always mean the same. With
  `fit: contain`, which is also what counts without a `fit`, the room beside it stays free on
  a screen of another shape. With `stretch` the layout gets that room. Without `@design` a
  layout has as much room as the screen has points.

What no game could show or work out is T011. A name that isn't in the scenes that show
the layout is T019, and a value of the wrong type, such as a number for `visible`, T010.

## Tests in a scene

`@scene(scenes.Yard)` in front of a [test](build.md#tests) lets it run in that scene. It is called in the
first tick, behind `on ready` of all that is there, and the player of the engine runs the ticks without a window,
as fast as the computer can.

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

- **What it has.** `scene`, `world`, `prefabs`, `scenes`, `spawn` and the rest are what they are in a
  behaviour. It is on no entity, so `me`, `nodes` and `this` are R001.
- **`input.press(action)`** holds an action from the next tick on, and `input.press(move_x, -0.5)` gives an
  axis this value. **`input.release(action)`** ends it. An action that is pressed and released between two ticks is
  `pressed` for one of them. Outside of a test the two are T019.
- **The same each time.** A test has the scene to itself, with chance that begins at the same number. `load` finds
  nothing, and what `save` keeps is gone afterwards. What a `thread func` works out is there in the same tick in each run.
- **`limit`** is how long it may take, by the clock of the game and by that of the computer. Without it
  `test_limit` in the `run` of the project counts, or `60s`.
- **It fails** with an `assert` that isn't so, with a fault in any script of the scene, with a call that failed and that nobody
  waited for, when its time is over, and when the game ends or goes to another scene before the test is through.

It needs `horizon-player` beside `hidl` or in the `PATH`. Without one `hidl test` says that the test was skipped and doesn't
count it as passed.

## Changing a game while it runs

When a script is saved, the running game has it from the next tick on.

- Objects stay. A field keeps its value if it still has the same name and its
  type fits. A new one gets what the script gives it, and one that is gone is
  dropped.
- A `var` of a file keeps its value too. A `let` or a `const` of a file gets a new one
  if its line has changed, or another one that it is made from.
- A function that waits in an `await` ends the way it began, and every new call is
  the new function. If what it needs is gone, it ends, and the console says so.
- `on reload(old)` runs afterwards. `old` is the behaviour as it was.
- A script with an error isn't taken, and the game keeps the old one.

Scenes, prefabs, layouts and images are taken over in the same way.

All this is so in Hex and under `hidl run`, with one difference. Hex changes the
scene that is on the screen. Under `hidl run` a saved scene is shown when the game
goes to it again, a prefab counts for what is spawned from then on, and
`project.hor` from the next start.

**Going back.** Hex keeps the last 30 seconds of a game, or what
[`history`](build.md#playing-and-giving-away) says. After going back all
is as it was, in the world and in the scripts, with the functions that waited
and the numbers by chance. With the same keys the same happens again.

## When a script fails

The function ends where it failed, and what it did before stays done. The console
has the code, the place and the reason.

- In Hex all scripts stand still then. When the script is saved again, the tick
  that failed begins once more with the new one. With a debugger that doesn't
  stop at faults the game goes on like one that was given away.
- A game that was given away, or that `hidl run` started, leaves out this one call.
  It says so once for each place in a script, and again after a reload, and
  everything else goes on. A behaviour that fails while it
  is made is left out as a whole.

## The world in 3D

One unit is a metre, y goes up, and an entity looks along its -Z. In 2D y goes up
as well, and `viewport` of the camera says how many units are seen.

`me.rotation` is one angle in 2D, `90deg`. In 3D it is a `vec3` with pitch, yaw and
roll as plain numbers of degrees, in scripts and in documents, and so is `euler`
of a `quat`. An angle goes into `me.transform.orientation` there, as in
`quat.axis_angle(vec3(0, 1, 0), atan2(way.x, way.z))`. All other angles have their
unit, such as `fov: 60deg` of a camera. Only `min`, `max` and `motor_speed` of a
`Joint3D` have none, because they are degrees for a hinge and metres for a slider.
`me.transform` has `forward`, `right` and `up` there. `size` is a value of an
entity only in 2D.

The names of the 3D world, such as `physics3d`, exist in projects that are 3D.
Elsewhere they are unknown (R001).
