//! A collection goes on over several ticks. In between a state is saved, another one comes back, scripts are exchanged and
//! a debugger stops. Each of them holds things from outside the heap, and none may change what a game does.
use hidl_compiler::{
    Module,
    bytecode::{Profile, compile_debug, try_compile},
    resolve,
};
use hidl_debug::{
    dap::{Pump, State},
    reload::prepare,
};
use hidl_runtime::{Coroutine, GcPhase, Handle, Trap, Value, Vm, vm::Checkpoint};
use serde_json::{Value as Json, json};
use std::{collections::VecDeque, sync::Arc, time::Duration};

const PATH: &str = "game.hor";
/// Links between old and new objects change all the time, and most of what is made is soon out of use.
const GAME: &str = r#"class Node(number: int) {
    var id: int = number;
    var next: Node? = null;
    var others: list<Node> = [];
}
enum Goal { Rest, Reach(node: Node) }
let nodes: list<Node> = [];
let goals: list<Goal> = [];
let names: map<text, Node> = {};
let later: list<func(): int> = [];
var log: int = 0;
func spare(id: int): Node {
    let front = Node(id);
    front.next = Node(id + 1);
    front
}
func update(n: int): int {
    let fresh = spare(n * 10);
    let held = spare(n * 10 + 5);
    nodes.push(fresh);
    if nodes.length > 40 {
        let old = nodes[n % 40];
        nodes[n % 40] = fresh;
        fresh.others.push(old);
        old.others = [];
        old.next = held;
        nodes.pop();
    }
    names[$"{n % 7}"] = held;
    goals.push(n % 3 == 0 ? Goal.Rest : Goal.Reach(held.next ?? fresh));
    while goals.length > 12 { goals.pop(); goals.remove(0); }
    later.push(() => held.id + fresh.id);
    while later.length > 9 { later.remove(0); }
    log = (log * 31 + sum()) % 1000003;
    log
}
func look(node: Node): int => node.id;
func sum(): int {
    var all = 0;
    for node in nodes {
        all += node.id + (node.next?.id ?? 1);
        for other in node.others { all += other.id * 2 + (other.next?.id ?? 1); }
    }
    for goal in goals {
        all += match goal { Goal.Rest => 3, Goal.Reach(node) => node.id };
    }
    for name, node in names { all += node.id + name.length; }
    for one in later { all += one(); }
    all
}
func hold(n: int, answer: dynamic): int {
    let mine = spare(n);
    mine.others.push(spare(n + 100));
    let more: int = await answer;
    log = (log * 17 + mine.id + mine.others[0].id + (mine.next?.id ?? 1) + more) % 1000003;
    log
}
"#;

fn line(text: &str) -> usize {
    let at = GAME.lines().position(|l| l.contains(text));
    at.unwrap_or_else(|| panic!("no line has {text}")) + 1
}
fn machine(compiled: bool) -> Vm {
    machine_in(Profile::Dev, compiled)
}
fn machine_in(profile: Profile, compiled: bool) -> Vm {
    let modules = [Module { path: PATH, source: GAME }];
    // Only this way a debugger knows the names of the variables.
    let program = match profile {
        Profile::Debug => compile_debug(&resolve(&modules)).unwrap(),
        _ => try_compile(&modules, profile).unwrap(),
    };
    let mut vm = Vm::load(program).unwrap();
    hidl_std::install(&mut vm, hidl_std::Capabilities::default()).unwrap();
    if compiled {
        vm.compile_with(Arc::new(hidl_native::Compiler));
        assert!(vm.await_native(Duration::from_secs(60)));
    }
    vm.initialize().unwrap();
    vm.finish_tick().unwrap();
    vm
}
/// The same game, and with a new class, field and number each time. The class stands behind the others and none goes
/// again, or a function that waits would end, see `a_waiting_function_knows_its_classes_by_name`.
fn change(time: usize) -> String {
    let field = format!("    var added{time}: list<int> = [{time}];\n    var id: int");
    let text = GAME.replace("    var id: int", &field).replace("log * 31", &format!("log * {}", 31 + time));
    let classes = (1..=time).map(|time| format!("class Extra{time} {{ public: var x: int = {time}; }}\n"));
    text + &classes.collect::<String>()
}

