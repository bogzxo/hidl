# Values and the world heap

WP-2.1 implements C3 storage for hosts and [VM instructions](vm.md). Use the Rust
API below to build or rewind a script graph. The crate includes this file as
rustdoc and runs its examples with Cargo. The default vm feature consumes
C2 types. A no-default-features aot build contains the standalone heap.
Versions occupy three u32 lanes in the 16-byte register and use snapshot
tag 15. A released short list may leave an empty buffer of at most eight
slots for reuse. At most 32,768 buffers remain, with one allowed per
2 KiB of logical cap. Only capacity survives, outside the logical heap
and replay bytes. List construction validates all values and charges
their combined footprint before installing the row.

## Keep identity through rewind

```rust
use hidl_runtime::{Heap, Trap, Value};

let mut world = Heap::with_limit(1 << 20)?;
let object = world.alloc_object()?;
let path = world.alloc_list()?;
world.set_field(object, "path", Value::List(path))?;
world.push(path, Value::Object(object))?;
let before = world.snapshot();
world.list_set(path, 0, Value::Vec3([1., 2., 3.]))?;
world.restore(&before)?;
assert_eq!(world.list(path)?, &[Value::Object(object)]);
assert_eq!(world.snapshot().to_bytes(), before.to_bytes());
# Ok::<(), Trap>(())
```

Each reference is a typed handle. Resolve it through its world on every
access. A host handle does not root an object. Keep call-local handles only.
The host can explicitly release a row for testing the allocator. The tracing
[collector](collection.md) follows host roots at tick boundaries. Reading a reference from a container copies its
identity. Dereferencing it checks liveness.

## Share a capture and intern a key

```rust
use hidl_runtime::{ClosureData, Heap, Text, Trap, Value};

let mut world = Heap::with_limit(4096)?;
let count = world.alloc_cell(Value::Int(0))?;
let f = world.alloc_closure(ClosureData { function: 7, captures: vec![count] })?;
world.set_cell(count, Value::Int(12))?;
assert_eq!(world.cell(world.closure(f)?.captures[0])?, &Value::Int(12));

let map = world.alloc_map()?;
let key = world.intern("résumé")?;
world.map_insert(map, key.as_str(), Value::Text(Text::from("ready")))?;
assert!(world.map(map)?.iter().next().unwrap().0.shares_storage(&key));
world.release(&Value::Cell(count))?;
assert_eq!(world.cell(count), Err(Trap::StaleHandle));
# Ok::<(), Trap>(())
```

- Use `Text::from` for ordinary UTF-8 text. Text compares by exact content.
  Identifiers and string keys use `Heap::intern`. Both object fields and map
  entries iterate in insertion order. Overwrite retains the position. Removing
  and reinserting moves a key to the end.
- Use `Value::Vec2([x, y])`, `Value::Vec3([x, y, z])` or
  `Value::Vec4([x, y, z, w].into())` with f32 lanes. Copy by cloning a value.
  For exact replay comparisons use snapshot bytes, since IEEE equality
  coalesces signed zeros and NaNs compare unequal even to themselves.
- A freed, cross-world or abandoned future handle yields `Trap::StaleHandle`.
  Restoring another world's snapshot yields `Trap::ForeignSnapshot`.
  A missing field returns `None`. An invalid list write yields
  `Trap::OutOfBounds`. Use slice `get` for checked reads. Scalar release
  yields `Trap::ExpectedReference`. Exceeding the logical byte budget yields
  `Trap::HeapLimit`. Exhausting world or timeline IDs yields
  `Trap::IdentityExhausted`.

Run from the repository's `rust` directory with `cargo test --locked --workspace`,
`cargo test --locked --doc` and `cargo +nightly miri test --locked -p hidl-runtime`.
Use `cargo bench --bench vectors` to repeat Q2.

Implements D5 (arena and handles), D7 (heap checkpoints), D9, D12, I2, I5,
I12 and allocation accounting for I13. Provides storage for SD7, SD21,
SD24 and SD38. No syntax, standard library or backlog feature is enabled here.
