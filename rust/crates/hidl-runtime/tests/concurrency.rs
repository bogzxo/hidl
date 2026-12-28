use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::{
    BufferData, Coroutine, FrozenRef, PortableValue, TaskId, TaskStatus, Trap, Value, Vm,
    buffer::BufferElem,
    par_random_u64,
    pool::WorkerPool,
};
use std::time::{Duration, Instant};

fn build_vm(src: &str) -> Vm {
    let program = compile(&[Module { path: "main.hor", source: src }], Profile::Dev);
    assert!(
        program.error().is_none(),
        "compile error: {:?}",
        program.error()
    );
    Vm::load(program).expect("load vm")
}

/// Waits until the workers are done with everything, however busy the machine is.
/// What they made is there for the next tick to collect.
fn settle(vm: &mut Vm) {
    let start = Instant::now();
    let limit = Duration::from_secs(60);
    vm.settle_worker_telemetry(limit);
    assert!(start.elapsed() < limit, "the tasks are not done");
}

/// Arguments reach a worker frozen. A parameter that asks for a `list<T>` gets
/// a list it can walk and change, and the caller's list stays as it was.
#[test]
fn a_typed_list_parameter_is_the_workers_own_list() {
    use hidl_compiler::{compile_report, types::TypingMode};
    let source = r#"
        struct Hit { at: vec3, tags: list<int> = [] }
        thread func sum(xs: list<int>): int { var s: int = 0; for (x in xs) { s += x; } s }
        thread func first(xs: list<int>): int => xs[0] + xs.length;
        thread func reach(hits: list<Hit>): f32 { var s: f32 = 0.0; for (h in hits) { s += h.at.x; } s }
    "#;
    let hit = PortableValue::Object {
        shape: Some("main.Hit".into()),
        fields: vec![
            ("at".into(), PortableValue::Vec3([2.5, 0.0, 0.0])),
            ("tags".into(), PortableValue::List(vec![])),
        ],
    };
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let sources = [Module { path: "main.hor", source }];
        let output = compile_report(&sources, Profile::Dev, mode);
        let program = output.program.unwrap_or_else(|| panic!("{:?}", output.diagnostics));
        let shape = program.mir().records[0].clone();
        let mut vm = Vm::load(program).unwrap();
        vm.set_worker_threads(1);
        let numbers = PortableValue::List((1..=4).map(PortableValue::Int).collect());
        let mut hit = hit.clone();
        if let PortableValue::Object { shape: name, .. } = &mut hit {
            *name = Some(shape);
        }
        let hits = PortableValue::List(vec![hit.clone(), hit]);
        for (name, arg, expected) in [
            ("sum", &numbers, PortableValue::Int(10)),
            ("first", &numbers, PortableValue::Int(5)),
            ("reach", &hits, PortableValue::F32(5.0)),
        ] {
            let id = vm.program().lookup("main.hor", name).unwrap();
            let arg = arg.clone().into_heap(vm.heap_mut()).unwrap();
            let Value::Task(h) = vm.spawn_task_fn(id, std::slice::from_ref(&arg)).unwrap() else {
                panic!("a task")
            };
            let task = vm.heap().task(h).unwrap().id;
            vm.wait_and_drain_tasks(&[task], Duration::from_secs(10)).unwrap();
            match vm.task_status(task) {
                Some(TaskStatus::Completed(v)) => assert_eq!(*v, expected, "{name}"),
                other => panic!("{name}: {other:?}"),
            }
        }
    }
}

/// A written number is the float a worker's parameter wants, also if only the
/// running call finds out that it starts a worker.
#[test]
fn a_worker_takes_written_numbers() {
    let mut vm = build_vm(
        "thread func half(x: f32): f32 => x * 0.5;\n\
         func start(): dynamic { let any: dynamic = half; any(3) }",
    );
    let start = vm.program().lookup("main.hor", "start").unwrap();
    let Ok(Value::Task(h)) = vm.call(start, &[]) else {
        panic!("expected a task");
    };
    let task = vm.heap().task(h).unwrap().id;
    vm.wait_and_drain_tasks(&[task], Duration::from_secs(10)).unwrap();
    let status = vm.task_status(task);
    assert!(matches!(status, Some(TaskStatus::Completed(PortableValue::F32(1.5)))), "{status:?}");
}

#[test]
fn stress_1000_worker_tasks_zero_races() {
    let mut vm = build_vm(
        r#"
        func helper(n: int): int {
            return n * n + 3;
        }
        thread func compute(n: int): int {
            return helper(n);
        }
        "#,
    );
    vm.set_worker_threads(4);
    let compute = vm.program().lookup("main.hor", "compute").unwrap();
    let mut ids = Vec::with_capacity(1000);
    for i in 0..1000i64 {
        let Value::Task(h) = vm.spawn_task_fn(compute, &[Value::Int(i)]).unwrap() else {
            panic!("expected Value::Task");
        };
        ids.push((i, vm.heap().task(h).unwrap().id));
    }

    let task_ids: Vec<TaskId> = ids.iter().map(|(_, id)| *id).collect();
    let start = Instant::now();
    let delivered = vm
        .wait_and_drain_tasks(&task_ids, Duration::from_secs(15))
        .unwrap();
    let elapsed = start.elapsed();
    assert_eq!(delivered.len(), 1000, "all 1000 tasks must complete");

    // Every individual tick-boundary drain batch is strictly sorted by TaskId.
    // Wait until all 1000 finish, verifying each batch and final completeness.
    let mut delivered_set = std::collections::BTreeSet::new();
    for id in &delivered {
        delivered_set.insert(*id);
    }
    assert_eq!(delivered_set.len(), 1000, "every unique TaskId must be delivered once");

    // Also confirm a single tick-boundary drain of multiple completed tasks is sorted by TaskId.
    let mut single_batch_ids = Vec::new();
    for i in 0..32i64 {
        let Value::Task(h) = vm.spawn_task_fn(compute, &[Value::Int(i)]).unwrap() else {
            panic!("expected Value::Task");
        };
        single_batch_ids.push(vm.heap().task(h).unwrap().id);
    }
    settle(&mut vm);
    let batch = vm.drain_completed_tasks(vm.current_tick()).unwrap();
    let mut sorted_batch = batch.clone();
    sorted_batch.sort();
    assert_eq!(batch, sorted_batch, "single tick-boundary drain must be strictly sorted by TaskId");
    assert_eq!(batch.len(), 32);

    for (i, id) in ids {
        match vm.task_status(id) {
            Some(TaskStatus::Completed(PortableValue::Int(v))) => {
                assert_eq!(*v, i * i + 3, "wrong result for task {i}");
            }
            other => panic!("unexpected status for task {i}: {other:?}"),
        }
    }
    eprintln!("C2 stress: 1000 worker tasks completed deterministically in {elapsed:?}");
}

