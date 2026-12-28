//! Debugging across `await`, worker heat, host handle display and
//! `hidl/lastWrite` on parameters, and breakpoints on methods.
use hidl_compiler::{Module, bytecode::compile_debug, resolve};
use hidl_debug::{
    Target,
    dap::{Pump, State},
    serve_dap_io,
};
use hidl_runtime::{Value, Vm};
use serde_json::{Value as Json, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc;
use std::time::Duration;

/// A live stdio session, so the adapter runs its own loop as it does under an
/// editor.
struct Session {
    input: std::io::PipeWriter,
    messages: mpsc::Receiver<Json>,
    seen: Vec<Json>,
    seq: u64,
}

impl Session {
    fn launch(source: &str, breakpoints: &[usize]) -> Self {
        Self::launch_with(source, breakpoints, |_| {})
    }

    fn launch_with(source: &str, breakpoints: &[usize], install: fn(&mut Vm)) -> Self {
        let program = compile_debug(&resolve(&[Module { path: "main.hor", source }])).unwrap();
        let (server_in, input) = std::io::pipe().unwrap();
        let (output, server_out) = std::io::pipe().unwrap();
        // A VM stays on the thread that built it.
        std::thread::spawn(move || {
            let mut vm = Vm::load(program).unwrap();
            install(&mut vm);
            let entry = vm.program().lookup("main.hor", "main");
            serve_dap_io(server_in, server_out, Target { vm, entry, args: vec![] }).unwrap()
        });
        let (tx, messages) = mpsc::channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let mut header = String::new();
                if output.read_line(&mut header).unwrap_or(0) == 0 {
                    break;
                }
                let n: usize = header.trim().strip_prefix("Content-Length: ").unwrap().parse().unwrap();
                output.read_line(&mut header).unwrap();
                let mut body = vec![0; n];
                output.read_exact(&mut body).unwrap();
                if tx.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut session = Self { input, messages, seen: vec![], seq: 0 };
        session.request("initialize", json!({}));
        session.request("launch", json!({}));
        let lines: Vec<Json> = breakpoints.iter().map(|l| json!({"line":l})).collect();
        session.request("setBreakpoints", json!({"source":{"path":"main.hor"},"breakpoints":lines}));
        session.request("configurationDone", json!({}));
        session
    }

    fn take(&mut self, wanted: impl Fn(&Json) -> bool) -> Json {
        if let Some(i) = self.seen.iter().position(&wanted) {
            return self.seen.remove(i);
        }
        loop {
            let message = self
                .messages
                .recv_timeout(Duration::from_secs(20))
                .unwrap_or_else(|e| panic!("{e}; seen {:?}", self.seen));
            if wanted(&message) {
                return message;
            }
            self.seen.push(message);
        }
    }

    fn request(&mut self, command: &str, arguments: Json) -> Json {
        let response = self.ask(command, arguments);
        assert_eq!(response["success"], true, "{response}");
        response["body"].clone()
    }

    fn ask(&mut self, command: &str, arguments: Json) -> Json {
        self.seq += 1;
        let seq = self.seq;
        let body = json!({"type":"request","seq":seq,"command":command,"arguments":arguments}).to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.take(|m| m["type"] == "response" && m["request_seq"] == seq)
    }

    fn stopped(&mut self) -> Json {
        let event = self.take(|m| {
            matches!(m["event"].as_str(), Some("stopped" | "terminated"))
        });
        assert_eq!(event["event"], "stopped", "{event}; seen {:?}", self.seen);
        event["body"].clone()
    }

    fn line(&mut self) -> u64 {
        let trace = self.request("stackTrace", json!({"threadId":1}));
        trace["stackFrames"][0]["line"].as_u64().unwrap()
    }

    fn evaluate(&mut self, expression: &str) -> String {
        let body = self.request("evaluate", json!({"expression":expression}));
        body["result"].as_str().unwrap().to_owned()
    }
}

const AWAIT: &str = "thread func work(n: int): int {
  var total = 0;
  for i in 0..n {
    total += i;
  }
  return total;
}