/// Classes are numbered in the order of the file. A reload gives the lists and objects the numbers of the new program, and
/// a function that waited goes on in the old one.
#[test]
#[ignore = "it ends with V009 for now, since it can't tell the classes apart. The numbers have to stay what they are"]
fn a_waiting_function_knows_its_classes_by_name() {
    let mut vm = machine(false);
    let find = |vm: &Vm, name| vm.program().lookup(PATH, name).unwrap();
    let answer = vm.pending().unwrap();
    let hold = find(&vm, "hold");
    let Err(Trap::Suspended(one)) = vm.call(hold, &[Value::Int(1), answer]) else { panic!("it waits") };
    vm.finish_tick().unwrap();
    let text = GAME.replace("class Node", "class Extra { public: var x: int = 1; }\nclass Node");
    vm.apply_reload(prepare(&vm, PATH, &text).unwrap()).unwrap();
    // 1 of its own, 101 of the first other one, 2 of the next and 5 that it is given.
    assert_eq!(vm.resume(one, Value::Int(5)), Ok(Value::Int(109)), "{:?}", vm.fault());
}

/// What waits, and when it goes on.
type Waiting = VecDeque<(i64, Handle<Coroutine>)>;

fn tick(vm: &mut Vm, waiting: &mut Waiting, n: i64) -> Vec<Value> {
    let find = |vm: &Vm, name| vm.program().lookup(PATH, name).unwrap();
    let update = find(vm, "update");
    // Half of the time little happens, or the search would only end when it is late, and then a tick frees all at once.
    let busy = n % 120 < 60;
    let mut said = vec![if busy { vm.call(update, &[Value::Int(n)]).unwrap() } else { Value::Null }];
    assert!(vm.fault().is_none(), "tick {n}: {:?}", vm.fault());
    if n % 4 == 0 {
        let answer = vm.pending().unwrap();
        let hold = find(vm, "hold");
        let Err(Trap::Suspended(one)) = vm.call(hold, &[Value::Int(n), answer]) else { panic!("it waits") };
        waiting.push_back((n + 30, one));
    }
    while waiting.front().is_some_and(|(at, _)| *at <= n) {
        let (_, one) = waiting.pop_front().unwrap();
        said.push(vm.resume(one, Value::Int(n)).unwrap());
        assert!(vm.fault().is_none(), "tick {n}: {:?}", vm.fault());
    }
    vm.finish_tick().unwrap();
    said
}

#[test]
fn a_collection_on_its_way_goes_through_saved_states_and_reloads() {
    const TICKS: i64 = 600;
    for compiled in [false, true] {
        let reload = |vm: &mut Vm, n: i64| {
            if n % 90 == 0 {
                vm.apply_reload(prepare(vm, PATH, &change((n / 90) as usize)).unwrap()).unwrap();
                assert!(!compiled || vm.await_native(Duration::from_secs(60)));
            }
        };
        let (mut plain, mut waiting) = (machine(compiled), Waiting::new());
        let expected: Vec<_> = (1..=TICKS)
            .map(|n| {
                reload(&mut plain, n);
                tick(&mut plain, &mut waiting, n)
            })
            .collect();
        assert_eq!(plain.program().entry(plain.program().lookup(PATH, "update").unwrap()).unwrap().version, 7);

        let (mut vm, mut waiting) = (machine(compiled), Waiting::new());
        vm.heap_mut().check_collecting();
        let mut saved: Option<(i64, Checkpoint, Waiting)> = None;
        // Saved, come back to, exchanged, each while things are looked for and while they are freed.
        let mut seen = [[0; 3]; 3];
        let (mut n, mut back) = (1, 0);
        while n <= TICKS {
            let phase = vm.heap().gc_phase() as usize;
            seen[2][phase] += usize::from(n % 90 == 0);
            reload(&mut vm, n);
            assert_eq!(tick(&mut vm, &mut waiting, n), expected[n as usize - 1], "tick {n}, {phase}");
            let phase = vm.heap().gc_phase() as usize;
            if let Some((at, state, then)) = saved.take_if(|(at, ..)| n >= *at + 13) {
                seen[1][phase] += 1;
                back += 1;
                if back % 2 == 0 {
                    vm.restore(&state).unwrap();
                } else {
                    // Another machine, as after the game was started again.
                    vm = state.restore().unwrap();
                    vm.heap_mut().check_collecting();
                    if compiled {
                        vm.compile_with(Arc::new(hidl_native::Compiler));
                        assert!(vm.await_native(Duration::from_secs(60)));
                    }
                }
                assert_eq!(vm.checkpoint().unwrap().to_state_bytes(), state.to_state_bytes());
                (n, waiting) = (at, then);
            } else if saved.is_none() && n % 5 == 0 && n > 13 * back {
                seen[0][phase] += 1;
                saved = Some((n, vm.checkpoint().unwrap(), waiting.clone()));
            }
            n += 1;
        }
        let begun = [GcPhase::Marking as usize, GcPhase::Freeing as usize];
        for (what, of) in ["saved", "come back to"].iter().zip(&seen) {
            assert!(begun.iter().all(|&phase| of[phase] > 0), "{what}, {seen:?}");
        }
        assert!(begun.iter().map(|&phase| seen[2][phase]).sum::<usize>() > 0, "exchanged, {seen:?}");
    }
}

