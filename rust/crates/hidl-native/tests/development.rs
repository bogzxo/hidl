//! A program compiled while it runs: the code arrives between two calls, goes
//! with a reload and stays through a rewind, and nobody can tell from what the
//! script does.
use hidl_compiler::{Module, Profile, Program, compile, gameplay::Lifecycle, resolve};
use hidl_native::Compiler;
use hidl_runtime::vm::{NativeCompiler, NativeTier, Stop};
use hidl_runtime::{Value, Vm};
use std::sync::Arc;
use std::time::Duration;

const LONG: Duration = Duration::from_secs(60);
const SOURCE: &str = "
var total: int = 0;
func work(n: int): int { var sum: int = 0; for (i in 0..n) { sum += i * 7 % 5; } sum }
func add(n: int): int { total += work(n); total }
func main(rounds: int): int { var last: int = 0; for (i in 0..rounds) { last = add(i % 50); } last }
";

fn program(source: &str) -> Arc<Program> {
    let program = compile(
        &[Module {
            path: "a.hor",
            source,
        }],
        Profile::Dev,
    );
    assert!(program.error().is_none(), "{:?}", program.error());
    Arc::new(program)
}
fn machine() -> Vm {
    let mut vm = Vm::from_shared_arc(program(SOURCE), Default::default()).unwrap();
    vm.initialize().unwrap();
    vm.finish_tick().unwrap();
    vm
}
fn call(vm: &mut Vm, name: &str, n: i64) -> (Value, u64) {
    let id = vm.program().lookup("a.hor", name).unwrap();
    let v = vm.call(id, &[Value::Int(n)]).unwrap();
    assert!(vm.fault().is_none(), "{:?}", vm.fault());
    let steps = vm.steps();
    vm.finish_tick().unwrap();
    (v, steps)
}

#[test]
fn code_that_arrives_on_the_way_changes_nothing() {
    let mut plain = machine();
    let mut vm = machine();
    vm.compile_with(Arc::new(Compiler));
    assert!(!vm.has_native(), "nothing ran yet");
    let mut arrived = false;
    while !arrived {
        // One call, which finds the code in the middle or not yet.
        assert_eq!(call(&mut vm, "main", 5000), call(&mut plain, "main", 5000));
        arrived = vm.has_native();
    }
    assert_eq!(call(&mut vm, "main", 5000), call(&mut plain, "main", 5000));
}

#[test]
fn a_reload_is_compiled_again() {
    let mut vm = machine();
    vm.compile_with(Arc::new(Compiler));
    assert!(vm.await_native(LONG));
    call(&mut vm, "add", 10);
    let changed = SOURCE.replace("i * 7", "i + 9");
    let sources = [Module {
        path: "a.hor",
        source: &changed,
    }];
    let change = vm.prepare_reload("a.hor", &resolve(&sources)).unwrap();
    vm.apply_reload(change).unwrap();
    assert!(!vm.has_native(), "the code was of the old program");
    let first = call(&mut vm, "work", 10);
    assert!(vm.await_native(LONG));
    assert_eq!(call(&mut vm, "work", 10), first);
    assert_ne!(call(&mut machine(), "work", 10).0, first.0);
}

