# HTTP and web sockets

## A server and its client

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

struct Answer { status: int, body: text }

thread func get(address: text): Answer {
    let response = http.get(address);
    Answer { status: response.status, body: response.body }
}

thread func post(address: text, title: text): int => http.post_json(address, new { title: title }).status;

func main() {
    let server = start("127.0.0.1:0");
    let address = $"{server.url}/notes";
    let all: list<Note> = json.parse((await get(address)).body);
    println(all);
    println(await post(address, ""));
    println(await post(address, "sleep"));
    println((await get($"{address}/1")).body);
    println((await get($"{address}/7")).status);
    server.close();
}
```
```text
[Note { title: "water the plants", done: false }]
400
201
{"title":"sleep","done":false}
404
```

- A route is `"METHOD /path/:name": request => …`. A value that it returns is sent as JSON, a text as text. `http.html_response`, `http.file_response` and
  `http.redirect` make other answers. `server.static_dir("/files", "public")` serves a folder.
- The request has `params`, `query`, `headers`, `body` and `json()`. Everything in it can be wrong: read it into a struct with `try`.
- Port 0 takes a free port, for tests. `server.url` has the address. A program with a server runs until it is closed or Ctrl+C.
- **`http.get` and the other requests hold up the whole program until the answer is there.** In a server or a window, where something else has to go on, put them into
  a `thread func` and `await` it, as above. It has to return plain data, not the `HttpResponse`. `await all(get(a), get(b))` asks both at once.
- An unknown route is answered with 404 as plain text. A route that throws gives 500 with the message, the file and the line: use `try` in it, and
  answer with `http.json_response(500, …)` where others may see it.
- Functions of a route may `await`. Others are answered meanwhile.
- `127.0.0.1` is reached from this computer only, `0.0.0.0` from the network. Say so before you open it.

## Asking a server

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

- A request fails only if nobody answers. A status such as 404 is an answer, so test `answer.ok`.
- Leave out the fields that you don't need. `...` at the end of a struct keeps them all the same.
- `http.request(new { method: "GET", url: address, timeout_ms: 5000 })` has all options. `http.download(address, path)` writes into a file.

## Web sockets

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

- `send` never waits. A text goes as text, a `Buffer<u8>` as bytes, everything else as JSON.
- `receive()` returns `null` when the connection is over. `socket.state` is then `closed`, `lost` or `failed`. Connect again after a pause.
- The connection ends when the function of the route ends.
- A game may use `ws.connect` with `uses: [net]`, but has no server.
