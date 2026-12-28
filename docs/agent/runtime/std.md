# The HIDL standard library

This is the developer guide to the system library in `hidl-std`. `core.md` in this folder
covers the older pure functions (`core.math`, `core.text`, `core.list`, `core.map` and so
on). The authoritative list of functions is `hidl_std::catalog()`; the signatures below
were taken from it.

## Reaching a function

All functions live under the sealed `core` namespace. Three spellings reach the same one,
and a declaration of your own with the same name always wins.

```hor check
func parse(source: text): bool {
    let canonical = core.json.parse(source);
    let alias = std.json.parse(source);
    let bare = json.parse(source);
    canonical == alias && alias == bare
}
```

Bare names exist for `math`, `json`, `hor`, `hidl`, `toml`, `csv`, `archive`, `compress`,
`net`, `http`, `ws`, `fs`, `path`, `regex`, `crypto`, `time`, `env`, `process`, `ffi`,
`log` and `random`, and for `print` and `println`. `text`, `list`, `map`, `format`,
`value` and `color` are reached through `core.` or `std.` only. A name that a host declares
as an effect keeps the host's meaning.

## Capabilities

A function exists in a machine only when every capability it needs was granted. Calling an
ungranted function faults at the call site, and `try ... else ...` recovers.

| Capability | Name in `uses` | Grants |
|---|---|---|
| none | | `json`, `hor`, `toml`, `csv`, `compress`, `regex`, hashing and encoding in `crypto`, lexical `path`, in-memory `archive` |
| `Fs` | `fs` | `fs`, `path.absolute`, the file functions of `json`, `hor` and `archive` |
| `Net` | `net` | `net`, `http`, `ws` (`http.download`, `http.file_response` and `server.static_dir` need `fs` too) |
| `Process` | `process` | `process` |
| `Env` | `env` | `env` |
| `Clock` | `clock` or `time` | `time` |
| `Entropy` | `entropy` or `random` | `crypto.uuid_v4`, `crypto.random_*` |
| `Ffi` | `ffi` | `ffi` |
| `Ui` | `ui` | `ui`, the windows of a program |

`log` is accepted in `uses` and ignored, because printing is always available.

A game has none of them, whatever its `uses` says, because the same input has to give the same
game. In a file with a behaviour the check refuses such a call with `R001`. In another file of the
game it still faults when it runs.

### With the `hidl` command

`hidl run`, `test`, `build` and `debug` grant everything, with large data limits, unless:

- the project manifest has `uses: [...]`, which grants exactly those (plus `ui` for a
  project with an entry scene); an unknown name is error `R001`, or
- `--sandbox` is given (`run`, `test`, `debug`), which grants the pure modules only.

Recording and replay grant only the UI. Editor services (completion, live values) never
grant anything.

Note that a manifest without `uses` gives a program full access to the machine of the
person who runs it.

### In a Rust host

```rust
let mut vm = Vm::load(program)?;
let mut caps = hidl_std::Capabilities::default(); // pure modules, sandbox limits
caps.fs = true;
caps.net = true;
hidl_std::install(&mut vm, caps)?;
let result = vm.call(main, &[]);
hidl_std::run_event_loop(&mut vm)?; // serves `http.serve` registrations, if any
```

Also public: `Capabilities::{sandboxed, full, desktop, with_ui, with_sys, from_names,
allows}`, `Limits::{SANDBOX, HOST}` (field `Capabilities::limits`),
`run_event_loop_with(vm, between)` to drain output between requests,
`set_project_root`, `env::set_script_args`, `catalog()` and `handle_kinds()`.

Limits are kept per thread and set by each `install`.

| Limit | `SANDBOX` | `HOST` |
|---|---|---|
| text | 1 MiB | 64 MiB |
| items | 65,536 | 4,194,304 |
| depth | 48 | 128 |
| bytes read or produced | 1 MiB | 1 GiB |

## Conventions

- A failed operation faults with `V007` and a message such as
  `fs.read_text: C:\x.txt: ...`. Recover with `try ... else ...`. Functions named
  `try_*` return `null` instead.
- Byte data is `Buffer<u8>`. Parameters that take bytes also take text.
- A trailing `?` marks an optional argument.
- Records that functions return are objects with `snake_case` fields.

## Data: `json`, `hor`, `toml`, `csv`

