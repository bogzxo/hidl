# Library: types and their members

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
