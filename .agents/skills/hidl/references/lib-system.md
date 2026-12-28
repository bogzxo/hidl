# Library: network, other programs, windows

## process

| Call | Returns | Description |
| --- | --- | --- |
| `process.run(cmd: text, args: list<text>, options: map?)` | ProcessResult | Run a program and wait. Returns `{ status, ok, stdout, stderr }`. Options: `cwd`, `env`, `stdin`, `timeout_ms`. Requires process. |
| `process.id()` | int | The id of this process. Requires process. |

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

## ws

| Call | Returns | Description |
| --- | --- | --- |
| `await ws.connect(url: text, headers: map<text, text>? = null)` | WebSocket | Opens a connection to an address that starts with `ws://` or `wss://`. Throws an error if the server can't be reached or its certificate is invalid. Requires net. |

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

## ffi

| Call | Returns | Description |
| --- | --- | --- |
| `ffi.load(path: text)` | Library | Load a native plugin from a library file. Requires ffi. |
| `ffi.plugin(name: text)` | Library | The plugin of this project with that name, built by `hidl plugin build`. Requires ffi. |
| `ffi.library_call(library: Library, function: text, args: list?)` | dynamic | Call a function of a plugin with a list of arguments. Requires ffi. |
| `ffi.library_functions(library: Library)` | list | The functions of a plugin, as `{ name, doc, params, result }`. Requires ffi. |
| `ffi.library_has(library: Library, function: text)` | bool | Whether a plugin has a function. Requires ffi. |
| `ffi.library_close(library: Library)` | unit | Close a plugin handle. Requires ffi. |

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