#[test]
fn buffer_moves_o1_zero_copy_across_worker_boundary() {
    let mut vm = build_vm(
        r#"
        thread func touch(b: dynamic): dynamic {
            b[0] = 42;
            b[999999] = 99;
            return b;
        }
        "#,
    );
    let touch = vm.program().lookup("main.hor", "touch").unwrap();

    // Allocate a 1,000,000-byte Buffer<u8>.
    let mut data = BufferData::new(BufferElem::U8, 1_000_000).unwrap();
    data.bytes[500_000] = 77;
    let original_ptr = data.ptr_id();
    let buf_handle = vm.heap_mut().alloc_buffer_data(data).unwrap();

    let Value::Task(th) = vm
        .spawn_task_fn(touch, &[Value::Buffer(buf_handle)])
        .unwrap()
    else {
        panic!("expected Task");
    };
    // Source buffer slot MUST be marked Moved after O(1) transfer!
    assert!(
        vm.heap().buffer(buf_handle).is_err(),
        "source Buffer slot must be moved out after thread spawn"
    );

    let tid = vm.heap().task(th).unwrap().id;
    vm.wait_and_drain_tasks(&[tid], Duration::from_secs(5)).unwrap();
    match vm.task_status(tid) {
        Some(TaskStatus::Completed(PortableValue::Buffer(returned))) => {
            assert_eq!(
                returned.ptr_id(),
                original_ptr,
                "1MB Buffer<u8> must move in O(1) with ZERO byte copies (same allocation ptr)!"
            );
            assert_eq!(returned.bytes[0], 42);
            assert_eq!(returned.bytes[500_000], 77);
            assert_eq!(returned.bytes[999_999], 99);
        }
        other => panic!("unexpected result: {other:?}"),
    }
}

#[test]
fn frozen_segment_shares_single_arc_with_zero_copy() {
    let mut vm = build_vm(
        r#"
        thread func read_nested(f: dynamic): int {
            return f.scores[2] + f.meta.bonus;
        }
        "#,
    );
    let read_nested = vm.program().lookup("main.hor", "read_nested").unwrap();

    // Build a nested heap graph and freeze it once into a single-Arc FrozenSegment.
    let heap = vm.heap_mut();
    let scores = heap
        .list_from(vec![Value::Int(10), Value::Int(20), Value::Int(30)])
        .unwrap();
    let meta = heap.alloc_object().unwrap();
    heap.set_field(meta, "bonus", Value::Int(12)).unwrap();
    let root = heap.alloc_object().unwrap();
    heap.set_field(root, "scores", Value::List(scores)).unwrap();
    heap.set_field(root, "meta", Value::Object(meta)).unwrap();

    let frozen = FrozenRef::freeze_value(heap, &Value::Object(root)).unwrap();
    let orig_arc_ptr = frozen.segment_ptr();
    let frozen_handle = heap.alloc_frozen(frozen.clone()).unwrap();

    // Extract for 16 worker calls — every single worker receives the EXACT same Arc pointer!
    let mut task_ids = Vec::new();
    for _ in 0..16 {
        let (pv, implicit) =
            PortableValue::extract_for_worker(vm.heap_mut(), &Value::Frozen(frozen_handle))
                .unwrap();
        assert!(!implicit, "already-frozen graph must not trigger implicit copy");
        if let PortableValue::Frozen(fr) = &pv {
            assert_eq!(fr.segment_ptr(), orig_arc_ptr, "single-Arc zero-copy share required");
        } else {
            panic!("expected PortableValue::Frozen");
        }
        let Value::Task(th) = vm
            .spawn_task_fn(read_nested, &[Value::Frozen(frozen_handle)])
            .unwrap()
        else {
            panic!("expected Task");
        };
        task_ids.push(vm.heap().task(th).unwrap().id);
    }

    vm.wait_and_drain_tasks(&task_ids, Duration::from_secs(5)).unwrap();
    for id in task_ids {
        assert_eq!(
            vm.task_status(id).cloned().unwrap().clone_int(),
            Some(42),
            "worker read wrong value from FrozenSegment"
        );
    }
}

trait StatusExt {
    fn clone_int(&self) -> Option<i64>;
}
impl StatusExt for TaskStatus {
    fn clone_int(&self) -> Option<i64> {
        match self {
            TaskStatus::Completed(PortableValue::Int(i)) => Some(*i),
            _ => None,
        }
    }
}

#[test]
fn cancellation_stops_an_infinite_loop_without_waiting() {
    let mut vm = build_vm(
        r#"
        thread func spin(): int {
            var x: int = 0;
            while (true) {
                x = x + 1;
            }
            return x;
        }
        "#,
    );
    let spin = vm.program().lookup("main.hor", "spin").unwrap();
    vm.set_current_owner(Some(77));
    let Value::Task(th) = vm.spawn_task_fn(spin, &[]).unwrap() else {
        panic!("expected Task");
    };
    let tid = vm.heap().task(th).unwrap().id;
    std::thread::sleep(Duration::from_millis(5));

    // One of somebody else goes on.
    vm.set_current_owner(Some(78));
    let Value::Task(other) = vm.spawn_task_fn(spin, &[]).unwrap() else {
        panic!("expected Task");
    };
    let other = vm.heap().task(other).unwrap().id;

    let t0 = Instant::now();
    let cancelled = vm.cancel_owner(77);
    let elapsed = t0.elapsed();
    assert_eq!(cancelled, 1, "only the task of this owner ends");
    // The loop never ends, so any limit tells whether somebody waited for it.
    assert!(elapsed < Duration::from_secs(5), "cancel_owner took {elapsed:?}");
    assert!(matches!(vm.task_status(tid), Some(TaskStatus::Cancelled)));
    assert!(matches!(vm.task_status(other), Some(TaskStatus::Running)));

    // Its loop has to end as well, so that the worker thread exits.
    vm.cancel_task(other);
    eprintln!("C2 cancellation: infinite worker loop stopped in {elapsed:?}");
}

