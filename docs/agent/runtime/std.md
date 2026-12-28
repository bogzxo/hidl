# The HIDL standard library

Developer reference for the system standard library in `hidl-std` (pure `core.*` functions live in [core.md](core.md), and `hidl_std::catalog()` is the authoritative registry).

## Reaching a function

All standard library functions live under the sealed `core` namespace, reachable via `core.`, `std.`, or bare module aliases (local declarations shadow all three, and host-declared effects keep their host binding):

```hor check
func parse(source: text): bool {
    let canonical = core.json.parse(source);
    let alias = std.json.parse(source);
    let bare = json.parse(source);
    canonical == alias && alias == bare
}
```

- Bare module names: `math`, `json`, `hor`, `hidl`, `toml`, `csv`, `archive`, `compress`, `net`, `http`, `ws`, `fs`, `path`, `regex`, `crypto`, `time`, `env`, `process`, `ffi`, `log`, `random`, plus `print` and `println`.
- `text`, `list`, `map`, `format`, `value`, and `color` require `core.` or `std.`.

## Capabilities

Functions are installed in a VM only when every required capability is granted (ungranted calls trap at the call site and can be caught with `try ... else ...`):

| Capability | Name in `uses` | Grants |
| --- | --- | --- |
| none | | `json`, `hor`, `toml`, `csv`, `compress`, `regex`, hashing/encoding in `crypto`, lexical `path`, in-memory `archive` |
| `Fs` | `fs` | `fs`, `path.absolute`, file functions in `json`, `hor`, `archive` |
| `Net` | `net` | `net`, `http`, `ws` (`http.download`, `http.file_response`, `server.static_dir` also require `fs`) |
| `Process` | `process` | `process` |
| `Env` | `env` | `env` |
| `Clock` | `clock` or `time` | `time` |
| `Entropy` | `entropy` or `random` | `crypto.uuid_v4`, `crypto.random_*` |
| `Ffi` | `ffi` | `ffi` |
| `Ui` | `ui` | `ui` |

- `log` is accepted in `uses` and ignored because printing is always available.
- Games grant none of these OS capabilities regardless of `uses` (except `ws.connect` with `uses: [net]`), reporting `R001` in behaviour files and faulting at run time elsewhere.

### With the `hidl` command

- `hidl run`, `test`, `build`, and `debug` grant all capabilities with `HOST` limits unless restricted.
- A manifest `uses: [...]` restricts grants to the listed capabilities plus `ui` for projects with `entry_scene`.
- Unknown capability names in `uses` report `R001`.
- Passing `--sandbox` to `run`, `test`, or `debug` grants pure modules only.
- Recording and replay grant `ui` only, and editor services grant no OS capabilities.
- **Security warning:** a `project.hor` without `uses` grants a standalone program full access to the user's machine.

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

- Public helpers: `Capabilities::{sandboxed, full, desktop, with_ui, with_sys, from_names, allows}`, `Limits::{SANDBOX, HOST}` (field `Capabilities::limits`), `run_event_loop_with(vm, between)`, `set_project_root`, `env::set_script_args`, `catalog()`, and `handle_kinds()`.
- Limits are stored per thread and updated by each `install`:

| Limit | `SANDBOX` | `HOST` |
| --- | --- | --- |
| text | 1 MiB | 64 MiB |
| items | 65,536 | 4,194,304 |
| depth | 48 | 128 |
| bytes read or produced | 1 MiB | 1 GiB |

## Conventions

- Failures trap with `V007` and a prefixed message such as `fs.read_text: path/to/file.txt: ...` (recoverable via `try ... else ...`), while `try_*` variants return `null`.
- Binary data uses `Buffer<u8>`, and byte parameters also accept `text`.
- Trailing `?` denotes optional parameters, and returned record fields use `snake_case`.

## Data: `json`, `hor`, `toml`, `csv`

```text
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

- `core.hidl.parse` and `core.hidl.stringify` remain available.
- `hor` serializes structs, class data fields, enum variants, vectors, `Buffer<u8>`, unit numbers, and versions without executing code.
- Restore live class methods via `hor.apply(instance, hor.load(path))`, and unknown type names decode into objects carrying a `$type` field.
- `hor` limits: nesting caps at 64 (parser limit) even under `HOST` limits, `f32` decodes as `float`, and 1-element tuples serialize as lists.

## `compress`, `archive`

```text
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

- **Path safety:** archive extraction rejects absolute paths, drive or UNC prefixes, `..`, symlinks, and Windows-rewritten filenames, and caps decompressed output at the configured byte limit.

