# Hot reload at a tick boundary

Use this to edit one loaded HIDL module during a Debug or Dev VM session.
WP-4.3 and WP-4.4 implement R3, D2, D5, I6, I9, I10, I11 and SD11,
SD13, SD15, SD17, SD24 and SD38. Release rejects replacement.

Start with this module.

```hidl
struct State { x: int, obsolete: int = 5 }
var score = 2;
let data = State { x: 7 };
let alias = data;
func tick() { score += 1; return score; }
```

After two calls to tick, replace its contents with the following.

```hidl
struct State { x: int, next: int = this.x + 3 }
let data = State { x: 99 };
let alias = data;
var score = 0;
func on_reload(old: dynamic) { score += old.data.obsolete; }
func tick() { score += data.next; return score; }
```

The third tick returns 19. The score was 4, the hook added 5 from
the removed field, and the new default computed 10 from the retained x.
Both names still point to the original object. Globals match by module
path and name. Initializers run only for new declarations. A new field
needs a default or a nullable type. Existing supplied fields keep their
relative order. Changing x to text fails with a field error naming State.x.
The entire candidate is discarded if validation, initialization or the
hook fails. Hook input is a detached graph of the previous module's data,
including shared references and cycles. Functions and awaitables keep
their identities. No external host callbacks are installed during migration.

## Host sequence

Call `hidl_debug::reload::prepare(vm, path, source)` on save. The source
is a HIDL v1 buffer. For project or effect-aware lookup call `Vm::prepare_reload`
with the updated full resolution. Only the named file may change. The
compiler currently checks the complete set of modules and links by path
and qualified name. Named object properties qualify their lambdas.
Ambiguous lexical identities and incompatible capture layouts reject the
edit. Keep closure handles rooted. Resolve raw MIR function numbers again
after a swap, as they are local to the current compiled program.

`Vm::prepare_changes` takes any number of changed files and new ones at once.
A behaviour's methods and hooks may use other variables around them than
before. The host then makes a new instance and calls `Vm::catch_up`, which
gives the old one the new fields, methods and hooks. `Vm::outgrown` says
whether that is needed. The initializers of all fields run for it. Fields
that a plain class gained start as null, as nobody knows its arguments.

Finish the current entry and call `finish_tick` before `Vm::apply_reload`
or `dap::Pump::reload`. Busy rejects publication mid-entry. A competing
save prepared against a superseded image gives Stale. A removed function
traps with V009 inside the VM or FunctionRemoved on host closure entry.
Suspended stacks retain their original code, even through further calls
and suspensions. The hook can initialize replacement work. It cannot
directly cancel an arbitrary host awaitable. Source breakpoints stay on
the same lines. Update them in the client if the edit shifts lines.

Run `cargo test --locked --offline -p hidl-debug --test reload --test pump`
in the Rust workspace. The integration fixture in
[the host](../../../hosts/horizon-v1/README.md) exercises a real save
buffer while a CPU game session runs. Dev here is the bytecode profile.
JIT and automatic editor save notifications remain separate work.
