# Running scripts and static projects

The [specification](../../spec/v1/build.md#the-commands) has the commands. This is how
they are tested. The project lives in
[tool](../../../rust/crates/hidl-cli/tests/fixtures/tool).

Its project.hor declares a reference into its own package.

```hor file=tool/project.hor
project { name: "tool", namespace: Tool, version: 1.0.0, entry: Tool.Commands.start, dependencies: { lib: 1.0.0 } }
```

The module start.hor uses the sibling library, where visible is 2.

```hor file=tool/start.hor
namespace Tool.Commands;
using Core.Items;
func start(args: list<text>): int {
    let size: int = args.length;
    size + visible
}
test "the library is there" { assert visible == 2; }
test "a sharp s has two capitals" { assert core.text.upper("ß") == "SS"; }
```

From the fixtures directory, `hidl run tool library -- a --flag` returns
process status 4. `hidl test tool library` passes two tests.
`hidl check tool/project.hor library` checks the linked program without
initialization. Use `hidl check --packages tool library` for static
resolution alone. Dependency roots are explicit. A directory or project.hor
selects a package. Omitting the input selects the current directory.
See [project builds](build.md) for options and targets. `hidl build --emit-mir`
prints the verified MIR.

An executable project requires a qualified entry. It takes nothing or one
list of text, and gives nothing or an int. An unknown reference is R001, a private entry is R002
and a quoted entry or wrong signature is T007. The argument list contains
only words after `--`. Portable process statuses are 0 through 255.

For a standalone file, `hidl run scripts/go.hor -- 🐾` returns status 7.
Imports are rooted at the input folder and follow only named source files.
An optional main can take zero arguments and can return unit. Without main,
only module initializers run. Runtime failures include the file, line,
byte range and VM code, such as V001 for integer division by zero.

The tests are the top-level `test "…" { … }` of the requested script or root
package. To the compiler each is a function that has its sentence with the
quotes as its name, so nothing in a script can clash with it or call it. Each
test gets fresh globals and core exports. A failed `assert` (V013) and every
other trap fail a test. Remaining tests still run. No discovered tests fails
the command.

`hidl replay record --ticks 600 --out run.rec game.hor` calls the script's
`tick` function once per tick, records every effect and a state digest per
boundary, then re-runs each tick from its snapshot and compares the state.
`hidl replay verify run.rec game.hor` replays a saved recording strictly and
checks it the same way. See [replay](../runtime/replay.md).

`hidl fmt scripts/format.hor` lays the file out anew, and all of a folder if it
gets one. `hidl fmt --check scripts/format.hor` changes nothing and exits with
1 on differences. Malformed input reports a syntax error and stays as it is.

Paths in messages begin at the current folder, so a terminal can open them.
`src/terminal.rs` has the help, one line for each command, and the options of
each behind `hidl COMMAND --help`.

With `HIDL_PHASES=1` in the environment every command says how long each step
of compiling took, on standard error.

Run `cargo test -p hidl-cli`.
The tests compare the fragments above with the executed fixtures.
