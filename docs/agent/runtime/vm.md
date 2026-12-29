# Register VM

The [syntax API](../language/syntax.md) owns source spans, the [compiler](../../../rust/crates/hidl-compiler/src/bytecode.rs) emits register bytecode from [verified MIR](../language/mir.md), and [hidl-runtime](../../../rust/crates/hidl-runtime/src/vm/mod.rs) executes it with zero unsafe code or engine dependencies. The interpreter is enabled by default; check the AOT-only support build with `cargo check --locked -p hidl-runtime --no-default-features --features aot`.

## Embedding

```rust
use hidl_compiler::{Module, Profile, Program, compile};
use hidl_runtime::{Value, Vm};

let source = "func next(x: int): int => x + 1;";
let program: Program = compile(&[Module { path: "counter.hor", source }], Profile::Debug);
assert!(program.error().is_none());
let id = program.lookup("counter.hor", "next").unwrap();
let mut vm = Vm::load(program).unwrap();
assert_eq!(vm.call(id, &[Value::Int(41)]), Ok(Value::Int(42)));
vm.finish_tick().unwrap();
```

- `compile` returns a `Program` whose `error()` must be checked before loading (loading a failed program returns `Trap::InvalidProgram`).
- `try_compile` returns a `Result`, and `emit(module, profile)` compiles an owned verified MIR module.
- `Program` exposes immutable MIR, bytecode, `lookup(path, name)`, and `debug_info(id)` (canonical path, qualified name, version starting at `1`, signature, register count, input order, and per-instruction spans).
- Load via `Vm::load(program)` or `Vm::with_limits(program, limits)` and run module initializers explicitly via `vm.initialize()` or lazily on the first `vm.call`.
- Read checked globals via `vm.global(id)` (host calls into initializers or nested functions by raw ID are rejected, and dynamic calls validate closure arity and capture layout).
- VM frames live in a heap-allocated vector independent of the Rust call stack, with contiguous register windows and shared heap cells for captured variables (allocated per iteration in loops).

## Code generation and dispatch

- Linear-scan allocation computes live intervals backwards from uses through predecessors (including loop-carried values) and reuses expired registers.
- Branch edge copies execute simultaneously by staging sources before writing destinations, with self-copies elided (tested in [bytecode.rs](../../../rust/crates/hidl-compiler/tests/bytecode.rs)).
- The VM keeps PC local between calls, publishing it before faults, stack changes, and suspensions, and increments the step counter once per executed instruction.
- Execution semantics: wrapping `i64` arithmetic, exact mixed int/float comparisons, independent `f32`/`f64` operations, canonicalized NaNs, Unicode scalar text indexing/slicing, shallow collection iteration snapshots, and runtime element guards across aliases.

## Ticks, limits and profile outcomes

- Configurable defaults: call depth `256` including host entry, `1,000,000` instructions per tick in Debug and Dev (uncapped in Release while still counting steps), `1,048,576` registers, and `64 MiB` logical heap.
- Logical [heap accounting](values-and-heap.md) excludes host/compiler memory, active register storage, and spare capacity, and caps string concatenation at the configured heap size (no process-wide RSS cap).
- Call `finish_tick()` at each host boundary (successful entries share the tick's budget until then), trigger external stop via `cancellation()`, and check `fault()` before starting a new entry even after a `null` return.

| Profile | Unhandled fault |
| --- | --- |
| Debug | `Err(Trap::Fault)` with `Status::Paused` for live frame, register, heap, and site inspection |
| Dev | Entry returns `null` with `Status::PendingTick`, then `finish_tick()` pauses with the original trace |
| Release | Unwinds current host entry, returns `null`, and appends path, line, and code to `logs()` (drain via `take_logs()`) |

- See [traps.md](traps.md) for frame inspection, expression patching, host panic handling, and abandonment.

## Suspension

- Pass a dynamic pending token from `vm.pending()` (`await` on an ordinary value continues inline, while an unresolved token returns `Err(Trap::Suspended(handle))`).
- Inspect `waiting_on(handle)` for the awaited token, and resume via `resume(handle, value)` or `resume_failed(handle)` (caught by enclosing `try` handlers across callers).
- Consumed or foreign continuation handles are rejected, and a single host token may have multiple waiters (keep the token alive until all complete).
- Unawaited failed `thread func` tasks are reported by `unheard_failures` after 60 ticks with their source lines.

### Calls that are a task of their own

`async func` calls and direct calls inside `race(...)`, `all(...)`, or before `within` run as independent tasks (`vm/apart.rs`):

- Every `async func` compiles to a wrapper (preserving uniform call semantics for closures and overrides) plus `name$async` for the body.
- Execution starts on the caller's stack with a frame mark: if it completes synchronously it returns a finished `Task`, and at its first `await` its frames detach into a suspended coroutine.
- Hosts drain newly suspended tasks via `Vm::take_begun()` after each entry and drive them alongside host-started coroutines.
- Pausing in `vm/paused.rs` freezes awaited timers and child tasks, and hosts driving external animations such as tweens query `Vm::stands_still(task)` before stepping.
- Task state lives inside VM checkpoints so rewinds resume active tasks automatically.
- Heap-only snapshots cover slab data without globals, frame descriptors, contracts, or the function cache (see [collection.md](collection.md) for GC and host roots).
- Run `cargo test --locked -p hidl-runtime --test all vm::` from `rust/` ([vm.rs](../../../rust/crates/hidl-runtime/tests/vm.rs)).
- See [conformance.md](../language/conformance.md) for the local sequencing gate.
