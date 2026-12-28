# The standard library

Written by a test from the table the editor shows its help from. Change it in
`hidl-services/src/analysis/std_library.rs` and run
`HIDL_WRITE_LISTS=1 cargo test -p hidl-services the_specification_lists`.

A module that has a short name can be written without `core.`, unless a script
declares that name itself. `needs` is what a project or a host has to allow.

## math

| Call | Gives | What it does |
| --- | --- | --- |
| `math.exp(x: float)` | float | e to the power of the number. |
| `math.exp2(x: float)` | float | 2 to the power of the number. |
| `math.log(x: float)` | float | The natural logarithm. |
| `math.log2(x: float)` | float | The logarithm to the base 2. |
| `math.log10(x: float)` | float | The logarithm to the base 10. |
| `math.cbrt(x: float)` | float | The cube root. |
| `math.trunc(x: float)` | float | The number without what is behind its point. |
| `math.pow(x: float, y: float)` | float | The first number to the power of the second. |
| `math.hypot(x: float, y: float)` | float | How long the line from `(0, 0)` to `(x, y)` is. |

## random

| Call | Gives | What it does |
| --- | --- | --- |
| `random.int(from: int, to: int)` | int | A whole number by chance, from the first up to the second, with both. `random.int(1, 6)` throws a die. |
| `random.float(from: float, to: float)` | float | A number by chance, from the first up to the second. |
| `random.pick(items: list)` | dynamic | One item of the list by chance. An empty list is an error. |
| `random.shuffle(items: list)` | list | A new list with the items in an order by chance. |
| `random.seed(seed: int)` | unit | Where chance starts. The same number gives the same row of numbers again. |
| `random.bits(seed: int, index: int)` | int | A number that looks like chance, 64 bits of it. The same `seed` and `index` always give the same one. |
| `random.unit(seed: int, index: int)` | float | A number from 0 up to 1 that looks like chance. The same `seed` and `index` always give the same one. |

## value

| Call | Gives | What it does |
| --- | --- | --- |
| `core.value.typeof(value: dynamic)` | text | The name of the type a value has now, such as `"int"` or `"list"`. |

## format

| Call | Gives | What it does |
| --- | --- | --- |
| `core.format.render(template: text, values: list)` | text | Puts the values into the `{}` of the template, in their order. |

## text

| Call | Gives | What it does |
| --- | --- | --- |
| `core.text.trim(value: text)` | text | The text without the blanks at its start and end. |
| `core.text.upper(value: text)` | text | The text in capital letters. |
| `core.text.lower(value: text)` | text | The text in small letters. |
| `core.text.slice(value: text, start: int, end: int)` | text | The letters from `start` up to `end`, the first being 0. `end` isn't in it. |
| `core.text.starts_with(value: text, start: text)` | bool | Whether the text starts with the other one. |
| `core.text.ends_with(value: text, end: text)` | bool | Whether the text ends with the other one. |
| `core.text.replace(value: text, old: text, new: text)` | text | The text with `new` wherever `old` was. |
| `core.text.index_of(value: text, needle: text)` | int | How many letters are before the other text, or -1 if it is not in there. |
| `core.text.int(value: text)` | int | The whole number written in the text. `try core.text.int(typed) else 0` takes another one if there is none. |
| `core.text.float(value: text)` | float | The number written in the text, with or without a point. |
| `core.text.to_fixed(value: float, decimals: int)` | text | The number as a text with so many decimals. `core.text.to_fixed(2.5, 2)` is `"2.50"`. |
| `core.text.split(value: text, separator: text)` | list<text> | The parts of the text between the separators. |
| `core.text.join(items: list, separator: text)` | text | One text from the texts of a list, with the separator between them. |
| `core.text.repeat(value: text, times: int)` | text | The text so many times in a row. `core.text.repeat("-", 3)` is `"---"`. |

## list

| Call | Gives | What it does |
| --- | --- | --- |
| `core.list.slice(value: list, start: int, end: int)` | list | The items from `start` up to `end`, the first being 0. `end` isn't in it. |
| `core.list.concat(left: list, right: list)` | list | A new list with the items of both. |
| `core.list.equal(left: list, right: list)` | bool | Whether both lists hold the same items in the same order, also in lists and maps inside of them. `==` only says whether they are one and the same list. |
| `core.list.reverse(value: list)` | list | A new list with the items from the last to the first. |
| `core.list.index_of(value: list, item: dynamic)` | int | The place of an item in the list, or -1 if it is not in there. |
| `core.list.sort(value: list)` | list | A new list with the smallest first. It holds numbers alone or texts alone. |

## map

| Call | Gives | What it does |
| --- | --- | --- |
| `core.map.keys(value: map)` | list<text> | The keys of the map as a list. |
| `core.map.values(value: map)` | list | The values of the map as a list. |
| `core.map.with(value: map, key: text, item: dynamic)` | map | A copy of the map in which the key has this value. |
| `core.map.without(value: map, key: text)` | map | A copy of the map that doesn't have the key. |
| `core.map.equal(left: map, right: map)` | bool | Whether both maps have the same keys with the same values, in any order. `==` only says whether they are one and the same map. |

## text

| Call | Gives | What it does |
| --- | --- | --- |
| `core.text.pad_end(value: text, width: int, fill: text?)` | text | The text with `fill` behind it until it has `width` letters, which are blanks if none is given. Makes columns. |
| `core.text.pad_start(value: text, width: int, fill: text?)` | text | The text with `fill` in front of it until it has `width` letters. `core.text.pad_start("7", 3, "0")` is `"007"`. |

## color

