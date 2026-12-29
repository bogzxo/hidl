# Host exports and contracts

`hidl-bind` (Rust crate `hidl`) and `hidl-runtime` (feature `bindings`) expose Rust functions and typed entity contracts to scripts. Every exported function must declare either `effect` (external data captured by the recorder) or `engine` (deterministic call on restored simulation state), and hosts install each capability explicitly.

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

Every export requires exactly one valid safe route:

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

`#[hidl::contract]` generates the Rust side of `expects { title: label }`, wrapping fields in `Bound<T>` and emitting `EXPECTS` metadata. Supply unique unconditional instances and keep registrations alive while the host needs their heap roots.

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

- Wrong or uninstalled routes return `Denied`, and bad arity or value tags return `Arity` or `Argument` before invoking Rust.
- Missing names, duplicate names, and type mismatches return `Missing`, `Duplicate`, and `WrongKind`, while stale or foreign handles return heap errors.
- Unbinding releases the heap root, copied handles stay valid until reclaimed or released, and views must be re-resolved after changing registrations.

## The math functions of a game

- `Bindings::install_math` registers `sqrt`, `abs`, `floor`, `ceil`, `round`, `min`, `max`, `clamp`, `lerp`, `move_toward`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, and `atan2` (defined in `hidl-runtime/src/prelude.rs`).
- Native tiers inline these operations directly, so overriding one of these names keeps callers in the interpreter.
- Pure math calls are omitted from recordings.
- Operands compute in 64-bit floating point and return `f32`, except integer `abs`/`min`/`max`/`clamp` which stay `int` and angle outputs which keep operand width.
- Between `+0.0` and `-0.0`, `min` and `max` return the second operand, and `NaN` bounds are ignored.
- For host-owned stateful effects, pass names to `resolve_with_effects(&modules, &["wait"])` and install callbacks with `vm.bindings.install_effect` (compile-time registration never grants runtime capability).
- Uninstalled runtime effects trap with `V007`, while compile-time calls fail with `C001`.
- See [await.hor](../../spec/v1/examples/await.hor) for suspension and `try await fetch_text() else "offline"` / `catch (error)` (a completed `null` counts as success, and a failed completion runs the fallback once).
- See [traps.md](traps.md) for host calls and panic interception.
- Run `cargo test --locked -p hidl-runtime --features bindings --test all effects::`, `cargo test --locked -p hidl-conformance --test gates`, `cargo test --locked -p hidl-bind`, and `cargo check --locked -p hidl-runtime --no-default-features --features bindings` from `rust/`.