func main(): int {
  let handle = work(2000);
  let total = await handle;
  let done = total + 1;
  return done;
}
";

fn worker_hits(heat: &Json, line: u64) -> u64 {
    heat["files"]["main.hor"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[0] == line)
        .map_or(0, |row| row[5].as_u64().unwrap())
}

#[test]
fn a_breakpoint_after_await_hits_with_worker_heat() {
    let mut s = Session::launch(AWAIT, &[12]);
    assert_eq!(s.stopped()["reason"], "breakpoint");
    assert_eq!(s.line(), 12);
    assert_eq!(s.evaluate("total"), "1999000");
    let heat = s.request("hidl/heatmap", json!({}));
    assert_eq!(worker_hits(&heat, 4), 2000, "{heat}");
    assert!(heat["workerLines"]["main.hor"]["4"].as_u64().unwrap() > 0);

    // Re-execution waits for the task again and lands on the same stop.
    s.request("stepBack", json!({"threadId":1}));
    s.stopped();
    assert_eq!(s.line(), 11);
    s.request("next", json!({"threadId":1}));
    assert_eq!(s.stopped()["reason"], "breakpoint");
    assert_eq!(s.line(), 12);
}

const SERVER: &str = "func main(): int {
  http.serve(\"127.0.0.1:PORT\", new {
    \"GET /\": req => hello(req),
    \"GET /wrong\": req => wrong(),
    \"GET /end\": req => ends(),
  });
  return 7;
}
func hello(req: HttpRequest): text {
  let said = \"hello\";
  return said;
}
func wrong(): text { throw \"no luck\"; }
func ends(): text { http.stop_all(); return \"over\"; }
";

/// The program goes on behind `main` as with `hidl run`, and stops in what its server does.
#[test]
fn a_server_is_debugged_until_it_closes() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut s = Session::launch_with(&SERVER.replace("PORT", &port.to_string()), &[11], |vm| {
        let mut capabilities = hidl_std::Capabilities::default();
        capabilities.net = true;
        hidl_std::install(vm, capabilities).unwrap();
    });
    let get = |path: &'static str| {
        std::thread::spawn(move || {
            let begun = std::time::Instant::now();
            let mut stream = loop {
                match std::net::TcpStream::connect(("127.0.0.1", port)) {
                    Ok(stream) => break stream,
                    Err(why) => assert!(begun.elapsed() < Duration::from_secs(20), "{why}"),
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
            let mut answer = String::new();
            // The last one may be cut off, as the server closes.
            let _ = stream.read_to_string(&mut answer);
            answer
        })
    };
    s.request("setExceptionBreakpoints", json!({"filters":[]}));
    for _ in 0..2 {
        let client = get("/");
        assert_eq!(s.stopped()["reason"], "breakpoint");
        assert_eq!(s.line(), 11);
        assert_eq!(s.evaluate("said"), "\"hello\"");
        // The client would get its answer twice.
        let back = s.ask("stepBack", json!({"threadId":1}));
        assert_eq!(back["success"], false, "{back}");
        assert!(back["message"].as_str().unwrap().contains("The program has a connection or a server, and data sent over"), "{back}");
        s.request("continue", json!({"threadId":1}));
        assert!(client.join().unwrap().ends_with("hello"));
    }
    // A mistake in a handler is that one's.
    let answer = get("/wrong").join().unwrap();
    assert!(answer.starts_with("HTTP/1.1 500") && answer.contains("no luck"), "{answer}");
    let client = get("/end");
    assert_eq!(s.take(|m| m["event"] == "exited")["body"]["exitCode"], 7);
    client.join().unwrap();
}

#[test]
fn next_steps_over_await() {
    let mut s = Session::launch(AWAIT, &[11]);
    s.stopped();
    s.request("next", json!({"threadId":1}));
    assert_eq!(s.stopped()["reason"], "step");
    assert_eq!(s.line(), 12);
    s.request("continue", json!({"threadId":1}));
    let exited = s.take(|m| m["event"] == "exited");
    assert_eq!(exited["body"]["exitCode"], 1999001);
}

#[test]
fn await_in_a_callee_and_on_a_timer_completes() {
    let source = "thread func twice(n: int): int {
  return n * 2;
}
func fetch(n: int): int {
  let value = await twice(n);
  return value;
}
func main(): int {
  await 2fr;
  let a = fetch(5);
  let b = await twice(a) within 600fr;
  return b;
}
";
    let mut s = Session::launch(source, &[6, 12]);
    s.stopped();
    assert_eq!(s.line(), 6);
    assert_eq!(s.evaluate("value"), "10");
    s.request("continue", json!({"threadId":1}));
    let stop = s.stopped();
    assert_eq!(s.line(), 12, "{stop}; {:?}", s.seen);
    assert_eq!(s.evaluate("b"), "20");
}

#[test]
fn a_task_nobody_awaits_still_reports_worker_heat() {
    let source = "thread func work(n: int): int {
  return n + 1;
}
func main(): int {
  let handle = work(1);
  var spin = 0;
  for i in 0..200000 {
    spin += 1;
  }
  return spin;
}
";
    let mut s = Session::launch(source, &[10]);
    s.stopped();
    assert!(s.evaluate("handle").starts_with("<Task 0:0 "));
    let heat = s.request("hidl/heatmap", json!({}));
    assert_eq!(worker_hits(&heat, 2), 1, "{heat}");
}

