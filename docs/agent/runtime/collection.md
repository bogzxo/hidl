# Collection in slices

Use a typed host root for any reference that must survive a tick (C3, D5,
D9, I2, I5, I13). Plain handles are call-local. Cloning a root shares its
registration. Dropping the last copy releases the registration immediately.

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

Call `Vm::finish_tick()` on an embedded world. Directly calling
`Heap::finish_tick()` there returns `Trap::ManagedHeap`. Inspect
`Vm::last_collection()` after a tick. Registers in all frames including
paused calls, globals, the function table cache, waiting tokens and suspended
stacks are strong roots. Type contracts are weak. Keep any returned object
rooted before ending the tick. An explicit host release or consumed
continuation still invalidates a handle. A stale edge never marks a reused
slot. Use `validate_graph` to diagnose stale edges.

A collection is spread over ticks. Each tick looks at or frees 4096 objects
and two more for each object made since the tick before, never by the clock,
so the same input gives the same heap. A collection that takes longer than it
should, because a script makes more anew than a tick may look at, does one more
such part in each further tick until it ends. It first looks for what is in use,
starting at the roots, and looks at the roots once more in the tick in which
that ends. Then it gives back the rest. `Heap::gc_phase()` says how far it is,
and `last_collection()` is empty until the tick in which one is through. A heap
with less than an eighth of its room left, or with an explicit interval, is
done in one go.

Scripts go on in between, so everything that stores a reference in an object,
a map, a list, a cell or a closure calls `Heap::write_barrier` with it. Whoever
writes without telling calls `mark_again`, and the search starts over. With
the variable `HIDL_GC_CHECK=1` every heap collects all the time in the
smallest steps, and before it frees anything a search in one go has to agree.
Run the tests with it after a change to anything that stores references.

The initial interval is one allocation per KiB of logical cap, clamped to
1 through 8192. After each sweep the next interval is twice the number
of survivors, with a floor of 8192 followed by a cap of one allocation
per remaining KiB (minimum one). This spreads the work of retracing a
large live set over more allocations when space permits. An explicit
interval stays fixed. Each successful slab allocation advances the count.
Only the end of a tick collects. The logical cap can trap before a tick
ends. Lower the interval for workloads with large short-lived containers.
A pass traces iteratively and frees in increasing handle-slot order.
Slabs use 64-row pages and reuse holes. Pages, table slots and interned
names remain available for reuse. Spare capacity, the host root registry
and tracing scratch space are outside the logical cap.

Heap checkpoints include the interval, last sweep count, free chains and a
collection that is on its way.
Host registrations are external inputs. Replay the same root lifetimes
alongside the restored heap. Roots from abandoned futures cannot retain
replacement rows. VM and host session rewind belong to later work.
Run `cargo test --locked -p hidl-runtime --test all -- collection:: slices::` and
`cargo +nightly miri test --locked -p hidl-runtime` in rust.
