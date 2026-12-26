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
    hidl_std::install(&mut vm, hidl_std::Capabilities::default()).unwrap();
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
    (first.x as int) * 100 + (last.x as int) * 10 + p.length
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
    r.length * 100 + (a.x as int) * 10 + (a.y as int)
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
    path.length * 100 + seen * 10 + (first.y as int)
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
    for x in 0..spec.width { heights[x] = x * spec.width + spec.seeds[0]; }
    Piece { heights: heights, spec: spec }
}
thread func named(m: map<text, int>): int => m["a"] ?? 0;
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

/// A list whose type isn't written down takes a function by its name, as it takes `x => up(x)`.
#[test]
fn every_list_takes_a_function_by_its_name() {
    for list in ["xs", "[1, 2, 3]", "xs[..]", "xs.filter(all)", "xs.map(same)", "core.list.reverse(xs)", "holder().items"] {
        let source = format!(
            "struct Holder {{ items: list<int> }}
func holder(): Holder => Holder {{ items: [1, 2, 3] }};
func up(x: int): int => x + 1;
func same(x: int): int => x;
func all(x: int): bool => x > 0;
func through(step: func(int): int): int {{
    let xs = [1, 2, 3];
    let ys = {list}.map(step);
    ys[0] + ys[1] + ys[2]
}}
func main(): int {{
    let xs = [1, 2, 3];
    let ys = {list}.map(up);
    let zs = {list}.sort_by(up);
    var sum = ys[0] + ys[1] + ys[2] + zs[0] * 100 + through(up) * 1000;
    if {list}.all(all) && {list}.any(all) && {list}.find(all) != null {{ sum += 100000; }}
    sum
}}
"
        );
        assert_eq!(run(&source), Ok(Value::Int(109_109)), "{list}");
    }
}

/// `xs[1..]` holds what `xs` holds, so the items of it are known as well.
#[test]
fn a_part_of_a_list_holds_what_the_list_holds() {
    let source = "struct Spot { line: int, column: int }
func main(): int {
    let spots = [Spot { line: 1, column: 1 }, Spot { line: 1, column: 5 }, Spot { line: 2, column: 7 }];
    let all: list<Spot> = spots;
    let moved = all[1..].map(spot => spot.line == 1 ? spot with { column: spot.column + 10 } : spot);
    moved[0].column * 10 + moved[1].column
}
";
    assert_eq!(run_mode(source, TypingMode::Checked), Ok(Value::Int(157)));
}

/// A function without a result needs no type behind its brackets to call itself.
#[test]
fn a_function_that_gives_nothing_can_call_itself() {
    let source = "func down(n: int, out: list<int>) { if n > 0 { out.push(n); down(n - 1, out); } }
func leave(n: int, out: list<int>) { if n == 0 { return; } out.push(n); leave(n - 1, out); }
func even(n: int, out: list<int>) { match n { 0 => {}, _ => { out.push(n); odd(n - 1, out); }, } }
func odd(n: int, out: list<int>) { if n > 0 { even(n - 1, out); } }
func main(): int {
    let out: list<int> = [];
    down(3, out);
    leave(2, out);
    even(5, out);
    out.length
}
";
    assert_eq!(run(source), Ok(Value::Int(8)));
}

/// A `match` at the end is there for what it does if the function gives nothing, with no semicolon behind it.
#[test]
fn a_function_that_gives_nothing_can_end_with_a_match() {
    let source = "union Node { one(value: int), many(items: list<Node>) }
func write(node: Node, out: list<int>) {
    match node {
        one(value) => { out.push(value); },
        many(items) => { for item in items { write(item, out); } },
    }
}
func inner(n: int, out: list<int>) {
    match n { 1 => { match n { 1 => { out.push(7); }, _ => { out.push(8); }, } }, _ => { return; }, }
}
func early(n: int, out: list<int>) { if n == 0 { return; } match n { 1 => { out.push(5); }, _ => out.push(6), } }
class Shelf { public: func put(n: int, out: list<int>) { if n == 0 { return; } match n { 1 => { out.push(3); }, _ => { out.push(4); }, } } }
func main(): int {
    let out: list<int> = [];
    write(Node.many([Node.one(1), Node.many([Node.one(2)])]), out);
    let shelf = Shelf();
    for n in 0..3 { inner(n, out); early(n, out); shelf.put(n, out); }
    let last = (n: int) => { if n == 0 { return; } match n { 1 => { out.push(9); }, _ => { out.push(0); }, } };
    last(0);
    last(1);
    var all = 0;
    for one in out { all = all * 10 + one; }
    all
}
";
    assert_eq!(run(source), Ok(Value::Int(12_753_649)));
    let wrong = "func half(n: int) { if n == 0 { return; } n / 2 } func main() { half(1); }";
    assert!(run_mode(wrong, TypingMode::Checked).unwrap_err().contains("Expected nothing, found int"));
}

/// The arms of a `match` that stands for what it does may call something that gives nothing.
#[test]
fn an_arm_may_do_something_that_gives_nothing() {
    let source = "func add(out: list<int>) { out.push(5); }
func tail(n: int, out: list<int>) { match n { 0 => out.push(1), 1 => add(out), _ => out.push(2), } }
func mixed(n: int, out: list<int>) {
    match n { 0 => out.push(1), 1 => add(out), 2 => { match n { 2 => add(out), _ => {}, } }, _ => {}, };
    for i in 0..2 { match i { 0 => add(out), _ => {}, } }
}
func main(): int {
    let out: list<int> = [];
    for n in 0..3 { tail(n, out); }
    for n in 0..4 { mixed(n, out); }
    var sum = 0;
    for one in out { sum = sum * 10 + one; }
    sum
}
";
    assert_eq!(run(source), Ok(Value::Int(1_521_555_555)));
    for wrong in [
        "func main() { let out: list<int> = []; let x = match 1 { 0 => 1, _ => out.push(2), }; println(x); }",
        "func one(n: int): int => match n { 0 => 1, _ => nothing(), }; func nothing() {} func main() { println(one(1)); }",
    ] {
        assert!(run_mode(wrong, TypingMode::Checked).unwrap_err().contains("found nothing"), "{wrong}");
    }
}

/// Behind `while true` without a `break` nobody arrives, so no value is missing there.
#[test]
fn nothing_is_missing_behind_an_endless_loop() {
    let source = "func first(from: int): int { var n = from; while true { n += 1; if n % 7 == 0 { return n; } } }
func left(from: int): int { var n = from; while true { n += 1; while true { break; } if n > 9 { break; } } n }
func main(): int { first(1) * 100 + left(3) }
";
    assert_eq!(run(source), Ok(Value::Int(710)));
    let wrong = "func f(): int { while true { break; } } func main() { println(f()); }";
    assert!(run_mode(wrong, TypingMode::Checked).is_err());
}
