//! Client is intentionally independent from the server's framing and types.
use serde_json::{Value as J, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, sync_channel},
    time::{Duration, Instant},
};
struct Client {
    child: Child,
    seq: u64,
    rx: Receiver<J>,
    events: Vec<J>,
    deadline: Instant,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Client {
    fn start(script: &str, early: bool) -> Self {
        Self::start_with(script, json!({"stopOnEntry":early}))
    }
    fn start_with(script: &str, launch: J) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hidl"))
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/dap"))
            .args(["debug", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = sync_channel(32);
        std::thread::spawn(move || {
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 {
                    break;
                }
                let size = header
                    .trim()
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                assert!(size <= (1 << 20));
                let mut empty = String::new();
                reader.read_line(&mut empty).unwrap();
                assert_eq!(empty, "\r\n");
                let mut data = vec![0; size];
                reader.read_exact(&mut data).unwrap();
                if tx.send(serde_json::from_slice(&data).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut c = Self {
            child,
            seq: 0,
            rx,
            events: vec![],
            deadline: Instant::now() + Duration::from_secs(25),
        };
        let caps = c.ok(
            "initialize",
            json!({"adapterID":"hidl","linesStartAt1":true,"columnsStartAt1":true}),
        );
        assert_eq!(caps["supportsDataBreakpoints"], true);
        assert_eq!(caps["supportsStepBack"], true);
        c.event("initialized");
        c.ok("launch", launch);
        c
    }
    fn read(&self) -> J {
        self.rx
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .expect("adapter closed or exceeded deadline")
    }
    fn send(&mut self, cmd: &str, args: J) {
        self.seq += 1;
        let bytes = serde_json::to_vec(
            &json!({"seq":self.seq,"type":"request","command":cmd,"arguments":args}),
        )
        .unwrap();
        let writer = self.child.stdin.as_mut().unwrap();
        write!(writer, "Content-Length: {}\r\n\r\n", bytes.len()).unwrap();
        writer.write_all(&bytes).unwrap();
        writer.flush().unwrap()
    }
    fn response(&mut self, seq: u64) -> J {
        loop {
            let msg = self.read();
            if msg["type"] == "event" {
                self.events.push(msg);
                continue;
            }
            assert_eq!(msg["request_seq"], seq, "{msg}");
            return msg;
        }
    }
    fn ok(&mut self, cmd: &str, args: J) -> J {
        self.send(cmd, args);
        let msg = self.response(self.seq);
        assert_eq!(msg["success"], true, "{cmd}: {msg}");
        msg["body"].clone()
    }
    fn reject(&mut self, cmd: &str, args: J) {
        self.send(cmd, args);
        let msg = self.response(self.seq);
        assert_eq!(msg["success"], false, "{msg}")
    }
    fn event(&mut self, name: &str) -> J {
        loop {
            if let Some(i) = self.events.iter().position(|e| e["event"] == name) {
                return self.events.remove(i)["body"].clone();
            }
            let msg = self.read();
            assert_eq!(msg["type"], "event");
            assert!(
                msg["event"] != "terminated" || name == "terminated",
                "missing {name}, got {:?}",
                self.events
            );
            self.events.push(msg)
        }
    }
    fn stop(&mut self, why: &str) {
        let msg = self.event("stopped");
        assert_eq!(msg["reason"], why, "{msg}");
    }
    fn points(&mut self, name: &str, points: J) {
        let b = self.ok(
            "setBreakpoints",
            json!({"source":{"path":name},"breakpoints":points}),
        );
        assert!(
            b["breakpoints"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["verified"] == true),
            "{b}"
        )
    }
    fn get(&mut self, cmd: &str) -> J {
        self.ok(cmd, json!({"threadId":1}))
    }
    fn eval(&mut self, expr: &str, frame: usize) -> J {
        self.ok("evaluate", json!({"expression":expr,"frameId":frame}))["result"].clone()
    }
    fn vars(&mut self, id: &J) -> Vec<J> {
        self.ok("variables", json!({"variablesReference":id}))["variables"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn locals(&mut self, frame: usize) -> J {
        self.ok("scopes", json!({"frameId":frame}))["scopes"][0]["variablesReference"].clone()
    }
    fn watch(&mut self, id: &J, name: &str) {
        let data = self.ok(
            "dataBreakpointInfo",
            json!({"variablesReference":id,"name":name}),
        );
        let set = self.ok(
            "setDataBreakpoints",
            json!({"breakpoints":[{"dataId":data["dataId"],"accessType":"write"}]}),
        );
        assert_eq!(set["breakpoints"][0]["verified"], true);
    }
    fn finish(&mut self, code: i64) {
        assert_eq!(self.event("exited")["exitCode"], code);
        self.event("terminated");
        self.disconnect();
    }
    fn disconnect(&mut self) {
        self.get("disconnect");
        while self.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < self.deadline);
            std::thread::yield_now()
        }
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn turtle_training_behavior_conditional_break_and_live_parent_frame() {
    let mut c = Client::start("turtle.hor", false);
    c.points(
        "turtle.hor",
        json!([{"line":21,"condition":"view.them.recovering && poke == \"X\""}]),
    );
    c.get("configurationDone");
    c.stop("breakpoint");
    let frames = c.get("stackTrace");
    assert_eq!(frames["totalFrames"], 2);
    assert_eq!(frames["stackFrames"][0]["name"], "Turtle");
    assert_eq!(frames["stackFrames"][0]["line"], 21);
    let locals = c.locals(2);
    let vars = c.vars(&locals);
    assert!(
        vars.iter()
            .any(|v| v["name"] == "poke" && v["value"] == "\"X\""),
        "{vars:?}"
    );
    assert_eq!(c.eval("pressed_for + 2", 2), "11");
    assert_eq!(c.eval("view.distance < 90", 1), "true");
    // A watch may call what changes something, and it changes nothing.
    assert_eq!(c.eval("press(\"B\")", 2), "null");
    c.reject("evaluate", json!({"expression":"pressing = \"B\""}));
    assert_eq!(c.eval("pressing", 2), "\"X\"");
    // UI capabilities block VM checkpoints; the launcher rebuilds the
    // entry instead, so reverse execution still works.
    c.get("stepBack");
    c.stop("step");
    let line = c.get("stackTrace")["stackFrames"][0]["line"].as_u64().unwrap();
    assert!(line < 21, "{line}");
    c.get("continue");
    c.stop("breakpoint");
    c.get("continue");
    c.finish(0);
}
#[test]
fn hit_counts_logging_and_stepping() {
    let mut c = Client::start("state.hor", false);
    c.points(
        "state.hor",
        json!([{"line":9,"logMessage":"iteration {i}"},{"line":9,"hitCondition":"2"}]),
    );
    c.get("configurationDone");
    assert_eq!(c.event("output")["output"], "iteration 0\n");
    assert_eq!(c.event("output")["output"], "iteration 1\n");
    c.stop("breakpoint");
    assert_eq!(c.eval("count", 1), "1");
    c.get("stepIn");
    c.stop("step");
    assert_eq!(c.get("stackTrace")["stackFrames"][0]["name"], "add");
    assert_eq!(c.eval("a + b", 2), "2");
    c.get("next");
    c.stop("step");
    assert_eq!(c.eval("sum", 2), "2");
    c.get("stepOut");
    c.stop("step");
    assert_eq!(c.get("stackTrace")["totalFrames"], 1);
    c.get("continue");
    c.finish(4);
}
#[test]
fn skip_false_condition_and_step_over_call() {
    let mut c = Client::start("state.hor", false);
    c.points("state.hor", json!([{"line":9,"condition":"i == 2"}]));
    c.get("configurationDone");
    c.stop("breakpoint");
    assert_eq!(c.eval("count", 1), "2");
    c.get("next");
    c.stop("step");
    let stack = c.get("stackTrace");
    assert_eq!(stack["stackFrames"][0]["line"], 10);
    assert_eq!(c.eval("count", 1), "3");
    let file = c.ok(
        "source",
        json!({"sourceReference":stack["stackFrames"][0]["source"]["sourceReference"]}),
    );
    assert_eq!(file["content"], include_str!("fixtures/dap/state.hor"));
    c.get("continue");
    c.finish(4);
}
#[test]
fn a_function_of_a_struct_shows_the_struct() {
    let mut c = Client::start("points.hor", false);
    c.points("points.hor", json!([{"line":14}]));
    c.get("configurationDone");
    c.stop("breakpoint");
    c.get("stepIn");
    c.stop("step");
    assert_eq!(c.get("stackTrace")["stackFrames"][0]["name"], "Point.sum");
    assert_eq!(c.eval("this.y + more", 2), "12");
    assert_eq!(c.eval("this.twice()", 2), "6");
    let id = c.locals(2);
    let names: Vec<_> = c.vars(&id).iter().map(|v| v["name"].clone()).collect();
    assert_eq!(names, ["more", "own", "this"]);
    assert_eq!(c.eval("point.sum(1)", 1), "6");
    c.get("continue");
    c.finish(15);
}
#[test]
fn watches_variable_and_field() {
    let mut c = Client::start("state.hor", false);
    c.points("state.hor", json!([{"line":9,"hitCondition":"1"}]));
    c.get("configurationDone");
    c.stop("breakpoint");
    let id = c.locals(1);
    c.watch(&id, "count");
    c.get("continue");
    c.stop("data breakpoint");
    assert_eq!(c.eval("count", 1), "1");
    c.reject("variables", json!({"variablesReference":id}));
    let id = c.locals(1);
    let vars = c.vars(&id);
    let obj = vars.iter().find(|v| v["name"] == "state").unwrap();
    c.watch(&obj["variablesReference"], "hits");
    c.get("continue");
    c.stop("data breakpoint");
    assert_eq!(c.eval("state.hits", 1), "1");
    c.ok("setDataBreakpoints", json!({"breakpoints":[]}));
    c.get("continue");
    c.finish(4);
}
#[test]
fn checked_fault_recovery() {
    let mut c = Client::start("crash.hor", true);
    c.get("configurationDone");
    c.stop("entry");
    c.get("continue");
    c.stop("exception");
    assert_eq!(c.get("exceptionInfo")["exceptionId"], "V001");
    c.reject("hidl/patch", json!({"expression":"false"}));
    assert_eq!(c.eval("n", 1), "2");
    c.ok("hidl/patch", json!({"expression":"n * 3"}));
    c.finish(7);
}
/// An error that a `try` takes stops only for a client that chose it, where it happened, and then goes on in the `try`.
#[test]
fn a_caught_error_stops_if_that_was_chosen() {
    let mut c = Client::start("caught.hor", true);
    c.ok("setExceptionBreakpoints", json!({"filters":["uncaught","caught"]}));
    c.get("configurationDone");
    c.stop("entry");
    c.get("continue");
    c.stop("exception");
    let info = c.get("exceptionInfo");
    assert_eq!((&info["exceptionId"], &info["breakMode"], &info["details"]["line"]), (&json!("V010"), &json!("always"), &json!(2)));
    let frames = c.get("stackTrace");
    assert_eq!((&frames["totalFrames"], &frames["stackFrames"][0]["name"]), (&json!(2), &json!("half")));
    assert_eq!(c.eval("n", 2), "3");
    // Back to the line before and here once more.
    c.get("stepBack");
    c.stop("step");
    c.get("continue");
    c.stop("exception");
    c.get("next");
    c.stop("step");
    let frames = c.get("stackTrace");
    // Behind the line that called, as when the function returns.
    assert_eq!((&frames["totalFrames"], &frames["stackFrames"][0]["line"]), (&json!(1), &json!(8)));
    c.get("continue");
    c.finish(3);

    let mut c = Client::start("caught.hor", true);
    c.get("configurationDone");
    c.stop("entry");
    c.get("continue");
    c.finish(3);
}
/// The program ends as without a debugger, and says why.
#[test]
fn a_fault_nobody_wants_to_stop_at_ends_the_program() {
    let mut c = Client::start("crash.hor", true);
    c.ok("setExceptionBreakpoints", json!({"filters":[]}));
    c.get("configurationDone");
    c.stop("entry");
    c.get("continue");
    let said = loop {
        let body = c.event("output");
        if body["category"] == "stderr" {
            break body["output"].as_str().unwrap().to_owned();
        }
    };
    assert!(said.contains("crash.hor:") && said.contains("  at "), "{said}");
    c.finish(1);
}
#[test]
fn an_infinite_loop_traps_at_the_configured_budget() {
    let mut c = Client::start_with("loop.hor", json!({"stopOnEntry":true,"stepLimit":200000}));
    c.get("configurationDone");
    c.stop("entry");
    c.get("continue");
    c.stop("exception");
    assert_eq!(c.get("exceptionInfo")["exceptionId"], "V006");
    c.reject("hidl/patch", json!({"expression":"1"}));
    c.get("hidl/abandon");
    c.finish(1);
}

#[test]
fn a_running_program_can_be_paused_over_dap() {
    let mut c = Client::start_with("loop.hor", json!({"stopOnEntry":true,"stepLimit":1_000_000_000_000u64}));
    c.get("configurationDone");
    c.stop("entry");
    c.get("continue");
    assert_eq!(c.event("output")["output"], "Loop started\n");
    c.get("pause");
    c.stop("pause");
    c.disconnect();
}
