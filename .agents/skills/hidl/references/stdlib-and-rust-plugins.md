# Standard library and Rust plugins

For standalone programs run with `hidl`. **None of this library is available inside a Horizon game.**

The full developer guide is `D:\Dev\rust\hidl\docs\agent\runtime\std.md`. The function list comes from `hidl_std::catalog()`.

## Names

`core.json.parse`, `std.json.parse` and `json.parse` are the same function. Bare module names work for `math`, `json`, `hor`, `toml`, `csv`, `archive`, `compress`, `net`, `http`, `ws`, `fs`, `path`, `regex`, `crypto`, `time`, `env`, `process`, `ffi`, `log` and `random`, plus `print` and `println`. Reach `text`, `list`, `map`, `format` and `value` through `core.` or `std.`.

A failed call faults with `V007` and a message. Recover with `try call() else fallback`. Functions named `try_*` return `null` instead.

## Capabilities

| `uses:` name | Grants |
|---|---|
| (always) | `json`, `hor`, `toml`, `csv`, `compress`, `regex`, hashing and encoding, text-only `path`, in-memory `archive` |
| `fs` | `fs`, `path.absolute`, file functions of `json`, `hor`, `archive` |
| `net` | `net`, `http`, `ws` |
| `process` | `process` |
| `env` | `env` |
| `clock` or `time` | `time` |
| `entropy` or `random` | `crypto.uuid_v4`, `crypto.random_*` |
| `ffi` | `ffi` |
| `ui` | `core.ui` |

`http.download`, `http.file_response` and `server.static_dir` need both `net` and `fs`.

- A manifest with `uses:` grants exactly those names.
- A manifest without it grants **everything** on the machine of whoever runs the program. List only what is needed.
- `--sandbox` (on `run`, `test`, `debug`) grants only the pure modules.

## Core helpers

```hor
func main(args: list<text>): int {
    println(core.text.split("a,b", ","));
    println(core.text.join(["a", "b"], "/"));
    println(core.text.upper(core.text.trim(" hi ")));
    println(core.text.contains("hello", "ell"));
    println(core.text.slice("hello", 0, 4));
    println(core.list.concat([1], [2]));
    println(core.list.slice([1, 2, 3], 0, 2));
    println(core.list.reverse([1, 2]));
    let m: map<text, int> = { "a": 1 };
    m["b"] = 2;
    println(core.map.keys(m));
    println(core.map.contains(m, "a"));
    println(m["zz"] ?? 0);
    println(core.format.render("a={} b={}", [1, 2]));
    println(math.sqrt(2.0));
    println(random.unit(42, 0));
    log.info("done");
    0
}
```

## Data formats

`hor` writes HIDL data text and reads it back without running code. It handles structs, class data fields, enum values, vectors, `Buffer<u8>` and unit numbers.

```hor
struct Save { name: text, level: int = 1 }

class Player {
    var hp: int = 10;
public:
    func health(): int => hp;
}

func main(args: list<text>): int {
    let dir = path.join(fs.temp_dir(), "my_app");
    fs.mkdir_all(dir);

    // HIDL data
    let file = path.join(dir, "save.hor");
    hor.save(file, Save { name: "Ada", level: 3 });
    let back = hor.load(file);
    println(back.level);
    println(hor.encode_pretty(back));
    println(hor.try_load(path.join(dir, "missing.hor")) == null);
    let player = Player();
    hor.apply(player, hor.decode("new { hp: 4 }"));
    println(player.health());

    // JSON
    let doc = json.parse("{\"a\":{\"b\":[1,2]}}");
    println(json.get_path(doc, "/a/b/1"));
    println(json.stringify_pretty(doc));
    println(json.try_parse("{") == null);
    json.write_file(path.join(dir, "a.json"), doc, true);
    println(json.read_file(path.join(dir, "a.json")).a.b[0]);

    // TOML and CSV
    let config = toml.parse("[server]\nport = 8080\n");
    println(config.server.port);
    println(toml.stringify(config));
    let rows = csv.parse("name,qty\nbolt,4\n", new { headers: true });
    println(rows[0].name);
    println(csv.stringify(rows));
    0
}
```