| Call | Gives | What it does |
| --- | --- | --- |
| `core.color.from_hex(hex: int)` | vec4 | The color of a number like `0xRRGGBB`, or `0xRRGGBBAA` with its opacity. |
| `core.color.oklch(l: float, c: float, h: angle)` | vec4 | A color from its lightness (0 to 1), its strength (from 0) and its hue as an angle. |
| `core.color.to_oklch(color: vec4)` | vec4 | The lightness, the strength, the hue in degrees and the opacity of a color. |
| `core.color.lighter(color: vec4, amount: float)` | vec4 | The color with this much more lightness, 0 to 1. |
| `core.color.darker(color: vec4, amount: float)` | vec4 | The color with this much less lightness, 0 to 1. |
| `core.color.gradient(from: vec4, to: vec4, steps: int)` | list | A list of `steps` colors that go evenly from one to the other. At least 2. |

## hidl

| Call | Gives | What it does |
| --- | --- | --- |
| `hidl.parse(source: text)` | dynamic | The value that a text in the way of HIDL stands for. |
| `hidl.stringify(value: dynamic)` | text | The value as a text in the way of HIDL, for `hidl.parse`. |

## Without a module

| Call | Gives | What it does |
| --- | --- | --- |
| `print(value: dynamic)` | unit | Writes to the output, without going to the next line. |
| `println(value: dynamic)` | unit | Writes a line to the output. |
| `read_line()` | text? | Waits for a line somebody types into the terminal and gives it without its end, or `null` when no more comes. A game has no terminal, so there it is always `null`. |

## log

| Call | Gives | What it does |
| --- | --- | --- |
| `log.info(value: dynamic)` | unit | Writes a line with `[info]` in front. |
| `log.warn(value: dynamic)` | unit | Writes a line with `[warn]` in front. |
| `log.error(value: dynamic)` | unit | Writes a line with `[error]` in front. |

## ui

| Call | Gives | What it does |
| --- | --- | --- |
| `core.ui.app(title: text)` | dynamic | A program with this title, its windows and its theme. Needs ui. |
| `core.ui.window(spec: dynamic)` | dynamic | A window. Takes `title`, `width`, `height`, `resizable`, `theme` and `root`, what it shows. Needs ui. |
| `core.ui.run(window: dynamic)` | int | Shows the window and goes on when it is closed. Needs ui. |
| `core.ui.stack(spec: dynamic)` | dynamic | Holds its `children` below each other. Needs ui. |
| `core.ui.row(spec: dynamic)` | dynamic | Holds its `children` beside each other. Needs ui. |
| `core.ui.column(spec: dynamic)` | dynamic | Holds its `children` below each other. Needs ui. |
| `core.ui.panel(spec: dynamic)` | dynamic | A box with a background around its `children`. Needs ui. |
| `core.ui.scroll(spec: dynamic)` | dynamic | Holds its `children` below each other and can be scrolled. Needs ui. |
| `core.ui.label(spec: dynamic)` | dynamic | Shows a text. Takes the text, or an object with `text`. Needs ui. |
| `core.ui.button(spec: dynamic)` | dynamic | Can be pressed. Takes its text, or an object with `label`. Needs ui. |
| `core.ui.textbox(spec: dynamic)` | dynamic | A line to type in. Takes its text, or an object with `value`. Needs ui. |
| `core.ui.image(spec: dynamic)` | dynamic | Shows an image. Takes its file, or an object with `src`. Needs ui. |
| `core.ui.style(node: dynamic, styles: dynamic)` | dynamic | Sets fields of a part that is there already, and gives it back. Needs ui. |
| `core.ui.theme(spec: dynamic)` | dynamic | The colors of a window, by a name such as `"dark"`, or an object with the ones to change. Needs ui. |
| `core.ui.state(initial: dynamic)` | dynamic | A value that parts of a window can show and change. Needs ui. |
| `core.ui.bind(state: dynamic, key: text)` | dynamic | Connects a part with the field `key` of a state. Needs ui. |
| `core.ui.dispatch(node_id: int, event: text)` | int | Notes an event for a part. Gives how many are waiting. Needs ui. |
| `core.ui.layout_tree(root: dynamic)` | dynamic | Where each part is and how big, as an object. Needs ui. |
| `core.ui.checkbox(checked_or_spec: dynamic)` | dynamic | A box to tick. Takes whether it is ticked, or an object. Needs ui. |
| `core.ui.slider(value_or_spec: dynamic)` | dynamic | A value to drag. Takes the value, or an object. Needs ui. |

## json

| Call | Gives | What it does |
| --- | --- | --- |
| `json.parse(source: text)` | dynamic | Make a value of JSON text. With a type, `let save: Save = json.parse(text)`, it becomes a struct, otherwise maps and lists. |
| `json.try_parse(source: text)` | dynamic | Like `json.parse`, but `null` if the text or a value in it doesn't fit, `let save: Save? = json.try_parse(text)`. |
| `json.stringify(value: dynamic)` | text | Make JSON text of a value, which `json.parse` reads again. |
| `json.stringify_pretty(value: dynamic)` | text | Like `json.stringify`, with a line for each value. |
| `json.encode(value: dynamic, options: map)` | text | Encode a value as JSON with `pretty`, `bytes` and `tagged` options. |
| `json.get_path(value: dynamic, pointer: text)` | dynamic | The value at an RFC 6901 JSON Pointer, or null. |
| `json.read_file(path: text)` | dynamic | Read a JSON file, as `json.parse` does with a text, `let save: Save = json.read_file(path)`. Needs fs. |
| `json.write_file(path: text, value: dynamic, pretty: bool?)` | unit | Write a value to a JSON file atomically. Needs fs. |

## hor