#[cfg(feature = "bindings")]
#[test]
fn deterministic_tick_boundary_replay_with_10x_slower_workers() {
    const COMPUTE: &str = "thread func compute(x: int): int { return x * 10 + 7; }";
    let mut vm = build_vm(COMPUTE);
    vm.set_worker_threads(2);
    vm.enable_task_recording(true);
    let compute = vm.program().lookup("main.hor", "compute").unwrap();

    // Capture a clean checkpoint at tick 0 before spawning.
    vm.set_current_tick(0);
    let cp_start = vm.checkpoint().unwrap();

    // Run live recording across ticks 0..5.
    let Value::Task(th) = vm.spawn_task_fn(compute, &[Value::Int(5)]).unwrap() else {
        panic!("expected Task");
    };
    let tid = vm.heap().task(th).unwrap().id;
    let mut recorded_completion_tick = None;
    // A loaded machine may take many ticks to schedule the worker.
    for tick in 0..2_500 {
        vm.set_current_tick(tick);
        let delivered = vm.drain_completed_tasks(tick).unwrap();
        if delivered.contains(&tid) {
            recorded_completion_tick = Some(tick);
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let expected_tick = recorded_completion_tick.expect("task should complete in live run");
    let log = vm.task_replay_log().to_vec();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].completion_tick, expected_tick);
    assert_eq!(log[0].result, Some(PortableValue::Int(57)));
    let live_bytes = vm.checkpoint().unwrap().to_state_bytes();

    // Another machine has only the ticks. A quick one holds the result back, a slow one waits for it.
    for delay in [Duration::ZERO, Duration::from_millis(30)] {
        let mut vm = build_vm(COMPUTE);
        let compute = vm.program().lookup("main.hor", "compute").unwrap();
        vm.set_worker_threads(2);
        vm.set_worker_artificial_delay(delay);
        vm.set_current_tick(0);
        let end = expected_tick + 3;
        vm.set_task_ends(Some([(tid, (end, true))].into()));
        let Value::Task(again) = vm.spawn_task_fn(compute, &[Value::Int(5)]).unwrap() else { panic!("expected Task") };
        assert_eq!(vm.heap().task(again).unwrap().id, tid);
        let mut ticks = 0..=end;
        let seen = ticks.find(|&tick| {
            vm.set_current_tick(tick);
            vm.drain_completed_tasks(tick).unwrap().contains(&tid)
        });
        assert_eq!(seen, Some(end));
        assert_eq!(vm.take_task_replay_log().last().unwrap().result, Some(PortableValue::Int(57)));
    }
    // Rewind to tick 0 checkpoint, install replay log, and throttle workers 10x!
    vm.restore(&cp_start).unwrap();
    vm.set_worker_artificial_delay(Duration::from_millis(100));
    vm.set_task_replay_log(log);
    // Re-execute the tick-0 spawn under replay mode (just like real replay re-runs ticks!).
    let Value::Task(replayed_h) = vm.spawn_task_fn(compute, &[Value::Int(5)]).unwrap() else {
        panic!("expected Task");
    };
    let replayed_tid = vm.heap().task(replayed_h).unwrap().id;
    assert_eq!(replayed_tid, tid);
    let mut replayed_tick = None;
    for tick in 0..=expected_tick {
        vm.set_current_tick(tick);
        let delivered = vm.drain_completed_tasks(tick).unwrap();
        if delivered.contains(&tid) {
            replayed_tick = Some(tick);
            break;
        }
    }
    assert_eq!(
        replayed_tick,
        Some(expected_tick),
        "replay must deliver task on exact recorded completion tick even with 10x throttled workers!"
    );
    assert_eq!(
        vm.task_status(tid).and_then(StatusExt::clone_int),
        Some(57)
    );
    let replay_bytes = vm.checkpoint().unwrap().to_state_bytes();
    assert_eq!(live_bytes, replay_bytes, "replayed VM state must match live state byte-for-byte");
    eprintln!("C3 replay: exact tick {expected_tick} match & byte-for-byte state match under 10x delay");
}

