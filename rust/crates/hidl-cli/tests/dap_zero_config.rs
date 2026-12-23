//! "Open any .hor file, press F5": `hidl dap` with no input builds the
//! debuggee from the launch request, with breakpoints sent before launch,
//! time travel from step 0, causality queries, heatmaps and fix-and-resume.
use serde_json::{Value as J, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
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
    fn spawn(args: &[&str], cwd: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hidl"))
            .current_dir(cwd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = sync_channel(64);
        std::thread::spawn(move || {
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 {
                    break;
                }
                let size = header
                    .trim()
                    .strip_prefix("Content-Length: ")
                    .unwrap_or_else(|| panic!("corrupt DAP stream: {header:?}"))
                    .parse::<usize>()
                    .unwrap();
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
        Self {
            child,
            seq: 0,
            rx,
            events: vec![],
            deadline: Instant::now() + Duration::from_secs(60),
        }
    }
    fn read(&self) -> J {
        self.rx
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .expect("adapter closed or exceeded deadline")
    }
    fn send(&mut self, cmd: &str, args: J) -> u64 {
        self.seq += 1;
        let bytes = serde_json::to_vec(
            &json!({"seq":self.seq,"type":"request","command":cmd,"arguments":args}),
        )
        .unwrap();
        let writer = self.child.stdin.as_mut().unwrap();
        write!(writer, "Content-Length: {}\r\n\r\n", bytes.len()).unwrap();
        writer.write_all(&bytes).unwrap();
        writer.flush().unwrap();
        self.seq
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
        let seq = self.send(cmd, args);
        let msg = self.response(seq);
        assert_eq!(msg["success"], true, "{cmd}: {msg}");
        msg["body"].clone()
    }
    fn fail(&mut self, cmd: &str, args: J) -> String {
        let seq = self.send(cmd, args);
        let msg = self.response(seq);
        assert_eq!(msg["success"], false, "{cmd}: {msg}");
        msg["message"].as_str().unwrap_or_default().to_owned()
    }
    fn event(&mut self, name: &str) -> J {
        loop {
            if let Some(i) = self.events.iter().position(|e| e["event"] == name) {
                return self.events.remove(i)["body"].clone();
            }
            let msg = self.read();
            assert_eq!(msg["type"], "event", "{msg}");
            assert!(
                msg["event"] != "terminated" || name == "terminated",
                "missing {name}, got {:?}",
                self.events
            );
            self.events.push(msg)
        }
    }
    fn stop(&mut self, why: &str) -> J {
        let msg = self.event("stopped");
        assert_eq!(msg["reason"], why, "{msg}");
        msg
    }
    fn top(&mut self) -> J {
        self.ok("stackTrace", json!({"threadId":1}))["stackFrames"][0].clone()
    }
    fn line(&mut self) -> u64 {
        self.top()["line"].as_u64().unwrap()
    }
    fn eval(&mut self, expr: &str) -> String {
        let frame = self.top()["id"].clone();
        self.ok("evaluate", json!({"expression":expr,"frameId":frame,"context":"repl"}))["result"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    fn finish(&mut self, code: i64) {
        assert_eq!(self.event("exited")["exitCode"], code);
        self.event("terminated");
        self.ok("disconnect", json!({}));
        while self.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < self.deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn outputs(&self) -> Vec<String> {
        self.events
            .iter()
            .filter(|e| e["event"] == "output")
            .map(|e| e["body"]["output"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

/// A fresh folder with a space in its name and no project.hor anywhere
/// above it that matters (the test writes none).
fn scratch(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("hidl dap tests")
        .join(format!("{name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir
}

/// `file:///d%3A/...` with a lowercased drive letter, as some editors send.
fn uri(path: &Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    let text = match text.as_bytes() {
        [d, b':', ..] => format!("/{}%3A{}", (*d as char).to_ascii_lowercase(), &text[2..]),
        _ => text,
    };
    format!("file://{}", text.replace(' ', "%20"))
}

fn start(dir: &Path) -> Client {
    let mut c = Client::spawn(&["dap"], dir);
    let caps = c.ok("initialize", json!({"adapterID":"hidl","linesStartAt1":true}));
    assert_eq!(caps["supportsStepBack"], true);
    assert_eq!(caps["supportsBreakpointLocationsRequest"], true);
    c.event("initialized");
    c
}

const CALC: &str = "func add(a: int, b: int): int {
    let sum = a + b;
    sum
}
func main(): int {
    var total = 0;
    // a comment: breakpoints here move to the loop
    for (i in 0..5) {
        total = add(total, i);
    }
    let fin = total * 2;
    fin
}
";

#[test]
fn prelaunch_breakpoints_launch_standalone_step_reverse_evaluate_set_variable() {
    let dir = scratch("calc", &[("calc.hor", CALC)]);
    let file = dir.join("calc.hor");
    let mut c = start(&dir);
    // Breakpoints and configurationDone before launch are buffered.
    let early = c.ok(
        "setBreakpoints",
        json!({"source":{"path":file.display().to_string()},"breakpoints":[{"line":7}]}),
    );
    let id = early["breakpoints"][0]["id"].clone();
    assert_eq!(early["breakpoints"][0]["verified"], false);
    c.ok("configurationDone", json!({}));
    c.ok("launch", json!({"program":uri(&file)}));
    let changed = c.event("breakpoint");
    assert_eq!(changed["breakpoint"]["id"], id, "{changed}");
    assert_eq!(changed["breakpoint"]["verified"], true, "{changed}");
    assert_eq!(changed["breakpoint"]["line"], 8, "comment line snaps to the loop");
    let hit = c.stop("breakpoint");
    assert_eq!(hit["hitBreakpointIds"][0], id);
    let top = c.top();
    assert_eq!(top["line"], 8);
    let path = top["source"]["path"].as_str().unwrap().to_owned();
    assert!(Path::new(&path).is_absolute(), "{path}");
    assert!(path.ends_with("calc.hor"), "{path}");
    let locations = c.ok(
        "breakpointLocations",
        json!({"source":{"path":path},"line":5,"endLine":8}),
    );
    let lines: Vec<u64> = locations["breakpoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["line"].as_u64().unwrap())
        .collect();
    assert!(lines.contains(&6) && lines.contains(&8) && !lines.contains(&7), "{lines:?}");

    c.ok("next", json!({"threadId":1}));
    c.stop("step");
    assert_eq!(c.line(), 9);
    assert_eq!(c.eval("total"), "0");
    c.ok("next", json!({"threadId":1}));
    // The loop head (line 8) runs again and still has its breakpoint.
    let stopped = c.event("stopped");
    assert!(stopped["reason"] == "step" || stopped["reason"] == "breakpoint", "{stopped}");
    let after = c.line();
    assert_eq!(after, 8, "next from the body goes back to the loop head");
    c.ok("stepBack", json!({"threadId":1}));
    c.stop("step");
    assert_eq!(c.line(), 9, "stepBack lands on the previous source line");
    assert_eq!(c.eval("total"), "0");

    // Run to the end of the loop, then reverse-continue to its last hit.
    c.ok(
        "setBreakpoints",
        json!({"source":{"path":path},"breakpoints":[{"line":8},{"line":11}]}),
    );
    c.ok("continue", json!({"threadId":1}));
    c.stop("breakpoint");
    let mut guard = 0;
    while c.line() != 11 {
        c.ok("continue", json!({"threadId":1}));
        c.stop("breakpoint");
        guard += 1;
        assert!(guard < 20);
    }
    assert_eq!(c.eval("total"), "10");
    assert_eq!(c.eval("total * 2 + 1"), "21");
    c.ok("reverseContinue", json!({"threadId":1}));
    c.stop("breakpoint");
    assert_eq!(c.line(), 8);
    assert_eq!(c.eval("total"), "10", "the loop's exit check");

    // Hover evaluation on a rewound frame does not disturb history.
    let frame = c.top()["id"].clone();
    let hover = c.ok("evaluate", json!({"expression":"total","frameId":frame,"context":"hover"}));
    assert_eq!(hover["result"], "10");
    c.ok("setBreakpoints", json!({"source":{"path":path},"breakpoints":[{"line":12}]}));
    c.ok("continue", json!({"threadId":1}));
    c.stop("breakpoint");
    assert_eq!(c.line(), 12);
    assert_eq!(c.eval("fin"), "20");
    let frame = c.top()["id"].clone();
    let scopes = c.ok("scopes", json!({"frameId":frame}));
    let locals = scopes["scopes"][0]["variablesReference"].clone();
    let set = c.ok(
        "setVariable",
        json!({"variablesReference":locals,"name":"fin","value":"total * 4 + 2"}),
    );
    assert_eq!(set["value"], "42");
    assert_eq!(c.eval("fin"), "42", "setVariable is visible to evaluate");
    let refused = c.fail("stepBack", json!({"threadId":1}));
    assert!(refused.contains("setVariable"), "{refused}");
    c.ok("continue", json!({"threadId":1}));
    c.finish(42);
}

const CRASH: &str = "func main(): int {
    var acc = 0;
    for (i in 0..10) {
        acc = acc + 100 / (5 - i);
    }
    acc
}
";

#[test]
fn a_breakpoint_on_a_function_waits_for_the_program() {
    let dir = scratch("function", &[("main.hor", "func half(n: int): int {\n    let m = n * 3;\n    return m / 6;\n}\nfunc main(): int {\n    return half(8);\n}\n")]);
    let mut c = start(&dir);
    let set = c.ok("setFunctionBreakpoints", json!({"breakpoints":[{"name":"half"}]}));
    assert_eq!(set["breakpoints"][0]["verified"], false);
    c.ok("launch", json!({"program":dir.join("main.hor")}));
    let bound = c.event("breakpoint")["breakpoint"].clone();
    assert_eq!((&bound["id"], &bound["verified"], &bound["line"]), (&set["breakpoints"][0]["id"], &json!(true), &json!(2)));
    c.ok("configurationDone", json!({}));
    let stop = c.stop("breakpoint");
    assert_eq!(stop["hitBreakpointIds"][0], bound["id"]);
    assert_eq!((c.line(), c.eval("n")), (2, "8".to_owned()));
    c.ok("continue", json!({"threadId":1}));
    c.finish(4);
}

#[test]
fn fault_trap_exception_info_jump_and_fix_and_resume() {
    let dir = scratch("crash", &[("crash.hor", CRASH)]);
    let file = dir.join("crash.hor");
    let mut c = start(&dir);
    c.ok("launch", json!({"program":file.display().to_string()}));
    c.ok("configurationDone", json!({}));
    let stop = c.stop("exception");
    assert_eq!(stop["exceptionId"], "V001");
    assert_eq!(stop["line"], 4);
    let fault_step = stop["step"].as_u64().unwrap();
    let info = c.ok("exceptionInfo", json!({"threadId":1}));
    assert_eq!(info["exceptionId"], "V001");
    let message = info["details"]["message"].as_str().unwrap();
    assert!(message.starts_with("Division by zero"), "{message}");
    assert_eq!(info["details"]["line"], 4);
    assert!(info["details"]["column"].as_u64().unwrap() > 1);
    assert_eq!(c.eval("i"), "5");
    assert_eq!(c.eval("acc"), "228", "20 + 25 + 33 + 50 + 100");

    // The timeline covers every step up to the fault.
    let t = c.ok("hidl/timeline", json!({}));
    assert_eq!(t["unit"], "step");
    assert_eq!(t["steps"]["fault"], fault_step);
    assert_eq!(t["totalSteps"], fault_step);
    assert!(t["marks"].as_array().unwrap().iter().any(|m| m["kind"] == "fault"), "{t}");
    let lines = t["steps"]["lines"].as_array().unwrap();
    assert_eq!(lines.len() as u64, fault_step);
    assert_eq!(lines.last().unwrap(), 4);

    // Jump back into history and look around.
    let jumped = c.ok("hidl/jumpTo", json!({"step": fault_step / 2}));
    assert_eq!(jumped["pending"], false);
    c.stop("goto");
    let earlier: i64 = c.eval("i").parse().unwrap();
    assert!(earlier < 5, "{earlier}");
    // And forward again to the fault, which re-traps.
    c.ok("continue", json!({"threadId":1}));
    c.stop("exception");

    // A broken fix keeps the session.
    let broken = c.fail("hidl/patch", json!({"source":"func main(): int { let x = ; }"}));
    assert!(broken.contains("crash.hor:1:"), "{broken}");
    // Fix & Resume: recompile with the edit and re-run without restarting.
    let fixed = CRASH.replace("(5 - i)", "(11 - i)");
    let body = c.ok("hidl/patch", json!({"source":fixed}));
    assert_eq!(body["recompiled"], true);
    c.event("continued");
    c.finish(200);
}

const HEALTH: &str = "var health = 100;
func hit(d: int) {
    health = health - d;
}
func main(): int {
    hit(10);
    hit(25);
    hit(25);
    let x = health;
    x
}
";

#[test]
fn last_write_causality_conditions_and_logpoints() {
    let dir = scratch("health", &[("health.hor", HEALTH)]);
    let file = dir.join("health.hor");
    let mut c = start(&dir);
    c.ok("launch", json!({"program":file.display().to_string()}));
    let path = file.display().to_string();
    let b = c.ok(
        "setBreakpoints",
        json!({"source":{"path":path},"breakpoints":[
            {"line":6,"logMessage":"start {health} {health - 1}"},
            {"line":3,"condition":"d > 20"},
            {"line":3,"hitCondition":">=99"},
            {"line":3,"hitCondition":"bogus"}
        ]}),
    );
    assert_eq!(b["breakpoints"][3]["verified"], false);
    assert!(b["breakpoints"][3]["message"].as_str().unwrap().contains("hit condition"));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    assert!(c.outputs().contains(&"start 100 99\n".to_owned()), "{:?}", c.outputs());
    assert_eq!(c.eval("d"), "25");
    assert_eq!(c.eval("health"), "90");
    c.ok("continue", json!({"threadId":1}));
    c.stop("breakpoint");
    assert_eq!(c.eval("health"), "65");
    c.ok(
        "setBreakpoints",
        json!({"source":{"path":path},"breakpoints":[{"line":9}]}),
    );
    c.ok("continue", json!({"threadId":1}));
    c.stop("breakpoint");
    assert_eq!(c.line(), 9);

    // Why is health 40?
    let why = c.ok("hidl/lastWrite", json!({"name":"health"}));
    assert_eq!(why["found"], true, "{why}");
    assert_eq!(why["line"], 3);
    assert_eq!(why["old"], "65");
    assert_eq!(why["new"], "40");
    assert!(why["statement"].as_str().unwrap().contains("health = health - d"));
    // Asking did not move the debugger.
    assert_eq!(c.line(), 9);
    assert_eq!(c.eval("health"), "40");
    let provenance = c.ok("hidl/provenance", json!({"name":"health","jump":true}));
    assert_eq!(provenance["jumped"], true);
    c.stop("goto");
    assert_eq!(c.line(), 3);
    assert_eq!(c.eval("health"), "65", "stopped before the write");
    assert_eq!(c.eval("d"), "25");
    let inline = c.ok("hidl/inlineValues", json!({}));
    let values = inline["values"].as_array().unwrap();
    assert!(
        values.iter().any(|v| v["name"] == "d" && v["value"] == "25"),
        "{inline}"
    );
    assert!(
        values.iter().any(|v| v["name"] == "health" && v["line"] == 1),
        "{inline}"
    );
    let none = c.ok("hidl/lastWrite", json!({"name":"d"}));
    assert_eq!(none["found"], true, "parameters are written on entry: {none}");
    c.ok("continue", json!({"threadId":1}));
    c.stop("breakpoint");
    c.ok("continue", json!({"threadId":1}));
    c.finish(40);
}

const BRANCHES: &str = "func main(): int {
    var n = 0;
    for (i in 0..3) {
        if (i == 1) {
            n += 10;
        } else {
            n += 1;
        }
    }
    n
}
";

fn row(map: &J, file: &str, line: u64) -> Option<Vec<u64>> {
    let (_, rows) = map.as_object()?.iter().find(|(k, _)| k.ends_with(file))?;
    rows.as_array()?
        .iter()
        .find(|r| r[0] == line)
        .map(|r| r.as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect())
}

#[test]
fn heatmap_counts_lines_across_loops_branches_and_rewinds() {
    let dir = scratch("heat", &[("heat.hor", BRANCHES)]);
    let file = dir.join("heat.hor");
    let mut c = start(&dir);
    c.ok(
        "launch",
        json!({"program":file.display().to_string(),"keepAliveOnExit":true,"heatmapOnStop":true}),
    );
    c.ok("configurationDone", json!({}));
    // keepAliveOnExit: the end of a run is a pause on its last statement.
    let done = c.stop("completed");
    assert_eq!(done["exitCode"], 12);
    assert!(done["hidl"]["heatmap"].is_object(), "{done}");
    assert!(c.outputs().iter().any(|o| o.contains("main returned 12")), "{:?}", c.outputs());
    assert_eq!(c.line(), 10);
    let heat = c.ok("hidl/heatmap", json!({}));
    let files = &heat["files"];
    assert_eq!(row(files, "heat.hor", 4).unwrap()[1], 3, "condition runs every iteration: {heat}");
    assert_eq!(row(files, "heat.hor", 5).unwrap()[1], 1, "then-branch once: {heat}");
    assert_eq!(row(files, "heat.hor", 7).unwrap()[1], 2, "else-branch twice: {heat}");
    assert_eq!(row(files, "heat.hor", 2).unwrap()[1], 1);
    assert!(row(files, "heat.hor", 6).is_none(), "`}} else {{` has no code");
    // Everything has run by the last statement.
    assert_eq!(row(files, "heat.hor", 7).unwrap()[2], 2);

    // Rewind to the middle of the loop: totals stay, "up to now" drops.
    let t = c.ok("hidl/timeline", json!({}));
    let lines = t["steps"]["lines"].as_array().unwrap().clone();
    let then_step = lines.iter().position(|l| l == 5).unwrap() as u64 + 1;
    c.ok("hidl/jumpToTick", json!({"tick": then_step}));
    c.stop("goto");
    assert_eq!(c.line(), 5);
    assert_eq!(c.eval("i"), "1");
    let heat = c.ok("hidl/heatmap", json!({"path":file.display().to_string()}));
    let r7 = row(&heat["files"], "heat.hor", 7).unwrap();
    assert_eq!((r7[1], r7[2]), (2, 1), "else ran once before i == 1: {heat}");
    let r5 = row(&heat["files"], "heat.hor", 5).unwrap();
    assert_eq!((r5[1], r5[2]), (1, 1), "the current line counts as entered: {heat}");
    let hits = c.ok("hidl/heatmap", json!({"format":"lineHits"}));
    let (_, lines) = hits["lineHits"].as_object().unwrap().iter().next().unwrap();
    assert_eq!(lines["7"], 2);

    // Continue to the end, pause there again, then end the session.
    c.ok("continue", json!({"threadId":1}));
    c.finish(12);
}

#[test]
fn compile_errors_fail_launch_with_line_and_column_and_unsaved_source_runs() {
    let dir = scratch("broken", &[("broken.hor", "func main(): int {\n    let x = ;\n    x\n}\n")]);
    let mut c = start(&dir);
    let message = c.fail("launch", json!({"program":dir.join("broken.hor").display().to_string()}));
    assert!(message.contains("broken.hor:2:"), "{message}");
    assert!(message.contains('^'), "snippet with a caret: {message}");
    // The session survives: launch an unsaved scratch buffer instead.
    c.ok(
        "launch",
        json!({"program":dir.join("scratch.hor").display().to_string(),"source":"func main(): int => 6 * 7;"}),
    );
    c.ok("configurationDone", json!({}));
    c.finish(42);
    let mut c = start(&dir);
    let message = c.fail("launch", json!({"program":dir.join("missing.hor").display().to_string()}));
    assert!(message.contains("missing.hor"), "{message}");
    let message = c.fail("launch", json!({"program":dir.display().to_string()}));
    assert!(message.contains("project.hor"), "{message}");
    c.ok("disconnect", json!({}));
}

#[test]
fn extension_style_command_line_with_dap_flag() {
    let dir = scratch("flags", &[("go.hor", "func main(): int {\n    let a = 2;\n    a + 1\n}\n")]);
    let file = dir.join("go.hor");
    let mut c = Client::spawn(
        &["debug", "--dap", &file.display().to_string(), "--time-travel"],
        &dir,
    );
    c.ok("initialize", json!({"adapterID":"hidl"}));
    c.event("initialized");
    c.ok("launch", json!({"program":file.display().to_string(),"stopOnEntry":true}));
    c.ok("configurationDone", json!({}));
    c.stop("entry");
    c.ok("next", json!({"threadId":1}));
    c.stop("step");
    c.ok("stepBack", json!({"threadId":1}));
    c.stop("step");
    c.ok("continue", json!({"threadId":1}));
    c.finish(3);
}

#[test]
fn a_parallel_loop_shows_its_item() {
    let text = "func main(): int {
    let out = Buffer<int>(4);
    par for x in 0..4 {
        let twice = x * 2;
        out[x] = twice + 1;
    }
    return out[3];
}
";
    let dir = scratch("parallel", &[("main.hor", text)]);
    let mut c = start(&dir);
    c.ok("launch", json!({"program":dir.join("main.hor")}));
    let set = c.ok("setBreakpoints", json!({"source":{"path":dir.join("main.hor")},"breakpoints":[{"line":5}]}));
    assert_eq!(set["breakpoints"][0]["verified"], true, "{set}");
    c.ok("configurationDone", json!({}));
    for x in 0..4 {
        c.stop("breakpoint");
        assert_eq!((c.eval("twice"), c.eval("x")), ((x * 2).to_string(), x.to_string()));
        c.ok("continue", json!({"threadId":1}));
    }
    c.finish(7);
}