| Call | Gives | What it does |
| --- | --- | --- |
| `hor.encode(value: dynamic)` | text | Write a value as one line of HIDL data. |
| `hor.encode_pretty(value: dynamic)` | text | Write a value as formatted HIDL data. |
| `hor.decode(text: text)` | dynamic | Read HIDL data text without running any code. |
| `hor.try_decode(text: text)` | dynamic | Read HIDL data text, or return null when it is invalid. |
| `hor.apply(target: dynamic, data: dynamic)` | dynamic | Copy matching fields of loaded data onto a live object or class instance. |
| `hor.save(path: text, value: dynamic)` | unit | Save a value to a .hor file atomically. Needs fs. |
| `hor.load(path: text)` | dynamic | Load a value from a .hor file. Needs fs. |
| `hor.try_load(path: text)` | dynamic | Load a value from a .hor file, or return null. Needs fs. |

## toml

| Call | Gives | What it does |
| --- | --- | --- |
| `toml.parse(source: text)` | map | Make a value of TOML text. With a type, `let settings: Settings = toml.parse(text)`, it becomes a struct, otherwise maps and lists. |
| `toml.try_parse(source: text)` | map | Like `toml.parse`, but `null` if the text or a value in it doesn't fit. |
| `toml.stringify(value: dynamic)` | text | Encode a map or object as TOML text. |

## csv

| Call | Gives | What it does |
| --- | --- | --- |
| `csv.parse(source: text, options: map?)` | list | Make a list of CSV text. With a type, `let sales: list<Sale> = csv.parse(text)`, each row becomes a struct, otherwise a map keyed by the header row or a list. Options: `headers`, `false` if the first row is data already, `delimiter`, and `trim` for spaces around the values. |
| `csv.stringify(rows: list, options: map?)` | text | Encode a list of maps or lists as CSV text. Options: `headers`, `delimiter`, `trim`. |

## compress

| Call | Gives | What it does |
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

| Call | Gives | What it does |
| --- | --- | --- |
| `archive.create_zip(entries: map)` | Buffer<u8> | Build a zip in memory from a map of names to text or bytes. |
| `archive.read_zip(data: Buffer<u8>)` | map<text, Buffer<u8>> | Read a zip held in memory as a map of names to bytes. |
| `archive.zip_dir(src_dir: text, dst_zip: text)` | int | Zip the files of a directory and return the entry count. Needs fs. |
| `archive.unzip(src_zip: text, dst_dir: text)` | list<text> | Extract a zip file safely and return the paths written. Needs fs. |
| `archive.list_zip(src_zip: text)` | list<ArchiveEntry> | List the entries of a zip file. Needs fs. |
| `archive.read_zip_entry(src_zip: text, entry: text)` | Buffer<u8> | Read one entry of a zip file as bytes. Needs fs. |
| `archive.read_zip_text(src_zip: text, entry: text)` | text | Read one entry of a zip file as UTF-8 text. Needs fs. |
| `archive.tar_gz_dir(src_dir: text, dst_file: text)` | int | Pack a directory as tar.gz and return the entry count. Needs fs. |
| `archive.tar_dir(src_dir: text, dst_file: text)` | int | Pack a directory as tar and return the entry count. Needs fs. |
| `archive.untar_gz(src_file: text, dst_dir: text)` | list<text> | Extract a tar.gz file safely and return the paths written. Needs fs. |
| `archive.untar(src_file: text, dst_dir: text)` | list<text> | Extract a tar file safely and return the paths written. Needs fs. |
| `archive.list_tar_gz(src_file: text)` | list<ArchiveEntry> | List the entries of a tar.gz file. Needs fs. |
| `archive.list_tar(src_file: text)` | list<ArchiveEntry> | List the entries of a tar file. Needs fs. |

## regex

| Call | Gives | What it does |
| --- | --- | --- |
| `regex.is_match(pattern: text, subject: text)` | bool | Whether the pattern matches anywhere. |
| `regex.find(pattern: text, subject: text)` | RegexMatch? | The first match, or `null` if there is none. |
| `regex.find_all(pattern: text, subject: text)` | list<RegexMatch> | Every match. |
| `regex.captures(pattern: text, subject: text)` | RegexCaptures? | The groups of the first match, or `null` if there is none. |
| `regex.captures_all(pattern: text, subject: text)` | list<RegexCaptures> | The groups of every match. |
| `regex.replace(pattern: text, subject: text, replacement: text)` | text | Replace the first match. `$1` and `${name}` refer to groups. |
| `regex.replace_all(pattern: text, subject: text, replacement: text)` | text | Replace every match. `$1` and `${name}` refer to groups. |
| `regex.split(pattern: text, subject: text)` | list<text> | Cut the text at every match. |
| `regex.escape(subject: text)` | text | Escape text so that a pattern matches it literally. |

## crypto

| Call | Gives | What it does |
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
| `crypto.constant_time_eq(a: dynamic, b: dynamic)` | bool | Compare two byte strings in time that does not depend on where they differ. |
| `crypto.uuid_v4()` | text | A new random UUID. Needs entropy. |
| `crypto.random_bytes(count: int)` | Buffer<u8> | Random bytes from the operating system. Needs entropy. |
| `crypto.random_int(min: int, max: int)` | int | A random integer from `min` to `max`, both included. Needs entropy. |
| `crypto.random_float()` | float | A random number from 0 up to, but not including, 1. Needs entropy. |

## path

| Call | Gives | What it does |
| --- | --- | --- |
| `path.join(a: text, b: text)` | text | Join two paths. An absolute second path replaces the first. |
| `path.join_all(parts: list<text>)` | text | Join a list of paths from left to right. |
| `path.dirname(path: text)` | text | The path without its last component. |
| `path.basename(path: text)` | text | The last component of the path. |
| `path.stem(path: text)` | text | The file name without its extension. |
| `path.ext(path: text)` | text | The extension, without the dot. |
| `path.with_ext(path: text, ext: text)` | text | The path with another extension. |
| `path.normalize(path: text)` | text | Remove `.` and resolve `..` by text alone. |
| `path.is_absolute(path: text)` | bool | Whether the path is absolute. |
| `path.relative(path: text, base: text)` | text | The way from `base` to `path`. |
| `path.separator()` | text | The path separator of this system. |
| `path.absolute(path: text)` | text | The path made absolute against the working directory. Needs fs. |