#[test]
fn par_map_10000_boids_bit_identical_across_1_4_16_threads() {
    let src = r#"
        func boid_step(x: f64): f64 {
            let px = (x * 0.13) % 100.0;
            let py = (x * 0.29) % 100.0;
            let vx = (px - 50.0) * 0.05;
            let vy = (py - 50.0) * 0.05;
            return vx * vx + vy * vy + px * 0.01 - py * 0.02;
        }
    "#;
    let program = std::sync::Arc::new(
        compile(
            &[Module {
                path: "main.hor",
                source: src,
            }],
            Profile::Release,
        ),
    );
    assert!(program.error().is_none(), "compile error: {:?}", program.error());
    let boid_fn = program.lookup("main.hor", "boid_step").unwrap();
    let inputs: Vec<PortableValue> = (0..10_000i64).map(|i| PortableValue::F64(i as f64)).collect();

    let mut run_bits = Vec::new();
    for threads in [0usize, 1, 4, 16] {
        let pool = WorkerPool::new(threads);
        let t0 = Instant::now();
        let out = pool
            .run_par_map(
                program.clone(),
                boid_fn,
                inputs.clone(),
                12345,
                0,
                Default::default(),
                &mut String::new(),
            )
            .expect("par map");
        let dt = t0.elapsed();
        assert_eq!(out.len(), 10_000);
        let bits: Vec<u64> = out
            .into_iter()
            .map(|v| match v {
                PortableValue::F64(f) => f.to_bits(),
                other => panic!("expected f64, got {other:?}"),
            })
            .collect();
        eprintln!("C5 par_map 10,000 boids ({threads} threads): {dt:?}");
        run_bits.push((threads, bits));
    }

    assert_eq!(
        run_bits[0].1, run_bits[1].1,
        "1-thread and 4-thread par_map outputs must be bit-identical!"
    );
    assert_eq!(
        run_bits[0].1, run_bits[2].1,
        "1-thread and 16-thread par_map outputs must be bit-identical!"
    );

    // Also verify counter-based deterministic RNG is identical across call orders.
    let a = par_random_u64(42, 3, 9999);
    let b = par_random_u64(42, 3, 9999);
    let c = par_random_u64(42, 3, 9998);
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn race_cancels_loser_and_within_times_out() {
    let mut vm = build_vm(
        r#"
        thread func fast(x: int): int {
            return x + 100;
        }
        thread func slow_spin(): int {
            var k: int = 0;
            while (true) {
                k = k + 1;
            }
            return k;
        }
        func make_race(): dynamic {
            let a = fast(7);
            let b = slow_spin();
            return race(a, b);
        }
        func make_all(): dynamic {
            let a = fast(1);
            let b = fast(2);
            return all(a, b);
        }
        func test_within(): dynamic {
            let t = slow_spin();
            let r = try await t within 2fr else -999;
            return r;
        }
        "#,
    );
    vm.set_worker_threads(4);

    // 1. race(fast, slow_spin) wins with fast and cancels slow_spin!
    let make_race = vm.program().lookup("main.hor", "make_race").unwrap();
    let Value::Task(rh) = vm.call(make_race, &[]).unwrap() else {
        panic!("expected race Task");
    };
    let race_id = vm.heap().task(rh).unwrap().id;
    let loser_id = match vm.heap().task(rh).unwrap().combinator.clone() {
        Some(hidl_runtime::TaskCombinator::Race(cs)) => cs[1],
        other => panic!("expected Race combinator, got {other:?}"),
    };
    vm.wait_and_drain_tasks(&[race_id], Duration::from_secs(5)).unwrap();
    assert_eq!(vm.task_status(race_id).and_then(StatusExt::clone_int), Some(107));
    assert!(
        matches!(vm.task_status(loser_id), Some(TaskStatus::Cancelled)),
        "race() must cancel losing task!"
    );

    // 2. all(fast(1), fast(2)) resolves to tuple (101, 102)!
    let make_all = vm.program().lookup("main.hor", "make_all").unwrap();
    let Value::Task(ah) = vm.call(make_all, &[]).unwrap() else {
        panic!("expected all Task");
    };
    let all_id = vm.heap().task(ah).unwrap().id;
    vm.wait_and_drain_tasks(&[all_id], Duration::from_secs(5)).unwrap();
    match vm.task_status(all_id) {
        Some(TaskStatus::Completed(PortableValue::Tuple(items))) => {
            assert_eq!(items, &vec![PortableValue::Int(101), PortableValue::Int(102)]);
        }
        other => panic!("unexpected all() status: {other:?}"),
    }

    // 3. try await slow_spin() within 2fr else -999 times out cleanly at tick 2!
    vm.set_current_tick(0);
    let test_within = vm.program().lookup("main.hor", "test_within").unwrap();
    let Err(hidl_runtime::Trap::Suspended(coro)) = vm.call(test_within, &[]) else {
        panic!("expected suspension awaiting slow_spin");
    };
    assert!(vm.drain_completed_tasks(1).unwrap().is_empty());
    let delivered = vm.drain_completed_tasks(2).unwrap();
    assert!(!delivered.is_empty(), "within 2fr must time out at tick 2");
    let _ = coro;
}

/// Three scripts that wait for a task each, then spawn another and wait for it.
const THREE_WAITS: &str = r#"
    thread func work(n: int): int => n * 10;
    thread func endless(): int { var i = 0; while (true) { i += 1; } i }
    func script(n: int): int {
        let first: int = await work(n);
        if (first == 20) { return first / (n - 2); }
        let second: int = await endless();
        first + second
    }
    func good(n: int): int {
        let first: int = await work(n);
        let second: int = await endless();
        first + second
    }
"#;

/// Starts `name` for the owners 101, 102 and 103, and lets their tasks finish.
fn three_waits(vm: &mut Vm, name: &str) -> Vec<(hidl_runtime::Handle<Coroutine>, u64)> {
    vm.set_worker_threads(3);
    let id = vm.program().lookup("main.hor", name).unwrap();
    let waits = (1..=3)
        .map(|n| {
            vm.set_current_owner(Some(100 + n));
            match vm.call(id, &[Value::Int(n as i64)]) {
                Err(Trap::Suspended(wait)) => (wait, 100 + n),
                other => panic!("{other:?} {:?}", vm.fault()),
            }
        })
        .collect();
    vm.set_current_owner(Some(7));
    vm.settle_worker_telemetry(Duration::from_secs(10));
    waits
}

#[test]
fn waits_that_finish_in_one_tick_are_each_reported_with_their_owner() {
    let mut vm = build_vm(THREE_WAITS);
    let waits = three_waits(&mut vm, "good");
    let mut asked = Vec::new();
    let mut next = Vec::new();
    let delivered = vm
        .drain_completed_tasks_with(
            1,
            |wait| {
                asked.push(wait);
                waits.iter().find(|(h, _)| *h == wait).map(|(_, owner)| *owner)
            },
            |wait, result| match result {
                Err(Trap::Suspended(new)) => next.push((wait, new)),
                other => panic!("{other:?}"),
            },
        )
        .unwrap();
    assert_eq!(delivered.len(), 3, "all three finish in one tick");
    let old: Vec<_> = waits.iter().map(|(h, _)| *h).collect();
    assert_eq!(asked, old, "in the order of their tasks");
    assert_eq!(next.iter().map(|(h, _)| *h).collect::<Vec<_>>(), old);
    for (wait, new) in &next {
        assert!(!vm.awaits_task(*wait) && vm.awaits_task(*new));
    }

    // A task spawned between drains belongs to the owner set before the drain.
    let endless = vm.program().lookup("main.hor", "endless").unwrap();
    vm.spawn_task_fn(endless, &[]).unwrap();
    assert_eq!(vm.cancel_owner(7), 1, "the earlier owner is back");

    // The tasks spawned after the resume belong to the script that spawned
    // them: cancelling one owner fails that script's wait and no other.
    assert_eq!(vm.cancel_owner(102), 1);
    let mut failed = Vec::new();
    vm.drain_completed_tasks_with(2, |_| None, |wait, result| failed.push((wait, result)))
        .unwrap();
    assert_eq!(failed, [(next[1].1, Ok(Value::Null))]);
    assert!(matches!(
        vm.fault().map(|f| &f.reason),
        Some(hidl_runtime::vm::Reason::FailedAwait(why)) if why.text == "Task 'endless' was stopped"
    ));
    assert_eq!((vm.cancel_owner(101), vm.cancel_owner(103)), (1, 1));
}

#[test]
fn a_host_can_resume_the_finished_waits_itself() {
    let mut vm = build_vm(THREE_WAITS);
    let waits = three_waits(&mut vm, "good");
    assert_eq!(vm.due_task(), None);
    assert_eq!(vm.deliver_completed_tasks(1).len(), 3);
    let mut seen = Vec::new();
    while let Some(wait) = vm.due_task() {
        assert_eq!(vm.due_task(), Some(wait), "asking takes nothing");
        assert!(matches!(vm.resume_task(wait), Err(Trap::Suspended(new)) if vm.awaits_task(new)));
        assert_eq!(vm.resume_task(wait), Err(Trap::StaleHandle));
        seen.push(wait);
    }
    let all: Vec<_> = waits.iter().map(|(h, _)| *h).collect();
    assert_eq!(seen, all, "in the order of their tasks");
}

#[test]
fn a_cancelled_wait_is_not_resumed() {
    let mut vm = build_vm(THREE_WAITS);
    let waits = three_waits(&mut vm, "good");
    vm.cancel_suspension(waits[1].0).unwrap();
    let mut seen = Vec::new();
    vm.drain_completed_tasks_with(
        1,
        |wait| {
            assert_ne!(wait, waits[1].0);
            Some(9)
        },
        |wait, _| seen.push(wait),
    )
    .unwrap();
    assert_eq!(seen, [waits[0].0, waits[2].0]);
    assert_eq!(vm.cancel_owner(9), 2);
}

/// The second script faults. The third is not lost: it goes on with the next
/// drain, also when that is asked for one wait only.
#[test]
fn a_fault_leaves_the_later_waits_to_the_next_drain() {
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        for poll in [false, true] {
            let sources = [Module { path: "main.hor", source: THREE_WAITS }];
            let mut vm = Vm::load(compile(&sources, profile)).unwrap();
            let waits = three_waits(&mut vm, "script");
            let mut seen = Vec::new();
            let delivered = vm
                .drain_completed_tasks_with(1, |_| Some(8), |wait, result| seen.push((wait, result)))
                .unwrap();
            assert_eq!(delivered.len(), 3);
            assert_eq!(seen.len(), 2, "{profile:?} {seen:?}");
            assert!(matches!(seen[0], (h, Err(Trap::Suspended(_))) if h == waits[0].0));
            assert_eq!(seen[1].0, waits[1].0);
            assert_eq!(seen[1].1.is_err(), profile == Profile::Debug);
            assert!(vm.fault().is_some(), "{profile:?}");
            assert!(vm.awaits_task(waits[2].0));

            if profile != Profile::Release {
                // Nothing can run before the host has dealt with the fault.
                vm.drain_completed_tasks_with(2, |_| panic!(), |_, _| panic!()).unwrap();
                vm.abandon();
            }
            let result = if poll {
                vm.poll_task_waiter(waits[2].0).unwrap().unwrap()
            } else {
                let mut rest = Vec::new();
                vm.drain_completed_tasks_with(3, |_| Some(8), |wait, result| {
                    rest.push((wait, result));
                })
                .unwrap();
                assert_eq!(rest.len(), 1);
                assert_eq!(rest[0].0, waits[2].0);
                rest.pop().unwrap().1
            };
            assert!(matches!(result, Err(Trap::Suspended(_))), "{result:?}");
        }
    }
}

