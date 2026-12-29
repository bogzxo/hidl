# Values and the world heap

`hidl_runtime::Heap` provides generational arena storage for hosts and [VM instructions](vm.md). The default `vm` feature includes compiler integration, while `--no-default-features --features aot` builds the standalone heap.

- Versions occupy three `u32` lanes in the 16-byte register and use snapshot tag `15`.
- Released short lists may retain empty backing buffers of at most 8 slots for reuse (capped at 32,768 buffers, 1 per 2 KiB of logical cap, excluded from logical heap accounting and replay bytes).
- List construction validates all elements and charges their combined footprint before installing the row.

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

- References are typed generational handles resolved through their owning `Heap` on every access.
- Plain host handles don't root objects and are call-local only (use host roots for values surviving a [collection](collection.md) at tick boundaries).
- Reading a reference from a container copies its handle identity, and dereferencing verifies liveness (hosts may also call explicit release for allocator tests).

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

- Use `Text::from` for ordinary UTF-8 strings (exact content equality) and `Heap::intern` for identifiers and map keys.
- Object fields and map entries iterate in insertion order: overwriting keeps position, while removing and reinserting moves a key to the end.
- `Value::Vec2([x, y])`, `Value::Vec3([x, y, z])`, and `Value::Vec4([x, y, z, w].into())` store `f32` lanes copied by value.
- Compare canonical snapshot bytes for exact replay verification, because IEEE equality coalesces `-0.0`/`0.0` and treats `NaN != NaN`.
- `Trap::StaleHandle` fires on freed, cross-world, or abandoned-future handles, and `Trap::ForeignSnapshot` fires when restoring another world's snapshot.
- `Trap::OutOfBounds` fires on invalid list writes (use slice `get` for checked reads).
- `Trap::ExpectedReference` fires when releasing a scalar, `Trap::HeapLimit` on exceeding the logical byte budget, and `Trap::IdentityExhausted` when world or timeline IDs run out.
- Missing object fields return `None`.
- Run from `rust/`: `cargo test --locked --workspace`, `cargo test --locked --doc`, `cargo +nightly miri test --locked -p hidl-runtime`, and `cargo bench --bench vectors`.
