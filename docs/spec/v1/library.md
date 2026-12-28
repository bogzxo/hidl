# The standard library

Generated from the descriptions that the editor shows. Edit them in
`hidl-services/src/analysis/std_library.rs` and run
`HIDL_WRITE_LISTS=1 cargo test -p hidl-services the_specification_lists`.

Modules with a short name can be used without `core.`, unless the script declares
the same name. "Requires" lists the permissions that the project or host must grant.

## math

| Call | Returns | Description |
| --- | --- | --- |
| `math.exp(x: float)` | float | e raised to the power of the number. |
| `math.exp2(x: float)` | float | 2 raised to the power of the number. |
| `math.log(x: float)` | float | The natural logarithm. |
| `math.log2(x: float)` | float | The logarithm to the base 2. |
| `math.log10(x: float)` | float | The logarithm to the base 10. |
| `math.cbrt(x: float)` | float | The cube root. |
| `math.trunc(x: float)` | float | The number without its decimals. |
| `math.pow(x: float, y: float)` | float | The first number raised to the power of the second. |
| `math.hypot(x: float, y: float)` | float | The length of the vector `(x, y)`. |

## random

| Call | Returns | Description |
| --- | --- | --- |
| `random.int(from: int, to: int)` | int | A random integer between two numbers, both included. `random.int(1, 6)` rolls a die. |
| `random.float(from: float, to: float)` | float | A random number between two numbers. |
| `random.pick(items: list)` | dynamic | A random item of the list. Fails if the list is empty. |
| `random.shuffle(items: list)` | list | Returns a new list with the items in random order. |
| `random.seed(seed: int)` | unit | Sets the random seed. The same seed gives the same sequence. |
| `random.bits(seed: int, index: int)` | int | A 64-bit pseudorandom number. The same `seed` and `index` always give the same number. |
| `random.unit(seed: int, index: int)` | float | A pseudorandom number from 0 (inclusive) to 1 (exclusive). The same `seed` and `index` always give the same number. |

## value

| Call | Returns | Description |
| --- | --- | --- |
| `core.value.typeof(value: dynamic)` | text | The name of the value's type at runtime, for example `"int"` or `"list"`. |

## format

| Call | Returns | Description |
| --- | --- | --- |
| `core.format.render(template: text, values: list)` | text | Inserts the values into the `{}` placeholders of the template, in order. |

## text

| Call | Returns | Description |
| --- | --- | --- |
| `core.text.trim(value: text)` | text | Removes whitespace at the start and end. |
| `core.text.upper(value: text)` | text | Converts the text to uppercase. |
| `core.text.lower(value: text)` | text | Converts the text to lowercase. |
| `core.text.slice(value: text, start: int, end: int)` | text | The characters from `start` (inclusive, starting at 0) to `end` (exclusive). |
| `core.text.starts_with(value: text, start: text)` | bool | Whether the text starts with the other text. |
| `core.text.ends_with(value: text, end: text)` | bool | Whether the text ends with the other text. |
| `core.text.replace(value: text, old: text, new: text)` | text | Replaces every `old` with `new`. |
| `core.text.index_of(value: text, needle: text)` | int | The index of the other text, or -1 if it isn't found. |
| `core.text.int(value: text)` | int | Parses an integer. Use `try core.text.int(typed) else 0` for a fallback value. |
| `core.text.float(value: text)` | float | Parses a number, with or without decimals. |
| `core.text.to_fixed(value: float, decimals: int)` | text | Formats a number with a fixed number of decimals. `core.text.to_fixed(2.5, 2)` is `"2.50"`. |
| `core.text.split(value: text, separator: text)` | list<text> | Splits the text at each separator. |
| `core.text.join(items: list, separator: text)` | text | Joins the texts of a list with a separator. |
| `core.text.repeat(value: text, times: int)` | text | Repeats the text. `core.text.repeat("-", 3)` is `"---"`. |

## list

| Call | Returns | Description |
| --- | --- | --- |
| `core.list.slice(value: list, start: int, end: int)` | list | The items from `start` (inclusive, starting at 0) to `end` (exclusive). |
| `core.list.concat(left: list, right: list)` | list | Returns a new list with the items of both lists. |
| `core.list.equal(left: list, right: list)` | bool | Whether both lists have the same items in the same order, including nested lists and maps. `==` compares lists by identity. |
| `core.list.reverse(value: list)` | list | Returns a new list with the items in reverse order. |
| `core.list.index_of(value: list, item: dynamic)` | int | The index of an item, or -1 if it isn't found. |
| `core.list.sort(value: list)` | list | Returns a new list in ascending order. The list must contain only numbers or only text. |

## map

| Call | Returns | Description |
| --- | --- | --- |
| `core.map.keys(value: map)` | list<text> | The keys of the map as a list. |
| `core.map.values(value: map)` | list | The values of the map as a list. |
| `core.map.with(value: map, key: text, item: dynamic)` | map | Returns a copy of the map with this value for the key. |
| `core.map.without(value: map, key: text)` | map | Returns a copy of the map without the key. |
| `core.map.equal(left: map, right: map)` | bool | Whether both maps have the same keys and values, in any order. `==` compares maps by identity. |

## text

| Call | Returns | Description |
| --- | --- | --- |
| `core.text.pad_end(value: text, width: int, fill: text?)` | text | Adds `fill` at the end until the text has `width` characters. The default is a space. |
| `core.text.pad_start(value: text, width: int, fill: text?)` | text | Adds `fill` at the start until the text has `width` characters. `core.text.pad_start("7", 3, "0")` is `"007"`. |

## color

| Call | Returns | Description |
| --- | --- | --- |
| `core.color.from_hex(hex: int)` | vec4 | Creates a color from a number, `0xRRGGBB` or `0xRRGGBBAA` with opacity. |
| `core.color.oklch(l: float, c: float, h: angle)` | vec4 | Creates a color from lightness (0 to 1), chroma (from 0) and hue (an angle). |
| `core.color.to_oklch(color: vec4)` | vec4 | The lightness, chroma, hue in degrees and opacity of a color. |
| `core.color.lighter(color: vec4, amount: float)` | vec4 | Increases the lightness by an amount from 0 to 1. |
| `core.color.darker(color: vec4, amount: float)` | vec4 | Decreases the lightness by an amount from 0 to 1. |
| `core.color.gradient(from: vec4, to: vec4, steps: int)` | list | Returns a list of `steps` colors evenly spaced between two colors. The minimum is 2. |

