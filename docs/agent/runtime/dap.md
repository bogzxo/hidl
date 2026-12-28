# Forward debugger and DAP

WP-3.3 supplies C5 on C3 with C2 source locations and a C9 launcher.
The Debug profile uses D2's reference VM and keeps the I4, I5, I6, I7
and I9 fault, handle, budget, source and type checks. The test fixture
uses SD13, SD21 and SD42.
The adapter advertises `supportsStepBack`. `stepBack` and `reverseContinue`
re-execute the current entry from its origin checkpoint (WP-5.4), and
`hidl/timeline` and `hidl/jumpToTick` expose the snapshot ring (WP-5.3),
and `hidl/fixAndResume` swaps in a fix and re-runs the tick (WP-5.5).
See [replay and reverse execution](replay.md).

From the Rust workspace use
`cargo run --locked -p hidl-cli -- debug crates/hidl-cli/tests/fixtures/dap/turtle.hor`.
The process reads and writes Content-Length framed DAP messages over
standard I/O. Supply a script, or supply the root and dependencies as for
[run](../language/cli.md). The launcher owns the input files. A launch or
attach request does not choose programs, arguments, paths or capabilities.

For embedding, prepare one VM on its owning thread with debug symbols,
install any host bindings explicitly, then pass the selected entry and
arguments to `serve_dap_io(reader, writer, target)`. The target is consumed.
For a local socket call `serve_dap(addr)?.serve(target)`. Only loopback
addresses are accepted. Use a trusted development machine. These adapters
require native threads. Keep ownership of a stdio reader in the dedicated
adapter process and close the input after disconnect.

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

The script runs as compiled code if the VM has any (`Vm::compile_with`), except
for the functions with breakpoints. See
[compiled development](compiled-development.md). `hidl debug` and `hidl dap`
wait for the compiler up to a second before the script starts.

## Repeated host entries

`hidl_debug::dap::Pump` owns one VM. Feed `receive` one complete framed
request at a time. Forward every returned byte buffer to the client.
After configuration, an idle pump accepts `begin` or `begin_closure`.
For a function selected from an object, initialize the VM before constructing
the pump and retain that object as a global or a heap root. C3 checks closure
identity, arity, arguments and the types of captured cells.

Call `poll` immediately and again while running. Each call advances at most
4,096 instructions or stops at an outgoing event. It never waits for input.
`run` does the same without a limit. Set the flag `attention` returns from
another thread to get out of it.
Service client requests while stopped. The host owns transport deadlines
and backpressure. On return, consume `result` before calling `finish_tick`.
That boundary permits collection, resets the step budget and drops stack
references and temporary watches. Globals, global watches, breakpoints
and hit counts persist. Disconnect, termination and abandon end the session.
This pump targets synchronous ticks. A suspended coroutine ends the session.

The three pump tests cover persistent state, a conditional hit count,
step and continue, stale variable references, mutable captures, malformed
framing, disconnect, termination and stop-on-entry. The two instruction
tests and six standalone DAP sessions passed again on Windows x64.

## A game that runs

`hidl_debug::dap::Guest` is a session in a machine that belongs to somebody
else. A game calls many functions in a tick, and any of them can stop.

- `Vm::prepare_symbols` gives the running program its debug symbols, and
  `Guest::new` begins the session. What waited before keeps running in the
  program from before and shows no variables. Taking the symbols away again
  ends it.
- Nothing stops before `configurationDone`. `horizon-player --wait-for-debugger`
  lets no tick begin until then, for 10 seconds at most or until the bridge
  closes. A client that comes later finds a game that runs.
- Every call goes through `call(vm, |vm| ..)`. `None` means it stopped. The
  frames stay in the machine, and the host leaves its tick. `may_go_on` says
  when a request let it go on, and `go_on` gives what the call returned.
- `receive` takes a request, `take_messages` gives answers and events. Nothing
  waits and nothing runs on another thread.
- `resumes`, `finish_tick` and `relink` tell the session of a routine that goes
  on, of the end of a tick, and of a program that changed or was put back.
- A fault stops as an exception. Continue then hands the fault to the game.
  A client that turned the filter `faults` off has the game hear of it at once.
  `lets_faults_pass` says so, and Horizon then leaves out the call that failed
  and goes on, as a game that was given away does.
- Scripts that nobody wants to stop at a line in run without debug symbols, and
  have no variables where they fail. A host with a history goes back to the tick
  before, gives them their symbols and runs the tick once more
  (`show_variables` in Horizon). The client hears of the second stop only.
- Requests for a history (`stepBack`, `reverseContinue`, the timeline) are
  refused with a reason. The game has a history of its own.
- `hidl/countCosts` has the game count what its scripts cost from then on, and
  `hidl/functionCosts` and `hidl/heatmap` answer with what the ticks since then
  cost, `since` being the tick after which it began. Sent once more it begins
  again, and with `"on": false` it ends. A change of the scripts begins again
  too, because the functions are others then. Compiled code counts as well, so
  nothing falls back to the interpreter. How long a function took nobody measures: its
  steps are the measure (`dap/counts.rs`).

