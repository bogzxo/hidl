# HTTP and WebSockets

## HTTP server and client

```hor run
struct Note { title: text, done: bool = false }

let notes: list<Note> = [Note { title: "water the plants" }];

func add(request: HttpRequest): dynamic {
    let note: Note? = try request.json() else null;
    if note == null || note.title == "" { return http.text_response(400, "A note needs a title"); }
    notes.push(note);
    http.json_response(201, note)
}

func start(address: text): HttpServer => http.serve(address, new {
    "GET /notes": request => notes,
    "GET /notes/:place": request => note_at(request.params["place"] ?? ""),
    "POST /notes": request => add(request),
});

func note_at(place: text): dynamic {
    let index = try core.text.int(place) else -1;
    index in 0..notes.length ? notes[index] : http.text_response(404, "No such note")
}

func main() {
    let server = start("127.0.0.1:0");
    let address = $"{server.url}/notes";
    let known: list<Note> = http.get(address).json();
    println(known);
    println(http.post_json(address, new { title: "" }).status);
    println(http.post_json(address, new { title: "sleep" }).status);
    let (second, none) = await all(http.get($"{address}/1"), http.get($"{address}/7"));
    println($"{second.body} {none.status}");
    server.close();
}
```
```text
[Note { title: "water the plants", done: false }]
400
201
{"title":"sleep","done":false} 404
```

- Routes use `"METHOD /path/:name": request => …`, serializing non-text return values as JSON and `text` as plain text.
- Use `http.html_response`, `http.file_response`, `http.redirect`, and `server.static_dir("/files", "public")` for custom or static responses.
- `HttpRequest` exposes `params`, `query`, `headers`, `body`, and `json()` (parse untrusted bodies into a struct inside `try`).
- Binding port `0` picks a free port for tests via `server.url` (a server keeps running until `server.close()` or `Ctrl+C`).
- `http.get` and other client calls need no `await` and suspend only the calling function so servers and windows stay responsive.
- Run parallel requests with `await all(http.get(a), http.get(b))` and bound latency with `try await http.get(a) within 3s else null`.
- Unknown routes return `404` plain text, and uncaught handler throws return `500` with message, file, and line (wrap public handlers in `try` and return `http.json_response(500, …)`).
- Route handlers may `await` without blocking other requests.
- **Network binding warning:** `127.0.0.1` binds loopback only, while `0.0.0.0` exposes the server to the network—confirm explicitly before binding `0.0.0.0`.

## Retrying HTTP client

```hor check
struct Release {
    tag_name: text,
    published_at: text = "",
    ...
}

func newest(repository: text): Release? {
    let address = $"https://api.github.com/repos/{repository}/releases/latest";
    let answer = try http.get(address, { "user-agent": "newest" }) else null;
    if answer == null || !answer.ok { return null; }
    answer.json()
}

func with_patience(repository: text): Release? {
    for pause in [0s, 1s, 4s] {
        await pause;
        let found = newest(repository);
        if found != null { return found; }
    }
    null
}

func main() { println(with_patience("rust-lang/rust")?.tag_name ?? "Nobody answers"); }
```

- HTTP calls throw only on transport failures, not non-2xx statuses such as `404`, so check `answer.ok`.
- Omit unneeded response fields or end the struct with `...` to retain extra fields.
- Use `http.request(new { method: "GET", url: address, timeout_ms: 5000 })` for full options and `http.download(address, path)` to stream to disk.

## WebSockets

```hor run
struct Line { who: text, words: text }

var everybody: list<WebSocket> = [];

func chat(socket: WebSocket) {
    everybody.push(socket);
    while true {
        let message = await socket.receive();
        if message == null { break; }
        let line: Line? = try message.json() else null;
        if line == null { continue; }
        for other in everybody { other.send(line); }
    }
    everybody = everybody.filter(other => other != socket);
}

func main() {
    let server = http.serve("127.0.0.1:0", new { "WS /chat": socket => chat(socket) });
    let socket = await ws.connect($"ws://127.0.0.1:{server.port}/chat");
    socket.send("no line");
    socket.send(Line { who: "Ann", words: "Hello" });
    let answer = try await socket.receive() within 5s else null;
    println(answer?.text ?? "nothing");
    socket.close();
    server.close();
}
```
```text
{"who":"Ann","words":"Hello"}
```

- `socket.send(...)` never blocks and sends `text` as text, `Buffer<u8>` as binary, and other values as JSON.
- `socket.receive()` returns `null` when disconnected (`socket.state` becomes `closed`, `lost`, or `failed`), after which a client should pause before reconnecting.
- Exiting a `"WS ..."` route handler closes that client connection.
- Games can call `ws.connect` with `uses: [net]` but cannot run an HTTP/WebSocket server.
