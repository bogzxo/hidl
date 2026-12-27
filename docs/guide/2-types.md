# 2. Your own types

## Structs hold data

```hor run
struct Item {
    name: text,
    price: int = 1,
}

func main() {
    let rope = Item { name: "rope" };
    let lamp = Item { name: "lamp", price: 9 };
    println(rope);
    println(lamp.price);

    let dear = lamp with { price: 12 };
    println($"{lamp.price} and {dear.price}");
}
```
```text
Item { name: "rope", price: 1 }
9
9 and 12
```

The fields of a struct have commas behind them, because they are data and not
code. A field with a value after `=` can be left out. A struct doesn't change:
`with` makes a new one that differs in what you name.

You see a pattern here that goes through the whole language: data has colons and
commas in braces, code has semicolons.

What belongs to the data can stand with it as a function:

```hor run
struct Rect {
    width: float,
    height: float,

    func area(): float => width * height;
    func grown(by: float): Rect => this with { width: width + by, height: height + by };
}

func main() {
    let room = Rect { width: 3, height: 4 };
    println(room.area());
    println(room.grown(1).area());
    println(room);
}
```
```text
12
20
Rect { width: 3, height: 4 }
```

In a function of a struct the fields stand by their names, and `this` is the
struct itself. It can't change them, it gives a new one back.

What only says something about the fields needs no brackets. Write its name, its
type and `=>`, and it is worked out each time somebody reads it:

```hor run
class Hero {
public:
    var health: int = 3;
    var most: int = 4;

    share: float => health as float / most;
    status: text => {
        if health <= 0 { return "down"; }
        return if share < 0.5 { "hurt" } else { "fine" };
    };
}

func main() {
    let hero = Hero();
    println($"{hero.share} {hero.status}");
    hero.health = 1;
    println($"{hero.share} {hero.status}");
}
```
```text
0.75 fine
0.25 hurt
```

It looks like a field from outside, but nobody can set it. Change what it is
made of. Structs, classes, behaviours and `extend` can have such members. What
does something, or needs a value in brackets, stays a `func`.

## Enums and `match`

An enum is one of a few names.

```hor run
enum Mood { calm, wary, angry }

func says(mood: Mood): text => match mood {
    calm => "Hello.",
    wary => "Who is there?",
    angry => "Out!",
};

func main() {
    println(says(Mood.wary));
    let mood: Mood = angry;
    println(says(mood));
    println(mood == Mood.angry);
}
```
```text
Who is there?
Out!
true
```

Where the type is known, the name alone is enough. `match` must name every case
or have `_` for the rest. Several cases can share an arm, `calm, wary => 1,`. If you add a case to `Mood` later, HIDL shows you each
`match` that doesn't know it yet.

A union is an enum whose cases carry something:

```hor run
union Shape {
    dot,
    circle(radius: float),
    box(width: float, height: float),
}

func area(shape: Shape): float => match shape {
    dot => 0.0,
    circle(r) => 3.0 * r * r,
    box(w, h) => w * h,
};

func main() {
    let shapes: list<Shape> = [Shape.dot, Shape.circle(2.0), Shape.box(3.0, 1.5)];
    for shape in shapes { println($"{shape} has {area(shape)}"); }
}
```
```text
Shape.dot has 0
Shape.circle(2) has 12
Shape.box(3, 1.5) has 4.5
```

`match` works with numbers and texts too, and takes a condition with `when`:

```hor run
func grade(points: int): text => match points {
    98, 99, 100 => "perfect",
    _ when points >= 50 => "passed",
    _ => "failed",
};

func main() {
    println($"{grade(99)}, {grade(60)}, {grade(10)}");
}
```
```text
perfect, passed, failed
```

## Classes hold what changes

```hor run
class Purse(owner: text) {
    var coins: int = 0;
public:
    func put(count: int) { coins += count; }
    func take(count: int): bool {
        if count > coins { return false; }
        coins -= count;
        true
    }
    func text(): text => $"{owner} has {coins} coins";
}

func main() {
    let purse = Purse("Ann");
    purse.put(5);
    println(purse.take(3));
    println(purse.take(3));
    println(purse.text());
}
```
```text
true
false
Ann has 2 coins
```

- What stands in brackets behind the name is what a new one is made with. There
  is no `new` and no constructor to write.
- Members are private until `public:`.
- Two names can mean the same instance. If one changes it, the other sees it. A
  struct behaves like a number instead: another name is another value.

What belongs to the class itself and not to each object has `static` in front:

```hor run
class Purse(coins: int) {
public:
    static let most: int = 100;

    static func full(): Purse => Purse(most);
    func text(): text => $"{coins} of {most} coins";
}

func main() {
    println(Purse.most);
    println(Purse.full().text());
}
```
```text
100
100 of 100 coins
```

From outside you write the name of the class in front of it, `Purse.full()`. A
static function has no object, so it knows nothing of `coins`. A `static var` is
there once for all objects, for example to count them.

An interface says what several classes can do:

```hor run
interface Greets { func greet(): text; }

class Dog(name: text): Greets {
public:
    func greet(): text => $"Woof, I am {name}.";
}

class Robot: Greets {
public:
    func greet(): text => "Beep.";
}

func main() {
    let friends: list<Greets> = [Dog("Rex"), Robot()];
    for friend in friends { println(friend.greet()); }
}
```
```text
Woof, I am Rex.
Beep.
```

