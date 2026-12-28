//! `std.http` driven from HIDL source: a script server on one thread, a script
//! client on another, over the loopback interface.
use hidl_compiler::{Module, Profile, bytecode::Program, try_compile};
use hidl_runtime::{Trap, Value as V, Vm, vm::Limits};
use hidl_std::{Capabilities, install, run_event_loop};
use std::sync::{Arc, LazyLock};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::made;

const WAIT: Duration = Duration::from_secs(20);

const SOURCE: &str = r#"
func url_of(srv: dynamic) => srv.url;

// ---- polled server -------------------------------------------------------------

func open(dir: text) {
    let srv = core.http.listen("127.0.0.1:0");
    srv.static_dir("/assets", dir);
    srv.cors("*");
    srv.route("GET", "/items/:id", "item");
    srv.route("POST", "/items", "create");
    srv.route("GET", "/stats", "stats");
    srv.route("GET", "/quit", "quit");
    srv
}

func run(srv: dynamic) {
    var running = true;
    var idle = 0;
    var served = 0;
    while (running && idle < 100) {
        let req = srv.next_request(100);
        if (req == null) {
            idle += 1;
        } else {
            idle = 0;
            served += 1;
            if (req.route == "item") {
                req.respond(core.http.json_response(200, new { id: req.params.id, q: req.query["q"] }));
            } else if (req.route == "create") {
                let data = req.json();
                srv.respond(req.id, core.http.json_response(201, new { name: data.name, agent: req.headers["x-test"] }));
            } else if (req.route == "stats") {
                req.respond(core.http.hor_response(200, new { hp: 3 }));
            } else if (req.route == "quit") {
                running = false;
                req.respond("bye");
            } else {
                req.respond(core.http.text_response(404, "no such page"));
            }
        }
    }
    srv.close();
    served
}

func ask(srv: HttpServer): HttpRequest? => srv.next_request(10000);
func answer(req: HttpRequest) { req.respond("fine"); }

// ---- handler server ------------------------------------------------------------

func main() => core.http.serve("127.0.0.1:0", new {
    "GET /api/items/:id": req => core.http.json_response(200, new { id: req.params.id, q: req.query["q"] }),
    "POST /api/items": req => core.http.json_response(201, req.json()),
    "GET /files/*rest": req => req.params.rest,
    "GET /health": req => "ok",
    "GET /boom": req => core.json.parse("["),
    "GET /manual": req => { req.respond(core.http.text_response(202, "manual")); null },
    "GET /quit": req => { core.http.stop_all(); "bye" },
});

// ---- client ----------------------------------------------------------------------

func fetch(url: text) {
    let res = core.http.get(url);
    [res.status, res.body, res.headers]
}

func get_item(url: text) {
    let res = core.http.get(url);
    let data = res.json();
    [res.status, data.id, data.q]
}

struct Item { id: text, q: text = "" }
func typed_item(url: text) {
    let item: Item = core.http.get(url).json();
    $"{item}"
}
struct Numbered { id: int }
func wrong_item(url: text) {
    let res = core.http.get(url);
    let item: Numbered = res.json();
    item.id
}

func create_item(url: text) {
    let res = core.http.post_json(url, new { name: "Ryu" }, new { "x-test": "yes" });
    let data = res.json();
    [res.status, res.ok, data.name, data.agent]
}

func echo_item(url: text) {
    let res = core.http.post_json(url, new { name: "Ken" });
    let data = res.json();
    [res.status, data.name]
}

func preflight(url: text) {
    let res = core.http.request(new {
        method: "OPTIONS",
        url: url,
        headers: new { origin: "http://example.test", "access-control-request-method": "POST" },
    });
    [res.status, res.headers]
}

func get(url: text): HttpResponse => core.http.get(url);
func save(url: text, path: text) => core.http.download(url, path);

// ---- both in one program ---------------------------------------------------------

func patient(): HttpServer => http.serve("127.0.0.1:0", new {
    "GET /slow": req => { await 300ms; "slow" },
    "GET /quick": req => "quick",
    "GET /never": req => { await 20s; "never" },
});

func to_itself(): text {
    let srv = patient();
    let base = srv.url;
    let (slow, quick) = await all(http.get($"{base}/slow"), http.get($"{base}/quick"));
    let first: HttpResponse = await race(http.get($"{base}/slow"), http.get($"{base}/quick"));
    let late = try await http.get($"{base}/never") within 200ms else null;
    let plain = http.get($"{base}/quick").body;
    let nobody = try http.request(new { url: $"{base}/never", timeout_ms: 100 }) else null;
    srv.close();
    $"{slow.body} {quick.body} {first.body} {late} {plain} {nobody}"
}

