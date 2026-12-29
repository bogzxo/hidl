# Running scripts and static projects

CLI behavior and fixture tests for `hidl` ([command specification](../../spec/v1/build.md#the-commands)). The executable fixture project lives in [tool](../../../rust/crates/hidl-cli/tests/fixtures/tool).

```hor file=tool/project.hor
project { name: "tool", namespace: Tool, version: 1.0.0, entry: Tool.Commands.start, dependencies: { lib: 1.0.0 } }
```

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

- From the fixtures directory, `hidl run tool library -- a --flag` exits with status `4`.
- `hidl test tool library` runs and passes both tests.
- `hidl check tool/project.hor library` checks the linked program without executing initializers.
- `hidl check --packages tool library` runs static package resolution alone.
- `hidl build --emit-mir` prints verified MIR (see [build.md](build.md) for targets and options).
- Dependency roots must be passed explicitly on the command line.
- Passing a directory or `project.hor` selects a package, while omitting the target selects the current directory.
- Executable projects require a qualified `entry` taking zero parameters or one `list<text>` and returning nothing or `int`.
- An unknown `entry` reports `R001`, a `private` entry reports `R002`, and a quoted name or invalid signature reports `T007`.
- `args` receives only tokens after `--`, and portable process exit codes range from `0` through `255`.
- For standalone files, `hidl run scripts/go.hor -- 🐾` exits with status `7`.
- Standalone imports resolve relative to the input folder and load only explicitly named source files.
- Standalone `main` is optional (zero parameters, unit return), and without `main` only module initializers run.
- Runtime failures report file, line, byte range, and VM code (such as `V001` for integer division by zero).
- Top-level `test "..." { ... }` blocks are compiled under their quoted descriptions so script names can't collide with or call them.
- Each test runs with fresh globals and core exports, fails on `V013` or any other trap, and doesn't prevent remaining tests from running.
- Running `hidl test` with zero discovered tests exits with an error.
- `hidl replay record --ticks 600 --out run.rec game.hor` runs `tick`, records effects and boundary state digests, and verifies every tick from its snapshot (see [replay.md](../runtime/replay.md)).
- `hidl replay verify run.rec game.hor` replays a saved recording strictly and checks state digests.
- `hidl fmt scripts/format.hor` reformats a file or folder in place, while `hidl fmt --check scripts/format.hor` exits `1` on differences without writing.
- Malformed input reports a syntax error and remains untouched.
- Diagnostic paths are printed relative to the current directory.
- `src/terminal.rs` defines one-line command help and per-command `hidl COMMAND --help` text.
- Setting `HIDL_PHASES=1` prints per-phase compile timings to stderr.
- Run `cargo test -p hidl-cli` to verify both CLI behavior and that the `hor file=tool/` blocks above match the test fixtures.
