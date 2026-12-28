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
  of `12` it says `[2].count must be an int, found "twelve"`, and the program ends with 1.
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

Only the function that asked waits for the answer. The rest of the program goes
on, such as its window or a server of its own. Several can be asked at the same
time, and one that takes too long can be given up:

```hor check
func fastest(first: text, second: text): HttpResponse => await race(http.get(first), http.get(second));

func titles(address: text) {
    let (songs, albums) = await all(http.get($"{address}/songs"), http.get($"{address}/albums"));
    let news = try await http.get($"{address}/news") within 3s else null;
    println($"{songs.status} {albums.status} {news?.status}");
}
```

`http.post_json(address, value)` sends something, `http.download(address, path)`
puts the answer into a file, and `http.serve` is a server of your own.

## A connection that stays open

A web socket is a connection over which both sides send whenever they want to.

```hor check
func main() {
    let socket = await ws.connect("wss://example.com/live");
    socket.send("hello");
    while true {
        let message = await socket.receive();
        if message == null { break; }
        println(message.text);
    }
    println(match socket.state {
        lost => "The connection broke",
        failed => $"Something went wrong, {socket.reason}",
        _ => "The server said goodbye",
    });
}
```

`send` never waits. A text goes as a text, a `Buffer<u8>` as bytes and everything else as JSON.
`await socket.receive()` gives the next message, and `null` when the connection is over.
`state` says how it ended. If nobody answers at all, `ws.connect` fails like `http.get`.

A route of `http.serve` that begins with `WS` gets such a socket for each client:

```hor check
struct Line { who: text, words: text }

var everybody: list<WebSocket> = [];

func main() {
    http.serve("127.0.0.1:8080", new {
        "GET /": req => http.file_response("pages/chat.html"),
        "WS /chat": socket => chat(socket),
    });
    println("Open http://127.0.0.1:8080 in two windows");
}

func chat(socket: WebSocket) {
    everybody.push(socket);
    while true {
        let message = await socket.receive();
        if message == null { break; }
        let line: Line? = try message.json() else null;
        if line == null { continue; }
        for other in everybody { other.send(line); }
    }
    everybody = everybody.filter(other => other != socket);
}
```

Anybody can send anything over a network. `let line: Line?` takes only what is a `Line`, and
the `try` leaves out the rest. The connection ends when the function of the route does.

In the page of the server `new WebSocket(`ws://${location.host}/chat`)` is the other side.
Pages of other servers may not connect, unless `server.cors("https://example.com")`
allows it. The terminal says when somebody was refused.

A game has `ws.connect` too, if its `project.hor` says `uses: [net]`. What came since the last
tick is there at the start of the next one. A game has no `http.serve`. It may lose the connection at any
time, for example when you go back in time in Hex, so begin anew when `receive()` gives `null`.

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
