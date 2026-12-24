---
name: hidl
description: Teaches how to write, check, test and speed up HIDL, the typed language of Horizon games and of standalone programs. Use whenever you read or write `.hor`, `.scene.hor`, `.prefab.hor`, `.layout.hor` or `project.hor` files.
---

# HIDL

HIDL is a typed language in the C family. Scripts of games and programs of the command line are the
same language with the same library. Its texts live in this repository, and every example in them is
run by a test, so trust them more than your memory of other languages:

| To learn | Read |
| --- | --- |
| The language, from the front | [docs/guide](../../../docs/guide/README.md), chapters 1 to 3 |
| A whole 2D or 3D game | [chapter 4](../../../docs/guide/4-game-2d.md), [chapter 5](../../../docs/guide/5-game-3d.md) |
| Components, `me`, `input`, `physics3d` | [reference.md](../../../docs/guide/reference.md) |
| Every function of the library | [library.md](../../../docs/spec/v1/library.md) |
| An exact rule | [the specification](../../../docs/spec/v1/README.md) |
| What a code means | [diagnostics.md](../../../docs/spec/v1/diagnostics.md) |
| What isn't there yet | [Not there yet](../../../docs/spec/v1/README.md#not-there-yet) |

More for special work: [speed](references/performance-and-native-aot.md),
[plugins in Rust](references/stdlib-and-rust-plugins.md),
[testing and publishing games](references/horizon-games-and-scenes.md).

## How it looks

```hor run
struct Item { name: text, price: int = 1 }
enum Mood { calm, angry }

class Shop {
    let items: list<Item> = [];
public:
    var mood: Mood = calm;
    func add(item: Item) { this.items.push(item); }
    func total(): int {
        var sum = 0;
        for item in this.items { sum += item.price; }
        return sum;
    }
}

func greeting(mood: Mood): text => match mood {
    calm => "Hello",
    angry => "Out",
};

func main() {
    let shop = Shop();
    shop.add(Item { name: "rope" });
    shop.add(Item { name: "lamp", price: 9 });
    println($"{greeting(shop.mood)}, {shop.total()}");
    let dear = shop.total() > 5 ? "dear" : "cheap";
    println(dear);
}
```
```text
Hello, 10
dear
```

## What is easily written wrong

- Data in braces has colons and commas, code has semicolons. Nothing is inserted for you.
- `let` stays, `var` changes, `const` is for fixed numbers. There is no `x++`.
- A type stands behind the name, `func add(a: int, b: int): int`. Give each parameter one.
  `by: int = 1` is a default value for calls that leave it out, and `hurt(armor: 2)` gives one by its name.
- `x in list`, `"key" in map`, `"an" in "Anna"` and `n in 0..4` ask whether it is in there. No value has a `contains`.
- A condition is a `bool`. `if count` is an error, `if count > 0` isn't.
- `7 / 2` is 3. An `int` or an `f32` goes wherever a `float` is wanted, also into the library, `math.pow(n, 2)`.
  Every other way needs an `as`, `x as int`, `math.pow(x, 2) as f32`.
- `sin`, `sqrt`, `clamp`, `round` and `pi` stand alone, without `math.`, and give the type that goes in. Angles are
  radians or have their unit, `sin(90deg)`. `math.` has the rest, such as `math.pow` and `math.log`.
- Members of a class are private above `public:`. The label stands in a line of its own.
- `static func make(): Hero` and `static let most: int = 3;` belong to the class itself, `Hero.make()`, `Hero.most`.
  They know nothing of an object. A `static var` is there once and outlives the scene.
- A class builds on an `open class` with `class Dog(name: text): Animal(name)`. An `open func` is replaced
  with `override func`, which calls the one before with `base.name()`.
  `if animal is Dog { … }` asks for the class, and `animal` is a `Dog` in there.
- A struct doesn't change. `with` makes another one. What changes is a class.
  A struct can have functions, `struct Rect { width: float, func half(): float => width / 2; }`,
  with nothing like `private:` in it.
- `area: float => width * height;` in a struct or a class is worked out each time it is read, `rect.area`, without
  brackets. Nobody can set it.
- Data becomes a struct where it is read, `let save: Save = json.parse(text)`, and `json.stringify(save)` writes it.
  Without the type it is maps and lists. A duration in it is `"250ms"`, never a bare number.
- `text?` may be null, `text` never. `?.` and `??` deal with it.
- In a game names that are known have no quotes: tags, layers, actions, the values of a field.
- `change_scene(scenes.cave, door: "west")` goes to another scene and gives a value to its `behaviour Cave(door: text = "start") for scenes.cave`.
  A variable of a file outlives the scene, one of a behaviour doesn't. `save("best", best)` and
  `let best: int = load("best") ?? 0;` keep a value for the next time, and `on quit { … }` runs before the game ends.
- An old or foreign form gets P007, and the message has the right one. Do what it says:

```hor wrong
func main() { for (int i = 0; i < 3; i++) { println(i); } }
```
```text
for i in 0..10
```

## For each change

1. `hidl check .` finds mistakes in scripts, scenes, prefabs and layouts. Where a type isn't known, a wrong
   member or call only shows when it runs.
2. `hidl test .` runs all functions `test_…(): bool`.
3. `hidl run .` for a program, `horizon-player --project . --headless-ticks 600` for a game. A script that fails says
   its code, its file and its line.
4. `hidl fmt FILE` lays a script out anew, `hidl fmt --check FILE` only asks.

`typing: strict` in `project.hor` asks for a type everywhere, and is best for something new.