## hidl

| Call | Returns | Description |
| --- | --- | --- |
| `hidl.parse(source: text)` | dynamic | Parses HIDL data from text. |
| `hidl.stringify(value: dynamic)` | text | Converts the value to HIDL data text for `hidl.parse`. |

## Without a module

| Call | Returns | Description |
| --- | --- | --- |
| `print(value: dynamic)` | unit | Writes to the output without a line break. |
| `println(value: dynamic)` | unit | Writes a line to the output. |
| `read_line()` | text? | Waits for a line of input in the terminal and returns it without the line break, or `null` at the end of the input. Always `null` in a game. |

## log

| Call | Returns | Description |
| --- | --- | --- |
| `log.info(value: dynamic)` | unit | Writes a line with the prefix `[info]`. |
| `log.warn(value: dynamic)` | unit | Writes a line with the prefix `[warn]`. |
| `log.error(value: dynamic)` | unit | Writes a line with the prefix `[error]`. |

## ui

| Call | Returns | Description |
| --- | --- | --- |
| `core.ui.app(title: text)` | dynamic | An app with a title, windows and a theme. Requires ui. |
| `core.ui.window(spec: dynamic)` | dynamic | A window. Fields: `title`, `width`, `height`, `resizable`, `theme` and `root` (its content). Requires ui. |
| `core.ui.run(window: dynamic)` | int | Shows the window and returns when it is closed. Requires ui. |
| `core.ui.stack(spec: dynamic)` | dynamic | Arranges its `children` vertically. Requires ui. |
| `core.ui.row(spec: dynamic)` | dynamic | Arranges its `children` horizontally. Requires ui. |
| `core.ui.column(spec: dynamic)` | dynamic | Arranges its `children` vertically. Requires ui. |
| `core.ui.panel(spec: dynamic)` | dynamic | A container with a background for its `children`. Requires ui. |
| `core.ui.scroll(spec: dynamic)` | dynamic | A scrollable container that arranges its `children` vertically. Requires ui. |
| `core.ui.label(spec: dynamic)` | dynamic | Shows text. Takes the text or an object with `text`. Requires ui. |
| `core.ui.button(spec: dynamic)` | dynamic | A button. Takes its text or an object with `label`. Requires ui. |
| `core.ui.textbox(spec: dynamic)` | dynamic | A text field. Takes its text or an object with `value`. Requires ui. |
| `core.ui.image(spec: dynamic)` | dynamic | Shows an image. Takes its file or an object with `src`. Requires ui. |
| `core.ui.style(node: dynamic, styles: dynamic)` | dynamic | Updates fields of an existing component and returns it. Requires ui. |
| `core.ui.theme(spec: dynamic)` | dynamic | The colors of a window: the name of a theme, for example `"dark"`, or an object with the colors to change. Requires ui. |
| `core.ui.state(initial: dynamic)` | dynamic | A value that components of a window can show and change. Requires ui. |
| `core.ui.bind(state: dynamic, key: text)` | dynamic | Binds a component to the field `key` of a state. Requires ui. |
| `core.ui.dispatch(node_id: int, event: text)` | int | Queues an event for a component. Returns the number of pending events. Requires ui. |
| `core.ui.layout_tree(root: dynamic)` | dynamic | The position and size of each component, as an object. Requires ui. |
| `core.ui.checkbox(checked_or_spec: dynamic)` | dynamic | A checkbox. Takes whether it is checked or an object. Requires ui. |
| `core.ui.slider(value_or_spec: dynamic)` | dynamic | A slider. Takes the value or an object. Requires ui. |

## json

| Call | Returns | Description |
| --- | --- | --- |
| `json.parse(source: text)` | dynamic | Parse JSON text. With a type, `let save: Save = json.parse(text)`, the result is a struct, otherwise maps and lists. |
| `json.try_parse(source: text)` | dynamic | Like `json.parse`, but returns `null` if the text or a value in it is invalid: `let save: Save? = json.try_parse(text)`. |
| `json.stringify(value: dynamic)` | text | Convert a value to JSON text for `json.parse`. |
| `json.stringify_pretty(value: dynamic)` | text | Like `json.stringify`, with one value per line. |
| `json.encode(value: dynamic, options: map)` | text | Encode a value as JSON with `pretty`, `bytes` and `tagged` options. |
| `json.get_path(value: dynamic, pointer: text)` | dynamic | The value at an RFC 6901 JSON Pointer, or null. |
| `json.read_file(path: text)` | dynamic | Parse a JSON file like `json.parse`: `let save: Save = json.read_file(path)`. Requires fs. |
| `json.write_file(path: text, value: dynamic, pretty: bool?)` | unit | Write a value to a JSON file atomically. Requires fs. |

## hor

| Call | Returns | Description |
| --- | --- | --- |
| `hor.encode(value: dynamic)` | text | Write a value as one line of HIDL data. |
| `hor.encode_pretty(value: dynamic)` | text | Write a value as formatted HIDL data. |
| `hor.decode(text: text)` | dynamic | Read HIDL data text without running any code. |
| `hor.try_decode(text: text)` | dynamic | Read HIDL data text, or return null when it is invalid. |
| `hor.apply(target: dynamic, data: dynamic)` | dynamic | Copy matching fields of loaded data onto a live object or class instance. |
| `hor.save(path: text, value: dynamic)` | unit | Save a value to a .hor file atomically. Requires fs. |
| `hor.load(path: text)` | dynamic | Load a value from a .hor file. Requires fs. |
| `hor.try_load(path: text)` | dynamic | Load a value from a .hor file, or return null. Requires fs. |

## toml

| Call | Returns | Description |
| --- | --- | --- |
| `toml.parse(source: text)` | map | Parse TOML text. With a type, `let settings: Settings = toml.parse(text)`, the result is a struct, otherwise maps and lists. |
| `toml.try_parse(source: text)` | map | Like `toml.parse`, but returns `null` if the text or a value in it is invalid. |
| `toml.stringify(value: dynamic)` | text | Encode a map or object as TOML text. |

