//! Work on other threads runs in the code of the machine that gives it. What
//! it gives, how it fails and what is counted is the same as in the
//! interpreter, with any number of threads.
use super::exits::Development;
use super::*;
use hidl_compiler::{compile_report, mir::FnId, types::TypingMode};
use hidl_runtime::task::TaskStatus;
use hidl_runtime::vm::Limits;
use hidl_runtime::vm::native::{NativeCompiler, NativeOutcome, NativeTier};
use hidl_runtime::{Closure, Handle, PortableValue};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

const WORK: &str = r#"
let STEP: f32 = 0.25;
enum Move { Walk(by: f32), Turn(by: f32, times: int), Rest }
class Walker(start: vec3) { public:
    var at: vec3 = start;
    var turns: int = 0;
    func go(m: Move): f32 {
        match m {
            Move.Walk(by) => { this.at += vec3(by, 0.0, STEP); },
            Move.Turn(by, times) => { this.turns += times; this.at *= by; },
            Move.Rest => { }
        };
        this.at.x + this.at.z + this.turns as f32
    }
}
func shade(x: int): f32 { var a: f32 = x as f32 * 0.37; for (i in 0..x % 40) { a = a * a - 0.61; if (a > 4.0) { a = 0.5; } } a }
thread func walk(n: int): f32 {
    let one = Walker(vec3(1.0, 2.0, 3.0));
    var sum: f32 = 0.0;
    for (i in 0..n) {
        let m = if (i % 3 == 0) { Move.Walk(i as f32 * 0.1) } else if (i % 3 == 1) { Move.Turn(0.5, i) } else { Move.Rest };
        sum += one.go(m) + shade(i);
    }
    sum
}
thread func total(xs: list<int>): int { var sum: int = 0; for (x in xs) { sum += x * x; } xs.push(sum); xs.length + sum }
thread func names(n: int): text { var out: text = ""; for (i in 0..n) { if (i % 3 != 0) { out = out + "a"; } else { out = "b" + out; } } out }
thread func beyond(n: int): int { let xs: list<int> = [1, 2, 3]; var sum: int = 0; for (i in 0..n) { sum += xs[i]; } sum }
thread func divide(a: int, b: int): int { var x: int = a; while (x > 10) { x = x / b; } x }
thread func spin(): int { var x: int = 0; while (true) { x += 1; } x }

func image(n: int): list<f32> { var xs: list<int> = []; for (i in 0..n) { xs.push(i); } par map(xs, (x: int) => shade(x)) }
func twice(n: int): f32 {
    var sum: f32 = 0.0;
    for (i in 0..3) { let part: list<f32> = image(n + i); for (x in part) { sum += x; } }
    sum
}
"#;

/// Counts what is asked of it.
struct Watched(Arc<dyn NativeTier>, Arc<AtomicUsize>);
impl NativeTier for Watched {
    fn program(&self) -> &Program {
        self.0.program()
    }
    fn runs(&self, id: FnId) -> bool {
        self.0.runs(id)
    }
    fn call(
        &self,
        vm: &mut Vm,
        id: FnId,
        args: &[Value],
        closure: Option<Handle<Closure>>,
    ) -> NativeOutcome {
        self.1.fetch_add(1, Relaxed);
        self.0.call(vm, id, args, closure)
    }
}

fn start(vm: &mut Vm, name: &str, args: &[Arg]) -> hidl_runtime::TaskId {
    let args = pass(vm, args);
    let id = vm.program().lookup(PATH, name).unwrap();
    let Value::Task(task) = vm.spawn_task_fn(id, &args).unwrap() else {
        panic!("a task")
    };
    vm.heap().task(task).unwrap().id
}
/// How the task ends, with the bits of what it gives.
fn result(vm: &mut Vm, name: &str, args: &[Arg]) -> String {
    let task = start(vm, name, args);
    let limit = Duration::from_secs(60);
    vm.wait_and_drain_tasks(&[task], limit).unwrap();
    match vm.task_status(task).unwrap() {
        TaskStatus::Completed(PortableValue::F32(x)) => format!("f32 {:08x}", x.to_bits()),
        other => format!("{other:?}"),
    }
}