/// Compiled code finds the fields of an object by an address that it learned, so that has to go when the handle does and
/// not only when the memory is free.
#[test]
fn a_dead_object_is_gone_for_compiled_code_as_for_the_interpreter() {
    let said = [false, true].map(|compiled| {
        let mut vm = machine(compiled);
        vm.heap_mut().check_collecting();
        let find = |vm: &Vm, name| vm.program().lookup(PATH, name).unwrap();
        let (spare, look) = (find(&vm, "spare"), find(&vm, "look"));
        // Only the test has them, and it says so to nobody.
        let all: Vec<_> = (0..100).map(|n| vm.call(spare, &[Value::Int(n)]).unwrap()).collect();
        let mut ticks = vec![];
        let mut freeing = 0;
        for _ in 0..60 {
            let mut ask = |one| {
                let said = vm.call(look, std::slice::from_ref(one));
                vm.forget_fault();
                said
            };
            ticks.push(all.iter().map(&mut ask).collect::<Vec<_>>());
            vm.finish_tick().unwrap();
            freeing += usize::from(vm.heap().gc_phase() == GcPhase::Freeing);
        }
        assert!(freeing > 3, "{freeing}");
        assert_eq!(ticks[0], (0..100).map(|n| Ok(Value::Int(n))).collect::<Vec<_>>());
        assert!(ticks[59].iter().all(|one| *one != ticks[0][0] && !matches!(one, Ok(Value::Int(_)))), "{:?}", ticks[59]);
        ticks
    });
    assert_eq!(said[0], said[1]);
}

fn request(pump: &mut Pump, command: &str, arguments: Json) -> Json {
    let body = json!({"type":"request","command":command,"seq":1,"arguments":arguments}).to_string();
    let packet = format!("Content-Length: {}\r\n\r\n{body}", body.len());
    let said = String::from_utf8(pump.receive(packet.as_bytes()).unwrap()).unwrap();
    let (header, rest) = said.split_once("\r\n\r\n").unwrap();
    let size: usize = header.strip_prefix("Content-Length: ").unwrap().parse().unwrap();
    let said: Json = serde_json::from_str(&rest[..size]).unwrap();
    assert_eq!(said["success"], true, "{command}: {said}");
    said["body"].clone()
}

#[test]
fn a_stop_in_the_middle_of_a_call_keeps_what_only_its_frames_hold() {
    // Only there a script can stop.
    let mut plain = machine_in(Profile::Debug, false);
    let update = plain.program().lookup(PATH, "update").unwrap();
    let mut vm = machine_in(Profile::Debug, false);
    vm.heap_mut().check_collecting();
    let mut pump = Pump::new(vm);
    request(&mut pump, "initialize", json!({}));
    request(&mut pump, "attach", json!({}));
    let lines = json!([{"line":line("nodes.push(fresh)")}, {"line":line("names[$")}]);
    request(&mut pump, "setBreakpoints", json!({"source":{"path":PATH},"breakpoints":lines}));
    request(&mut pump, "configurationDone", json!({}));
    let mut phases = [0; 3];
    for n in 1..=200 {
        let expected = plain.call(update, &[Value::Int(n)]).unwrap();
        plain.finish_tick().unwrap();
        phases[pump.vm().heap().gc_phase() as usize] += 1;
        pump.begin(update, &[Value::Int(n)]).unwrap();
        let mut stops = 0;
        pump.run().unwrap();
        while pump.state() == State::Stopped {
            stops += 1;
            let ask = |pump: &mut Pump, what: &str| {
                request(pump, "evaluate", json!({"expression":what,"frameId":1}))["result"].clone()
            };
            // Makes objects of its own, and asks the ones only this frame has.
            assert_eq!(ask(&mut pump, "spare(4).next?.id ?? 0"), "5");
            assert_eq!(ask(&mut pump, "held.next?.id ?? 0"), (n * 10 + 6).to_string());
            assert_eq!(ask(&mut pump, "fresh.id"), (n * 10).to_string());
            request(&mut pump, "next", json!({"threadId":1}));
            pump.run().unwrap();
            assert_eq!(pump.state(), State::Stopped);
            request(&mut pump, "continue", json!({"threadId":1}));
            pump.run().unwrap();
        }
        assert_eq!(stops, 2);
        assert_eq!(pump.result(), Some(&expected), "tick {n}");
        pump.finish_tick().unwrap();
    }
    assert!(phases.iter().skip(1).all(|&count| count > 10), "{phases:?}");
}
