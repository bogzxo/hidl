# Files, names, types and making values

## Files and names

A script file begins with what holds for all of it, in this order: `loose;`,
`namespace Shop.Goods;`, then the names it takes from elsewhere. Below that
stand declarations and, in a file that is run on its own, statements.

```hor file=project.hor
project { name: "Shop", namespace: Shop, version: 1.0.0, entry: Shop.main, typing: strict }
```

```hor file=scripts/Goods.hor
namespace Shop.Goods;

struct Item { name: text, price: int = 1 }

func total(items: list<Item>): int {
    var sum = 0;
    for item in items { sum += item.price; }
    sum
}

private func secret(): int => 42;
```

```hor file=scripts/Main.hor
namespace Shop;
using Shop.Goods;

func main(args: list<text>): int {
    println(total([Item { name: "rope", price: 4 }, Item { name: "lamp" }]));
    0
}
```

```sh
hidl run .
```
```text
5
```

- **In a project** files belong to a namespace, and one without a header to the
  one of the project. Files of one namespace see each other. `using Shop.Goods;`
  brings all names of another one in, `using Shop.Goods.{Item, total};` only
  these. `Shop.Goods.total(…)` works without it.
- **A script on its own** takes names from a file, `import { Item } from
  "goods.hor";`. The path starts at the file that has the line. Projects have
  namespaces instead.
- **Who can see it.** `public` is for everybody, `internal` for the package,
  `private` for the file. Without a word it is `public`. In a class it is the
  other way round, see below.
- **Where a name is looked for.** First in the block and the blocks around it,
  then in the class, the file, the namespace, what `using` brought in by name,
  what it brought in as a whole, and at last in what is built in. A name in an
  inner block may hide one outside. Two in the same block are R003, two that are
  equally near are R001.
- **Order.** Functions and types can stand anywhere in a file. A `let` of a file
  is worked out when the program starts, from top to bottom, files that are used
  before those that use them. Reading one that has no value yet is R004.

`partial class` lets the files of one namespace share a class. All parts say
`partial` and the same head.

## Files with data

A file can hold data and no code. It has one word that says what it is, and one
block:

```hor file=keys.hor
// The keys of the terminal.
keys {
    new_tab: "Ctrl+Shift+T",
    "a name with spaces": [1, 2.5, 90deg],
    color: (0.1, 0.5, 0.5, 1),
    inner: { shown: true, base: null },
}
```

- **Values** are written out: `null`, `true`, `false`, numbers with or without a
  unit, texts, names such as `ranged` or `prefabs.coin`, vectors, lists and blocks.
  Nothing is worked out and nothing is called (P004), so a program needs no
  compiler to read such a file.
- **An entry** stands in a block once. A key that is no name has quotes.
- **What the word and the entries mean** is up to the program that reads the file.
  A script can't use them.

## Typing modes

How much has to be written down is up to the project, or to the command with
`--typing`.

| | `loose` | `checked` | `strict` |
| --- | --- | --- | --- |
| Something that can't be right | error | error | error |
| A parameter, a result or a variable whose type nobody knows | allowed | warning T014 | error T014 |
| A member that the class, the struct or the interface of a value doesn't have | error | error | error |
| `dynamic`, written down | allowed | allowed | allowed |
| A value that may be `null` where it has to be something | error T016 | error T016 | error T016 |
| `new { a: 1 }` where a struct could stand | allowed | allowed | error T015 |

`checked` is the usual one, for a script on its own and for a project that says
nothing. A file that begins with `loose;` is `loose`. In a project `allow_loose`
in `project.hor` has to have its namespace for that.

The type of a variable comes from its value, that of a function with `=>` or
with a last expression from that, and that of a lambda's parameters from the
place it is given to. Only the parameters of a function always say theirs.
`null` says nothing about what comes later, so a `var` that begins with it and has
no type written takes any value.

```hor run
func half(n: int): float => n / 2.0;

func main() {
    let numbers = [1, 2, 3];
    let halves = numbers.map(n => half(n));
    println(halves);
}
```
```text
[0.5, 1, 1.5]
```

