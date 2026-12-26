//! A session is the same whether the script runs as compiled code or in the VM:
//! every message of it, with the variables, steps, traces and costs in them.
//!
//! Each session is a random one. It sets breakpoints of all kinds, steps
//! forwards and back, reads and writes variables, watches data, asks for the
//! timeline and repairs the script.
use hidl_compiler::{Module, bytecode::compile_debug, resolve};
use hidl_debug::{
    Target,
    dap::{Pump, State},
    serve_dap_io,
};
use hidl_runtime::{Value, Vm, vm::Limits};
use serde_json::{Value as Json, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const PATH: &str = "main.hor";
/// A script, conditions to use in it and names to look for.
type Script = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);
const SCRIPTS: [Script; 6] = [
    (
        include_str!("sessions/mix.hor"),
        &[
            "sum > 10",
            "total % 2 == 0",
            "n < 3",
            "v",
            "unit.hp",
            "a + b > 12",
        ],
        &[
            "sum", "total", "i", "unit", "left", "n", "hp", "scale", "row",
        ],
    ),
    (
        include_str!("sessions/fault.hor"),
        &["seen", "n == 2", "s > 2", "at", "seen > 2"],
        &["seen", "n", "s", "r", "at", "list"],
    ),
    (
        include_str!("sessions/waits.hor"),
        &["log_count", "n", "s > 100", "i == 3", "sum"],
        &["log_count", "sum", "n", "v", "s", "i"],
    ),
    (
        include_str!("sessions/timers.hor"),
        &["beats", "n == 2", "sum > 9", "i", "beats % 2 == 0"],
        &["beats", "n", "sum", "i", "at", "row"],
    ),
    (
        include_str!("sessions/routine.hor"),
        &["beats", "goal == 2", "sum > 9", "i", "turn % 2 == 0", "foe.x"],
        &["beats", "goal", "sum", "turn", "at", "far", "foe"],
    ),
    (
        include_str!("sessions/world.hor"),
        &["ticks", "t > 0.3", "u.x", "odd", "ticks % 7 == 3"],
        &["ticks", "t", "u", "s", "odd", "i", "units"],
    ),
];

/// Good enough to choose with, and the same everywhere.
struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn of<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len())]
    }
}

fn machine(source: &str, compiled: bool) -> Vm {
    let program = compile_debug(&resolve(&[Module { path: PATH, source }])).unwrap();
    let limits = Limits {
        steps: u64::MAX,
        ..Limits::default()
    };
    let mut vm = Vm::from_shared_arc(Arc::new(program), limits).unwrap();
    hidl_std::install(&mut vm, hidl_std::Capabilities::desktop()).unwrap();
    if compiled {
        vm.compile_with(Arc::new(hidl_native::Compiler));
        assert!(vm.await_native(Duration::from_secs(60)));
    }
    vm
}

struct Session {
    input: std::io::PipeWriter,
    messages: mpsc::Receiver<Json>,
    /// Everything it said.
    log: Vec<Json>,
    seq: u64,
}

