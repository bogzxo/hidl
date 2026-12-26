# WP-2.5 register VM

The [syntax API](../language/syntax.md) owns the source spans, the
[compiler](../../../rust/crates/hidl-compiler/src/bytecode.rs) emits
register code from [verified SSA](../language/mir.md) and the
[runtime](../../../rust/crates/hidl-runtime/src/vm/mod.rs) executes that
code. No engine, external capability, native library or unsafe block is
required. The interpreter is a default feature. A support-only build
uses `cargo check --locked -p hidl-runtime --no-default-features --features aot`.

## Embedding

The C2 and C3 APIs implement D1, D2, D3, D12, I4, I5, I6, I7, I8, I9,
I12, SD24 and SD38 for the supported subset. Use the VM for dynamic
script calls and reference results in any profile.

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

`compile` returns a `Program`. Check `program.error()` for the first
compilation failure before loading. For example, an unknown name yields
a resolution error with its site. No partial code is available and a
load attempt returns `Trap::InvalidProgram`. Use `try_compile` for a
`Result` or `emit(module, profile)` for an owned MIR module. All paths
verify before emission. `Program` exposes immutable MIR, bytecode,
function lookup and debug sites via `debug_info(id)`.
Each table entry has a canonical path, qualified name, version, signature,
register count, input register order and a site for every instruction.
Nested names include the lexical parent and source offset. The immutable
first version is 1. Struct metadata and replacing entries at safe points
require later work.

Load with `Vm::load(program)` or `Vm::with_limits(program, limits)`.
Call `vm.initialize()` for dependency-order module initializers. Otherwise
the first `vm.call(fn_id, &args)` does this automatically. Obtain a top-level
function ID from `program.lookup(path, name)`. Inspect `vm.global(id)` for
a checked global. Calls into initializers and nested functions by arbitrary
host ID are rejected. Dynamic calls dereference a checked closure and
validate its argument and capture layout. VM frames stay on a vector
independent of the Rust call stack. Registers occupy contiguous ranges.
Captured bindings use shared heap cells. Each loop iteration can allocate
its own captured cell.

## Code generation and dispatch

Live intervals extend backwards from each use through predecessor blocks
to the definition. This includes values carried around a loop and blocks
laid out before a dominating definition. Linear scan expires intervals
only after their final use and reuses released register numbers. A branch
selects one edge, whose register copies are simultaneous. The VM stages
multiple sources before writing any destination. Self copies disappear.
The [emitter checks](../../../rust/crates/hidl-compiler/tests/bytecode.rs)
cover invalid inputs, register reuse, qualified names, spans and edges.

Common instructions carry register numbers inline. The VM keeps its
instruction pointer local between calls and publishes it before every
fault, stack change and suspension. The caller stays at the call site
until its callee returns. Every instruction including a branch, call,
yield or return increments the counter once. The interpreter uses Rust
wrapping i64 arithmetic, exact mixed integer and floating comparisons,
independent f32 and f64 operations and canonical generated NaNs. Text
indexing and slicing use Unicode scalars. Collection iteration takes a
shallow ordered key/value snapshot before the body. List and map guards
check scalar elements and retain constraints through dynamic aliases.

## Ticks, limits and profile outcomes

The default depth is 256 including the host entry. Debug and Dev default
to one million instructions per tick. Every profile enforces cancellation,
depth, the 1,048,576 register limit and a 64 MiB logical heap limit.
Release counts steps without the debug step ceiling. Limits are configurable.
The [heap accounting](values-and-heap.md) excludes host and compiler
memory, active register storage, and allocation capacity. Concatenation
also limits the length of each result to the configured heap size.
These are logical limits, with no process-wide memory guarantee.

Call `finish_tick()` at each host boundary. Successful calls share the
current budget until then. Set the shared atomic from `cancellation()`
to request cancellation. Inspect `fault()` before starting a new entry,
even if a null value was returned.

| Profile | Unhandled fault |
| --- | --- |
| Debug | `Err(Trap::Fault)` with `Status::Paused`. Inspect live frames, registers, heap and the original fault site. |
| Dev | Entry returns null with `Status::PendingTick`. The tick boundary returns the fault and pauses with original trace. |
| Release | Unwind the current host entry, return null and append a path, line and code to `logs()`. Drain with `take_logs()`. |

See [trap sessions](traps.md) for frame inspection, checked expression
replacement, host panic handling and abandonment. The optional bindings
feature enables explicit capability calls. Abandonment logs the fault,
clears the paused entry and preserves previous writes. Discard the
instance after abandoned initialization. Replay is separate work.

## Suspension

Supply a dynamic argument from `vm.pending()`. An ordinary completed
value passes through await inline. An unresolved token yields
`Err(Trap::Suspended(handle))` with an independently resumable
continuation. Inspect `waiting_on(handle)` for the original token.
The coroutine slab stores checked register values and the top frame's
function, version and PC. The VM owns the associated frame descriptors
and immutable program. Other calls can run while the coroutine waits.
Finish a tick as usual. Use `resume(handle, value)` to continue after
the yield, or `resume_failed(handle)` for a fault at the yield. A `try` around
the `await` takes it, also one in a function that called the waiting one.
A consumed or foreign continuation is rejected. A host token can have
several waiters. Keep it live until they all complete, then reclaim it.

A `thread func` task that fails faults the script that awaits it. When no
script awaited it for 60 ticks, `unheard_failures` names it with its line.
A host prints that after it delivered the finished tasks.

### Calls that are a task of their own

A call of an `async func` is one, and so is a call that stands directly in
`race(…)`, `all(…)` or before `within` (`vm/apart.rs`).

- **Two functions for one `async func`.** The compiler makes a front with the
  name of the function, which only starts the body `name$async` and gives the
  `Task`. So a function value, a method of an open class and a call by name all
  give a task, and nothing at the place of the call has to know which it is.
- **It begins on top of its caller.** A mark says where its frames begin. If it
  ends without waiting, the caller goes on with a task that is through. At its
  first `await` its frames are cut off there and wait by themselves.
- **The host learns of it** by `Vm::take_begun()` after each call it makes. Every
  row is a coroutine that waits now, with its owner, and the host drives it like
  one it began itself.
- **Pausing** (`vm/paused.rs`) keeps what a task waits for. Of a time it keeps
  what is left. What the task began itself stands still with it. A host that
  moves something for a task, such as a tween, asks `Vm::stands_still(task)`
  before each step.
- **A state of the machine holds all of it**, so after going back such a call
  runs again by itself and stands in no record of tasks.

Heap snapshots cover slab data only. They cannot restore VM globals,
frame descriptors, contracts or the function cache independently.
Use a fresh VM for independent runs. [Collection](collection.md) runs on
allocation counts at tick boundaries. Hold a host root for values retained
across ticks. Host effect
scheduling, try handlers, recording, reload and whole-session rewind
are outside this implementation.

Run `cargo test --locked -p hidl-runtime --test all vm::` for
[VM regressions](../../../rust/crates/hidl-runtime/tests/vm.rs), including
4,096 seeded wrapping-model comparisons, a dynamic input matrix,
suspension, cancellation, alias guards and budget boundaries. Miri uses
smaller counts. The [conformance report](../language/conformance.md)
and [Fighter2D comparison](fighter.md) cover the local sequencing gate.
