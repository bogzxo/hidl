use hidl_compiler::{Module, bytecode::compile_debug, resolve};
use hidl_debug::dap::{Pump, State};
use hidl_runtime::{Value, Vm};
use serde_json::{Value as Json, json};
use std::time::Duration;

fn packet(cmd: &str, args: Json) -> Vec<u8> {
    let body = json!({"type":"request","command":cmd,"seq":1,"arguments":args}).to_string();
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

fn run_to_end(p: &mut Pump) {
    for _ in 0..1000 {
        let _ = messages(p.poll(4).unwrap());
        if p.state() != State::Running {
            break;
        }
    }
}

#[test]
fn heatmap_exposes_worker_hits_as_6th_element_preserving_first_5() {
    let src = "thread func work(n: int): int {\n  return n * 2 + 1;\n}\nfunc tick(): int {\n  return 1;\n}\n";
    let program = compile_debug(&resolve(&[Module { path: "main.hor", source: src }])).unwrap();
    let mut vm = Vm::load(program).unwrap();
    vm.enable_counters();
    let work = vm.program().lookup("main.hor", "work").unwrap();
    let tick = vm.program().lookup("main.hor", "tick").unwrap();

    let Value::Task(th) = vm.spawn_task_fn(work, &[Value::Int(10)]).unwrap() else {
        panic!("expected Task");
    };
    let tid = vm.heap().task(th).unwrap().id;
    vm.wait_and_drain_tasks(&[tid], Duration::from_secs(5)).unwrap();
    assert!(
        !vm.worker_line_execution_counts().is_empty(),
        "expected merged worker execution counts"
    );

    let mut pump = Pump::new(vm);
    let _ = req(&mut pump, "initialize", json!({}));
    let _ = req(&mut pump, "configurationDone", json!({}));
    pump.begin(tick, &[]).unwrap();
    run_to_end(&mut pump);

    let body = req(&mut pump, "hidl/heatmap", json!({}));
    let cols = body["columns"].as_array().unwrap();
    assert_eq!(cols.len(), 7);
    assert_eq!(cols[0], "line");
    assert_eq!(cols[1], "total");
    assert_eq!(cols[2], "current");
    assert_eq!(cols[3], "allocations");
    assert_eq!(cols[4], "allocationsCurrent");
    assert_eq!(cols[5], "workerHits");
    assert_eq!(cols[6], "steps");

    let rows = body["files"]["main.hor"].as_array().unwrap();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|r| r.as_array().unwrap().len() == 7));
    assert!(
        rows.iter().any(|r| r[5].as_u64().unwrap_or(0) > 0),
        "expected non-zero workerHits in heatmap: {rows:?}"
    );
    assert!(body["workerLines"]["main.hor"].is_object());
}

#[test]
fn dap_threads_reports_main_vm() {
    let src = "func tick(): int { return 0; }\n";
    let program = compile_debug(&resolve(&[Module { path: "main.hor", source: src }])).unwrap();
    let vm = Vm::load(program).unwrap();
    let mut pump = Pump::new(vm);
    let _ = req(&mut pump, "initialize", json!({}));
    let body = req(&mut pump, "threads", json!({}));
    assert_eq!(body["threads"][0]["name"], "HIDL VM");
}

#[test]
fn function_costs_count_calls_steps_allocations_and_workers() {
    let src = "thread func work(n: int): int {
  return n * 2;
}
func build(n: int): int {
  let items: list<int> = [];
  items.push(n);
  return items.length;
}
func main(): int {
  var total = 0;
  for i in 0..3 {
    total += build(i);
  }
  return total;
}
";
    let program = compile_debug(&resolve(&[Module {
        path: "main.hor",
        source: src,
    }]))
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    let work = vm.program().lookup("main.hor", "work").unwrap();
    let main = vm.program().lookup("main.hor", "main").unwrap();
    vm.set_worker_hit_counting(true);
    for n in 0..2 {
        let Value::Task(task) = vm.spawn_task_fn(work, &[Value::Int(n)]).unwrap() else {
            panic!("expected Task");
        };
        let id = vm.heap().task(task).unwrap().id;
        vm.wait_and_drain_tasks(&[id], Duration::from_secs(5))
            .unwrap();
    }
    let mut pump = Pump::new(vm);
    let _ = req(&mut pump, "initialize", json!({}));
    let _ = req(&mut pump, "configurationDone", json!({}));
    pump.begin(main, &[]).unwrap();
    run_to_end(&mut pump);

    let body = req(&mut pump, "hidl/functionCosts", json!({}));
    let row = |name: &str| {
        body["functions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"].as_str().unwrap().ends_with(name))
            .unwrap_or_else(|| panic!("no row for {name}: {body}"))
            .clone()
    };
    assert_eq!(row("build")["calls"], 3, "{body}");
    assert_eq!(row("build")["line"], 4, "{body}");
    assert!(row("build")["allocations"].as_u64().unwrap() >= 3, "{body}");
    assert!(row("build")["steps"].as_u64().unwrap() > 3, "{body}");
    assert_eq!(row("main")["calls"], 1, "{body}");
    assert_eq!(row("work")["workerCalls"], 2, "{body}");
    let heat = req(&mut pump, "hidl/heatmap", json!({}));
    assert_eq!(heat["functions"], body["functions"]);
}