#[test]
fn pause_and_terminate_work_while_awaiting_a_task() {
    let source = "thread func spin(): int {
  var n = 0;
  while (true) {
    n += 1;
  }
  return n;
}
func main(): int {
  let value = await spin();
  return value;
}
";
    let mut s = Session::launch(source, &[]);
    std::thread::sleep(Duration::from_millis(50));
    s.request("pause", json!({"threadId":1}));
    assert_eq!(s.stopped()["reason"], "pause");
    s.request("terminate", json!({}));
    s.take(|m| m["event"] == "terminated");
}

#[test]
fn last_write_names_the_call_that_passed_a_parameter() {
    let source = "func share(batch: int): int {
  let part = batch / 2;
  return part;
}
func main(): int {
  let first = share(10);
  let second = share(20);
  return first + second;
}
";
    let mut s = Session::launch(source, &[3]);
    s.stopped();
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    let write = s.request("hidl/lastWrite", json!({"name":"batch"}));
    assert_eq!(write["found"], true, "{write}");
    assert_eq!(write["line"], 7, "{write}");
    assert_eq!(write["new"], "20", "{write}");
    assert_eq!(write["statement"], "let second = share(20);");
}

#[test]
fn host_handles_and_tasks_display_by_name() {
    let program = compile_debug(&resolve(&[Module {
        path: "main.hor",
        source: "func main(server: dynamic): int {\n  let wait = 2fr;\n  return 1;\n}\n",
    }]))
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    let entry = vm.program().lookup("main.hor", "main").unwrap();
    let handle = vm.heap_mut().alloc_object().unwrap();
    vm.heap_mut().set_field(handle, "id", Value::Int(1)).unwrap();
    vm.heap_mut().seal_object(handle, "#std.TcpListener", None).unwrap();

    let mut pump = Pump::new(vm);
    let send = |pump: &mut Pump, command: &str, arguments: Json| {
        let body = json!({"type":"request","seq":1,"command":command,"arguments":arguments}).to_string();
        let packet = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let out = String::from_utf8(pump.receive(packet.as_bytes()).unwrap()).unwrap();
        let reply = out.split("\r\n\r\n").nth(1).unwrap();
        let end = reply.find("Content-Length").unwrap_or(reply.len());
        serde_json::from_str::<Json>(&reply[..end]).unwrap()
    };
    send(&mut pump, "initialize", json!({}));
    send(&mut pump, "setBreakpoints", json!({"source":{"path":"main.hor"},"breakpoints":[{"line":3}]}));
    send(&mut pump, "configurationDone", json!({}));
    pump.begin(entry, &[Value::Object(handle)]).unwrap();
    for _ in 0..100 {
        pump.poll(16).unwrap();
        if pump.state() != State::Running {
            break;
        }
    }

    let server = send(&mut pump, "evaluate", json!({"expression":"server","context":"hover"}));
    assert_eq!(server["body"]["result"], "<TcpListener #1>", "{server}");
    assert_eq!(server["body"]["type"], "handle");
    let wait = send(&mut pump, "evaluate", json!({"expression":"wait"}));
    assert_eq!(wait["body"]["result"], "2fr", "{wait}");
}