## csv

| Call | Returns | Description |
| --- | --- | --- |
| `csv.parse(source: text, options: map?)` | list | Parse CSV text to a list. With a type, `let sales: list<Sale> = csv.parse(text)`, each row becomes a struct, otherwise a map with the header names or a list. Options: `headers` (`false` if there is no header row), `delimiter`, `trim` (remove spaces around values). |
| `csv.stringify(rows: list, options: map?)` | text | Encode a list of maps or lists as CSV text. Options: `headers`, `delimiter`, `trim`. |

## compress

| Call | Returns | Description |
| --- | --- | --- |
| `compress.gzip(data: dynamic, level: int?)` | Buffer<u8> | Compress bytes or text as gzip, level 0 to 9. |
| `compress.gunzip(data: Buffer<u8>)` | Buffer<u8> | Decompress gzip data. |
| `compress.deflate(data: dynamic, level: int?)` | Buffer<u8> | Compress bytes or text as a raw deflate stream. |
| `compress.inflate(data: Buffer<u8>)` | Buffer<u8> | Decompress a raw deflate stream. |
| `compress.zlib(data: dynamic, level: int?)` | Buffer<u8> | Compress bytes or text as a zlib stream. |
| `compress.unzlib(data: Buffer<u8>)` | Buffer<u8> | Decompress a zlib stream. |
| `compress.lz4(data: dynamic)` | Buffer<u8> | Compress bytes or text as a size-prefixed LZ4 block. |
| `compress.unlz4(data: Buffer<u8>)` | Buffer<u8> | Decompress a size-prefixed LZ4 block. |
| `compress.to_text(data: Buffer<u8>)` | text | Read bytes as UTF-8 text. |

## archive

| Call | Returns | Description |
| --- | --- | --- |
| `archive.create_zip(entries: map)` | Buffer<u8> | Build a zip in memory from a map of names to text or bytes. |
| `archive.read_zip(data: Buffer<u8>)` | map<text, Buffer<u8>> | Read a zip held in memory as a map of names to bytes. |
| `archive.zip_dir(src_dir: text, dst_zip: text)` | int | Zip the files of a directory and return the entry count. Requires fs. |
| `archive.unzip(src_zip: text, dst_dir: text)` | list<text> | Extract a zip file safely and return the paths written. Requires fs. |
| `archive.list_zip(src_zip: text)` | list<ArchiveEntry> | List the entries of a zip file. Requires fs. |
| `archive.read_zip_entry(src_zip: text, entry: text)` | Buffer<u8> | Read one entry of a zip file as bytes. Requires fs. |
| `archive.read_zip_text(src_zip: text, entry: text)` | text | Read one entry of a zip file as UTF-8 text. Requires fs. |
| `archive.tar_gz_dir(src_dir: text, dst_file: text)` | int | Pack a directory as tar.gz and return the entry count. Requires fs. |
| `archive.tar_dir(src_dir: text, dst_file: text)` | int | Pack a directory as tar and return the entry count. Requires fs. |
| `archive.untar_gz(src_file: text, dst_dir: text)` | list<text> | Extract a tar.gz file safely and return the paths written. Requires fs. |
| `archive.untar(src_file: text, dst_dir: text)` | list<text> | Extract a tar file safely and return the paths written. Requires fs. |
| `archive.list_tar_gz(src_file: text)` | list<ArchiveEntry> | List the entries of a tar.gz file. Requires fs. |
| `archive.list_tar(src_file: text)` | list<ArchiveEntry> | List the entries of a tar file. Requires fs. |

## regex

| Call | Returns | Description |
| --- | --- | --- |
| `regex.is_match(pattern: text, subject: text)` | bool | Whether the pattern matches anywhere. |
| `regex.find(pattern: text, subject: text)` | RegexMatch? | The first match, or `null` if there is none. |
| `regex.find_all(pattern: text, subject: text)` | list<RegexMatch> | Every match. |
| `regex.captures(pattern: text, subject: text)` | RegexCaptures? | The groups of the first match, or `null` if there is none. |
| `regex.captures_all(pattern: text, subject: text)` | list<RegexCaptures> | The groups of every match. |
| `regex.replace(pattern: text, subject: text, replacement: text)` | text | Replace the first match. `$1` and `${name}` refer to groups. |
| `regex.replace_all(pattern: text, subject: text, replacement: text)` | text | Replace every match. `$1` and `${name}` refer to groups. |
| `regex.split(pattern: text, subject: text)` | list<text> | Split the text at every match. |
| `regex.escape(subject: text)` | text | Escape text so that a pattern matches it literally. |

## crypto

| Call | Returns | Description |
| --- | --- | --- |
| `crypto.sha256(data: dynamic)` | text | SHA-256 as lower-case hex. |
| `crypto.sha512(data: dynamic)` | text | SHA-512 as lower-case hex. |
| `crypto.blake3(data: dynamic)` | text | BLAKE3 as lower-case hex. |
| `crypto.sha256_bytes(data: dynamic)` | Buffer<u8> | SHA-256 as 32 bytes. |
| `crypto.blake3_bytes(data: dynamic)` | Buffer<u8> | BLAKE3 as 32 bytes. |
| `crypto.hmac_sha256(key: dynamic, data: dynamic)` | text | HMAC-SHA-256 of the data under the key, as lower-case hex. |
| `crypto.base64_encode(data: dynamic)` | text | Encode as padded base64. |
| `crypto.base64_decode(encoded: text)` | Buffer<u8> | Decode padded base64 to bytes. |
| `crypto.base64url_encode(data: dynamic)` | text | Encode as URL-safe base64 without padding. |
| `crypto.base64url_decode(encoded: text)` | Buffer<u8> | Decode URL-safe base64 to bytes. |
| `crypto.hex_encode(data: dynamic)` | text | Encode as lower-case hex. |
| `crypto.hex_decode(encoded: text)` | Buffer<u8> | Decode hex to bytes. |
| `crypto.constant_time_eq(a: dynamic, b: dynamic)` | bool | Compare two byte strings in constant time. |
| `crypto.uuid_v4()` | text | A new random UUID. Requires entropy. |
| `crypto.random_bytes(count: int)` | Buffer<u8> | Random bytes from the operating system. Requires entropy. |
| `crypto.random_int(min: int, max: int)` | int | A random integer from `min` to `max`, both included. Requires entropy. |
| `crypto.random_float()` | float | A random number from 0 (inclusive) to 1 (exclusive). Requires entropy. |

