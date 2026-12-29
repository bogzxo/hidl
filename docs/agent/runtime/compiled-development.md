# Compiled code in development

Architecture of JIT-compiled development execution with deoptimization exits, background compilation, debugger integration, counters, OSR re-entry, and batched lifecycle hooks. The register VM remains the semantic reference.

## Deoptimization exits

Bytecode emits one instruction per MIR instruction and terminator in identical order, so every compiled stop point maps directly to a bytecode PC and live register map.

- An exit is a cold stub that materializes live values, records the function and bytecode PC, and returns a status checked by every caller (unwinding compiled frames into reconstructed VM frames).
- Exits unify four paths: faults (re-executing pure instructions in the VM to preserve exact traces, `try`, and `hidl/patch`, or carrying the fault reason when a helper already had side effects), safe-point pauses and breakpoints, `await` suspension, and uncompiled instructions.
- A function that deoptimizes finishes its current invocation in the VM and runs compiled again on the next call (looping `await` routines re-enter via OSR ways back).
- Release uses the same exit mechanism without instruction counting (`ModulePlan::steps`), avoiding interpreter fallback for awaiting routines and untyped member chains.

## Safe points and step counting

- Every block adds its bytecode instruction count to the step counter, and exits add instructions preceding the exit.
- In Debug and Dev, compiled code compares the step count against the context limit at function entry, loop edges, and after calls (budgeting ahead to the next check so compiled code exits early and the VM stops on the exact instruction).
- Leaf functions without loops or unknown calls omit limit checks, with callers budgeting their steps.
- Cancellation checks a dedicated flag at loop edges, and pausing or updating breakpoints lowers the limit so running code exits at the next safe point.

## What runs where

A call runs compiled unless one of the following holds:

- The callee has a breakpoint or logpoint.
- The debugger is stepping into calls or a data breakpoint is active anywhere.
- Time travel is scanning a past tick for line or breakpoint marks.
- Compiled code for this program version isn't ready yet.

- Step-over and `continue` run compiled between functions containing breakpoints, while step traces and per-line heat regenerate on demand by replaying from the snapshot.

## Background compilation and hot reload

- `Vm::compile_with` starts compilation on a background thread on the first call after a program change, polling readiness on subsequent calls and unmapping old code once its last user exits.
- `hidl run` waits up to 20 ms for initial compilation (`hidl run --code interpreted` forces bytecode).
- Hot reload preserves the program's typing mode, recompiles only functions whose MIR or dependencies changed, swaps tiers between ticks, and preserves compiled tiers across same-program checkpoint restores.
- Desktop game hosts compile sources asynchronously in the same way, enabling line counters only while heat is actively queried (stopping 5 seconds after the last query).

## Host routes, constructors, and game-logic optimizations

- Functions rejected for untyped values get a second pass compiling typed regions while keeping untyped values in VM registers (`worth_it` in `plan.rs` weights loops against boxing overhead).
- Chained member reads, writes, calls, and map lookups compile as a single *route* in `hidl-native/src/routes.rs` and `backend/named.rs`.
- Known object layouts resolve inline through cached slot hints (`vm/routes.rs`, `Hint`, using interned-name pointer equality until snapshot restore), falling back to one helper call on miss.
- Overwriting a plain field with a value of the same type runs inline without a helper while still notifying the host (writing identical bits is a no-op).
- Direct method dispatch inlines up to 6 candidate classes per method name and overrides of a declared base class.
- Simple field and map-default getters inline without calls while still counting steps (`getters.rs`).
- Checked types persist across dominated blocks, and closure-entered hooks such as `fixed_tick(dt)` specialize parameter types (`expected` and `enclosed` in `plan.rs`), falling back to the VM on mismatched arguments.
- Simple class constructors compute all field values up front and allocate once in exact interpreter field order (`making.rs`), leaving constructors with inter-field references, collection defaults, or loops to the VM.
- Built-in host math (`sqrt`, `clamp`, and similar) compiles inline via `backend/math.rs` and [bindings.md](bindings.md).
- A 16-entry context cache holds recent class-parameter closure lookups (invalidated on any operation that may move or replace them).
- Fieldless enum variants use one shared handle per heap (`SharedCase`, `Heap::share_case`, preserved across rewind/GC and renumbered on reload, unbilled), while payload variants compare structurally and may be copied by compiled code.
- The `Joins` pass ([mir.md](../language/mir.md)) eliminates redundant block parameters in both interpreter and native tiers.
- Remaining optimization targets: inlining `push`/`pop`, avoiding allocations on payload enum writes, and compiling class constructors with struct parameters.