## `regex`, `crypto`, `path`

```text
regex.is_match(pattern, subject)     regex.find(pattern, subject)
regex.find_all(pattern, subject)     regex.captures(pattern, subject)
regex.captures_all(pattern, subject) regex.split(pattern, subject)
regex.replace(pattern, subject, replacement)
regex.replace_all(pattern, subject, replacement)
regex.escape(subject)
```

- Argument order is `(pattern, subject[, replacement])`, and match offsets count Unicode scalar values.

```text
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

```text
fs.read_text(path)        fs.try_read_text(path)    fs.read_bytes(path)   fs.read_lines(path)
fs.write_text(path, content, atomic?)   fs.write_bytes(path, data, atomic?)
fs.append_text(path, content)
fs.exists(path)           fs.is_file(path)          fs.is_dir(path)
fs.mkdir_all(path)        fs.remove_file(path)      fs.remove_dir(path, recursive?)
fs.copy(from, to)         fs.rename(from, to)
fs.list_dir(path)         fs.walk(path, max_depth?) fs.glob(pattern)      fs.stat(path)
fs.data_dir(name)         # persistent app data directory
fs.temp_dir()             fs.temp_file(prefix?)

time.now_ms()  time.now_iso()  time.format(unix_ms, pattern)  time.parse_iso(iso)
time.instant_ns()  time.elapsed_ms(start_ns)  time.sleep_ms(ms)

env.get(name)  env.vars()  env.args()  env.cwd()  env.exe()  env.os()  env.arch()

process.run(cmd, args, options?)   process.id()
```

- `process.run` never invokes a shell, refuses `.bat` and `.cmd` on Windows, accepts `cwd`, `env`, `stdin`, and `timeout_ms`, suspends only its caller, and returns `ProcessResult` (`status`, `ok`, `stdout`, `stderr`).
- Structured return types are registered in `hidl_compiler::library::MADE` (consumed by type checking, editor services, and `docs/spec/v1/library.md`, and verified against live return values).

## `net`

```text
net.tcp_connect(addr, timeout_ms?)   net.tcp_listen(addr)
net.udp_bind(addr)                   net.resolve(host_port)
```

Handles expose bound methods (`stream.read(64)` equals `net.tcp_read(stream, 64)`):

| Handle | Methods |
| --- | --- |
| `TcpListener` | `accept(timeout_ms?)`, `local_addr()`, `close()` |
| `TcpStream` | `read(max_bytes)`, `read_exact(n)`, `read_line()`, `read_text(max_bytes)`, `write(data)`, `write_bytes(buffer)`, `flush()`, `set_timeout(ms)`, `set_nodelay(enabled)`, `peer_addr()`, `local_addr()`, `shutdown()`, `close()` |
| `UdpSocket` | `send_to(data, addr)`, `recv_from(max_bytes, timeout_ms?)`, `set_broadcast(enabled)`, `local_addr()`, `close()` |

- Default timeouts are 10 s for connect and 30 s for reads and writes (`shutdown()` closes the write half only, and `net.resolve` has no timeout).

## `http` client and `ws`

```text
http.get(url, headers?)     http.delete(url, headers?)    http.head(url, headers?)
http.post(url, body, headers?)   http.put(url, body, headers?)   http.patch(url, body, headers?)
http.post_json(url, value, headers?)   http.put_json(url, value, headers?)
http.request(options)       method, url, headers, body, json, timeout_ms, follow_redirects
http.download(url, dest_path)                                                    [net, fs]
ws.connect(url, headers?)
```

- `HttpResponse` exposes `status`, `ok`, `headers`, `body`, `bytes`, and `json()` (HTTP error status codes return normally with `ok == false`, and `body` is empty if it exceeds the text limit while `bytes` keeps the payload).
- HTTP client calls, `ws.connect`, and `process.run` suspend asynchronously (`library::WAITS`, `mir/lower/library.rs`, `hidl-std/src/beside.rs` worker thread), run synchronously in `thread func`, top-level init, or under `Vm::set_can_wait(false)`, and are rejected in layouts.
- `await ws.connect(url, headers?)` returns a `WebSocket` defined in `hidl-compiler/src/packages/sockets/ws.hor` (automatically included when a program references `ws`):

| Member | Behavior |
| --- | --- |
| `send(value)` | Sends `text` as text, `Buffer<u8>` as binary, or other values as JSON; never waits or throws (`false` once closed) |
| `await receive()` | Returns next `WebSocketMessage` (`text`, `bytes`, `is_binary`, `json()`) or `null` when closed |
| `state` | `open`, `closed`, `lost`, or `failed` with `reason` and `code` |
| `close(code?, reason?)` | Flushes pending sends and closes (script codes `3000`–`4999`) |
| `url`, `request` | Sanitized URL without credentials or query, and upgrade request on server connections |

- One background thread serves all WebSocket connections with keepalive pings (40 s silence marks `lost`) and limits of 1 MiB per message, 4 MiB buffered per connection, and 64 MiB total.
- Game-specific WebSocket rules live in [games.md](../../spec/v1/games.md#a-connection-to-a-server).
- Hosts install WebSocket support via `hidl_std::install_with_links` (connection state persists in `Vm::checkpoint`/`Vm::restore`, and `Vm::set_reach(Reach::Machine)` suppresses sends and replays recorded messages during rewind).

## `http` server

Polled mode:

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

Handler mode (`http.serve` registers routes and the host serves requests after `main` returns until all servers close):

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

```text
http.listen(addr)   http.serve(addr, routes_or_handler)   http.stop_all()
server: route(method, pattern, name), static_dir(url_prefix, dir), cors(origin, options?),
        next_request(timeout_ms), respond(request_id, response), pending(), close()
