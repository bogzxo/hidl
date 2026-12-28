# Errors, files and data

## Errors

```hor run
func half(n: int): int {
    if n % 2 != 0 { throw $"{n} has no half"; }
    n / 2
}

func main() {
    println(try half(5) else 0);
    println(try half(5) catch (error) error.code);
    try {
        println(half(4));
        println(half(5));
    } catch (error) {
        println($"{error.message}, line {error.line}");
    }
}
```
```text
0
V010
2
5 has no half, line 2
```

| Something | Write |
| --- | --- |
| Is often missing | A result with `?` and `return null;` |
| Was entered wrong | `if` and a message to the person |
| Can be refused for several reasons that the caller tells apart | A [union](language.md) as the result: `union Opened { account(number: int), refused(why: text) }` |
| Failed outside of the program, and a value can replace it | `try … else value` |
| Failed, and the reason matters | `try { } catch (error) { }` with `error.message`, `code`, `file`, `line` |
| Must never happen | `assert` or a [rule](rules-and-tests.md) |

Without a `try` the program ends with the message, file and line, and exit code 1. For a small tool that is often best. Leave `try` out while you search for an error.

## Data as text

Write the type in front of what is parsed. Then every value is checked, and an error names the place, as in `items[2].name is missing`.

```hor run
struct Score { name: text, points: int = 0, best: duration? }

struct Save { level: int, scores: list<Score> = [] }

func main() {
    let kept = json.stringify(Save { level: 3, scores: [Score { name: "Ann", best: 90s }] });
    println(kept);
    let save: Save = json.parse(kept);
    println(save.scores[0].name);
    let broken: Save? = json.try_parse("{ \"level\": \"three\" }");
    println(broken == null);
    println(try (json.parse("{}") as Save).level catch (error) error.message);
}
```
```text
{"level":3,"scores":[{"name":"Ann","best":"90000ms","points":0}]}
Ann
true
json.parse: level is missing
```

- A field with a value or a `?` may be missing in the text. A field that the struct doesn't have is left out without a
  message. With `...` at the end of the struct it is kept, and written again by `json.stringify`.
- A case of an enum is its name, `"created"`.
- `toml.parse` and `csv.parse` work in the same way. `hor.save(path, value)` and `hor.load(path)` keep a value as HIDL data.
- A number for a time needs its unit: read `length_ms: int`, then `song.length_ms * 1ms`.

## Tables

```hor run
struct Sale { item: text, count: int, price: float }

func main() {
    let sales: list<Sale> = csv.parse("item,count,price\nrope,3,4.5\nlamp,1,20\n");
    let by_worth = sales.sort_by(sale => -(sale.count * sale.price));
    for sale in by_worth {
        println($"{core.text.pad_end(sale.item, 8)}{core.text.pad_start(core.text.to_fixed(sale.count * sale.price, 2), 8)}");
    }
}
```
```text
lamp       20.00
rope       13.50
```

## Files

```hor run
struct Settings { theme: text = "dark", size: int = 12 }

func load(file: text): Settings => fs.exists(file) ? json.read_file(file) : Settings {};

func main() {
    let folder = path.join(fs.temp_dir(), "hidl-skill");
    fs.mkdir_all(folder);
    let file = path.join(folder, "settings.json");
    json.write_file(file, load(file) with { size: 14 }, true);
    println(load(file));

    fs.write_text(path.join(folder, "notes.txt"), "one\ntwo\n");
    for found in fs.glob(path.join(folder, "*.txt")) {
        println($"{path.basename(found)} has {fs.read_lines(found).length} lines");
    }
    fs.remove_dir(folder, true);
}
```
```text
Settings { theme: "dark", size: 14 }
notes.txt has 2 lines
```

- `json.write_file` replaces a file in one step, so it is never half written. `fs.write_text(path, text, true)` does so for text.
- `fs.try_read_text(path)` returns `null` if the file can't be read.
- A relative path begins at the folder in which the program was started.
- With `uses: […]` in `project.hor` only what it names is there: `fs`, `net`, `process`, `env`, `clock`, `entropy`, `ffi`, `ui`.

- `fs.read_lines` takes `\n` and `\r\n` as the end of a line, and throws if one byte isn't UTF-8. For a file from elsewhere there is `fs.read_bytes`,
  and `try compress.to_text(bytes) else …` for each part.

## Patterns

```hor run
struct Request { path: text, status: int }

/// `null` for a line that isn't a request.
func request_of(line: text): Request? {
    let found = core.regex.captures("\"GET ([^ ?]+)[^\"]*\" (\\d{3})", line);
    if found == null { return null; }
    Request { path: found.groups[0] ?? "", status: try core.text.int(found.groups[1] ?? "") else 0 }
}

func main() {
    println(request_of("\"GET /shop?page=2 HTTP/1.1\" 200"));
    println(request_of("no request"));
}
```
```text
Request { path: "/shop", status: 200 }
null
```

A backslash is written twice. `groups` begins with the first bracket, and one that took no part is `null`. `found.text` is all that matched. For thousands of lines `core.text.split` is faster.

## Arguments of a program

```hor run
struct Options { files: list<text> = [], from: text? = null, is_json: bool = false }

/// Throws a message for a wrong option.
func options_of(args: list<text>): Options {
    var options = Options {};
    var i = 0;
    while i < args.length {
        match args[i] {
            "--json" => { options = options with { is_json: true }; },
            "--from" => {
                i += 1;
                if i == args.length { throw "--from needs a day, such as 2026-12-01"; }
                options = options with { from: args[i] };
            },
            _ => {
                if core.text.starts_with(args[i], "--") { throw $"There is no option {args[i]}"; }
                options.files.push(args[i]);
            },
        }
        i += 1;
    }
    options
}

func main() {
    println(options_of(["report", "--from", "2026-12-01", "--json"]));
    println(try options_of(["--jsn"]).from catch (error) error.message);
}
```
```text
Options { files: ["report"], from: "2026-12-01", is_json: true }
There is no option --jsn
```

`hidl run . -- report --json` passes on what stands behind `--`. The result of `main` is the exit code. `println` writes to stdout. Only an error that nobody
catches goes to stderr, with exit code 1: `throw` instead of `println` where another program reads the output.

## Other programs, input, time

```hor check
func main(): int {
    let changed = process.run("git", ["status", "--short"]);
    if !changed.ok {
        println(changed.stderr);
        return changed.status;
    }
    print("Name? ");
    let name = read_line() ?? "";
    let start = time.instant_ns();
    println($"{name}: {core.text.split(changed.stdout, "\n").length - 1} files, {time.format(time.now_ms(), "%Y-%m-%d")}");
    println($"{core.text.to_fixed(time.elapsed_ms(start), 1)} ms");
    0
}
```

`time.parse_iso` knows the calendar, so a day needs no table of months:

```hor run
/// Whether there is such a day, written as 2026-02-28.
func is_day(day: text): bool {
    let same = try time.format(time.parse_iso($"{day}T00:00:00Z"), "%Y-%m-%d") else "";
    same == day
}

func main() {
    println(is_day("2024-02-29"));
    println(is_day("2026-02-31"));
}
```
```text
true
false
```

Each argument of a program is a text of its own and needs no quotes. All functions: [lib-data.md](lib-data.md), [lib-system.md](lib-system.md).
