# 1. The first script

Write this into a file `hello.hor`:

```hor run
func main() {
    println("Hello!");
}
```

Press F5 in Hex, or run it in a terminal with `hidl run hello.hor`. To install
`hidl` without Hex on Windows, unpack
[hidl-5.0.0-windows-x64.zip](https://github.com/bogzxo/hidl/releases/download/v5.0.0/hidl-5.0.0-windows-x64.zip)
and add its folder to `PATH`. On other systems, build it with
[Rust](https://rustup.rs) in the folder of HIDL with
`cargo install --path rust/crates/hidl-cli`. The script prints

```text
Hello!
```

`main` is where a script starts. Code ends with a semicolon. A text stands in
double quotes.

## Names for values

`let` gives a value a name that stays as it is. `var` makes one that can change.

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

A text with `$` in front has holes in braces. Anything fits in a hole.

HIDL finds out the type of a value by itself. You can write it down too:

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

- `int` is a whole number with 64 bits.
- `float` has 64 bits. `f32` has 32 and is what the engine works with, for
  places and speeds.
- `bool` is `true` or `false`, and `text` is text.

## Numbers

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

Two whole numbers divide to a whole number, as in C. An `int` or an `f32` goes
wherever a `float` is wanted. Every other way between number types needs an `as`. `min`, `max`, `clamp`, `abs`, `sqrt`, `sin` and their
relatives are always there. The [library](../spec/v1/library.md) lists them and
many more.

## Functions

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

Each parameter has its type after a colon, and the type of the result stands
behind the brackets. `=>` is for a function of one expression. The last
expression of a function is its result if it has no semicolon, so `bigger`
needs no `return`.

A parameter can have a default value. A call can leave it out then, and a name
in front of a value says which one it is for:

```hor run
func greet(name: text, word: text = "Hello", loud: bool = false): text {
    let all = $"{word}, {name}";
    loud ? $"{all}!" : all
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

## Deciding and repeating

A condition needs no brackets, but its block needs braces.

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
}
```
```text
1 3 5 
321
```

`1 to 5` goes from 1 up to 5. `0..5` goes from 0 up to 4, the end isn't part of
it. That is the one for places, which begin at 0. `break` and `continue` do what
you know. There is no `++`, write `+= 1`.

A short choice between two values looks as in C:

```hor run
func main() {
    let score = 70;
    println(score >= 50 ? "won" : "lost");
}
```
```text
won
```

## Lists

```hor run
func main() {
    var names = ["Ann", "Bob"];
    names.push("Cleo");
    println(names);
    println($"{names.length} names, the last one is {names[^1]}.");

    for name in names { print(name + " "); }
    println("");
    for i, name in names { println($"{i}: {name}"); }
    for (name, age) in [("Ann", 30), ("Bob", 25)] { println($"{name} is {age}"); }

    let numbers: list<int> = [4, 8, 15, 16];
    println(numbers.filter(n => n > 5).map(n => n * 10));
    println(numbers[1..3]);
}
```
```text
["Ann", "Bob", "Cleo"]
3 names, the last one is Cleo.
Ann Bob Cleo 
0: Ann
1: Bob
2: Cleo
Ann is 30
Bob is 25
[80, 150, 160]
[8, 15]
```

Counting starts at 0, and `^1` counts from the end. `n => n > 5` is a function
without a name. `in` asks whether something is in a list. `find`, `any`, `all`
and `sort_by` take a function as `filter` does, and `core.list` has the rest:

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

A map finds a value by a text.

```hor run
func main() {
    let ages: map<text, int> = { "Ann": 30, "Bob": 25 };
    ages["Cleo"] = 41;
    for name, age in ages { println($"{name} is {age}."); }
    println(ages["Bob"]);
    println(ages["Zed"] ?? 0);
    println("Zed" in ages);
}
```
```text
Ann is 30.
Bob is 25.
Cleo is 41.
25
0
false
```

A name that isn't there gives `null`, and `??` puts another value in its place.
`in` asks whether it is there. With a text behind it, it looks for a piece of
that text, `"an" in "Anna"`, and `n in 1 to 6` asks whether a number is one of
those.

## Asking

`read_line()` waits until somebody types a line into the terminal. There may be
no more to come, and then it gives `null`, so say with `??` what counts instead.

```hor file=ask.hor
func main() {
    print("How old are you? ");
    let age = try core.text.int(read_line() ?? "") else 0;
    println(age > 0 ? $"In ten years you are {age + 10}." : "That is no age.");
}
```

A game has no terminal. It asks with [`input`](4-game-2d.md) and shows what it
says in a layout.

## When something is wrong

HIDL checks a script before it runs. This one has a mistake:

```hor wrong
func add(a: int, b: int): int => a + b;

func main() {
    println(add(2, "three"));
}
```
```text
4:20: error[T010]
```

The numbers are the line and the column. In Hex the place is underlined while
you type, and `hidl check hello.hor` shows the same in a terminal.

Some mistakes only show while the script runs, for example a place in a list
that isn't there:

```hor fails
func main() {
    let names = ["Ann", "Bob"];
    println(names[2]);
}
```
```text
3:13: error[V003]
```

The script stops there and says why. In a game only the function stops that
went wrong, and the game goes on.

Next: [your own types](2-types.md).
