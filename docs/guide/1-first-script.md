# 1. First script

A standalone HIDL script starts at `main`. Statements end with `;`, and strings use double quotes.

```hor run
func main() {
    println("Hello!");
}
```
```text
Hello!
```

Run `hello.hor` with **F5** in Hex or `hidl run hello.hor` in a terminal.

- **Windows (without Hex):** unpack [hidl-5.0.0-windows-x64.zip](https://github.com/bogzxo/hidl/releases/download/v5.0.0/hidl-5.0.0-windows-x64.zip) and add its folder to `PATH`.
- **Other platforms:** install [Rust](https://rustup.rs) and run `cargo install --path rust/crates/hidl-cli` from the HIDL repository.

## Variables and primitive types

`let` binds an immutable variable; `var` binds a mutable one. String interpolation uses `$"..."` and accepts any value in `{...}`.

```hor run
func main() {
    let name = "Ada";
    var lives = 3;
    lives -= 1;
    println($"{name} has {lives} lives.");
}
```
```text
Ada has 2 lives.
```

Types are inferred from initializers or annotated explicitly after `:`.

```hor run
func main() {
    let count: int = 12;
    let speed: float = 1.5;
    let near: f32 = 0.25;
    let ready: bool = count > 10 && speed < 2;
    println($"{count} {speed} {near} {ready}");
}
```
```text
12 1.5 0.25 true
```

| Type | Description |
|---|---|
| `int` | 64-bit signed integer. |
| `float` | 64-bit IEEE 754 floating-point number (`f64`). |
| `f32` | 32-bit float used by engine positions and velocities. |
| `bool` | `true` or `false`. |
| `text` | UTF-8 string. |

## Numbers

Integer `/` truncates toward zero. `int` and `f32` widen implicitly to `float`; all other numeric conversions require `as`.

```hor run
func main() {
    println(7 / 2);
    println(7 % 2);
    println(7 / 2.0);
    println(7 as float / 2.0);
    println(3.9 as int);
    println(max(4, 9));
    println(math.pow(2, 10));
}
```
```text
3
1
3.5
3.5
3
9
1024
```

Common math functions (`min`, `max`, `clamp`, `abs`, `sqrt`, `sin`) are built in without a module prefix; see the [standard library](../spec/v1/library.md).

## Functions

Parameters specify types after `:`, and the return type follows `)`. Single-expression functions use `=>`. A block's final expression without `;` is its return value.

```hor run
func add(a: int, b: int): int {
    return a + b;
}

func double(x: int): int => x * 2;

func bigger(a: int, b: int): int {
    if a > b { a } else { b }
}

func main() {
    println(add(2, 3));
    println(double(add(2, 3)));
    println(bigger(4, 9));
}
```
```text
5
10
9
```

Parameters support default values and named arguments:

```hor run
func greet(name: text, prefix: text = "Hello", loud: bool = false): text {
    let msg = $"{prefix}, {name}";
    loud ? $"{msg}!" : msg
}

func main() {
    println(greet("Ada"));
    println(greet("Ada", "Welcome"));
    println(greet("Ada", loud: true));
}
```
```text
Hello, Ada
Welcome, Ada
Hello, Ada!
```

## Control flow

Conditions omit parentheses; bodies require braces. `break` and `continue` work as in C# and Rust. Increment with `+= 1` (there is no `++`).

```hor run
func main() {
    for i in 1 to 5 {
        if i % 2 == 0 { continue; }
        print($"{i} ");
    }
    println("");

    var left = 3;
    while left > 0 {
        print(left);
        left -= 1;
    }
    println("");

    let score = 70;
    println(score >= 50 ? "pass" : "fail");
}
```
```text
1 3 5 
321
pass
```

- `1 to 5` is inclusive (`1, 2, 3, 4, 5`).
- `0..5` is half-open (`0, 1, 2, 3, 4`), matching 0-based indexing.
- `cond ? a : b` is the conditional expression.

## Lists

Lists (`list<T>`) are 0-indexed mutable collections. `^1` indexes from the end, and `[a..b]` slices half-open ranges.

```hor run
func main() {
    var names = ["Ann", "Bob"];
    names.push("Cleo");
    println(names);
    println($"{names.length} items, last: {names[^1]}");

    for name in names { print(name + " "); }
    println("");
    for i, name in names { println($"{i}: {name}"); }
    for (name, age) in [("Ann", 30), ("Bob", 25)] { println($"{name}: {age}"); }

    let numbers: list<int> = [4, 8, 15, 16];
    println(numbers.filter(n => n > 5).map(n => n * 10));
    println(numbers[1..3]);
}
```
```text
["Ann", "Bob", "Cleo"]
3 items, last: Cleo
Ann Bob Cleo 
0: Ann
1: Bob
2: Cleo
Ann: 30
Bob: 25
[80, 150, 160]
[8, 15]
```

Lambdas use `param => expr`. Built-in list methods include `filter`, `map`, `find`, `any`, `all`, `sort_by`, and `sum()`. Membership uses `in`, and `core.list` provides additional helpers:

```hor run
func main() {
    let numbers = [3, 1, 2];
    println(core.list.sort(numbers));
    println(numbers.sum());
    println(2 in numbers);
    println(numbers.sort_by(n => -n));
    println(numbers.find(n => n > 5) ?? 0);
    println(numbers.any(n => n > 2));
}
```
```text
[1, 2, 3]
6
true
[3, 2, 1]
0
true
```

## Maps

Maps (`map<text, T>`) associate string keys with values. Missing keys return `null` (`T?`); provide a fallback with `??`.

```hor run
func main() {
    let ages: map<text, int> = { "Ann": 30, "Bob": 25 };
    ages["Cleo"] = 41;
    for name, age in ages { println($"{name}: {age}"); }
    println(ages["Bob"]);
    println(ages["Zed"] ?? 0);
    println("Zed" in ages);
}
```
```text
Ann: 30
Bob: 25
Cleo: 41
25
0
false
```

`in` tests key membership on maps, substring containment on strings (`"an" in "Anna"`), and range membership on numbers (`n in 1 to 6`).

## Terminal input

`read_line()` blocks for a line from stdin and returns `text?` (`null` on EOF).

```hor file=ask.hor
func main() {
    print("Age: ");
    let age = try core.text.int(read_line() ?? "") else 0;
    println(age > 0 ? $"In ten years: {age + 10}" : "Invalid age.");
}
```

Games have no terminal; read player input via [`input`](4-game-2d.md) and display values in layouts.

## Compile-time and runtime errors

Type and syntax errors are caught before execution (`hidl check hello.hor` or inline in Hex), reported with line and column numbers:

```hor wrong
func add(a: int, b: int): int => a + b;

func main() {
    println(add(2, "three"));
}
```
```text
4:20: error[T010]
```

Runtime errors such as out-of-bounds indexing halt the script with a diagnostic code:

```hor fails
func main() {
    let names = ["Ann", "Bob"];
    println(names[2]);
}
```
```text
3:13: error[V003]
```

In a running game outside the debugger, only the failing script call is skipped and the game continues.

Next: [2. Types and contracts](2-types.md).