## fs

| Call | Gives | What it does |
| --- | --- | --- |
| `fs.read_text(path: text)` | text | Read a whole UTF-8 file as text. Needs fs. |
| `fs.try_read_text(path: text)` | text? | Read a whole UTF-8 file as text, or `null` when that is not possible. Needs fs. |
| `fs.read_bytes(path: text)` | Buffer<u8> | Read a whole file as bytes. Needs fs. |
| `fs.read_lines(path: text)` | list<text> | Read a UTF-8 file as a list of lines. Needs fs. |
| `fs.write_text(path: text, content: text, atomic: bool?)` | unit | Create or replace a file with text. Pass `true` to replace it atomically. Needs fs. |
| `fs.write_bytes(path: text, data: dynamic, atomic: bool?)` | unit | Create or replace a file with bytes. Pass `true` to replace it atomically. Needs fs. |
| `fs.append_text(path: text, content: text)` | unit | Add text at the end of a file, creating it when missing. Needs fs. |
| `fs.exists(path: text)` | bool | Whether anything exists at the path. Needs fs. |
| `fs.is_file(path: text)` | bool | Whether the path is a file. Needs fs. |
| `fs.is_dir(path: text)` | bool | Whether the path is a directory. Needs fs. |
| `fs.mkdir_all(path: text)` | unit | Create a directory and any missing parents. Needs fs. |
| `fs.remove_file(path: text)` | unit | Delete a file. Needs fs. |
| `fs.remove_dir(path: text, recursive: bool?)` | unit | Delete an empty directory, or a whole tree when `recursive` is `true`. Needs fs. |
| `fs.copy(from: text, to: text)` | unit | Copy a file, replacing the destination. Needs fs. |
| `fs.rename(from: text, to: text)` | unit | Move or rename a file or directory. Needs fs. |
| `fs.list_dir(path: text)` | list<text> | The names in a directory, sorted. Needs fs. |
| `fs.walk(path: text, max_depth: int?)` | list<FileEntry> | Everything under a directory, also in the directories inside of it. Needs fs. |
| `fs.glob(pattern: text)` | list<text> | The paths matching a pattern such as `src/**/*.hor`. Needs fs. |
| `fs.stat(path: text)` | FileInfo | What the system knows of a file or a directory, such as its size. Needs fs. |
| `fs.data_dir(name: text)` | text | The directory where the program with this name keeps what it remembers. It is made if it isn't there. Needs fs. |
| `fs.temp_dir()` | text | The directory for temporary files. Needs fs. |
| `fs.temp_file(prefix: text?)` | text | Create a new, empty temporary file and return its path. Needs fs. |

## time

| Call | Gives | What it does |
| --- | --- | --- |
| `time.now_ms()` | int | Milliseconds since the Unix epoch. Needs clock. |
| `time.now_iso()` | text | The current time as RFC 3339 text in UTC. Needs clock. |
| `time.format(unix_ms: int, pattern: text)` | text | Format a Unix time in UTC with a pattern such as `%Y-%m-%d %H:%M`. Needs clock. |
| `time.parse_iso(iso: text)` | int | Read RFC 3339 text as milliseconds since the Unix epoch. Needs clock. |
| `time.instant_ns()` | int | A monotonic reading in nanoseconds, for measuring durations. Needs clock. |
| `time.elapsed_ms(start_ns: int)` | float | Milliseconds since a reading from `time.instant_ns`. Needs clock. |
| `time.sleep_ms(ms: int)` | unit | Wait for a number of milliseconds. Needs clock. |

## env

| Call | Gives | What it does |
| --- | --- | --- |
| `env.get(name: text)` | text? | An environment variable, or `null` when unset. Needs env. |
| `env.vars()` | map<text, text> | Every environment variable. Needs env. |
| `env.args()` | list<text> | The arguments given to the script. Needs env. |
| `env.cwd()` | text | The working directory. Needs env. |
| `env.exe()` | text | The path of the running program. Needs env. |
| `env.os()` | text | The operating system, such as `windows` or `linux`. Needs env. |
| `env.arch()` | text | The processor architecture, such as `x86_64`. Needs env. |

## process

| Call | Gives | What it does |
| --- | --- | --- |
| `process.run(cmd: text, args: list<text>, options: map?)` | ProcessResult | Run a program and wait. Returns `{ status, ok, stdout, stderr }`. Options: `cwd`, `env`, `stdin`, `timeout_ms`. Needs process. |
| `process.id()` | int | The id of this process. Needs process. |

## net

