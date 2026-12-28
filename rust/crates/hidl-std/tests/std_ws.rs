//! Web sockets from HIDL source, on the one side of a connection or on both. The other side is `tungstenite` where it has to
//! do something that no script can do.
use hidl_compiler::{Module, Profile, bytecode::Program, try_compile};
use hidl_runtime::{Trap, Value as V, Vm, vm::{Limits, Reach}};
use hidl_std::{Capabilities, install, run_event_loop_with};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, LazyLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::CloseFrame;
use tungstenite::{Error, Message, WebSocket};

use crate::made;

const WAIT: Duration = Duration::from_secs(20);

const SOURCE: &str = r#"
struct Line { who: text, words: text }

// ---- a client ------------------------------------------------------------------

func parts(url: text): dynamic {
    let socket = await ws.connect(url);
    socket.send("hello");
    return await socket.receive();
}

func chat(url: text): text {
    let socket = await ws.connect(url, new { "x-test": "1" });
    var out = $"{socket.state} {socket.url} {socket.request}";
    socket.send("hello");
    socket.send(Line { who: "Ann", words: "hi" });
    let bytes: Buffer<u8> = Buffer<u8>(3);
    bytes[1] = 7;
    socket.send(bytes);
    let first = await socket.receive();
    out += $"|{first?.text} {first?.is_binary}";
    let second = await socket.receive();
    let line: Line? = second?.json();
    out += $"|{line?.words}";
    let third = await socket.receive();
    out += $"|{third?.is_binary} {third?.bytes.length} {third?.bytes[1]}";
    socket.close(4001, "enough");
    let sent = socket.send("more");
    let after = await socket.receive();
    return out + $"|{socket.state} {socket.code} {socket.reason} {sent} {after}";
}

func ends(url: text): text {
    let socket = await ws.connect(url);
    var out = "";
    while true {
        let message = await socket.receive();
        if message == null { break; }
        out += message.text + " ";
    }
    return $"{out}{socket.state} {socket.code} {socket.reason}";
}

func late(url: text): text {
    let socket = await ws.connect(url);
    let first = try await socket.receive() within 50ms else null;
    socket.send("now");
    let second = await socket.receive();
    return $"{first} {second?.text}";
}

func two(url: text): text {
    let socket = await ws.connect(url);
    let a = socket.receive();
    let b = socket.receive();
    socket.send("1");
    socket.send("2");
    let second = await b;
    let first = await a;
    return $"{first?.text} {second?.text}";
}

func litter(): int => [1, 2, 3].length;

func forget(url: text): int {
    let socket = await ws.connect(url);
    socket.send("mine");
    await socket.receive();
    return 1;
}

func refused(url: text): text {
    try {
        await ws.connect(url);
        return "it came";
    } catch (error) {
        return error.message;
    }
}

func wrong_goodbye(url: text): text {
    let socket = await ws.connect(url);
    try { socket.close(1005); return "taken"; } catch (error) { return error.message; }
}

// ---- a game ---------------------------------------------------------------------

var told = "";

func play(url: text) {
    let socket = await ws.connect(url);
    socket.send("hello");
    while true {
        let message = await socket.receive();
        if message == null { break; }
        told += message.text + " ";
        if message.text == "ask" { socket.send($"answer to {told}"); }
    }
    told += $"{socket.state} {socket.code}";
}
func what_was_told(): text => told;

struct Step { who: text, x: float, y: float }
var steps = 0;
var far = 0.0;

func follow(url: text) {
    let socket = await ws.connect(url);
    socket.send("hello");
    while true {
        let message = await socket.receive();
        if message == null { break; }
        let step: Step? = try message.json() else null;
        if step == null { continue; }
        steps += 1;
        far += step.x;
    }
}
func how_many_steps(): int => steps;

// ---- a server ------------------------------------------------------------------

var everybody: list<WebSocket> = [];
var seen = "";

func serve(): HttpServer => http.serve("127.0.0.1:0", new {
    "GET /": req => "a page",
    "GET /slow": req => slowly(req),
    "GET /boom": req => fails(),
    "WS /echo": socket => echo(socket),
    "WS /rooms/:name": socket => room(socket),
    "WS /chat": socket => join(socket),
    "WS /boom": socket => fails(),
    "WS /short": socket => socket.send("only this"),
    "WS /numbers": socket => numbers(socket),
    "WS /sleepy": socket => sleepy(socket),
});