When classes have more in common than that, one can build on another:

```hor run
open class Animal(name: text) {
public:
    open func sound(): text => "...";
    func greet(): text => $"{name} says {sound()}";
}

class Dog(name: text): Animal(name) {
public:
    override func sound(): text => "woof";
}

func main() {
    let all: list<Animal> = [Animal("Somebody"), Dog("Rex")];
    for one in all { println(one.greet()); }
}
```
```text
Somebody says ...
Rex says woof
```

- `open` in front of a class lets others build on it. In front of a function it
  lets them replace it, and theirs says `override`.
- `if one is Dog { … }` asks what it is, and in the braces `one` has everything a
  `Dog` has.
- `base.sound()` in a function of `Dog` is what `Animal` said.
- `abstract` is `open` without a body. Every class that builds on it writes its
  own.

In games you need this seldom. There you put several behaviours on one entity
instead, which [chapter 4](4-game-2d.md) shows.

## Nothing is only where you allow it

A value can be `null` only if its type has a `?`.

```hor run
struct Player { name: text, title: text? }

func shown(player: Player?): text {
    if player == null { return "nobody"; }
    player.name + ", " + (player.title ?? "without a title")
}

func main() {
    println(shown(Player { name: "Ann", title: "Queen" }));
    println(shown(Player { name: "Bob" }));
    println(shown(null));
    let nobody: Player? = null;
    println(nobody?.name ?? "?");
}
```
```text
Ann, Queen
Bob, without a title
nobody
?
```

After the check for `null` the value is safe to use. `?.` gives `null` instead
of a mistake if there is nothing in front of it, and `??` says what to take then.
A program doesn't start before each of these places asks. That goes for a map as
well, because `ages["Zed"]` may not be there.

## A name for a type

A long type that stands in many places can have a name of its own, and so can a
number with the values it may have:

```hor run
type Ages = map<text, int>;
type Percent = int in 0 to 100;

func oldest(ages: Ages): text {
    var found = "nobody";
    for name, age in ages {
        if age > (ages[found] ?? 0) { found = name; }
    }
    found
}

func battery(charge: Percent): text => charge < 20 ? "low" : "fine";

func main() {
    println(oldest({ "Ann": 31, "Bob": 27 }));
    println(battery(15));
}
```
```text
Ann
low
```

It is only another name. An `Ages` is a `map<text, int>`, so the map in `main` fits. A
`battery(120)` is a mistake before the program starts.

## What has to be so

Every script counts on something: a price is more than nothing, and a locked box has a key. Write
that down as a rule, and HIDL looks at it while you try the script. A rule finds the
mistake of whoever writes the script, and an `if` handles what the player does.

```hor run
class Purse {
public:
    var gold: int in 0.. = 10;
    var is_locked: bool = false;
    var has_key: bool = false;
    invariant this.has_key when this.is_locked;

    func pay(price: int): int
        requires price > 0
        ensures this.gold == old(this.gold) - result
    {
        if price > this.gold { return 0; }
        this.gold -= price;
        return price;
    }
    func lock() { this.is_locked = true; }
}

func main() {
    let purse = Purse();
    println($"{purse.pay(3)} {purse.pay(30)}");
    try { purse.pay(-5); } catch (error) { println(error.message); }
    try { purse.lock(); } catch (error) { println(error.message); }
}
```
```text
3 0
pay requires `price > 0`, and that isn't so
  left:  -5
  right: 0
Purse has the invariant `this.has_key` when `this.is_locked`, and that isn't so
```

- `in 0..` behind the type of a number says which ones it can be. `in 1 to 6` has the 6 in it, and
  another field can be an end, `in 0 to this.max`.
- `requires` stands in front of the body and says what whoever calls the function has to see to. The
  message shows the line of that call. Somebody who can't afford the rope makes no mistake, so
  that is an `if`.
- `ensures` is what is so when the function is done. `result` is what it gives, and `old(…)`
  what something was before.
- `invariant` stands beside the fields and is so at any time. A function may change several of
  them one after another, because it is looked at when that function is done.
- `when` says where a rule counts.

A published game leaves the rules out, so nothing in them may change anything. For one line in the
middle of a function there is `assert`, which [the part about tests](3-time-and-files.md#tests) shows. [The
specification](../spec/v1/evaluation.md#rules) has every detail.

## Vectors

Games are full of places and directions, so vectors are part of the language.

```hor run
func main() {
    let place = vec2(3.0, 4.0);
    let step = vec2(1.0, 0.0);
    println(place + step * 2.0);
    println(place.x);
    println(vec3(1.0, 2.0, 3.0).zy);

    var at = place;
    at.x += 1.0;
    at.y = 0.0;
    println($"{at}, and place is still {place}");
}
```
```text
vec2(5, 4)
3
vec2(3, 2)
vec2(4, 0), and place is still vec2(3, 4)
```

A vector is a value like a number: `at` has one of its own, and changing it leaves
`place` alone. In a game `me.position.x += 1.0` moves the entity.

Next: [time, tasks and many files](3-time-and-files.md).
