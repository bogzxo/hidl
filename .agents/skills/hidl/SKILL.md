---
name: hidl
description: Load before reading or writing HIDL, files ending in .hor: types, functions, tests, async, errors, files, web, windows, plugins, and the commands hidl check, fmt, test, run and build. For a game with scenes, also load horizon-games.
---

# HIDL

HIDL is a statically typed language with C-like syntax for command line programs, servers, desktop applications and games. Every example here is checked and run with this version. Trust them more than your memory of other languages, and trust `hidl check` most.

## Workflow

1. `hidl new Shelf` makes a project. A single file needs none: `hidl run hello.hor`.
2. `hidl check .` finds errors in all files. A message says what to write instead.
3. `hidl test .` runs every `test`. `hidl test . --only stars` runs those with this word in their name.
4. `hidl run . -- Dune 5` runs `main` with these arguments.
5. `hidl fmt .` formats everything. Don't align by hand.
6. `hidl build . -o shelf` makes one executable that runs without HIDL.

Write rules as functions that take values and return values, and test those. Keep files, network and output in `main` or close to it.

## A program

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

`namespace` names a file, `using` brings in the names of another one. Files with the same `namespace` see each other without it. `main` returns the exit code.

## Syntax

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

- Conditions have no brackets, blocks always have braces. A single value is chosen with `a ? b : c`.
- The last expression of a function without `;` is its result. `return` leaves early.
- `let` can't be assigned again, `var` can, `const` is for fixed values of a file.
- Statements end with `;`. Entries in braces and brackets of data are separated by `,` and have a `:` after the name.
- `0..n` excludes `n`, `1 to n` includes it.

## Which feature for what

| Use | When | Not when |
| --- | --- | --- |
| `struct` | Data. Change it with `book with { stars: 4 }` | Several parts of the program must see a change |
| `class` | State that changes and is shared, with `public:` members | It only holds values |
| `enum`, `union` and `match` | A value is one of a few cases. `match` reports a missing case | A `text` or number stands for a case |
| `int in 0 to 5`, `type Stars = …` | A value outside is a mistake of the program | Input of a person or a file: test it with `if` |
| `requires`, `ensures`, `invariant` | A function or type has a rule that the types can't say | It would repeat the line below it |
| `Book?` and `null` | Something is often missing | Something must not happen: `throw` |
| `try … else value` | One replacement is enough | The reason matters: `try { } catch (error) { }` |
| `await f()` | The caller needs the result to go on | |
| `async func` | Something goes on beside its caller, and can be stopped | The caller waits for it anyway: a plain `func` |
| `thread func` | A calculation of more than some milliseconds, large files, hashing. Several at once with `await all(…)` | A small list, or a server: `http.get` holds up only its caller |
| `once`, `when` | Something happens at the first time, or each time that a condition becomes true | The condition is asked only once: `if` |
| `on change health(old)` | Several places assign a variable and something follows from it | Only one place assigns it |
| `test "…" (n: int in 0 to 9)` | A rule holds for all values | One example says it all |

## Often written wrong

| Wrong | Right |
| --- | --- |
| `if (a) x = 1;`, `x++`, `for (int i = 0; …)` | `if a { x = 1; }`, `x += 1`, `for i in 0..n` |
| `if a { 1 } else { 2 }` for one value | `a ? 1 : 2` |
| `list.contains(x)`, `map.has(key)`, `text.includes(…)` | `x in list`, `key in map`, `"an" in "Anna"` |
| `ages["Zed"] + 1` | `(ages["Zed"] ?? 0) + 1` |
| `words.split(",")`, `list.sort()`, `n.toString()` | `core.text.split(words, ",")`, `core.list.sort(list)`, `$"{n}"` |
| `list1 == list2` | `core.list.equal(list1, list2)` |
| `Mood mood = Mood.calm;` | `let mood: Mood = calm;`, with the enum's name only where no type is known |
| `let x: f32 = some_float;` | `some_float as f32`. An `int` or `f32` fits a `float` without it |
| `sleep(2000)` | `await 2s` |

More of them with their messages: [mistakes.md](references/mistakes.md).

## References

| Read | When you |
| --- | --- |
| [language.md](references/language.md) | Write structs, enums, unions, classes, interfaces, generics, lists, maps, text |
| [rules-and-tests.md](references/rules-and-tests.md) | Write tests, ranges, `requires`, `ensures`, `invariant`, `assert` |
| [time-and-tasks.md](references/time-and-tasks.md) | Wait, run things beside each other, use other cores, `once`, `when`, `on change` |
| [errors-and-data.md](references/errors-and-data.md) | Handle errors, read and write files, JSON, CSV, start other programs |
| [windows.md](references/windows.md) | Make an application with a window |
| [web.md](references/web.md) | Call a server, write one, use web sockets |
| [speed.md](references/speed.md) | Have a slow function, or much to calculate |
| [plugins.md](references/plugins.md) | Need something that only Rust can do |
| [project.md](references/project.md) | Set up `project.hor`, options, dependencies, builds |
| [mistakes.md](references/mistakes.md) | Get an error you don't understand |

The library is in `references/lib-*.md`: `lib-values` (math, random, text, list, map, color, format), `lib-data` (json, hor, toml, csv, regex, crypto, archives, files, paths, time, log), `lib-system` (process, env, net, http, ws, ffi), `lib-types` (the types that they return, and members of lists, maps, tasks and buffers). Search them for a name instead of reading them whole. In Hex the tool `docs` finds a function by its name.