#[test]
fn last_write_walks_further_back_with_before_step() {
    let source = "// State changes three times.
func main(): int {
  let state = new { hits: 1 };
  state.hits = 2;
  state.hits = 3;
  return state.hits;
}
";
    let mut s = Session::launch(source, &[6]);
    s.stopped();
    let mut write = s.request("hidl/lastWrite", json!({"expr":"state.hits"}));
    for (line, old, new) in [(5, "2", "3"), (4, "1", "2")] {
        assert_eq!(write["line"], line, "{write}");
        assert_eq!(write["oldValue"], old, "{write}");
        assert_eq!(write["newValue"], new, "{write}");
        assert_eq!(write["column"], 3, "{write}");
        assert!(write["previousStep"].is_u64(), "{write}");
        let step = write["step"].clone();
        let previous = write["previousStep"].clone();
        write = s.request(
            "hidl/lastWrite",
            json!({"expr":"state.hits","beforeStep":step}),
        );
        assert_eq!(write["step"], previous, "{write}");
    }
    assert_eq!(write["line"], 3, "{write}");
    assert_eq!(write["newValue"], "1", "{write}");
    assert!(write["previousStep"].is_null(), "{write}");
}

#[test]
fn the_debugger_shows_what_is_worked_out() {
    let source = "class Box { public: var side: int = 3; area: int => side * side; twice(n: int): int => n * 2; }
struct Size { side: int, area: int => {
  let two = 2;
  return side * two;
}; }
func look(size: Size): int {
  let box = Box();
  let done = box.area + size.area;
  return done;
}
extend Box { func more(): int {
  let sum = this.area + 1;
  return sum;
} }
func main(): int { return look(Size { side: 5 }) + Box().more(); }
"
    .replace("twice(n", "func twice(n");
    let mut s = Session::launch(&source, &[3, 8, 12]);
    s.stopped();
    let shown = ["box.side", "box.area", "size.area", "box.area + size.area * 2", "box.twice(4)"].map(|asked| s.evaluate(asked));
    assert_eq!(shown, ["3", "9", "10", "29", "8"]);
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    assert_eq!(s.line(), 3);
    assert_eq!(["side", "area", "Box().side", "Size { side: 1 }.area"].map(|asked| s.evaluate(asked)), ["5", "10", "3", "2"]);
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    assert_eq!(["area", "this.area", "twice(area)"].map(|asked| s.evaluate(asked)), ["9", "9", "18"]);
}

