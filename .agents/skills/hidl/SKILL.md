---
name: hidl
description: Teaches how to write fast, statically typed HIDL version 1 for standalone, server and CLI programs and for Horizon 2D games, including NativeAOT eligibility, performance lints, concurrency, the standard library, Rust plugins and the toolchain. Use whenever you read, write, optimize, debug, test or package `.hor`, `.scene.hor`, `.prefab.hor`, `.layout.hor` or `project.hor` files, HIDL applications, web servers, HIDL plugins or Horizon games.
---

# HIDL version 1

HIDL is a typed scripting language implemented in Rust (`D:\Dev\rust\hidl`). It runs on a bytecode VM, and many functions can also be compiled to native code with Cranelift (NativeAOT). This skill covers that Rust implementation. It does not cover the C# `HIDL` project in the Horizon .NET workspace.

The behaviour described here was checked against `D:\Dev\rust\bin\hidl.exe` and `horizon-player.exe` on 2026-12-22. When the binaries and this skill disagree, trust the binaries and update the skill.

## References

Read the one that matches the task before writing code.

- [Performance and NativeAOT](references/performance-and-native-aot.md): what compiles to native code, performance lints, fast and slow idioms.
- [Standard library and Rust plugins](references/stdlib-and-rust-plugins.md): data formats, files, network, HTTP servers, processes, capabilities, crates.io plugins.
- [Horizon games and scenes](references/horizon-games-and-scenes.md): project files, behaviours, scenes, rendering, and the engine's limits, which differ sharply from the CLI.

## Check this first

Game scripts and command-line programs run on **different function sets**.

| | `hidl run` / built executables | Horizon games (`horizon-player`) |
|---|---|---|
| Math | `math.sqrt(x)` | `sqrt(x)` (engine function) |
| Printing, `json`, `fs`, `random` | available | not available, faults with `V002` |
| Delays | `await 250ms`, `await 30fr` | `await wait(250ms)`, `await wait(30fr)` only |
| `await` on a `thread func` | works | never resumes |
| Bare `sqrt`, `abs`, `clamp`, `vec2` math | `abs`, `clamp`, `sqrt` and others are denied at run time | available |

`hidl check` accepts all of these in both places. Only running the code finds the mistake.

## Project layout

```hor
project {
    name: "My App",
    namespace: MyApp,
    version: 1.0.0,
    entry: MyApp.Main.main,
    typing: checked,
    workers: 4,
    uses: [fs, net],
}
```

- `typing:` defaults to `loose`. Always write `typing: checked`. `strict` is the stricter level.
- `entry` is a qualified function name (`MyApp.Main.main`, not `main`). The function returns `int`, and in command-line programs takes `list<text>`.
- `uses:` grants exactly the listed capabilities. Without it, the program has full access to the machine.
- Games add `entry_scene`, `tick_rate`, `layers`, `tags` and `actions`. Keep `entry_scene:` on one line.
- Other accepted keys: `dependencies`, `options`, `allow_loose`, `keep`, `rust_plugins`. Any other key is error `C005`. Do not add `lints:`; the CLI rejects the whole manifest.

| File | Role |
|---|---|
| `project.hor` | Manifest |
| `*.hor` | Code modules, compiled together |
| `*.scene.hor`, `*.prefab.hor`, `*.layout.hor` | Declarative game assets, not code modules |

A module starts with `namespace MyApp.Util;`. Another module imports it with `using MyApp.Util;`. Modules in the same namespace see each other's top-level names. Mark helpers `private` to keep them in their file.

```hor
namespace MyApp.Main;

func main(args: list<text>): int {
    println(twice(21));
    0
}

func twice(x: int): int => x * 2;
```

## Types

| Type | Notes |
|---|---|
| `int` | Wrapping 64-bit. `i64` is the same. `7 / 2` is `3`; dividing by zero faults (`V001`). |
| `float`, `f64` | 64-bit. `1.0` is a `float`. |
| `f32` | 32-bit, always explicit. |
| `bool`, `text` | `text.length` counts Unicode scalar values. |
| `vec2`, `vec3`, `vec4` | `f32` lanes `x y z w`, swizzles such as `v.xy`. |
| `px pt em % deg fr ms s` | Units. Mixing incompatible ones (`4fr + 2ms`) is error `T004`. |
| `shape` | Validated, immutable record. Copy with changes using `with`. |
| `class` | Mutable object. Sealed unless declared `open` or `abstract`. Members are private until a `public:` label. A subclass is not accepted where its base class is expected (`T010`); type such parameters with an `interface`. |
| `enum`, `union` | Closed set of cases, optionally with fields. `switch` covers them. |
| `list<T>` | Homogeneous. `[]` takes the type the target asks for. |
| `map<text, V>` | Keyed by text. |
| `Buffer<T>(n)` | Fixed-length packed array of `u8`, `int` (`i64`), `f32` or `f64`. There is no `i32`. |
| `T?` | Nullable. Use `?.` and `??`. |
| `dynamic` | The escape hatch. There is no `any`. |

- Convert numbers explicitly: `x as f32`, `x as float`, `x as int`. A value assigned to an `int` does not turn `/` into integer division.
- Anonymous objects need `new { ... }`. Braces after `=>` are always a block.
- Strings interpolate with `$"total={n}"`.

```hor
shape Item { name: text, price: int = 0 }
enum Order { wait, hit(power: int) }
union Shot { circle(radius: float), blank }

class Counter {
    var total: int = 0;
public:
    func add(v: int) { total += v; }
    func get(): int => total;
}

func power_of(o: Order): int => o switch {
    wait => 0,
    hit(p) => p,
};

func area(s: Shot): float => s switch {
    circle(r) => 3.14 * r * r,
    blank => 0.0,
};

func main(args: list<text>): int {
    let item = Item { name: "coin", price: 5 };
    let dear = item with { price: 9 };
    let c = Counter();
    c.add(dear.price);
    println($"{c.get()} {power_of(Order.hit(7))} {area(Shot.blank)}");
    0
}
```