Keep saved `.hor` data outside the project folder, or it is compiled as a module. To restore a class instance with its methods, construct one and call `hor.apply`.

## Compression and archives

Byte data is `Buffer<u8>`. Parameters that take bytes also take text.

```hor
func main(args: list<text>): int {
    println(compress.to_text(compress.gunzip(compress.gzip("hello"))));
    println(compress.to_text(compress.unlz4(compress.lz4("abc"))));
    println(compress.to_text(compress.unzlib(compress.zlib("abc"))));
    println(compress.to_text(compress.inflate(compress.deflate("abc"))));

    let root = path.join(fs.temp_dir(), "my_app_zip");
    let src = path.join(root, "src");
    fs.mkdir_all(src);
    fs.write_text(path.join(src, "x.txt"), "xx", true);

    let zip = path.join(root, "out.zip");
    archive.zip_dir(src, zip);
    println(archive.list_zip(zip));
    println(archive.read_zip_text(zip, "x.txt"));
    archive.unzip(zip, path.join(root, "unzipped"));

    let tgz = path.join(root, "out.tar.gz");
    archive.tar_gz_dir(src, tgz);
    println(archive.list_tar_gz(tgz));
    archive.untar_gz(tgz, path.join(root, "untarred"));

    let memory = archive.create_zip({ "a.txt": "A" });
    println(compress.to_text(archive.read_zip(memory)["a.txt"]));
    fs.remove_dir(root, true);
    0
}
```

Extraction refuses absolute paths, `..`, drive prefixes and links.

## Regex, crypto, paths

The argument order for regex is pattern, subject, replacement.

```hor
func main(args: list<text>): int {
    println(regex.is_match("^a+$", "aaa"));
    println(regex.find("\\d+", "ab12cd"));
    println(regex.captures("(\\d+)-(\\d+)", "3-4"));
    println(regex.replace_all("a", "banana", "o"));
    println(regex.split(",\\s*", "a, b"));

    println(crypto.sha256("abc"));
    println(crypto.blake3("abc"));
    println(crypto.hmac_sha256("key", "message"));
    println(crypto.base64_encode("hi"));
    println(compress.to_text(crypto.base64_decode("aGk=")));
    println(crypto.hex_encode("hi"));
    println(crypto.constant_time_eq("a", "a"));
    println(crypto.uuid_v4());
    println(crypto.random_int(1, 6));

    println(path.join_all(["a", "b", "c"]));
    println(path.basename("a/b.txt"));
    println(path.stem("a/b.txt"));
    println(path.ext("a/b.txt"));
    println(path.with_ext("a/b.txt", "md"));
    0
}
```

## Files, time, environment, processes

```hor
func main(args: list<text>): int {
    let file = path.join(fs.temp_dir(), "my_app_notes.txt");
    fs.write_text(file, "one\n", true);
    fs.append_text(file, "two\n");
    println(fs.read_lines(file));
    println(fs.exists(file));
    println(fs.stat(file));
    println(fs.try_read_text(file + ".missing") == null);
    fs.remove_file(file);

    let start = time.instant_ns();
    time.sleep_ms(5);
    println(time.elapsed_ms(start));
    println(time.now_iso());
    println(time.format(0, "%Y-%m-%d"));

    println(env.os());
    println(env.get("HOME") == null);
    println(env.args());

    let result = process.run("cmd", ["/C", "echo hi"], new { timeout_ms: 5000 });
    println(result.ok);
    println(result.stdout);
    0
}
```

`process.run` never uses a shell. Pass each argument separately. On Windows it refuses `.bat` and `.cmd` files. It returns `{ status, ok, stdout, stderr }`.

## TCP and UDP

```hor
func main(args: list<text>): int {
    let listener = net.tcp_listen("127.0.0.1:0");
    let client = net.tcp_connect(listener.local_addr(), 2000);
    let server = listener.accept(2000);
    client.write("ping\n");
    client.flush();
    println(server.read_line());
    server.write("pong");
    println(client.read_text(64));
    client.close();
    server.close();
    listener.close();

    let a = net.udp_bind("127.0.0.1:0");
    let b = net.udp_bind("127.0.0.1:0");
    a.send_to("datagram", b.local_addr());
    println(b.recv_from(64, 2000) != null);
    0
}
```