func slowly(req: HttpRequest): text {
    await 200ms;
    return "at last";
}
func fails(): text { throw "no luck"; }

func echo(socket: WebSocket) {
    while true {
        let message = await socket.receive();
        if message == null { break; }
        socket.send(message.is_binary ? message.bytes : message.text);
    }
    seen += $"{socket.state} {socket.code} {socket.reason};";
}

func room(socket: WebSocket) {
    let asked = socket.request;
    socket.send($"{asked?.params["name"]} {asked?.query["as"]} {asked?.headers["x-test"]}");
}

func join(socket: WebSocket) {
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

func numbers(socket: WebSocket) {
    var next = 0;
    while true {
        let message = await socket.receive();
        if message == null { break; }
        if message.text != $"{next}" { socket.close(4000, $"{message.text} came for {next}"); return; }
        next += 1;
        if next % 1000 == 0 { socket.send(next); }
    }
}

// Sends more than the other side reads.
func sleepy(socket: WebSocket) {
    let much = core.text.repeat("x", 100000);
    var sent = 0;
    while socket.send(much) {
        sent += 1;
        if sent % 10 == 0 { await 1fr; }
    }
    seen += $"{sent > 5} {socket.state} {socket.code};";
}

func limits(server: HttpServer) {
    server.socket_limits(new { connections: 1, message_bytes: 1024, waiting_bytes: 1000000 });
}
func wrong_limits(server: HttpServer): text {
    try { server.socket_limits(new { connexions: 1 }); return "taken"; } catch (error) { return error.message; }
}
func allow(server: HttpServer) { server.cors("https://app.example"); }
func what_was_seen(): text => seen;
func how_many(): int => everybody.length;
func close_all() { http.stop_all(); }

// ---- both in one program ---------------------------------------------------------

func alone(): text {
    let server = serve();
    let socket = await ws.connect(core.text.replace(server.url, "http", "ws") + "/echo");
    socket.send("to myself");
    let message = await socket.receive();
    server.close();
    let after = await socket.receive();
    return $"{message?.text} {after} {socket.state} {socket.code} {socket.reason}";
}
"#;

/// Compiled once, and before anybody waits for an answer.
static PROGRAMS: LazyLock<[Arc<Program>; 2]> = LazyLock::new(|| {
    [Profile::Debug, Profile::Release].map(|profile| {
        let modules = [Module { path: "test.hor", source: SOURCE }];
        Arc::new(try_compile(&modules, profile).unwrap())
    })
});

fn vm() -> Vm {
    machine(&PROGRAMS[0])
}

fn machine(program: &Arc<Program>) -> Vm {
    let mut vm = Vm::from_shared(program.clone(), Limits::default()).unwrap();
    let mut caps = Capabilities::default();
    caps.net = true;
    install(&mut vm, caps).unwrap();
    vm
}

/// Calls a function and looks after its waits, as `hidl run` does.
#[track_caller]
fn call(vm: &mut Vm, name: &str, args: &[V]) -> V {
    let id = vm.program().lookup("test.hor", name).unwrap();
    let mut result = vm.call(id, args);
    let started = Instant::now();
    let mut since = Instant::now();
    loop {
        match result {
            Ok(value) => return value,
            Err(Trap::Suspended(waits)) => {
                result = loop {
                    match vm.poll_task_waiter_unhosted(waits, &mut since) {
                        Ok(Some(done)) => break done,
                        // The mistake of a call with a task of its own belongs to whoever waits for that task.
                        Err(_) if vm.fail_started() => continue,
                        done => _ = done.unwrap(),
                    }
                    hidl_std::rest(vm);
                    vm.finish_tick().unwrap();
                    assert!(started.elapsed() < WAIT, "{name} takes too long");
                };
            }
            Err(trap) => panic!("{name}: {trap} {:?}", vm.fault()),
        }
    }
}

#[track_caller]
fn text(value: &V) -> String {
    match value {
        V::Text(t) => t.as_str().to_owned(),
        other => panic!("not a text: {other:?}"),
    }
}

fn s(value: &str) -> V {
    V::Text(value.into())
}

// ---- the other side ----------------------------------------------------------------

/// A server for one connection.
fn other_side<T: Send + 'static>(work: impl FnOnce(WebSocket<TcpStream>) -> T + Send + 'static) -> (V, JoinHandle<T>) {
    LazyLock::force(&PROGRAMS);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/echo?key=secret", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        patient(&stream);
        work(tungstenite::accept(stream).unwrap())
    });
    (s(&url), server)
}