var rounds = 0;
async func beats() {
    while true {
        rounds += 1;
        await 10ms;
    }
}
func goes_on_meanwhile(): bool {
    let srv = patient();
    let beating = beats();
    let answer = http.get($"{srv.url}/slow");
    beating.stop();
    srv.close();
    answer.body == "slow" && rounds > 5
}
"#;

/// Compiled once and before a server starts, so that nobody waits for the compiler instead of the server.
static PROGRAM: LazyLock<Arc<Program>> = LazyLock::new(|| {
    let modules = [Module { path: "test.hor", source: SOURCE }];
    Arc::new(try_compile(&modules, Profile::Debug).unwrap())
});

fn vm() -> Vm {
    let mut vm = Vm::from_shared(PROGRAM.clone(), Limits::default()).unwrap();
    let mut caps = Capabilities::default();
    caps.net = true;
    caps.fs = true;
    install(&mut vm, caps).unwrap();
    vm
}

#[track_caller]
fn call(vm: &mut Vm, name: &str, args: &[V]) -> V {
    ended(vm, name, args).unwrap_or_else(|trap| panic!("{name}: {trap} {:?}", vm.fault()))
}

/// What the function gives when it has waited for everything it waits for.
fn ended(vm: &mut Vm, name: &str, args: &[V]) -> Result<V, Trap> {
    let id = vm.program().lookup("test.hor", name).unwrap();
    let mut result = vm.call(id, args);
    let mut since = Instant::now();
    let started = since;
    while let Err(Trap::Suspended(waits)) = result {
        // As `hidl run` does it.
        result = loop {
            match vm.poll_task_waiter_unhosted(waits, &mut since) {
                Ok(Some(done)) => break done,
                Err(_) if vm.fail_started() => continue,
                done => _ = done.unwrap(),
            }
            hidl_std::rest(vm);
            assert!(started.elapsed() < WAIT, "{name} takes too long");
        };
    }
    result
}

fn s(value: &str) -> V {
    V::Text(value.into())
}

#[track_caller]
fn text(value: &V) -> String {
    match value {
        V::Text(t) => t.as_str().to_owned(),
        other => panic!("not a text: {other:?}"),
    }
}

#[track_caller]
fn items(vm: &Vm, value: &V) -> Vec<V> {
    let V::List(list) = value else {
        panic!("not a list: {value:?}")
    };
    vm.heap().list(*list).unwrap().to_vec()
}

#[track_caller]
fn entry(vm: &Vm, value: &V, key: &str) -> V {
    let fields = match value {
        V::Map(map) => vm.heap().map(*map).unwrap(),
        V::Object(object) => vm.heap().object(*object).unwrap(),
        other => panic!("not a map or object: {other:?}"),
    };
    fields.get(key).cloned().unwrap_or(V::Null)
}

/// `[status, body, headers]` of a GET.
#[track_caller]
fn fetch(vm: &mut Vm, url: &str) -> (i64, String, V) {
    let got = call(vm, "fetch", &[s(url)]);
    let got = items(vm, &got);
    let V::Int(status) = got[0] else {
        panic!("status: {:?}", got[0])
    };
    (status, text(&got[1]), got[2].clone())
}

/// A server in the same program answers while the client waits for it, and several calls go on side by side.
#[test]
fn a_call_holds_nobody_up() {
    let mut vm = vm();
    let told = call(&mut vm, "to_itself", &[]);
    assert_eq!(text(&told), "slow quick quick null quick null");
    assert_eq!(call(&mut vm, "goes_on_meanwhile", &[]), V::Bool(true));
}

/// Where nobody goes on with a script that waits, the answer is there when the call comes back.
#[test]
fn a_call_that_cannot_wait_stands_still() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 1024]).unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 4\r\nconnection: close\r\n\r\nhere").unwrap();
    });
    let mut vm = vm();
    assert!(vm.set_can_wait(false));
    let id = vm.program().lookup("test.hor", "fetch").unwrap();
    let got = vm.call(id, &[s(&url)]).unwrap();
    assert_eq!(text(&items(&vm, &got)[1]), "here");
    server.join().unwrap();
}