## path

| Call | Returns | Description |
| --- | --- | --- |
| `path.join(a: text, b: text)` | text | Join two paths. An absolute second path replaces the first. |
| `path.join_all(parts: list<text>)` | text | Join a list of paths from left to right. |
| `path.dirname(path: text)` | text | The path without its last component. |
| `path.basename(path: text)` | text | The last component of the path. |
| `path.stem(path: text)` | text | The file name without its extension. |
| `path.ext(path: text)` | text | The extension, without the dot. |
| `path.with_ext(path: text, ext: text)` | text | The path with another extension. |
| `path.normalize(path: text)` | text | Resolve `.` and `..` without accessing the file system. |
| `path.is_absolute(path: text)` | bool | Whether the path is absolute. |
| `path.relative(path: text, base: text)` | text | The relative path from `base` to `path`. |
| `path.separator()` | text | The path separator of this system. |
| `path.absolute(path: text)` | text | The path made absolute against the working directory. Requires fs. |

## fs

| Call | Returns | Description |
| --- | --- | --- |
| `fs.read_text(path: text)` | text | Read a whole UTF-8 file as text. Requires fs. |
| `fs.try_read_text(path: text)` | text? | Read a whole UTF-8 file as text, or `null` when that is not possible. Requires fs. |
| `fs.read_bytes(path: text)` | Buffer<u8> | Read a whole file as bytes. Requires fs. |
| `fs.read_lines(path: text)` | list<text> | Read a UTF-8 file as a list of lines. Requires fs. |
| `fs.write_text(path: text, content: text, atomic: bool?)` | unit | Create or replace a file with text. Pass `true` to replace it atomically. Requires fs. |
| `fs.write_bytes(path: text, data: dynamic, atomic: bool?)` | unit | Create or replace a file with bytes. Pass `true` to replace it atomically. Requires fs. |
| `fs.append_text(path: text, content: text)` | unit | Append text to a file. Creates the file if it doesn't exist. Requires fs. |
| `fs.exists(path: text)` | bool | Whether anything exists at the path. Requires fs. |
| `fs.is_file(path: text)` | bool | Whether the path is a file. Requires fs. |
| `fs.is_dir(path: text)` | bool | Whether the path is a directory. Requires fs. |
| `fs.mkdir_all(path: text)` | unit | Create a directory and any missing parents. Requires fs. |
| `fs.remove_file(path: text)` | unit | Delete a file. Requires fs. |
| `fs.remove_dir(path: text, recursive: bool?)` | unit | Delete an empty directory, or a whole tree when `recursive` is `true`. Requires fs. |
| `fs.copy(from: text, to: text)` | unit | Copy a file, replacing the destination. Requires fs. |
| `fs.rename(from: text, to: text)` | unit | Move or rename a file or directory. Requires fs. |
| `fs.list_dir(path: text)` | list<text> | The names in a directory, sorted. Requires fs. |
| `fs.walk(path: text, max_depth: int?)` | list<FileEntry> | Everything in a directory and its subdirectories. Requires fs. |
| `fs.glob(pattern: text)` | list<text> | The paths matching a pattern such as `src/**/*.hor`. Requires fs. |
| `fs.stat(path: text)` | FileInfo | Metadata of a file or directory, for example its size. Requires fs. |
| `fs.temp_dir()` | text | The directory for temporary files. Requires fs. |
| `fs.temp_file(prefix: text?)` | text | Create a new, empty temporary file and return its path. Requires fs. |

## time

| Call | Returns | Description |
| --- | --- | --- |
| `time.now_ms()` | int | Milliseconds since the Unix epoch. Requires clock. |
| `time.now_iso()` | text | The current time as RFC 3339 text in UTC. Requires clock. |
| `time.format(unix_ms: int, pattern: text)` | text | Format a Unix time in UTC with a pattern such as `%Y-%m-%d %H:%M`. Requires clock. |
| `time.parse_iso(iso: text)` | int | Read RFC 3339 text as milliseconds since the Unix epoch. Requires clock. |
| `time.instant_ns()` | int | A monotonic reading in nanoseconds, for measuring durations. Requires clock. |
| `time.elapsed_ms(start_ns: int)` | float | Milliseconds since a reading from `time.instant_ns`. Requires clock. |
| `time.sleep_ms(ms: int)` | unit | Wait for a number of milliseconds. Requires clock. |

## env

| Call | Returns | Description |
| --- | --- | --- |
| `env.get(name: text)` | text? | An environment variable, or `null` when unset. Requires env. |
| `env.vars()` | map<text, text> | Every environment variable. Requires env. |
| `env.args()` | list<text> | The arguments given to the script. Requires env. |
| `env.cwd()` | text | The working directory. Requires env. |
| `env.exe()` | text | The path of the running program. Requires env. |
| `env.os()` | text | The operating system, such as `windows` or `linux`. Requires env. |
| `env.arch()` | text | The processor architecture, such as `x86_64`. Requires env. |

## process

| Call | Returns | Description |
| --- | --- | --- |
| `process.run(cmd: text, args: list<text>, options: map?)` | ProcessResult | Run a program and wait. Returns `{ status, ok, stdout, stderr }`. Options: `cwd`, `env`, `stdin`, `timeout_ms`. Requires process. |
| `process.id()` | int | The id of this process. Requires process. |

## net