| Call | Gives | What it does |
| --- | --- | --- |
| `net.tcp_connect(addr: text, timeout_ms: int?)` | TcpStream | Open a TCP connection to host:port, within 10 s unless told otherwise. Needs net. |
| `net.tcp_listen(addr: text)` | TcpListener | Listen for TCP connections on host:port; port 0 picks a free one. Needs net. |
| `net.udp_bind(addr: text)` | UdpSocket | Bind a UDP socket to host:port; port 0 picks a free one. Needs net. |
| `net.resolve(host_port: text)` | list<text> | Resolve host:port to a list of socket addresses. Needs net. |
| `net.tcp_listener_accept(listener: TcpListener, timeout_ms: int?)` | TcpStream? | Wait for a connection; null when the timeout passes first. Needs net. |
| `net.tcp_listener_local_addr(listener: TcpListener)` | text | The address the listener is bound to. Needs net. |
| `net.tcp_listener_close(listener: TcpListener)` | unit | Stop listening. Needs net. |
| `net.tcp_read(stream: TcpStream, max_bytes: int)` | Buffer<u8> | Read up to max_bytes; an empty buffer means the stream ended. Needs net. |
| `net.tcp_read_exact(stream: TcpStream, n: int)` | Buffer<u8> | Read exactly n bytes, failing if the stream ends first. Needs net. |
| `net.tcp_read_line(stream: TcpStream)` | text? | Read one line without its ending, or null at the end of the stream. Needs net. |
| `net.tcp_read_text(stream: TcpStream, max_bytes: int)` | text | Read up to about max_bytes of UTF-8 text; empty at the end of the stream. Needs net. |
| `net.tcp_write(stream: TcpStream, data: dynamic)` | int | Send all of a text or byte buffer and return the byte count. Needs net. |
| `net.tcp_write_bytes(stream: TcpStream, buffer: Buffer<u8>)` | int | Send all of a byte buffer and return the byte count. Needs net. |
| `net.tcp_flush(stream: TcpStream)` | unit | Flush buffered output. Needs net. |
| `net.tcp_set_timeout(stream: TcpStream, ms: int)` | unit | Set the read and write timeout in milliseconds. Needs net. |
| `net.tcp_set_nodelay(stream: TcpStream, enabled: bool)` | unit | Enable or disable Nagle's algorithm (true disables it). Needs net. |
| `net.tcp_peer_addr(stream: TcpStream)` | text | The address of the other end. Needs net. |
| `net.tcp_local_addr(stream: TcpStream)` | text | The address of this end. Needs net. |
| `net.tcp_shutdown(stream: TcpStream)` | unit | Stop sending; the peer sees the end of the stream and reading still works. Needs net. |
| `net.tcp_close(stream: TcpStream)` | unit | Close the connection. Needs net. |
| `net.udp_send_to(socket: UdpSocket, data: dynamic, addr: text)` | int | Send one datagram to host:port and return the byte count. Needs net. |
| `net.udp_recv_from(socket: UdpSocket, max_bytes: int, timeout_ms: int?)` | Datagram? | Receive one datagram, or null on timeout. Needs net. |
| `net.udp_set_broadcast(socket: UdpSocket, enabled: bool)` | unit | Allow or forbid sending to broadcast addresses. Needs net. |
| `net.udp_local_addr(socket: UdpSocket)` | text | The address the socket is bound to. Needs net. |
| `net.udp_close(socket: UdpSocket)` | unit | Close the socket. Needs net. |

## http

| Call | Gives | What it does |
| --- | --- | --- |
| `http.get(url: text, headers: map?)` | HttpResponse | Send a GET request. Needs net. |
| `http.delete(url: text, headers: map?)` | HttpResponse | Send a DELETE request. Needs net. |
| `http.head(url: text, headers: map?)` | HttpResponse | Send a HEAD request. Needs net. |
| `http.post(url: text, body: dynamic, headers: map?)` | HttpResponse | Send a POST request with a text or byte body. Needs net. |
| `http.put(url: text, body: dynamic, headers: map?)` | HttpResponse | Send a PUT request with a text or byte body. Needs net. |
| `http.patch(url: text, body: dynamic, headers: map?)` | HttpResponse | Send a PATCH request with a text or byte body. Needs net. |
| `http.post_json(url: text, value: dynamic, headers: map?)` | HttpResponse | POST a value as JSON. Needs net. |
| `http.put_json(url: text, value: dynamic, headers: map?)` | HttpResponse | PUT a value as JSON. Needs net. |
| `http.request(options: map)` | HttpResponse | Send a request described by { method, url, headers, body, json, timeout_ms, follow_redirects }. Needs net. |
| `http.download(url: text, dest_path: text)` | HttpDownload | Save the body of a successful GET to a file, replacing it atomically. Needs net, fs. |
| `http.listen(addr: text)` | HttpServer | Start a web server that the script polls with next_request. Needs net. |
| `http.serve(addr: text, routes_or_handler: dynamic)` | HttpServer | Start a web server with a function for each route. The functions run while `main` waits and after it is through, and may wait themselves. Needs net. |
| `http.stop_all()` | unit | Close every web server of this thread. Needs net. |
| `http.server_route(server: HttpServer, method: text, pattern: text, name: text)` | unit | Name a method and pattern; requests carry the name and parameters. Needs net. |
| `http.server_cors(server: HttpServer, origin: text, options: map?)` | unit | Allow cross-origin requests and answer pre-flight requests. Needs net. |
| `http.server_socket_limits(server: HttpServer, options: map)` | unit | How many web sockets there may be, and how much may wait at them. Takes `connections`, `message_bytes`, `waiting_bytes` and `all_waiting_bytes`. Needs net. |
| `http.server_next_request(server: HttpServer, timeout_ms: int)` | HttpRequest? | Wait for the next request; null when the timeout passes first. Needs net. |
| `http.server_respond(server: HttpServer, request_id: int, response: dynamic)` | unit | Answer the request with this id. Needs net. |
| `http.server_pending(server: HttpServer)` | int | How many requests are waiting for an answer. Needs net. |
| `http.server_close(server: HttpServer)` | unit | Close the server; unanswered requests get status 500. Needs net. |
| `http.request_respond(request: HttpRequest, response: dynamic)` | unit | Answer this request; the same as its respond() method. Needs net. |
| `http.text_response(status: int, text: text)` | dynamic | A plain text response. Needs net. |
| `http.html_response(status: int, html: text)` | dynamic | An HTML response. Needs net. |
| `http.json_response(status: int, value: dynamic)` | dynamic | A response with a value encoded as JSON. Needs net. |
| `http.hor_response(status: int, value: dynamic)` | dynamic | A response with a value encoded as HIDL data. Needs net. |
| `http.bytes_response(status: int, data: dynamic, content_type: text)` | dynamic | A response with raw bytes and a content type. Needs net. |
| `http.redirect(url: text, status: int?)` | dynamic | A redirect to another URL, 302 unless told otherwise. Needs net. |
| `http.response(options: map)` | dynamic | A response from { status, headers, content_type, body, bytes, json }. Needs net. |
| `http.server_static_dir(server: HttpServer, url_prefix: text, dir: text)` | unit | Serve the files of a directory below a URL prefix. Needs net, fs. |
| `http.file_response(path: text)` | dynamic | A response that sends a file. Needs net, fs. |
| `http.response_json(response: dynamic)` | dynamic | Parse the body of a response, a request or a message as JSON; the same as its json() method. Needs net. |

