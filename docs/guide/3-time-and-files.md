# 3. Concurrency, errors, projects, and tests

## `await` and combinators

`await` suspends the current function without blocking other tasks.

- `duration` literals require a unit: `250ms` or `2s`.
- `frames` literals use `fr` (`30fr` = 30 game ticks, not a fixed wall-clock time).
- Calling a `func` containing `await` suspends the caller (`await` at the call site is optional).

| Expression | Behavior |
|---|---|
| `await all(a(), b())` | Runs direct calls concurrently; returns a tuple of results. |
| `await race(a(), b())` | Returns the first result; cancels the rest. |
| `await a() within 20ms` | Cancels `a()` and throws on timeout. |

```hor run
func fetch(name: text, delay: duration): text {
    await delay;
    name
}

func main() {
    println(await fetch("config", 10ms));
    println(await all(fetch("cache", 20ms), fetch("db", 40ms)));
    println(await race(fetch("cache", 20ms), fetch("remote", 10s)));
    println(try await fetch("remote", 10s) within 20ms else "timeout");
}
```
```text
config
("cache", "db")
cache
timeout
```

Cancellation stops at the active `await`. Prior side effects persist; mutate shared state after the last `await` or clean up in the caller.

## `async func` and `Task`

An `async func` runs synchronously to its first `await`, then continues concurrently and returns a `Task<T>` (`Task` if unused).

```hor run
async func fetch(name: text, delay: duration): text {
    println($"start {name}");
    await delay;
    println($"done {name}");
    name
}

func main() {
    let fast = fetch("cache", 40ms);
    let slow = fetch("remote", 10s);
    println("caller continues");
    slow.stop();
    println($"slow={slow.running}, fast={fast.running}");
    println(await fast);
}
```
```text
start cache
start remote
caller continues
slow=false, fast=true
done cache
cache
```