| Call | Returns | Description |
| --- | --- | --- |
| `net.tcp_connect(addr: text, timeout_ms: int?)` | TcpStream | Open a TCP connection to host:port. The default timeout is 10 s. Requires net. |
| `net.tcp_listen(addr: text)` | TcpListener | Listen for TCP connections on host:port. Port 0 uses a free port. Requires net. |
| `net.udp_bind(addr: text)` | UdpSocket | Bind a UDP socket to host:port. Port 0 uses a free port. Requires net. |
| `net.resolve(host_port: text)` | list<text> | Resolve host:port to a list of socket addresses. Requires net. |
| `net.tcp_listener_accept(listener: TcpListener, timeout_ms: int?)` | TcpStream? | Wait for a connection. Returns null on timeout. Requires net. |
| `net.tcp_listener_local_addr(listener: TcpListener)` | text | The address the listener is bound to. Requires net. |
| `net.tcp_listener_close(listener: TcpListener)` | unit | Stop listening. Requires net. |
| `net.tcp_read(stream: TcpStream, max_bytes: int)` | Buffer<u8> | Read up to max_bytes. An empty buffer means that the stream has ended. Requires net. |
| `net.tcp_read_exact(stream: TcpStream, n: int)` | Buffer<u8> | Read exactly n bytes. Fails if the stream ends before that. Requires net. |
| `net.tcp_read_line(stream: TcpStream)` | text? | Read one line without its ending, or null at the end of the stream. Requires net. |
| `net.tcp_read_text(stream: TcpStream, max_bytes: int)` | text | Read up to about max_bytes of UTF-8 text. Empty at the end of the stream. Requires net. |
| `net.tcp_write(stream: TcpStream, data: dynamic)` | int | Send all of a text or byte buffer and return the byte count. Requires net. |
| `net.tcp_write_bytes(stream: TcpStream, buffer: Buffer<u8>)` | int | Send all of a byte buffer and return the byte count. Requires net. |
| `net.tcp_flush(stream: TcpStream)` | unit | Flush buffered output. Requires net. |
| `net.tcp_set_timeout(stream: TcpStream, ms: int)` | unit | Set the read and write timeout in milliseconds. Requires net. |
| `net.tcp_set_nodelay(stream: TcpStream, enabled: bool)` | unit | Enable or disable Nagle's algorithm (true disables it). Requires net. |
| `net.tcp_peer_addr(stream: TcpStream)` | text | The address of the other end. Requires net. |
| `net.tcp_local_addr(stream: TcpStream)` | text | The address of this end. Requires net. |
| `net.tcp_shutdown(stream: TcpStream)` | unit | Stop sending. The other side sees the end of the stream, reading still works. Requires net. |
| `net.tcp_close(stream: TcpStream)` | unit | Close the connection. Requires net. |
| `net.udp_send_to(socket: UdpSocket, data: dynamic, addr: text)` | int | Send one datagram to host:port and return the byte count. Requires net. |
| `net.udp_recv_from(socket: UdpSocket, max_bytes: int, timeout_ms: int?)` | Datagram? | Receive one datagram, or null on timeout. Requires net. |
| `net.udp_set_broadcast(socket: UdpSocket, enabled: bool)` | unit | Allow or forbid sending to broadcast addresses. Requires net. |
| `net.udp_local_addr(socket: UdpSocket)` | text | The address the socket is bound to. Requires net. |
| `net.udp_close(socket: UdpSocket)` | unit | Close the socket. Requires net. |

## http

| Call | Returns | Description |
| --- | --- | --- |
| `http.get(url: text, headers: map?)` | HttpResponse | Send a GET request. Requires net. |
| `http.delete(url: text, headers: map?)` | HttpResponse | Send a DELETE request. Requires net. |
| `http.head(url: text, headers: map?)` | HttpResponse | Send a HEAD request. Requires net. |
| `http.post(url: text, body: dynamic, headers: map?)` | HttpResponse | Send a POST request with a text or byte body. Requires net. |
| `http.put(url: text, body: dynamic, headers: map?)` | HttpResponse | Send a PUT request with a text or byte body. Requires net. |
| `http.patch(url: text, body: dynamic, headers: map?)` | HttpResponse | Send a PATCH request with a text or byte body. Requires net. |
| `http.post_json(url: text, value: dynamic, headers: map?)` | HttpResponse | POST a value as JSON. Requires net. |
| `http.put_json(url: text, value: dynamic, headers: map?)` | HttpResponse | PUT a value as JSON. Requires net. |
| `http.request(options: map)` | HttpResponse | Send a request described by { method, url, headers, body, json, timeout_ms, follow_redirects }. Requires net. |
| `http.download(url: text, dest_path: text)` | HttpDownload | Save the body of a successful GET to a file, replacing it atomically. Requires net, fs. |
| `http.listen(addr: text)` | HttpServer | Start a web server. The script polls it with next_request. Requires net. |
| `http.serve(addr: text, routes_or_handler: dynamic)` | HttpServer | Start a web server with a function for each route. The functions run while `main` waits and after it ends, and can use `await`. Requires net. |
| `http.stop_all()` | unit | Close every web server of this thread. Requires net. |
| `http.server_route(server: HttpServer, method: text, pattern: text, name: text)` | unit | Register a method and pattern. Requests contain the name and parameters. Requires net. |
| `http.server_cors(server: HttpServer, origin: text, options: map?)` | unit | Allow cross-origin requests and answer preflight requests. Requires net. |
| `http.server_socket_limits(server: HttpServer, options: map)` | unit | Limits for WebSockets: `connections`, `message_bytes`, `waiting_bytes` and `all_waiting_bytes`. Requires net. |
| `http.server_next_request(server: HttpServer, timeout_ms: int)` | HttpRequest? | Wait for the next request. Returns null on timeout. Requires net. |
| `http.server_respond(server: HttpServer, request_id: int, response: dynamic)` | unit | Respond to the request with this id. Requires net. |
| `http.server_pending(server: HttpServer)` | int | The number of requests without a response. Requires net. |
| `http.server_close(server: HttpServer)` | unit | Close the server. Pending requests get status 500. Requires net. |
| `http.request_respond(request: HttpRequest, response: dynamic)` | unit | Respond to this request. Same as its respond() method. Requires net. |
| `http.text_response(status: int, text: text)` | dynamic | A plain text response. Requires net. |
| `http.html_response(status: int, html: text)` | dynamic | An HTML response. Requires net. |
| `http.json_response(status: int, value: dynamic)` | dynamic | A response with a value encoded as JSON. Requires net. |
| `http.hor_response(status: int, value: dynamic)` | dynamic | A response with a value encoded as HIDL data. Requires net. |
| `http.bytes_response(status: int, data: dynamic, content_type: text)` | dynamic | A response with raw bytes and a content type. Requires net. |
| `http.redirect(url: text, status: int?)` | dynamic | A redirect to another URL. The default status is 302. Requires net. |
| `http.response(options: map)` | dynamic | A response from { status, headers, content_type, body, bytes, json }. Requires net. |
| `http.server_static_dir(server: HttpServer, url_prefix: text, dir: text)` | unit | Serve the files of a directory under a URL prefix. Requires net, fs. |
| `http.file_response(path: text)` | dynamic | A response that sends a file. Requires net, fs. |
| `http.response_json(response: dynamic)` | dynamic | Parse the body of a response, a request or a message as JSON. Same as its json() method. Requires net. |