#[test]
fn the_debugger_knows_what_belongs_to_a_class() {
    let source = "class Hero { public: static let most: int = 3; static var made: int = 0; var hp: int = 5;
  static func make(by: int): Hero {
    made += by;
    return Hero();
  }
  func all(): int {
    let sum = hp + most;
    return sum + made;
  }
}
func main(): int { let hero = Hero.make(2); return hero.all(); }
";
    let mut s = Session::launch(source, &[4, 8]);
    s.stopped();
    assert_eq!(s.line(), 4);
    let asked = ["made", "Hero.made", "Hero.most + by", "make(1).hp", "most"];
    assert_eq!(asked.map(|asked| s.evaluate(asked)), ["2", "2", "5", "5", "3"]);
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    assert_eq!(["made + sum", "most", "Hero.made", "hp"].map(|asked| s.evaluate(asked)), ["10", "3", "2", "5"]);
}

/// Calls in a `race` or an `all` each have their own stack, and one that stands still holds the others up.
#[test]
fn a_breakpoint_in_a_call_that_was_started_beside_others_stops_there() {
    let source = "func slow(n: int, frames: int): int {
  for i in 0..frames { await 1fr; }
  let gives = n * 10;
  return gives;
}
func main(): int {
  let (a, b, c) = await all(slow(1, 2), slow(2, 1), slow(3, 3));
  let sum = a + b + c;
  let first = await race(slow(sum, 60), slow(5, 1));
  return sum + first;
}
";
    let mut s = Session::launch(source, &[4, 8, 10]);
    // Whoever is through first comes first.
    for gives in ["20", "10", "30"] {
        assert_eq!(s.stopped()["reason"], "breakpoint");
        assert_eq!((s.line(), s.evaluate("gives").as_str()), (4, gives));
        s.request("continue", json!({"threadId":1}));
    }
    s.stopped();
    assert_eq!((s.line(), s.evaluate("a + b * 100 + c * 10000").as_str()), (8, "302010"));
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    assert_eq!((s.line(), s.evaluate("gives").as_str()), (4, "50"));
    s.request("next", json!({"threadId":1}));
    s.stopped();
    assert_eq!((s.line(), s.evaluate("sum").as_str()), (10, "60"));
    s.request("continue", json!({"threadId":1}));
    let exited = s.take(|m| m["event"] == "exited");
    assert_eq!(exited["body"]["exitCode"], 110);
}

/// A step ended in whatever call was due next, as soon as somebody looked at a line for longer than a frame.
#[test]
fn a_step_stays_in_the_call_it_began_in() {
    let source = "async func slow(n: int): int {
  var gives = 0;
  for i in 0..2 {
    await 1fr;
    gives += n;
  }
  return gives;
}
func both(): int {
  let (a, b) = await all(slow(1), slow(20));
  return a + b;
}
func main(): int {
  return both() + 100;
}
";
    let mut s = Session::launch(source, &[5]);
    s.stopped();
    assert_eq!((s.line(), s.evaluate("n").as_str()), (5, "1"));
    s.request("setBreakpoints", json!({"source":{"path":"main.hor"},"breakpoints":[]}));
    let mut lines = vec![];
    loop {
        // Three frames, in which the other call would be through.
        std::thread::sleep(Duration::from_millis(50));
        s.request("next", json!({"threadId":1}));
        s.stopped();
        let line = s.line();
        if line > 8 {
            break;
        }
        assert_eq!(s.evaluate("n"), "1", "line {line} behind {lines:?}");
        lines.push(line);
        assert!(lines.len() < 9, "{lines:?}");
    }
    assert_eq!(lines.last(), Some(&7), "{lines:?}");
    // Behind its end the step is in the function that waited for it.
    assert_eq!((s.line(), s.evaluate("a * 100 + b").as_str()), (11, "240"));
    s.request("continue", json!({"threadId":1}));
    let exited = s.take(|m| m["event"] == "exited");
    assert_eq!(exited["body"]["exitCode"], 142);
}