http.text_response(status, text)     http.html_response(status, html)
http.json_response(status, value)    http.hor_response(status, value)
http.bytes_response(status, data, content_type)
http.redirect(url, status?)          http.response(options)
http.file_response(path)                                                         [net, fs]
```

- `HttpRequest` exposes `id`, `method`, `path`, `query`, `params`, `route`, `headers`, `body`, `bytes`, `remote_addr`, `json()`, and `respond(response)`.
- Handlers run as individual tasks supporting `await`, matching `:name` segments and trailing `*rest`.
- A handler may return a response, `text` sent as `text/plain`, or any other value sent as JSON with status `200`.
- Routes starting with `WS` receive a `WebSocket` closed when the handler returns:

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

- Cross-origin WebSocket upgrades require `server.cors(origin)`, and servers bound to `127.0.0.1` reject requests targeting other hosts.
- `server.socket_limits(...)` overrides defaults for `connections` (`256`), `message_bytes`, `waiting_bytes`, and `all_waiting_bytes`.
- Limitations: handlers share the script thread, TLS isn't built in, `hidl test` serves only while a test awaits, and debug sessions stay live with reverse stepping disabled.

## Native plugins: `ffi`

A plugin is a Rust `cdylib` that can depend on crates from crates.io:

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

```text
hidl plugin new textkit      scaffold plugins/textkit/
hidl plugin build [name]     build, copy to .hidl/plugins/, write plugins/textkit.hor
hidl plugin list             print the functions of every built plugin
```

- Declare `rust_plugins: [textkit]` in `project.hor` (and include `ffi` if `uses` is present).
- `hidl run`, `test`, `build`, and `debug` build missing or stale plugins automatically when `cargo` is installed.
- Call plugins via `using <Root>.Plugins.textkit;` or directly via `ffi.plugin`:

```hor check
func main() { println(ffi.plugin("textkit").call("slugify", ["Hello, World!"])); }
```

- `ffi.load(path)` loads a shared library by path, returning a `Library` handle with `call(function, args)`, `functions()`, `has(function)`, and `close()` (only the root project's named plugins are built and resolved).
- The `HidlPluginV1` C ABI passes values as JSON (`{"$bytes": "<base64>"}` for bytes) with no shared allocator or Rust ABI.
- Plugin panics return as errors, though Rust panic output still reaches stderr.
- **Windows path limit:** `link.exe` fails with `LNK1104` if deep project directories push build paths past 260 characters.
- **Foreign code warning:** loading a native plugin executes native code with the full permissions of the host process.

## Threads

- Handles belong to their creating thread, so `net`, `http`, `ws`, and `ffi` calls are rejected in `thread func` bodies.

## Extending the library

1. Implement `fn name(h: &mut Heap, a: &[V]) -> Result<V>` using helpers in `support.rs`, reporting errors with `fail("module.name", detail)`.
2. Register the function via `export!` or `export_opt!` under the matching capability group.
3. Add a signature entry to the module's `DOCS` table for completions, hover, and signature help.
4. Add an integration test invoking the function from HIDL source.
5. For a new module, export `GROUPS` and `DOCS`, add it to `MODULES` in `lib.rs`, and register its name in `hidl_compiler::STD_MODULES` and `BUILTINS` in `hidl-compiler/src/walk.rs`.