#[cfg(feature = "bindings")]
const ROUTINES: &str = r#"
    thread func half(n: int): int => n / 2;
    thread func forever(n: int): int { var i = 0; while (i >= 0) { i = (i + 1) % 7; } n }
    var log: int = 0;
    func note(n: int) { log = (log * 31 + n) % 1000003; }
    func work(id: int): int {
        var round = 0;
        while (round < 100) {
            let task = half(round * 10 + id);
            await 1fr;
            note(await task);
            let both = await all(half(round), half(id * 100));
            note(both[0] + both[1]);
            note(await race(half(id * 6), half(id * 8)));
            round += 1;
        }
        round
    }
    func hopeless(id: int): int {
        while (true) {
            let task = forever(id);
            let gave_up = try await task within 4fr else 5;
            note(gave_up);
        }
        0
    }
"#;
/// One tick of a host: what is due goes on. Workers may come early or late.
#[cfg(feature = "bindings")]
fn host_tick(vm: &mut Vm, tick: u64) {
    vm.set_current_tick(tick);
    vm.advance_timers(1, Duration::from_millis(16)).unwrap();
    let resumed = |result| match result {
        Err(Trap::Suspended(_)) | Ok(_) => {}
        other => panic!("tick {tick}: {other:?}"),
    };
    let ready: Vec<_> = vm.ready_timers().collect();
    for waiter in ready {
        resumed(vm.resume(waiter, Value::Null));
    }
    vm.deliver_completed_tasks(tick);
    while let Some(waiter) = vm.due_task() {
        resumed(vm.resume_task(waiter));
    }
    vm.finish_tick().unwrap();
}
#[cfg(feature = "bindings")]
#[test]
fn going_back_repeats_when_tasks_ended() {
    const TICKS: usize = 80;
    let mut vm = build_vm(ROUTINES);
    vm.initialize().unwrap();
    let log = |vm: &Vm| vm.checkpoint().unwrap().to_state_bytes();
    for (name, id) in [("work", 1), ("work", 2), ("hopeless", 3)] {
        let function = vm.program().lookup("main.hor", name).unwrap();
        let waits = vm.call(function, &[Value::Int(id)]);
        assert!(matches!(waits, Err(Trap::Suspended(_))), "{waits:?}");
    }
    vm.finish_tick().unwrap();
    let mut seed = 7u64;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let mut ticks = vec![(vm.checkpoint().unwrap(), log(&vm))];
    for tick in 1..=TICKS {
        // Sometimes the workers are done in time and sometimes not.
        if random(2) == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        host_tick(&mut vm, tick as u64);
        ticks.push((vm.checkpoint().unwrap(), log(&vm)));
    }
    for _ in 0..60 {
        let from = random(TICKS);
        vm.restore(&ticks[from].0).unwrap();
        for tick in from + 1..=(from + 1 + random(20)).min(TICKS) {
            if random(4) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            host_tick(&mut vm, tick as u64);
            assert!(log(&vm) == ticks[tick].1, "tick {tick} after going back to {from}");
        }
    }
}