## ffi

| Call | Returns | Description |
| --- | --- | --- |
| `ffi.load(path: text)` | Library | Load a native plugin from a library file. Requires ffi. |
| `ffi.plugin(name: text)` | Library | The plugin of this project with that name, built by `hidl plugin build`. Requires ffi. |
| `ffi.library_call(library: Library, function: text, args: list?)` | dynamic | Call a function of a plugin with a list of arguments. Requires ffi. |
| `ffi.library_functions(library: Library)` | list | The functions of a plugin, as `{ name, doc, params, result }`. Requires ffi. |
| `ffi.library_has(library: Library, function: text)` | bool | Whether a plugin has a function. Requires ffi. |
| `ffi.library_close(library: Library)` | unit | Close a plugin handle. Requires ffi. |

## ws

| Call | Returns | Description |
| --- | --- | --- |
| `await ws.connect(url: text, headers: map<text, text>? = null)` | WebSocket | Opens a connection to an address that starts with `ws://` or `wss://`. Throws an error if the server can't be reached or its certificate is invalid. Requires net. |

## Types of the library

Return types of the functions above. A script can use the names as types, for example `func shown(answer: HttpResponse): text`. A type of the script with the same name takes precedence.

### Error

The error passed to `catch (error)`.

| Member | Type | Description |
| --- | --- | --- |
| `message` | text | The description of the error. After `throw`, it is the text given there. |
| `code` | text | Error code, for example `V003` for an index out of range. `V010` after `throw`, `V013` after a failed `assert`. |
| `file` | text | File where the error occurred. |
| `line` | int | Line where the error occurred, starting at 1. |

### HttpResponse

Response of a server.

| Member | Type | Description |
| --- | --- | --- |
| `status` | int | HTTP status code, for example 200 for success or 404 for not found. |
| `ok` | bool | Whether the status is from 200 to 299. |
| `headers` | map<text, text> | Response headers by lowercase name. |
| `body` | text | Response body as text. Empty if it is larger than 64 MB. In that case, use `bytes`. |
| `bytes` | Buffer<u8> | Response body as bytes, for example for a file or an image. |
| `json()` | dynamic | Calls `http.response_json`. |

### HttpDownload

Result of a download.

| Member | Type | Description |
| --- | --- | --- |
| `status` | int | HTTP status code. |
| `ok` | bool | Whether the status is from 200 to 299. Otherwise, there is no file. |
| `bytes` | int | Number of bytes written. |
| `path` | text | Path of the file. |

### HttpRequest

Request received by a web server.

| Member | Type | Description |
| --- | --- | --- |
| `id` | int | Request number, for `respond` of the server. |
| `method` | text | HTTP method, for example `GET` or `POST`. |
| `path` | text | Path without the query after `?`. |
| `query` | map<text, text> | Query parameters after `?`, by name. |
| `params` | map<text, text> | Values of route parameters, for example `:id`. |
| `route` | text? | Name of the matching route, or `null` if none matches. |
| `headers` | map<text, text> | Response headers by lowercase name. |
| `body` | text | Request body as text. Empty if it is larger than 64 MB. In that case, use `bytes`. |
| `bytes` | Buffer<u8> | Request body as bytes. |
| `remote_addr` | text | Address of the client. |
| `json()` | dynamic | Calls `http.response_json`. |
| `respond(response: dynamic)` | unit | Calls `http.request_respond`. |

### HttpServer

Web server of the program.

| Member | Type | Description |
| --- | --- | --- |
| `addr` | text | Address and port the server listens on. |
| `port` | int | Port the server listens on. |
| `url` | text | URL to open in a browser. |
| `route(method: text, pattern: text, name: text)` | unit | Calls `http.server_route`. |
| `static_dir(url_prefix: text, dir: text)` | unit | Calls `http.server_static_dir`. |
| `cors(origin: text, options: map?)` | unit | Calls `http.server_cors`. |
| `socket_limits(options: map)` | unit | Calls `http.server_socket_limits`. |
| `next_request(timeout_ms: int)` | HttpRequest? | Calls `http.server_next_request`. |
| `respond(request_id: int, response: dynamic)` | unit | Calls `http.server_respond`. |
| `pending()` | int | Calls `http.server_pending`. |
| `close()` | unit | Calls `http.server_close`. |

### ProcessResult

Result of a program started with `process.run`.

| Member | Type | Description |
| --- | --- | --- |
| `status` | int | Exit code. 0 for success, -1 if it was terminated. |
| `ok` | bool | Whether the exit code is 0. |
| `stdout` | text | Text written to standard output. |
| `stderr` | text | Text written to standard error. |

### FileInfo

Information about a file or directory.

| Member | Type | Description |
| --- | --- | --- |
| `size` | int | Size in bytes. |
| `modified_ms` | int? | Time of the last change, in the same format as `time.now_ms`. |
| `created_ms` | int? | Creation time, or `null` if the system doesn't provide it. |
| `is_file` | bool | Whether it is a file. |
| `is_dir` | bool | Whether it is a directory. |
| `readonly` | bool | Whether it is read-only. |

### FileEntry

File or directory found by `fs.walk`.

| Member | Type | Description |
| --- | --- | --- |
| `path` | text | Path. |
| `is_dir` | bool | Whether it is a directory. |
| `size` | int | Size in bytes, 0 for a directory. |

