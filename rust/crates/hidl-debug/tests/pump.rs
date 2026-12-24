use hidl_compiler::{Module, bytecode::compile_debug, resolve};
use hidl_debug::dap::{Pump, State};
use hidl_runtime::{Trap, Value, Vm};
use serde_json::{Value as Json, json};

fn make() -> Pump {
    let source = "var result=0;\nfunc frame(tick:int) {\n let amount=tick+1;\n result+=amount;\n return result;\n}";
    let p = compile_debug(&resolve(&[Module {
        path: "tick.hor",
        source,
    }]))
    .unwrap();
    Pump::new(Vm::load(p).unwrap())
}
fn packet(cmd: &str, args: Json) -> Vec<u8> {
    let body = json!({"type":"request","command":cmd,"seq":5,"arguments":args}).to_string();
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}
fn messages(buf: Vec<u8>) -> Vec<Json> {
    let mut s = std::str::from_utf8(&buf).unwrap();
    let mut out = vec![];
    while !s.is_empty() {
        let (header, rest) = s.split_once("\r\n\r\n").unwrap();
        let n = header
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse()
            .unwrap();
        out.push(serde_json::from_str(&rest[..n]).unwrap());
        s = &rest[n..];
    }
    out
}
fn req(p: &mut Pump, cmd: &str, args: Json) -> Json {
    let rows = messages(p.receive(&packet(cmd, args)).unwrap());
    assert_eq!(rows[0]["success"], true, "{rows:?}");
    rows[0]["body"].clone()
}
fn run(p: &mut Pump) -> Vec<Json> {
    for _ in 0..1000 {
        let rows = messages(p.poll(1).unwrap());
        if p.state() != State::Running || !rows.is_empty() {
            return rows;
        }
    }
    panic!("pump did not yield");
}
#[test]
fn repeated_entries_keep_breakpoints_and_globals_and_expire_references() {
    let mut p = make();
    let f = p.vm().program().lookup("tick.hor", "frame").unwrap();
    assert_eq!(p.begin(f, &[]), Err(Trap::Busy));
    req(&mut p, "initialize", json!({}));
    req(&mut p, "attach", json!({}));
    let bp = req(
        &mut p,
        "setBreakpoints",
        json!({"source":{"path":"tick.hor"},"breakpoints":[{"line":4,"condition":"tick >= 2","hitCondition":"2"}]}),
    );
    assert_eq!(bp["breakpoints"][0]["verified"], true);
    req(&mut p, "configurationDone", json!({}));
    let mut stale = Json::Null;
    for (tick, result) in [(1, 2), (2, 5), (3, 9)] {
        assert_eq!(p.state(), State::Idle);
        assert_eq!(p.vm().steps(), 0);
        p.begin(f, &[Value::Int(tick)]).unwrap();
        assert_eq!(p.begin(f, &[]), Err(Trap::Busy));
        let rows = run(&mut p);
        if tick == 2 {
            assert_eq!(rows[0]["body"]["reason"], "breakpoint");
            assert_eq!(p.state(), State::Stopped);
            assert!(p.heap_mut().is_err());
            let steps = p.vm().steps();
            assert!(p.poll(200).unwrap().is_empty());
            assert_eq!(p.vm().steps(), steps);
            let scopes = req(&mut p, "scopes", json!({"frameId":1}));
            stale = scopes["scopes"][0]["variablesReference"].clone();
            assert_eq!(
                req(
                    &mut p,
                    "evaluate",
                    json!({"expression":"amount + tick","frameId":1})
                )["result"],
                "5"
            );
            req(&mut p, "next", json!({}));
            assert_eq!(run(&mut p)[0]["body"]["reason"], "step");
            req(&mut p, "continue", json!({}));
            assert!(run(&mut p).is_empty());
        } else {
            assert!(rows.is_empty());
        }
        assert_eq!(p.state(), State::Returned);
        assert_eq!(p.result(), Some(&Value::Int(result)));
        p.finish_tick().unwrap();
        assert!(p.result().is_none());
        if tick == 2 {
            req(
                &mut p,
                "setBreakpoints",
                json!({"source":{"path":"tick.hor"},"breakpoints":[]}),
            );
        }
    }
    p.begin(f, &[Value::Int(4)]).unwrap();
    req(&mut p, "pause", json!({}));
    assert_eq!(
        messages(
            p.receive(&packet("variables", json!({"variablesReference":stale})))
                .unwrap()
        )[0]["success"],
        false
    );
    req(&mut p, "disconnect", json!({}));
    assert_eq!(p.state(), State::Ended);
    assert!(p.poll(1).unwrap().is_empty());
}

#[test]
fn rejects_trailing_packet_and_yields_on_stop_at_entry() {
    let mut p = make();
    let packet = packet("configurationDone", json!({}));
    assert!(p.receive(&[packet.clone(), packet].concat()).is_err());
    assert_eq!(p.state(), State::Configuring);
    req(&mut p, "launch", json!({"stopOnEntry":true}));
    req(&mut p, "configurationDone", json!({}));
    let f = p.vm().program().lookup("tick.hor", "frame").unwrap();
    p.begin(f, &[Value::Int(1)]).unwrap();
    assert_eq!(run(&mut p)[0]["body"]["reason"], "entry");
    req(&mut p, "terminate", json!({}));
    assert_eq!(p.state(), State::Ended);
}

