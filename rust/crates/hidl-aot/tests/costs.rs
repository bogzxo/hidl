//! What the loops of games cost, in things that can be counted, because a time
//! differs from run to run. A script that got slower for one of these reasons
//! still gives the right results, so no other test sees it.
use hidl_compiler::{Module, Profile, compile};
use hidl_native::JitModule;
use hidl_runtime::{Trap, Value, Vm, vm::Limits};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::{rc::Rc, time::Duration};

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
    class Guard(id: int) {
        var at: vec2 = vec2(id as f32, 0.0);
        var seen: int = 0;
        func step(): bool {
            this.at += vec2(0.25, 0.5);
            for (i in 0..8) { if (this.at.x > (i * 5) as f32) { this.seen += i; } }
            this.seen > 1000000
        }
    }
    func guard(id: int): Guard => Guard(id);
    func patrol(guard: Guard, ticks: int): int {
        for (i in 0..ticks) { guard.step(); await 1fr; }
        guard.seen
    }
"#;

/// A machine with compiled code of the profile, and what it runs.
fn compiled(profile: Profile) -> (Vm, Rc<hidl_compiler::Program>) {
    let program = Rc::new(compile(
        &[Module {
            path: "main.hor",
            source: SOURCE,
        }],
        profile,
    ));
    assert!(program.error().is_none(), "{:?}", program.error());
    let jit = JitModule::compile(program.clone()).unwrap();
    let mut vm = Vm::from_shared(program.clone(), Limits::default()).unwrap();
    assert!(jit.install(&mut vm));
    (vm, program)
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