fn numbers(n: i64) -> Arg {
    List((0..n).map(Value::Int).collect())
}

#[test]
fn a_task_gives_what_it_gives_in_the_interpreter() {
    let calls = [
        ("walk", vec![int(200)]),
        ("total", vec![numbers(50)]),
        ("names", vec![int(12)]),
        ("beyond", vec![int(3)]),
        ("beyond", vec![int(4)]),
        ("divide", vec![int(1000), int(3)]),
        ("divide", vec![int(1000), int(0)]),
        ("walk", vec![int(7)]),
    ];
    for profile in [Profile::Dev, Profile::Debug, Profile::Release] {
        let tiers = Development::new(in_profile(WORK, profile));
        for threads in [0, 1, 4] {
            let mut vms = tiers.vms(Limits::default());
            vms.iter_mut().for_each(|vm| vm.set_worker_threads(threads));
            for (name, args) in &calls {
                let seen = vms.each_mut().map(|vm| result(vm, name, args));
                for other in &seen[1..] {
                    assert_eq!(other, &seen[0], "{profile:?} {name}{args:?}");
                }
            }
            tiers.same_counts(vms.each_ref(), "tasks");
        }
    }
}

#[test]
fn a_list_worked_on_by_many_threads_is_the_same() {
    let tiers = Tiers::new(WORK);
    tiers.check(&[
        ("image", vec![int(0)]),
        ("image", vec![int(3)]),
        ("twice", vec![int(700)]),
    ]);
    let mut seen = Vec::new();
    for threads in [0, 1, 4, 16] {
        for compiled in [false, true] {
            let mut vm = tiers.vm();
            vm.set_worker_threads(threads);
            assert!(!compiled || tiers.jit.install(&mut vm));
            seen.push(call(&mut vm, "image", &[int(1500)]));
        }
    }
    assert!(seen.iter().all(|s| *s == seen[0]));
}

/// The caller stays in compiled code as well.
#[test]
fn work_on_other_threads_is_compiled() {
    let sources = [Module {
        path: PATH,
        source: WORK,
    }];
    let made = compile_report(&sources, Profile::Release, TypingMode::Checked);
    let program = Arc::new(made.program.unwrap());
    let tier = hidl_native::Compiler.compile(program.clone(), &Default::default()).unwrap();
    for name in [
        "walk", "total", "beyond", "divide", "spin", "image", "twice",
    ] {
        assert!(tier.runs(program.lookup(PATH, name).unwrap()), "{name}");
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let mut vm = Vm::from_shared_arc(program, Limits::default()).unwrap();
    prepare(&mut vm, false);
    vm.set_worker_threads(4);
    assert!(vm.install_native(Arc::new(Watched(tier, calls.clone()))));
    for _ in 0..3 {
        result(&mut vm, "walk", &[int(9)]);
    }
    assert_eq!(calls.swap(0, Relaxed), 3, "a task is one call");
    let _ = call(&mut vm, "image", &[int(600)]);
    assert_eq!(calls.swap(0, Relaxed), 601, "and so is an element");
    // Without the code there is none on the other threads either.
    vm.remove_native();
    result(&mut vm, "walk", &[int(9)]);
    let _ = call(&mut vm, "image", &[int(600)]);
    assert_eq!(calls.load(Relaxed), 0);
}

#[test]
fn a_task_in_compiled_code_can_be_cancelled() {
    for profile in [Profile::Dev, Profile::Release] {
        let tiers = Development::new(in_profile(WORK, profile));
        let limits = Limits {
            steps: u64::MAX,
            ..Limits::default()
        };
        for vm in &mut tiers.vms(limits) {
            vm.set_worker_threads(1);
            let task = start(vm, "spin", &[]);
            std::thread::sleep(Duration::from_millis(20));
            assert!(vm.cancel_task(task));
            // The one thread there is has to be free again.
            assert!(result(vm, "divide", &[int(100), int(5)]).contains("Int(4)"));
        }
    }
}