## ffi

| Call | Gives | What it does |
| --- | --- | --- |
| `ffi.load(path: text)` | Library | Load a native plugin from a library file. Needs ffi. |
| `ffi.plugin(name: text)` | Library | The plugin of this project with that name, built by `hidl plugin build`. Needs ffi. |
| `ffi.library_call(library: Library, function: text, args: list?)` | dynamic | Call a function of a plugin with a list of arguments. Needs ffi. |
| `ffi.library_functions(library: Library)` | list | The functions of a plugin, as `{ name, doc, params, result }`. Needs ffi. |
| `ffi.library_has(library: Library, function: text)` | bool | Whether a plugin has a function. Needs ffi. |
| `ffi.library_close(library: Library)` | unit | Close a plugin handle. Needs ffi. |

## ws

| Call | Gives | What it does |
| --- | --- | --- |
| `await ws.connect(url: text, headers: map<text, text>? = null)` | WebSocket | Opens a connection to an address that begins with `ws://` or `wss://`. If nobody is there or the certificate is wrong, that is an error, which `try` takes. Needs net. |

## Types of the library

What a function above gives under one of these names has these parts. A script can write the name as a type, as in `func shown(answer: HttpResponse): text`. A type of its own with the same name comes first.

### Error

Why something failed, as `catch (error)` gives it.

| Part | Type | What it is |
| --- | --- | --- |
| `message` | text | What went wrong, in a sentence. After `throw` it is the text that stood there. |
| `code` | text | The kind of the failure, such as `V003` for an index that isn't in the list. After `throw` it is `V010`, and after an `assert` that isn't so `V013`. |
| `file` | text | The file in which it failed. |
| `line` | int | The line in which it failed, the first one being 1. |

### HttpResponse

What a server answered.

| Part | Type | What it is |
| --- | --- | --- |
| `status` | int | The number the server answered with, 200 if all went well and 404 if there is nothing there. |
| `ok` | bool | Whether the status is one from 200 to 299. |
| `headers` | map<text, text> | The headers, by their names in small letters. |
| `body` | text | The answer as a text. It is empty if the answer is longer than a text may be, 64 MB, and `bytes` has it then. |
| `bytes` | Buffer<u8> | The answer as it came, for a file or an image. |
| `json()` | dynamic | Calls `http.response_json`. |

### HttpDownload

What came of a download.

| Part | Type | What it is |
| --- | --- | --- |
| `status` | int | The number the server answered with. |
| `ok` | bool | Whether the status is one from 200 to 299. Only then is there a file. |
| `bytes` | int | How many bytes were written. |
| `path` | text | Where the file is. |

### HttpRequest

What somebody asks a web server for.

| Part | Type | What it is |
| --- | --- | --- |
| `id` | int | Its number, for `respond` of the server. |
| `method` | text | `GET`, `POST` or another one. |
| `path` | text | The path without what stands behind the `?`. |
| `query` | map<text, text> | What stands behind the `?`, by its names. |
| `params` | map<text, text> | What stood where the route has a name such as `:id`. |
| `route` | text? | The name of the route it fits, or `null` if it fits none. |
| `headers` | map<text, text> | The headers, by their names in small letters. |
| `body` | text | What was sent as a text. It is empty if that is longer than a text may be, 64 MB, and `bytes` has it then. |
| `bytes` | Buffer<u8> | What was sent as it came. |
| `remote_addr` | text | The address it came from. |
| `json()` | dynamic | Calls `http.response_json`. |
| `respond(response: dynamic)` | unit | Calls `http.request_respond`. |

### HttpServer

A web server of the program.

| Part | Type | What it is |
| --- | --- | --- |
| `addr` | text | The address it listens on, with the port. |
| `port` | int | The port it listens on. |
| `url` | text | The address to open in a browser. |
| `route(method: text, pattern: text, name: text)` | unit | Calls `http.server_route`. |
| `static_dir(url_prefix: text, dir: text)` | unit | Calls `http.server_static_dir`. |
| `cors(origin: text, options: map?)` | unit | Calls `http.server_cors`. |
| `socket_limits(options: map)` | unit | Calls `http.server_socket_limits`. |
| `next_request(timeout_ms: int)` | HttpRequest? | Calls `http.server_next_request`. |
| `respond(request_id: int, response: dynamic)` | unit | Calls `http.server_respond`. |
| `pending()` | int | Calls `http.server_pending`. |
| `close()` | unit | Calls `http.server_close`. |

### ProcessResult

How a program ended that was started with `process.run`.

| Part | Type | What it is |
| --- | --- | --- |
| `status` | int | Its exit code, 0 if all went well, or -1 if something ended it. |
| `ok` | bool | Whether the exit code is 0. |
| `stdout` | text | What it wrote to its standard output. |
| `stderr` | text | What it wrote to its standard error. |

### FileInfo

What the system knows of a file or a directory.

| Part | Type | What it is |
| --- | --- | --- |
| `size` | int | How many bytes it has. |
| `modified_ms` | int? | When it was changed last, as `time.now_ms` counts. |
| `created_ms` | int? | When it was made, or `null` where the system does not know it. |
| `is_file` | bool | Whether it is a file. |
| `is_dir` | bool | Whether it is a directory. |
| `readonly` | bool | Whether it may only be read. |

### FileEntry

A file or a directory that `fs.walk` found.

