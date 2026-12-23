//! A program compiled while it runs: the code arrives between two calls, goes
//! with a reload and stays through a rewind, and nobody can tell from what the
//! script does.
use hidl_compiler::{Module, Profile, Program, compile, resolve};
use hidl_native::Compiler;
use hidl_runtime::vm::{NativeCompiler, NativeTier};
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
        fn compile(&self, _: Arc<Program>) -> Option<Arc<dyn NativeTier>> {
            None
        }
    }
    struct Broken;
    impl NativeCompiler for Broken {
        fn compile(&self, _: Arc<Program>) -> Option<Arc<dyn NativeTier>> {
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
    let mut plain = machine();
    let mut vm = machine();
    vm.compile_with(Arc::new(Compiler));
    assert!(vm.await_native(LONG));
    let same = |vm: &mut Vm, plain: &mut Vm| {
        for n in [3, 700] {
            assert_eq!(call(vm, "main", n), call(plain, "main", n));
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

/// Release has no code that counts, so the interpreter does it.
#[test]
fn release_counts_in_the_interpreter() {
    let sources = [Module {
        path: "a.hor",
        source: SOURCE,
    }];
    let program = Arc::new(compile(&sources, Profile::Release));
    let mut vm = Vm::from_shared_arc(program, Default::default()).unwrap();
    vm.initialize().unwrap();
    vm.compile_with(Arc::new(Compiler));
    assert!(vm.await_native(LONG));
    vm.enable_counters();
    assert!(!vm.await_native(LONG));
    call(&mut vm, "main", 100);
    assert!(!vm.line_execution_counts().is_empty());
    vm.disable_counters();
    assert!(vm.has_native());
}