## Debugger integration

- Debug builds run only `ShapeLowering`, `Guards`, and `DirectHostCalls` without code motion or coalescing, keeping variables editable and populating live variable maps from `Symbols::of`.
- AOT images contain no debug symbols and are rejected in Debug mode.
- `Vm::debug_observe` checks watched functions, stack depth, and step targets: compiled calls test whether the callee is watched, and loops in symbol builds poll the pause flag.
- In `hidl-debug`, `Stops` drives observation and `run.rs` runs step-in, data breakpoints, patched entries (`setVariable`/`hidl/patch`), and uncheckpointed entries in the VM while keeping other calls compiled.
- `stepBack` runs compiled to 4,096 instructions before the current step and steps line by line from there (expanding 8x if no line is found).
- `hidl/timeline`, `hidl/heatmap`, and `hidl/functionCosts` replay the entry in a secondary VM (`record.rs`, ~50 ms per million steps, capped at 4 million retained steps).
- `hidl-debug/tests/compiled.rs` fuzzes VM vs compiled debug sessions for message parity.
- Variables appear only from first assignment through scope exit, and cached named-function objects aren't billed as allocations at first use.

## Counters

- `Vm::enable_counters` triggers background compilation of block-counting code (`Counters`, `count_block` in `backend.rs`, `NativeCompiler::compile_counting`), summing native and VM counts.
- Mid-block exits subtract the block count and add executed instructions via `Vm::leave_block`, vectorized loops add iterations at loop exit, inlined getters add their skipped blocks, and native-side allocations count per instruction rather than actual heap allocations.
- Measured overhead on `hidl-bench` is 6%–13% across the five game suites and up to 57% on tight branch loops (`enum_switch --dev --count`).
- Debugger line heat is separate and counts line-to-line transitions via the instruction-stepping VM.

## Worker threads

- `thread func` and `par map` share the parent VM's compiled tier via `WorkerPool::set_native`, with isolated worker VMs running only reachable module initializers (`vm/reach.rs`).
- Faults fail the worker task (propagating at the `par map` call site).

## Suspension and OSR ways back

- Functions containing `await`, `try`, or task spawns compile up to interpreter-only ops in `leaves.rs`, leaving frames for the VM to suspend (functions hitting such ops unconditionally stay in the VM).
- `await` on non-timer values executes inline unless the operand is a `Task` or pending host token.
- Compiled functions emit up to 8 OSR re-entry stubs (*ways back*, `joins.rs`) after loop `await`s and at loop headers reachable after suspension.
- Ways back are omitted for tails under 4 instructions without loops or calls, cooled down after immediate re-exits, and disabled when breakpoints or stepping are active.
- Parity suites in `hidl-aot/tests/tiers/`: `exits.rs`, `routes.rs`, `named.rs`, `making.rs`, and `waits.rs` verify VM vs compiled equivalence across budgets, faults, and host mutations.

## Batched lifecycle hooks and dirty world sync

- `Vm::call_lifecycle_each` invokes a hook such as `fixed_tick` across all entities in one native loop (`rt/hooks.rs`).
- Instance-to-function and capture rows are cached in `vm/hooks.rs` (invalidated on code, timeline, or capture changes) and prefetched 2 instances ahead via hint addresses in `rt/ahead.rs`.
- Calls fall back to single-entity dispatch when uncached, uncompiled, near budget, or when counters/debugging are active, stopping the batch early on `await` or fault (`hidl-aot/tests/tiers/hooks.rs`).
- Dirty-tracked world sync copies only mutated entity views between engine and scripts using `Heap::watch`, `Heap::take_touched`, `World::changed`, and `Component::stays_as_it_is`.
- `Heap::written` skips unchanged objects, while class instances aren't tracked because compiled code writes to them directly.
- Rewinds, reloads, and spawns/destroys flush dirty sets so the next tick syncs everything, and debug builds verify skipped entities against `look_at_everything(true)` (`copying_what_changed_is_the_same_as_copying_everything` and `a_component_that_says_it_stays_as_it_is_does`).
- See [dap.md](dap.md#a-game-that-runs) for live game debugging.
