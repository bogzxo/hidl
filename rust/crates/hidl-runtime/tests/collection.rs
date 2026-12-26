use hidl_runtime::{ClosureData, CoroutineData, Heap, Trap, Value};
use std::num::NonZeroU64;

fn world() -> Heap {
    let mut h = Heap::with_limit(1 << 24).unwrap();
    h.set_gc_interval(NonZeroU64::MIN);
    h
}

/// With HIDL_GC_CHECK every tick collects and does little of it. That says nothing about a test that counts in which
/// tick a collection comes and what it finds.
fn collects_always() -> bool {
    std::env::var_os("HIDL_GC_CHECK").is_some()
}

#[test]
fn live_set_adaptation_is_deterministic_and_overrides_stay_fixed() {
    if collects_always() {
        return;
    }
    let mut h = Heap::with_limit(16 << 20).unwrap();
    assert_eq!(h.gc_interval().get(), 8192);
    if !cfg!(miri) {
        let list = h.alloc_list().unwrap();
        let _root = h.root(list).unwrap();
        for _ in 1..8192 {
            let child = h.alloc_cell(Value::Null).unwrap();
            h.push(list, child.into()).unwrap();
        }
        let before = h.snapshot();
        let pass = h.finish_tick().unwrap().unwrap();
        assert_eq!(pass.survivors, 8192);
        let next = h.gc_interval();
        assert!(next.get() > 8192 && next.get() <= 16384);
        h.set_gc_interval(NonZeroU64::MIN);
        h.restore(&before).unwrap();
        assert_eq!(h.finish_tick().unwrap().unwrap(), pass);
        assert_eq!(h.gc_interval(), next);
    }
    h.set_gc_interval(NonZeroU64::MIN);
    h.alloc_list().unwrap();
    h.finish_tick().unwrap().unwrap();
    assert_eq!(h.gc_interval(), NonZeroU64::MIN);
}

#[test]
fn stable_rows_across_holes_growth_and_budget_retry() {
    if collects_always() {
        return;
    }
    let mut h = world();
    h.alloc_cell(Value::Null).unwrap();
    let stable = h.alloc_cell(Value::Int(1)).unwrap();
    let root = h.root(stable).unwrap();
    let address = std::ptr::from_ref(h.cell(stable).unwrap());
    for _ in 0..130 {
        h.alloc_cell(Value::Null).unwrap();
    }
    assert_eq!(h.finish_tick().unwrap().unwrap().reclaimed, 131);
    assert!(std::ptr::eq(address, h.cell(root.handle()).unwrap()));
    let clone = root.clone();
    drop(root);
    let initial = h.used_bytes();
    for _ in 0..130 {
        h.alloc_cell(Value::Null).unwrap();
    }
    assert_eq!(h.finish_tick().unwrap().unwrap().survivors, 1);
    assert_eq!(initial, h.used_bytes());
    drop(clone);
    assert_eq!(h.finish_tick().unwrap(), None);
    h.alloc_cell(Value::Null).unwrap();
    assert_eq!(h.finish_tick().unwrap().unwrap().reclaimed, 2);
    assert!(matches!(h.root(stable), Err(Trap::StaleHandle)));

    let mut tiny = Heap::with_limit(128).unwrap();
    let first = tiny.alloc_cell(Value::Int(1)).unwrap();
    while tiny.alloc_cell(Value::Int(2)).is_ok() {}
    let count = tiny.allocations();
    assert_eq!(tiny.alloc_cell(Value::Null), Err(Trap::HeapLimit));
    assert_eq!(tiny.allocations(), count);
    assert_eq!(
        tiny.finish_tick().unwrap().unwrap().reclaimed,
        count as usize
    );
    assert_eq!(tiny.cell(first), Err(Trap::StaleHandle));
    tiny.alloc_cell(Value::Int(3)).unwrap();
}

