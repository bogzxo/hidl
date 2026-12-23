//! `list` methods on values typed only at run time, iteration over frozen data
//! and the lists `thread func` work returns.

use hidl_compiler::{Module, Profile, compile_report, types::TypingMode};
use hidl_runtime::{Trap, Value, Vm};
use std::time::{Duration, Instant};

/// Resumes `main` each time the `thread func` task it awaits has finished.
fn drive(vm: &mut Vm, mut result: Result<Value, Trap>) -> Result<Value, Trap> {
    let start = Instant::now();
    let mut since = start;
    while let Err(Trap::Suspended(waiter)) = result {
        assert!(vm.awaits_task(waiter), "only tasks suspend these scripts");
        assert!(start.elapsed() < Duration::from_secs(20), "task never finished");
        result = match vm.poll_task_waiter_unhosted(waiter, &mut since)? {
            Some(resumed) => resumed,
            None => {
                std::thread::sleep(Duration::from_micros(200));
                Err(Trap::Suspended(waiter))
            }
        };
    }
    result
}

/// Runs `main` under loose and checked typing, which must agree.
fn run(source: &str) -> Result<Value, String> {
    let loose = run_mode(source, TypingMode::Loose);
    let checked = run_mode(source, TypingMode::Checked);
    assert_eq!(loose, checked, "loose and checked typing disagree");
    checked
}

fn run_mode(source: &str, mode: TypingMode) -> Result<Value, String> {
    let output = compile_report(
        &[Module {
            path: "main.hor",
            source,
        }],
        Profile::Release,
        mode,
    );
    let program = output
        .program
        .ok_or_else(|| format!("{:?}", output.diagnostics))?;
    let main = program.lookup("main.hor", "main").ok_or("no main")?;
    let mut vm = Vm::load(program).map_err(|e| e.to_string())?;
    let result = vm.call(main, &[]);
    let result = drive(&mut vm, result);
    if let Some(fault) = vm.fault() {
        return Err(fault.reason.code().to_string());
    }
    result.map_err(|trap| trap.to_string())
}

#[test]
fn a_list_of_vectors_takes_push_pop_and_remove() {
    let source = "func main(): int {
    var p: list<vec2> = [];
    p.push(vec2(1, 2));
    p.push(vec2(3, 4));
    p.push(vec2(5, 6));
    let first = p.remove(0);
    let last = p.pop();
    (first.x as int) * 100 + (last.x as int) * 10 + p.len()
}
";
    assert_eq!(run(source), Ok(Value::Int(151)));
}

#[test]
fn remove_past_the_end_faults_as_out_of_bounds() {
    for index in ["3", "-1"] {
        let source = format!(
            "func main(): int {{\n    var p: dynamic = [1, 2, 3];\n    p.remove({index});\n    0\n}}\n"
        );
        assert_eq!(run(&source), Err("V003".to_string()), "{index}");
    }
}

#[test]
fn a_thread_func_builds_and_returns_vector_lists() {
    let source = "thread func points(): list<ivec2> {
    var p: list<ivec2> = [];
    p.push(ivec2(5, 6));
    p
}
func main(): int {
    let r = await points();
    let a = r[0];
    r.len() * 100 + (a.x as int) * 10 + (a.y as int)
}
";
    assert_eq!(run(source), Ok(Value::Int(156)));
}

#[test]
fn awaited_vector_lists_have_len_and_indexing() {
    // The shape of the sample games: a fallback list when the task is late.
    let source = "thread func points(): list<vec2> {
    var p: list<vec2> = [];
    p.push(vec2(1, 2));
    p.push(vec2(3, 4));
    p
}
func main(): int {
    let path = try await points() within 600fr else [];
    var seen = 0;
    for point in path { seen += 1; }
    let first = path[0];
    path.len() * 100 + seen * 10 + (first.y as int)
}
";
    assert_eq!(run(source), Ok(Value::Int(222)));
}

#[test]
fn ivec2_lanes_are_whole_numbers_that_can_index_a_list() {
    let source = "thread func neighbour(grid: frozen list<int>): int {
    let dirs: list<ivec2> = [ivec2(1, 0), ivec2(0, 1)];
    var total = 0;
    for d in dirs {
        let next = d.y * 2 + d.x;
        total += grid[next] as int;
    }
    total
}
func main(): int {
    let grid: frozen list<int> = [1, 20, 300, 4000];
    await neighbour(grid)
}
";
    assert_eq!(run(source), Ok(Value::Int(320)));
}

#[test]
fn for_walks_frozen_lists_on_the_vm_and_in_workers() {
    let source = "thread func sum(xs: frozen list<int>): int {
    var total = 0;
    for x in xs { total += x as int; }
    total
}
func main(): int {
    let xs: frozen list<int> = [5, 6, 7];
    var here = 0;
    for i, x in xs { here += (i as int) * (x as int); }
    here * 100 + (await sum(xs))
}
";
    assert_eq!(run(source), Ok(Value::Int(2018)));
}

#[cfg(feature = "bindings")]
#[test]
fn workers_get_the_stateless_effects_of_the_host() {
    let source = "thread func worker(): int {
    double(21) as int
}
func main(): int {
    let here = double(1) as int;
    here * 100 + (await worker())
}
";
    let input = Module {
        path: "main.hor",
        source,
    };
    let resolved = hidl_compiler::resolve_with_effects(&[input], &["double"]);
    let program = hidl_compiler::compile_resolved(&resolved, Profile::Release).unwrap();
    let main = program.lookup("main.hor", "main").unwrap();
    let mut vm = Vm::load(program).unwrap();
    vm.bindings
        .install_stateless_effect("double", &[("value", "int")], "int", |_, _, args| {
            match args {
                [Value::Int(value)] => Ok(Value::Int(value * 2)),
                _ => Ok(Value::Null),
            }
        })
        .unwrap();
    let result = vm.call(main, &[]);
    assert_eq!(drive(&mut vm, result), Ok(Value::Int(242)), "{:?}", vm.fault());
}

/// A worker gets a value of its own of whatever type its parameter declares. A
/// struct that says what to make is how a first game asks for a piece of its
/// world.
#[test]
fn a_worker_takes_values_of_every_declared_type() {
    let source = r#"struct Spec { width: int = 16, seeds: list<int> = [] }
struct Piece { heights: Buffer<int>, spec: Spec }
thread func piece(spec: Spec): Piece {
    var heights: Buffer<int> = Buffer<int>(spec.width);
    par for x in 0..spec.width { heights[x] = x * spec.width + spec.seeds[0]; }
    Piece { heights: heights, spec: spec }
}
thread func named(m: map<text, int>): int => m["a"];
thread func pair(p: (int, text)): int => p[0];
thread func open(spec: dynamic): int => spec.width;
func main(): int {
    let made = await piece(Spec { width: 8, seeds: [5] });
    let m: map<text, int> = { "a": 100 };
    let from_map = await named(m);
    let from_pair = await pair((10000, "b"));
    let from_open = await open(Spec { width: 2 });
    made.heights[3] + made.spec.width + from_map + from_pair + from_open
}
"#;
    assert_eq!(run(source), Ok(Value::Int(29 + 8 + 100 + 10000 + 2)));
}
