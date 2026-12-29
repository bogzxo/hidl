# Forward debugger and DAP

`hidl-debug` implements a Debug Adapter Protocol server over `hidl-runtime`, advertising `supportsStepBack` along with `stepBack`, `reverseContinue`, `hidl/timeline`, `hidl/jumpToTick`, and `hidl/fixAndResume` (see [replay.md](replay.md)).

- Launch over stdio from `rust/` with `cargo run --locked -p hidl-cli -- debug crates/hidl-cli/tests/fixtures/dap/turtle.hor` (accepts scripts or package roots plus dependencies like [cli.md](../language/cli.md)).
- The launcher owns target files, so `launch` and `attach` requests can't choose arbitrary programs, arguments, paths, or capabilities.
- For embedded sessions on a trusted development machine, prepare a VM with debug symbols and explicit bindings, then call `serve_dap_io(reader, writer, target)` or `serve_dap(addr)?.serve(target)` (loopback addresses only, native threads required).
- `hidl debug` starts `horizon-app` for a program that calls `ui.run`, with the same arguments and streams. While the program waits, the session calls `Launch::rest`, which lends the thread to the window. Calls from the window stop like any call started beside `main`.
- Frames in a file of the HIDL library have no `path`. Their `origin` is `HIDL library`, and `source` returns the text.
- Keep stdio reader ownership in the dedicated adapter process and close input after disconnect.

```rust
use hidl_compiler::{Module, resolve, bytecode::compile_debug};
use hidl_debug::Target;
use hidl_runtime::{Vm, Trap, Value};
let source = "func main(): int { let n = 7; n + 1 }";
let res = resolve(&[Module { path: "run.hor", source }]);
let p = compile_debug(&res).unwrap();
let entry = p.lookup("run.hor", "main").unwrap();
let mut target = Target { vm: Vm::load(p).unwrap(), entry: Some(entry), args: vec![] };
target.vm.debug_arm().unwrap();
let mut result = target.vm.call(entry, &[]);
while result == Err(Trap::DebugStop) {
    assert!(target.vm.paused_frame(0).is_some());
    result = target.vm.debug_step();
}
assert_eq!(result, Ok(Value::Int(8)));
```

- When native compilation is attached via `Vm::compile_with`, functions without breakpoints run compiled (see [compiled-development.md](compiled-development.md)).
- `hidl debug` and `hidl dap` wait up to 1 second for background compilation before starting.

## Repeated host entries

- `hidl_debug::dap::Pump` owns one VM: pass each framed DAP message to `receive` and forward returned buffers to the client.
- After configuration, an idle pump accepts `begin` or `begin_closure`, validating closure identity, arity, arguments, and capture types.
- For object methods, initialize the VM before constructing the pump and retain the object as a global or heap root.
- `poll` advances at most 4,096 instructions per call without blocking for input, while `run` runs unbounded until stopped or interrupted via the `attention` atomic flag from another thread.
- Consume `result` before calling `finish_tick` (which allows GC, resets the step budget, and drops stack references and temporary watches while keeping globals, global watches, breakpoints, and hit counts).
- Disconnect, termination, abandon, or a suspended coroutine ends a synchronous `Pump` session.

## A game that runs

