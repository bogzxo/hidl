# Hot reload at a tick boundary

Live module replacement for Debug and Dev VM sessions at tick boundaries (Release rejects reload).

Before reload:

```hor check
struct State { x: int, obsolete: int = 5 }
var score = 2;
let data = State { x: 7 };
let alias = data;
func tick() { score += 1; return score; }
```

After two calls to `tick`, replace with:

```hor check
struct State { x: int, next: int = this.x + 3 }
let data = State { x: 99 };
let alias = data;
var score = 0;
func on_reload(old: dynamic) { score += old.data.obsolete; }
func tick() { score += data.next; return score; }
```

- On the third tick, `tick()` returns `19` (`score` was `4`, `on_reload` added `5` from the removed field, and `data.next` computed `10` from retained `x`, with `data` and `alias` still aliasing the same object).
- Globals match by module path and name, and initializers execute only for new declarations.
- New fields require a default or nullable type, existing supplied fields preserve relative order, and changing a field's type (such as `x` to `text`) fails naming `State.x`.
- Validation, initialization, or `on_reload` failures discard the candidate atomically.
- `on_reload(old)` receives a detached graph of the prior module's data (preserving shared references and cycles) with no external host callbacks installed.
- Surviving functions and awaitables retain their identities.

## Host sequence

- Call `hidl_debug::reload::prepare(vm, path, source)` on single-file save, or `Vm::prepare_reload` with full updated resolution for project- or effect-aware builds (only the named file may change).
- Named properties qualify their lambdas, and multiple anonymous functions sharing a name are matched by source text and then by ordinal position if counts match.
- Reload rejects edits to a function still held live if its captures changed or its target is ambiguous (`apply_reload` returns `RelinkError::Held` with source line).
- Keep closure handles rooted and re-resolve raw MIR function IDs after every swap.
- `Vm::prepare_changes` accepts multiple modified and newly added files at once and allows behaviour methods and hooks to change captures.
- Check `Vm::outgrown` to detect instances needing migration, then run `Vm::renewal` and pass the result to `Vm::catch_up` (or `Vm::catch_up_all` for plain classes).
- `mir/renew.rs` generates a renewal constructor running only new field defaults against a copy of live instance fields and behaviour parameters (plain classes don't retain constructor parameters, so new fields depending on an unretained parameter without default report and stay empty).
- A failing renewal initializer reports its line and leaves the field at its zero value (`0`, `false`, empty text/list/map, or `null` for class instances) until retried on the next save.
- In-flight suspended routines continue executing their old bytecode, and writing a field whose type changed fails without mutating the field so the host terminates that routine cleanly.
- Type IDs for classes, structs, and enums stay stable across reloads (new types append, removed IDs stay vacant until re-added).
- Objects allocated by old suspended routines receive new fields at tick end (`Vm::take_missed` and `hidl_debug::describe_missed` report missing defaults, reading an uninitialized new field faults until tick end, and checkpointing or reloading before tick end returns `Busy`).
- Removing a class, struct, enum, or variant—or changing a variant's payload—traps suspended routines with `V009` when they resume.
- Finish the active entry and call `finish_tick` before `Vm::apply_reload` or `dap::Pump::reload` (mid-entry returns `Busy`, superseded edits return `Stale`, and calling a removed function traps with `V009` or returns `FunctionRemoved`).
- Source breakpoints stay on their original line numbers unless updated by the client.
- Run `cargo test --locked --offline -p hidl-debug --test all -- reload:: pump::` from `rust/` (see [hosts/horizon-v1/README.md](../../../hosts/horizon-v1/README.md) for the live game reload fixture).