/// A hook stands above whoever set its variable, and nothing between them is shown.
#[test]
fn a_hook_for_a_variable_is_called_by_the_assignment() {
    let source = "class Lamp { public:
  var light: int = 0;
  var seen: int = 0;
  on change light(old) {
    this.seen += old + 1;
    this.seen += 1;
  }
  once func warm(): int { this.seen += 10; 1 }
}
func main(): int {
  let lamp = Lamp();
  lamp.light = 4;
  lamp.light = 5;
  lamp.warm();
  lamp.warm.reset();
  return lamp.seen;
}
";
    let mut s = Session::launch(source, &[12]);
    let stack = |s: &mut Session| {
        let trace = s.request("stackTrace", json!({"threadId":1}));
        let frames = trace["stackFrames"].as_array().unwrap().iter();
        frames.map(|frame| format!("{}:{}", frame["name"].as_str().unwrap(), frame["line"])).collect::<Vec<_>>()
    };
    let step = |s: &mut Session, command: &str| {
        s.request(command, json!({"threadId":1}));
        s.stopped();
    };
    s.stopped();
    step(&mut s, "stepIn");
    assert_eq!((stack(&mut s), s.evaluate("old"), s.evaluate("this.light")), (vec!["Lamp.on change light:5".into(), "main:12".to_owned()], "0".into(), "4".into()));
    step(&mut s, "next");
    assert_eq!(stack(&mut s), ["Lamp.on change light:6", "main:12"]);
    step(&mut s, "stepOut");
    assert_eq!(stack(&mut s).len(), 1, "{:?}", stack(&mut s));
    // Behind the last line of the hook comes the line behind the assignment, and over one it goes in one step.
    if stack(&mut s) == ["main:12"] {
        step(&mut s, "next");
    }
    assert_eq!(stack(&mut s), ["main:13"]);
    step(&mut s, "next");
    assert_eq!((stack(&mut s), s.evaluate("lamp.seen")), (vec!["main:14".to_owned()], "8".into()));
    step(&mut s, "next");
    // What forgets that the function ran is no function of the script.
    step(&mut s, "stepIn");
    assert_eq!(stack(&mut s), ["main:16"]);
    s.request("continue", json!({"threadId":1}));
    let exited = s.take(|m| m["event"] == "exited");
    assert_eq!(exited["body"]["exitCode"], 18);
}

/// A breakpoint inside a `once` or a `when` stops as often as that runs, and what they remember isn't shown as a field.
#[test]
fn once_and_when_stop_as_often_as_they_run() {
    let source = "class Gate { public:
  var near: bool = false;
  var seen: int = 0;
  func look() {
    once this.near {
      this.seen += 1;
    }
    when this.near {
      this.seen += 10;
    }
  }
}
func main(): int {
  let gate = Gate();
  for near in [false, true, true, false, true] {
    gate.near = near;
    gate.look();
  }
  return gate.seen;
}
";
    let mut s = Session::launch(source, &[6, 9, 19]);
    for (line, seen) in [(6, "0"), (9, "1"), (9, "11"), (19, "21")] {
        assert_eq!(s.stopped()["reason"], "breakpoint");
        let of = if line == 19 { "gate.seen" } else { "this.seen" };
        assert_eq!((s.line(), s.evaluate(of).as_str()), (line, seen));
        if line == 19 {
            let gate = s.request("evaluate", json!({"expression":"gate"}));
            let fields = s.request("variables", json!({"variablesReference":gate["variablesReference"]}));
            let names = fields["variables"].as_array().unwrap().iter().map(|field| field["name"].as_str().unwrap().to_owned());
            let names: Vec<_> = names.filter(|name| name != "look").collect();
            assert_eq!(names, ["near", "seen"]);
        }
        s.request("continue", json!({"threadId":1}));
    }
    let exited = s.take(|m| m["event"] == "exited");
    assert_eq!(exited["body"]["exitCode"], 21);
}