`hidl_debug::dap::Guest` attaches debugging to a host-owned VM executing multiple script calls per tick (Horizon's `GameplayHost` saves remaining tick work in `gameplay/host/stops.rs`, keeping breakpoint-free functions compiled).

- Start a session with `Vm::prepare_symbols` and `Guest::new`, and end it by removing symbols (pre-existing suspended routines continue under old code without variable info).
- No breakpoint stops before `configurationDone`, and `horizon-player --wait-for-debugger` delays tick 1 for up to 10 seconds or until the bridge closes.
- Wrap every script call in `call(vm, |vm| ...)`, where `None` indicates a pause, `may_go_on` reports resume readiness, and `go_on` returns the call result.
- `receive` ingests requests and `take_messages` drains outgoing packets synchronously on the host thread.
- Notify the session via `resumes`, `finish_tick`, and `relink` for coroutine resumes, tick boundaries, and reloads or rewinds.
- Faults stop as exceptions and pass to the game on continue (disabling the `faults` filter sets `lets_faults_pass`, letting Horizon skip the failing call and continue as in published games).
- Scripts without active breakpoints run without debug symbols, so on fault a host with history rewinds one tick, attaches symbols, and re-runs to show live variables (`show_variables` in Horizon), exposing only the second stop to the client.
- History requests (`stepBack`, `reverseContinue`, timeline) are refused with a reason because the game owns its own history.
- `hidl/countCosts` toggles step counting (`"on": false` disables, re-sending or reloading scripts resets).
- `hidl/functionCosts` and `hidl/heatmap` report costs since the start tick using step counts in `dap/counts.rs` without falling back to interpreted mode.
- Running `hidl debug FOLDER` on a game (or on a non-`main` script inside a game) spawns `horizon-player --project FOLDER --dap` speaking DAP over stdio, emitting prints as `output` events and exiting when client stdin closes.

## Members that are worked out

- Computed properties (`line: text => $"{name} {price}";`) appear after fields with the `readOnly` hint via `dap/worked_out.rs`, evaluated in an isolated VM capped at 200,000 instructions so script state can't mutate.

## Client sequence

1. Send `initialize` (1-based lines and columns), `launch` (optional `stopOnEntry`), `setBreakpoints` per file (empty list clears; unavailable lines mark unverified), and `configurationDone`.
2. Breakpoints accept boolean `condition`, positive-integer `hitCondition`, or `logMessage` such as `iteration {i}` (emitting `output` events; invalid conditions stop with a message).
3. On `stopped`, query `stackTrace`, `scopes`, and `variables` using fresh references per stop (collections page via `start` and `count`, max `128`).
4. `evaluate` takes a frame ID and side-effect-free expression: simple names, fields, indices, arithmetic, and comparisons evaluate inline (max 2,048 bytes, 256 nodes, 32 nested evaluations), while calls compile and run on an isolated VM (`dap/watch.rs`), and uninitialized in-scope locals display `not set yet`.
5. Use `dataBreakpointInfo` (`variablesReference` + `name`) and `setDataBreakpoints` (`dataId`) to break on value changes at instruction boundaries including container fields (equal-value writes don't trigger; references are session-local).
6. Control thread `1` with `stepIn`, `next`, `stepOut`, `continue`, `pause`, `exceptionInfo`, `hidl/patch` (read-only expression; `V006` budget faults can't be patched), `hidl/abandon`, and `disconnect` (stopping/resuming never refunds steps).
7. `setExceptionBreakpoints` supports `uncaught` (default on; disabling lets faults terminate as without a debugger) and `caught` (breaks inside `try` with `breakMode: "always"` vs `"unhandled"`; games check `Guest::wants_symbols`).
8. While stopped, `stepBack` and `reverseContinue` emit `stopped` with reason `step`, `breakpoint`, `data breakpoint`, or `entry`, and `hidl/fixAndResume` swaps `path`/`source` and emits `continued` (see [replay.md](replay.md)).
9. `launch` accepts `"input"` for line-by-line `read_line` stdin (default `null`, restored on `stepBack`) and `"source"` for unsaved in-memory scripts resolved inside their project.
10. `hidl/timeline`, `hidl/heatmap`, and `hidl/functionCosts` may re-run the entry (see [compiled-development.md](compiled-development.md)): intervening requests answer first and fail superseded waiting requests with `cancelled`, while `hidl/timeline` with `"stepCount": 0` and `"heatmap": false` answers immediately, all returned `path` values are openable files, and `hidl/heatmap` rows follow `columns` with line steps last.

## Local coverage

- Run `cargo test --locked -p hidl-cli --test all dap::` in debug and `--release` modes (fixture in [turtle.hor](../../../rust/crates/hidl-cli/tests/fixtures/dap/turtle.hor)).
- Run `cargo test --locked -p hidl-debug` for direct instruction, protocol, and trap tests.
