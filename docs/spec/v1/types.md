# Files, names, types and making values

## Files and names

File headers appear in fixed order: `loose;`, `namespace Name;`, then imports (`using` or `import`). Declarations follow; standalone scripts may also contain top-level statements.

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

- **Project files:** files belong to their declared `namespace`, or the project's default namespace if omitted.
- Files in the same namespace see each other's non-private declarations automatically.
- `using Shop.Goods;` imports all visible names from that namespace.
- `using Shop.Goods.{Item, total};` imports only the listed names.
- Qualified paths (`Shop.Goods.total(...)`) work without `using`.
- **Standalone scripts:** import sibling files relative to the importing file via `import { Item } from "goods.hor";`.
- **Visibility:** `public` is accessible everywhere (default at file scope), `internal` within the package, and `private` within the current file only.
- **Name lookup order:** innermost to outermost block, enclosing class, current file, current namespace, explicit `using` imports, wildcard `using` imports, then built-ins.
- Inner blocks may shadow outer names.
- Duplicate declarations in the same scope report `R003`, and ambiguous equally near names report `R001`.
- **Initialization order:** functions and types are order-independent.
- File-level `let` bindings evaluate top to bottom at startup, with dependencies evaluated before dependents.
- Reading an uninitialized file-level binding reports `R004`.
- `partial class` splits one class across multiple files in the same namespace.
- Every `partial class` part must declare `partial` with an identical header.

## Files with data

Data files hold declarative configuration without executable code: a leading kind keyword followed by one `{ ... }` block.

```hor file=keys.hor
// The keys of the terminal.
keys {
    new_tab: "Ctrl+Shift+T",
    "a name with spaces": [1, 2.5, 90deg],
    color: (0.1, 0.5, 0.5, 1),
    inner: { shown: true, base: null },
}
```

- Allowed values: `null`, `true`, `false`, numbers with or without units, strings, bare identifiers (such as `ranged` or `prefabs.coin`), vectors, lists, and blocks.
- Expressions and calls aren't allowed (`P004`), so tools can parse data files without compiling code.
- Each key may appear only once within a block, and non-identifier keys require quotes.
- Semantics of the kind keyword and entries are defined by the consuming tool.
- Scripts can't import data files directly.

## Typing modes

Configured via `typing` in `project.hor` or `--typing` on the command line (default `checked` for both projects and standalone scripts):

| Rule | `loose` | `checked` | `strict` |
| --- | --- | --- | --- |
| Type mismatch or invalid operation | Error | Error | Error |
| Unknown parameter, return, or variable type | Allowed | Warning `T014` | Error `T014` |
| Missing member on known class, struct, or interface | Error | Error | Error |
| Explicit `dynamic` annotation | Allowed | Allowed | Allowed |
| Unguarded nullable value (`T?`) | Error `T016` | Error `T016` | Error `T016` |
| Anonymous `new { a: 1 }` where a struct applies | Allowed | Allowed | Error `T015` |

- A file starting with `loose;` opts into `loose` mode.
- In a project, a `loose;` file's namespace must appear in `allow_loose` in `project.hor`.
- Variable types infer from initializers, expression-bodied and tail-expression functions infer return types, and lambda parameters infer from call context.
- Function parameters always require explicit types.
- An unannotated `var` initialized to `null` accepts any value (`dynamic`).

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

- **`dynamic`:** type-checked at run time on every operation and when entering a statically typed position, with no implicit conversion.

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

- **`T?` (nullable):** holds `T` or `null`, and using `T?` where `T` is required reports `T016` in all modes.
- A `dynamic` value passed where `T` is required is checked only at run time.
- Flow narrowing after `!= null`, in the `else` branch of `if x == null { ... } else { ... }`, or after an early exit on `== null` narrows identifiers, member paths such as `this.target`, and indexed expressions such as `slots[i]` until reassigned or the key changes.
- Map lookup `scores["Ann"]` on `map<text, T>` returns `T?`.
- Narrow map lookups with `if key in scores` or `scores[key] = v` until an entry is removed, or coalesce with `??`.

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

