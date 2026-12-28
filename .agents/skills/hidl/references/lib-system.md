# Library: network, other programs, windows

## process

| Call | Gives | What it does |
| --- | --- | --- |
| `process.run(cmd: text, args: list<text>, options: map?)` | ProcessResult | Run a program and wait. Returns `{ status, ok, stdout, stderr }`. Options: `cwd`, `env`, `stdin`, `timeout_ms`. Needs process. |
| `process.id()` | int | The id of this process. Needs process. |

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

## ws

| Call | Gives | What it does |
| --- | --- | --- |
| `await ws.connect(url: text, headers: map<text, text>? = null)` | WebSocket | Opens a connection to an address that begins with `ws://` or `wss://`. If nobody is there or the certificate is wrong, that is an error, which `try` takes. Needs net. |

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

## ffi

| Call | Gives | What it does |
| --- | --- | --- |
| `ffi.load(path: text)` | Library | Load a native plugin from a library file. Needs ffi. |
| `ffi.plugin(name: text)` | Library | The plugin of this project with that name, built by `hidl plugin build`. Needs ffi. |
| `ffi.library_call(library: Library, function: text, args: list?)` | dynamic | Call a function of a plugin with a list of arguments. Needs ffi. |
| `ffi.library_functions(library: Library)` | list | The functions of a plugin, as `{ name, doc, params, result }`. Needs ffi. |
| `ffi.library_has(library: Library, function: text)` | bool | Whether a plugin has a function. Needs ffi. |
| `ffi.library_close(library: Library)` | unit | Close a plugin handle. Needs ffi. |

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