```
json.parse(source)            json.try_parse(source)
json.stringify(value)         json.stringify_pretty(value)
json.encode(value, options)   options: pretty, bytes ("base64" | "array"), tagged
json.get_path(value, pointer) RFC 6901, null when absent
json.read_file(path)          json.write_file(path, value, pretty?)        [fs]

hor.encode(value)             hor.encode_pretty(value)
hor.decode(text)              hor.try_decode(text)
hor.apply(target, data)       copy matching fields onto a live object
hor.save(path, value)         hor.load(path)          hor.try_load(path)   [fs]

toml.parse(source)            toml.try_parse(source)  toml.stringify(value)
csv.parse(source, options?)   options: headers, delimiter, trim
csv.stringify(rows, options?)
```

`core.hidl.parse` and `core.hidl.stringify` remain as before.

`hor` writes values as HIDL data text and reads it back without running any code: structs,
class instances (data fields only), enum variants, vectors, `Buffer<u8>`, unit numbers
and versions. To get a saved class instance back with its methods, construct one and call
`hor.apply(instance, hor.load(path))`. An unknown type name decodes to an object with a
`$type` field.

Limits of `hor`: nesting is capped by the parser at 64 even with host limits; an `f32`
reads back as `float`; a one-element tuple is written as a list.

## `compress`, `archive`

```
compress.gzip(data, level?)     compress.gunzip(data)
compress.deflate(data, level?)  compress.inflate(data)
compress.zlib(data, level?)     compress.unzlib(data)
compress.lz4(data)              compress.unlz4(data)        compress.to_text(data)

archive.create_zip(entries)     archive.read_zip(data)
archive.zip_dir(src_dir, dst_zip)          archive.unzip(src_zip, dst_dir)          [fs]
archive.list_zip(src_zip)                  archive.read_zip_entry(src_zip, entry)   [fs]
archive.read_zip_text(src_zip, entry)                                               [fs]
archive.tar_gz_dir(src_dir, dst_file)      archive.tar_dir(src_dir, dst_file)       [fs]
archive.untar_gz(src_file, dst_dir)        archive.untar(src_file, dst_dir)         [fs]
archive.list_tar_gz(src_file)              archive.list_tar(src_file)               [fs]
```

Extraction refuses absolute paths, drive and UNC prefixes, `..`, links and names Windows
would rewrite. Decompressed output is bounded by the byte limit.

## `regex`, `crypto`, `path`

```
regex.is_match(pattern, subject)     regex.find(pattern, subject)
regex.find_all(pattern, subject)     regex.captures(pattern, subject)
regex.captures_all(pattern, subject) regex.split(pattern, subject)
regex.replace(pattern, subject, replacement)
regex.replace_all(pattern, subject, replacement)
regex.escape(subject)
```

Note the order: pattern, then subject, then replacement. Match offsets count Unicode scalar
values.

```
crypto.sha256(data)   crypto.sha512(data)   crypto.blake3(data)     hex text
crypto.sha256_bytes(data)                   crypto.blake3_bytes(data)
crypto.hmac_sha256(key, data)               crypto.constant_time_eq(a, b)
crypto.base64_encode(data)                  crypto.base64_decode(encoded)
crypto.base64url_encode(data)               crypto.base64url_decode(encoded)
crypto.hex_encode(data)                     crypto.hex_decode(encoded)
crypto.uuid_v4()  crypto.random_bytes(count)  crypto.random_int(min, max)  crypto.random_float()   [entropy]

path.join(a, b)     path.join_all(parts)   path.dirname(path)   path.basename(path)
path.stem(path)     path.ext(path)         path.with_ext(path, ext)
path.normalize(path)  path.is_absolute(path)  path.relative(path, base)
path.separator()    path.absolute(path)  [fs]
```

## `fs`, `time`, `env`, `process`

```
fs.read_text(path)        fs.try_read_text(path)    fs.read_bytes(path)   fs.read_lines(path)
fs.write_text(path, content, atomic?)   fs.write_bytes(path, data, atomic?)
fs.append_text(path, content)
fs.exists(path)           fs.is_file(path)          fs.is_dir(path)
fs.mkdir_all(path)        fs.remove_file(path)      fs.remove_dir(path, recursive?)
fs.copy(from, to)         fs.rename(from, to)
fs.list_dir(path)         fs.walk(path, max_depth?) fs.glob(pattern)      fs.stat(path)
fs.data_dir(name)         # its own, kept, such as for settings
fs.temp_dir()             fs.temp_file(prefix?)

time.now_ms()  time.now_iso()  time.format(unix_ms, pattern)  time.parse_iso(iso)
time.instant_ns()  time.elapsed_ms(start_ns)  time.sleep_ms(ms)

env.get(name)  env.vars()  env.args()  env.cwd()  env.exe()  env.os()  env.arch()

process.run(cmd, args, options?)   process.id()
```

