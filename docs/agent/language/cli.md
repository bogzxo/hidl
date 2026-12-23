# Running scripts and static projects

WP-3.1 supplies C9 commands using the D2 reference VM, D9 Rust toolchain,
D16 checked entry paths, SD12 visibility, SD13 functions, SD21 lists,
SD42 block values and the I4, I6, I7 and I9 fault and guard contracts.
Use `cargo run --locked -p hidl-cli -- --help` from the Rust workspace,
or call the built `hidl` binary. The fixture project lives in
[tool](../../../rust/crates/hidl-cli/tests/fixtures/tool).

Its project.hor declares a reference into its own package.

```hidl
project { name: "tool", namespace: Tool, version: 1.0.0, entry: Tool.Commands.start, dependencies: { lib: 1.0.0 } }
```

The module start.hor uses the sibling library, where visible is 2.

```hidl
namespace Tool.Commands;
using Core.Items;
func start(args: list<text>): int {
    let size: int = args.length;
    size + visible
}
func test_external(): bool => visible == 2;
func test_text(): bool => core.text.upper("ß") == "SS";
```

From the fixtures directory, `hidl run tool library -- a --flag` returns
process status 4. `hidl test tool library` passes two tests.
`hidl check tool/project.hor library` checks the linked program without
initialization. Use `hidl check --packages tool library` for static
resolution alone. Dependency roots are explicit. A directory or project.hor
selects a package. Omitting the input selects the current directory.
See [project builds](build.md) for staged hooks, options, target selection
and `hidl build --emit-mir`, which prints the verified MIR.

An executable project requires a qualified entry accepting one list of text
and returning an int. An unknown reference is R001, a private entry is R002
and a quoted entry or wrong signature is T007. The argument list contains
only words after `--`. Portable process statuses are 0 through 255.

For a standalone file, `hidl run scripts/go.hor -- 🐾` returns status 7.
Imports are rooted at the input folder and follow only named source files.
An optional main can take zero arguments and can return unit. Without main,
only module initializers run. Runtime failures include the file, line,
byte range and VM code, such as V001 for integer division by zero.

The local discovery convention is top-level `test_*(): bool` functions in
the requested script or root package. Each test gets fresh globals and
core exports. False and traps fail a test. Remaining tests still run.
No discovered tests or an invalid signature fails the command.

`hidl replay record --ticks 600 --out run.rec game.hor` calls the script's
`tick` function once per tick, records every effect and a state digest per
boundary, then re-runs each tick from its snapshot and compares the state.
`hidl replay verify run.rec game.hor` replays a saved recording strictly and
checks it the same way. See [replay](../runtime/replay.md).

`hidl fmt scripts/format.hor` writes the formatted file to standard output.
`hidl fmt --check scripts/format.hor` exits with 1 on differences.
Malformed input reports a syntax error and produces no replacement.
`hidl migrate ../legacy/old.hor` writes migrated source to standard output
and review notes to standard error. Neither command edits the input.

Run `cargo test --locked -p hidl-cli` and repeat with `--release`.
The tests compare the fragments above with the executed fixtures.