#[test]
fn host_can_select_a_live_closure_with_mutable_captures() {
    let source = "func make(){var count=0;()=>{count+=1; return count;}}";
    let p = compile_debug(&resolve(&[Module {
        path: "factory.hor",
        source,
    }]))
    .unwrap();
    let entry = p.lookup("factory.hor", "make").unwrap();
    let mut vm = Vm::load(p).unwrap();
    let Value::Closure(h) = vm.call(entry, &[]).unwrap() else {
        panic!()
    };
    let _root = vm.heap_mut().root(h).unwrap();
    let mut p = Pump::new(vm);
    req(&mut p, "configurationDone", json!({}));
    for n in 1..=4 {
        p.begin_closure(h, &[]).unwrap();
        assert!(run(&mut p).is_empty());
        assert_eq!(p.result(), Some(&Value::Int(n)));
        p.finish_tick().unwrap();
    }
}

#[test]
fn a_function_with_default_values_is_one_function_in_a_debugger() {
    let source = "var asked = 0;\nfunc more(): int {\n asked += 1; asked\n}\nfunc hurt(by: int, twice: int = more()): int => by + twice;\nfunc frame(tick: int): int {\n let all = hurt(tick);\n all\n}";
    let p = compile_debug(&resolve(&[Module {
        path: "tick.hor",
        source,
    }]))
    .unwrap();
    let mut p = Pump::new(Vm::load(p).unwrap());
    let f = p.vm().program().lookup("tick.hor", "frame").unwrap();
    req(&mut p, "initialize", json!({}));
    req(&mut p, "attach", json!({}));
    let lines = json!([{"line":3}, {"line":5}, {"line":8}]);
    let set = req(
        &mut p,
        "setBreakpoints",
        json!({"source":{"path":"tick.hor"},"breakpoints":lines}),
    );
    assert!(
        set["breakpoints"]
            .as_array()
            .unwrap()
            .iter()
            .all(|bp| bp["verified"] == true),
        "{set}"
    );
    req(&mut p, "configurationDone", json!({}));
    run(&mut p);
    p.begin(f, &[Value::Int(7)]).unwrap();
    let mut seen = vec![];
    for _ in 0..3 {
        run(&mut p);
        assert_eq!(p.state(), State::Stopped);
        let stack = req(&mut p, "stackTrace", json!({"threadId":1}));
        let frames = stack["stackFrames"].as_array().unwrap();
        assert_eq!(stack["totalFrames"], frames.len());
        let names: Vec<String> = frames
            .iter()
            .map(|f| format!("{}:{}", f["name"].as_str().unwrap(), f["line"]))
            .collect();
        seen.push(names.join(" "));
        req(&mut p, "continue", json!({"threadId":1}));
    }
    // The value is worked out in the function, and the line of the function counts once.
    assert_eq!(seen, ["more:3 hurt:5 frame:7", "hurt:5 frame:7", "frame:8"]);
}

/// The ways of a `?.` or a `?:` meet again on the line, and that is no second run of it. Each turn of a loop is one.
#[test]
fn a_line_counts_once_however_it_goes_through() {
    let source = "class Unit { public: var x: int = 1; var next: Unit? = null; }
var log: int = 0;
func look(n: int): int {
    let unit: Unit? = n > 0 ? Unit() : null;
    let near = (unit?.next?.x ?? unit?.x ?? 0) + (unit == null ? 1 : 2);
    near
}
func turns(n: int): int {
    for i in 0..n { if i % 2 == 0 { log += 1; } else { log += look(0); } }
    log
}";
    let compiled = compile_debug(&resolve(&[Module {
        path: "tick.hor",
        source,
    }]))
    .unwrap();
    for (function, n, line, stops) in [
        ("look", 0, 4, 1),
        ("look", 0, 5, 1),
        ("look", 1, 5, 1),
        ("turns", 4, 5, 2),
        ("turns", 4, 9, 5),
    ] {
        let mut p = Pump::new(Vm::load(compiled.clone()).unwrap());
        let f = p.vm().program().lookup("tick.hor", function).unwrap();
        req(&mut p, "initialize", json!({}));
        req(&mut p, "attach", json!({}));
        let points = json!({"source":{"path":"tick.hor"},"breakpoints":[{"line":line}]});
        req(&mut p, "setBreakpoints", points);
        req(&mut p, "configurationDone", json!({}));
        p.begin(f, &[Value::Int(n)]).unwrap();
        let mut seen = 0;
        while run(&mut p)
            .iter()
            .any(|row| row["body"]["reason"] == "breakpoint")
        {
            seen += 1;
            req(&mut p, "continue", json!({}));
        }
        assert_eq!(seen, stops, "{function}({n}), line {line}");
    }
}