`process.run` never uses a shell, and on Windows refuses `.bat` and `.cmd` files. Options:
`cwd`, `env`, `stdin`, `timeout_ms`. It returns a `ProcessResult` with `status`, `ok`, `stdout`
and `stderr`. Everything else goes on until the program has ended.

What a function gives has a type with a name, and `hidl_compiler::library::MADE` says what each of
them has. The checks, the editor and `docs/spec/v1/library.md` read that table, and a test looks at
real values to keep it right. A new function that gives more than a number or a text gets an entry.

## `net`

```
net.tcp_connect(addr, timeout_ms?)   net.tcp_listen(addr)
net.udp_bind(addr)                   net.resolve(host_port)
```

Handles have bound methods; `stream.read(64)` is `net.tcp_read(stream, 64)`.

| Handle | Methods |
|---|---|
| `TcpListener` | `accept(timeout_ms?)`, `local_addr()`, `close()` |
| `TcpStream` | `read(max_bytes)`, `read_exact(n)`, `read_line()`, `read_text(max_bytes)`, `write(data)`, `write_bytes(buffer)`, `flush()`, `set_timeout(ms)`, `set_nodelay(enabled)`, `peer_addr()`, `local_addr()`, `shutdown()`, `close()` |
| `UdpSocket` | `send_to(data, addr)`, `recv_from(max_bytes, timeout_ms?)`, `set_broadcast(enabled)`, `local_addr()`, `close()` |

Connect times out after 10 s and reads and writes after 30 s unless changed.
`shutdown()` stops sending only. Name resolution has no timeout.

## `http` client and `ws`

```
http.get(url, headers?)     http.delete(url, headers?)    http.head(url, headers?)
http.post(url, body, headers?)   http.put(url, body, headers?)   http.patch(url, body, headers?)
http.post_json(url, value, headers?)   http.put_json(url, value, headers?)
http.request(options)       method, url, headers, body, json, timeout_ms, follow_redirects
http.download(url, dest_path)                                                    [net, fs]
ws.connect(url, headers?)
```

An `HttpResponse` has `status`, `ok`, `headers`, `body`, `bytes` and `json()`. An HTTP error
status is a normal response with `ok` false. `body` is empty when longer than the text
limit; `bytes` still holds the data.

All of these and `process.run` wait as a function with an `await` does: whoever calls them waits, and everything else goes on,
so a window is drawn and a server in the same program answers. `library::WAITS` of the compiler lists them, `mir/lower/library.rs`
puts the wait behind the call, and `hidl-std/src/beside.rs` does the work on a thread of its own and gives a token for it. In a
`thread func`, outside of every function and wherever a host has said `Vm::set_can_wait(false)` they are through when they come
back. In a layout they are an error.

`await ws.connect(url, headers?)` gives a `WebSocket`, which both sides use whenever they want to. It is written in HIDL, in
`hidl-compiler/src/packages/sockets/ws.hor`, and a program that names `ws` has that file as one of its own.

| Member | What it does |
|---|---|
| `send(value)` | A text goes as a text, a `Buffer<u8>` as bytes, everything else as JSON. Never waits and never fails, `false` when the connection is over |
| `await receive()` | The next `WebSocketMessage` with `text`, `bytes`, `is_binary` and `json()`, or `null` when the connection is over |
| `state` | `open`, `closed`, `lost` or `failed`, with `reason` and `code` |
| `close(code?, reason?)` | Sends what still waits and says goodbye. Codes of a script are 3000 to 4999 |
| `url`, `request` | The address without a name, a password and a query, and for a client of a server what it asked for |

One thread serves all connections. Scripts never wait for it, except at `await`. It answers pings and sends its own, and a side
that says nothing for 40 seconds is `lost`. Up to 1 MB fit into a message, 4 MB wait at one connection and 64 MB at all of them.
Games have it too, with the rules of `spec/v1/games.md`, section "A connection to a server".

A host installs it with `hidl_std::install_with_links`. What scripts know of a connection is in `Vm::checkpoint` and goes back with
`Vm::restore`. While a host plays ticks again it says so with `Vm::set_reach(Reach::Machine)`. Then nothing is sent, and each tick
gets what came in it the first time.

## `http` server

Polled mode, for a script that owns its loop:

```hor check
func main() {
    let server = http.listen("127.0.0.1:0");
    server.route("GET", "/api/items/:id", "get_item");
    server.static_dir("/assets", "./public");
    server.cors("*");
    let request = server.next_request(250); // null on timeout
    if request != null {
        server.respond(request.id, http.json_response(200, new { id: request.params.id }));
    }
}
```