impl Session {
    fn new(source: &'static str, compiled: bool) -> Self {
        let (server_in, input) = std::io::pipe().unwrap();
        let (output, server_out) = std::io::pipe().unwrap();
        // A VM stays on the thread that built it.
        std::thread::spawn(move || {
            let vm = machine(source, compiled);
            let entry = vm.program().lookup(PATH, "main");
            let target = Target {
                vm,
                entry,
                args: vec![],
            };
            // The other end is gone once the session is over.
            let _ = serve_dap_io(server_in, server_out, target);
        });
        let (tx, messages) = mpsc::channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let mut header = String::new();
                if output.read_line(&mut header).unwrap_or(0) == 0 {
                    break;
                }
                let size = header.trim().strip_prefix("Content-Length: ").unwrap();
                output.read_line(&mut String::new()).unwrap();
                let mut body = vec![0; size.parse().unwrap()];
                output.read_exact(&mut body).unwrap();
                if tx.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            input,
            messages,
            log: vec![],
            seq: 0,
        }
    }
    fn next(&mut self) -> Json {
        let message = self.messages.recv_timeout(Duration::from_secs(60));
        let mut message = message.unwrap_or_else(|e| panic!("{e} after {:?}", self.log.last()));
        steady(&mut message);
        self.log.push(message.clone());
        message
    }
    fn request(&mut self, command: &str, arguments: Json) -> Json {
        self.send(command, arguments);
        loop {
            let message = self.next();
            if message["type"] == "response" {
                return message;
            }
        }
    }
    fn send(&mut self, command: &str, arguments: Json) {
        self.seq += 1;
        let request =
            json!({"type":"request","seq":self.seq,"command":command,"arguments":arguments});
        let body = request.to_string();
        self.log.push(request);
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }
    /// The next stop, or nothing if the script is over.
    fn stopped(&mut self) -> Option<Json> {
        loop {
            let message = self.next();
            match message["event"].as_str() {
                Some("stopped") => return Some(message["body"].clone()),
                Some("terminated") => return None,
                _ => {}
            }
        }
    }
    fn children(&mut self, reference: &Json, deep: usize) {
        let list = self.request("variables", json!({"variablesReference":reference}));
        for row in list["body"]["variables"].as_array().into_iter().flatten() {
            if deep > 0 && row["variablesReference"] != 0 {
                self.children(&row["variablesReference"], deep - 1);
            }
        }
    }
    fn scopes(&mut self, frame: &Json) -> Vec<Json> {
        let scopes = self.request("scopes", json!({"frameId":frame}));
        let scopes = scopes["body"]["scopes"].as_array().into_iter().flatten();
        scopes.map(|s| s["variablesReference"].clone()).collect()
    }
    fn look(&mut self) {
        let trace = self.request("stackTrace", json!({"threadId":1}));
        let frames = trace["body"]["stackFrames"]
            .as_array()
            .into_iter()
            .flatten();
        for frame in frames.take(3) {
            for reference in self.scopes(&frame["id"]) {
                self.children(&reference, 1);
            }
        }
    }
}

/// Leave out what differs from run to run: how long something took, and how many
/// worker threads there were to run the module's first line.
fn steady(message: &mut Json) {
    match message {
        Json::Object(fields) => {
            fields.retain(|name, _| !name.ends_with("Micros") && name != "workerLines");
            if fields.get("name").is_some_and(|n| n == "<init>") {
                fields.clear();
            }
            fields.values_mut().for_each(steady);
        }
        Json::Array(list) => {
            if let [line, .., workers] = &mut list[..]
                && *line == 1
            {
                *workers = Json::Null;
            }
            list.iter_mut().for_each(steady)
        }
        _ => {}
    }
}

fn breakpoints(random: &mut Random, script: &Script) -> Json {
    let lines = script.0.lines().count();
    let list: Vec<Json> = (0..random.below(4))
        .map(|_| {
            let line = 1 + random.below(lines);
            let test = random.of(script.1);
            match random.below(10) {
                0 | 1 => json!({"line":line,"hitCondition":random.of(&["2", ">=2", "%3", "<3"])}),
                2 | 3 => json!({"line":line,"condition":test}),
                4 => json!({"line":line,"logMessage":format!("at {{{test}}}")}),
                _ => json!({"line":line}),
            }
        })
        .collect();
    json!({"source":{"path":PATH},"breakpoints":list})
}

/// Between two runs: look around, and change something now and then.
fn meddle(session: &mut Session, random: &mut Random, script: &Script) {
    let name = random.of(script.2);
    match random.below(100) {
        0..25 => {
            let list = breakpoints(random, script);
            session.request("setBreakpoints", list);
        }
        25..45 => {
            let what = random.of(&["hidl/timeline", "hidl/heatmap", "hidl/functionCosts"]);
            session.request(what, json!({}));
        }
        45..55 => {
            session.request(
                "evaluate",
                json!({"expression":random.of(script.1),"frameId":1}),
            );
        }
        55..62 => {
            for reference in session.scopes(&json!(1)) {
                let ask = json!({"name":name,"variablesReference":reference});
                let info = session.request("dataBreakpointInfo", ask);
                if info["body"]["dataId"].is_string() {
                    let list = json!([{"dataId":info["body"]["dataId"]}]);
                    session.request("setDataBreakpoints", json!({"breakpoints":list}));
                    break;
                }
            }
        }
        62..65 => {
            session.request("setDataBreakpoints", json!({"breakpoints":[]}));
        }
        65..70 => {
            session.request("hidl/lastWrite", json!({"name":name,"frameId":1}));
        }
        70..73 => {
            for reference in session.scopes(&json!(1)) {
                let set = json!({"variablesReference":reference,"name":name,"value":"3"});
                session.request("setVariable", set);
            }
        }
        _ => {}
    }
}

