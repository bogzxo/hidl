# Types, functions and collections

## Structs

Immutable value types copied with `with`. Fields with defaults can be omitted, and defaults may reference earlier fields.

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

- Computed properties (`is_cheap: bool => …;`) evaluate on read without parentheses.
- Use `func` for members that take arguments or perform side effects.
- Struct literals have no shorthand (`Item { name }` means `name: true`, so write `Item { name: name }`).
- Fields end with `,`, while `=>` properties and `func` declarations end with `;` or a block.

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

- Bare enum cases work wherever the target type is known (assignments, arguments, comparisons, match arms), and require `Enum.case` elsewhere such as in `println`.
- Union payload constructors always require the type prefix (`Shape.circle(1)`), including in `return` and match arms.
- Inspect union variants with `match` (`match shape { circle(_) => true, _ => false }`), because `is` applies to classes only.
- `match` must cover every variant or include `_` (omit `_` on enums so new cases surface as compiler errors).
- `match` also accepts numbers and text, multi-pattern arms such as `4, 6, 9, 11 => 30,`, value blocks such as `3 => { count += 1; "three" },`, and braced statement arms such as `calm => { count += 1; },` or `_ => { throw "No price"; },`.

## Classes

Mutable reference types where multiple variables can alias the same instance.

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

- Primary constructor parameters in parentheses are readable throughout the class body but immutable (copy into a `var` field to mutate).
- Members declared above `public:` are private.
- Prefer `struct` and standalone functions unless shared mutable state requires a class, and mark a class `open` only when subclassing is needed.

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

- Annotate every parameter and return type (`func` with no return type returns nothing).
- Defaulted parameters must come last, and callers pass chosen optional arguments by name.
- `///` comments above declarations attach doc comments.

## Null safety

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

- Only nullable types (`T?`) can hold `null`.
- Null checks narrow locals, paths like `this.target`, and indexed elements like `slots[i]` until reassigned.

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

- Loops use `for i in 0..n` (exclusive), `for i, item in items`, and `while cond`, with `break` and `continue`.
- Ranges work in loops, slices like `items[1..3]`, and inclusive membership checks like `month in 1 to 12`.
- List methods are `length`, `push`, `pop`, `insert(at, item)`, `remove(at)`, `clear`, `sum`, `any`, `all`, `find`, `filter`, `map`, `min_by`, `max_by`, and `sort_by` (full list in [lib-types.md](lib-types.md), everything else in `core.list`).
- `sort_by` is stable, so multi-key sorting applies the secondary key first (`rows.sort_by(r => r.name).sort_by(r => -r.points)`).
- `core.list.sort`, `sort_by`, `filter`, and `map` return new lists, whereas `push`, `pop`, `insert`, `remove`, and `clear` mutate in place.
- Missing map keys return `null`, assignment inserts (`ages["Ann"] = 3`), and `ages.remove("Ann")` deletes.
- Map keys must be `text` (convert numbers with `$"{number}"`).
- Lists, maps, and objects are reference-shared (shallow-copy a list with `items[0..]`).
- `==` on two list variables checks identity, not element equality (use `core.list.equal(a, b)`).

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

- Integer division (`int / int`) truncates to `int`.
- `float` is 64-bit and `f32` is 32-bit, with implicit widening from `int` or `f32` to `float` only (all other conversions require `as`).
- Integer literals fit any numeric type, while `int` variables require `n as f32` for `f32` targets.
- Decimal literals such as `10.0` have type `float` and need `as f32` for `f32` targets, though `vec2(…)` and `vec3(…)` accept any numeric type.
- Convert unit values to `float` by dividing by their unit (`turn / 1deg`, `time / 1s`).
- `sin`, `sqrt`, two-argument `min`/`max`, `abs`, `floor`, `round`, `clamp`, `lerp`, `distance`, `length`, and `pi` are globals (`exp`, `log`, `pow`, and others live under `math.`).
- `<` and `>=` compare `text` lexicographically (works for ISO dates and `"09:30"` times).
- Text literals are single-line (use `\n` for newlines and `+` to join lines).
- `core.text`, `core.list`, `core.map`, `core.color`, `core.value`, and `core.format` require the `core.` prefix (other stdlib modules such as `regex` do not).
- Text values expose only `.length` directly (all other text operations live in `core.text`).