#[test]
fn restore_preserves_debt_and_rejects_discarded_roots_and_edges() {
    if collects_always() {
        return;
    }
    let mut h = world();
    let mut other = world();
    h.set_gc_interval(2.try_into().unwrap());
    let list = h.alloc_list().unwrap();
    let root = h.root(list).unwrap();
    assert!(matches!(other.root(list), Err(Trap::StaleHandle)));
    assert_eq!(h.finish_tick().unwrap(), None);
    let cut = h.snapshot();
    let gone = h.alloc_object().unwrap();
    let _ghost = h.root(gone).unwrap();
    h.set_gc_interval(NonZeroU64::MIN);
    h.restore(&cut).unwrap();
    assert_eq!(h.finish_tick().unwrap(), None);
    let fresh = h.alloc_object().unwrap();
    assert_ne!(fresh, gone);
    assert_eq!(h.finish_tick().unwrap().unwrap().reclaimed, 1);
    let edge = h.alloc_object().unwrap();
    h.push(list, Value::Object(edge)).unwrap();
    h.release(&Value::Object(edge)).unwrap();
    let unrelated = h.alloc_object().unwrap();
    assert_eq!(h.finish_tick().unwrap().unwrap().survivors, 1);
    assert!(h.object(unrelated).is_err());
    assert_eq!(
        h.validate_graph(&Value::List(root.handle())),
        Err(Trap::StaleHandle)
    );
}

fn next(seed: &mut u64) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    (*seed >> 32) as usize
}

// Every vertex spans all six slabs. The model knows only vertex IDs and
// outgoing edges. Mark by repeated transitive closure independently of C3.
fn graph(h: &mut Heap, mut seed: u64) -> Vec<Vec<u8>> {
    let n = if cfg!(miri) { 5 } else { 80 };
    let mut bytes = vec![];
    for _round in 0..if cfg!(miri) { 2 } else { 10 } {
        let mut rows = Vec::new();
        let mut vertices = Vec::new();
        for i in 0..n {
            let obj = h.alloc_object().unwrap();
            let map = h.alloc_map().unwrap();
            let list = h.alloc_list().unwrap();
            let cell = h.alloc_cell(Value::Object(obj)).unwrap();
            let closure = h
                .alloc_closure(ClosureData {
                    function: i as u32,
                    captures: vec![cell, cell],
                })
                .unwrap();
            let task = h
                .alloc_coroutine(CoroutineData {
                    function: i as u32,
                    version: 1,
                    pc: 7,
                    stack: vec![
                        Value::Closure(closure),
                        Value::F64(f64::from_bits(next(&mut seed) as u64)),
                    ],
                })
                .unwrap();
            h.set_field(obj, "map", Value::Map(map)).unwrap();
            h.map_insert(map, "list", Value::List(list)).unwrap();
            h.push(list, Value::Coroutine(task)).unwrap();
            vertices.push((obj, list));
            rows.push([
                Value::Object(obj),
                Value::Map(map),
                Value::List(list),
                Value::Cell(cell),
                Value::Closure(closure),
                Value::Coroutine(task),
            ]);
        }
        let mut edges = vec![vec![]; n];
        let mut live = vec![false; n];
        let mut roots = vec![];
        for i in 0..n {
            if next(&mut seed).is_multiple_of(5) || i == 0 {
                roots.push(h.root(vertices[i].0).unwrap());
                live[i] = true;
            }
            for _ in 0..next(&mut seed) % 4 {
                let j = next(&mut seed) % n;
                h.push(vertices[i].1, rows[j][next(&mut seed) % 6].clone())
                    .unwrap();
                edges[i].push(j);
            }
        }
        for _ in 0..n {
            for i in 0..n {
                if live[i] {
                    for &j in &edges[i] {
                        live[j] = true;
                    }
                }
            }
        }
        let before = h.used_bytes();
        let sweep = h.finish_tick().unwrap().unwrap();
        assert_eq!(sweep.freed_bytes, before - h.used_bytes());
        let count = live.iter().filter(|x| **x).count() * 6;
        assert_eq!(sweep.survivors, count);
        assert_eq!(sweep.reclaimed, n * 6 - count);
        for (row, &expected) in rows.iter().zip(&live) {
            for v in row {
                assert_eq!(h.validate(v).is_ok(), expected);
            }
        }
        bytes.push(h.snapshot().to_bytes());
        drop(roots);
        h.alloc_list().unwrap();
        let stats = h.finish_tick().unwrap().unwrap();
        assert_eq!((stats.survivors, stats.reclaimed), (0, count + 1));
        bytes.push(h.snapshot().to_bytes());
    }
    bytes
}

#[test]
fn model_reachability_and_byte_identical_replay() {
    for seed in 0..if cfg!(miri) { 1 } else { 16 } {
        let mut h = world();
        let start = h.snapshot();
        let expected = graph(&mut h, seed);
        h.restore(&start).unwrap();
        assert_eq!(graph(&mut h, seed), expected);
        assert_eq!(graph(&mut world(), seed), expected);
    }
}