**`dynamic`** is a value whose type is known when the program runs. Every
operation on it is checked then, and it is checked once more when it goes into a
place that has a type. Nothing is turned into something else on the way.

```hor fails
func add(a: int, b: int): int => a + b;

func main() {
    let two: dynamic = "2";
    println(add(1, two));
}
```
```text
V002
```

**`T?`** is a `T` or `null`. A comparison with `null` in front of it, or a
`return` behind one, is enough for HIDL to know which of the two it is. That goes
for a name, for a path like `this.target` and for an item like `slots[i]`, until
it or its key gets another value. Everything that needs a `T` asks for that
(T016), in every mode. A `dynamic` is only checked when the program runs.

What is read from a `map<text, T>` with `scores["Ann"]` is a `T?`, because the
map may not have the key. Write `scores["Ann"] ?? 0`, or ask first. Behind
`if name in scores` and `scores[name] = 1` the item is there, until something is
taken out of the map.

```hor run
func main() {
    let words = ["a", "b", "a"];
    let count: map<text, int> = {};
    for word in words {
        if word in count { count[word] += 1; } else { count[word] = 1; }
    }
    println(count);
    println((count["c"] ?? 0) + 1);
}
```
```text
{ "a": 2, "b": 1 }
1
```

```hor run
struct Hero { name: text, friend: Hero? }

func friend_of(hero: Hero): text {
    if hero.friend == null { return "nobody"; }
    hero.friend.name
}

func main() {
    let ada = Hero { name: "Ada" };
    let bo = Hero { name: "Bo", friend: ada };
    println($"{friend_of(ada)}, {friend_of(bo)}");
    println(ada.friend?.name ?? "none");
}
```
```text
nobody, Ada
none
```

**`value as T`** turns numbers into each other, and says of a `dynamic` value
which type it has. If it has another one, that is V002.

## The types