| Part | Type | What it is |
| --- | --- | --- |
| `path` | text | Its path. |
| `is_dir` | bool | Whether it is a directory. |
| `size` | int | How many bytes it has, 0 for a directory. |

### ArchiveEntry

A file or a directory in an archive.

| Part | Type | What it is |
| --- | --- | --- |
| `name` | text | Its path in the archive. |
| `size` | int | How many bytes it has when it is unpacked. |
| `compressed_size` | int? | How many bytes it takes up in a zip. `null` in a tar, which is packed as a whole. |
| `is_dir` | bool | Whether it is a directory. |

### RegexMatch

A part of a text that a pattern matches.

| Part | Type | What it is |
| --- | --- | --- |
| `text` | text | The part itself. |
| `start` | int | How many letters stand before it. |
| `end` | int | How many letters stand up to its end. |

### RegexCaptures

The groups of a match.

| Part | Type | What it is |
| --- | --- | --- |
| `text` | text | All that matches. |
| `groups` | list<text?> | What each group matches, without the whole. `null` for one that isn't part of it. |
| `named` | map<text, text?> | The same for groups with a name such as `(?<year>…)`. |

### TcpStream

A connection to another program.

| Part | Type | What it is |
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

Waits for connections from other programs.

| Part | Type | What it is |
| --- | --- | --- |
| `addr` | text | The address it listens on, with the port. |
| `port` | int | The port it listens on. |
| `accept(timeout_ms: int?)` | TcpStream? | Calls `net.tcp_listener_accept`. |
| `local_addr()` | text | Calls `net.tcp_listener_local_addr`. |
| `close()` | unit | Calls `net.tcp_listener_close`. |

### UdpSocket

Sends and receives datagrams.

| Part | Type | What it is |
| --- | --- | --- |
| `addr` | text | The address it receives on, with the port. |
| `port` | int | The port it receives on. |
| `send_to(data: dynamic, addr: text)` | int | Calls `net.udp_send_to`. |
| `recv_from(max_bytes: int, timeout_ms: int?)` | Datagram? | Calls `net.udp_recv_from`. |
| `set_broadcast(enabled: bool)` | unit | Calls `net.udp_set_broadcast`. |
| `local_addr()` | text | Calls `net.udp_local_addr`. |
| `close()` | unit | Calls `net.udp_close`. |

### Datagram

What a `UdpSocket` received.

| Part | Type | What it is |
| --- | --- | --- |
| `data` | Buffer<u8> | What was sent as it came. |
| `text` | text | The same as a text. |
| `addr` | text | The address it came from. |

### WebSocketMessage

What a `WebSocket` received.

| Part | Type | What it is |
| --- | --- | --- |
| `text` | text | What was sent, as a text. |
| `bytes` | Buffer<u8> | What was sent as it came. |
| `is_binary` | bool | Whether it was sent as bytes and not as a text. |
| `json()` | dynamic | Calls `http.response_json`. |

### Library

A plugin that `ffi.plugin` or `ffi.load` opened.

| Part | Type | What it is |
| --- | --- | --- |
| `name` | text | What the plugin calls itself. |
| `version` | text | Its version. |
| `path` | text | Where its file is. |
| `call(function: text, args: list?)` | dynamic | Calls `ffi.library_call`. |
| `functions()` | list | Calls `ffi.library_functions`. |
| `has(function: text)` | bool | Calls `ffi.library_has`. |
| `close()` | unit | Calls `ffi.library_close`. |

### WebSocketState

How a `WebSocket` is.

| Choice | What it says |
| --- | --- |
| `open` | Both sides can send. |
| `closed` | One side said goodbye. |
| `lost` | The connection broke, or nobody answered for 40 seconds. |
| `failed` | One side broke a rule, for example with a message that is too long. `reason` says which. |

### WebSocket

A connection over which both sides send whenever they want to. `ws.connect` opens one, and a route of `http.serve` that begins with `WS` gets one for each client. It stays for as long as something in the program holds it.

| Part | Type | What it is |
| --- | --- | --- |
| `url` | text | The address without a name, a password and what stands behind the `?`, because the keys to a server often stand there. |
| `request` | HttpRequest? | What the client asked for, with `params`, `query` and `headers`. `null` for a connection that `ws.connect` opened. |
| `state` | WebSocketState | Whether the connection is there, and if not how it ended. |
| `reason` | text | Why the connection ended, as whoever ended it said it. Empty if nobody said anything. |
| `code` | int? | The number that belongs to `reason`, such as 1000 for an ordinary goodbye. `null` if there is none. |
| `send(value: dynamic)` | bool | Sends a text as a text, a `Buffer<u8>` as bytes and everything else as JSON. It doesn't wait and never fails. `false` says that the connection is over. `true` doesn't say that it arrived, because a goodbye of the other side is heard only while the program waits, and in a game before the next tick. |
| `await receive()` | WebSocketMessage? | Waits for the next message and gives it, or `null` when the connection is over. |
| `close(code: int = 1000, reason: text = "")` | unit | Sends what still waits, says goodbye and doesn't wait for the answer. A number of your own is one from 3000 to 4999. |

## Numbers, vectors and rotations

These need no module either. What these give for a `number` has the type that adding the numbers would give, so a `float` stays one and an `f32` too. Whole numbers stay whole in `abs`, `min`, `max` and `clamp`, and the others make a `float` of them. A unit is kept, as in `max(10deg, turn)`.