### ArchiveEntry

File or directory in an archive.

| Member | Type | Description |
| --- | --- | --- |
| `name` | text | Path in the archive. |
| `size` | int | Uncompressed size in bytes. |
| `compressed_size` | int? | Compressed size in bytes in a zip. `null` in a tar, which is compressed as a whole. |
| `is_dir` | bool | Whether it is a directory. |

### RegexMatch

Match of a pattern in text.

| Member | Type | Description |
| --- | --- | --- |
| `text` | text | The matched text. |
| `start` | int | Number of letters before the match. |
| `end` | int | Number of letters up to the end of the match. |

### RegexCaptures

Groups of a match.

| Member | Type | Description |
| --- | --- | --- |
| `text` | text | The whole match. |
| `groups` | list<text?> | Text of each group, without the whole match. `null` for a group that isn't part of the match. |
| `named` | map<text, text?> | Text of named groups, for example `(?<year>…)`. |

### TcpStream

Connection to another program.

| Member | Type | Description |
| --- | --- | --- |
| `read(max_bytes: int)` | Buffer<u8> | Calls `net.tcp_read`. |
| `read_exact(n: int)` | Buffer<u8> | Calls `net.tcp_read_exact`. |
| `read_line()` | text? | Calls `net.tcp_read_line`. |
| `read_text(max_bytes: int)` | text | Calls `net.tcp_read_text`. |
| `write(data: dynamic)` | int | Calls `net.tcp_write`. |
| `write_bytes(buffer: Buffer<u8>)` | int | Calls `net.tcp_write_bytes`. |
| `flush()` | unit | Calls `net.tcp_flush`. |
| `set_timeout(ms: int)` | unit | Calls `net.tcp_set_timeout`. |
| `set_nodelay(enabled: bool)` | unit | Calls `net.tcp_set_nodelay`. |
| `peer_addr()` | text | Calls `net.tcp_peer_addr`. |
| `local_addr()` | text | Calls `net.tcp_local_addr`. |
| `shutdown()` | unit | Calls `net.tcp_shutdown`. |
| `close()` | unit | Calls `net.tcp_close`. |

### TcpListener

Listens for connections from other programs.

| Member | Type | Description |
| --- | --- | --- |
| `addr` | text | Address and port the server listens on. |
| `port` | int | Port the server listens on. |
| `accept(timeout_ms: int?)` | TcpStream? | Calls `net.tcp_listener_accept`. |
| `local_addr()` | text | Calls `net.tcp_listener_local_addr`. |
| `close()` | unit | Calls `net.tcp_listener_close`. |

### UdpSocket

Sends and receives datagrams.

| Member | Type | Description |
| --- | --- | --- |
| `addr` | text | Address and port the socket receives on. |
| `port` | int | Port the socket receives on. |
| `send_to(data: dynamic, addr: text)` | int | Calls `net.udp_send_to`. |
| `recv_from(max_bytes: int, timeout_ms: int?)` | Datagram? | Calls `net.udp_recv_from`. |
| `set_broadcast(enabled: bool)` | unit | Calls `net.udp_set_broadcast`. |
| `local_addr()` | text | Calls `net.udp_local_addr`. |
| `close()` | unit | Calls `net.udp_close`. |

### Datagram

Datagram received by a `UdpSocket`.

| Member | Type | Description |
| --- | --- | --- |
| `data` | Buffer<u8> | Request body as bytes. |
| `text` | text | The data as text. |
| `addr` | text | Address of the client. |

### WebSocketMessage

Message received by a `WebSocket`.

| Member | Type | Description |
| --- | --- | --- |
| `text` | text | The message as text. |
| `bytes` | Buffer<u8> | Request body as bytes. |
| `is_binary` | bool | Whether it was sent as bytes instead of text. |
| `json()` | dynamic | Calls `http.response_json`. |

### Library

Plugin opened by `ffi.plugin` or `ffi.load`.

| Member | Type | Description |
| --- | --- | --- |
| `name` | text | Name of the plugin. |
| `version` | text | Version of the plugin. |
| `path` | text | Path of its file. |
| `call(function: text, args: list?)` | dynamic | Calls `ffi.library_call`. |
| `functions()` | list | Calls `ffi.library_functions`. |
| `has(function: text)` | bool | Calls `ffi.library_has`. |
| `close()` | unit | Calls `ffi.library_close`. |

### WebSocketState

State of a `WebSocket`.

| Value | Description |
| --- | --- |
| `open` | Both sides can send. |
| `closed` | One side closed the connection. |
| `lost` | The connection was interrupted, or the other side didn't respond for 40 seconds. |
| `failed` | One side violated the protocol, for example with a message that is too long. See `reason`. |

### WebSocket

Connection over which both sides can send at any time. Created by `ws.connect`, or for each client of an `http.serve` route that starts with `WS`. It stays open as long as the program holds a reference to it.

| Member | Type | Description |
| --- | --- | --- |
| `url` | text | Address without user name, password and the query after `?`, because these often contain credentials. |
| `request` | HttpRequest? | Request of the client, with `params`, `query` and `headers`. `null` for connections created by `ws.connect`. |
| `state` | WebSocketState | Whether the connection is open, or how it ended. |
| `reason` | text | Reason why the connection was closed, given by the side that closed it. Empty if there is none. |
| `code` | int? | Close code for `reason`, for example 1000 for a normal closure. `null` if there is none. |
| `send(value: dynamic)` | bool | Sends text as text, a `Buffer<u8>` as bytes and everything else as JSON. Returns immediately and never fails. `false` means that the connection is closed. `true` doesn't guarantee delivery, because a closure by the other side is only noticed while the program waits, or in a game before the next tick. |
| `await receive()` | WebSocketMessage? | Waits for the next message and returns it, or `null` if the connection is closed. |
| `close(code: int = 1000, reason: text = "")` | unit | Sends pending messages and closes the connection, without waiting for the response. Custom codes must be from 3000 to 4999. |

## Numbers, vectors and rotations

Available without a module. For `number` arguments, the result has the type of their sum: `float` stays `float` and `f32` stays `f32`. `abs`, `min`, `max` and `clamp` keep integers, all others convert them to `float`. Units are kept, for example `max(10deg, turn)`.