#[test]
fn what_the_server_and_the_client_get_has_its_parts() {
    let site = tempfile::tempdir().unwrap();
    std::fs::write(site.path().join("hello.txt"), "hello file").unwrap();
    let folder = site.path().to_str().unwrap().to_owned();

    LazyLock::force(&PROGRAM);
    let (sender, receiver) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut vm = vm();
        let srv = call(&mut vm, "open", &[s(&folder)]);
        made::has_its_parts(vm.heap(), "HttpServer", &srv);
        let url = text(&call(&mut vm, "url_of", std::slice::from_ref(&srv)));
        sender.send(url).unwrap();
        let request = call(&mut vm, "ask", std::slice::from_ref(&srv));
        made::has_its_parts(vm.heap(), "HttpRequest", &request);
        call(&mut vm, "answer", &[request]);
        call(&mut vm, "run", &[srv]);
    });
    let base = receiver.recv_timeout(WAIT).unwrap();
    let mut vm = vm();
    let answer = call(&mut vm, "get", &[s(&format!("{base}/items/3?q=4"))]);
    made::has_its_parts(vm.heap(), "HttpResponse", &answer);
    let copy = site.path().join("copy.txt");
    let file = format!("{base}/assets/hello.txt");
    let saved = call(&mut vm, "save", &[s(&file), s(copy.to_str().unwrap())]);
    made::has_its_parts(vm.heap(), "HttpDownload", &saved);
    fetch(&mut vm, &format!("{base}/quit"));
    server.join().unwrap();
}

#[test]
fn polled_server_serves_routes_files_and_cors() {
    let site = tempfile::tempdir().unwrap();
    let public = site.path().join("public");
    std::fs::create_dir(&public).unwrap();
    std::fs::write(public.join("hello.txt"), "hello file").unwrap();
    std::fs::write(public.join("index.html"), "<h1>home</h1>").unwrap();
    std::fs::write(site.path().join("secret.txt"), "TOPSECRET").unwrap();
    let folder = public.to_str().unwrap().to_owned();

    LazyLock::force(&PROGRAM);
    let (sender, receiver) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut vm = vm();
        let srv = call(&mut vm, "open", &[s(&folder)]);
        let url = text(&call(&mut vm, "url_of", std::slice::from_ref(&srv)));
        sender.send(url).unwrap();
        match call(&mut vm, "run", &[srv]) {
            V::Int(served) => served,
            other => panic!("served: {other:?}"),
        }
    });
    let base = receiver.recv_timeout(WAIT).unwrap();
    let mut vm = vm();

    // A route parameter and a decoded query value, back as JSON.
    let got = call(&mut vm, "get_item", &[s(&format!("{base}/items/42?q=a+b%21"))]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Int(200));
    assert_eq!(text(&got[1]), "42");
    assert_eq!(text(&got[2]), "a b!");

    // In a place with a type the JSON becomes what stands there, and a mistake in it is told with its place.
    let url = [s(&format!("{base}/items/42?q=abc"))];
    assert_eq!(text(&call(&mut vm, "typed_item", &url)), "Item { id: \"42\", q: \"abc\" }");
    assert!(ended(&mut vm, "wrong_item", &url).is_err());
    let why = format!("{:?}", vm.fault());
    assert!(why.contains("id") && why.contains("int"), "{why}");
    vm.abandon();

    let got = call(&mut vm, "create_item", &[s(&format!("{base}/items"))]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Int(201));
    assert_eq!(got[1], V::Bool(true));
    assert_eq!(text(&got[2]), "Ryu");
    assert_eq!(text(&got[3]), "yes");

    let (status, body, headers) = fetch(&mut vm, &format!("{base}/stats"));
    assert_eq!(status, 200);
    assert!(body.contains("hp") && body.contains('3'), "{body}");
    assert_eq!(text(&entry(&vm, &headers, "access-control-allow-origin")), "*");

    // Static files.
    let (status, body, headers) = fetch(&mut vm, &format!("{base}/assets/hello.txt"));
    assert_eq!((status, body.as_str()), (200, "hello file"));
    let kind = text(&entry(&vm, &headers, "content-type"));
    assert!(kind.starts_with("text/plain"), "{kind}");
    let (status, body, headers) = fetch(&mut vm, &format!("{base}/assets/"));
    assert_eq!((status, body.as_str()), (200, "<h1>home</h1>"));
    let kind = text(&entry(&vm, &headers, "content-type"));
    assert!(kind.starts_with("text/html"), "{kind}");
    let (status, _, _) = fetch(&mut vm, &format!("{base}/assets/missing.txt"));
    assert_eq!(status, 404);

    // Traversal out of the mounted folder.
    for path in ["/assets/%2e%2e/secret.txt", "/assets/..%2fsecret.txt"] {
        let (status, body, _) = fetch(&mut vm, &format!("{base}{path}"));
        assert_eq!(status, 403, "{path}");
        assert!(!body.contains("TOPSECRET"), "{path}");
    }
    let (status, body, _) = fetch(&mut vm, &format!("{base}/assets/../secret.txt"));
    assert_ne!(status, 200);
    assert!(!body.contains("TOPSECRET"));

    // A download, and one that fails and writes nothing.
    let copy = site.path().join("copy.txt");
    let got = call(
        &mut vm,
        "save",
        &[
            s(&format!("{base}/assets/hello.txt")),
            s(copy.to_str().unwrap()),
        ],
    );
    assert_eq!(entry(&vm, &got, "ok"), V::Bool(true));
    assert_eq!(entry(&vm, &got, "bytes"), V::Int(10));
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "hello file");
    let absent = site.path().join("absent.txt");
    let got = call(
        &mut vm,
        "save",
        &[
            s(&format!("{base}/assets/missing.txt")),
            s(absent.to_str().unwrap()),
        ],
    );
    assert_eq!(entry(&vm, &got, "ok"), V::Bool(false));
    assert!(!absent.exists());

    // CORS pre-flight is answered without reaching the script.
    let got = call(&mut vm, "preflight", &[s(&format!("{base}/items"))]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Int(204));
    assert_eq!(text(&entry(&vm, &got[1], "access-control-allow-origin")), "*");
    let methods = text(&entry(&vm, &got[1], "access-control-allow-methods"));
    assert!(methods.contains("POST"), "{methods}");

    let (status, _, _) = fetch(&mut vm, &format!("{base}/nowhere"));
    assert_eq!(status, 404);

    let (status, body, _) = fetch(&mut vm, &format!("{base}/quit"));
    assert_eq!((status, body.as_str()), (200, "bye"));
    assert!(server.join().unwrap() >= 5);
}

