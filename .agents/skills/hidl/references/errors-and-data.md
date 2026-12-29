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

| Case | Pattern |
| --- | --- |
| Expected absence | Nullable return `T?` with `return null;` |
| Invalid user input | `if` check with a clear message |
| Multiple distinct failure reasons | [Union](language.md) result (`union Opened { account(number: int), refused(why: text) }`) |
| External failure with a single fallback | `try … else value` |
| External failure needing diagnostics | `try { } catch (error) { }` (`error.message`, `code`, `file`, `line`) |
| Unreachable bug condition | `assert` or a [contract](rules-and-tests.md) |

Uncaught errors print message, file, and line and exit with code `1`—avoid wrapping everything in `try` while debugging.

## Typed parsing (JSON, TOML, CSV, HOR)

Annotate the destination variable so the parser validates every field and reports exact paths such as `items[2].name is missing`.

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

- Fields with defaults or `?` are optional in serialized data.
- Unknown input fields are silently dropped unless the struct ends with `...` (which preserves them for `json.stringify`).
- Enum values serialize as variant name strings (for example, `"created"`).
- `toml.parse` and `csv.parse` follow the same typed-target rules, and `hor.save(path, value)` / `hor.load(path)` store native HIDL data.
- Convert numeric durations explicitly after parsing (`length_ms: int`, then `song.length_ms * 1ms`).

## CSV tables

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

- `json.write_file` and `fs.write_text(path, text, true)` write atomically so partial files never occur.
- `fs.try_read_text(path)` returns `null` when a file cannot be read.
- Relative paths resolve against the process working directory.
- When `uses: […]` is set in `project.hor`, only listed capabilities are available (`fs`, `net`, `process`, `env`, `clock`, `entropy`, `ffi`, `ui`).
- `fs.read_lines` handles `\n` and `\r\n` and throws on invalid UTF-8 (for arbitrary encodings, read raw bytes with `fs.read_bytes` and decode slices with `try compress.to_text(bytes) else …`).

## Regex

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

- Escape backslashes twice in string literals (`\\d`).
- `found.groups` is 0-indexed from the first capture group (unmatched optional groups are `null`), and `found.text` is the full match.
- Prefer `core.text.split` over regex when scanning thousands of lines.

## CLI arguments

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

- `hidl run . -- report --json` forwards arguments after `--` to `main(args: list<text>)`, and `main`'s `int` return is the exit code.
- `println` writes to stdout, while an uncaught `throw` writes to stderr with exit code `1` (use `throw` when stdout is machine-parsed).

## Processes, stdin and time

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

`time.parse_iso` validates calendar dates without manual month tables:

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

- Pass each subprocess argument as its own list element without shell quoting.
- Full module references: [lib-data.md](lib-data.md) and [lib-system.md](lib-system.md).