`hidl debug FOLDER` of a game, or of a script in it that has no `main`, starts
`horizon-player --project FOLDER --dap`. The player then speaks the protocol on
its standard input and output and waits for `configurationDone` as with
`--wait-for-debugger`. What scripts print comes as `output` events, and `exited`
and `terminated` come last. The game ends when the client closes the input.

Horizon's `GameplayHost` keeps what is left of a stopped tick and does it later
(`gameplay/host/stops.rs`). Functions without a breakpoint stay compiled.

## Members that are worked out

`line: text => $"{name} {price}";` is among the parts of a value, behind its
fields and with the hint `readOnly` (`dap/worked_out.rs`). Each is read on a
machine set aside, for 200,000 instructions at most, so nothing in the script
changes. One that fails shows why.

## Client sequence

1. Send `initialize` using one-based lines and columns, then `launch`
   with optional `stopOnEntry`. Send `setBreakpoints` for the source
   path and finish with `configurationDone`. Empty breakpoint lists
   remove all breakpoints for that file. An unavailable line is unverified.
2. Use a boolean `condition`, a positive integer string `hitCondition`
   for the exact hit number or `logMessage` such as `iteration {i}`.
   A logpoint emits an output event. Invalid conditions stop with a message.
3. On `stopped`, request `stackTrace`, then `scopes` and `variables`.
   Use the returned source reference with `source`. Use fresh references
   after every stop. Page collections with `start` and `count` (128 max).
   `evaluate` accepts a frame ID and an expression without assignments. Names,
   fields, indices, arithmetic and comparisons are read where they are, up to
   2,048 bytes, 256 nodes and 32 nested evaluations. Anything else, such as a
   call, is compiled as part of the script and runs on a machine set aside, so
   nothing in the script changes (`dap/watch.rs`). A variable that is in scope
   and gets its first value further down shows as `not set yet`, in the list,
   in an evaluated expression and in a logpoint.
4. Use `dataBreakpointInfo` with a parent variablesReference and a name,
   then `setDataBreakpoints` with the resulting dataId. Watches stop on
   value changes at instruction boundaries, including container fields.
   Equal-value stores do not stop. References are local to the session.
5. Send `stepIn`, `next`, `stepOut`, `continue` or `pause` for thread 1.
   On a fault inspect `exceptionInfo`. Use the HIDL extension `hidl/patch`
   with a read-only expression for one checked replacement result, or
   `hidl/abandon` to end the entry. A V006 budget fault cannot be patched.
   Neither stopping nor resuming refunds execution steps. Send `disconnect`
   after termination.
   `setExceptionBreakpoints` has two filters. `uncaught` is on unless it is sent
   without it, and then a fault ends the program as it does without a debugger.
   `caught` stops also where something fails inside of a `try`, with all frames as
   they are there, and going on goes on in the `try`. `exceptionInfo` says
   `breakMode` `always` for such a stop and `unhandled` for the other. A game
   needs its symbols for `caught`, see `Guest::wants_symbols`.
6. While stopped, send `stepBack` or `reverseContinue` for thread 1. The
   response is followed by a `stopped` event with reason `step`,
   `breakpoint`, `data breakpoint` or `entry`. Without a host controller they
   stay within the entry and fail after `hidl/patch` in it. Under a host
   `TimeTravel` controller they cross ticks.
7. After a fault, send `hidl/fixAndResume` with `path` and the edited
   `source`. The session re-runs from the start of the tick (or entry) with
   the new code and sends `continued`. See [replay](replay.md).

   `launch` also takes `"input": "3\n4\n"`, everything that somebody types into
   the program. `read_line` gives it line by line and `null` behind its end. The
   input of the debugger is the line to its client, so without the field
   `read_line` gives `null` at once. A step back gives the lines back as well.
   With `source` the script doesn't have to be on the disk. It belongs to the
   project it would be in, so a line can be tried with a `test` of its own in a
   file that nobody writes.

8. `hidl/timeline`, `hidl/heatmap` and `hidl/functionCosts` may have to run the
   entry again (see [compiled development](compiled-development.md)). Requests
   that come in meanwhile are answered first. If one of them moves the session
   or starts it, the waiting ones fail with the message `cancelled`, which is
   no error to show. `hidl/timeline` with `"stepCount": 0` and
   `"heatmap": false` answers at once. Every `path` in an answer, also as the key
   of `files` and `lineHits`, is a file that can be opened. The rows of
   `hidl/heatmap` have what `columns` says, with the steps of a line last.

## Local coverage

Run `cargo test --locked -p hidl-cli --test all dap::` and repeat with
`--release`. The bounded client launches only the test's own CLI and
uses a separate framing implementation. Run `cargo test --locked -p hidl-debug`
for direct instruction, protocol and trap checks.
The [Turtle fixture](../../../rust/crates/hidl-cli/tests/fixtures/dap/turtle.hor)
retains the Turtle body from the isolated WP-2.5 behavior source, with
the [same helper translation](fighter.md) and a fixed view. The conditional
stop on line 21 sees the local poke, inspects the press state and evaluates
the parent's distance. A host integration must still drive this sequence
against a live Fighter2D build for R1.
