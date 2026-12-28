# Types, functions and collections

## Structs

Data that doesn't change. `with` makes a changed copy. A field with a value can be left out, and this value may use the fields before it.

```hor run
struct Item {
    name: text,
    price: int in 0.. = 1,
    old_price: int = price,

    is_cheap: bool => price < 5;
    func cheaper(by: int): Item => this with { price: price - by };
}

func main() {
    let lamp = Item { name: "lamp", price: 9 };
    println(lamp.cheaper(5));
    println(lamp.cheaper(5).is_cheap);
    println(lamp == Item { name: "lamp", price: 9 });
}
```
```text
Item { name: "lamp", price: 4, old_price: 9 }
true
true
```

- `is_cheap: bool => …;` is worked out each time it is read, without brackets. What needs a parameter or does something is a `func`.
- `Item { name: name }` can't be shortened to `Item { name }`: a name alone means `name: true`.
- Fields end with `,`, members with `=>` or `func` with `;` or a block.

## Enums, unions and match

```hor run
enum Mood { calm, angry }

union Shape {
    dot,
    circle(radius: float),
    box(width: float, height: float),
}

func area(shape: Shape): float => match shape {
    dot => 0,
    circle(r) => pi * r * r,
    box(w, h) when w == h => w * w,
    box(w, h) => w * h,
};

func answer(mood: Mood, name: text): text => match mood {
    calm => $"Hello, {name}",
    angry => "Out",
};

func main() {
    println(answer(calm, "Ann"));
    let shapes: list<Shape> = [Shape.dot, Shape.circle(1), Shape.box(2, 3)];
    for shape in shapes { println($"{shape} {round(area(shape))}"); }
    println(Mood.angry);
}
```
```text
Hello, Ann
Shape.dot 0
Shape.circle(1) 3
Shape.box(2, 3) 6
Mood.angry
```

- A case stands alone where its type is known: assignment, argument, comparison, arm. Elsewhere, as in `println`, write `Mood.angry`.
- A case of a union with data always has the name in front: `Shape.circle(1)`, also in a `return` or an arm. Ask for one with `match`, `is` is only for
  classes: `match shape { circle(_) => true, _ => false }`.
- `match` needs all cases or `_`. Leave `_` out for an enum, then the check names every `match` that a new case needs.
- `match` also takes numbers and text. Several cases stand in one arm: `4, 6, 9, 11 => 30,`. A block may have a result: `3 => { count += 1; "three" },`. An arm with a statement needs braces: `calm => { count += 1; },`, `_ => { throw "No price"; },`.

## Classes

An object that changes. Two variables can hold the same one.

```hor run
interface Named { func name(): text; }

open class Animal(called: text): Named {
    var steps: int = 0;

public:
    static let most_legs: int = 4;

    var mood: text = "calm";
    event moved(steps: int);

    func name(): text => called;
    open func sound(): text => "...";
    func walk(by: int) {
        steps += by;
        moved(steps);
    }
}

class Dog(called: text): Animal(called) {
public:
    var bones: int = 2;
    override func sound(): text => $"woof {base.sound()}";
}

extend Animal {
    func about(): text => $"{this.name()} says {this.sound()}";
}

func main() {
    let animals: list<Animal> = [Dog("Rex"), Animal("Somebody")];
    animals[0].moved += steps => println($"{steps} steps");
    animals[0].walk(3);
    for animal in animals {
        println(animal.about());
        if animal is Dog { println(animal.bones); }
    }
    println(Animal.most_legs);
}
```
```text
3 steps
Rex says woof ...
2
Somebody says ...
4
```

- The brackets behind the name are the constructor. Its parameters can be read in the whole class, but not assigned: copy one into a `var` if it changes.
- Members above `public:` are private.
- Prefer a `struct` and functions. Take a class for state that several parts of the program share, and `open` only where a second class needs it.

## Functions

```hor run
func damage(by: int, armor: int = 2, least: int = 1): int => max(by - armor, least);

func last<T>(items: list<T>): T? => items.length > 0 ? items[^1] : null;

func apply(values: list<int>, change: func(int): int): list<int> => values.map(change);

func ends(values: list<int>): (int, int) => (values[0], values[^1]);

func main() {
    println(damage(10, least: 9));
    println(last(["a", "b"]) ?? "none");
    println(last([4, 2]) ?? 0);
    println(apply([1, 2], n => n * n));
    let (low, high) = ends([3, 5, 9]);
    println($"{low} to {high}");
}
```
```text
9
b
2
[1, 4]
3 to 9
```

- Write the type of every parameter and result. `func` without a result returns nothing.
- Parameters with a default come last, and a call names the ones it picks.
- A comment `/// …` above a declaration is its documentation.

## Null