fn session(script: &'static Script, seed: u64, compiled: bool) -> Vec<Json> {
    let mut random = Random(seed);
    let mut s = Session::new(script.0, compiled);
    s.request("initialize", json!({}));
    s.request("launch", json!({"stopOnEntry":random.chance(50)}));
    let list = breakpoints(&mut random, script);
    s.request("setBreakpoints", list);
    s.request("configurationDone", json!({}));
    let mut stop = s.stopped();
    for _ in 0..30 {
        let Some(at) = stop.take() else {
            return s.log;
        };
        s.look();
        meddle(&mut s, &mut random, script);
        // Until one of them is possible.
        loop {
            let step = at["hidl"]["step"].as_u64().unwrap() as usize;
            let went = match random.below(30) {
                0..6 => s.request("next", json!({"threadId":1})),
                6..12 => s.request("stepIn", json!({"threadId":1})),
                12..14 => s.request("stepOut", json!({"threadId":1})),
                14..20 => s.request("continue", json!({"threadId":1})),
                20..25 => s.request("stepBack", json!({"threadId":1})),
                25..27 => s.request("reverseContinue", json!({"threadId":1})),
                27 => s.request("hidl/jumpToStep", json!({"step":1 + random.below(step)})),
                28 => s.request("hidl/patch", json!({"expression":"7"})),
                _ => {
                    let source = script
                        .0
                        .replace("sum = 0", "sum = 1")
                        .replace("s = 0", "s = 2");
                    s.request("hidl/fixAndResume", json!({"path":PATH,"source":source}))
                }
            };
            if went["success"] == true {
                break;
            }
        }
        stop = s.stopped();
    }
    let heat = s.request("hidl/heatmap", json!({}));
    assert_eq!(heat["success"], true, "{heat}");
    s.log
}

