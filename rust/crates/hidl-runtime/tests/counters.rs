//! F7 execution heatmaps and WP-2.7 per-line allocation counts.
#![cfg(feature = "vm")]
use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::{Value, Vm};

const SRC: &str = "func f(n: int): int {
    var s = 0;
    for (i in 0..n) {
        let p = { x: i };
        s += p.x;
    }
    s
}
";

fn vm(profile: Profile) -> Vm {
    let program = compile(&[Module { path: "count.hor", source: SRC }], profile);
    assert!(program.error().is_none(), "{:?}", program.error());
    Vm::load(program).unwrap()
}

#[test]
fn lines_count_executions_and_allocations() {
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let mut vm = vm(profile);
        let f = vm.program().lookup("count.hor", "f").unwrap();
        assert!(vm.line_execution_counts().is_empty());
        vm.call(f, &[Value::Int(3)]).unwrap();
        // Off by default: nothing was counted.
        assert!(vm.pc_hits(f).is_none());

        vm.enable_counters();
        assert_eq!(vm.call(f, &[Value::Int(5)]).unwrap(), Value::Int(10));
        let lines = vm.line_execution_counts();
        let line = |n: u32| lines.iter().find(|l| l.line == n).cloned();
        let body = line(4).expect("line 4 ran");
        assert_eq!(body.path, "count.hor");
        assert_eq!(body.executions, 5, "{profile:?} {lines:?}");
        assert_eq!(body.allocations, 5, "{profile:?} {lines:?}");
        assert_eq!(line(5).unwrap().executions, 5, "{profile:?} {lines:?}");
        assert_eq!(line(5).unwrap().allocations, 0);
        assert!(line(2).unwrap().executions == 1 || profile != Profile::Debug);
        assert_eq!(vm.allocation_counts(), vec![(body.file, 4, 5)]);
        let hits: u64 = vm.pc_hits(f).unwrap().iter().map(|&h| u64::from(h)).sum();
        assert_eq!(hits, lines.iter().map(|l| l.steps).sum::<u64>());

        // Counts accumulate across calls until reset.
        vm.call(f, &[Value::Int(2)]).unwrap();
        assert_eq!(
            vm.line_execution_counts().iter().find(|l| l.line == 4).unwrap().executions,
            7
        );
        vm.reset_counters();
        assert!(vm.line_execution_counts().is_empty());
        assert!(vm.pc_hits(f).unwrap().iter().all(|&h| h == 0));
        vm.disable_counters();
        assert!(vm.pc_hits(f).is_none());
    }
}

#[test]
fn counting_does_not_change_results_or_steps() {
    let mut plain = vm(Profile::Debug);
    let mut counted = vm(Profile::Debug);
    counted.enable_counters();
    let f = plain.program().lookup("count.hor", "f").unwrap();
    for n in [0, 1, 9] {
        assert_eq!(
            plain.call(f, &[Value::Int(n)]).unwrap(),
            counted.call(f, &[Value::Int(n)]).unwrap()
        );
    }
    assert_eq!(plain.steps(), counted.steps());
}
