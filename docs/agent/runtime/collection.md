# Collection in slices

`hidl_runtime::Heap` runs deterministic, tick-sliced tracing garbage collection at tick boundaries. Use a typed host root (`heap.root(handle)`) for any handle that must survive a tick (cloning shares the registration, and dropping the last copy releases it immediately).

```rust
use hidl_runtime::{Heap, Trap, Value};
let mut heap = Heap::with_limit(1 << 20)?;
heap.set_gc_interval(1.try_into().unwrap());
let list = heap.alloc_list()?;
heap.push(list, Value::List(list))?;
let root = heap.root(list)?;
assert_eq!(heap.finish_tick()?.unwrap().survivors, 1);
drop(root);
heap.alloc_object()?;
assert_eq!(heap.finish_tick()?.unwrap().reclaimed, 2);
assert_eq!(heap.list(list), Err(Trap::StaleHandle));
# Ok::<(), Trap>(())
```

- Call `Vm::finish_tick()` on an embedded world (calling `Heap::finish_tick()` directly returns `Trap::ManagedHeap`) and inspect `Vm::last_collection()` afterward.
- Strong roots: registers across active and paused frames, globals, the function table cache, waiting tokens, and suspended stacks.
- Type contracts are weak references, and returned objects must be rooted before ending the tick.
- Explicit host release and consumed continuations still invalidate handles, stale edges never mark reused slots, and `validate_graph` diagnoses stale edges.
- Each tick processes 4,096 objects plus 2 per object allocated since the previous tick (allocation-paced, never wall-clock, preserving determinism).
- If allocation outpaces marking, subsequent ticks process an additional slice per tick until the cycle completes.
- Marking starts from roots, rescans roots on the final mark tick, then sweeps unreachable slots (`Heap::gc_phase()` reports progress, and `last_collection()` stays empty until the final tick).
- Collection completes in one pass when less than one-eighth of logical heap headroom remains or when an explicit interval is configured.
- Every reference store into an object, map, list, cell, or closure must call `Heap::write_barrier` (untracked writes must call `mark_again` to restart marking).
- Setting `HIDL_GC_CHECK=1` forces minimal slices and cross-checks every sweep against a full stop-the-world mark.
- The initial collection interval is 1 allocation per KiB of logical cap (clamped to 1 through 8,192).
- After each sweep, the next interval becomes `2 * survivors` with a floor of `8,192`, capped at 1 allocation per remaining KiB (minimum `1`).
- Explicit intervals remain fixed across sweeps.
- Collection runs only at tick boundaries, so large mid-tick allocations can still hit `Trap::HeapLimit` (lower the interval for heavy short-lived workloads).
- Tracing runs iteratively and frees slots in increasing handle-slot order across reusable 64-row slab pages (spare capacity, host root registry, and tracing scratch space don't count against the logical cap).
- Heap checkpoints persist the interval, last sweep count, free chains, and any in-progress collection state, while host roots are external inputs replayed alongside restore (roots from abandoned futures never retain replacement rows).
- Run `cargo test --locked -p hidl-runtime --test all -- collection:: slices::` and `cargo +nightly miri test --locked -p hidl-runtime` from `rust/`.