fn is_the_same_on_compiled_code(index: usize) {
    let script = &SCRIPTS[index];
    for seed in 0..24 {
        let vm = session(script, seed, false);
        let compiled = session(script, seed, true);
        for (at, (a, b)) in vm.iter().zip(&compiled).enumerate() {
            let before = &vm[at.saturating_sub(6)..at];
            assert_eq!(a, b, "script {index} seed {seed} message {at} after {before:#?}");
        }
        assert_eq!(vm.len(), compiled.len(), "script {index} seed {seed}");
    }
}
/// A test for each script, so that they run beside each other.
macro_rules! sessions {
    ($($name:ident $index:literal)+) => {
        $(#[test] fn $name() { is_the_same_on_compiled_code($index); })+
        const _: () = assert!([$($index),+].len() == SCRIPTS.len());
    };
}
sessions! {
    a_session_is_the_same_on_compiled_code_0 0
    a_session_is_the_same_on_compiled_code_1 1
    a_session_is_the_same_on_compiled_code_2 2
    a_session_is_the_same_on_compiled_code_3 3
    a_session_is_the_same_on_compiled_code_4 4
    a_session_is_the_same_on_compiled_code_5 5
}

fn packet(command: &str, arguments: Json) -> Vec<u8> {
    let body =
        json!({"type":"request","command":command,"seq":1,"arguments":arguments}).to_string();
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}
fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

/// A host that calls the script every tick runs it to the next event at once, or
/// in slices.
#[test]
fn a_pump_is_the_same_in_slices_and_on_compiled_code() {
    let source = "var sum = 0;
func add(n: int): int {
  var part = 0;
  for (i in 0..n) {
    part += i;
  }
  return part;
}
func tick(n: int): int {
  sum += add(n);
  sum += add(n * 3);
  return sum;
}
";
    let run = |compiled: bool, slice: Option<usize>| {
        let mut log = vec![];
        let mut pump = Pump::new(machine(source, compiled));
        let tick = pump.vm().program().lookup(PATH, "tick").unwrap();
        for (command, arguments) in [
            ("initialize", json!({})),
            ("attach", json!({})),
            (
                "setBreakpoints",
                json!({"source":{"path":PATH},"breakpoints":[{"line":5,"condition":"i == 70"}, {"line":11}]}),
            ),
            ("configurationDone", json!({})),
        ] {
            log.push(text(pump.receive(&packet(command, arguments)).unwrap()));
        }
        for n in 0..40 {
            pump.begin(tick, &[Value::Int(n)]).unwrap();
            while pump.state() != State::Returned {
                let said = match slice {
                    Some(n) => pump.poll(n).unwrap(),
                    None => pump.run().unwrap(),
                };
                if !said.is_empty() {
                    log.push(text(said));
                }
                if pump.state() == State::Stopped {
                    for command in ["stackTrace", "hidl/heatmap", "next"] {
                        log.push(text(pump.receive(&packet(command, json!({}))).unwrap()));
                    }
                    while pump.state() == State::Running {
                        let said = pump.poll(1).unwrap();
                        if !said.is_empty() {
                            log.push(text(said));
                        }
                    }
                    log.push(text(pump.receive(&packet("continue", json!({}))).unwrap()));
                }
            }
            log.push(format!("{:?} after {}", pump.result(), pump.vm().steps()));
            pump.finish_tick().unwrap();
        }
        log
    };
    let expected = run(false, Some(1));
    assert!(expected.len() > 200);
    for slice in [None, Some(7), Some(4096)] {
        assert_eq!(run(false, slice), expected, "{slice:?}");
        assert_eq!(run(true, slice), expected, "compiled {slice:?}");
    }
}

/// Compiled code has the values of constants in it.
#[test]
fn a_constant_changed_by_hand_counts_in_later_ticks() {
    let source = "let size = 5;
func area(n: int): int {
  return size * n;
}
func tick(): int {
  let a = area(2);
  return a;
}
";
    let mut pump = Pump::new(machine(source, true));
    let tick = pump.vm().program().lookup(PATH, "tick").unwrap();
    let line = json!({"source":{"path":PATH},"breakpoints":[{"line":7}]});
    for (command, arguments) in [
        ("initialize", json!({})),
        ("attach", json!({})),
        ("setBreakpoints", line),
        ("configurationDone", json!({})),
    ] {
        pump.receive(&packet(command, arguments)).unwrap();
    }
    pump.begin(tick, &[]).unwrap();
    pump.run().unwrap();
    assert_eq!(pump.state(), State::Stopped);
    let scopes = text(
        pump.receive(&packet("scopes", json!({"frameId":1})))
            .unwrap(),
    );
    let scopes: Json = serde_json::from_str(scopes.split_once("\r\n\r\n").unwrap().1).unwrap();
    let globals = &scopes["body"]["scopes"][1]["variablesReference"];
    let set = json!({"variablesReference":globals,"name":"size","value":"9"});
    assert!(text(pump.receive(&packet("setVariable", set)).unwrap()).contains("\"success\":true"));
    pump.receive(&packet("continue", json!({}))).unwrap();
    pump.run().unwrap();
    assert_eq!(pump.result(), Some(&Value::Int(10)));
    pump.finish_tick().unwrap();
    pump.begin(tick, &[]).unwrap();
    pump.run().unwrap();
    pump.receive(&packet("continue", json!({}))).unwrap();
    pump.run().unwrap();
    assert_eq!(pump.result(), Some(&Value::Int(18)));
}

/// The timeline has to run a long script again. What the user does in the
/// meantime comes first, and a step makes the question pointless.
#[test]
fn a_timeline_lets_other_requests_go_first() {
    const SOURCE: &str = "func main(): int {
  var sum = 0;
  for (i in 0..900000) {
    sum = (sum + i) % 1000;
  }
  sum += 1;
  sum += 2;
  return sum;
}
";
    let mut s = Session::new(SOURCE, true);
    s.request("initialize", json!({}));
    s.request("launch", json!({}));
    let line = json!({"source":{"path":PATH},"breakpoints":[{"line":6}]});
    s.request("setBreakpoints", line);
    s.request("configurationDone", json!({}));
    s.stopped().unwrap();
    // In full it takes a while, and without the steps it is known already.
    let brief = json!({"stepCount":0,"heatmap":false});
    let brief = s.request("hidl/timeline", brief);
    let answers = |s: &mut Session, n: usize| {
        let mut out = vec![];
        while out.len() < n {
            let message = s.next();
            if message["type"] == "response" {
                let command = message["command"].as_str().unwrap().to_owned();
                out.push((command, message));
            }
        }
        out
    };
    s.send("hidl/timeline", json!({}));
    s.send("stackTrace", json!({"threadId":1}));
    s.send("evaluate", json!({"expression":"sum","frameId":1}));
    let order = answers(&mut s, 3);
    let names: Vec<_> = order.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["stackTrace", "evaluate", "hidl/timeline"]);
    let full = &order[2].1["body"];
    assert_eq!(full["totalSteps"], brief["body"]["totalSteps"]);
    assert_eq!(full["steps"]["last"], brief["body"]["steps"]["last"]);
    assert!(full["heatmap"][PATH].is_array());
    // Another run, because the answer is known now.
    s.request("hidl/jumpToStep", json!({"step":1}));
    s.stopped().unwrap();
    let source = SOURCE.replace("1000", "999");
    s.request("hidl/fixAndResume", json!({"path":PATH,"source":source}));
    s.stopped().unwrap();
    s.send("hidl/timeline", json!({}));
    s.send("next", json!({"threadId":1}));
    let order = answers(&mut s, 2);
    assert_eq!(order[0].0, "next");
    assert_eq!(order[1].0, "hidl/timeline");
    assert_eq!(order[1].1["message"], "cancelled");
}