- **`value as T`:** converts between numeric types or asserts the runtime type of a `dynamic` value (`V002` on mismatch).

## The types

| Type | Description |
| --- | --- |
| `int` | 64-bit signed integer |
| `float`, `f64` | 64-bit IEEE 754 float |
| `f32` | 32-bit IEEE 754 float (used by the engine) |
| `bool`, `text` | Boolean and UTF-8 string |
| `list<T>`, `map<text, T>` | Mutable reference collections |
| `(A, B)` | Tuple of two or more values |
| `vec2`, `vec3`, `vec4`, `quat`, `mat4` | `f32` math value types |
| `color`, `size`, `length`, `angle`, `duration`, `frames`, `percent`, `motion` | Unit and domain types; see [Literals that depend on their place](#literals-that-depend-on-their-place) |
| `func(A, B): R` | Function value type |
| `Task<T>`, `Task` | Handle from `async func` or `thread func`; see [Waiting and faults](evaluation.md#waiting-and-faults) |
| `Buffer<T>` | Contiguous movable numeric buffer (`int`, `f32`, `float`, `u8`) |
| `frozen T` | Deeply immutable list or object |
| `T?` | Nullable type (`T` or `null`) |
| `dynamic` | Dynamically typed value |
| `Entity`, `CharacterBody2D`, `Hit3D`, ... | Engine types in [games](games.md) |

- Each unit belongs to a distinct type: `duration` in `ms` or `s` is incompatible with `frames` in `fr`.
- Map keys must be `text`, and any other key type reports `T010`.
- Wrong generic arity reports `T010`.
- Unparameterized `list` and `map` hold `dynamic`.

## Declarations

### Structs

- A `struct` is an immutable value type.
- `with` constructs a modified copy of a struct.
- Fields with `=` defaults may be omitted at construction and may reference other fields.
- Trailing `...` allows extra fields in struct values.
- Structs support plain methods, `thread func` methods, and computed properties.
- Inside struct methods, fields and methods are directly in scope and `this` is the struct value.
- All struct members are public (`public:`, `private:`, `open`, `override`, and `extend` are disallowed, `P004`).
- Field and method names can't collide (`R003`).
- Field defaults can't call struct methods (`T010`).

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

### Functions

- Named functions, class methods, `extend` methods, and `thread func` declarations support default parameter values (`param: T = expr`).
- No required parameter may follow an optional parameter.
- Lambdas, events, handlers, and interface methods can't declare defaults, and function literals can't appear inside parameter or struct field defaults (`T010`).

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

### Classes, interfaces, and `extend`

A `class` is a mutable reference type. Primary constructor parameters appear after the class name and are in scope throughout the body; members end with `;`.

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

- Visibility sections (`public:`, `internal:`, `private:`) apply to following members.
- Class members default to `private`, accessible to the class itself—including other instances of the same class—and inaccessible to subclasses and external callers (`R002`).
- Behaviour members default to `public`.
- Fields initialize top to bottom.
- Calling a method during field initialization that reads a later uninitialized field fails with `V002`.
- `event` holds an ordered handler list where `+=` subscribes and `-=` removes the last matching handler.
- Mutations to an `event` handler list during dispatch take effect on the next emission.
- `interface` declares abstract methods and read-only properties (`name: text;`), satisfied by fields or computed properties on implementing classes.
- An `interface` is a type usable for every class that implements it.
- Calls through an interface match named arguments by the interface's parameter names.
- `extend ClassName { ... }` adds methods and computed properties to a project class, requiring explicit `this.` for members.
- Inside class methods, `this` is the receiver and `count` is equivalent to `this.count`.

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

### Inheritance

A class lists its base class constructor call after `:`, followed by interfaces. A subclass inherits its base class's members and can be used wherever the base class is expected.

- Only `open` or `abstract` classes can be subclassed.
- Only `open`, `abstract`, or `override` methods can be overridden.
- Overrides must declare `override` with matching parameter and return types.
- Overrides inherit base parameter defaults and can't declare their own.
- Omitting primitive types on an override inherits the base type.
- Duplicate non-override member names report `T010`.
- `base.method()` and `base.prop` invoke base implementations.
- Fields can't be accessed via `base.`.
- `abstract class` can't be instantiated and may declare bodyless `abstract func` methods that concrete subclasses must implement.
- Base initialization completes (using base methods) before subclass fields and overrides run.
- Base constructor parameters and `private` members aren't accessible in subclasses.
- `x is Dog` tests runtime type and is `false` for `null`.
- `x is Dog` narrows `let` bindings, parameters, and `for` variables (not `var` bindings) inside `if`, after `&&`, and after guarding `return`.
- `x as Dog` performs a checked downcast (`V002` on failure).
- Generic collections are invariant (`list<Dog>` isn't assignable to `list<Animal>`).
- Behaviours don't support inheritance (compose multiple behaviours on an entity instead).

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

### Computed properties

Computed properties (`name[: Type] => expr;` or `=> { ... };`) evaluate on each read and are supported on structs, classes, behaviours, and `extend`.

- Accessed without `()`, read-only (`T010` on assignment), and re-evaluated on every read without caching.
- Excluded from printing, equality, `json.stringify`, and struct construction (`T003`).
- Support `open` and `override`.
- A `func` and a computed property can't override or replace each other, including for interfaces (`T010`).
- Computed properties can't contain `await` (`T010`).
- Struct field defaults can't read computed properties (`T010`).
- Explicit types are checked like return types.
- Untyped computed properties in a class have type `dynamic`.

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

### Static members

`static` marks a `func`, `let`, `var`, or `const` on a class or behaviour as type-level (`T010` elsewhere).

- Accessed via `TypeName.member`, or unqualified inside the declaring class.
- Inaccessible on instances (`T010`) and accessed in subclasses by qualifying the declaring class.
- Static methods and initializers have no `this`, instance members, `me`, or `world` (`R001`).
- One per program, initialized at startup where the class appears in file order like file-level `let`s (`R004` if read early).
- Static `var`s on behaviours persist across scene changes and are disallowed in `thread func` (`C004`).
- Visibility follows enclosing rules (`private` by default in classes, `public` in behaviours).
- Static members can't be `open` or `override` (`T010`).
- Static methods don't inherit class type parameters and declare their own instead.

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

### Enums and unions

- An `enum` declares named variants, and a `union` declares tagged variants with typed payloads.
- Bare variant names work when the expected type is known (`match` arms, `==`, typed lists, and `map<text, Mood>` values).
- Using a bare variant name without expected type context reports `T010`.
- `match` must be exhaustive or include `_` (`T006`).
- Guarded arms with `when` don't satisfy exhaustiveness on their own.

```hor run
enum Mood { calm, angry }

union Shape { circle(r: float), box(w: float, h: float), nothing }

func area(shape: Shape): float => match shape {
    circle(r) => 3 * r * r,
    box(w, h) when w == h => w * w,
    box(w, h) => w * h,
    nothing => 0,
};

func main() {
    let mood: Mood = angry;
    println(mood);
    println(area(Shape.circle(2)));
    println(Shape.box(2, 3));
    println(match mood { calm => "good", angry => "run" });
}
```
```text
Mood.angry
12
Shape.box(2, 3)
run
```

### Generics

- Functions, structs, classes, and unions support type parameters (`T: Interface` constrains to an interface).
- Call sites infer type arguments automatically and never write `<...>`.
- Generic instantiations are checked at boundaries (`Box<int>`, `Task<int>`, `func(int): int`).
- Inside a generic body, `T` behaves like `dynamic`.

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

### Type aliases

- Top-level `type Alias = Target;` defines a transparent alias, identical to `Target` everywhere including diagnostics.
- Type aliases are disallowed inside functions or classes (`P004`).
- Aliases may carry a [range](#ranges) such as `type Percent = int in 0 to 100;`.
- Ranged aliases can't add a second range or appear inside generic arguments like `list<Percent>` (`T010`).
- Aliases are valid only in type positions—not in struct or class construction, enum qualification, inheritance, or `extend` (`T010`).
- A public alias may refer to a private underlying type.
- Cyclic aliases report `R004`.
- Generic aliases aren't supported (`P004`).
- `type` is contextual and usable as an identifier elsewhere.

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

### Annotations

Annotations stand before a parameter, field, or function. Unknown annotations report `R001`; misplaced annotations report `P004`.

| Annotation | Target and purpose |
| --- | --- |
| `@color` | Marks a `vec3` or `vec4` as a color |
| `@asset("model")` | Validates a `text` project path (`"model"`, `"texture"`, `"sound"`, `"prefab"`, `"material"`) |
| `@group("Jump")` | Starts an Inspector parameter group in Hex until the next `@group` |
| `@when(jumps)` | Conditionally shows a parameter in Hex; see [Behaviours and components](games.md#behaviours-and-components) |
| `@command("Sort lines")` | Registers a Hex [extension](extensions.md) command |
| `@primary` | Marks the positional field in a struct literal |
| `@marker(icon: person, color: 0x5AA9E6)` | Displays an editor viewport icon; see [Markers and tags](games.md#markers-and-tags) |
| `@needs(each: team)` | Warns (`W011`) if a scene lacks a marker for each variant |
| `@fixed(is_wired)` | Flags movement of static entities (`T024`); see [What has to stay where it is](games.md#what-has-to-stay-where-it-is) |
| `@scene(scenes.Main)` | Runs a test inside a scene; see [Tests in a scene](games.md#tests-in-a-scene) |

## Ranges

`name: int in 0 to max` constrains values stored in a field, variable, parameter, return value, or union payload without creating a distinct type.

- Supported types: numbers, `duration`, `angle`, `length`, `frames`, and nullable variants (`?`).
- Ranges are disallowed inside generic type arguments like `list<int>` (`P004`).
- Wrap a ranged field in a struct for ranged collection elements, or reuse a range with a `type` alias.
- `1 to 6` is inclusive, `1..6` is half-open, and `0..` and `..5` are one-sided (put a space before `=`: `in 0.. = 5`).
- Dynamic bounds such as sibling fields, `this.max`, earlier parameters, variables, or calls evaluate on every check and must be pure (`T025`).
- Compile-time out-of-range values (including `const`, scene/prefab defaults, and inverted ranges like `5 to 1`) report `T010`.
- Local variables and struct literals check immediately on assignment or construction.
- Fields and file variables may temporarily exceed bounds during a function or method.
- They are checked when the writing function exits, before `await`, at the end of an enclosing `try`, and whenever a referenced sibling field or list length changes.
- Runtime violations throw `V011` at the write site, or `V012` at the call site for parameters.
- When a dynamic range is currently empty (`0..items.length` with empty `items`), fields and variables may retain only their initial value.
- Floating-point bounds allow a `1e-6` tolerance.
- For constraints beyond single numeric bounds, use [Rules](evaluation.md#rules).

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
'by' of hurt must be at least 1, found 0.
'current' must be from 0 to max, which is 6, found 7.
```

## Making values

- `Item { name: "rope", price: 4 }` constructs a struct, and `{ name: "rope" }` suffices when the expected type is known.
- Unknown, duplicate, or missing required struct fields report `T003`.
- `{ "a": 1, "b": 2 }` constructs a map when a map is expected.
- `new { a: 1 }` constructs an untyped object.
- `[1, 2, 3]` constructs a list, `(1, "a")` a tuple, and `Counter(step: 5)` a class instance.
- `table { | ... | }` constructs a `list<Struct>` using the header row as field names (every data row must match header width).
- `layer(a, b)` overlays fields of `b` onto `a`.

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

- Literal fields evaluate top to bottom.
- Omitted defaults then evaluate fresh in struct declaration order so default lists aren't shared.
- Inside a struct literal, `this` refers to the enclosing receiver (`Point { x: this.x }`).
- Omitted nullable (`?`) fields default to `null`.
- Cyclic field defaults report `R004`.
- `with` copies unmodified fields without re-evaluating defaults.
- `with` requires a statically known struct type (cast dynamic values first, as in `(items[0] as Item) with { price: 5 }`).

## Reading and writing data

`json.parse`, `json.try_parse`, `json.read_file`, `toml.parse`, `toml.try_parse`, `csv.parse`, and `HttpResponse`/`HttpRequest` `.json()` deserialize into the target type annotation (binding, field, parameter, return, or `as`). Without a target type, they return untyped maps, lists, strings, and numbers.

`json.stringify` serializes symmetrically:

| HIDL | JSON |
| --- | --- |
| Struct | `{ "name": "a" }` |
| Enum / union variant | `"calm"` / `{ "circle": [2.5] }` |
| `list<T>`, tuple, vector | `[1, 2]` |
| `map<text, T>` | `{ "a": 1 }` |
| `null` in `T?` | `null` |
| `duration`, `length`, `angle`, `frames` | `"250ms"`, `"12px"`, `"90deg"`, `"6fr"` |

- Missing fields use struct defaults or `null` for `T?`.
- Missing required fields fail.
- Unknown fields are ignored for forward compatibility.
- [Ranges](#ranges) are enforced during deserialization.
- CSV reads field names from the first row and coerces string cells to `int`, `float`, or `bool` according to the struct.
- Empty CSV cells become `null` for `T?` or the field's default value.
- Integral floats like `2.0` convert to `int`, and no other implicit conversion occurs (bare `250` isn't a `duration`).
- Schema or parse failures throw `V007` with the failing path, such as `players[2].name is missing`.
- `try_*` functions return `null` instead of throwing and require a `T?` target.
- Classes, functions, and non-`text`-keyed maps can't be deserialized (`T010`).
- Untyped parsed values can't be cast into structs later (`V002`).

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
error[V007]: json.parse: [1].name must be a text, found 4
```

## Literals that depend on their place

- **Numbers:** `1` is `int` and `1.0` is `float`.
- Integer literals adopt `float` or `f32` from context, while float literals never narrow to `int` (`T009`, see [Numbers](evaluation.md#numbers)).
- **Colors:** `0xff8800` for RGB or `0xff8800ff` for RGBA is an `int` normally and a `color` where expected.
- **Vectors:** `(1, 2)` is a tuple normally and a `vec2` where expected.
- **Unit arithmetic:** lengths (`px`, `pt`, `em`, `%`), angles in `deg`, durations in `ms` or `s`, and frames in `fr` add and compare only within their own kind.
- Mixing incompatible unit kinds reports `T004`.
- Unit values multiply and divide by scalars, and dividing same-kind units yields a scalar such as `3s / 500ms == 6.0`.
- `%` preserves the unit, as in `750deg % 360deg == 30deg`.
- `max`, `abs`, `clamp`, `round`, and other functions returning one of their values or a value between them preserve the first argument's unit.
- `duration` and `dynamic` store time in milliseconds (`1s` prints as `1000ms`).
- Layouts display a `duration` as a bare millisecond number (`1000`), so divide by `1s` for seconds.
- Angles and durations always require units (`T010` for bare numbers), except `sin`, `cos`, and `tan` which also accept bare radians.
- Convert plain numbers to and from angles or durations via `n * 1deg`, `n * 1s`, or `turn / 1deg`.
- Bare numeric literals coerce to `frames`, `px`, or `%` where expected.
- Computed numbers must multiply by `1fr`, `1px`, or `1%` (`T010` without a unit).
- **Sizes:** `320x240` produces a `size`.
- **Motions:** numpad direction digits `1`–`9` plus button letters such as `"236P"`, validated where `motion` is expected (`T005`).
- Contextual typing propagates recursively through `T?`, lists, maps, tuples, and structs.
- `dynamic` values entering contextually typed positions are validated at run time (`V002`).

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