| Call | Returns | Description |
| --- | --- | --- |
| `abs(x: number)` | number | The absolute value. Returns an `int` for an `int`. |
| `min(a: number, b: number)` | number | The smaller of two numbers. |
| `max(a: number, b: number)` | number | The larger of two numbers. |
| `clamp(x: number, lo: number, hi: number)` | number | Limits the number to the range `lo` to `hi`. Reversed limits are swapped. |
| `lerp(a: number, b: number, t: number)` | number | Interpolates linearly between `a` (at `t` 0) and `b` (at `t` 1). `t` outside of that range extrapolates. Also works with vectors. |
| `move_toward(current: number, target: number, delta: number)` | number | Moves `current` towards `target` by at most `delta`, without overshooting. Vectors move in a straight line. |
| `floor(x: number)` | number | Rounds down to an integer. |
| `ceil(x: number)` | number | Rounds up to an integer. |
| `round(x: number)` | number | Rounds to the nearest integer. Halves round away from zero. |
| `sqrt(x: number)` | number | The square root. |
| `sin(x: number)` | number | The sine of an angle, for example `90deg`. A number without a unit is in radians. |
| `cos(x: number)` | number | The cosine of an angle, for example `90deg`. A number without a unit is in radians. |
| `tan(x: number)` | number | The tangent of an angle, for example `90deg`. A number without a unit is in radians. |
| `asin(x: number)` | angle | The arcsine as an angle from `-90deg` to `90deg`. The argument must be -1 to 1. |
| `acos(x: number)` | angle | The arccosine as an angle from `0deg` to `180deg`. The argument must be -1 to 1. |
| `atan(x: number)` | angle | The arctangent as an angle from `-90deg` to `90deg`. |
| `atan2(y: number, x: number)` | angle | The angle of the direction `(x, y)`, from `-180deg` to `180deg`. `y` is the first argument. |
| `pi` | float | Pi, 3.14159265. Not needed for angles with a unit, for example `180deg`. |
| `vec2(x: float, y: float)` | vec2 | A vector of two numbers. |
| `vec3(x: float, y: float, z: float)` | vec3 | A vector of three numbers. |
| `vec4(x: float, y: float, z: float, w: float)` | vec4 | A vector of four numbers. |
| `ivec2(x: int, y: int)` | ivec2 | A vector of two integers. |
| `slerp(from: quat, to: quat, t: float)` | quat | Interpolates between two rotations at constant speed. |
| `nlerp(from: quat, to: quat, t: float)` | quat | Interpolates between two rotations. Faster than `slerp`, but the speed isn't constant. |
| `rotate_vec3(rotation: quat, v: vec3)` | vec3 | Rotates a vector. Same as `rotation * v`. |
| `transform_point(m: mat4, point: vec3)` | vec3 | Transforms a point with a matrix: position, rotation and scale. |
| `transform_vector(m: mat4, v: vec3)` | vec3 | Transforms a vector with a matrix: rotation and scale, without position. |
| `transpose(m: mat4)` | mat4 | The transposed matrix. |
| `inverse(of)` | dynamic | The inverse of a `quat` or a `mat4`. |
| `normalize(v)` | dynamic | The vector or `quat` with a length of 1. |
| `dot(a, b)` | f32 | The dot product of two vectors of the same size or of two `quat`. |
| `cross(a: vec3, b: vec3)` | vec3 | The cross product of two `vec3`. For two `vec2`, the Z component as a number. |
| `length(v)` | f32 | The length of a vector. |
| `distance(a, b)` | f32 | The distance between two points. |

## Lists, maps, texts and tasks

Members of built-in types, for example `scores.push(3)`. `T` is the type of the items. More functions are in `text`, `list` and `map` above, for example `core.text.upper(name)`.

### `list<T>`

| | Returns | Description |
| --- | --- | --- |
| `length` | int | The number of items in the list. |
| `push(item: T)` |  | Adds an item at the end. |
| `pop()` | T | Removes and returns the last item. Fails if the list is empty. |
| `insert(index: int, item: T)` |  | Inserts an item at an index and moves the following ones back. The index `length` adds it at the end. |
| `remove(index: int)` | T | Removes and returns the item at an index. Fails if the index is out of bounds. |
| `clear()` |  | Removes all items. A loop over the list still visits the items it started with. |
| `map(value)` | list | Returns a new list with the result of the function for every item. `it` is the item. |
| `filter(test)` | list<T> | Returns a new list with the items that match the condition. `it` is the item. |
| `find(test)` | T? | Returns the first item that matches the condition, or `null`. |
| `any(test)` | bool | Returns whether any item matches the condition. Stops at the first match. |
| `all(test)` | bool | Returns whether all items match the condition. True for an empty list. |
| `sort_by(key)` | list<T> | Returns a new list sorted by the result of the function, in ascending order. Use `-item.price` for descending numbers. |
| `min_by(key)` | T? | Returns the item with the smallest result of the function, or `null` if the list is empty. |
| `max_by(key)` | T? | Returns the item with the largest result of the function, or `null` if the list is empty. |
| `sum()` | T | Returns the sum of the numbers, 0 for an empty list. |

### `map<text, T>`

| | Returns | Description |
| --- | --- | --- |
| `length` | int | The number of keys in the map. |
| `remove(key: text)` | T? | Removes a key and returns its value, or `null` if the key doesn't exist. |
| `clear()` |  | Removes all keys. A loop over the map still visits the keys it started with. |

### `text`

| | Returns | Description |
| --- | --- | --- |
| `length` | int | The number of characters in the text. |

### `Task<T>`

| | Returns | Description |
| --- | --- | --- |
| `running` | bool | Whether the task hasn't finished. Also true while it is paused. Use `await` for its result. |
| `paused` | bool | Set to `true` to pause the task and all tasks it started. Remaining wait times are kept. A `thread func` can't be paused. |
| `stop()` |  | Stops the task at its current `await`, with all tasks it started. Use `try await task else null` for a fallback value where it is awaited. |

### `Buffer<T>`

| | Returns | Description |
| --- | --- | --- |
| `length` | int | The number of values in the buffer. |