#[test]
fn a_variable_without_a_value_says_so() {
    const SOURCE: &str = "func main(): int {
  var sum = 0;
  for (i in 0..2) {
    let part = i * 2;
    sum += part;
  }
  let last = sum * 2;
  return last;
}
";
    let mut s = Session::new(SOURCE, true);
    s.request("initialize", json!({}));
    s.request("launch", json!({}));
    let lines = json!([{"line":4,"logMessage":"part {part} of {nothing}"}, {"line":7}]);
    s.request("setBreakpoints", json!({"source":{"path":PATH},"breakpoints":lines}));
    s.request("configurationDone", json!({}));
    s.stopped().unwrap();
    let said = s.log.iter().filter(|m| m["body"]["category"] == "console");
    let said: Vec<_> = said.map(|m| m["body"]["output"].clone()).collect();
    assert_eq!(said, ["part not set yet of <error>\n"; 2]);
    let hover = s.request("evaluate", json!({"expression":"last","frameId":1}));
    assert_eq!(hover["body"]["result"], "not set yet");
    let scopes = s.scopes(&json!(1));
    let list = s.request("variables", json!({"variablesReference":scopes[0]}));
    let list = list["body"]["variables"].as_array().unwrap().iter();
    let list: Vec<_> = list.map(|v| (v["name"].as_str().unwrap(), v["value"].as_str().unwrap())).collect();
    // The variables of the loop are out of scope behind it.
    assert_eq!(list, [("last", "not set yet"), ("sum", "2")]);
}

/// A request gets through to a script that never comes to an end.
#[test]
fn a_request_interrupts_an_endless_loop() {
    const SOURCE: &str = "func main(): int {
  var i = 0;
  while (i >= 0) {
    i = (i + 1) % 1000;
  }
  return i;
}
";
    for compiled in [false, true] {
        let mut s = Session::new(SOURCE, compiled);
        s.request("initialize", json!({}));
        s.request("launch", json!({}));
        s.request("configurationDone", json!({}));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(s.request("threads", json!({}))["success"], true);
        s.request("pause", json!({"threadId":1}));
        let stop = match s.log.iter().find(|m| m["event"] == "stopped") {
            Some(stop) => stop["body"].clone(),
            None => s.stopped().unwrap(),
        };
        assert_eq!(stop["reason"], "pause");
        let value = s.request("evaluate", json!({"expression":"i","frameId":1}));
        let value: i64 = value["body"]["result"].as_str().unwrap().parse().unwrap();
        assert!((0..1000).contains(&value));
        s.request("next", json!({"threadId":1}));
        assert_eq!(s.stopped().unwrap()["reason"], "step");
    }
}