/// Compiles until it is told to stop, and says so.
struct Patient(std::sync::mpsc::Sender<()>);
impl NativeCompiler for Patient {
    fn compile(&self, _: Arc<Program>, stop: &Stop) -> Option<Arc<dyn NativeTier>> {
        while !stop.is_set() {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.0.send(()).unwrap();
        None
    }
}

#[test]
fn a_compiler_hears_that_nobody_waits_for_it() {
    let (says, stopped) = std::sync::mpsc::channel();
    let mut vm = machine();
    vm.compile_with(Arc::new(Patient(says)));
    // This starts it.
    assert!(!vm.await_native(Duration::ZERO));
    call(&mut vm, "work", 10);
    assert!(stopped.try_recv().is_err(), "the code is still wanted");

    let changed = SOURCE.replace("i * 7", "i + 9");
    let sources = [Module { path: "a.hor", source: &changed }];
    let change = vm.prepare_reload("a.hor", &resolve(&sources)).unwrap();
    assert!(stopped.try_recv().is_err(), "the program still runs");
    vm.apply_reload(change).unwrap();
    stopped.recv_timeout(LONG).expect("a reload stops it");

    assert!(!vm.await_native(Duration::ZERO));
    vm.remove_native();
    stopped.recv_timeout(LONG).expect("and taking the code away");
}

#[test]
fn code_nobody_waits_for_is_not_made() {
    let stop = Stop::default();
    assert!(Compiler.compile(program(SOURCE), &stop).is_some());
    stop.set();
    assert!(Compiler.compile(program(SOURCE), &stop).is_none());
    assert!(Compiler.compile_counting(program(SOURCE), &stop).is_none());
}

#[test]
fn hooks_of_many_instances_follow_a_reload_and_a_rewind() {
    const SOURCE: &str = "
var all = [];
func keep(mover) { all.push(mover); }
behaviour Mover(speed: f32 = 2.0) {
    var x: f32 = 0.0;
    var turns: int = 0;
    on fixed_tick(dt) { this.x += speed * dt; this.turns += 1; }
}";
    let mut seen = Vec::new();
    for compiled in [false, true] {
        let mut vm = Vm::from_shared_arc(program(SOURCE), Default::default()).unwrap();
        if compiled {
            vm.compile_with(Arc::new(Compiler));
            assert!(vm.await_native(LONG));
        }
        let mut instances = Vec::new();
        vm.initialize().unwrap();
        for i in 0..50 {
            let maker = vm.program().gameplay().behaviours[0].constructor;
            let h = vm.spawn_behaviour(maker, &[Value::F32(i as f32)], &[]);
            let keep = vm.program().lookup("a.hor", "keep").unwrap();
            vm.call(keep, &[Value::Object(h.unwrap())]).unwrap();
            instances.push(h.unwrap());
        }
        let mut out = Vec::new();
        let mut tick = |vm: &mut Vm| {
            let (hook, args) = (Lifecycle::FixedTick, [Value::F32(0.5)]);
            let (count, last) = vm.call_lifecycle_each(&instances, hook, &args, &mut |_| None);
            assert_eq!((count, last), (50, Ok(Value::Null)));
            let field = |&h, name| vm.heap().object(h).unwrap().get(name).cloned();
            let all = instances.iter().map(|h| (field(h, "x"), field(h, "turns")));
            out.push((all.collect::<Vec<_>>(), vm.steps()));
            vm.finish_tick().unwrap();
        };
        vm.finish_tick().unwrap();
        tick(&mut vm);
        let before = vm.checkpoint().unwrap();
        tick(&mut vm);
        let changed = SOURCE.replace("+= 1", "+= 10");
        let sources = [Module {
            path: "a.hor",
            source: &changed,
        }];
        let change = vm.prepare_reload("a.hor", &resolve(&sources)).unwrap();
        vm.apply_reload(change).unwrap();
        tick(&mut vm);
        assert!(!compiled || vm.await_native(LONG));
        tick(&mut vm);
        vm.restore(&before).unwrap();
        assert!(!compiled || vm.await_native(LONG));
        tick(&mut vm);
        let turns = |i: usize| out[i].0[7].1.clone();
        assert_eq!(
            [0, 1, 2, 3, 4].map(turns),
            [1, 2, 12, 22, 2].map(|n| Some(Value::Int(n)))
        );
        seen.push(out);
    }
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn a_rewind_keeps_the_code() {
    let mut vm = machine();
    let before = vm.checkpoint().unwrap();
    vm.compile_with(Arc::new(Compiler));
    assert!(vm.await_native(LONG));
    let first = call(&mut vm, "add", 40);
    vm.restore(&before).unwrap();
    assert!(vm.has_native());
    assert_eq!(call(&mut vm, "add", 40), first);
    // One from before a reload brings its program back, to be compiled again.
    let changed = SOURCE.replace("i * 7", "i + 9");
    let sources = [Module {
        path: "a.hor",
        source: &changed,
    }];
    let change = vm.prepare_reload("a.hor", &resolve(&sources)).unwrap();
    vm.apply_reload(change).unwrap();
    if vm.restore(&before).is_ok() {
        assert!(vm.await_native(LONG));
        assert_eq!(call(&mut vm, "add", 40), first);
    }
}

#[test]
fn without_code_the_interpreter_goes_on() {
    struct Nothing;
    impl NativeCompiler for Nothing {
        fn compile(&self, _: Arc<Program>, _: &Stop) -> Option<Arc<dyn NativeTier>> {
            None
        }
    }
    struct Broken;
    impl NativeCompiler for Broken {
        fn compile(&self, _: Arc<Program>, _: &Stop) -> Option<Arc<dyn NativeTier>> {
            panic!("a compiler with a fault")
        }
    }
    let expected = call(&mut machine(), "main", 200);
    let compilers: [Arc<dyn NativeCompiler>; 2] = [Arc::new(Nothing), Arc::new(Broken)];
    for compiler in compilers {
        let mut vm = machine();
        vm.compile_with(compiler);
        assert!(!vm.await_native(LONG));
        assert_eq!(call(&mut vm, "main", 200), expected);
    }
}

/// Every reload replaces the code of the one before.
#[test]
fn replaced_code_is_unmapped() {
    for _ in 0..300 {
        let mut vm = machine();
        vm.compile_with(Arc::new(Compiler));
        assert!(vm.await_native(LONG));
        let add = vm.program().lookup("a.hor", "add").unwrap();
        vm.call(add, &[Value::Int(5)]).unwrap();
        vm.remove_native();
        vm.call(add, &[Value::Int(5)]).unwrap();
    }
}

/// Counting starts and stops while the script runs on. The interpreter counts
/// until the code that does it is there.
#[test]
fn counts_are_those_of_the_interpreter() {
    same_counts([machine(), machine()]);
    let sources = [Module {
        path: "a.hor",
        source: SOURCE,
    }];
    let program = Arc::new(compile(&sources, Profile::Release));
    same_counts([(); 2].map(|()| {
        let mut vm = Vm::from_shared_arc(program.clone(), Default::default()).unwrap();
        vm.initialize().unwrap();
        vm.finish_tick().unwrap();
        vm
    }));
}
fn same_counts([mut plain, mut vm]: [Vm; 2]) {
    vm.compile_with(Arc::new(Compiler));
    assert!(vm.await_native(LONG));
    let same = |vm: &mut Vm, plain: &mut Vm| {
        for n in [3, 700] {
            let (seen, expected) = (call(vm, "main", n), call(plain, "main", n));
            assert_eq!(seen.0, expected.0);
            // Compiled code of Release leaves them out.
            if vm.program().profile() == Profile::Dev {
                assert_eq!(seen.1, expected.1);
            }
        }
        assert_eq!(vm.line_execution_counts(), plain.line_execution_counts());
    };
    let begin = plain.checkpoint().unwrap();
    let start = vm.checkpoint().unwrap();
    for round in 0..3 {
        for vm in [&mut plain, &mut vm] {
            vm.enable_counters();
        }
        // The first time the compiler has to make the code that counts.
        assert_eq!(vm.has_native(), round > 0);
        same(&mut vm, &mut plain);
        assert!(vm.await_native(LONG));
        same(&mut vm, &mut plain);
        assert!(!plain.line_execution_counts().is_empty());

        // The counts stay when the machine goes back, and go on from there.
        plain.restore(&begin).unwrap();
        vm.restore(&start).unwrap();
        assert!(vm.has_native());
        same(&mut vm, &mut plain);

        for vm in [&mut plain, &mut vm] {
            vm.disable_counters();
        }
        assert!(vm.has_native(), "the other code is still there");
        same(&mut vm, &mut plain);
    }
}

#[test]
fn a_reload_goes_on_counting() {
    let changed = SOURCE.replace("i * 7", "i + 9");
    let sources = [Module {
        path: "a.hor",
        source: &changed,
    }];
    let mut machines = [machine(), machine()];
    machines[1].compile_with(Arc::new(Compiler));
    let mut seen = Vec::new();
    for vm in &mut machines {
        vm.enable_counters();
        vm.await_native(LONG);
        call(vm, "main", 100);
        let change = vm.prepare_reload("a.hor", &resolve(&sources)).unwrap();
        vm.apply_reload(change).unwrap();
        assert!(vm.line_execution_counts().is_empty());
        assert!(!vm.has_native());
        call(vm, "main", 100);
        vm.await_native(LONG);
        call(vm, "main", 100);
        let counts = vm.line_execution_counts();
        // Without counters the code that does not count is wanted.
        vm.disable_counters();
        vm.await_native(LONG);
        seen.push((counts, call(vm, "main", 100)));
    }
    assert!(machines[1].has_native());
    assert_eq!(seen[0], seen[1]);
}