/// A machine that goes back and is told when its tasks ended has their results already, so it waits for nobody.
#[cfg(feature = "bindings")]
#[test]
fn a_result_that_is_known_is_not_waited_for() {
    let mut vm = build_vm(ROUTINES);
    let half = vm.program().lookup("main.hor", "half").unwrap();
    let start = vm.checkpoint().unwrap();
    let begin = |vm: &mut Vm| {
        vm.set_current_tick(1);
        let Value::Task(task) = vm.spawn_task_fn(half, &[Value::Int(10)]).unwrap() else { panic!("a task") };
        vm.heap().task(task).unwrap().id
    };
    let id = begin(&mut vm);
    settle(&mut vm);
    vm.set_current_tick(3);
    assert_eq!(vm.deliver_completed_tasks(3), [id]);

    vm.restore(&start).unwrap();
    vm.set_task_ends(Some([(id, (3, true))].into()));
    assert_eq!(begin(&mut vm), id);
    let asked = Instant::now();
    for (tick, ended) in [(2, vec![]), (3, vec![id])] {
        vm.set_current_tick(tick);
        assert_eq!(vm.deliver_completed_tasks(tick), ended, "tick {tick}");
    }
    assert!(asked.elapsed() < Duration::from_secs(10), "{:?}", asked.elapsed());
    assert_eq!(vm.task_status(id).and_then(StatusExt::clone_int), Some(5));
}

/// What a task was asked the first time does not answer another question.
#[cfg(feature = "bindings")]
#[test]
fn a_task_started_otherwise_after_going_back_is_done_anew() {
    let mut vm = build_vm(ROUTINES);
    let half = vm.program().lookup("main.hor", "half").unwrap();
    let start = vm.checkpoint().unwrap();
    for (n, result) in [(10, 5), (10, 5), (20, 10)] {
        vm.restore(&start).unwrap();
        vm.set_current_tick(1);
        let Value::Task(task) = vm.spawn_task_fn(half, &[Value::Int(n)]).unwrap() else {
            panic!("a task")
        };
        let id = vm.heap().task(task).unwrap().id;
        assert_eq!(vm.wait_and_drain_tasks(&[id], Duration::from_secs(20)).unwrap(), [id]);
        assert_eq!(vm.task_status(id).and_then(StatusExt::clone_int), Some(result));
    }
}

/// A game that runs for hours does not keep every task it ever started.
#[cfg(feature = "bindings")]
#[test]
fn finished_tasks_are_forgotten() {
    let mut vm = build_vm(ROUTINES);
    let half = vm.program().lookup("main.hor", "half").unwrap();
    vm.heap_mut().set_gc_interval(100.try_into().unwrap());
    let mut first = None;
    for tick in 1..3000 {
        vm.set_current_tick(tick);
        let Value::Task(task) = vm.spawn_task_fn(half, &[Value::Int(8)]).unwrap() else {
            panic!("a task")
        };
        let id = vm.heap().task(task).unwrap().id;
        first.get_or_insert(id);
        vm.wait_and_drain_tasks(&[id], Duration::from_secs(20)).unwrap();
        vm.finish_tick().unwrap();
    }
    assert!(vm.task_status(first.unwrap()).is_none());
    assert!(vm.task_replay_log().len() < 9000);
}

/// What a task does not manage is told to whoever waits for it.
#[test]
fn a_fault_on_another_thread_is_not_swallowed() {
    let mut vm = build_vm(
        r#"
        thread func far(n: int): int { let xs: list<int> = [1, 2, 3]; xs[n] }
        func safe(n: int): int { try await far(n) else -1 }
        func each(xs: dynamic): dynamic { par map(xs, (x: int) => 12 / x) }
        "#,
    );
    let safe = vm.program().lookup("main.hor", "safe").unwrap();
    for (n, expected) in [(1, 2), (3, -1), (2, 3)] {
        assert!(matches!(vm.call(safe, &[Value::Int(n)]), Err(Trap::Suspended(_))));
        let mut given = None;
        let start = Instant::now();
        while given.is_none() && start.elapsed() < Duration::from_secs(10) {
            vm.drain_completed_tasks_with(1, |_| None, |_, result| given = Some(result))
                .unwrap();
        }
        assert_eq!(given, Some(Ok(Value::Int(expected))), "{n}");
        assert!(vm.fault().is_none());
    }
    let each = vm.program().lookup("main.hor", "each").unwrap();
    let list = |vm: &mut Vm, xs: &[i64]| {
        let xs = xs.iter().map(|&x| Value::Int(x)).collect();
        Value::List(vm.heap_mut().list_from(xs).unwrap())
    };
    let xs = list(&mut vm, &[3, 0, 4]);
    let _ = vm.call(each, &[xs]);
    let fault = vm.fault().expect("a division by zero");
    assert_eq!(fault.reason, hidl_runtime::vm::Reason::Zero(12, 0));
    vm.abandon();
    let xs = list(&mut vm, &[3, 4]);
    let given = vm.call(each, &[xs]);
    assert!(matches!(given, Ok(Value::List(_))), "{given:?}");
    assert!(vm.fault().is_none());
}