/// The line of a class that another one builds on stops for an object of either, and so do its functions.
#[test]
fn a_breakpoint_in_a_class_counts_for_the_ones_above_it() {
    const SOURCE: &str = "open class Animal(name: text) { public:
  var legs = name.length + 1;
  open func walk(): int => legs;
}
class Dog(name: text): Animal(name) { public:
  var bones = legs + 1;
  override func walk(): int => base.walk() + bones;
}
func main(): int {
  let one = Animal(\"it\");
  let dog = Dog(\"rex\");
  return dog.walk();
}
";
    for compiled in [false, true] {
        let mut s = Session::new(SOURCE, compiled);
        s.request("initialize", json!({}));
        s.request("launch", json!({}));
        let lines = json!([{"line":2}, {"line":3}, {"line":6}]);
        s.request("setBreakpoints", json!({"source":{"path":PATH},"breakpoints":lines}));
        s.request("configurationDone", json!({}));
        let mut seen = vec![];
        while s.stopped().is_some() {
            let trace = s.request("stackTrace", json!({"threadId":1}));
            let frames = trace["body"]["stackFrames"].as_array().unwrap().iter();
            seen.push(frames.map(|f| format!("{} {}", f["name"].as_str().unwrap(), f["line"])).collect::<Vec<_>>().join(", "));
            s.request("continue", json!({"threadId":1}));
        }
        assert_eq!(seen, [
            // A function on one line is put into the object there.
            "Animal 3, main 10",
            "Animal 2, main 10",
            "Animal 3, Dog 5, main 11",
            "Animal 2, Dog 5, main 11",
            "Dog 6, main 11",
            "Animal.walk 3, Dog.walk 7, main 12",
        ]);
    }
}

/// What a value works out when somebody reads it is among its parts, and reading it there changes nothing.
#[test]
fn what_a_value_works_out_is_shown() {
    const SOURCE: &str = "var reads = 0;
struct Item {
  name: text,
  price: int,
  line: text => $\"{name} {price}\";
  func twice(): int => price * 2;
}
open class Shape(side: int) { public:
  var width = side;
  open area: int => { reads += 1; return width * width; };
  third: int => [1, 2][width];
}
class Box(side: int): Shape(side) {
  override area: int => base.area * 6;
  itself: Box => this;
}
func main(): int {
  let item = Item { name: \"axe\", price: 5 };
  let box = Box(3);
  return box.width + item.price;
}
";
    for compiled in [false, true] {
        let mut s = Session::new(SOURCE, compiled);
        s.request("initialize", json!({}));
        s.request("launch", json!({}));
        let lines = json!([{"line":20}]);
        s.request("setBreakpoints", json!({"source":{"path":PATH},"breakpoints":lines}));
        s.request("configurationDone", json!({}));
        s.stopped().unwrap();
        let scopes = s.scopes(&json!(1));
        let parts = |s: &mut Session, reference: &Json| {
            let list = s.request("variables", json!({"variablesReference":reference}));
            list["body"]["variables"].as_array().unwrap().clone()
        };
        let shown = |list: &[Json]| -> Vec<String> {
            let part = |v: &Json| format!("{} = {}", v["name"].as_str().unwrap(), v["value"].as_str().unwrap());
            list.iter().map(part).collect()
        };
        let locals = parts(&mut s, &scopes[0]);
        let of = |name: &str| locals.iter().find(|v| v["name"] == name).unwrap()["variablesReference"].clone();
        let item = parts(&mut s, &of("item"));
        assert_eq!(shown(&item), ["name = \"axe\"", "price = 5", "line = \"axe 5\""]);
        assert_eq!(item[2]["presentationHint"]["attributes"], json!(["readOnly"]));
        let whole = parts(&mut s, &of("box"));
        let whole_shown = shown(&whole);
        assert_eq!(whole_shown[..2], ["width = 3", "area = 54"], "{whole_shown:?}");
        assert!(whole_shown[2].starts_with("itself = Box"), "{whole_shown:?}");
        assert!(whole_shown[3].starts_with("third = fails, "), "{whole_shown:?}");
        // The parts of what was worked out have theirs too.
        let inner = parts(&mut s, &whole[2]["variablesReference"]);
        assert_eq!(shown(&inner)[..2], ["width = 3", "area = 54"]);
        let globals = parts(&mut s, &scopes[1]);
        assert_eq!(shown(&globals), ["reads = 0"]);
        for (command, more) in [("setVariable", json!("1")), ("dataBreakpointInfo", json!(null))] {
            let ask = json!({"variablesReference":of("box"),"name":"area","value":more});
            let answer = s.request(command, ask);
            assert_eq!(answer["success"], false, "{answer}");
            assert!(answer["message"].as_str().unwrap().contains("worked out each time"), "{answer}");
        }
    }
}
