# 2. Types and contracts

## Structs and computed properties

A `struct` is an immutable value type. Fields end with `,` (data syntax); optional defaults follow `=`. `with { ... }` produces a modified copy.

```hor run
struct Item {
    name: text,
    price: int = 1,
}

func main() {
    let a = Item { name: "item_a" };
    let b = Item { name: "item_b", price: 9 };
    println(a);
    println(b.price);

    let updated = b with { price: 12 };
    println($"{b.price} {updated.price}");
}
```
```text
Item { name: "item_a", price: 1 }
9
9 12
```

Structs support methods (`func`); fields are directly in scope, and `this` refers to the struct value:

```hor run
struct Rect {
    width: float,
    height: float,

    func area(): float => width * height;
    func grown(by: float): Rect => this with { width: width + by, height: height + by };
}

func main() {
    let rect = Rect { width: 3, height: 4 };
    println(rect.area());
    println(rect.grown(1).area());
    println(rect);
}
```
```text
12
20
Rect { width: 3, height: 4 }
```

Computed properties (`name: Type => expr;`) are read-only and evaluate on each access. Structs, classes, behaviours, and `extend` blocks support them.

```hor run
class Meter {
public:
    var value: int = 3;
    var limit: int = 4;

    ratio: float => value as float / limit;
    status: text => {
        if value <= 0 { return "empty"; }
        return ratio < 0.5 ? "low" : "ok";
    };
}

func main() {
    let meter = Meter();
    println($"{meter.ratio} {meter.status}");
    meter.value = 1;
    println($"{meter.ratio} {meter.status}");
}
```
```text
0.75 ok
0.25 low
```

## Enums, unions, and `match`

An `enum` defines a closed set of variants. Variant names omit the enum prefix when the target type is known. `match` must be exhaustive (all variants or `_`); multiple variants can share an arm (`calm, wary => ...`).

```hor run
enum State { idle, alert, active }

func label(state: State): text => match state {
    idle => "idle",
    alert => "alert",
    active => "active",
};

func main() {
    println(label(State.alert));
    let state: State = active;
    println(label(state));
    println(state == State.active);
}
```
```text
alert
active
true
```

A `union` is a tagged union whose variants carry typed payloads:

```hor run
union Shape {
    point,
    circle(radius: float),
    rect(width: float, height: float),
}

func area(shape: Shape): float => match shape {
    point => 0,
    circle(r) => 3 * r * r,
    rect(w, h) => w * h,
};

func main() {
    let shapes: list<Shape> = [Shape.point, Shape.circle(2), Shape.rect(3, 1.5)];
    for shape in shapes { println($"{shape}: {area(shape)}"); }
}
```
```text
Shape.point: 0
Shape.circle(2): 12
Shape.rect(3, 1.5): 4.5
```

`match` also matches numbers and strings and supports `when` guards:

```hor run
func grade(points: int): text => match points {
    98, 99, 100 => "perfect",
    _ when points >= 50 => "pass",
    _ => "fail",
};

func main() {
    println($"{grade(99)}, {grade(60)}, {grade(10)}");
}
```
```text
perfect, pass, fail
```

## Classes, interfaces, and inheritance

A `class` is a mutable reference type. Constructor parameters follow the class name (no `new` keyword). Members are private until `public:`.

```hor run
class Account(owner: text) {
    var balance: int = 0;
public:
    func deposit(amount: int) { balance += amount; }
    func withdraw(amount: int): bool {
        if amount > balance { return false; }
        balance -= amount;
        true
    }
    func summary(): text => $"{owner}: {balance}";
}

func main() {
    let acc = Account("Ann");
    acc.deposit(5);
    println(acc.withdraw(3));
    println(acc.withdraw(3));
    println(acc.summary());
}
```
```text
true
false
Ann: 2
```

- Two variables referencing the same class instance observe each other's mutations. Structs copy by value.
- `static` members (`static let`, `static var`, `static func`) belong to the class and have no instance (`this`) or constructor parameters:

```hor run
class Wallet(balance: int) {
public:
    static let max_balance: int = 100;

    static func full(): Wallet => Wallet(max_balance);
    func summary(): text => $"{balance}/{max_balance}";
}

func main() {
    println(Wallet.max_balance);
    println(Wallet.full().summary());
}
```
```text
100
100/100
```

An `interface` defines a method contract implemented by classes:

```hor run
interface Named { func describe(): text; }

class Service(name: text): Named {
public:
    func describe(): text => $"service:{name}";
}

class Worker: Named {
public:
    func describe(): text => "worker";
}

func main() {
    let items: list<Named> = [Service("auth"), Worker()];
    for item in items { println(item.describe()); }
}
```
```text
service:auth
worker
```

Inheritance requires `open` on the base class and overridable methods, and `override` on subclasses. `abstract` marks a base method without a body.