Handler mode: `http.serve` registers the server and returns, and the host serves it after
`main` returns until every server is closed.

```hor check
func main(): int {
    http.serve("127.0.0.1:8080", new {
        "GET /api/items/:id": req => http.json_response(200, new { id: req.params.id }),
        "POST /api/items": req => http.json_response(201, req.json()),
        "GET /health": req => "ok",
    });
    0
}
```

```
http.listen(addr)   http.serve(addr, routes_or_handler)   http.stop_all()
server: route(method, pattern, name), static_dir(url_prefix, dir), cors(origin, options?),
        next_request(timeout_ms), respond(request_id, response), pending(), close()
http.text_response(status, text)     http.html_response(status, html)
http.json_response(status, value)    http.hor_response(status, value)
http.bytes_response(status, data, content_type)
http.redirect(url, status?)          http.response(options)
http.file_response(path)                                                         [net, fs]
```

An `HttpRequest` has `id`, `method`, `path`, `query`, `params`, `route`, `headers`, `body`, `bytes`,
`remote_addr`, `json()` and `respond(response)`. A handler may return a
response, text (sent as `text/plain`) or any other value (sent as JSON with status 200).
Patterns take `:name` segments and a trailing `*rest`. Each request is a task of its own, so a handler may use `await`.

A route that begins with `WS` gets a `WebSocket` for each client, and the connection ends with the function of the route:

```hor check
func visit(socket: WebSocket, room: text) {
    while true {
        let message = await socket.receive();
        if message == null { break; }
        socket.send($"{room}: {message.text ?? ""}");
    }
}

func main() {
    http.serve("127.0.0.1:8080", new {
        "GET /": req => http.file_response("pages/chat.html"),
        "WS /rooms/:name": socket => visit(socket, socket.request?.params.name ?? ""),
    });
}
```

A page of another server may not connect unless `server.cors(origin)` allows it, and a server on `127.0.0.1` refuses requests for
another host. `server.socket_limits(new { connections: 1000 })` changes the limits, with `connections` (256), `message_bytes`,
`waiting_bytes` and `all_waiting_bytes`.

Limitations: the handlers all run in the thread of the scripts, so one that calculates for long delays the others. The server
has no TLS. In `hidl test` a server answers only while the test waits, as it is over with that. A debug session goes on for as long as the server, stops in its handlers, and can't go back, as what was sent can't be taken back.

## Native plugins: `ffi`

A plugin is a Rust `cdylib` that can use any crates.io dependency.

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

```
hidl plugin new textkit      scaffold plugins/textkit/
hidl plugin build [name]     build, copy to .hidl/plugins/, write plugins/textkit.hor
hidl plugin list             print the functions of every built plugin
```

`project.hor` needs `rust_plugins: [textkit]`, and `ffi` in `uses` if `uses` is present.
`hidl run`, `test`, `build` and `debug` build a missing or stale plugin when `cargo` is
available. Scripts call a plugin through the generated module
(`using <Root>.Plugins.textkit;`) or directly:

```hor check
func main() { println(ffi.plugin("textkit").call("slugify", ["Hello, World!"])); }
```

`ffi.load(path)` loads a library by path. A `Library` handle has `call(function, args)`,
`functions()`, `has(function)` and `close()`. Only the root project's plugins are built and
found by name.

The boundary is a C ABI (`HidlPluginV1`): values cross as JSON, bytes as
`{"$bytes": "<base64>"}`, and no allocator or Rust ABI is shared. A panic in a plugin comes
back as an error, though Rust's panic message still reaches standard error.

On Windows, `link.exe` fails (`LNK1104`) when a project lies so deep that build paths pass
260 characters.

Loading a native library runs its code with the rights of the process.

## Threads

Handles belong to the thread that made them, so `net`, `http`, `ws` and `ffi` calls are
rejected in `thread func` bodies.

## Extending the library

1. Write `fn name(h: &mut Heap, a: &[V]) -> Result<V>` with the readers and builders in
   `support.rs`. Report failures with `fail("module.name", detail)`.
2. Add an `export!` or `export_opt!` line to the group with the right capabilities.
3. Add a line to the module's `DOCS`; completion, hover and signature help use it.
4. Add a test that calls it from HIDL source.

A new module needs `GROUPS` and `DOCS`, an entry in `MODULES` in `lib.rs`, and its name in
`hidl_compiler::STD_MODULES` and in `BUILTINS` in `hidl-compiler/src/walk.rs`.