Handles belong to the thread that created them, so `net`, `http`, `ws` and `ffi` cannot be used in a `thread func` (`C003`).

## HTTP client

A response is `{ status, ok, headers, body, bytes }` with a `json()` method. An error status is a normal response with `ok` false.

```hor
func main(args: list<text>): int {
    let r = http.get("http://127.0.0.1:8080/health", new { "x-client": "demo" });
    println(r.status);
    println(r.body);
    let created = http.post_json("http://127.0.0.1:8080/api/items", new { n: 2 });
    println(created.json().n);
    let one = http.request(new {
        method: "GET",
        url: "http://127.0.0.1:8080/api/items/9",
        timeout_ms: 2000,
    });
    println(one.json().id);
    0
}
```

`ws.connect(url, headers?)` returns a socket with `send_text`, `send_bytes`, `recv(timeout_ms?)`, `ping` and `close`. `recv` returns `{ kind, text, bytes }` or `null`.

## HTTP server, handler mode

`http.serve` registers routes and returns. The server runs after `main` returns, until `http.stop_all()`.

```hor
func main(args: list<text>): int {
    http.serve("127.0.0.1:8080", new {
        "GET /api/items/:id": req => http.json_response(200, new { id: req.params.id }),
        "POST /api/items": req => http.json_response(201, req.json()),
        "GET /health": req => "ok",
        "GET /stop": req => { http.stop_all(); "bye" },
    });
    0
}
```

A handler returns a response, text (sent as plain text) or another value (sent as JSON with status 200). Patterns accept `:name` segments and a trailing `*rest`.

## HTTP server, polled mode

Use this when your program owns the loop.

```hor
func main(args: list<text>): int {
    let server = http.listen("127.0.0.1:8080");
    server.route("GET", "/api/items/:id", "get_item");
    server.cors("*");
    while (true) {
        let req = server.next_request(250);
        if (req == null) continue;
        if (req.route == "get_item") {
            server.respond(req.id, http.json_response(200, new { id: req.params.id }));
            break;
        }
    }
    server.close();
    0
}
```

Server limits: one event-loop thread, no write timeout (a slow reader delays others), no TLS, handlers cannot `await`, and `hidl test` does not serve. Put a TLS proxy in front of anything public.

## Rust plugins

A plugin is a Rust `cdylib`, so it can use any crates.io crate.

```text
hidl plugin new textkit      creates plugins/textkit/
hidl plugin build textkit    needs cargo; writes plugins/textkit.hor
hidl plugin list
```

Add the plugin to the manifest, and `ffi` to `uses` if `uses` is present:

```hor
project {
    name: "app",
    namespace: App,
    version: 1.0.0,
    entry: App.Main.main,
    typing: checked,
    rust_plugins: [textkit],
    uses: [ffi],
}
```

Add crates under `[dependencies]` in `plugins/textkit/Cargo.toml`, keeping the `hidl-plugin-sdk` line. In `src/lib.rs`:

```rust
use hidl_plugin_sdk::prelude::*;

fn slugify(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Text(slug::slugify(args.text(0)?)))
}

hidl_plugin! {
    name: "textkit",
    version: "0.1.0",
    functions: [
        slugify(title: text) -> text: "Lower-case, dash-separated form of a title.",
    ]
}
```

- Plugin types are `int`, `float`, `text`, `bool`, `bytes`, `list`, `map` and `dynamic`.
- Argument readers: `args.int(i)`, `float`, `boolean`, `text`, `bytes`, `list`, `map`.
- Result variants: `Value::Null`, `Bool`, `Int`, `Float`, `Text`, `Bytes`, `List`, `Map`.

Call it through the generated module (`using App.Plugins.textkit;`) or directly:

```hor
func main(args: list<text>): int {
    println(ffi.plugin("textkit").call("slugify", ["Hello, World!"]));
    0
}
```

The boundary is `HidlPluginV1`, ABI version 1. Values cross as JSON, so do not call a plugin in a tight loop: batch the work into one call. A plugin is native code with the full rights of the process. On Windows, a very deep project path can make the link step fail (`LNK1104`).