| Member | Behavior |
|---|---|
| `task.running` | `true` until finished or stopped (including while paused). |
| `task.paused` | Suspends at `await` when `true`. Freezes timers and child tasks (`thread func` tasks can't be paused). |
| `task.stop()` | Cancels the task and its children at `await`. Awaiting it throws (`try await task else ...`). |

| Function kind | Execution |
|---|---|
| `func` | Caller waits until return. |
| `async func` | Runs concurrently on the main thread; returns `Task`. |
| `thread func` | Runs on a worker thread; returns `Task`. |

In a game, entity tasks stop when their entity is destroyed. Store a handle (`var patrol: Task? = null;`) to stop it or prevent duplicates (`if patrol == null || !patrol.running { patrol = start_patrol(); }`).

## `once` and `when`

Edge-triggered statements for code that runs repeatedly, such as `on fixed_tick`.

| Statement | Runs its block |
|---|---|
| `once condition { ... }` | The first time `condition` is `true`. |
| `when condition { ... }` | Each `false` to `true` transition (and `true` on first check). |

```hor run
class Sensor {
public:
    var distance: float = 100;

    func update() {
        once this.distance < 20 { println("first"); }
        when this.distance < 20 { println("entered"); }
    }
}

func main() {
    let sensor = Sensor();
    for d in [50, 10, 5, 40, 15] {
        sensor.distance = d;
        sensor.update();
    }
}
```
```text
first
entered
entered
```

- State is stored per object (or per program at top level) and per syntactic site, not per call. Use a local `var` for per-call state inside an `async func`.
- After `once` starts, `condition` is no longer evaluated.
- Execution is recorded on entry: a pending `await` doesn't re-enter, and errors aren't retried.
- `when` inside `match` is a guard, not this statement.

`once func` and `once async func` cache their first result; `once async func` returns the same `Task` to every caller. `<name>.reset()` clears the cache and cancels any running task.

```hor run
once async func load_config(): text {
    println("load");
    await 20ms;
    "v1"
}

func main() {
    load_config();
    println(await load_config());
    println(await load_config());
    load_config.reset();
    println(await load_config());
}
```
```text
load
v1
v1
load
v1
```

## `on change`

`on change field(old) { ... }` declares a reactive hook on a class or behaviour field.

```hor run
class Player {
public:
    var health: int = 100;

    on change health(old) {
        println($"{old} -> {this.health}");
        if this.health == 0 { println("zero"); }
    }
    func damage(amount: int) { this.health = max(0, this.health - amount); }
}

func main() {
    let player = Player();
    player.damage(30);
    player.damage(0);
    player.health = 10;
    player.damage(50);
}
```
```text
100 -> 70
70 -> 10
10 -> 0
zero
```

- Runs immediately after any assignment that changes the value (`!=`). Omit `(old)` when unused.
- Skips field initialization and equal assignments.
- In-place collection mutations (`this.items.push("key")`) don't trigger it; wrap mutation and notification in a method.
- Reassigning the same field inside its hook doesn't re-trigger before the first `await` (for example, clamping). Reassigning after an `await` warns (`W015`).
- A hook may `await`: it runs synchronously to the first `await`, then continues concurrently while the caller proceeds.
- In a game, fires each tick a `tween` updates the field, and at the next tick for Hex Inspector edits during play.
- Fires when restoring saved state via assignment; guard audio or VFX with a flag (`this.is_loading`).

## `thread func` and `par map`

`thread func` runs CPU-bound work on a worker thread and returns a `Task`.

```hor run
thread func heights(width: int): list<float> {
    var out: list<float> = [];
    for x in 0..width { out.push(round(sin(x) * 10)); }
    out
}

func main() {
    let (a, b) = await all(heights(3), heights(5));
    println($"{a} {b}");
    println(par map([1, 2, 3], n => n * n));
}
```
```text
[0, 8, 9] [0, 8, 9, 1, -8]
[1, 4, 9]
```

- Arguments are copied by value. Game state, `me`, `scene`, and module `var`s are inaccessible.
- Objects aren't copied: class `thread func` methods have no `this` and can't take or return class instances. Pass values explicitly (`await this.compute(this.width)`).
- Standard library modules like `math` and `random` are available; thread-bound modules (`net`, `ws`, `http` server, `ffi`, `ui`) are disallowed at compile time.
- `par map(list, fn)` evaluates `fn` across worker threads and returns results in order.

## Error handling

`try expr else fallback` returns `fallback` on error. `try { ... } catch (error) { ... }` captures the error, and `throw` raises a runtime error (`V010`).

```hor run
func half(n: int): int {
    if n % 2 != 0 { throw $"{n} is odd"; }
    n / 2
}

func main() {
    println(try core.text.int("12") else 0);
    println(try core.text.int("invalid") else 0);
    for n in [4, 5] {
        try { println(half(n)); } catch (error) { println(error.message); }
    }
}
```
```text
12
0
2
5 is odd
```

- `error` exposes `message`, `code`, `file`, and `line`.
- Uncaught errors print code, file, line, and message to stderr and exit with `1`.
- Fatal errors (`V006`: stack overflow, out of memory, external stop) can't be caught.

## JSON serialization

`json.stringify` serializes values to JSON text. `json.parse` deserializes into the annotated target type.

```hor run
struct Score { name: text, points: int = 0, best: duration? }
struct Save { level: int, scores: list<Score> }

func main() {
    let save = Save { level: 3, scores: [Score { name: "Ann", points: 12, best: 90s }] };
    let raw = json.stringify(save);
    println(raw);

    let loaded: Save = json.parse(raw);
    println(loaded.scores[0].points);
}
```
```text
{"level":3,"scores":[{"name":"Ann","points":12,"best":"90000ms"}]}
12
```

- Missing fields use struct defaults, keeping older files compatible.
- Errors include the failing path (for example, `json.parse: scores[2].name is missing`).
- `json.try_parse` returns `null` on failure instead of throwing.
- `json.write_file(path, value, pretty)` writes atomically (`pretty` defaults to `false`; `true` indents). `json.read_file(path)` parses a file.
- Durations serialize with units (`"90000ms"`) and require units when parsed. For bare numbers from external JSON, read an `int` or `float` and multiply by a unit:

```hor run
struct Track { title: text, length_ms: int }

func main() {
    let track: Track = json.parse("{ \"title\": \"Rain\", \"length_ms\": 1500 }");
    println(track.length_ms * 1ms + 500ms);
}
```
```text
2000ms
```

## Projects

A multi-file project is a directory with `project.hor`. `hidl new Shop` scaffolds `project.hor`, `scripts/Main.hor`, and `scripts/Tests.hor`.

```hor file=project.hor
project {
    name: "Shop",
    namespace: Shop,
    version: 1.0.0,
    entry: Shop.Main.main,
    typing: checked,
}
```

`typing` sets type checking (default `checked` for projects and standalone scripts):

| Mode | Unknown types | Anonymous `new { ... }` |
|---|---|---|
| `loose` | Allowed | Allowed |
| `checked` | Warning (`T014`) | Allowed |
| `strict` | Error (`T014`) | Error (`T015`) |

Local types are inferred in all modes. Type mismatches, missing members, and unguarded `null` (`T016`) are errors in all modes.

```hor file=scripts/Goods.hor
namespace Shop.Goods;

struct Item {
    name: text,
    price: int in 0 to 1000 = 1,
}

func total(items: list<Item>): int {
    var sum = 0;
    for item in items { sum += item.price; }
    sum
}

private func helper(): text => "file-private";
```

```hor file=scripts/Main.hor
namespace Shop.Main;
using Shop.Goods;

func main(args: list<text>): int {
    let items = [Item { name: "item_a", price: 4 }, Item { name: "item_b", price: 9 }];
    println($"{items.length} items, total {total(items)}");
    0
}
```

```sh
hidl run
```
```text
2 items, total 13
```

- `namespace` groups files (same-namespace files see each other). `using` imports another namespace. `private` limits visibility to the declaring file.
- `entry` accepts `func main()` or `func main(args: list<text>): int` (CLI arguments and exit code; `0` = success).
- `in 0 to 1000` enforces inclusive bounds (compile error `T010` on out-of-range literals; runtime check skipped in published games except when deserializing) and displays a slider in Hex's Inspector.
- `hidl build -o shop` builds a standalone native executable (`shop.exe` on Windows). Commands default to the current directory; `hidl help` lists them.

## Tests

`test "description" { ... }` defines a unit test. `hidl test` runs all tests.

```hor file=scripts/Tests.hor
namespace Shop.Tests;
using Shop.Goods;

test "empty list totals 0" { assert total([]) == 0; }

test "totals sum item prices" {
    let item = Item { name: "item_a", price: 4 };
    assert total([item, item]) == 8;
}
```

```sh
hidl test
```
```text
ok scripts/Tests.hor: empty list totals 0
ok scripts/Tests.hor: totals sum item prices
2 passed
```

Tests stop at the first failing `assert` and print both sides. Changing `== 8` to `== 9` prints:

```text
FAIL scripts/Tests.hor: totals sum item prices
  scripts/Tests.hor:8: `total([item, item]) == 9` is false
    left:  8
    right: 9
```

`assert` also checks invariants outside tests; use `if` for user or I/O validation.

- Published games strip `assert` except type-narrowing checks (`assert x != null;`, `assert x is T;`, `assert k in map;`).
- `hidl build` executables keep all assertions.
- Side effects in `assert` are a compile error (`T025`).
- An optional `, "message"` is evaluated only on failure.

```hor run
func divide(total: int, count: int): int {
    assert count > 0, "count must be positive";
    total / count
}

test "integer division truncates" {
    assert divide(9, 3) == 3;
    assert divide(10, 3) == 3, "remainder is truncated";
}

func main() { println(divide(12, 4)); }
```
```text
3
```

Parameterized tests generate inputs from parameter types and ranges:

- Up to 2,000 combinations run exhaustively, stopping at the first failure.
- Larger spaces run 200 cases (range minimums, maximums, then random) and shrink failures to the minimal counterexample with `--seed` to reproduce.

```hor file=scripts/Division.hor
namespace Shop.Division;

func divide(total: int, count: int): int => total / count;

test "quotient and remainder reconstruct dividend" (total: int in 0 to 40, count: int in 1 to 6) {
    assert divide(total, count) * count + total % count == total;
}
```

```sh
hidl test --only dividend
```
```text
ok scripts/Division.hor: quotient and remainder reconstruct dividend, all 246 cases
1 passed
```

Omitting `+ total % count` fails on the first counterexample:

```text
FAIL scripts/Division.hor: quotient and remainder reconstruct dividend
  scripts/Division.hor:6: `divide(total, count) * count == total` is false
    left:  0
    right: 1
    given: total: 1, count: 2
    case 8 of 246
```

- `await` advances a virtual clock without wall-clock delay.
- Exceeding the timeout in virtual or wall-clock time fails the test with its active line. Default is `60s`; set `run: { test_limit: 90s }` in `project.hor` (max `3600s`).
- `hidl test --only <text>` filters by description; `hidl test --list` lists tests without running.
- Scene tests run inside a game scene; see [4. A small 2D game](4-game-2d.md#a-test-that-plays).

Next: [4. A small 2D game](4-game-2d.md).
