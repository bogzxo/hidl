# Common mistakes

## Reported by the check

| Written | Message | Right |
| --- | --- | --- |
| `for (int i = 0; i < 3; i++) { }` | P007 | `for i in 0..3 { }` |
| `fn add(a: int) -> int`, `elif`, `new Shop("a")` | P007 | `func add(a: int): int`, `else if`, `Shop("a")` |
| `names.contains("Ann")` | T010 | `"Ann" in names`, also for maps and text |
| `"a,b".split(",")`, `name.upper()` | T010 | `core.text.split("a,b", ",")`, `core.text.upper(name)` |
| `ages["Ann"] + 1` | T016 | `(ages["Ann"] ?? 0) + 1` |
| `find(name).price` with a result `Item?` | T016 | `let item = find(name); if item != null { … }`, or `find(name)?.price ?? 0` |
| `println("sum", 3)`, `"n: " + 3` | T010 | `println($"sum {3}")` |
| `println(calm)` | T010 | `println(Mood.calm)` |
| `if count { }` | T010 | `if count > 0 { }` |
| `Item { name }` | T010 | `Item { name: name }` |
| `item.price = 2` of a struct | T010 | `item = item with { price: 2 }`, with `var item` |
| `invariant this.low <= this.high;` in a struct | P002 | `invariant this.low <= this.high,` |
| `_ => throw "No price",` | P003 | `_ => { throw "No price"; },` |
| `max(a, b, c)` | T010 | `max(a, max(b, c))` |
| `map<int, text>` | T010 | `map<text, text>` with `names[$"{number}"]` |
| `[1, 2] == xs` | T010 | `core.list.equal([1, 2], xs)` |
| `count += 1` for a `let` or a parameter | T010 | `var`, or copy the parameter: `var left = count;` |
| `0 => count = 1,` in a `match` | P002, P003 | `0 => { count = 1; },` |
| `a + b;` as the last line of a function | T010 | `a + b` without `;`, or `return a + b;` |
| `speed * 0.5` for an `f32` where `speed` is a `float` | T010 | `(speed * 0.5) as f32` |
| `await 2`, `sleep(200)` | T010, R001 | `await 2s`, `await 200ms` |
| `await pause_of(line);` with a `func` that returns a `duration` | T010, or nothing where the check doesn't know which function runs | `let pause = pause_of(line); await pause;` |
| `core.list.sort(xs);` | W007 | `xs = core.list.sort(xs);` |
| `"Hello {name}"` | W006 | `$"Hello {name}"` |

A few of the messages in full:

```hor wrong
struct Item { price: int }

func main() {
    var item = Item { price: 1 };
    item.price = 2;
}
```
```text
error[T010]: Fields of a struct can't be changed. Create a new one with `item = item with { price: 2 }`.
```

```hor wrong
func main() {
    var count = 0;
    match count {
        0 => count = 1,
        _ => {},
    }
}
```
```text
error[P003]: An arm with an assignment requires braces: 'key => { keys += 1; },'
```

Repair the first error first. The ones below it often follow from it.

A case that is refused with "Unknown case", although it exists: another type of a second namespace has a case of the same name. Rename one of them.

## Not reported

| Written | What happens | Right |
| --- | --- | --- |
| `load() + 1` with an `async func` | V002 when it runs: the call returns a `Task` | `await load() + 1`, or a plain `func` |
| `http.get(…)` in a server or a window | Everything stands still until the answer is there | A `thread func` that returns plain data, and `await` |
| `let sockets = [await ws.connect(a), await ws.connect(b)];` | What is in the list has no type, and `let line: Line = message.json();` fails later with V002 | `let sockets: list<WebSocket> = […];` |
| `let copy = items;` | Both names mean the same list | `items[0..]` for a copy |
| `7 / 2` | 3 | `7 / 2.0` |
| `let answer = json.parse(text);` | Nothing is checked, a wrong name fails later | `let answer: Answer = json.parse(text);` |
| `this.items.push(x)` with `on change items` | The hook doesn't run | A function that does both |
| A rule such as `requires` for the input of a person | The program ends with an error | `if` and a message |
| `if ready { start(); }` in a loop, with a `bool` that remembers | Works, but is long | `once ready { start(); }` or `when ready { … }` |

## Habits of other languages

- No brackets around conditions, no getters and setters, no `Manager` classes with only functions: write functions.
- `a ? b : c` for one value. `if a { b } else { c }` as a value compiles, but isn't how it is written.
- No `try` around everything. It hides the file and line of the error.
- No comments that repeat the code. `///` in front of what others use.
- No `main` that does everything. Rules as functions with tests, `main` reads and prints.