## Mistakes to avoid

1. **A bare `if`/`else` cannot be a function's last expression** (`T010 missing result`). Use early `return`, or `func f(x: int): int => if (x < 0) { 0 } else { x };`, or bind it with `let` first.
2. **Lists have only `push`, `pop`, `len`, `filter`, `map`, indexing and `[^1]`.** There is no `remove`, `insert`, `contains` or `sort`; calling one faults with `V004`. Use `core.list.slice`, `concat` and `reverse`, or move the last item into the hole and `pop`.
3. **Text has only `.length`.** Call `core.text.split`, `contains`, `trim`, `upper`, `lower`, `slice` and `join`.
4. **There is no `math.clamp`, `math.min` or `math.max`.** Write small functions.
5. **`println` cannot print vectors, buffers or unit values.** Print their lanes or convert them first.
6. **A frozen list supports only `len` and indexing.** `for x in` over it faults with `V002`; loop with `for i in 0..xs.len`.
7. **`try ... else` hides faults.** While debugging, remove the `else` and read the error.

## Ten rules for speed

Only native-compiled functions get the large speed-up. A function compiles whole or stays on the VM. Details and measured examples are in [Performance and NativeAOT](references/performance-and-native-aot.md).

1. Put hot work in top-level `func`s or class methods, never in `behaviour` hooks, `thread func`s, lambdas or module-level code.
2. Type every parameter, field and result. No `dynamic`, no nullable parameters.
3. Keep `text`, `map`, `new { }`, interpolation and `println` out of hot functions.
4. Use `Buffer<T>` for numeric arrays and `list<T>` for typed collections.
5. Loop as `for i in 0..buf.len` so bounds checks disappear.
6. Allocate and `freeze` outside loops.
7. Do not mix `f32` and `f64` in one expression.
8. Keep `await`, `try`, closures (including `filter` and `map`), tuples and `with` out of hot functions.
9. Use `frozen list<T>` only on `thread func` parameters. On an ordinary function it forces the VM.
10. Measure: `hidl check --perf-report`, then `hidl bench --compare-aot`.

## Concurrency and waiting

- A `func` call passes lists and objects by reference.
- A `thread func` runs on a worker with its own heap. A `list<T>` argument is copied; a `frozen list<T>` is shared without copying. Workers run on the VM.
- Worker rules, checked at compile time: `C001` no ambient game state or live class instance as an argument, `C002` no captured mutable `var`, `C003` no engine, `net`, `http`, `ws` or `ffi` calls, `C004` no mutable module `var`, `C005` no `me`, `scene` or `world` inside.
- `par map(list, f)` fans out and returns results in order.
- `par for` runs **sequentially** when its body uses any outer local, including an output buffer (lint `P005`). Prefer `par map`.

```hor
thread func square(n: int): int => n * n;

func main(args: list<text>): int {
    let both = await all(square(2), square(3));
    let first = await race(square(4), square(5));
    let t = square(6);
    let v = try await t within 500ms else -1;
    await 10ms;
    println($"{both[0] + both[1]} {first} {v} {t.done}");
    println(par map([1, 2, 3], x => x * x));
    0
}
```

## Toolchain

The binaries are in `D:\Dev\rust\bin`. `INPUT` is a `.hor` file, a `project.hor` or a project folder.

| Task | Command |
|---|---|
| Type and isolation check | `hidl check INPUT` |
| Fail on warnings, JSON output | `hidl check --deny-warnings --message-format=json INPUT` |
| Native eligibility and lints | `hidl check --perf-report FILE.hor` |
| Run on the VM (the default) | `hidl run INPUT -- args` |
| Run with native code | `hidl run --aot INPUT -- args` |
| Run `test_*(): bool` functions | `hidl test INPUT` |
| Self-contained native executable, no source inside | `hidl build --aot INPUT -o app.exe` |
| Write a native image | `hidl build --emit-hni out.hni INPUT` |
| Compare VM and native speed (entry `main`) | `hidl bench --compare-aot FILE.hor` |
| Format, or check formatting | `hidl fmt FILE.hor`, `hidl fmt --check FILE.hor` |
| Structural diff | `hidl diff --structural before.hor after.hor` |
| Rust plugin | `hidl plugin new NAME`, `hidl plugin build NAME` |
| Run a game | `horizon-player --project DIR` |
| Run a game without a window | `horizon-player --project DIR --headless-ticks 300` |

`hidl run --jit` only verifies that native and VM results agree. It is not a faster run mode.

## Workflow for every change

1. `hidl check --deny-warnings .`
2. `hidl test .`, if there are tests.
3. For hot code, `hidl check --perf-report FILE.hor` on a file that resolves on its own.
4. Run it. For a game, run headless and search the output for `script fault`; the exit code is `0` even when a script faults.

## Reading diagnostics

| Prefix | Meaning |
|---|---|
| `L`, `P001`-`P006` as errors | Lexing and parsing (`error[P002]: Expected ';'`) |
| `R` | Names and visibility |
| `T` | Types. `T001` accidental `dynamic`, `T002` missing null check, `T003` unknown field, `T004` units, `T007` bad entry or path, `T009` literal out of range, `T010` type mismatch, `T014` implicit `dynamic` parameter |
| `C001`-`C005` | Worker isolation. `C005` is also used for command-line and manifest errors |
| `P` as warnings or info | Performance lints |
| `V` | Run-time faults. `V001` zero divisor, `V002` failed type guard or invalid operation, `V003` index, `V004` no such member, `V007` host function failed or denied |
