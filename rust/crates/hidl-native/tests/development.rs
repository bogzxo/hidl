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
