//! I1: a function the JIT compiles returns what the VM returns, faults where
//! the VM faults (without crashing the host), and a function it cannot
//! compile is reported instead of returning a placeholder.
use hidl_compiler::{Module, Profile, compile};
use hidl_native::JitModule;
use hidl_runtime::{Trap, Value, Vm, vm::Reason};
use std::sync::Arc;

const COMPUTE: &str = "
func collatz(n: int): int {
    var x = n;
    var steps = 0;
    while (x != 1) {
        if (x % 2 == 0) { x = x / 2; } else { x = 3 * x + 1; }
        steps += 1;
    }
    steps
}
func main(): int {
    var best = 0;
    for (i in 1..30) {
        let s = collatz(i);
        if (s > best) { best = s; }
    }
    best + collatz(27)
}
func wrap(a: int, b: int): int => a / b + a % b;
func depth(n: int): int { if (n == 0) return 0; 1 + depth(n - 1) }
func mix(x: f64, n: int): f64 { var acc = x; for (i in 0..n) { acc = acc * 0.5 + 1.25; } acc }
func flag(a: int, b: int): bool => a < b && b < 10;
func divide(a: int, b: int): int => a / b;
func fault(): int => divide(10, 0);
";
/// Without `loose` a list whose type is known runs compiled.
const LISTY: &str = "loose; func listy(n: int): int { let xs: list<int> = [n]; xs[0] }";

fn tiers(profile: Profile) -> (Vm, JitModule) {
    tiers_of(COMPUTE, profile)
}
fn tiers_of(source: &str, profile: Profile) -> (Vm, JitModule) {
    let program = Arc::new(compile(
        &[Module {
            path: "i1.hor",
            source,
        }],
        profile,
    ));
    assert!(program.error().is_none(), "{:?}", program.error());
    let vm = Vm::from_shared(program.clone(), Default::default()).unwrap();
    let jit = JitModule::compile(program).unwrap();
    (vm, jit)
}

fn both(
    profile: Profile,
    name: &str,
    args: &[Value],
) -> (Result<Value, Trap>, Result<Value, Trap>) {
    let (mut vm, jit) = tiers(profile);
    let id = vm.program().lookup("i1.hor", name).unwrap();
    let expected = vm.call(id, args);
    let native = jit.call(&mut vm, id, args);
    (expected, native)
}

#[test]
fn scalar_functions_agree_in_every_profile() {
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        for (name, args) in [
            ("main", vec![]),
            ("collatz", vec![Value::Int(27)]),
            ("wrap", vec![Value::Int(i64::MIN), Value::Int(-1)]),
            ("wrap", vec![Value::Int(-7), Value::Int(2)]),
            ("depth", vec![Value::Int(200)]),
            ("mix", vec![Value::F64(3.0), Value::Int(9)]),
            ("flag", vec![Value::Int(3), Value::Int(4)]),
            ("flag", vec![Value::Int(3), Value::Int(40)]),
        ] {
            let (vm, jit) = both(profile, name, &args);
            assert_eq!(jit, vm, "{profile:?} {name}{args:?}");
        }
    }
    assert_eq!(both(Profile::Release, "main", &[]).1, Ok(Value::Int(222)));
}

#[test]
fn faults_return_like_the_vm_and_report_the_site() {
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let (mut vm, jit) = tiers(profile);
        let id = vm.program().lookup("i1.hor", "fault").unwrap();
        let expected = vm.call(id, &[]);
        let vm_fault = vm.fault().cloned().expect("vm fault");
        assert_eq!(jit.call(&mut vm, id, &[]), expected, "{profile:?}");
        let native = jit.last_fault().expect("native fault");
        assert_eq!(native.reason, Reason::Zero(10, 0));
        assert_eq!(native.reason, vm_fault.reason);
        assert_eq!(native.site, vm_fault.site, "{profile:?}");
        assert_eq!(native.line, vm_fault.line);
    }
}

#[test]
fn runaway_recursion_faults_instead_of_overflowing_the_stack() {
    let (mut vm, jit) = tiers(Profile::Release);
    let id = vm.program().lookup("i1.hor", "depth").unwrap();
    assert_eq!(
        jit.call(&mut vm, id, &[Value::Int(10_000_000)]),
        Ok(Value::Null)
    );
    assert!(matches!(jit.last_fault().unwrap().reason, Reason::Depth(_)));
    // The module stays usable after a fault.
    assert_eq!(jit.call(&mut vm, id, &[Value::Int(5)]), Ok(Value::Int(5)));
    assert!(jit.last_fault().is_none());
}

#[test]
fn functions_outside_the_native_subset_are_reported() {
    let (mut vm, jit) = tiers_of(LISTY, Profile::Release);
    let id = vm.program().lookup("i1.hor", "listy").unwrap();
    assert!(jit.unsupported(id).is_some());
    assert_eq!(
        jit.call(&mut vm, id, &[Value::Int(1)]),
        Err(Trap::InvalidProgram)
    );
    assert_eq!(vm.call(id, &[Value::Int(4)]), Ok(Value::Int(4)));
}

#[test]
fn dev_session_compiles_class_construction_and_dispatch() {
    let program = Arc::new(compile(
        &[Module {
            path: "gameplay.hor",
            source: "class Fighter(hp: int = 100) { var health: int = hp; public: func read(): int => this.health; } func test(): int => Fighter().read();",
        }],
        Profile::Dev,
    ));
    assert!(program.error().is_none(), "{:?}", program.error());
    let id = program.lookup("gameplay.hor", "test").unwrap();
    let mut tier = hidl_native::DevSession::new(program).unwrap();
    assert_eq!(tier.jit_module().unsupported(id), None);
    assert_eq!(tier.call(id, &[]), Ok(Value::Int(100)));
    assert_eq!(tier.call_counts(), (1, 0));
}

#[test]
fn dev_session_falls_back_for_unsupported_functions() {
    let program = Arc::new(compile(
        &[Module {
            path: "gameplay.hor",
            source: "loose; func test(): int { let l: list<int> = [3, 4]; l[1] }",
        }],
        Profile::Dev,
    ));
    let id = program.lookup("gameplay.hor", "test").unwrap();
    let mut tier = hidl_native::DevSession::new(program).unwrap();
    assert!(tier.jit_module().unsupported(id).is_some());
    assert_eq!(tier.call(id, &[]), Ok(Value::Int(4)));
    assert_eq!(tier.call_counts(), (0, 1));
}
