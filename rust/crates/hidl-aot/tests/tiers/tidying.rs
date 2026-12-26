//! A long loop makes more than there is room for, and what it no longer has goes while it runs.
use super::exits::Development;
use super::*;
use hidl_runtime::{
    GcPhase,
    vm::{Limits, Reason},
};

const LOOPS: &str = "
struct Body { x: int, y: int }
var held: list<Body> = [];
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
func hold(n: int): int {
    for (i in 0..n) { held.push(make(i)); }
    held.length
}
func swap(n: int): int {
    let last = held[0];
    held[0] = make(n);
    inner(n) + held[0].x + last.x
}
func sum(): int {
    var sum = 0;
    for (b in held) { sum += b.y; }
    sum
}
func all(n: int): int {
    var kept: list<Body> = [];
    for (i in 0..n) { kept.push(make(i)); }
    kept.length
}
";

fn small() -> Limits {
    Limits {
        heap_bytes: 4 << 20,
        ..Limits::default()
    }
}
fn everywhere(profile: Profile, each: impl Fn(&str, &mut Vm)) {
    let tiers = Development::new(in_profile(LOOPS, profile));
    for (tier, vm) in ["T0", "T1", "T2-S", "T1 counting"].iter().zip(&mut tiers.vms(small())) {
        each(&format!("{profile:?} {tier}"), vm);
    }
}
in_each_profile! {
    a_loop_makes_more_than_fits: Debug Dev Release;
    what_the_host_has_stays: Debug Dev Release;
    what_a_loop_keeps_can_still_be_too_much: Debug Dev Release;
    a_script_that_tidies_can_be_stopped: Debug Dev Release;
    a_loop_tidies_in_the_middle_of_a_collection: Debug Dev Release;
}
fn number(vm: &mut Vm, name: &str, args: &[Value]) -> i64 {
    let id = vm.program().lookup(PATH, name).unwrap();
    match vm.call(id, args) {
        Ok(Value::Int(n)) if vm.fault().is_none() => n,
        other => panic!("{name} gave {other:?} with {:?}", vm.fault()),
    }
}

fn a_loop_makes_more_than_fits(profile: Profile) {
    let n = 60_000;
    everywhere(profile, |what, vm| {
        assert_eq!(number(vm, "alone", &[Value::Int(n)]), n + 60, "{what}");
        assert_eq!(
            number(vm, "below", &[Value::Int(n)]),
            4 * (2 * n + n + 1) + n + 1,
            "{what}"
        );
        assert_eq!(number(vm, "caught", &[Value::Int(n)]), 2 * n + 7, "{what}");
        vm.finish_tick().unwrap();
        // With HIDL_GC_CHECK it does so little in a tick that this takes many of them.
        if std::env::var_os("HIDL_GC_CHECK").is_none() {
            assert!(vm.heap().used_bytes() < 2 << 20, "{what}");
        }
    });
}

fn what_the_host_has_stays(profile: Profile) {
    everywhere(profile, |what, vm| {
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

fn what_a_loop_keeps_can_still_be_too_much(profile: Profile) {
    everywhere(profile, |what, vm| {
        let id = vm.program().lookup(PATH, "all").unwrap();
        let _ = vm.call(id, &[Value::Int(1_000_000)]);
        let reason = vm.fault().map(|f| f.reason.clone());
        assert_eq!(reason, Some(Reason::Heap), "{what}");
    });
}

fn a_script_that_tidies_can_be_stopped(profile: Profile) {
    everywhere(profile, |what, vm| {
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

/// The other kind of tidying goes on over several ticks, and a loop may tidy while it is in the middle of its search or
/// of giving back. Neither may take from the other.
fn a_loop_tidies_in_the_middle_of_a_collection(profile: Profile) {
    everywhere(profile, |what, vm| {
        assert_eq!(number(vm, "hold", &[Value::Int(200)]), 200, "{what}");
        vm.finish_tick().unwrap();
        // It takes the smallest steps then, and looks whether it frees anything that is in use.
        vm.heap_mut().check_collecting();
        let mut first = 0;
        let mut swap = |vm: &mut Vm, n: i64| {
            assert_eq!(number(vm, "swap", &[Value::Int(n)]), 3 * n + first, "{what}");
            first = n;
        };
        for phase in [GcPhase::Marking, GcPhase::Freeing] {
            let mut ticks = 0;
            while vm.heap().gc_phase() != phase {
                swap(vm, 10 + ticks % 7);
                vm.finish_tick().unwrap();
                ticks += 1;
                assert!(ticks < 5000, "{what} never got to {phase:?}");
            }
            swap(vm, 60_000);
            assert_eq!(vm.heap().gc_phase(), phase, "{what}");
            for _ in 0..100 {
                vm.finish_tick().unwrap();
                swap(vm, 5);
            }
        }
        // All but the first one are as they were made.
        assert_eq!(number(vm, "sum", &[]), (2..=200).sum::<i64>() + 6, "{what}");
        // The host fills it up, and no loop has seen to it when the tick ends. All of it goes, not just what was dead when
        // the search began or ended.
        for phase in [GcPhase::Marking, GcPhase::Freeing] {
            let mut ticks = 0;
            while vm.heap().gc_phase() != phase {
                swap(vm, 10);
                vm.finish_tick().unwrap();
                ticks += 1;
                assert!(ticks < 5000, "{what} never got to {phase:?} again");
            }
            while vm.heap().used_bytes() < 3_700_000 {
                vm.heap_mut().list_from(vec![Value::Int(1); 2000]).unwrap();
            }
            vm.finish_tick().unwrap();
            assert_eq!(vm.heap().gc_phase(), GcPhase::Idle, "{what}");
            assert!(vm.heap().used_bytes() < 1 << 20, "{what} has {} after {phase:?}", vm.heap().used_bytes());
        }
    });
}
