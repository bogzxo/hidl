# Trap sessions

WP-3.2 adds the development-only C5 crate `hidl-debug` on C3. The VM
owns the live pause. Attaching or dropping a session does not consume it.
Detach to let the host perform other work, then attach again before
taking an action. The borrow prevents simultaneous VM mutation.

WP-3.2 supports R4 through the D2 reference VM. I3 governs installed
routes, I4 profile behavior, I5 handle checks, I6 budgets, I7 instruction
sites and I9 replacement checks. D8 replay after a source change is
separate. The example handles V001, an integer zero divisor.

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

- Debug pauses at the instruction. Dev exposes a pending fault first.
  Call `finish_tick` to pause Dev. Release unwinds to the current entry
  and logs a source location with the error code. Only paused entries
  accept debugger actions. Fault traces run from the host entry to the
  stopped instruction. Each view borrows registers and maps its version
  and PC to a file, one-based line and byte column and exact source text.
  An entry rejected before the first frame was allocated has a site and
  an empty trace.
- Calling either action before a pause yields `NotPaused`. Attempting to
  skip a statement without an expression result yields `NotExpression`.
  A stale handle is rejected with V005 and a wrong tag with V002. Inspect
  the original fault again after a rejection. The host may discard a
  pending Dev entry with `Vm::abandon` before the debugger takes control.
- `Pause::expected` in the example is the verified expression result
  type. Supply that value once. Rejection preserves the live fault and PC.
  Success advances just the stopped instruction and continues its caller
  chain without re-executing side effects or refunding steps. Subsequent
  traps and suspension follow VM policy. `ActionError::Execution` means
  the replacement succeeded and the continuation stopped again.
- A patch cannot skip stores, control flow, internal validation, entry
  checks, cancellation or exhausted step budgets. If there is no result
  slot, use `Session::abandon`. It clears this entry, returns null and
  logs the retained source site once. It does not revert earlier writes.
  A paused initializer retains a pending call's arguments across sweeps.
  A successful patch finishes initialization and enters that call. Discard
  the instance if initialization is abandoned with partial writes.
- This is expression replacement. Reverse stepping, DAP transport and
  source edits with replay remain separate work.

## Calling the host

With C3 features `vm` and `bindings`, install an explicitly routed C7
export in `vm.bindings`. Obtain a callable with
`vm.host_function(Kind::Effect, "read_setting")` or the corresponding
engine route. Pass it as a dynamic argument and call it in script. The
VM checks the full handle, installed name and route. Only the installed
capability can dispatch a host call. There is no implicit name lookup.

A Rust unwind crossing the binding becomes V007 at the original script
call. Script diagnostics include the route and export name. The panic
payload remains on the host side. The host's own panic hook may still
run. Recovery requires an unwinding build. Process aborts and faults
inside unsafe foreign code cannot be caught. Supplying a replacement
does not retry a host function. Effects already performed are retained.

Run `cargo test --locked -p hidl-debug` and repeat with `--release`.
The [fault suite](../../../rust/crates/hidl-debug/tests/traps.rs)
includes script and host faults, repeat stops, abandoned calls, typed
patch rejection, initializer roots and coroutine recovery. See the
[VM guide](vm.md) for budgets and collection.