| | |
| --- | --- |
| `int` | A whole number of 64 bits |
| `float`, also `f64` | A number of 64 bits with a point |
| `f32` | The same with 32 bits, as the engine has them |
| `bool`, `text` | |
| `list<T>`, `map<text, T>` | They are shared, not copied, when you hand them on |
| `(A, B)` | A tuple of two or more values, each of any type, `(vec2, list<int>)` |
| `vec2`, `vec3`, `vec4`, `quat`, `mat4` | Of `f32` |
| `color`, `size`, `length`, `angle`, `duration`, `frames`, `percent`, `motion` | See [below](#literals-that-depend-on-their-place) |
| `func(A, B): R` | A function. `var change = n => n + 1` can get another one later that takes and gives the same |
| `Task<T>`, `Task` | What a call of an `async func` or a `thread func` gives, see [waiting](evaluation.md#waiting-and-faults) |
| `Buffer<T>` | Numbers in a row that can be moved to another thread, of `int`, `f32`, `float` or `u8`, which is a byte |
| `frozen T` | A list or an object that nobody can change any more |
| `T?` | `T` or `null` |
| `dynamic` | Any value |
| `Entity`, `CharacterBody2D`, `Hit3D` | In a [game](games.md), what the engine has |

Each unit of a number belongs to a type. A time is a `duration`, in `ms` or in `s`,
and never `frames`, which have no fixed length in time.

A map finds what it holds by a text and by nothing else, so another type in the
place of `text` is T010. `prices[$"{number}"]` makes a text of a number. A type
with more or fewer types in its brackets than it has is T010 as well. Without
brackets, `list` and `map` hold any value.

## Declarations

**A struct** is data. A field with a value behind `=` can be left out when one is
made, and that value can use the other fields. A struct can't be changed; `with`
makes another one. `...` at its end lets a value have more fields than those that
are written.

It can have functions, plain ones and `thread` ones, and members that are worked
out. In them the fields and the other functions stand by their names, and `this` is the whole struct. Everybody
sees all of a struct, so `public:` and `private:` don't stand in one (P004), nor
do `open` and `override`, because nothing builds on a struct. `extend` is for
classes. A field and a function can't have the same name (R003), and what gives
a field its value can't call the functions, because the struct isn't there yet
(T010).

```hor run
struct Rect {
    width: float,
    height: float = width,

    func area(): float => width * height;
    func grown(by: float = 1): Rect {
        return this with { width: width + by, height: height + by };
    }
}

func main() {
    let square = Rect { width: 2 };
    println(square.area());
    println(square.grown().area());
    println(square.grown(by: 3).width);

    let area = square.area;
    println(area());
}
```
```text
4
9
5
4
```

**A function** says the type of each parameter and of its result. Behind the type
a parameter can have a default value for calls that leave it out. No parameter
without one stands behind it. Functions with a name, functions of a class or an
`extend` and a `thread func` can have them. Lambdas, events, handlers and
interfaces can't, and no function can be written inside of a default value, also
in that of a struct's field. All of that is T010.

```hor run
func damage(by: int, armor: int = 2, least: int = by / 2): int {
    let left = by - armor;
    if left > least { left } else { least }
}

func main() {
    println(damage(10));
    println(damage(10, 9));
    println(damage(10, least: 9));
}
```
```text
8
5
9
```

**A class** is a thing of its own that can change. Its parameters stand behind
its name and are there in the whole class. Its members have semicolons.

```hor run
struct Point { x: int = 0, y: int = this.x * 2 }

class Counter(step: int = 1) {
    var count = 0;

public:
    event changed(count: int);

    func more(): int {
        count += step;
        changed(count);
        count
    }
}

func main() {
    println(Point { x: 3 });
    println(Point { x: 3 } with { x: 4 });

    let counter = Counter(step: 5);
    counter.changed += count => println($"now {count}");
    let same = counter;
    counter.more();
    println(same.more());
}
```
```text
Point { x: 3, y: 6 }
Point { x: 4, y: 6 }
now 5
now 10
10
```

- `public:`, `internal:` and `private:` hold for the members below them. Without
  one a member is private, and only the class itself can use it, also of another
  object of the same class (R002). A class that builds on it can't use it either.
  The members of a behaviour are public without a word.
- The fields get their values from top to bottom. One can start with what a
  function of the class says. If that needs a field further down, which has no
  value yet, it is V002.
- `event` is a list of functions that are called in order when the class calls
  its name. `+=` adds one, `-=` takes the last one that is the same out again.
  While it runs, changes to the list wait for the next time.
- `interface` has functions without a body, and with `name: text;` something to
  read, which can be a field or worked out. A class that names it behind `:` has
  to have them all. An `interface` is also a type, for every class that names
  it. A call through it takes `amount: 3` by the names that the interface uses.
- `extend Counter { func … }` adds functions and members that are worked out to a
  class of the project. In them the members need `this.` in front.
- `this` is the object itself. `count` and `this.count` are the same.

```hor run
interface Named { func name(): text; }

class Cat: Named {
public:
    func name(): text => "cat";
}

extend Cat {
    func twice(): text => $"{this.name()} {this.name()}";
}

func greet(someone: Named) => println($"Hello, {someone.name()}");

func main() {
    greet(Cat());
    println(Cat().twice());
}
```
```text
Hello, cat
cat cat
```

**A class can build on another one**, its base class, which stands behind the `:`
with what that one is made with. Interfaces can follow. It has the members of
the class below it, and an object of it goes wherever one of the class below is
wanted.

- Only a class with `open` or `abstract` in front can be built on, and only a
  function with `open`, `abstract` or `override` in front can be replaced. The
  one that takes its place says `override` and has the same parameters and the
  same result. Where it leaves out the type of a number, a text or a `bool`, that
  is the one below. It has the default values of the function it replaces and
  writes none of its own. Every other name that is there twice is T010.
- `base.name()` calls what the function did before, and `base.area` works out what
  `area` was before. Fields don't stand behind `base.`.
- `abstract class` can have functions without a body, `abstract func name():
  text;`. Every class above that isn't abstract itself has to write them. No
  object is made of an abstract class.
- The class below is made first, with its own functions. Those that take their
  place come when it is done, so none of them meets a value that isn't there yet.
- The parameters of the class below belong to that one. What it keeps
  `private` can't be used above it.
- `animal is Dog` asks whether it is one, or one of a class above that. `null` is
  none. Where the answer is yes, the name is a `Dog` from there on, in the body
  of the `if`, behind `&&`, and below `if !(animal is Dog) { return; }`. That
  holds for a `let`, a parameter and the item of a `for`. A `var` can have
  changed by then, so give what is in it a name with `let` first.
- `animal as Dog` gives a `Dog` to go on with. If it is none, that is V002.
- A `list<Dog>` is no `list<Animal>`, because somebody could put a cat in.
- A behaviour builds on nothing, and nothing on a behaviour. Put several of them
  on one entity.

```hor run
abstract class Animal(name: text) {
    var steps = 0;
public:
    abstract func sound(): text;
    open func walk(by: int): int { steps += by; steps }
    func text(): text => $"{name} says {sound()}";
}

class Dog(name: text): Animal(name) {
public:
    var bones = 0;
    override func sound(): text => "woof";
    override func walk(by: int): int {
        bones += 1;
        base.walk(by * 2)
    }
}

class Fish: Animal("Fin") {
public:
    override func sound(): text => "blub";
}

func main() {
    let all: list<Animal> = [Dog("Rex"), Fish()];
    for one in all { println($"{one.text()}, {one.walk(3)}"); }
    for one in all { if one is Dog { println(one.bones); } }
}
```
```text
Rex says woof, 6
Fin says blub, 3
1
```

```hor fails
open class Animal { }
class Dog: Animal { }
class Fish: Animal { }

func main() {
    let one: Animal = Fish();
    println(one as Dog);
}
```
```text
V002
```

**A member can be worked out** each time somebody reads it. It has a name, a type
if you like, `=>` and what it gives, or a body in braces, and always a `;` at the
end. A class, a struct, a behaviour and an `extend` can have them.

- It is read without brackets, like a field, and nobody can set it (T010).
  Nothing is kept: reading it twice works it out twice.
- It is no field. It isn't printed or compared, `json.stringify` leaves it out,
  and nothing gives it a value where a struct is made (T003).
- `open` lets a class above replace it, and that one says `override`. A function
  and a member that is worked out can't take each other's place, also not for an
  interface (T010).
- It can't wait. What needs `await` is a function (T010).
- In a struct, what gives a field its value can't read it (T010).
- With a type written, the value is checked as the result of a function is.
  Without one, in a class, it is `dynamic`.

```hor run
struct Size {
    width: float,
    height: float,

    area: float => width * height;
}

open class Shape {
public:
    var size = Size { width: 2, height: 3 };
    open area: float => size.area;
    name: text => {
        if area > 10 { return "big"; }
        return "small";
    };
}

class Block: Shape {
public:
    override area: float => base.area * 6;
}

extend Shape { half: float => this.area / 2; }

func main() {
    println(Size { width: 2, height: 3 });
    let shape = Shape();
    shape.size = Size { width: 3, height: 3 };
    println($"{shape.area} {shape.half} {shape.name}");
    println($"{Block().area} {Block().name}");
}
```
```text
Size { width: 2, height: 3 }
9 4.5 small
36 big
```

**`static` in front of a member** says that it belongs to the class itself and
not to each object. A function, a `let`, a `var` and a `const` of a class or a
behaviour can have it (T010).

- The name of the class stands in front of it, `Hero.make()`. In the class
  itself `make()` does it too. A class above writes the name of the class that
  has it, and an object has no static members (T010).
- It has no object. There is no `this` and no other member of one in a static
  function or in the value of a static variable, and in a behaviour also no `me`
  and no `world` (R001). Give the function what it needs.
- There is one of each in the program. It gets its value when the program starts,
  where the class stands in the file, like a `let` of the file. Reading it before
  that is R004. A static `var` of a behaviour stays when the scene changes, and a
  `thread func` can't use one (C004).
- `private:`, `internal:` and `public:` count for it as for the others. Without
  one it is private in a class and public in a behaviour.
- Nothing can replace it, so it has no `open` and no `override` (T010). The
  `T` of a class belongs to an object, so a static function has its own.

```hor run
class Hero(name: text) {
    static var made: int = 0;
public:
    static let most: int = 2;

    static func make(name: text): Hero? {
        if made == most { return null; }
        made += 1;
        return Hero(name);
    }
    func greet(): text => $"{name}, one of {Hero.most}";
}

func main() {
    let ann = Hero.make("Ann");
    let bob = Hero.make("Bob");
    let cleo = Hero.make("Cleo");
    for hero in [ann, bob, cleo] {
        println(hero?.greet() ?? "no more");
    }
}
```
```text
Ann, one of 2
Bob, one of 2
no more
```

**An enum** is one of a few names, **a union** one of a few forms that carry
values. Where the type is known, the name alone is enough, also in an arm of a
`match`, beside `==`, in a list and as a value of a `map<text, Mood>`. Elsewhere
it is T010, as in `println(calm)`. `match` has to have an arm for each case or one
with `_` (T006). A case with `when` counts only if what stands behind it holds, so
it needs another arm below.

```hor run
enum Mood { calm, angry }

union Shape { circle(r: float), box(w: float, h: float), nothing }

func area(shape: Shape): float => match shape {
    circle(r) => 3.0 * r * r,
    box(w, h) when w == h => w * w,
    box(w, h) => w * h,
    nothing => 0.0,
};

func main() {
    let mood: Mood = angry;
    println(mood);
    println(area(Shape.circle(2.0)));
    println(Shape.box(2.0, 3.0));
    println(match mood { calm => "good", angry => "run" });
}
```
```text
Mood.angry
12
Shape.box(2, 3)
run
```

**Generics.** Functions, structs, classes and unions can have type parameters.
`T: Named` asks for an interface. They are worked out from the values, so no call
writes them. A `Box<int>` takes no `text`, a `Task<int>` is no `int` before an
`await`, and a `func(int): int` gets one `int`. Inside, a `T` is like `dynamic`.

```hor run
struct Pair<A, B> { first: A, second: B }

func swap<A, B>(pair: Pair<A, B>): Pair<B, A> {
    return { first: pair.second, second: pair.first };
}

func main() {
    println(swap({ first: 1, second: "one" }));
}
```
```text
Pair { first: "one", second: 1 }
```

**`type Prices = map<text, int>;`** is a type alias, another name for a type. It
stands at the top of a file, not in a function or a class (P004), and whoever sees it can write it wherever a
type stands. It never makes a type of its own: a `Prices` is a `map<text, int>`, also in messages.

- **With a range behind the type**, as in `type Percent = int in 0 to 100;`, everything that
  is declared as a `Percent` has that [range](#ranges). There can't be another one behind it, and
  it can't stand inside of another type, as in `list<Percent>` (T010).
- **Only where a type is written.** `Foe { hp: 3 }`, `Foe()` and `Hand.left` name the
  struct, the class and the enum themselves, and so do `class Boss: Enemy` and `extend Enemy` (T010).
- **What an alias stands for may be private.** It is the way to hand on a type whose name
  nobody else is to write.
- Two that need each other are R004. One with types of its own, as `type Pair<A> = (A, A);`, isn't there (P004).
- `type` isn't reserved. A field, a parameter or a variable can have this name.

```hor run
type Prices = map<text, int>;
type Percent = int in 0 to 100;
type Rule = func(text): bool;

func after(prices: Prices, off: Percent, counts: Rule): Prices {
    let made: Prices = {};
    for name, price in prices {
        made[name] = counts(name) ? price * (100 - off) / 100 : price;
    }
    made
}

func main() {
    let prices: Prices = { "rope": 10, "lamp": 40 };
    println(after(prices, 25, name => name == "lamp"));
}
```
```text
{ "rope": 10, "lamp": 30 }
```

**Annotations** stand in front of a parameter, a field or a function. The editor shows them.
One that doesn't exist is R001, and one that can do nothing where it stands is P004.

| | |
| --- | --- |
| `@color` | A `vec3` or `vec4` that is a color |
| `@asset("model")` | A `text` with the file of a `"model"`, `"texture"`, `"sound"`, `"prefab"` or `"material"` of the project |
| `@group("Jump")` | In Hex a group begins here. It goes on until the next one |
| `@when(jumps)` | Hex shows it only while this is so, see [behaviours](games.md#behaviours-and-components) |
| `@command("Sort lines")` | A function of an [extension](extensions.md) is in the palette of Hex by this name |
| `@primary` | The value that can stand in a literal without a name |
| `@marker(icon: person, color: 0x5AA9E6)` | Entities with this component have an icon in the viewport of Hex, see [markers](games.md#markers-and-tags) |
| `@needs(each: team)` | The checks of Hex want one of these markers in a scene for each value of the field |
| `@fixed(is_wired)` | Nothing may move an entity with this component while that is so, see [what has to stay where it is](games.md#what-has-to-stay-where-it-is) |
| `@scene(scenes.Main)` | In front of a test, which then [runs in this scene](games.md#tests-in-a-scene) |

## Ranges

**`current: int in 0 to max`** says which numbers something can have. It is a rule for
the place and no other type: what comes out of it is an `int` like any other. It
stands behind the type of a field, a variable, a parameter, a result or a value
of a union, and the type is a number, a duration, an angle, a length or frames, also
with a `?`. Not inside of another type such as `list<int>`, whose items nobody
would look at (P004). A struct with a field that has the range does that. A
range that is needed in several places can have a name, `type Percent = int in 0 to 100;`.

- **`1 to 6`** has the 6 in it, **`1..6`** hasn't, as [everywhere](evaluation.md#names-control-and-calls).
  `0..` is 0 and more, `..5` less than 5. In front of a value to begin with an open
  end needs a space, `in 0.. = 5`.
- **The ends may be worked out while the program runs**: another field, `this.max` in
  a class, a parameter that stands further in front, a variable, a call. They are worked out anew
  each time. They only ask: what changes something, waits, reaches out of the program or
  gives something else each time is T025.
- **What the check can know is T010**, also through a `const`, and in a scene or a
  prefab together with the values that aren't written there. So is `5 to 1`.
- **A variable of a function and a new struct** are looked at when they get their value.
- **What stays**, a field or a variable of a file, may be outside for a moment, as in
  `x += 5; x = min(x, 10);`. It is looked at when the function that wrote it ends or waits, and
  when a `try` around the write is done, so that its `catch` gets the mistake.
  When something changes that an end asks for, it is looked at too, if it is a field of the same
  thing or a list of it that gets or loses an item.
- **A value outside of its range is V011** at the line that wrote it, and for a value
  that a function was given it is V012 at the line that called it.
- **While nothing lies in the range**, as in `0..items.length` without an item, a field and
  a variable may have what they begin with, and nothing else.
- A `float` may miss an end by a millionth, because `0.3 - 0.1 - 0.1 - 0.1` isn't quite 0.

```hor run
struct Bar {
    max: int in 1 to 30 = 6,
    current: int in 0 to max = max,
}

func hurt(bar: Bar, by: int in 1..): Bar {
    return bar with { current: max(bar.current - by, 0) };
}

func main() {
    println(hurt(Bar { max: 3 }, 1).current);
    println(hurt(Bar { }, 100).current);
    // A 0 in its place would be T010, as the check knows it.
    println(try hurt(Bar { }, "".length).current catch (error) error.message);
    println(try (Bar { } with { current: 7 }).current catch (error) error.message);
}
```
```text
2
0
'by' of hurt is at least 1, and 0 is outside of that.
'current' goes from 0 to max, which is 6, and 7 is outside of that.
```

A range finds the mistake of whoever writes the script. What a player does is no
mistake, so an `if` takes care of that. What a range can't say stands in a [rule](evaluation.md#rules).

## Making values

- **`Item { name: "rope", price: 4 }`** makes a struct. Where one is wanted, as
  in a list with a type, `{ name: "rope" }` is enough. A name it doesn't have, a
  missing one and one that is there twice are T003.
- **`{ "a": 1, "b": 2 }`** makes a map where a map is wanted.
- **`new { a: 1 }`** makes an object without a type.
- **`[1, 2, 3]`** makes a list, **`(1, "a")`** a tuple, **`Counter(step: 5)`** an
  object of a class.
- **`table { | … | }`** makes a list of structs. The first row has the names of
  the fields. The others have as many cells as it.
- **`layer(a, b)`** puts what is written in `b` over `a`.

```hor run
struct Move { name: text, frames: int, damage: int = 10 }

let moves: list<Move> = table {
    | name    | frames |
    | "jab"   | 4      |
    | "sweep" | 9      |
};

struct Button { @primary label: text, wide: bool = false }

func main() {
    for move in moves { println(move); }
    println(Button { "Go", wide });

    let prices: map<text, int> = { "rope": 4 };
    prices["lamp"] = 9;
    println(prices);
}
```
```text
Move { name: "jab", frames: 4, damage: 10 }
Move { name: "sweep", frames: 9, damage: 10 }
Button { label: "Go", wide: true }
{ "rope": 4, "lamp": 9 }
```

What stands in a literal is worked out from top to bottom. Then the fields that
were left out get their values, in the order the struct has them, and each time
anew, so two values never share a list from there. `this` between the braces is
what it is around them, as in `Point { x: this.x }` in a function. A field with a `?` that is left out is `null`. Two that wait for
each other are R004.

`with` takes over all other fields as they are and doesn't work anything out
again. It has to know the struct: what comes out of a list or a map in a `loose`
file gets an `as` first, `(items[0] as Item) with { price: 5 }`.

## Reading and writing data

**`let save: Save = json.parse(text)`** makes a `Save` of the text. What counts is
the type that is written: of the name, the field, the parameter or the result it
goes to, or one behind `as`. The same do `json.try_parse`, `json.read_file`,
`toml.parse`, `toml.try_parse` and `csv.parse`, and `json()` of an `HttpResponse` or an
`HttpRequest`. Without a type they give maps, lists, texts and numbers.

`json.stringify` writes the same way back:

| In HIDL | In JSON |
| --- | --- |
| a struct | `{ "name": "a" }` |
| a case | `"calm"`, and with values `{ "circle": [2.5] }` |
| `list<T>`, a tuple, a vector | `[1, 2]` |
| `map<text, T>` | `{ "a": 1 }` |
| `null` in a type with `?` | `null` |
| a duration, a length, an angle, frames | `"250ms"`, `"12px"`, `"90deg"`, `"6fr"` |

- A field that isn't in the text gets its default value, one with a `?` is
  `null`, and any other is a fault. A name the struct doesn't have is ignored, so
  a file of a newer version can still be read. A [range](#ranges) counts here too.
- Everything in a CSV text is a text, so there `4` is good for an `int` and `true`
  for a `bool`. An empty cell is `null` for a type with a `?`, and the default value
  of a field that has one. The names of the fields stand in the first row.
- `2.0` is good for an `int`. Apart from that nothing is turned into something
  else: `250` is no `duration`.
- What doesn't fit is V007 with the place, `players[2].name is missing`. The
  functions with `try_` give `null` then, so their type has a `?`.
- A class, a function and a `map` with other names than texts can't be read
  (T010). A value that was read without a type doesn't become a struct later on
  (V002).

```hor run
enum Mood { calm, angry }
struct Pet { name: text, mood: Mood = Mood.calm, nap: duration = 1s, friend: Pet? }

func main() {
    let pets: list<Pet> = json.parse("[{ \"name\": \"Bo\" }, { \"name\": \"Cy\", \"nap\": \"20ms\", \"age\": 3 }]");
    println(pets[0]);
    println(json.stringify((pets[1] as Pet) with { mood: angry, friend: pets[0] }));

    let wrong: Pet? = json.try_parse("{ \"name\": 4 }");
    println(wrong);
}
```
```text
Pet { name: "Bo", mood: Mood.calm, nap: 1000ms, friend: null }
{"name":"Cy","nap":"20ms","mood":"angry","friend":{"name":"Bo","mood":"calm","nap":"1000ms","friend":null}}
null
```

```hor fails
struct Pet { name: text }

func main() {
    let pets: list<Pet> = json.parse("[{ \"name\": \"Bo\" }, { \"name\": 4 }]");
    println(pets.length);
}
```
```text
error[V007]: json.parse: [1].name should be a text and is 4
```

## Literals that depend on their place

- **Numbers.** `1` is an `int` and `1.0` a `float`. Where a `float` or an `f32`
  is wanted, `1` is one too. `1.0` is never an `int` (T009). See
  [numbers](evaluation.md#numbers).
- **Colors.** `0xff8800` is a number, and a color where a color is wanted, with
  two digits each for red, green and blue. Two more say how opaque it is.
- **Vectors.** `(1, 2)` is a tuple, and a `vec2` where one is wanted.
- **Lengths** are `12px`, `9pt`, `1.5em` and `50%`, **angles** `90deg`, **times**
  `250ms` and `1.5s`, **frames** `6fr`. Those of one kind can be added and
  compared, others not (T004). All can be multiplied and divided by a number, and
  one divided by another gives the number of times it goes into it: `3s / 500ms`
  is `6.0`. `%` gives what is left after that: `750deg % 360deg` is `30deg`. `max`, `abs`,
  `clamp`, `round` and the others that give back one of their values, or one
  between them, keep the unit of the first. A `duration` and a `dynamic` hold a
  time in milliseconds, so `1s` prints as `1000ms` there. A layout shows the number
  alone, `1000`. For seconds give it `time / 1s`.
- **Angles** and **times** always have their unit. A plain number where one is
  wanted is T010, and `n * 1deg` makes an angle of a number of degrees, `n * 1s` a
  time of a number of seconds. `turn / 1deg` is that number again. Only `sin`, `cos`
  and `tan` take a plain number too, in radians.
- A plain number that is written out counts **frames**, **pixels** or **percent**
  where they are wanted. A number that was worked out is multiplied by `1fr`, `1px`
  or `1%`, and is T010 without that.
- **Sizes** are `320x240`.
- **Motions**, for games where one presses buttons in a row: a text with the
  directions 1 to 9 as they lie on a number pad and then buttons, `"236P"`. It is
  checked where a `motion` is wanted (T005).

All of this goes for the place itself, and also for one with a `?` and for what is in a list, a map, a tuple or a
struct, however deep. The `1` in `let rows: list<list<float>> = [[1], [2]]` is a `float`, and `{ x: 1 }` is a
`Point` where a `Point?` is wanted. A `dynamic`, such as a number out of a JSON file, gets the type as well when it
comes to such a place, and what can't have it stops the program there (V002).

```hor run
let turn: angle = 45deg * 2;
let steps = turn / 15deg;
let pause: duration = 1s + 250ms;
let longest = max(pause, 2s);
let window: size = 320x240;
let place: vec2 = (3, 4);

func main() {
    println(turn);
    println(steps);
    println(750deg % 360deg);
    println(atan2(1.0, 1.0));
    println(pause);
    println(longest);
    println(window);
    println(place);
}
```
```text
90deg
6
30deg
45deg
1250ms
2000ms
vec2(320, 240)
vec2(3, 4)
```

```hor wrong
let mixed = 12fr + 1s;
```
```text
T004
```