/// Stops the server thread when the test ends, however it ends.
struct Server {
    cancel: Arc<hidl_runtime::StopFlag>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn handler_server_runs_in_the_event_loop() {
    LazyLock::force(&PROGRAM);
    let (sender, receiver) = mpsc::channel();
    let (finished, outcome) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut vm = vm();
        // Nothing is registered yet, so there is nothing to wait for.
        run_event_loop(&mut vm).unwrap();
        let srv = call(&mut vm, "main", &[]);
        let url = text(&call(&mut vm, "url_of", &[srv]));
        sender.send((url, vm.cancellation())).unwrap();
        finished.send(run_event_loop(&mut vm)).unwrap();
    });
    let (base, cancel) = receiver.recv_timeout(WAIT).unwrap();
    let _server = Server {
        cancel,
        thread: Some(thread),
    };
    let mut vm = vm();

    let got = call(&mut vm, "get_item", &[s(&format!("{base}/api/items/7?q=x"))]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Int(200));
    assert_eq!(text(&got[1]), "7");
    assert_eq!(text(&got[2]), "x");

    let got = call(&mut vm, "echo_item", &[s(&format!("{base}/api/items"))]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Int(201));
    assert_eq!(text(&got[1]), "Ken");

    let (status, body, _) = fetch(&mut vm, &format!("{base}/files/a/b.txt"));
    assert_eq!((status, body.as_str()), (200, "a/b.txt"));

    // A faulting handler answers 500 and the server keeps serving.
    let (status, body, _) = fetch(&mut vm, &format!("{base}/boom"));
    assert_eq!(status, 500, "{body}");
    assert!(body.starts_with("500 internal server error"), "{body}");
    let (status, body, _) = fetch(&mut vm, &format!("{base}/health"));
    assert_eq!((status, body.as_str()), (200, "ok"));

    let (status, body, _) = fetch(&mut vm, &format!("{base}/manual"));
    assert_eq!((status, body.as_str()), (202, "manual"));

    let (status, _, _) = fetch(&mut vm, &format!("{base}/nowhere"));
    assert_eq!(status, 404);

    let (status, body, _) = fetch(&mut vm, &format!("{base}/quit"));
    assert_eq!((status, body.as_str()), (200, "bye"));
    assert_eq!(outcome.recv_timeout(WAIT).unwrap(), Ok(()));
}
