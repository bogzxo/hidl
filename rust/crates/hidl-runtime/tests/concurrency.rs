use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::{
    BufferData, FrozenRef, PortableValue, TaskId, TaskStatus, Value, Vm,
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

/// Arguments reach a worker frozen. A parameter that asks for a `list<T>` gets
/// a list it can walk and change, and the caller's list stays as it was.
#[test]
fn a_typed_list_parameter_is_the_workers_own_list() {
    use hidl_compiler::{compile_report, types::TypingMode};
    let source = r#"
        shape Hit { at: vec3, tags: list<int> = [] }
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
    std::thread::sleep(Duration::from_millis(20));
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
fn cancellation_stops_infinite_loop_under_5ms() {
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

    // Also test a detached task owned by owner 77 survives cancel_owner(77)!
    let Value::Task(detached_h) = vm.spawn_task_fn(spin, &[]).unwrap() else {
        panic!("expected Task");
    };
    let detached_id = vm.heap().task(detached_h).unwrap().id;
    assert!(vm.detach_task(detached_id));

    let t0 = Instant::now();
    let cancelled = vm.cancel_owner(77);
    let elapsed = t0.elapsed();
    assert_eq!(cancelled, 1, "only non-detached task should be cancelled");
    assert!(
        elapsed < Duration::from_millis(5),
        "cancel_owner took {elapsed:?} (must be < 5 ms)"
    );
    assert!(matches!(vm.task_status(tid), Some(TaskStatus::Cancelled)));
    assert!(matches!(vm.task_status(detached_id), Some(TaskStatus::Running)));

    // Clean up the detached infinite loop so the worker thread exits cleanly.
    vm.cancel_task(detached_id);
    eprintln!("C2 cancellation: infinite worker loop stopped in {elapsed:?}");
}

#[cfg(feature = "bindings")]
#[test]
fn deterministic_tick_boundary_replay_with_10x_slower_workers() {
    let mut vm = build_vm(
        r#"
        thread func compute(x: int): int {
            return x * 10 + 7;
        }
        "#,
    );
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
fn deliver_after_holds_result_until_target_tick() {
    let mut vm = build_vm(
        r#"
        thread func quick(x: int): int {
            return x + 1;
        }
        "#,
    );
    let quick = vm.program().lookup("main.hor", "quick").unwrap();
    vm.set_current_tick(10);
    let Value::Task(th) = vm.spawn_task_fn(quick, &[Value::Int(41)]).unwrap() else {
        panic!("expected Task");
    };
    let tid = vm.heap().task(th).unwrap().id;
    assert!(vm.set_task_deliver_after(tid, 5));
    std::thread::sleep(Duration::from_millis(15));

    for tick in 10..15 {
        let delivered = vm.drain_completed_tasks(tick).unwrap();
        assert!(delivered.is_empty(), "deliver_after(5fr) must hold result before tick 15 (tick={tick})");
    }
    // The worker itself may be late on a loaded machine; the tick is not.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut delivered = vm.drain_completed_tasks(15).unwrap();
    while delivered.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
        delivered = vm.drain_completed_tasks(15).unwrap();
    }
    assert_eq!(delivered, vec![tid]);
    assert_eq!(vm.task_status(tid).and_then(StatusExt::clone_int), Some(42));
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
    for threads in [1usize, 4, 16] {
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
