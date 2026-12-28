---
name: hidl
description: Load before reading or writing HIDL (.hor files): types, functions, contracts, tests, async, errors, files, HTTP, windows, plugins, and hidl check/fmt/test/run/build. For Horizon games, also load horizon-games.
---

# HIDL

Statically typed C-like language for CLI tools, servers, desktop apps, and Horizon games. Every example here runs against this compiler—trust `hidl check` over assumptions from C# or Rust.

## Load only what you need

| Read | For |
| --- | --- |
| [language.md](references/language.md) | Structs, enums, unions, classes, interfaces, generics, null, lists, maps, text, numbers |
| [rules-and-tests.md](references/rules-and-tests.md) | Unit/property tests, range types, `requires`, `ensures`, `invariant`, `assert` |
| [time-and-tasks.md](references/time-and-tasks.md) | `await`, `async func`, `thread func`, `par map`, `once`, `when`, `on change` |
| [errors-and-data.md](references/errors-and-data.md) | `try`/`catch`, JSON, TOML, CSV, files, regex, CLI args, processes, time |
| [windows.md](references/windows.md) | Desktop GUI apps (`ui.run`, `.layout.hor`, dialogs, headless `HORIZON_STEPS`) |
| [web.md](references/web.md) | HTTP clients, HTTP servers, WebSockets |
| [speed.md](references/speed.md) | `--perf-report`, AOT/SIMD rules, `Buffer<f32>`, `hidl bench` |
| [plugins.md](references/plugins.md) | Native Rust `cdylib` plugins and `ffi` |
| [project.md](references/project.md) | `project.hor`, `@if`, visibility, dependencies, CLI flags |
| [mistakes.md](references/mistakes.md) | Diagnostic codes and common traps |

Library reference (search by symbol instead of reading whole; in Hex use the `docs` tool): `lib-values` (math, random, text, list, map, color, format), `lib-data` (json, hor, toml, csv, regex, crypto, compress, archive, path, fs, time, log), `lib-system` (process, env, net, http, ws, ffi, ui), `lib-types` (library types and collection/task/buffer members).

## CLI workflow

- `hidl new Name` scaffolds a project (single scripts need none: `hidl run hello.hor`).
- `hidl check .` validates all files and suggests fixes.
- `hidl test .` runs tests (`--only word` filters by name).
- `hidl run . -- Dune 5` runs `main` with CLI arguments.
- `hidl fmt .` formats all files.
- `hidl build . -o shelf` compiles a standalone native executable.
- Keep pure logic in testable value-returning functions and I/O in `main`.

## Complete project

```hor file=project.hor
project {
    name: "Shelf",
    namespace: Shelf,
    version: 0.1.0,
    entry: Shelf.Main.main,
    typing: strict,
    uses: [fs],
}
```

```hor file=scripts/Books.hor
namespace Shelf.Books;

type Stars = int in 0 to 5;

enum Shelf { unread, reading, done }

struct Book {
    title: text,
    stars: Stars = 0,
    shelf: Shelf = unread,

    line: text => $"{title}, {stars} stars";
}

/// The book with the most stars, the first one of several.
func best(books: list<Book>): Book? => books.max_by(book => book.stars);

/// The same list with `book` in place of the one with its title.
func with_book(books: list<Book>, book: Book): list<Book>
    requires book.title.length > 0
{
    var all = books.filter(other => other.title != book.title);
    all.push(book);
    all
}

test "nothing is the best of nothing" { assert best([]) == null; }

test "a book is on the shelf once" (first: Stars, second: Stars) {
    let books = with_book([Book { title: "Dune", stars: first }], Book { title: "Dune", stars: second });
    assert books.length == 1;
    assert best(books)?.stars == second;
}
```

```hor file=scripts/Main.hor
namespace Shelf.Main;
using Shelf.Books;

const FILE = "books.json";

func main(args: list<text>): int {
    var books: list<Book> = fs.exists(FILE) ? json.read_file(FILE) : [];
    if args.length == 2 {
        let stars = try core.text.int(args[1]) else -1;
        if args[0] == "" || !(stars in 0 to 5) {
            println("Usage: shelf TITLE STARS, with 0 to 5 stars");
            return 2;
        }
        books = with_book(books, Book { title: args[0], stars: stars, shelf: done });
        json.write_file(FILE, books, true);
    }
    for book in books { println(book.line); }
    0
}
```

