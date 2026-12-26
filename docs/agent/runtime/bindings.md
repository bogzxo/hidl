# Host exports and contracts · WP-2.4

Use the hidl-bind package (Rust library name `hidl`) and hidl-runtime
with its `bindings` feature. Declare every exported free function as
either an effect or an engine operation (I3, D6, D9, D11, D12). Use
effects for external data that the recorder must capture, including
clocks and file reads. Use engine operations for calls on restored
simulation state. The application explicitly installs each capability.

```rust
use hidl_runtime::{Heap, Value, bindings::{Bindings, Kind}};
#[hidl::export(effect)]
fn read_setting(index: i64) -> bool { index == 1 }
# fn main() {
let heap = Heap::with_limit(4096).unwrap();
let mut host = Bindings::default();
host.install(read_setting::EXPORT).unwrap();
assert_eq!(host.invoke(&heap, Kind::Effect, "read_setting", &[Value::Int(1)]).unwrap(),
           Value::Bool(true));
# }
```

An unclassified binding fails to compile. Exactly one route is required.

```compile_fail
#[hidl::export]
fn now() -> f64 { 0.0 }
# fn main() {}
```

```compile_fail
#[hidl::export(effect, engine)]
fn both() {}
# fn main() {}
```

```compile_fail
#[hidl::export(network)]
fn request() {}
# fn main() {}
```

```compile_fail
#[hidl::export(engine)]
unsafe fn unchecked() {}
# fn main() {}
```

## Typed handles

Use a named-field contract on the Rust side of
`expects { title: label }` (SD10, F2). The macro wraps fields in
`Bound<T>` and emits `EXPECTS` metadata. Supply only unique,
unconditional instances. Registrations keep their objects rooted
until unbound. Generated views copy checked handles. Keep registrations alive for
as long as the host needs their roots.

```rust
use hidl_runtime::{Heap, bindings::Bindings};
#[hidl::export(engine)]
struct Label;
#[hidl::contract]
struct Panel { title: Label }
let mut heap = Heap::with_limit(4096).unwrap();
let title = heap.alloc_object().unwrap();
let mut host = Bindings::default();
host.bind::<Label>(&mut heap, "title", title).unwrap();
let panel = Panel::resolve(&host, &heap).unwrap();
assert_eq!(panel.title.handle(), title);
assert_eq!(Panel::EXPECTS, &[("title", "label")]);
```

Wrong or uninstalled routes give `Denied`. Bad arity or value tags give
`Arity` or `Argument` before calling native Rust. Missing names,
duplicate names and type mismatches give `Missing`, `Duplicate` and
`WrongKind`. Stale and foreign handles return a heap error (D5, I5).
Unbinding releases the root. A copied handle remains usable until the
underlying object is reclaimed or released. Resolve views again after
changing a registration.

## The math functions of a game

`Bindings::install_math` gives scripts `sqrt`, `abs`, `floor`, `ceil`, `round`,
`min`, `max`, `clamp`, `lerp`, `move_toward`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan` and `atan2`
without a module. Their rules are in `prelude.rs` of `hidl-runtime`. Compiled
code relies on them and calculates the functions itself, so a host that
installs its own under one of these names keeps the functions that use them in
the interpreter. A recording leaves them out, because they depend on nothing
but their operands.

Operands go through 64 bits and the result is an `f32`. `abs`, `min`, `max` and
`clamp` of integers stay integers, and the angles keep the width of their
operand. Between a positive and a negative zero, `min` and `max` take the second
operand. A bound that is not a number is no bound.

For host-owned state use `resolve_with_effects(&modules, &["wait"])`
and install a VM-local callback with `vm.bindings.install_effect`.
Registering a name in C2 never grants the capability in C3. The host
checks its argument tags and returns a value or an awaitable token.
Uninstalled runtime effects fault with V007. Compile-time execution
rejects the call with C001 before reaching the host.

The [original wait example](../../spec/v1/examples/await.hor) runs through
two real suspension points. SD24 and the awaited-failure subset of SD45
use `try await fetch_text() else "offline"`. A failed completion executes
the fallback once. A completed null is successful. `catch (error)` says why it
failed. Durable WP-5.1 replay remains open. Run
`cargo test --locked -p hidl-runtime --features bindings --test all effects::`
and `cargo test --locked -p hidl-conformance --test gates`.

The [trap session guide](traps.md) describes VM calls through installed
capabilities and panic interception. The application must classify its
effects correctly. The recorder, script capability policy and layout-side
contract generation belong to WP-5.1, WP-3.5 and F2. Run
`cargo test --locked -p hidl-bind` from rust, including compile-fail
doctests. Use `cargo check --locked -p hidl-runtime --no-default-features --features bindings`
to check independent runtime support.
