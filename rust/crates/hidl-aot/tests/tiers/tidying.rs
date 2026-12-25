//! A long loop makes more than there is room for, and what it no longer has goes while it runs.
use super::exits::Development;
use super::*;
use hidl_runtime::vm::{Limits, Reason};

const LOOPS: &str = "
struct Body { x: int, y: int }
func make(i: int): Body => Body { x: i, y: i + 1 };
func alone(n: int): int {
    var kept: list<Body> = [];
    var sum = 0;
    for (i in 0..n) {
        let b = make(i);
        if (i % 1000 == 0) { kept.push(b); }
        sum += b.y - b.x;
    }
    for (b in kept) { sum += b.y - b.x; }
    sum
}
func inner(n: int): int {
    var last: list<Body> = [];
    for (i in 0..n) { last = [make(i), make(i + 1)]; }
    last[0].x + last[1].y
}
func below(n: int): int {
    let mine = [make(n), make(n + 1)];
    var sum = 0;
    for (i in 0..4) { sum += inner(n) + mine[1].x; }
    sum + mine[0].y
}
func given(host: list<int>, n: int): int { inner(n) + host[0] }
func caught(n: int): int {
    let mine = [make(7)];
    let got: int = try inner(n) else 0;
    got + mine[0].x
}
func all(n: int): int {
    var kept: list<Body> = [];
    for (i in 0..n) { kept.push(make(i)); }
    kept.len
}
";

fn small() -> Limits {
    Limits {
        heap_bytes: 4 << 20,
        ..Limits::default()
    }
}
fn everywhere(each: impl Fn(&str, &mut Vm)) {
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let tiers = Development::new(in_profile(LOOPS, profile));
        for (tier, vm) in ["T0", "T1", "T2-S", "T1 counting"]
            .iter()
            .zip(&mut tiers.vms(small()))
        {
            each(&format!("{profile:?} {tier}"), vm);
        }
    }
}
fn number(vm: &mut Vm, name: &str, args: &[Value]) -> i64 {
    let id = vm.program().lookup(PATH, name).unwrap();
    match vm.call(id, args) {
        Ok(Value::Int(n)) if vm.fault().is_none() => n,
        other => panic!("{name} gave {other:?} with {:?}", vm.fault()),
    }
}

#[test]
fn a_loop_makes_more_than_fits() {
    let n = 60_000;
    everywhere(|what, vm| {
        assert_eq!(number(vm, "alone", &[Value::Int(n)]), n + 60, "{what}");
        assert_eq!(
            number(vm, "below", &[Value::Int(n)]),
            4 * (2 * n + n + 1) + n + 1,
            "{what}"
        );
        assert_eq!(number(vm, "caught", &[Value::Int(n)]), 2 * n + 7, "{what}");
        vm.finish_tick().unwrap();
        assert!(vm.heap().used_bytes() < 2 << 20, "{what}");
    });
}

#[test]
fn what_the_host_has_stays() {
    everywhere(|what, vm| {
        // Nobody but this test knows of either one.
        let list = vm.heap_mut().list_from(vec![Value::Int(5)]).unwrap();
        let other = vm.heap_mut().list_from(vec![Value::Int(6)]).unwrap();
        for _ in 0..3 {
            assert_eq!(
                number(vm, "given", &[Value::List(list), Value::Int(60_000)]),
                120_005,
                "{what}"
            );
        }
        for (list, n) in [(list, 5), (other, 6)] {
            assert_eq!(
                vm.heap().list(list).unwrap().iter().next(),
                Some(&Value::Int(n)),
                "{what}"
            );
        }
    });
}

#[test]
fn what_a_loop_keeps_can_still_be_too_much() {
    everywhere(|what, vm| {
        let id = vm.program().lookup(PATH, "all").unwrap();
        let _ = vm.call(id, &[Value::Int(1_000_000)]);
        let reason = vm.fault().map(|f| f.reason.clone());
        assert_eq!(reason, Some(Reason::Heap), "{what}");
    });
}

#[test]
fn a_script_that_tidies_can_be_stopped() {
    everywhere(|what, vm| {
        let stop = vm.cancellation();
        let id = vm.program().lookup(PATH, "inner").unwrap();
        let waits = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            stop.cancel();
        });
        let _ = vm.call(id, &[Value::Int(i64::MAX)]);
        waits.join().unwrap();
        assert_eq!(
            vm.fault().map(|f| f.reason.clone()),
            Some(Reason::Cancelled),
            "{what}"
        );
    });
}