fn patient(stream: &TcpStream) {
    stream.set_read_timeout(Some(WAIT)).unwrap();
    stream.set_write_timeout(Some(WAIT)).unwrap();
}

/// Sends back what it gets, and gives how many messages that were and the goodbye.
fn echo(mut socket: WebSocket<TcpStream>) -> (usize, Option<CloseFrame>) {
    let mut seen = 0;
    loop {
        match socket.read() {
            Ok(Message::Close(frame)) => {
                let _ = socket.flush();
                return (seen, frame);
            }
            Ok(message @ (Message::Text(_) | Message::Binary(_))) => {
                seen += 1;
                socket.send(message).unwrap();
            }
            Ok(_) => {}
            Err(why) => panic!("{why}"),
        }
    }
}

type Client = WebSocket<TcpStream>;

/// Opens a web socket at a server of a script, or gives the status of its refusal.
fn open(url: &str, path: &str, headers: &[(&'static str, &str)]) -> Result<Client, u16> {
    let host = url.strip_prefix("http://").unwrap();
    let stream = TcpStream::connect(host).unwrap();
    patient(&stream);
    let mut request = format!("ws://{host}{path}").into_client_request().unwrap();
    for &(name, value) in headers {
        request.headers_mut().insert(name, value.parse().unwrap());
    }
    match tungstenite::client(request, stream) {
        Ok((socket, _)) => Ok(socket),
        Err(tungstenite::HandshakeError::Failure(Error::Http(answer))) => Err(answer.status().as_u16()),
        Err(why) => panic!("{why}"),
    }
}

fn says(socket: &mut Client) -> String {
    match socket.read().unwrap() {
        Message::Text(text) => text.to_string(),
        Message::Close(Some(frame)) => format!("goodbye {} {}", frame.code, frame.reason),
        other => format!("{other:?}"),
    }
}

/// Runs a server of the script for as long as `clients` works, and gives what that gave.
#[track_caller]
fn served<T: Send + 'static>(vm: &mut Vm, clients: impl FnOnce(String) -> T + Send + 'static) -> T {
    let server = call(vm, "serve", &[]);
    served_by(vm, &server, clients)
}

#[track_caller]
fn served_by<T: Send + 'static>(vm: &mut Vm, server: &V, clients: impl FnOnce(String) -> T + Send + 'static) -> T {
    let V::Object(object) = server else { panic!("no server") };
    let url = text(vm.heap().object(*object).unwrap().get("url").unwrap());
    let kept = vm.heap_mut().root(*object).unwrap();
    let clients = std::thread::spawn(move || clients(url));
    let started = Instant::now();
    run_event_loop_with(vm, |vm| {
        assert!(started.elapsed() < WAIT, "the clients take too long");
        if clients.is_finished() {
            vm.cancellation().cancel();
        }
    })
    .unwrap();
    vm.cancellation().take_back();
    drop(kept);
    clients.join().unwrap()
}

// ---- clients -----------------------------------------------------------------------

#[test]
fn a_message_has_its_parts() {
    let mut vm = vm();
    let (url, _) = other_side(echo);
    let got = call(&mut vm, "parts", &[url]);
    made::has_its_parts(vm.heap(), "WebSocketMessage", &got);
}

#[test]
fn a_client_sends_texts_bytes_and_data() {
    for program in &*PROGRAMS {
        let (url, server) = other_side(echo);
        let address = text(&url).split('?').next().unwrap().to_owned();
        let mut vm = machine(program);
        let got = text(&call(&mut vm, "chat", &[url]));
        let expected = format!(
            "WebSocketState.open {address} null|hello false|hi|true 3 7|WebSocketState.closed 4001 enough false null"
        );
        assert_eq!(got, expected);
        let (seen, goodbye) = server.join().unwrap();
        let goodbye = goodbye.unwrap();
        assert_eq!((seen, u16::from(goodbye.code), goodbye.reason.as_str()), (3, 4001, "enough"));
    }
}

