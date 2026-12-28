# 7. Command-line programs

HIDL builds standalone CLI tools and servers with filesystem, subprocess, HTTP, and WebSocket APIs. `hidl build` compiles them into single native executables.

## Project setup and CSV parsing

Run `hidl new Sales` to scaffold a project. The complete example also lives in [`examples/sales`](../../examples/sales/scripts/Main.hor):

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

```csv file=sales.csv
item,count,price
rope,3,4
lamp,1,9
apple,12,2
```

Pass program arguments after `--`:

```sh
hidl run . -- sales.csv
```
```text
apple   24
rope    12
lamp    9
```

- `args` contains command-line arguments without the executable name.
- `csv.parse` deserializes into the annotated `list<Struct>` type using the header row as field names. Invalid values throw with row index and field name (for example, `csv.parse: [2].count must be an int, found "twelve"`) and exit with `1`.
- `main`'s return value is the process exit code (`0` = success).

```sh fails
hidl run . -- none.csv
```
```text
none.csv can't be read
```

## Handling failures

Three patterns handle I/O and network errors:

- `try_*` variants return `null` instead of throwing (`fs.try_read_text`, `json.try_parse`, `toml.try_parse`).
- `try expr else fallback` provides a default value (`let count = try core.text.int(typed) else 0;`).
- `try { ... } catch (error) { ... }` inspects `error.message`; `throw "message";` raises a runtime error (`V010`).

Uncaught errors print diagnostic details to stderr and exit with `1`.

## HTTP requests

`http.get` performs an HTTP GET request and returns an `HttpResponse` (`status`, `ok`, `headers`, `body`, `bytes`, `json()`).

```hor check
struct Release { tag_name: text, published_at: text = "" }

func main(args: list<text>): int {
    if args.length == 0 { return 2; }
    let address = $"https://api.github.com/repos/{args[0]}/releases/latest";
    let answer = try http.get(address, { "user-agent": "newest" }) else null;
    if answer == null {
        println("No response");
        return 1;
    }
    if !answer.ok {
        println($"HTTP {answer.status}");
        return 1;
    }
    let newest: Release = answer.json();
    println($"{args[0]}: {newest.tag_name}");
    0
}
```

- Non-2xx HTTP status codes still return an `HttpResponse` (`answer.ok` is `false`); `try` catches transport failures.
- `http.get` suspends only the calling function; combine with `all`, `race`, and `within` for concurrency and timeouts:

```hor check
func fastest(first: text, second: text): HttpResponse => await race(http.get(first), http.get(second));

func titles(address: text) {
    let (songs, albums) = await all(http.get($"{address}/songs"), http.get($"{address}/albums"));
    let news = try await http.get($"{address}/news") within 3s else null;
    println($"{songs.status} {albums.status} {news?.status}");
}
```

Other helpers: `http.post_json(url, value)`, `http.download(url, path)`, and `http.serve(addr, routes)`.

## WebSockets

`ws.connect` opens a full-duplex WebSocket connection.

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
        lost => "connection lost",
        failed => $"error: {socket.reason}",
        _ => "closed",
    });
}
```

- `socket.send(value)` is non-blocking: `text` sends a text frame, `Buffer<u8>` sends binary, and other values serialize as JSON.
- `await socket.receive()` returns the next message, or `null` once closed. Inspect `socket.state` and `socket.reason` for close details.
- Connection failures throw, like `http.get`.

In `http.serve`, routes prefixed with `WS` accept WebSocket connections:

```hor check
struct Line { who: text, words: text }

var clients: list<WebSocket> = [];

func main() {
    http.serve("127.0.0.1:8080", new {
        "GET /": req => http.file_response("pages/chat.html"),
        "WS /chat": socket => chat(socket),
    });
    println("Listening on http://127.0.0.1:8080");
}

func chat(socket: WebSocket) {
    clients.push(socket);
    while true {
        let message = await socket.receive();
        if message == null { break; }
        let line: Line? = try message.json() else null;
        if line == null { continue; }
        for other in clients { other.send(line); }
    }
    clients = clients.filter(other => other != socket);
}
```

- Treat all network input as untrusted: deserialize with an explicit target type (`let line: Line? = try message.json() else null;`) and discard invalid payloads.
- The connection closes when the route handler returns.
- Browser clients connect via `new WebSocket(`ws://${location.host}/chat`)`. Cross-origin browser connections are refused (and logged to stderr) unless allowed via `server.cors("https://example.com")`.
- Games can use `ws.connect` when `project.hor` declares `uses: [net]`; incoming messages arrive at the start of the next tick. Games don't support `http.serve`. Handle reconnects when `receive()` returns `null` (including after time-travel in Hex).

## Filesystem and subprocesses

`fs` and `path` handle directories, files, globs, and recursive walks:

```hor run
func main() {
    let folder = path.join(fs.temp_dir(), "hidl-guide");
    fs.mkdir_all(folder);
    fs.write_text(path.join(folder, "a.txt"), "one\ntwo\n");
    fs.write_text(path.join(folder, "b.md"), "three");

    for file in fs.glob(path.join(folder, "*.txt")) {
        println($"{path.basename(file)}: {fs.read_lines(file).length} lines");
    }
    for entry in fs.walk(folder) {
        println($"{path.basename(entry.path)}: {entry.size} bytes");
    }
    fs.remove_dir(folder, true);
}
```
```text
a.txt: 2 lines
a.txt: 8 bytes
b.md: 5 bytes
```

`process.run(program, args)` runs a subprocess to completion and captures `ok`, `status`, `stdout`, and `stderr`. Arguments are passed as an array without shell quoting:

```hor check
func main(): int {
    let result = process.run("git", ["status", "--short"]);
    if !result.ok {
        println(result.stderr);
        return result.status;
    }
    println($"{core.text.split(result.stdout, "\n").length - 1} changed files");
    0
}
```

## Building a standalone executable

`hidl build -o sales` compiles a self-contained native executable (`sales.exe` on Windows, `sales` on Linux/macOS) with no source files and no `hidl` runtime dependency:

```text
> sales sales.csv
apple   24
rope    12
lamp    9
```

See the [standard library](../spec/v1/library.md) for all built-in modules, and [Rust plugins](../../.agents/skills/hidl/references/plugins.md) for native extensions.