```hor run
open class Animal(name: text) {
public:
    open func sound(): text => "...";
    func describe(): text => $"{name}: {sound()}";
}

class Dog(name: text): Animal(name) {
public:
    override func sound(): text => "bark";
}

func main() {
    let animals: list<Animal> = [Animal("generic"), Dog("Rex")];
    for animal in animals { println(animal.describe()); }
}
```
```text
generic: ...
Rex: bark
```

- `if animal is Dog { ... }` narrows `animal` to `Dog` inside the branch.
- `base.sound()` invokes the base class implementation.
- Games prefer composition via behaviours on entities; see [4. A small 2D game](4-game-2d.md).

## Null safety

Only nullable types (`T?`) may hold `null`. Dereferencing a `T?` without a null check is a compile-time error (`T016`), including map lookups (`map[key]` has type `T?`).

```hor run
struct User { name: text, title: text? }

func format_user(user: User?): text {
    if user == null { return "none"; }
    user.name + ", " + (user.title ?? "untitled")
}

func main() {
    println(format_user(User { name: "Ann", title: "Lead" }));
    println(format_user(User { name: "Bob" }));
    println(format_user(null));
    let missing: User? = null;
    println(missing?.name ?? "?");
}
```
```text
Ann, Lead
Bob, untitled
none
?
```

- Flow narrowing makes `user` non-null after `if user == null { return ...; }` or inside `if user != null { ... }`.
- `?.` short-circuits to `null` when its receiver is `null`.
- `??` evaluates its right operand only when the left operand is `null`.

## Type aliases

`type Name = Underlying;` creates a transparent alias, optionally with a numeric range constraint.

```hor run
type Scores = map<text, int>;
type Percent = int in 0 to 100;

func highest(scores: Scores): text {
    var best = "none";
    for name, value in scores {
        if value > (scores[best] ?? 0) { best = name; }
    }
    best
}

func level(charge: Percent): text => charge < 20 ? "low" : "ok";

func main() {
    println(highest({ "Ann": 31, "Bob": 27 }));
    println(level(15));
}
```
```text
Ann
low
```

Aliases are interchangeable with their underlying type (`Scores` accepts any `map<text, int>`). Passing an out-of-range literal such as `level(120)` fails at compile time (`T010`).

## Contracts

`in`, `requires`, `ensures`, and `invariant` enforce programmer invariants. Use `if` for user input or I/O validation.

```hor run
class Account {
public:
    var balance: int in 0.. = 10;
    var locked: bool = false;
    var has_key: bool = false;
    invariant this.has_key when this.locked;

    func pay(price: int): int
        requires price > 0
        ensures this.balance == old(this.balance) - result
    {
        if price > this.balance { return 0; }
        this.balance -= price;
        return price;
    }
    func lock() { this.locked = true; }
}

func main() {
    let acc = Account();
    println($"{acc.pay(3)} {acc.pay(30)}");
    try { acc.pay(-5); } catch (error) { println(error.message); }
    try { acc.lock(); } catch (error) { println(error.message); }
}
```
```text
3 0
pay requires `price > 0`, but it is false
  left:  -5
  right: 0
Account has the invariant `this.has_key` when `this.locked`, but it is false
```

| Contract | Behavior |
|---|---|
| `in 0..`, `in 1 to 6`, `in 0 to this.max` | Numeric range constraint on a field, parameter, or alias. |
| `requires cond` | Precondition checked before the function body; failure blames the call site. |
| `ensures cond` | Postcondition checked on return; `result` is the return value, `old(expr)` is its pre-call value. |
| `invariant cond` | Type invariant checked on construction and when mutating methods exit. |
| `when guard` | Restricts a `requires`, `ensures`, or `invariant` check to when `guard` is `true`. |

- Contracts can't have side effects (`T025`).
- Published games strip contracts except non-null `requires` (without `when`) and invariants/ranges on deserialized external data. Standalone `hidl build` executables keep them.
- For inline checks, use `assert`; see [Tests](3-time-and-files.md#tests) and the [contract specification](../spec/v1/evaluation.md#rules).

## Vectors

`vec2`, `vec3`, and `vec4` are 32-bit float value types supporting componentwise arithmetic and swizzling (`.zy`).

```hor run
func main() {
    let pos = vec2(3, 4);
    let step = vec2(1, 0);
    println(pos + step * 2);
    println(pos.x);
    println(vec3(1, 2, 3).zy);

    var copy = pos;
    copy.x += 1;
    copy.y = 0;
    println($"{copy} / {pos}");
}
```
```text
vec2(5, 4)
3
vec2(3, 2)
vec2(4, 0) / vec2(3, 4)
```

Mutating a component (`copy.x += 1`, `me.position.x += 1.0`) writes a modified vector back to the variable without affecting copies.

Next: [3. Concurrency, errors, projects, and tests](3-time-and-files.md).
