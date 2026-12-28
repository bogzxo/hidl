# HIDL guide

HIDL is a statically typed, C-family scripting language for the Horizon engine with hot reload while games and apps run. This guide targets developers familiar with C, C++, C#, Java, JavaScript, or Rust.

## Chapters

1. [First script](1-first-script.md): variables, numbers, functions, control flow, lists, maps, diagnostics
2. [Types and contracts](2-types.md): structs, enums, unions, classes, null safety, contracts, vectors
3. [Concurrency, errors, projects, and tests](3-time-and-files.md): `await`, tasks, `once`/`when`, `on change`, worker threads, JSON, projects, tests
4. [2D game](4-game-2d.md): scenes, prefabs, behaviours, play-mode tests, HUD, menus, saves
5. [3D game](5-game-3d.md): 3D characters, physics, animation, ragdolls, navmesh, particles, weather, water, fracture
6. [Debugging, hot reload, and publishing](6-debug-and-publish.md): breakpoints, time-travel, hot reload, `@if`, publishing
7. [Command-line programs](7-program.md): CSV, HTTP, WebSockets, filesystem, subprocesses, standalone builds (requires chapters 1–3)
8. [Desktop apps](8-app.md): state classes, layouts, two-way bindings, async dialogs, themes, hot reload (requires chapters 1–3)

## References

- [Engine API reference](reference.md): input actions, lifecycle hooks, 2D/3D components, layout elements
- [Standard library](../spec/v1/library.md): built-in functions and modules
- [Language specification](../spec/v1/README.md): complete syntax, typing, and runtime rules

Automated tests run every `hor run` example in this guide against its printed output.

## Quick comparison

### Declarations and control flow

| C# / Rust / C++ | HIDL |
| --- | --- |
| `int x = 3;` / `let x = 3;` | `let x = 3;` or `let x: int = 3;` |
| Mutable variable | `var x = 3;` |
| `int add(int a, int b) { ... }` | `func add(a: int, b: int): int { ... }` |
| `for (int i = 0; i < 10; i++)` | `for i in 0..10` |
| `for (int i = 1; i <= 10; i++)` | `for i in 1 to 10` |
| `x++` | `x += 1` |
| `switch` / `match` | `match` (expression), multi-pattern `1, 2 => ...` |
| `if (count)` | `if count > 0` (conditions require `bool`) |

### Strings, collections, and null safety

| C# / Rust / C++ | HIDL |
| --- | --- |
| `string` | `text` (double quotes) |
| `$"{x}"` / `format!("{x}")` | `$"{x}"` |
| `{total:F2}` / `{total:.2f}` | `{core.text.to_fixed(total, 2)}` |
| `List<int>` / `Vec<i32>` | `list<int>` |
| `Dictionary<string, int>` | `map<text, int>` |
| Nullable reference | `text?` (`null` disallowed without `?`) |

### Types, assertions, and contracts

| C# / Rust / C++ | HIDL |
| --- | --- |
| `using Id = int;` / `type Id = i32;` | `type Id = int;` |
| `(float) x` / `x as f64` | `x as float` |
| `JsonSerializer.Deserialize<Save>(s)` / `serde_json::from_str` | `let save: Save = json.parse(s);` |
| `assert!(x)` / `Debug.Assert(x)` | `assert x;` |
| `proptest!` / `[TestCase(...)]` | `test "..." (n: int in 1 to 9) { ... }` |
| `Contract.Requires(n > 0)` / `[Range(0, 100)]` | `requires n > 0`, `n: int in 0 to 100` |
