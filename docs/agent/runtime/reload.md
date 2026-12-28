# Hot reload at a tick boundary

Use this to edit one loaded HIDL module during a Debug or Dev VM session.
WP-4.3 and WP-4.4 implement R3, D2, D5, I6, I9, I10, I11 and SD11,
SD13, SD15, SD17, SD24 and SD38. Release rejects replacement.

Start with this module.

```hor check
struct State { x: int, obsolete: int = 5 }
var score = 2;
let data = State { x: 7 };
let alias = data;
func tick() { score += 1; return score; }
```

After two calls to tick, replace its contents with the following.

```hor check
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
and qualified name. Named object properties qualify their lambdas. Several
functions of one name, as in `foes.filter(foe => …).map(foe => …)`, are told
apart by their text, and those that changed by their order if there are as
many as before. An edit is only refused for a function that the running
program still holds, if it now uses other variables around it or nobody can
say which one it has become. Then `apply_reload` returns `RelinkError::Held`
with the line. Keep closure handles rooted. Resolve raw MIR function numbers again
after a swap, as they are local to the current compiled program.

`Vm::prepare_changes` takes any number of changed files and new ones at once.
A behaviour's methods and hooks may use other variables around them than
before. `Vm::outgrown` says whether an instance lacks something. The host
then calls what `Vm::renewal` gives it and hands the result to
`Vm::catch_up`, and the instance has the new fields, methods and hooks.

Only what is new is calculated. For each class of a changed file the
compiler writes the constructor a second time, without the start values that
the objects have already (`mir/renew.rs`). It takes a copy of the object, so
`var half: int = this.count / 2` starts from the count of now. The parameters
of a behaviour have their present values too. A start value that fails is
reported with its line. The field is empty until the next save tries it again:
0, false, or an empty text, list or map. Only an object of a class stays null.

`Vm::catch_up_all` does the same for the objects of plain classes. These don't
keep their parameters. A new field that needs one without a default is
reported and stays empty in the objects that exist.

A routine that waited goes on in its old code. If it writes a field that has
another type by now, the write fails and the field keeps its value. The host
ends that routine with a message and the game goes on.

Objects, cases and lists of them only hold the number of their class, struct
or enum. A reload keeps these numbers. What is new gets one behind them, and
the number of what is gone stays empty until it comes back. So a routine that
waited goes on. It knows nothing of the fields that came since, so what it
makes gets them at the end of the tick, with the same rules as the objects
that were there at the reload. Until then reading such a field fails with a
message. A field it has set itself keeps its value. What can't be given is in
`Vm::take_missed`, which the host reads after `finish_tick` and prints with
`hidl_debug::describe_missed`. A checkpoint or a reload in between gives Busy.
Only if the reload takes a class, struct, enum or case away or changes what a
case holds, such a routine ends with V009 when it would go on.

Finish the current entry and call `finish_tick` before `Vm::apply_reload`
or `dap::Pump::reload`. Busy rejects publication mid-entry. A competing
save prepared against a superseded image gives Stale. A removed function
traps with V009 inside the VM or FunctionRemoved on host closure entry.
Suspended stacks retain their original code, even through further calls
and suspensions. The hook can initialize replacement work. It cannot
directly cancel an arbitrary host awaitable. Source breakpoints stay on
the same lines. Update them in the client if the edit shifts lines.

Run `cargo test --locked --offline -p hidl-debug --test all -- reload:: pump::`
in the Rust workspace. The integration fixture in
[the host](../../../hosts/horizon-v1/README.md) exercises a real save
buffer while a CPU game session runs. Dev here is the bytecode profile.
JIT and automatic editor save notifications remain separate work.