#[test]
fn deep_cycle_uses_iterative_tracing() {
    let mut h = world();
    let first = h.alloc_list().unwrap();
    let mut last = first;
    let n = if cfg!(miri) { 16 } else { 50_000 };
    for _ in 1..n {
        let node = h.alloc_list().unwrap();
        h.push(last, node.into()).unwrap();
        last = node;
    }
    h.push(last, first.into()).unwrap();
    let root = h.root(first).unwrap();
    assert_eq!(h.finish_tick().unwrap().unwrap().survivors, n);
    drop(root);
    h.alloc_list().unwrap();
    assert_eq!(h.finish_tick().unwrap().unwrap().reclaimed, n + 1);
}

#[cfg(feature = "vm")]
mod vm {
    use super::*;
    use hidl_compiler::{Module, Profile, mir::FnId, try_compile};
    use hidl_runtime::Vm;
    fn load(src: &str) -> (Vm, FnId) {
        let p = try_compile(
            &[Module {
                path: "gc.hor",
                source: src,
            }],
            Profile::Debug,
        )
        .unwrap();
        let id = p.lookup("gc.hor", "run").unwrap();
        let mut vm = Vm::load(p).unwrap();
        vm.heap_mut().set_gc_interval(NonZeroU64::MIN);
        assert_eq!(vm.heap_mut().finish_tick(), Err(Trap::ManagedHeap));
        (vm, id)
    }

    #[test]
    fn suspended_frames_globals_captures_and_weak_contracts() {
        let (mut vm, id) = load(
            "let saved:list<int>=[31]; func inner(t:dynamic):int=>await t; func run(t:dynamic):int{let xs:list<int>=[7];let read=()=>xs[0];let x=inner(t); let n:int=read();let g:int=saved[0];n+g+x}",
        );
        let t = vm.pending().unwrap();
        let Err(Trap::Suspended(k)) = vm.call(id, std::slice::from_ref(&t)) else {
            panic!()
        };
        let garbage = vm.heap_mut().alloc_list().unwrap();
        vm.finish_tick().unwrap();
        assert!(vm.heap().list(garbage).is_err());
        vm.heap().validate_graph(&k.into()).unwrap();
        assert_eq!(vm.resume(k, Value::Int(4)), Ok(Value::Int(42)));
        vm.heap_mut().alloc_list().unwrap();
        vm.finish_tick().unwrap();
        assert_eq!(vm.heap().validate(&t), Err(Trap::StaleHandle));
        assert!(vm.last_collection().unwrap().reclaimed >= 5);
        assert_eq!(vm.call(id, &[Value::Int(2)]), Ok(Value::Int(40)));
    }

    #[test]
    fn real_tick_trace_replays_with_identical_heap_bytes() {
        let src =
            "var sum=0; func run(x:int):int{let xs:list<int>=[x]; let n:int=xs[0];sum+=n;sum}";
        let (mut a, id) = load(src);
        let (mut b, other) = load(src);
        let mut seed = 123;
        let mut expected = 0_i64;
        for vm in [&mut a, &mut b] {
            vm.heap_mut().set_gc_interval(3.try_into().unwrap());
        }
        for _ in 0..if cfg!(miri) { 4 } else { 2048 } {
            let n = next(&mut seed) as i64;
            expected = expected.wrapping_add(n);
            for (vm, f) in [(&mut a, id), (&mut b, other)] {
                assert_eq!(vm.call(f, &[Value::Int(n)]), Ok(Value::Int(expected)));
                vm.finish_tick().unwrap();
            }
            assert_eq!(a.last_collection(), b.last_collection());
            assert_eq!(
                a.heap().snapshot().to_bytes(),
                b.heap().snapshot().to_bytes()
            );
        }
    }

    #[test]
    fn paused_caller_registers_retain_values_until_abandon() {
        let (mut vm, id) =
            load("func bad():int=>1/(1-1); func run(xs:dynamic):dynamic{let x=bad();xs[x]}");
        let xs = vm.heap_mut().alloc_list().unwrap();
        assert_eq!(vm.call(id, &[xs.into()]), Err(Trap::Fault));
        assert_eq!(vm.finish_tick(), Err(Trap::Fault));
        assert!(vm.heap().list(xs).is_ok());
        vm.abandon();
        vm.heap_mut().alloc_cell(Value::Null).unwrap();
        vm.finish_tick().unwrap();
        assert!(vm.heap().list(xs).is_err());
    }
}
