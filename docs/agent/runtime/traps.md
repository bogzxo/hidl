# Trap sessions

`hidl_debug::Session` attaches temporarily to a paused `Vm` to inspect frames, replace a faulting expression's result, or abandon the entry. Attaching or dropping a session doesn't consume the pause, so hosts can detach and reattach across host work while preventing concurrent VM mutation.

```rust
use hidl_compiler::{Module, Profile, try_compile};
use hidl_debug::{Session, PatchType};
use hidl_runtime::{Trap, Value, Vm};

let program = try_compile(&[Module {
    path: "score.hor", source: "func score(n:int):int => 12/n + 1;",
}], Profile::Debug).unwrap();
let id = program.lookup("score.hor", "score").unwrap();
let mut vm = Vm::load(program).unwrap();
assert_eq!(vm.call(id, &[Value::Int(0)]), Err(Trap::Fault));
let mut session = Session::attach(&mut vm);
let paused = session.pause().unwrap();
assert_eq!(paused.expected, Some(PatchType::Int));
assert_eq!(paused.frames().last().unwrap().expression, "12/n");
assert_eq!(session.patch_and_resume(Value::Int(41)), Ok(Value::Int(42)));
```

## Inspecting and continuing

- Debug pauses immediately at the faulting instruction, Dev exposes a pending fault that pauses at `finish_tick`, and Release unwinds to the host entry and logs the location and code.
- Only paused entries accept debugger actions (calling actions unpaused returns `NotPaused`).
- Fault traces run from the host entry to the stopped instruction, mapping each frame's version and PC to file, 1-based line, byte column, and exact source slice (pre-frame entry failures report a site with an empty trace).
- `Pause::expected` gives the verified result type for expression replacement.
- Attempting to patch a statement with no result yields `NotExpression`, a stale handle yields `V005`, and a wrong type tag yields `V002` (rejections preserve the live fault and PC).
- A successful patch advances past the faulting instruction without re-executing side effects or refunding steps (`ActionError::Execution` means the patch succeeded and continuation stopped again).
- Stores, control flow, internal validation, entry checks, cancellation, and exhausted step budgets can't be patched.
- `Session::abandon` (or `Vm::abandon` for pending Dev entries) clears the entry, returns `null`, and logs the fault site once without rolling back earlier writes.
- A paused module initializer keeps pending call arguments across GC sweeps, and a VM whose initializer is abandoned with partial writes should be discarded.

## Calling the host

- With `hidl-runtime` features `vm` and `bindings`, install explicit host exports in `vm.bindings` and obtain a callable via `vm.host_function(Kind::Effect, "read_setting")` (or `Kind::Engine`).
- Passing that callable to script checks the full handle, installed name, and route with no implicit lookup.
- A Rust panic unwinding across a host binding converts to `V007` at the script call site with route and export name (the panic payload stays on the host, the host panic hook may still run, recovery requires an unwinding build, and aborts or faults in unsafe foreign code can't be caught).
- Supplying a patch value never retries the host call, and host effects already performed remain in effect.
- Run `cargo test --locked -p hidl-debug` in debug and `--release` modes (tests in [traps.rs](../../../rust/crates/hidl-debug/tests/traps.rs)).
- See [vm.md](vm.md) for budgets and collection.