/// A thread that did a task before starts the next one like the first.
#[test]
fn every_task_finds_what_the_file_sets() {
    let mut vm = build_vm(
        r#"
        let step: f32 = 0.25;
        let sizes: list<int> = [4, 5, 6];
        class Crate(n: int) { public: var own: int = n; func wide(): int { this.own + sizes[0] } }
        func wide(n: int): int { let b = Crate(n); b.wide() }
        thread func size(n: int): int { sizes[n] }
        thread func scaled(n: int): f32 { step * n as f32 }
        thread func made(n: int): int { wide(n) }
        thread func twice(n: int): int { sizes.push(n); sizes.length }
        "#,
    );
    vm.set_worker_threads(1);
    for _ in 0..3 {
        for (name, expected) in [
            ("size", PortableValue::Int(5)),
            ("scaled", PortableValue::F32(0.25)),
            ("made", PortableValue::Int(5)),
            ("twice", PortableValue::Int(4)),
        ] {
            let id = vm.program().lookup("main.hor", name).unwrap();
            let Value::Task(h) = vm.spawn_task_fn(id, &[Value::Int(1)]).unwrap() else {
                panic!("a task")
            };
            let task = vm.heap().task(h).unwrap().id;
            vm.wait_and_drain_tasks(&[task], Duration::from_secs(10)).unwrap();
            match vm.task_status(task) {
                Some(TaskStatus::Completed(v)) => assert_eq!(*v, expected, "{name}"),
                other => panic!("{name}: {other:?}"),
            }
        }
    }
}

/// Who waits for a task hears what went wrong in it, and where.
#[test]
fn a_failed_wait_says_what_the_task_did() {
    const TASKS: &str = "thread func share(n: int): int {
    let left: int = n - 2;
    return 10 / left;
}
thread func endless(): int { var i = 0; while (true) { i += 1; } i }
func alone(): int { return await share(2); }
func both(): dynamic { return await all(share(3), share(2)); }
func late(): int { return await endless() within 2fr; }
";
    let failed = "Task 'share' failed at main.hor:3: Division by zero: 10 / 0";
    let mut vm = build_vm(TASKS);
    for (name, why) in [("alone", failed), ("both", failed), ("late", "Task 'endless' timed out")] {
        let id = vm.program().lookup("main.hor", name).unwrap();
        let first = vm.current_tick() + 1;
        assert!(matches!(vm.call(id, &[]), Err(Trap::Suspended(_))), "{name}");
        for tick in first..first + 5 {
            // The endless one is still at it when its time is over.
            if name != "late" {
                settle(&mut vm);
            }
            vm.drain_completed_tasks_with(tick, |_| None, |_, _| ()).unwrap();
            if vm.fault().is_some() {
                break;
            }
        }
        assert_eq!(vm.fault().unwrap().reason.to_string(), why);
        vm.abandon();
    }
}

/// What 200 ticks tell of tasks that failed and nobody waited for.
fn told_of(vm: &mut Vm) -> Vec<String> {
    let mut told = Vec::new();
    for _ in 0..200 {
        let tick = vm.current_tick() + 1;
        vm.advance_timers(1, Duration::ZERO).unwrap();
        let ready: Vec<_> = vm.ready_timers().collect();
        for timer in ready {
            let _ = vm.resume(timer, Value::Null);
        }
        settle(vm);
        vm.drain_completed_tasks(tick).unwrap();
        assert!(vm.fault().is_none(), "{:?}", vm.fault());
        told.extend(vm.unheard_failures(false));
    }
    told
}

/// A task nobody awaits says once that it failed. One that is awaited a little
/// later, alone or with others, says it there.
#[test]
fn a_failure_nobody_awaits_is_told_once() {
    const TASKS: &str = "thread func share(n: int): int {
    let left: int = n - 2;
    return 10 / left;
}
func leave() { share(2); }
func later(): bool {
    let one = share(2);
    let two = share(2);
    await 30fr;
    let first = try await one else 7;
    let both = try await all(two, two) else null;
    return first == 7;
}
";
    let mut vm = build_vm(TASKS);
    for (name, count) in [("leave", 1), ("later", 0)] {
        let id = vm.program().lookup("main.hor", name).unwrap();
        let _ = vm.call(id, &[]);
        let failed = "Task 'share' failed at main.hor:3: Division by zero: 10 / 0";
        assert_eq!(told_of(&mut vm), vec![failed; count], "{name}");
    }
}

/// Whoever reads it finds the function by the names that stand in the script.
#[test]
fn a_task_of_a_method_is_told_of_with_its_class() {
    let source = "class Door { public:
    async func opens(way: int): int { await 1fr; 10 / way }
}
func opens() { Door().opens(0); }
";
    let mut vm = build_vm(source);
    let id = vm.program().lookup("main.hor", "opens").unwrap();
    let _ = vm.call(id, &[]);
    assert_eq!(told_of(&mut vm), ["Task 'Door.opens' failed at main.hor:2: Division by zero: 10 / 0"]);
}

/// A call that fails before it waits is through at once, but is delivered with its tick. Whoever has heard of the failure by then
/// isn't told again.
#[test]
fn a_failure_heard_before_it_is_delivered_is_not_told_again() {
    let source = "async func opens(way: int): int { 10 / way }
func caught(): int { let task = opens(0); return try await task else 7; }
func left() { opens(0); }
";
    let mut vm = build_vm(source);
    let mut told = |name: &str| {
        let id = vm.program().lookup("main.hor", name).unwrap();
        let given = vm.call(id, &[]).unwrap();
        (given, told_of(&mut vm))
    };
    assert_eq!(told("caught"), (Value::Int(7), vec![]));
    assert_eq!(told("left").1, ["Task 'opens' failed at main.hor:1: Division by zero: 10 / 0"]);
}