#[test]
fn a_client_hears_how_it_ended() {
    let mut vm = vm();
    let (url, server) = other_side(|mut socket| {
        socket.send(Message::text("one")).unwrap();
        socket.send(Message::text("two")).unwrap();
        socket.close(Some(CloseFrame { code: 4007.into(), reason: "we close at ten".into() })).unwrap();
        // The script answers it by itself.
        while socket.read().is_ok() {}
    });
    assert_eq!(text(&call(&mut vm, "ends", &[url])), "one two WebSocketState.closed 4007 we close at ten");
    server.join().unwrap();

    let (url, _) = other_side(|mut socket| socket.send(Message::text("one")).unwrap());
    let got = text(&call(&mut vm, "ends", &[url]));
    assert!(got.starts_with("one WebSocketState.lost null The connection broke"), "{got}");

    // Without `connections`, which only servers have.
    let (url, server) = other_side(|mut socket| {
        // Most of it is still on its way when the script's side has seen enough, and it hears why all the same.
        let _ = socket.send(Message::text("x".repeat(8 << 20)));
        loop {
            match socket.read() {
                Ok(Message::Close(frame)) => return frame.map(|frame| u16::from(frame.code)),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    });
    assert_eq!(text(&call(&mut vm, "ends", &[url])), "WebSocketState.failed 1009 A message is longer than 1 MB");
    assert_eq!(server.join().unwrap(), Some(1009));
}

#[test]
fn a_message_after_the_limit_is_there_for_the_next_one() {
    let mut vm = vm();
    let (url, _) = other_side(echo);
    assert_eq!(text(&call(&mut vm, "late", &[url])), "null now");
}

#[test]
fn two_who_wait_get_them_in_their_order() {
    let mut vm = vm();
    let (url, _) = other_side(echo);
    assert_eq!(text(&call(&mut vm, "two", &[url])), "1 2");
}

#[test]
fn a_connection_that_nobody_holds_is_closed() {
    let mut vm = vm();
    vm.heap_mut().set_gc_interval(std::num::NonZeroU64::MIN);
    let (url, server) = other_side(echo);
    call(&mut vm, "forget", &[url]);
    let started = Instant::now();
    let mut since = Instant::now();
    while !server.is_finished() {
        assert!(started.elapsed() < WAIT);
        vm.go_on_unhosted(&mut since).unwrap();
        // A heap in which nothing new is made is not looked through again.
        call(&mut vm, "litter", &[]);
        vm.finish_tick().unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    let (seen, goodbye) = server.join().unwrap();
    assert_eq!((seen, goodbye.map(|frame| u16::from(frame.code))), (1, Some(1000)));
    assert!(!vm.expects_outside());
}

// ---- a game that goes back in time ---------------------------------------------------

enum Asked {
    Say(&'static str),
    Hear,
}

/// A game with a tick and its past, connected to a server that does what the test asks it to.
struct Game {
    vm: Vm,
    tick: u64,
    /// What the script had been told after each tick.
    told: std::collections::BTreeMap<u64, String>,
    server: std::sync::mpsc::Sender<Asked>,
    heard: std::sync::mpsc::Receiver<String>,
}

type Kept = (u64, hidl_runtime::vm::Checkpoint);

impl Game {
    fn new(program: &Arc<Program>) -> Self {
        let (server, asked) = std::sync::mpsc::channel();
        let (tells, heard) = std::sync::mpsc::channel();
        let (url, _) = other_side(move |mut socket| {
            while let Ok(asked) = asked.recv() {
                match asked {
                    Asked::Say(text) => socket.send(Message::text(text)).unwrap(),
                    Asked::Hear => tells.send(says(&mut socket)).unwrap(),
                }
            }
        });
        let mut vm = machine(program);
        let play = vm.program().lookup("test.hor", "play").unwrap();
        assert!(matches!(vm.call(play, &[url]), Err(Trap::Suspended(_))));
        let mut game = Self { vm, tick: 0, told: Default::default(), server, heard };
        assert_eq!(game.hears(), "hello");
        game
    }
    fn say(&self, text: &'static str) {
        self.server.send(Asked::Say(text)).unwrap();
    }
    /// The next thing that the server hears from the game.
    fn hears(&mut self) -> String {
        self.server.send(Asked::Hear).unwrap();
        let started = Instant::now();
        loop {
            self.tick();
            if let Ok(heard) = self.heard.recv_timeout(Duration::from_millis(2)) {
                return heard;
            }
            assert!(started.elapsed() < WAIT, "the server hears nothing");
        }
    }
    fn told(&mut self) -> String {
        text(&call(&mut self.vm, "what_was_told", &[]))
    }
    fn step(&mut self) -> String {
        self.tick += 1;
        self.vm.set_current_tick(self.tick);
        self.vm.advance_timers(1, Duration::from_millis(16)).unwrap();
        self.vm.drain_completed_tasks(self.tick).unwrap();
        self.vm.finish_tick().unwrap();
        self.told()
    }
    fn tick(&mut self) {
        let told = self.step();
        self.told.insert(self.tick, told);
    }
    #[track_caller]
    fn until(&mut self, told: &str) {
        let started = Instant::now();
        while self.told() != told {
            assert!(started.elapsed() < WAIT, "{} instead of {told}", self.told());
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn keep(&mut self) -> Kept {
        // The tests have asked what was told since the last tick ended.
        self.vm.finish_tick().unwrap();
        (self.tick, self.vm.checkpoint().unwrap())
    }
    fn back(&mut self, (tick, kept): &Kept) {
        self.vm.restore(kept).unwrap();
        self.tick = *tick;
    }
    /// Plays the ticks up to this one again.
    #[track_caller]
    fn again(&mut self, last: u64) {
        let before = self.vm.set_reach(Reach::Machine);
        while self.tick < last {
            let told = self.step();
            assert_eq!(Some(&told), self.told.get(&self.tick), "tick {}", self.tick);
        }
        self.vm.set_reach(before);
    }
}

#[test]
fn ticks_that_are_played_again_get_what_came_in_them() {
    for program in &*PROGRAMS {
        let mut game = Game::new(program);
        let start = game.keep();
        game.say("one");
        game.until("one ");
        let one = game.keep();
        game.say("ask");
        assert_eq!(game.hears(), "answer to one ask ");
        for _ in 0..5 {
            game.tick();
        }
        let last = game.tick;
        for kept in [&start, &one, &start] {
            game.back(kept);
            // What comes now waits until the game is where it was.
            if kept.0 == one.0 {
                game.say("two");
                std::thread::sleep(Duration::from_millis(50));
            }
            game.again(last);
        }
        game.until("one ask two ");
        // The answer went out once, as the next thing that the server hears is the next answer.
        game.say("ask");
        assert_eq!(game.hears(), "answer to one ask two ask ");
    }
}

#[test]
fn who_goes_on_from_an_earlier_tick_keeps_a_connection_that_was_only_heard() {
    let mut game = Game::new(&PROGRAMS[1]);
    game.say("one");
    game.until("one ");
    let one = game.keep();
    game.say("two");
    game.until("one two ");
    game.back(&one);
    assert_eq!(game.told(), "one ");
    game.until("one two ");
    game.say("ask");
    assert_eq!(game.hears(), "answer to one two ask ");
}

#[test]
fn who_goes_on_from_before_something_was_sent_loses_the_connection() {
    let mut game = Game::new(&PROGRAMS[1]);
    game.say("one");
    game.until("one ");
    let one = game.keep();
    game.say("ask");
    assert_eq!(game.hears(), "answer to one ask ");
    let later = game.keep();
    game.back(&one);
    game.until("one WebSocketState.lost null");
    assert_eq!(game.hears(), "goodbye 1001 the game went back in time");
    // That tick belongs to a past that never was, and its connection is gone too.
    game.back(&later);
    assert_eq!(game.told(), "one ask ");
    game.until("one ask WebSocketState.lost null");
}

/// How much of a tick a thousand small messages a second take, each read as JSON into a struct. A tick should lose less than 0.1 ms.
#[test]
#[ignore = "a measurement"]
fn what_a_thousand_messages_a_second_cost() {
    const SECONDS: usize = 4;
    let (url, server) = other_side(|mut socket| {
        assert_eq!(says(&mut socket), "hello");
        let started = Instant::now();
        for sent in 0..SECONDS * 1000 {
            let due = Duration::from_millis(sent as u64);
            std::thread::sleep(due.saturating_sub(started.elapsed()));
            socket.send(Message::text(format!("{{\"who\":\"Ann\",\"x\":{sent}.5,\"y\":2.0}}"))).unwrap();
        }
        let _ = socket.read();
    });
    let mut vm = machine(&PROGRAMS[1]);
    let follow = vm.program().lookup("test.hor", "follow").unwrap();
    assert!(matches!(vm.call(follow, &[url]), Err(Trap::Suspended(_))));
    let mut costs = vec![];
    let begun = Instant::now();
    for tick in 1..=(SECONDS as u64 + 1) * 60 {
        std::thread::sleep((Duration::from_micros(16_667) * tick as u32).saturating_sub(begun.elapsed()));
        vm.set_current_tick(tick);
        let started = Instant::now();
        vm.advance_timers(1, Duration::from_micros(16_667)).unwrap();
        vm.drain_completed_tasks(tick).unwrap();
        vm.finish_tick().unwrap();
        costs.push(started.elapsed());
    }
    let got = call(&mut vm, "how_many_steps", &[]);
    assert_eq!(got, V::Int(SECONDS as i64 * 1000));
    costs.truncate(SECONDS * 60);
    costs.sort();
    let at = |share: usize| costs[(costs.len() - 1) * share / 100];
    println!("a tick with about 17 messages: middle {:?}, 95 of 100 within {:?}, longest {:?}", at(50), at(95), at(100));
    drop(vm);
    server.join().unwrap();
}

#[test]
fn a_client_hears_why_nothing_came() {
    let mut vm = vm();
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let got = text(&call(&mut vm, "refused", &[s(&format!("ws://{closed}/live?key=secret"))]));
    assert!(got.starts_with("ws.connect: nobody is there at 127.0.0.1:"), "{got}");
    assert!(!got.contains("secret"), "{got}");
    let got = text(&call(&mut vm, "refused", &[s("http://example.com")]));
    assert_eq!(got, "ws.connect: the address begins with `ws://` or `wss://`");

    // A server that has no web sockets.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        patient(&stream);
        let _ = stream.read(&mut [0; 4096]).unwrap();
        stream.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n").unwrap();
    });
    let got = text(&call(&mut vm, "refused", &[s(&url)]));
    assert_eq!(got, "ws.connect: 127.0.0.1 answered with 404 Not Found and opened no web socket");
    server.join().unwrap();
}

#[test]
fn a_goodbye_has_a_number_of_its_own() {
    let mut vm = vm();
    let (url, _) = other_side(echo);
    let got = text(&call(&mut vm, "wrong_goodbye", &[url]));
    assert_eq!(got, "WebSocket.close: 1005 is no number for a goodbye. Take 1000, or one of your own from 3000 to 4999");
}

// ---- servers -----------------------------------------------------------------------

#[test]
fn a_route_with_a_socket_has_the_request() {
    let mut vm = vm();
    let got = served(&mut vm, |url| {
        let mut socket = open(&url, "/rooms/blue%20one?as=Ann", &[("x-test", "yes")]).unwrap();
        (says(&mut socket), says(&mut socket), open(&url, "/nothing", &[]).err())
    });
    assert_eq!(got, ("blue one Ann yes".into(), "goodbye 1000 ".into(), Some(404)));
}

#[test]
fn what_a_client_says_at_once_is_not_lost() {
    let mut vm = vm();
    let server = call(&mut vm, "serve", &[]);
    let V::Object(object) = server else { panic!("no server") };
    let url = text(vm.heap().object(object).unwrap().get("url").unwrap());
    // All of it is there before the script looks for the first time.
    let mut early = open(&url, "/echo", &[]).unwrap();
    for word in ["one", "two"] {
        early.send(Message::text(word)).unwrap();
    }
    let mut gone = open(&url, "/echo", &[]).unwrap();
    gone.close(Some(CloseFrame { code: 4003.into(), reason: "never mind".into() })).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let (heard, _early) = served_by(&mut vm, &server, move |_| ([says(&mut early), says(&mut early)], early));
    assert_eq!(heard, ["one", "two"]);
    let seen = text(&call(&mut vm, "what_was_seen", &[]));
    assert_eq!(seen, "WebSocketState.closed 4003 never mind;");
}

#[test]
fn a_server_sends_back_and_hears_the_goodbye() {
    for program in &*PROGRAMS {
        let mut vm = machine(program);
        served(&mut vm, |url| {
            let mut socket = open(&url, "/echo", &[]).unwrap();
            socket.send(Message::text("hello")).unwrap();
            assert_eq!(says(&mut socket), "hello");
            socket.send(Message::binary(vec![1, 2, 3])).unwrap();
            assert_eq!(socket.read().unwrap(), Message::binary(vec![1, 2, 3]));
            socket.close(Some(CloseFrame { code: 4002.into(), reason: "bye".into() })).unwrap();
            while socket.read().is_ok() {}
            // The next one shows that the first is through.
            let mut socket = open(&url, "/echo", &[]).unwrap();
            socket.send(Message::text("again")).unwrap();
            assert_eq!(says(&mut socket), "again");
        });
        let seen = text(&call(&mut vm, "what_was_seen", &[]));
        assert!(seen.starts_with("WebSocketState.closed 4002 bye;"), "{seen}");
    }
}

#[test]
fn a_mistake_in_a_route_ends_only_that_one() {
    let mut vm = vm();
    let got = served(&mut vm, |url| {
        let mut other = open(&url, "/echo", &[]).unwrap();
        let mut socket = open(&url, "/boom", &[]).unwrap();
        let goodbye = says(&mut socket);
        let page = ureq::get(format!("{url}/boom")).config().http_status_as_error(false).build().call().unwrap();
        other.send(Message::text("still here")).unwrap();
        (goodbye, page.status().as_u16(), says(&mut other))
    });
    assert_eq!(got, ("goodbye 1011 the server made a mistake".into(), 500, "still here".into()));
    let failures = vm.unheard_failures(true);
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(failures.iter().all(|why| why.contains("no luck")), "{failures:?}");
}

#[test]
fn a_route_that_waits_holds_nobody_up() {
    let mut vm = vm();
    let (slow, quick) = served(&mut vm, |url| {
        let slowly = url.clone();
        let slow = std::thread::spawn(move || {
            let started = Instant::now();
            let body = ureq::get(format!("{slowly}/slow")).call().unwrap().body_mut().read_to_string().unwrap();
            assert_eq!(body, "at last");
            started.elapsed()
        });
        std::thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        assert_eq!(ureq::get(url).call().unwrap().body_mut().read_to_string().unwrap(), "a page");
        (started.elapsed(), slow.join().unwrap())
    });
    assert!(slow < quick, "{slow:?} {quick:?}");
}

#[test]
fn everybody_in_a_chat_hears_everybody() {
    let mut vm = vm();
    served(&mut vm, |url| {
        let line = |words: &str| format!(r#"{{"who":"Ann","words":"{words}"}}"#);
        let mut all: Vec<_> = (0..3).map(|_| open(&url, "/chat", &[]).unwrap()).collect();
        for (at, socket) in all.iter_mut().enumerate() {
            socket.send(Message::text("no line")).unwrap();
            let own = line(&at.to_string());
            socket.send(Message::text(&own)).unwrap();
            // Whoever hears itself has joined.
            while says(socket) != own {}
        }
        let last = line("last");
        all[2].send(Message::text(&last)).unwrap();
        for socket in &mut all {
            while says(socket) != last {}
        }
        for mut socket in all {
            socket.close(None).unwrap();
            while socket.read().is_ok() {}
        }
        // Until the server has let go of them.
        std::thread::sleep(Duration::from_millis(100));
    });
    assert_eq!(call(&mut vm, "how_many", &[]), V::Int(0));
}

#[test]
fn thousands_of_messages_keep_their_order() {
    for program in &*PROGRAMS {
        let mut vm = machine(program);
        served(&mut vm, |url| {
            let mut socket = open(&url, "/numbers", &[]).unwrap();
            for n in 0..5000 {
                socket.write(Message::text(n.to_string())).unwrap();
            }
            socket.flush().unwrap();
            for n in 1..=5 {
                assert_eq!(says(&mut socket), format!("{n}000"));
            }
        });
    }
}

/// A round gives out so much, and the rest is there already. Nobody waits for something new before the next round.
#[test]
fn a_flood_goes_on_without_a_pause() {
    const ALL: i64 = 5000;
    let (url, server) = other_side(|mut socket| {
        assert_eq!(says(&mut socket), "hello");
        for n in 0..ALL {
            socket.write(Message::text(format!("{{\"who\":\"Ann\",\"x\":{n},\"y\":2.0}}"))).unwrap();
        }
        socket.flush().unwrap();
        let _ = socket.read();
    });
    let mut vm = machine(&PROGRAMS[1]);
    let follow = vm.program().lookup("test.hor", "follow").unwrap();
    assert!(matches!(vm.call(follow, &[url]), Err(Trap::Suspended(_))));
    let started = Instant::now();
    let (mut full, mut seen) = (0, 0);
    while seen < ALL {
        assert!(started.elapsed() < WAIT, "{seen} came");
        vm.advance_timers(0, Duration::ZERO).unwrap();
        vm.drain_completed_tasks(0).unwrap();
        let V::Int(now) = call(&mut vm, "how_many_steps", &[]) else { panic!("a number") };
        let gave = std::mem::replace(&mut seen, now);
        // More than half of a full round, and still not all of them.
        if now - gave > 512 && now < ALL {
            full += 1;
            let rests = Instant::now();
            hidl_std::rest(&mut vm);
            assert!(rests.elapsed() < Duration::from_millis(40), "it waits although {} are missing", ALL - now);
        } else {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    assert!(full > 0, "no round was full");
    drop(vm);
    server.join().unwrap();
}

#[test]
fn a_server_has_limits() {
    let mut vm = vm();
    let server = call(&mut vm, "serve", &[]);
    call(&mut vm, "limits", std::slice::from_ref(&server));
    let why = text(&call(&mut vm, "wrong_limits", std::slice::from_ref(&server)));
    assert_eq!(why, "http.server_socket_limits: unknown option 'connexions'");
    served_by(&mut vm, &server, |url| {
        let mut first = open(&url, "/echo", &[]).unwrap();
        assert_eq!(open(&url, "/echo", &[]).err(), Some(503));
        first.send(Message::text("x".repeat(1025))).unwrap();
        assert_eq!(says(&mut first), "goodbye 1009 A message is longer than 1 KB");
        while first.read().is_ok() {}
        drop(first);
        // The seat is free again, though not in the same moment.
        let started = Instant::now();
        let sleepy = loop {
            match open(&url, "/sleepy", &[]) {
                Ok(socket) => break socket,
                Err(status) => assert!(status == 503 && started.elapsed() < WAIT),
            }
        };
        // It reads nothing, and the server doesn't wait for it.
        std::thread::sleep(Duration::from_millis(300));
        drop(sleepy);
    });
    assert_eq!(text(&call(&mut vm, "what_was_seen", &[])), "WebSocketState.failed 1009 A message is longer than 1 KB;true WebSocketState.failed 1008;");
}

#[test]
fn a_page_of_somebody_else_gets_no_web_socket() {
    let mut vm = vm();
    let server = call(&mut vm, "serve", &[]);
    call(&mut vm, "allow", std::slice::from_ref(&server));
    served_by(&mut vm, &server, |url| {
        let from = |page: &str| open(&url, "/echo", &[("origin", page)]).err();
        assert_eq!(from("https://evil.example"), Some(403));
        assert_eq!(from("https://app.example"), None);
        assert_eq!(from(&url), None);
    });
}

#[test]
fn a_server_that_closes_says_goodbye() {
    let mut vm = vm();
    let server = call(&mut vm, "serve", &[]);
    let V::Object(object) = server else { panic!() };
    let url = text(vm.heap().object(object).unwrap().get("url").unwrap());
    let (tells, is_there) = std::sync::mpsc::channel();
    let client = std::thread::spawn(move || {
        let mut socket = open(&url, "/echo", &[]).unwrap();
        socket.send(Message::text("hello")).unwrap();
        let first = says(&mut socket);
        tells.send(()).unwrap();
        (first, says(&mut socket))
    });
    let started = Instant::now();
    let mut since = Instant::now();
    while !client.is_finished() {
        assert!(started.elapsed() < WAIT);
        vm.go_on_unhosted(&mut since).unwrap();
        if is_there.try_recv().is_ok() {
            call(&mut vm, "close_all", &[]);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(client.join().unwrap(), ("hello".into(), "goodbye 1001 the server closed".into()));
    // The script hears of it in the next round.
    vm.go_on_unhosted(&mut since).unwrap();
    assert_eq!(text(&call(&mut vm, "what_was_seen", &[])), "WebSocketState.closed 1001 the server closed;");
}

#[test]
fn a_program_can_talk_to_itself() {
    let mut vm = vm();
    let got = text(&call(&mut vm, "alone", &[]));
    assert_eq!(got, "to myself null WebSocketState.closed 1001 the server closed");
}

#[test]
fn only_the_library_calls_what_is_inside() {
    let modules = [Module { path: "test.hor", source: "func main() { core.ws.send(1, \"a\"); }" }];
    assert!(try_compile(&modules, Profile::Debug).is_err());
}