/// Up to its first `await` an `async func` stands above whoever called it, and behind that it has a stack of its own. It has
/// the name from the script in both, and stepping goes into it and over it like any other call.
#[test]
fn a_started_function_stands_above_its_caller_until_it_waits() {
    let source = "async func walk(steps: int): int {
  let begins = steps * 2;
  await 1fr;
  let ends = begins + 1;
  return ends;
}
func main(): int {
  let a = walk(3);
  let b = walk(4);
  b.paused = true;
  let got = await a;
  b.stop();
  return got;
}
";
    let mut s = Session::launch(source, &[8]);
    let stack = |s: &mut Session| {
        let trace = s.request("stackTrace", json!({"threadId":1}));
        let frames = trace["stackFrames"].as_array().unwrap().iter();
        frames.map(|frame| format!("{}:{}", frame["name"].as_str().unwrap(), frame["line"])).collect::<Vec<_>>()
    };
    let step = |s: &mut Session, command: &str| {
        s.request(command, json!({"threadId":1}));
        s.stopped();
    };
    s.stopped();
    assert_eq!(stack(&mut s), ["main:8"]);
    step(&mut s, "stepIn");
    assert_eq!(stack(&mut s), ["walk:2", "main:8"]);
    // It waits in its third line, and the caller goes on.
    step(&mut s, "next");
    assert_eq!(stack(&mut s), ["walk:3", "main:8"]);
    step(&mut s, "stepOut");
    assert!(stack(&mut s)[0].starts_with("main:"), "{:?}", stack(&mut s));
    s.request("setBreakpoints", json!({"source":{"path":"main.hor"},"breakpoints":[{"line":4},{"line":11},{"line":13}]}));
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    assert_eq!((stack(&mut s), s.evaluate("a.running"), s.evaluate("b.paused")), (vec!["main:11".to_owned()], "true".into(), "true".into()));
    // Also where a copy of the program answers, and what is ended in there goes on out here.
    assert_eq!(s.evaluate("[a, b].filter(one => one.paused).length"), "1");
    assert_eq!(s.evaluate("[a, b].filter(one => one.running).length"), "2");
    s.evaluate("[a, b].map(one => one.stop())");
    assert_eq!((s.evaluate("a.running"), s.evaluate("b.running")), ("true".into(), "true".into()));
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    assert_eq!((stack(&mut s), s.evaluate("begins")), (vec!["walk:4".to_owned()], "6".into()));
    s.request("continue", json!({"threadId":1}));
    s.stopped();
    assert_eq!((stack(&mut s), s.evaluate("got"), s.evaluate("b.running")), (vec!["main:13".to_owned()], "7".into(), "false".into()));
    s.request("continue", json!({"threadId":1}));
    let exited = s.take(|m| m["event"] == "exited");
    assert_eq!(exited["body"]["exitCode"], 7);
}

/// The constructor gives an object its methods at the lines where they are written, which is no reason to stop there.
#[test]
fn a_breakpoint_on_a_method_stops_when_it_runs_and_not_when_its_object_is_made() {
    let source = "class Hero {
public:
    var says: text = \"\";

    func ready() { this.says = \"idle\"; }

    func move(by: int) {
        let far = by * 2;
        this.says = $\"{far}\";
    }
}

func main() {
    let hero = Hero();
    hero.ready();
    hero.move(1);
    hero.move(2);
}
";
    // Of the method over several lines the first one has no code, so the next one is taken.
    let mut session = Session::launch(source, &[5, 7]);
    let mut stops = vec![];
    for _ in 0..3 {
        session.take(|message| message["event"] == "stopped");
        let frame = session.request("stackTrace", json!({"threadId":1}))["stackFrames"][0].clone();
        stops.push((frame["name"].as_str().unwrap().to_owned(), frame["line"].as_u64().unwrap()));
        session.request("continue", json!({"threadId":1}));
    }
    assert_eq!(stops.iter().map(|(name, line)| (name.as_str(), *line)).collect::<Vec<_>>(), [("Hero.ready", 5), ("Hero.move", 8), ("Hero.move", 8)]);
    session.take(|message| message["event"] == "terminated");
}
