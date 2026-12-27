---
name: hidl
description: Teaches how to write clean, fast and typed HIDL, the language of Horizon games and of standalone programs, and how to check, test and run it. Use whenever you read or write `.hor`, `.scene.hor`, `.prefab.hor`, `.layout.hor` or `project.hor` files.
---

# HIDL

HIDL is a typed language in the C family. Games and programs of the command line are the same language with the
same library. This page is enough for a small program or a small game. Every example on it is run by a test, so
trust it more than your memory of other languages, and trust `hidl check` most of all.

| To look up | Search in |
| --- | --- |
| A component, `me`, `input`, `physics3d`, an action and its keys, a part of a layout | [reference.md](../../../docs/guide/reference.md) |
| A function of the library | [library.md](../../../docs/spec/v1/library.md) |
| A whole game, step by step | [2D](../../../docs/guide/4-game-2d.md), [3D](../../../docs/guide/5-game-3d.md) |
| An exact rule, what isn't there yet | [the specification](../../../docs/spec/v1/README.md) |
| What a code such as T010 means | [diagnostics.md](../../../docs/spec/v1/diagnostics.md) |

The first two are long tables. Search them for the name, `### `Camera2D`` for example, and don't read them whole.

## For each change

1. `hidl check .` finds mistakes in scripts, scenes, prefabs and layouts. A message says what to write.
2. `hidl test .` runs every `test "a sentence" { … }`, `--only "a sentence"` one of them, or all with these words in theirs. In it
   `assert a == b;` says what has to be so, and a failure shows both sides and where long ones differ. `assert a == b, "why";` adds a text. A
   test gives nothing back. `test "…" (size: int in 1 to 8, at: int in 0..size) { … }` runs for all cases there are, or for
   200 of more than 2,000, and tells the simplest that fails. Use it for rules that hold for every value. A wait takes no time in it. After 60 s, or `run: { test_limit: 90s }`, it fails at the line it is on. Keep
   rules in functions that only take values, so that a test needs no game. `@scene(scenes.Main)` in front of a test
   runs it inside that scene, where `input.press(move_x); await 1s; input.release(move_x);` plays for the player, as
   [here](../../../docs/guide/4-game-2d.md#a-test-that-plays).
3. `hidl run .` runs it, and a script of a game that is saved meanwhile is reloaded. For a game
   `hidl run . -- --headless-ticks 600` runs ten seconds without a window. What a script prints, and where one
   fails, stands on the terminal.
4. `hidl fmt .` lays everything out, so don't care about that yourself.

`typing: strict` in `project.hor` asks for a type everywhere and is best for something new. A single file needs no
project, `hidl run hello.hor`.

## The language

```hor run
struct Item {                                       // data, which doesn't change
    name: text,
    price: int = 1,                                 // may be left out

    func cheaper(by: int): Item => this with { price: price - by };
}
enum Mood { calm, angry }
union Shape { dot, circle(radius: float) }          // an enum whose cases carry something
type Prices = map<text, int>;                       // another name for a type, also `int in 0 to 100`

class Shop(owner: text) {                           // what changes
    let items: list<Item> = [];
public:
    var mood: Mood = calm;
    total: int => sum(items);                       // worked out each time it is read
    func add(item: Item) { items.push(item); }
}

func sum(items: list<Item>): int {
    var all = 0;
    for item in items { all += item.price; }
    all                                             // the last value without `;` is the result
}

func greeting(mood: Mood): text => match mood {
    calm => "Hello",
    angry => "Out",
};

func area(shape: Shape): float => match shape {
    dot => 0,
    circle(r) => pi * r * r,
};

func find(items: list<Item>, name: text): Item? {
    for item in items { if item.name == name { return item; } }
    null
}

func main() {
    let shop = Shop("Ann");
    shop.add(Item { name: "rope" });
    shop.add(Item { name: "lamp", price: 9 });
    println($"{greeting(shop.mood)}, {shop.total}");
    let lamp = find([Item { name: "lamp" }], "lamp");
    if lamp != null { println(lamp.cheaper(1)); }
    println(shop.total > 5 ? "dear" : "cheap");
    println(find([], "hat")?.price ?? 0);
    println(round(area(Shape.circle(2))));

    let ages: map<text, int> = { "Ann": 30 };
    ages["Bob"] = 25;
    for name, age in ages { print($"{name} {age} "); }
    println("Zed" in ages);
    for i in 0..3 { print(i); }
    println(vec2(3, 4) * 2);
    println([3, 1, 2].filter(n => n > 1).map(n => n * 10));
}
```
```text
Hello, 10
Item { name: "lamp", price: 0 }
dear
0
13
Ann 30 Bob 25 false
012vec2(6, 8)
[30, 20]
```

Classes build on others, and a function can take any type:

```hor run
interface Hurts { func hurt(amount: int): bool; }       // a type for every class that has these
open class Thing(name: text) {                          // `open`, so that others can build on it
public:
    label: text => name;
    open func about(): text => $"{name}, a thing";      // `open`, so that they can replace it
}
class Crate(name: text, hp: int): Thing(name), Hurts {
    var left = hp;
public:
    func hurt(amount: int): bool { left -= amount; left <= 0 }
    override func about(): text => $"{base.about()} with {left} left";
}
extend Thing { func shout(): text => $"{this.label}!"; }    // adds to a class from outside of it
func first<T>(items: list<T>, or: T): T => items.length > 0 ? items[0] : or;

func main() {
    let things: list<Thing> = [Crate("Box", hp: 3), Thing("Rock")];
    for thing in things {
        println(thing.about());
        if thing is Crate { println(thing.hurt(amount: 5)); }   // it is a Crate in here
    }
    println(first(things, or: Thing("Nothing")).shout());
}
```
```text
Box, a thing with 3 left
true
Rock, a thing
Box!
```

## What is easily written wrong

- Data in braces has colons and commas, code has semicolons. Nothing is inserted for you.
- `let` stays, `var` changes, `const` is for fixed numbers. There is no `x++`. What stands in brackets behind the
  name of a class doesn't change either: `var at: vec2 = from;` keeps it in a field that does.
- The case of an enum stands alone where its type is known, `shop.mood = angry`, `if mood == angry`. Elsewhere, as in
  `println(Mood.angry)`, the enum stands in front.
- An arm takes several cases, `calm, wary => 1,`, and a condition, `_ when n > 9 => 2,`. A loop has the place in front,
  `for i, item in items`, and takes pairs apart, `for (name, count) in pairs`.
- `null` is only allowed where the type has a `?`. After `if x != null` it can be used. `?.` and `??` deal with it.
  `scores["Ann"]` of a map may be `null` too, so write `scores["Ann"] ?? 0`, or ask `if "Ann" in scores` first.
- `7 / 2` is 3. An `int` or an `f32` goes wherever a `float` is wanted, also into the library. Every other way needs
  an `as`, `x as int`, `math.pow(x, 2) as f32`. A condition is a `bool`, `if count > 0`.
- `sin`, `sqrt`, `min`, `clamp`, `round`, `length`, `distance` and `pi` stand alone. `math.` has the rest, such as
  `math.pow` and `math.log`.
- An angle has its unit, `90deg`, and so has a time, `250ms`, `2s`, `30fr`. `atan2(y, x)` gives an angle. `n * 1deg`
  makes one of a number, and `angle / 1deg` a number of one.
- `x in list`, `"key" in map`, `"an" in "Anna"` and `n in 1 to 6` ask whether it is in there. No value has a `contains`.
- `1 to 6` has the 6 in it and `0..6` doesn't, both only behind `in` and in brackets. Places are `0..xs.length`, counting is `1 to n`.
- A vector is a value. `at.x += 1` changes the one in `at` alone, and `me.position.x += 1` moves the entity.
- The library has functions, not methods: `core.list.sort(xs)`, `core.text.split(line, ",")`, `random.int(1, 6)`. A
  list itself has `push`, `pop`, `insert(at, item)`, `remove(at)`, `clear`, `sum()`, `length`, `xs[1..3]`, `xs[^1]`, and with a
  function `filter`, `map`, `any`, `all`, `sort_by(item => item.price)`, and `find`, `min_by`, `max_by` (or `null`). A map
  has `length`, `remove(key)` and `clear`. A text has `length`. Lists and maps are only equal to themselves, so
  `xs == [1, 2]` is an error, and `core.list.equal(xs, [1, 2])` compares the items.
- `core.text.to_fixed(2.5, 2)` is `"2.50"`, and `core.text.pad_end(name, 12)` and `pad_start` make columns.
- Members of a class are private above `public:`. `static func make(): Hero` belongs to the class, `Hero.make()`.
- `read_line()` waits for a line somebody types into the terminal and gives it as a `text?`, `null` at the end. Print the
  question before it, `print("Name? "); let name = read_line() ?? "";`. A game has no terminal, it uses `input`.
- `lerp(from, to, 0.5)` and `move_toward(at, target, step)` take numbers or two vectors.
- `try core.text.int(typed) else 0` takes another value if something fails. `try { … } catch (error) { … }` knows why,
  with `error.message`, `code`, `file` and `line`. `throw $"{name} has no price";` makes a function fail. Give `null` for
  what is often missing, and use `throw` for what shouldn't happen. While you look for a mistake, leave the `try` out.
- Data becomes a struct where it is read, `let save: Save = json.parse(text)`, and `json.stringify(save)` writes it.
  `let sales: list<Sale> = csv.parse(text)` does the same with a table.
- Whoever calls a function that waits, waits with it. `await all(a(), b())` runs both at the same time and gives a tuple,
  `await race(a(), b())` gives the first and ends the other, `try await a() within 2s else null` ends one that takes too
  long. The call has to stand there itself, and what is ended stops at its `await` and leaves what it did before.
- `async func patrol()` goes on beside its caller: it runs to its first `await` at the call, and the call gives a `Task`.
  `task.running` asks, `task.paused = true` holds it, `task.stop()` ends it, `await task` waits and gives the result. Take a
  plain `func` where the caller should wait. Its type is `Task<int>`, or `Task` if nobody needs the result.
- Say what has to be so where it is declared, and the message names the line that broke it. `health: int in 0 to max`
  is the range of a number. `requires price > 0` and `ensures result <= old(this.gold)` stand between the head of a function and
  its body, each on a line of its own, and `invariant this.has_key when this.is_open;` stands beside the fields. `assert` is for one line inside. They find
  mistakes of the script and are left out of a published game, so an `if` handles what a player or a file can do.
- `once this.is_near { }` runs the first time that its condition is true, `when this.is_near { }` each time that it becomes
  true. Take them in place of a `bool` that remembers it. `once func open()` runs at its first call only, and
  `once async func` gives each caller the same `Task`, so it may be called in every tick. `open.reset()` lets it run again.
  What they remember belongs to the object and not to a call.
- `on change health(old) { … }` in a class or a behaviour runs right behind each assignment that gives its variable `health`
  another value, whoever makes it. Take it in place of a `set_health` that everybody has to call. `this.items.push(x)` is no
  assignment. A `load` calls it too, so keep sounds out of it with a variable such as `is_loading`.
- `thread func far(n: int): int` runs on another core, `await far(3)`. `par map(items, item => …)` does so for each item. It gets copies of values and has no `this`, no `me`, no objects and no `await 1s`, so hand over what it needs: `await this.far(this.width)`.
- A form of another language gets P007, and the message has the right one:

```hor wrong
func main() { for (int i = 0; i < 3; i++) { println(i); } }
```
```text
for i in 0..10
```

## A program

A folder with a `project.hor` and scripts wherever you like. `uses` says what it may touch of the computer.

```hor file=shelf/project.hor
project {
    name: "Shelf",
    namespace: Shelf,
    version: 0.1.0,
    entry: Shelf.Main.main,
    typing: strict,
    uses: [fs],
}
```

```hor file=shelf/scripts/Books.hor
namespace Shelf.Books;

struct Book {
    title: text,
    stars: int in 0 to 5 = 0,

    line: text => $"{title}, {stars} stars";
}

func best(books: list<Book>): Book? {
    var found: Book? = null;
    for book in books {
        if found == null || book.stars > found.stars { found = book; }
    }
    found
}

test "nothing is the best of nothing" { assert best([]) == null; }

test "most stars win" {
    let dune = Book { title: "Dune", stars: 5 };
    assert best([Book { title: "Emma" }, dune])?.title == "Dune";
}
```

```hor file=shelf/scripts/Main.hor
namespace Shelf.Main;
using Shelf.Books;

const FILE = "books.json";

func main(args: list<text>): int {
    var books: list<Book> = fs.exists(FILE) ? json.read_file(FILE) : [];
    if args.length == 2 {
        books = books.filter(book => book.title != args[0]);
        books.push(Book { title: args[0], stars: try core.text.int(args[1]) else 0 });
        json.write_file(FILE, books, true);
    }
    for book in books { println(book.line); }
    let top = best(books);
    if top == null {
        println("The shelf is empty. Write a title and its stars.");
        return 1;
    }
    println($"The best is {top.title}.");
    0
}
```

```sh
hidl test shelf
```
```text
2 passed
```

```sh
hidl run shelf -- Dune 5
```
```text
Dune, 5 stars
The best is Dune.
```

- `using` brings in the names of another file. Files of the same `namespace` see each other without it, and
  `private func` stays in its own.
- `main` gets the words of the command line and gives the number the program ends with.
- `hidl build shelf -o shelf` makes one file of it that runs without HIDL.
- `fs`, `json`, `csv`, `toml`, `http`, `process`, `regex`, `time` and more are in the library. What they give has a
  type: `http.get(url)` an `HttpResponse` with `ok`, `status`, `body` and `json()`, and `let newest: Release =
  answer.json()` reads that into a struct. The library's page has a list of these types. What the library lacks can be
  a [plugin in Rust](references/plugins.md).
- `let socket = await ws.connect("wss://…");` opens a web socket. `socket.send(value)` never waits and sends anything but a
  text or a `Buffer<u8>` as JSON. `await socket.receive()` gives a message with `text`, `bytes` and `json()`, or `null` when it is
  over, and `socket.state` is then `closed`, `lost` or `failed`. What comes over a network can be anything, so
  `let step: Step? = try message.json() else null;`. A route `"WS /chat": socket => chat(socket)` of `http.serve` gets one for
  each client and ends it with the function. A game needs `uses: [net]` in `project.hor` for `ws.connect`.
- A game has no `fs`, `http`, `process`, `env` and `time`, because the same
  input has to give the same game.

## A game

| File | What it is |
| --- | --- |
| `project.hor` | The name, the first scene, and the words `layers`, `tags` and `actions` |
| `scenes/*.scene.hor` | What is where |
| `prefabs/*.prefab.hor` | One entity, with what is inside it, that is there many times |
| `scripts/*.hor` | `behaviour` does something, `component` holds data for several |
| `layouts/*.layout.hor` | The HUD and the menus, over the scene |

This one is whole. Stars fall, a basket catches them, and three lost ones end it. It needs no images. With one,
write `Sprite2D look { asset: "assets/star.png" }` and give the entity a `size`.

```hor file=stars/project.hor
project {
    name: "Stars",
    namespace: Stars,
    version: 0.1.0,
    typing: checked,
    entry_scene: "scenes/Sky.scene.hor",
    layers: [things],
    tags: [star],
}
```

```hor file=stars/scenes/Sky.scene.hor
scene 2d
settings {
    clear: 0x101826,
}
entity Game {
    Camera2D view { viewport: (320, 180) },
    CanvasLayer hud { layout: "layouts/hud.layout.hor" },
    Sky sky {},
}
entity Basket {
    position: (0, -76),
    Text2D look {
        text: "[___]",
        color: 0xffd24a,
    },
    Basket basket {},
}
```

```hor file=stars/prefabs/star.prefab.hor
prefab 2d
entity Star {
    tags: [star],
    layer: things,
    Text2D look {
        text: "*",
        size: 24,
    },
    Star star {},
}
```

```hor file=stars/scripts/Basket.hor
namespace Stars;

/// Goes left and right, and catches what comes near.
behaviour Basket(
    speed: f32 in 50 to 500 = 220,
    reach: f32 = 20,
) {
    on fixed_tick(dt) {
        let x = me.position.x + input.axis(move_x) * this.speed * dt;
        me.position = vec2(clamp(x, -140, 140), me.position.y);
        for one in world.query(star) {
            if distance(one.position, me.position) < this.reach {
                scene.Game.sky.caught += 1;
                destroy(one);
            }
        }
    }
}
```

```hor file=stars/scripts/Sky.hor
namespace Stars;

public struct Best { caught: int = 0 }
/// What a file holds stays from one scene to the next.
public var best: Best = load("best") ?? Best {};

/// Lets stars fall, faster and faster, until three are lost.
behaviour Sky(
    every: duration = 1s,
    speed: f32 = 60,
    lives: int = 3,
) {
    var caught: int = 0;
    var lost: int = 0;
    playing: bool => lost < lives;

    on ready {
        while this.playing {
            let from = vec2(random.float(-140, 140), 100);
            spawn(prefabs.star, at: from, speed: this.speed + this.caught * 4);
            await this.every;
        }
        if this.caught > best.caught {
            best = Best { caught: this.caught };
            save("best", best);
        }
        while !input.pressed(jump) { await 1fr; }
        change_scene(scenes.Sky);
    }
    on fixed_tick(dt) { if input.pressed(quit) { quit(); } }
}

/// How fast it falls says the one who spawns it.
behaviour Star(speed: f32 = 60) for prefabs.star {
    on fixed_tick(dt) {
        me.position -= vec2(0, this.speed * dt);
        if me.position.y < -100 {
            scene.Game.sky.lost += 1;
            destroy(me);
        }
    }
}
```

```hor file=stars/layouts/hud.layout.hor
layout
@preview {
    scene.Game.sky.caught: 7,
    scene.Game.sky.lives: 3,
    scene.Game.sky.lost: 1,
}
stack hud {
    anchor: top,
    padding: 8,
    label score { text: $"{scene.Game.sky.caught} caught, {scene.Game.sky.lives - scene.Game.sky.lost} lives" },
    label over { text: scene.Game.sky.lost < scene.Game.sky.lives ? "" : "Space to play again", bold },
}
```

```sh
hidl check stars
```
```text
nothing is wrong
```

- `me` is the entity, `this` the behaviour. What stands in brackets behind the name can be set in a scene,
  `Sky sky { every: 500ms }`, or for a prefab `entity One: prefabs.star { star.speed: 80 }`. A scene writes numbers,
  texts, vectors, the case of an enum by its name alone, lists `[world, 3]` and maps `{ bread: 2 }`, but no struct.
- `scene.Basket` is an entity by its name, `.basket` a component of it by its name, `nodes.Hand` an entity below
  `me`, `world.query(star)` all with that tag, and `star in other.tags` asks one entity. These names have no quotes.
- `component SpawnPoint { team: Team = red }` with `@marker(icon: person, color: 0x5AA9E6)` in front of it has an icon
  in Hex. `world.all(SpawnPoint)` gives all of them, and `point.entity` is what one is on.
- What moves belongs in `on fixed_tick(dt)`, sixty times a second. `on tick(dt)` comes as often, after the physics, and is for what follows it, such as a camera.
- A routine reads like a story: `await 2s` in the middle of a function holds nothing else up, and `while true` with
  an `await` in it is fine. What a script may have to stop or pause is an `async func`, kept with
  `var round: Task? = null;`. It ends with the entity. Never call one in `on fixed_tick` without an `if` in front.
- `spawn(prefabs.star, at: place, speed: 80)` makes a copy of a prefab. What stands behind the place are parameters of
  its behaviour, and this is how a new entity gets to know something, because `spawn` gives nothing back.
  `destroy(me)` ends an entity. Both happen at the end of the tick.
- `spawn` takes `prefabs.star`, not a path. A scene chooses the prefab through a parameter such as
  `@asset("prefab") loot: text = "prefabs/coin.prefab.hor"`, which goes in as `spawn(this.loot, at: me.position)`.
- `tween(me.position, to: place, time: 300ms, ease: out_back)` moves a field to a value by itself, `await` in front waits
  until it is there. `play_sound("assets/audio/coin.wav", at: me.position)` plays a sound once. An `Animator2D` has
  `play("run")`, a `ParticleEmitter2D` `burst(20)`, and a `Camera2D` has `shake(6, time: 200ms)` and
  follows the entity whose name is in its `follow`.
- `physics2d.raycast(me.position, vec2(1, 0), 80)` asks what lies ahead and gives a `Hit2D?`, `physics2d.overlap(me.position, 20)`
  all entities near by. In 3D it is `physics3d`. `debug.line(me.position, goal)` and `debug.text(me.position, value)` draw over a 2D
  game while you work on it, and a published one leaves them out.
- The engine has actions with their keys and buttons of a gamepad: `move_x`, `move_y`, `jump`, `fire`, `interact`,
  `run`, `quit` and more. Your own stand in `project.hor`, `actions: { open_map: [M, Pad.Y] }`.
- `func on_hit(hit)` is called when a `Hitbox2D` meets a `Hurtbox2D`, and in 3D `func on_contact(contact)` when a
  `Collider3D` touches something. `sensor: true` lets things through and still tells. A contact has `entity`, the other
  one, `began`, which is false when it lets go, `point` and `normal`:
  `if contact.began && player in contact.entity.tags { … }`. A hit has `damage`, `knockback` and `source`.
- In 3D one entity has the `Environment3D`, whose fields stand in blocks of `sky`, `gi`, `fog`, `wind`, `weather`,
  `exposure`, `bloom` and `grading`: `Environment3D environment { fog: { density: 0.02 }, weather: { rain: 0.2 } }`. An instance
  of a prefab changes one value, `environment.fog.density: 0.4`, and a script sets `environment.fog.density = 0.4;`.
  A file `storm.environment.hor` with `environment Storm: environments.rain { fog: { density: 0.05 } }` is a preset, and
  `environment.blend_to(environments.storm, time: 20s)` goes over to it.
  `weather.change(rain: 0.8, time: 20s)`, `weather.wetness` and `weather.wind_at(place)` are for scripts. A lake is a `Water3D`, a river a `River3D` beside
  a `Path3D path { points: [(0, 0, 0), (12, -0.5, 3)] }`. `water3d.at(place)` gives the `depth` there or `null`, and `func on_water(touch)`
  is told who falls in. A body weighs what its size, its `surface` and `hollow` make it, so leave `mass` out.
  `hit.surface` says what was hit, such as `metal`, or is `null`.
- A `Breakable3D` lets the block or the model beside it break. `func on_break(impact)` is called each time chunks came loose,
  `me.breaks.shatter()` breaks it, and `physics3d.explode(place, radius: 6, impulse: 6000)` breaks and throws what is near.
  What broke stays in the game until `destroy(me)`. Ask for `me.breaks.broken > 0.5`, never for 1.
- A figure finds its path by itself with a `NavMeshAgent3D` beside its `CharacterBody3D` and one `NavMesh3D` in the scene:
  `if await me.agent.move_to(scene.Player.world_position, within: 1.5) { … }`.
- A `Locomotion3D` beside a `CharacterBody3D` animates a figure by how it really moves. Its orders are tasks too:
  `await me.walk.walk_to(scene.Door, facing: hero)` gives `false` if it doesn't get there. A place there is a `vec3` or an
  entity.
- A cutscene is an `async func` that is told from top to bottom, with `await` in front of what has to end first.
  `await cutscene.play(this.arrival(), skip: confirm, letterbox: true)` takes the controls while it goes on and gives
  them back with the camera, however it ends. Who skips finds everything where the scene would have left it, so never
  write a second ending. `scene.GateView.camera.show(fade: 1s, ease: in_out_sine)` goes over to another camera.
  `await scene.Guard.walk.animation_event("arm_up")` waits for a moment of a clip instead of a counted time, on a
  `Locomotion3D` as on an `Animator3D`. It
  has its name in the list beside the model, `events: [{ clip: "wave", name: "arm_up", time: 0.6 }]` in `guard.clips.hor`.
- `change_scene(scenes.Cave, door: "west")` gives a value to `behaviour Cave(door: text = "start") for scenes.Cave`.
  A variable of a file outlives the scene, one of a behaviour doesn't.
- `save("best", best)` keeps a value for the next time and `load` gives it back or `null`. `on quit { … }` runs
  before the game ends.
- A layout reads the game and never changes it. It can calculate, but it can't call a script. A case of an enum is its
  name alone, `if scene.Boss.mind.mood == angry { bold }`. A row is a `stack` with `direction: horizontal`, a color
  `color: 0xffd24a`, and the room between things `spacing`.
- In 2D one unit is a pixel, and y goes up. A `CharacterBody2D` walks by its `velocity` and falls by the `gravity` in
  the `settings` of the scene.
- In 3D (`scene 3d`, `prefab 3d`) one unit is a metre, an entity looks along its -Z, `position` is a `vec3`, and `rotation`
  is a `vec3` of pitch, yaw and roll, three plain numbers of degrees. In 2D it is one angle, and every other angle has
  its unit too, `fov: 60deg`. For one angle in 3D set `me.transform.orientation =
  quat.axis_angle(vec3(0, 1, 0), 90deg)`. `PrototypeBlock3D` is a block to build with before there are models. A
  `CharacterBody3D` falls only as fast as the script says.
- `@group("Jump")` in front of a parameter begins a group in Hex, and `@when(jumps)` shows one only while `jumps` is true.
- `@fixed` in front of a component, or `@fixed(is_wired)` with one of its values, says that nothing may move its entity, and
  the check tells what does.
- **Publish…** in Hex makes the finished game.

## Fast

Functions become machine code by themselves, as a whole or not at all. Types are what makes that possible.

- Give every parameter, field and result its type. In a behaviour write numbers as `f32`, as the engine has them.
- Put much arithmetic into functions of its own, and texts with holes, tuples, `try` and `await` outside of them.
- `Buffer<f32>(n)` with `for i in 0..buffer.length` is the fastest way through many numbers.
- Make lists and objects before a loop, not in it. Ask `world.query` once for a tick, not once for each entity.
- `hidl check --perf-report .` says for each function whether it is machine code and why not. [More](references/speed.md).
