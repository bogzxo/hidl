# 7. A small program for the command line

HIDL isn't only for games. A program for the terminal reads files, starts other
programs and asks servers for something, and `hidl build` makes one file of it
that you can give to somebody else.

This one reads a table of what a shop sold and says what it earned the most with.

## The project

`hidl new Sales` makes the folder. Two files count here, and all of them are in
[`examples/sales`](../../examples/sales/scripts/Main.hor) as well:

```hor file=project.hor
project {
    name: "Sales",
    namespace: Sales,
    version: 1.0.0,
    entry: Sales.Main.main,
    typing: checked,
}
```

```hor file=scripts/Main.hor
namespace Sales.Main;

struct Sale { item: text, count: int, price: int }

func worth(sale: Sale): int => sale.count * sale.price;

func main(args: list<text>): int {
    if args.length == 0 {
        println("Which file? Write `sales FILE`");
        return 2;
    }
    let source = fs.try_read_text(args[0]);
    if source == null {
        println($"{args[0]} can't be read");
        return 1;
    }
    let sales: list<Sale> = csv.parse(source);
    for sale in sales.sort_by(sale => -worth(sale)) {
        println($"{core.text.pad_end(sale.item, 8)}{worth(sale)}");
    }
    0
}
```

The table lies beside them:

```csv file=sales.csv
item,count,price
rope,3,4
lamp,1,9
apple,12,2
```

What stands behind `--` is for the program:

```sh
hidl run . -- sales.csv
```
```text
apple   24
rope    12
lamp    9
```

- `args` are the words behind the name of the program. The name itself isn't one
  of them.
- `csv.parse` gives a list of what is written on the left. The first row has the
  names of the fields, and everything else has to fit them. For `twelve` instead
  of `12` it says `[2].count should be an int`, and the program ends with 1.
- The number `main` gives is the exit code. A script of the shell sees it, and
  everybody else takes 0 for a program that went well.

```sh fails
hidl run . -- none.csv
```
```text
none.csv can't be read
```

## When something can fail

A file may be missing and a server may be away. There are three ways to deal with
that, and the program above uses the first one:

- Many functions have a sister with `try_`, which gives `null` instead of an
  error: `fs.try_read_text`, `json.try_parse`, `toml.try_parse`.
- `try … else` goes around anything, as in
  `let count = try core.text.int(typed) else 0;`.
- `try { … } catch (error) { … }` does something else instead, and
  `error.message` says what went wrong. `throw "The list is empty";` makes a
  function of yours fail in the same way.

Without any of them the program ends there and says what was wrong, and where. For a
small program that is often the best it can do.

## Ask a server

```hor check
struct Release { tag_name: text, published_at: text = "" }

func main(args: list<text>): int {
    if args.length == 0 { return 2; }
    let address = $"https://api.github.com/repos/{args[0]}/releases/latest";
    let answer = try http.get(address, { "user-agent": "newest" }) else null;
    if answer == null {
        println("Nobody answers there");
        return 1;
    }
    if !answer.ok {
        println($"The server says {answer.status}");
        return 1;
    }
    let newest: Release = answer.json();
    println($"{args[0]} is at {newest.tag_name}");
    0
}
```

`http.get` gives an `HttpResponse`. Type `answer.` in an editor and you see what
it has: `status`, `ok`, `headers`, `body`, `bytes` and `json()`. A server that
says no has still answered, so ask for `ok`. `try` is only for one that doesn't
answer at all.

`http.post_json(address, value)` sends something, `http.download(address, path)`
puts the answer into a file, and `http.serve` is a server of your own.

## Files, folders and other programs

```hor run
func main() {
    let folder = path.join(fs.temp_dir(), "hidl-guide");
    fs.mkdir_all(folder);
    fs.write_text(path.join(folder, "a.txt"), "one\ntwo\n");
    fs.write_text(path.join(folder, "b.md"), "three");

    for file in fs.glob(path.join(folder, "*.txt")) {
        println($"{path.basename(file)} has {fs.read_lines(file).length} lines");
    }
    for entry in fs.walk(folder) {
        println($"{path.basename(entry.path)} has {entry.size} bytes");
    }
    fs.remove_dir(folder, true);
}
```
```text
a.txt has 2 lines
a.txt has 8 bytes
b.md has 5 bytes
```

```hor check
func main(): int {
    let changed = process.run("git", ["status", "--short"]);
    if !changed.ok {
        println(changed.stderr);
        return changed.status;
    }
    println($"{core.text.split(changed.stdout, "\n").length - 1} files are changed");
    0
}
```

`process.run` waits until the other program ends and keeps what it wrote. Each
word of the command is a text of its own, so a name with blanks in it needs no
quotes.

## Give it away

`hidl build -o sales` makes `sales.exe`, or `sales` on Linux and macOS. It runs
where there is no HIDL, and it has no source in it:

```text
> sales sales.csv
apple   24
rope    12
lamp    9
```

Everything the library has is on [its own page](../spec/v1/library.md). For what
it lacks there are [plugins in Rust](../../.agents/skills/hidl/references/plugins.md).