```sh
hidl test .
```
```text
2 passed
```

```sh
hidl run . -- Dune 5
```
```text
Dune, 5 stars
```

`namespace` declares a file's namespace, `using` imports another namespace, files sharing a namespace see each other directly, and `main` returns the process exit code.

## Core syntax

```hor run
const LIMIT = 3;

func shout(words: text, times: int = 1): text {
    var all = "";
    for i in 0..times { all += words; }
    $"{all}!"
}

func size(n: int): text => match n {
    0 => "none",
    1 => "one",
    _ when n > 100 => "too many",
    _ => "some",
};

func main() {
    let name: text? = null;
    println(shout("ha", times: 2) + (name ?? "nobody"));
    if LIMIT > 2 && name == null { println(size(7)); }
    let ages: map<text, int> = { "Ann": 30 };
    for who, age in ages { println($"{who} is {age}"); }
    println([3, 1, 2].filter(n => n > 1).map(n => n * 10));
    println($"{7 / 2} {7 / 2.0} {2 * 45deg} {vec2(3, 4) * 2}");
}
```
```text
haha!nobody
some
Ann is 30
[30, 20]
3 3.5 90deg vec2(6, 8)
```

- Conditions omit parentheses, blocks require braces, and inline conditionals use `a ? b : c`.
- The final expression without `;` is the return value (`return` exits early).
- `let` is immutable, `var` is mutable, and `const` defines file-level constants.
- Statements end with `;`, while struct/map/project entries use `name: value` separated by `,`.
- `0..n` is half-open (excludes `n`), and `1 to n` is inclusive.

## Feature selection

| Feature | Use when | Avoid when |
| --- | --- | --- |
| `struct` | Value data updated via `x with { field: v }` | Multiple owners must observe mutations |
| `class` | Shared mutable state with `public:` members | Plain data storage |
| `enum`, `union`, `match` | Closed set of variants with exhaustiveness checks | Encoding variants as strings or integers |
| `int in 0 to 5`, `type Stars = …` | Out-of-range values indicate a code bug | User or file input (validate with `if`) |
| `requires`, `ensures`, `invariant` | Contracts beyond the type system | Repeating the statement directly below |
| `T?` and `null` | Expected absence | Failure paths that should `throw` |
| `try … else v` | Single fallback value suffices | Caller needs the error (`try { } catch (e) { }`) |
| `await f()` | Caller depends on the result | |
| `async func` | Background task that can pause or stop | Caller always awaits immediately (use `func`) |
| `thread func` | Multi-millisecond CPU work, large files, hashing (combine with `await all(…)`) | Small loops or HTTP (`http.get` suspends only its caller) |
| `once`, `when` | First-time or rising-edge triggers in repeated code | One-time checks (use `if`) |
| `on change x(old)` | Multiple sites assign a variable | Single assignment site |
| `test "…" (n: int in 0 to 9)` | Universal property checks | Concrete single-case tests |

## High-frequency traps

| Wrong | Right |
| --- | --- |
| `if (a) x = 1;`, `x++`, `for (int i = 0; …)` | `if a { x = 1; }`, `x += 1`, `for i in 0..n` |
| `if a { 1 } else { 2 }` for one value | `a ? 1 : 2` |
| `list.contains(x)`, `map.has(k)`, `text.includes(…)` | `x in list`, `k in map`, `"an" in "Anna"` |
| `ages["Zed"] + 1` | `(ages["Zed"] ?? 0) + 1` |
| `s.split(",")`, `xs.sort()`, `n.toString()` | `core.text.split(s, ",")`, `core.list.sort(xs)`, `$"{n}"` |
| `list1 == list2` | `core.list.equal(list1, list2)` |
| `Mood m = Mood.calm;` | `let m: Mood = calm;` (prefix enum only when type is unknown) |
| `let x: f32 = some_float;` | `some_float as f32` (`int` and `f32` widen to `float` implicitly) |
| `sleep(2000)` | `await 2s` |

Full error list: [mistakes.md](references/mistakes.md).