```hor run
struct Player { name: text, title: text? }

func shown(player: Player?): text {
    if player == null { return "nobody"; }
    $"{player.name}, {player.title ?? "no title"}"
}

func main() {
    let ann = Player { name: "Ann" };
    println(shown(ann));
    println(shown(null));
    println(ann.title?.length ?? 0);
}
```
```text
Ann, no title
nobody
0
```

Only a type with `?` can be `null`. After a test for `null`, a name, a path such as `this.target` and an item such as `slots[i]` can be used as they are until they get another value.

## Lists and maps

```hor run
struct Sale { item: text, count: int }

func main() {
    let sales: list<Sale> = [
        Sale { item: "rope", count: 3 },
        Sale { item: "lamp", count: 1 },
        Sale { item: "rope", count: 2 },
    ];
    let totals: map<text, int> = {};
    for sale in sales { totals[sale.item] = (totals[sale.item] ?? 0) + sale.count; }
    println(totals);
    println("lamp" in totals);

    var numbers = [5, 1, 4];
    numbers.push(2);
    numbers = core.list.sort(numbers);
    println($"{numbers} {numbers.sum()} {numbers[^1]} {numbers[1..3]}");
    println(numbers.filter(n => n > 1).map(n => n * 10));
    println(sales.max_by(sale => sale.count)?.item);
    for i, sale in sales { print($"{i}:{sale.item} "); }
    println(4 in numbers);
    println(core.list.equal([1, 2], [1, 2]));
}
```
```text
{ "rope": 5, "lamp": 1 }
true
[1, 2, 4, 5] 12 5 [2, 4]
[20, 40, 50]
rope
0:rope 1:lamp 2:rope true
true
```

- `for i in 0..n { }` leaves `n` out, `for i, item in items { }` counts along, `while condition { }` repeats. `break` ends a loop, `continue` goes on
  with the next turn. A range such as `0..n` stands there, in `items[1..3]` and behind `in`: `month in 1 to 12` with both ends.
- A list has `length`, `push`, `pop`, `insert(at, item)`, `remove(at)`, `clear`, `sum`, `any`, `all`, `find`, `filter`, `map`, `min_by`, `max_by`, `sort_by`.
  Everything else is in `core.list`. All of them: [lib-types.md](lib-types.md).
- `sort_by` keeps the order of equal items. To sort by two keys, sort by the second first: `rows.sort_by(r => r.name).sort_by(r => -r.points)`.
- `core.list.sort(xs)`, `xs.sort_by(…)`, `filter` and `map` return a new list. `push`, `pop`, `insert`, `remove` and `clear` change the list itself.
- A key that isn't in a map gives `null`. `ages["Ann"] = 3` adds it, `ages.remove("Ann")` takes it out.
- The keys of a map are texts: `books[$"{number}"]` for a number.
- Lists, maps and objects are shared, not copied. `items[0..]` is a copy of a list. `==` on lists only asks whether both are the same list, `core.list.equal(a, b)` compares the items.

## Text and numbers

```hor run
func main() {
    let line = " rope, 12 ";
    let cells = core.text.split(line, ",").map(cell => core.text.trim(cell));
    let price = core.text.int(cells[1]);
    println($"{core.text.pad_end(cells[0], 6)}|{core.text.pad_start($"{price}", 4)}");
    println(core.text.to_fixed(price / 7.0, 2));
    println(core.text.join(cells, " + "));
    println("op" in cells[0]);
    println($"{7 / 2} {7 % 2} {7 / 2.0} {round(3.6) as int} {clamp(12, 0, 10)}");
    println("One line\nand \"another\"");
}
```
```text
rope  |  12
1.71
rope + 12
true
3 1 3.5 4 10
One line
and "another"
```

- `int` divided by `int` is an `int`. `float` has 64 bits, `f32` has 32. An `int` or `f32` goes where a `float` is wanted, every other way needs `as`.
- A literal without a point, such as `3`, goes where any number is wanted. An `int` variable doesn't: `n as f32`.
- `turn / 1deg` is the number of degrees of an angle, `time / 1s` the seconds of a duration, both as `float`.
- A literal with a point, such as `10.0`, is a `float`, so `n / 10.0` needs `as f32` where an `f32` is wanted. `vec2(…)` and `vec3(…)` take any number.
- `sin`, `sqrt`, `min` and `max` of two values, `abs`, `floor`, `round`, `clamp`, `lerp`, `distance`, `length` and `pi` stand alone. `math.` has `exp`, `log`, `pow` and more.
- `<` and `>=` compare texts by their letters, so days and times such as `"09:30"` can be compared.
- A text ends on its line. Write `\n` in it, and join long ones with `+`.
- `core.text`, `core.list`, `core.map`, `core.color`, `core.value` and `core.format` need `core.` in front. For the other modules it can be left out:
  `core.regex` and `regex` are the same.
- Text functions are in `core.text`, not at the text. A text itself only has `length`.
