# Common mistakes

## Compile-time diagnostics

| Written | Code | Fix |
| --- | --- | --- |
| `for (int i = 0; i < 3; i++) { }` | P007 | `for i in 0..3 { }` |
| `fn add(a: int) -> int`, `elif`, `new Shop("a")` | P007 | `func add(a: int): int`, `else if`, `Shop("a")` |
| `names.contains("Ann")` | T010 | `"Ann" in names` (also for maps and text) |
| `"a,b".split(",")`, `name.upper()` | T010 | `core.text.split("a,b", ",")`, `core.text.upper(name)` |
| `ages["Ann"] + 1` | T016 | `(ages["Ann"] ?? 0) + 1` |
| `find(name).price` on `Item?` | T016 | `let item = find(name); if item != null { … }` or `find(name)?.price ?? 0` |
| `println("sum", 3)`, `"n: " + 3` | T010 | `println($"sum {3}")` |
| `println(calm)` | T010 | `println(Mood.calm)` |
| `if count { }` | T010 | `if count > 0 { }` |
| `Item { name }` | T010 | `Item { name: name }` |
| `item.price = 2` on a struct | T010 | `item = item with { price: 2 }` (with `var item`) |
| `invariant this.low <= this.high;` in a struct | P002 | `invariant this.low <= this.high,` |
| `_ => throw "No price",` | P003 | `_ => { throw "No price"; },` |
| `max(a, b, c)` | T010 | `max(a, max(b, c))` |
| `map<int, text>` | T010 | `map<text, text>` with `names[$"{number}"]` |
| `[1, 2] == xs` (new list literal) | T010 | `core.list.equal([1, 2], xs)` (`a == b` on variables checks identity) |
| `count += 1` on `let` or parameter | T010 | `var`, or copy the parameter (`var left = count;`) |
| `0 => count = 1,` in a `match` | P007 | `0 => { count = 1; },` |
| `a + b;` as last line of function | T010 | `a + b` without `;`, or `return a + b;` |
| `speed * 0.5` for `f32` (`speed: float`) | T010 | `(speed * 0.5) as f32` |
| `await 2`, `sleep(200)` | T010, R001 | `await 2s`, `await 200ms` |
| `await pause_of(line);` (`pause_of` returns `duration`) | T010 (or dynamic) | `let pause = pause_of(line); await pause;` |
| `core.list.sort(xs);` | W007 | `xs = core.list.sort(xs);` |
| `"Hello {name}"` | W006 | `$"Hello {name}"` |

Example diagnostics:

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
error[P007]: An assignment has no value. Write a block: '=> { count = 1; }'
```

- Fix the first diagnostic first because later errors often cascade from it.
- If a valid variant fails with `"Unknown case"`, another imported type defines the same variant name—rename one of them.

## Silent or runtime traps

| Written | Effect | Fix |
| --- | --- | --- |
| `load() + 1` on an `async func` | Runtime `V002` (`load()` returns a `Task`) | `await load() + 1`, or plain `func` |
| `let sockets = [await ws.connect(a), await ws.connect(b)];` | Untyped list causes later `V002` on `message.json()` | `let sockets: list<WebSocket> = […];` |
| `let copy = items;` | Aliases the same list | `items[0..]` for a shallow copy |
| `7 / 2` | Evaluates to `3` (integer division) | `7 / 2.0` |
| `let answer = json.parse(text);` | Skips schema validation | `let answer: Answer = json.parse(text);` |
| `this.items.push(x)` with `on change items` | Hook does not fire | Wrap mutation and reaction in one method |
| `requires` for user input | Terminates with contract error | Validate with `if` and print a message |
| `if ready { start(); }` with manual `bool` flag | Verbose state tracking | `once ready { start(); }` or `when ready { … }` |

## Style habits to drop

- Omit parentheses on conditions, avoid getter/setter boilerplate, and replace stateless `Manager` classes with plain functions.
- Use `a ? b : c` for conditional values instead of `if a { b } else { c }`.
- Avoid blanket `try` blocks that hide the failing file and line.
- Avoid comments that restate code and use `///` for public APIs.
- Keep logic in tested functions rather than crowding `main`.
