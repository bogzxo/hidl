//! What the loops of games cost, in things that can be counted, because a time
//! differs from run to run. A script that got slower for one of these reasons
//! still gives the right results, so no other test sees it.
use hidl_compiler::{Module, Profile, compile_report, mir::Op, types::TypingMode};
use hidl_native::JitModule;
use hidl_runtime::{Trap, Value, Vm, vm::Limits};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::{rc::Rc, sync::Arc, time::Duration};

thread_local!(static ALLOCATIONS: Cell<u64> = const { Cell::new(0) });

/// The allocator of the system, counting what each thread asks for.
struct Counting;

fn count() {
    // A thread that ends allocates after its values are gone.
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call goes to the allocator of the system with the arguments it
// came with. Counting allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(at, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

const SOURCE: &str = r#"
    class Guard(id: int) { public:
        var at: vec2 = vec2(id as f32, 0.0);
        var seen: int = 0;
        func step(): bool {
            this.at += vec2(0.25, sqrt(this.at.x));
            for (i in 0..8) { if (this.at.x > (i * 5) as f32) { this.seen += i; } }
            this.seen > 1000000
        }
    }
    func guard(id: int): Guard => Guard(id);
    func patrol(guard: Guard, ticks: int): int {
        for (i in 0..ticks) { guard.step(); await 1fr; }
        guard.seen
    }
    union Effect { none, burn(turns: int, damage: int), stun(turns: int) }
    class Fighter(id: int) { public: var effect: Effect = Effect.none; var hurt: int = id; }
    var kept: list<Fighter> = [Fighter(1)];
    func burn(times: int): int {
        let fighter = kept[0];
        for (i in 0..times) {
            match fighter.effect {
                burn(turns, damage) => { fighter.hurt += damage; fighter.effect = Effect.stun(turns); },
                _ => { fighter.effect = Effect.burn(i, 2); }
            }
        }
        fighter.hurt
    }
    func all(guards: list<Guard>, ticks: int): int {
        var far: int = 0;
        for (i in 0..ticks) { for (guard in guards) { if (guard.step()) { far += 1; } } }
        far
    }
    func fewer(guards: list<Guard>): int {
        var seen: int = 0;
        for (guard in guards) { seen += guard.seen; if (guard.step()) { guards.pop(); } }
        seen
    }
    func slowly(guards: list<Guard>): int {
        var seen: int = 0;
        for (guard in guards) { seen += guard.seen; await 1fr; }
        seen
    }
    class View { public:
        var clip: dynamic = "";
        var time: dynamic = 0.0 as f32;
        func play(clip: text) {
            if (this.clip == clip) return;
            this.clip = clip;
            this.time = 0.0 as f32;
        }
    }
    var shown: dynamic = View();
    func plays(times: int) { for (i in 0..times) { shown.play("run"); } }
    func moves(times: int): dynamic {
        var place: dynamic = vec2(1.0, 2.0);
        for (i in 0..times) { place = place + (0.5, 0.0); }
        place
    }
"#;

/// A machine with compiled code of the profile, and what it runs.
fn compiled(profile: Profile) -> (Vm, Rc<hidl_compiler::Program>) {
    let sources = [Module {
        path: "main.hor",
        source: SOURCE,
    }];
    let output = compile_report(&sources, profile, TypingMode::Checked);
    let program = Rc::new(output.program.expect("no errors"));
    let jit = JitModule::compile(program.clone()).unwrap();
    let mut vm = Vm::from_shared(program.clone(), Limits::default()).unwrap();
    vm.bindings_mut().install_math().unwrap();
    assert!(jit.install(&mut vm));
    (vm, program)
}

/// What scripts of a game do in every tick with values whose type is only known
/// at run time. The first ticks may ask for the memory the later ones use again,
/// which is there again at the end of a tick or a few later.
#[test]
fn calls_and_sums_without_types_use_their_memory_again() {
    // It gives back a few lists in a tick then, and not all that a tick made.
    if std::env::var_os("HIDL_GC_CHECK").is_some() {
        return;
    }
    const TIMES: u64 = 1000;
    for profile in [Profile::Dev, Profile::Release] {
        let (mut vm, program) = compiled(profile);
        let id = |name| program.lookup("main.hor", name).unwrap();
        for name in ["plays", "moves"] {
            let ticks = |vm: &mut Vm, count: u64| {
                let before = ALLOCATIONS.get();
                for _ in 0..count {
                    vm.call(id(name), &[Value::Int(TIMES as i64)]).unwrap();
                    vm.finish_tick().unwrap();
                }
                (ALLOCATIONS.get() - before) / count
            };
            ticks(&mut vm, 200);
            let allocated = ticks(&mut vm, 100);
            assert!(allocated < TIMES / 10, "{profile:?}, {name}: {allocated} in {TIMES}");
        }
    }
}

/// Every routine that waits in each tick goes on in compiled code, and once
/// all have waited a few times a wait asks for no more memory.
#[test]
fn a_wait_goes_back_into_compiled_code_and_allocates_nothing() {
    const GUARDS: u64 = 50;
    const TICKS: u64 = 40;
    for profile in [Profile::Dev, Profile::Release] {
        let (mut vm, program) = compiled(profile);
        let id = |name| program.lookup("main.hor", name).unwrap();
        for n in 0..GUARDS {
            let guard = vm.call(id("guard"), &[Value::Int(n as i64)]).unwrap();
            let waits = vm.call(id("patrol"), &[guard, Value::Int(1000)]);
            assert!(matches!(waits, Err(Trap::Suspended(_))));
        }
        let mut ready = Vec::with_capacity(GUARDS as usize);
        let mut tick = |vm: &mut Vm| {
            vm.advance_timers(1, Duration::ZERO).unwrap();
            ready.clear();
            ready.extend(vm.ready_timers());
            assert_eq!(ready.len(), GUARDS as usize);
            for &h in &ready {
                assert!(matches!(vm.resume(h, Value::Null), Err(Trap::Suspended(_))));
            }
        };
        for _ in 0..TICKS {
            tick(&mut vm);
        }
        let (joined, before) = (vm.joined(), ALLOCATIONS.get());
        for _ in 0..TICKS {
            tick(&mut vm);
        }
        let allocated = ALLOCATIONS.get() - before;
        assert_eq!(vm.joined() - joined, GUARDS * TICKS, "{profile:?}");
        // The queue makes room for the moment all of them wait for, in a few
        // steps for each tick.
        let waits = GUARDS * TICKS;
        assert!(
            allocated < waits / 5,
            "{profile:?}: {allocated} in {waits} waits"
        );
    }
}

/// A `for` walks the list itself where nothing it calls can change it, also in
/// development, and a copy where something can or where it waits.
#[test]
fn a_loop_copies_only_a_list_that_may_change() {
    for profile in [Profile::Dev, Profile::Release] {
        let (_, program) = compiled(profile);
        let copies = |name| {
            let f = &program.mir().functions[program.lookup("main.hor", name).unwrap()];
            let insts = f.blocks.values().flat_map(|b| &b.insts);
            insts.filter(|&&i| f.insts[i].op == Op::ListCopy).count()
        };
        let found = ["all", "fewer", "slowly"].map(copies);
        assert_eq!(found, [0, 1, 1], "{profile:?}");
    }
}

/// A case with values is a new object each time it is written, in the memory of
/// one that is gone.
#[test]
fn writing_a_case_asks_for_no_memory() {
    // A collection is always on its way then, and what is written over while it looks for what is in use stays until it ends.
    if std::env::var_os("HIDL_GC_CHECK").is_some() {
        return;
    }
    const TIMES: i64 = 500;
    for profile in [Profile::Dev, Profile::Release] {
        let (mut vm, program) = compiled(profile);
        let id = |name| program.lookup("main.hor", name).unwrap();
        let mut round = || {
            for _ in 0..200 {
                vm.call(id("burn"), &[Value::Int(TIMES)]).unwrap();
                vm.finish_tick().unwrap();
            }
            ALLOCATIONS.get()
        };
        let before = round();
        let (allocated, cases) = (round() - before, 200 * TIMES as u64);
        assert!(
            allocated < cases / 10,
            "{profile:?}: {allocated} for {cases} cases"
        );
    }
}

/// A game with an editor makes a checkpoint in every tick and keeps hundreds of
/// them, so none may have a copy of the program.
#[test]
fn a_checkpoint_costs_the_same_for_a_large_program() {
    let machine = |functions: usize| {
        let source: String = (0..functions)
            .map(|n| format!("func f{n}(a: int): int {{ if (a > {n}) {{ return a * {n}; }} a + {n} }}\n"))
            .collect();
        let sources = [Module { path: "main.hor", source: &source }];
        let output = compile_report(&sources, Profile::Dev, TypingMode::Checked);
        Vm::with_limits(output.program.expect("no errors"), Limits::default()).unwrap()
    };
    let cost = |vm: &Vm| {
        let kept = vm.checkpoint().unwrap();
        let before = ALLOCATIONS.get();
        let next = vm.checkpoint().unwrap();
        let allocated = ALLOCATIONS.get() - before;
        assert!(Arc::ptr_eq(kept.program(), next.program()) && Arc::ptr_eq(next.program(), vm.shared_program()));
        allocated
    };
    assert_eq!(cost(&machine(3000)), cost(&machine(3)));
}
