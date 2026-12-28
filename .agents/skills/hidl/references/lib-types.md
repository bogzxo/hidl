# Library: types and their members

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