| Call | Gives | What it does |
| --- | --- | --- |
| `abs(x: number)` | number | The number without its sign. An `int` stays an `int`. |
| `min(a: number, b: number)` | number | The smaller of two numbers. |
| `max(a: number, b: number)` | number | The larger of two numbers. |
| `clamp(x: number, lo: number, hi: number)` | number | The number, but no smaller than `lo` and no larger than `hi`. Limits the wrong way round are swapped. |
| `lerp(a: number, b: number, t: number)` | number | The number between `a` and `b` at `t`, where 0 is `a` and 1 is `b`. A `t` outside of that goes on past them. `a` and `b` can be two vectors. |
| `move_toward(current: number, target: number, delta: number)` | number | A step from `current` to `target` by at most `delta`, which stops exactly there. Two vectors move along the line between them. |
| `floor(x: number)` | number | The next whole number down. |
| `ceil(x: number)` | number | The next whole number up. |
| `round(x: number)` | number | The nearest whole number. A half goes away from zero. |
| `sqrt(x: number)` | number | The square root. |
| `sin(x: number)` | number | The sine of an angle such as `90deg`. A number without a unit is in radians. |
| `cos(x: number)` | number | The cosine of an angle such as `90deg`. A number without a unit is in radians. |
| `tan(x: number)` | number | The tangent of an angle such as `90deg`. A number without a unit is in radians. |
| `asin(x: number)` | angle | The angle that has this sine, from `-90deg` to `90deg`. Takes -1 to 1. |
| `acos(x: number)` | angle | The angle that has this cosine, from `0deg` to `180deg`. Takes -1 to 1. |
| `atan(x: number)` | angle | The angle that has this tangent, from `-90deg` to `90deg`. |
| `atan2(y: number, x: number)` | angle | The angle of the direction `(x, y)`, from `-180deg` to `180deg`. `y` comes first. |
| `pi` | float | Half a turn in radians, 3.14159265. An angle such as `180deg` needs none. |
| `vec2(x: float, y: float)` | vec2 | A vector of two numbers. |
| `vec3(x: float, y: float, z: float)` | vec3 | A vector of three numbers. |
| `vec4(x: float, y: float, z: float, w: float)` | vec4 | A vector of four numbers. |
| `ivec2(x: int, y: int)` | ivec2 | A vector of two whole numbers. |
| `slerp(from: quat, to: quat, t: float)` | quat | The rotation between two at `t`, which turns at an even speed. |
| `nlerp(from: quat, to: quat, t: float)` | quat | The rotation between two at `t`. It costs less than `slerp`, and its speed isn't quite even. |
| `rotate_vec3(rotation: quat, v: vec3)` | vec3 | The vector turned by a rotation. The same as `rotation * v`. |
| `transform_point(m: mat4, point: vec3)` | vec3 | The point moved, turned and scaled by a matrix. |
| `transform_vector(m: mat4, v: vec3)` | vec3 | The vector turned and scaled by a matrix, but not moved. |
| `transpose(m: mat4)` | mat4 | The matrix with its rows as columns. |
| `inverse(of)` | dynamic | What undoes a `quat` or a `mat4`. |
| `normalize(v)` | dynamic | The same direction with a length of one, of a vector or a `quat`. |
| `dot(a, b)` | f32 | The dot product of two vectors of one size, or of two `quat`. |
| `cross(a: vec3, b: vec3)` | vec3 | The cross product of two `vec3`. For two `vec2` it is one number, the Z of that. |
| `length(v)` | f32 | How long a vector is. |
| `distance(a, b)` | f32 | How far two points are from each other. |

## Lists, maps, texts and tasks

What a value of the language itself has behind its point, as in `scores.push(3)`. `T` is the type of the items. What else there is for them are the functions of `text`, `list` and `map` above, as in `core.text.upper(name)`.

### `list<T>`

| | Gives | What it does |
| --- | --- | --- |
| `length` | int | How many items the list has. |
| `push(item: T)` |  | Adds an item at the end. |
| `pop()` | T | Takes the last item out of the list and returns it. It is an error if the list is empty. |
| `insert(index: int, item: T)` |  | Puts an item in front of the one at an index. Those from there on move back. At `length` it is put at the end. |
| `remove(index: int)` | T | Takes the item at an index out of the list and returns it. Those after it move up. It is an error if there is no item at the index. |
| `clear()` |  | Takes everything out of the list. A loop that is going over it still visits what it had at the beginning. |
| `map(value)` | list | A new list with a value for every item. `it` is the item. |
| `filter(test)` | list<T> | A new list with the items the test is true for. `it` is the item. |
| `find(test)` | T? | The first item the test is true for, or `null` if there is none. |
| `any(test)` | bool | Whether the test is true for one of the items. It ends at the first of them. |
| `all(test)` | bool | Whether the test is true for every item. An empty list has none for which it isn't. |
| `sort_by(key)` | list<T> | A new list in the order of what the function gives for each item, the smallest first. `-item.price` turns it round for a number. |
| `min_by(key)` | T? | The item for which the function gives the smallest number or text, or `null` if the list is empty. |
| `max_by(key)` | T? | The item for which the function gives the largest number or text, or `null` if the list is empty. |
| `sum()` | T | The numbers of the list added together, and 0 for an empty one. |

### `map<text, T>`

| | Gives | What it does |
| --- | --- | --- |
| `length` | int | How many keys the map has. |
| `remove(key: text)` | T? | Takes a key out of the map and returns what stood there, or `null` if there was no such key. |
| `clear()` |  | Takes everything out of the map. A loop that is going over it still visits what it had at the beginning. |

### `text`

| | Gives | What it does |
| --- | --- | --- |
| `length` | int | How many characters the text has. |

### `Task<T>`

| | Gives | What it does |
| --- | --- | --- |
| `running` | bool | Whether it goes on still. A paused one does as well. `await` it for its result. |
| `paused` | bool | Set it to `true` and the task stands still, with all that it began itself. The times it waits for have as much left afterwards as they had. The work of a `thread func` can't be paused. |
| `stop()` |  | Ends it at the `await` where it is, with all that it began itself. Whoever waits for it can say what counts then, as in `try await task else null`. |

### `Buffer<T>`

| | Gives | What it does |
| --- | --- | --- |
| `length` | int | How many numbers the buffer holds. |