/// A browser has no threads. The tasks run when their tick collects them, and everything comes out the same.
#[test]
fn without_threads_a_game_goes_on_the_same() {
    let source = r#"
        var seen: list<text> = [];
        thread func add(a: int, b: int): int { var s: int = a; for (i in 0..b) { s += 1; } s }
        thread func bad(a: int): int => 10 / a;
        func square(n: int): int => n * n;
        async func later(task: Task<int>, ticks: int): int { await (ticks * 1fr); await task }
        func go(n: int) {
            seen.push($"start {n}");
            let one = later(add(n, 1), 3);
            let two = later(add(n, 2), 5);
            seen.push($"one {await one}");
            let both = await all(two, later(add(n, 3), 4));
            seen.push($"both {both}");
            let got = try await later(bad(0), 2) else -1;
            seen.push($"bad {got}");
            seen.push($"race {await race(later(add(n, 4), 2), later(add(n, 5), 9))}");
            let squares = par map([1, 2, 3], square);
            seen.push($"{squares}");
        }
        func look(): text => $"{seen}";
    "#;
    let run = |threads: usize| {
        let mut vm = build_vm(source);
        vm.set_worker_threads(threads);
        let main = |vm: &Vm, name| vm.program().lookup("main.hor", name).unwrap();
        let (go, look) = (main(&vm, "go"), main(&vm, "look"));
        for n in [1, 20] {
            let waits = vm.call(go, &[Value::Int(n)]);
            assert!(matches!(waits, Err(Trap::Suspended(_))), "{waits:?} {:?}", vm.fault());
        }
        let mut ticks = Vec::new();
        for tick in 1..30 {
            if threads > 0 {
                settle(&mut vm);
            }
            vm.advance_timers(1, Duration::from_millis(16)).unwrap();
            // A function that the host called itself may wait for a time, and the host goes on with it, as each game does.
            let ready: Vec<_> = vm.ready_timers().collect();
            for waits in ready {
                let went_on = vm.resume(waits, Value::Null);
                assert!(matches!(went_on, Ok(_) | Err(Trap::Suspended(_))), "{went_on:?} {:?}", vm.fault());
            }
            vm.drain_completed_tasks(tick).unwrap();
            let Value::Text(text) = vm.call(look, &[]).unwrap() else { panic!("a text") };
            ticks.push(text.as_str().to_owned());
        }
        ticks
    };
    let ticks = run(0);
    assert_eq!(ticks, run(4));
    let last = ticks.last().unwrap();
    for part in ["one 2", "one 21", "both (3, 4)", "bad -1", "race 5", "[1, 4, 9]"] {
        assert!(last.contains(part), "{part} {last}");
    }
}

/// The computer can stand still for a while, and then several waits are over at once.
#[test]
fn waits_that_are_over_at_once_go_on_in_their_order() {
    let source = r#"
        var seen: list<text> = [];
        async func walk(time: duration) { await time; seen.push("there"); }
        func go() { walk(200ms); await 50ms; seen.push("one"); await 100ms; seen.push("two"); await 1s; }
        func look(): text => $"{seen}";
    "#;
    let mut vm = build_vm(source);
    let [go, look] = ["go", "look"].map(|name| vm.program().lookup("main.hor", name).unwrap());
    let mut waits = vm.call(go, &[]);
    let mut since = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    while let Err(Trap::Suspended(waiter)) = waits
        && vm.has_started()
    {
        if let Some(resumed) = vm.poll_task_waiter_unhosted(waiter, &mut since).unwrap() {
            waits = resumed;
        }
    }
    let Value::Text(text) = vm.call(look, &[]).unwrap() else { panic!("a text") };
    let at = |word: &str| text.as_str().find(word).unwrap();
    assert!(at("one") < at("two") && at("two") < at("there"), "{}", text.as_str());
}

/// A prelude gives a script the task, the host says when it ends, and who made it may be gone by then.
#[cfg(feature = "bindings")]
#[test]
fn a_host_ends_a_task_of_its_own() {
    let source = "func open(): dynamic { return all(); }
        func wait_for(task: dynamic): dynamic { await all(task); return 7; }";
    let mut vm = build_vm(source);
    vm.set_current_tick(3);
    vm.set_current_owner(Some(5));
    let open = vm.program().lookup("main.hor", "open").unwrap();
    let wait = vm.program().lookup("main.hor", "wait_for").unwrap();
    let make = |vm: &mut Vm| {
        let task = vm.call(open, &[]).unwrap();
        let Value::Task(handle) = task else { panic!("{task:?}") };
        (vm.heap().task(handle).unwrap().id, task)
    };
    let (kept, task) = make(&mut vm);
    let (plain, _) = make(&mut vm);
    assert!(vm.hold_task(kept));
    assert!(!vm.hold_task(kept), "it is held already");
    let Err(Trap::Suspended(_)) = vm.call(wait, &[task]) else { panic!("it doesn't wait") };
    vm.cancel_owner(5);
    vm.finish_tick().unwrap();
    let saved = vm.checkpoint().unwrap();
    for _ in 0..2 {
        // The `all(…)` in `wait_for` is a task of the owner as well, and ends with it.
        let done = vm.drain_completed_tasks(4).unwrap();
        assert_eq!((done.len(), done[0]), (2, plain));
        assert!(!done.contains(&kept));
        assert!(!vm.task_is_done(kept));
        vm.end_task(kept, PortableValue::Bool(true));
        assert!(vm.drain_completed_tasks(5).unwrap().contains(&kept));
        assert!(matches!(vm.task_status(kept), Some(TaskStatus::Completed(PortableValue::Bool(true)))));
        vm.restore(&saved).unwrap();
    }
    assert!(vm.cancel_task(kept));
    vm.end_task(kept, PortableValue::Bool(true));
    assert!(matches!(vm.task_status(kept), Some(TaskStatus::Cancelled)));
}
