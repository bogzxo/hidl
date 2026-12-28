# The HIDL guide

HIDL is the language of games made with Horizon. It has types, it looks like
the C family, and it changes while the game runs: you save a script and the
running game goes on with the new one.

This guide is for people who have written some C, C++, C#, Java, JavaScript or
Rust. It starts with one line and ends with a small 2D game, a small 3D game
and an app with a window. Read it from the front, each chapter uses the ones before it.

1. [The first script](1-first-script.md): values, functions, loops, lists
2. [Your own types](2-types.md): structs, enums, unions, classes, null
3. [Time, tasks and many files](3-time-and-files.md): waiting, threads, projects
4. [A small 2D game](4-game-2d.md): scenes, prefabs, behaviours, a HUD
5. [A small 3D game](5-game-3d.md): a character, a camera, rays, contacts
6. [Finding mistakes, and giving the game away](6-debug-and-publish.md)
7. [A small program for the command line](7-program.md): files, CSV, a web
   request. It needs only the first three
8. [An app with a window](8-app.md): a class, a layout, fields, questions. It
   needs only the first three as well

To look something up:

- [Everything the engine gives a script](reference.md): components, `me`,
  `input`, the names of the keys
- [The standard library](../spec/v1/library.md)
- [The specification](../spec/v1/README.md), for the exact rules

Every example here is run by a test, and what stands below it is what it
prints. If you find one that does something else, that is a fault of ours.

## Coming from another language

| You know | In HIDL |
| --- | --- |
| `int x = 3;` | `let x = 3;` or `let x: int = 3;` |
| A variable that changes | `var x = 3;` |
| `int add(int a, int b) { ... }` | `func add(a: int, b: int): int { ... }` |
| `for (int i = 0; i < 10; i++)` | `for i in 0..10` |
| `for (int i = 1; i <= 10; i++)` | `for i in 1 to 10` |
| `x++` | `x += 1` |
| `switch`, `case 1: case 2:`, `1 \| 2 =>` | `match`, which gives a value, and `1, 2 => …` |
| `{total:F2}`, `{total:.2f}`, `total.toFixed(2)` | `{core.text.to_fixed(total, 2)}` |
| `string` | `text`, always in double quotes |
| `$"{x}"`, `` `${x}` ``, `format!("{x}")` | `$"{x}"` |
| `List<int>`, `Vec<i32>`, `int[]` | `list<int>` |
| `using Id = int;`, `typedef int Id;` | `type Id = int;` |
| `Dictionary<string, int>` | `map<text, int>` |
| `null` everywhere | Only in a type with `?`, as `text?` |
| `(float) x` | `x as float` |
| `JsonSerializer.Deserialize<Save>(text)`, `serde_json::from_str` | `let save: Save = json.parse(text);` |
| `assert!(x)`, `Debug.Assert(x)` | `assert x;` |
| `@pytest.mark.parametrize`, `[TestCase(…)]`, `proptest!` | `test "…" (n: int in 1 to 9) { … }` |
| `pre (n > 0)`, `Contract.Requires(n > 0)`, `[Range(0, 100)]` | `requires n > 0`, `n: int in 0 to 100` |
| Conditions such as `if (count)` | `if count > 0`, a condition is a `bool` |
