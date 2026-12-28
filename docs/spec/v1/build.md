# Projects and programs

## The project file

A directory containing `project.hor` defines a project. All `.hor` scripts in it and its subdirectories belong to the project (files with a second suffix like `.scene.hor` are data files). Excluded directories (listed by `hidl check` if they contain scripts):

- Directories starting with `.`, or named `target`, `dist`, `publish`, `build`, `out`, `node_modules`, `bin`, or `obj`.
- Subdirectories containing their own `project.hor` (separate projects).
- Symbolic links.

```hor file=project.hor
project {
    name: "shop",
    namespace: Shop,
    version: 1.2.0,
    entry: Shop.main,
    typing: strict,
    options: {
        /// Everything costs nothing.
        cheats: false,
    },
    run: { history: 60s },
    build: { deny_warnings: true },
}
```

| Field | Description |
| --- | --- |
| `name` | Project name (non-empty, no control chars or `/ \ : * ? " < > \|`; libraries require leading alphanumeric and `[A-Za-z0-9 _-]`) |
| `namespace` | Root namespace prefix; can't collide or nest across projects in one program (`R003`) |
| `version` | Semantic version (`major.minor.patch`) |
| `entry` | Entry function (`func main()` or `func main(args: list<text>): int`; identifier, not string, `T007`; can't be `private`, `R002`) |
| `entry_scene` | Initial scene path for games (`"scenes/Main.scene.hor"`) |
| `typing` | `loose`, `checked` (default), or `strict`; root project's mode governs dependencies; see [Typing modes](types.md#typing-modes) |
| `allow_loose` | Namespaces permitted to use file-level `loose;` |
| `dependencies` | Exact-version dependency map (`{ tools: 1.2.0 }`) |
| `options` | Compile-time build flags; see [Leaving parts out](#leaving-parts-out) |
| `run`, `build` | Local run vs release build configuration; see [Playing and giving away](#playing-and-giving-away) |
| `lints` | Override warning/speed severity (`allow`, `warn`, `deny`; unknown code is `C006`; inline `// hidl: allow(W008)`) |
| `uses` | Capability allowlist (`fs`, `net`, `process`, `env`, `clock`, `entropy`, `ffi`, `ui`; all enabled when omitted) |
| `rust_plugins` | Native Rust plugins loaded by the project |
| `layers`, `tags` | Collision/render layers and entity tags for [games](games.md) |
| `actions` | Custom input bindings (`{ open_map: [M, Pad.Y] }`); see [Keys](games.md#keys) |
| `keep` | Additional asset paths/patterns forced into published games |
| `authors` | Author string |
| `save_folder` | Cross-platform directory name for [player saves](games.md#what-a-game-keeps) (defaults from `name` and `authors`) |
| `loading_screen` | `false` disables the 3D loading screen (default `true`) |
| `loading_image` | Custom loading screen image (`PNG`, `JPEG`, or Aseprite path) |
| `loading_color` | Loading screen background hex color (`"#101014"`) |
| `extension` | [Hex extension](extensions.md) metadata and settings |

- Libraries require `name`, `namespace`, and `version`; published programs/games require `name`; local check/run requires none of them.
- Without `namespace`, each script declares its own non-overlapping namespace (`R003`) or remains isolated.
- `project.hor` is a pure data file: expressions and calls are syntax errors, and unknown fields are `C006` (aside from Hex window metadata).
- Pass dependency folders after the project on the CLI (`hidl run shop ../tools`); versions must match exactly.
- Dependency visibility is non-transitive: only direct dependencies' `public` items are visible.
- `hidl build` writes `project.lock.hor` recording dependency file checksums.

## Playing and giving away

`run` applies to Hex play, `hidl run`, `hidl test`, and `hidl debug`. `build` applies to Hex Publish and `hidl build`. Both blocks and all fields are optional; only the root project's blocks take effect (dependencies use their own declared `options` defaults).

| Field | `run` default | `build` default | Description |
| --- | --- | --- | --- |
| `history` | `30s` | Disallowed | Time-travel buffer duration (`0s` disables; max `600s`; games only) |
| `history_memory` | `256` | Disallowed | Time-travel RAM limit in MB (earliest of `history` or `history_memory` caps; games only) |
| `snapshots` | `true` | Disallowed | Allow runtime state snapshots (games only) |
| `debug` | Always on | `false` | Sets `profile.debug = true` and retains debug drawing |
| `deny_warnings` | Disallowed | `false` | Fails build on any warning |
| `test_limit` | `60s` | Disallowed | Per-[test](#tests) timeout (max `3600s`) |
| `options` | — | — | Overrides for project `options` |
| `code` | `machine` | `machine` | `interpreted` forces bytecode VM (for diagnosing compiler bugs) |

- Unknown fields report `C006`; misplaced or mistyped fields report `C005`.
- Published games record history only when attached to a debugger; with history disabled, runtime faults may omit live variables because the prior tick isn't recorded.
- CLI flags (`--code interpreted`, `--debug`, `--deny-warnings`, `-D key=value`) override `project.hor`; pass `=false` to disable a project-enabled flag.

## Leaving parts out

`@if(condition)` before a declaration, class member, field, or statement includes it only when `condition` is true. Excluded branches are parsed but not name-resolved or type-checked.

```hor file=main.hor
namespace Shop;

@if(target.arch == "wasm32") const WHERE = "in a browser";
@if(target.arch != "wasm32") const WHERE = "on a computer";

struct Item {
    name: text,
    @if(config.cheats) free: bool = true,
}

func main(args: list<text>): int {
    println(WHERE);
    println(Item { name: "rope" });
    @if(!profile.debug) { println("This is the real one."); }
    0
}
```

```sh
hidl run -D cheats=true
```
```text
on a computer
Item { name: "rope", free: true }
```

| Symbol | Values |
| --- | --- |
| `target.os` | `"windows"`, `"macos"`, `"linux"`, `"web"`, `"android"`, `"ios"` |
| `target.arch` | `"x86_64"`, `"aarch64"`, `"wasm32"` |
| `profile.debug` | `false` in release builds, `true` otherwise |
| `config.<name>` | Project `options` value or `-D name=...` (`int`/`float`, `text`, or `bool`) |

- Conditions permit only `==`, `!=`, `!`, `&&`, and `||`; invalid operators, targets, or undeclared options report `C005`.
- Compile-time symbols exist only inside `@if(...)` (bind them to `@if(...) const` for runtime use).
- Scenes, prefabs, and layouts don't support `@if` (`P004`).

## The commands

Commands target a script path, a project directory, or the current directory when omitted, followed by dependency directories.

| Command | Behavior |
| --- | --- |
| `hidl new NAME` | Scaffolds a CLI project (`--app` desktop app, `--2d` 2D game); never overwrites existing files; derives namespace from ASCII letters (fallback `MyProject`) |
| `hidl run` | Runs script, project, or game (arguments after `--` pass to `args`); hot-reloads saved scripts and logs reload status to stderr |
| `hidl check` | Type-checks without executing (`--perf-report`, `--sources-only`, `--message-format json` with NDJSON diagnostics) |
| `hidl test` | Runs [tests](#tests) |
| `hidl build` | Compiles a self-contained native executable with `profile.debug = false` and no embedded source (`-o NAME`, adds `.exe` on Windows; games publish via Hex) |
| `hidl skill` | Prints the `skills` directory beside `hidl`, or prints a named skill (`hidl skill NAME`) |
| `hidl fmt` | Formats scripts (`--check` verifies without writing) |
| `hidl debug`, `hidl dap`, `hidl lsp` | Editor debugger and language-server protocols |

- Run `hidl --help` for the full option list.
- Exit code matches `main`'s return value, or `1` on compile/runtime error; diagnostics print to stderr.
- No execution time limit applies (`Ctrl+C` interrupts); heap limit for lists, maps, and objects is 4 GB.
- `hidl run` and `hidl debug` JIT-compile to machine code; `--code interpreted` produces identical results.

## Tests

A top-level `test "description" { ... }` declares a test (descriptions must be unique per file).

- Passes when no [`assert`](evaluation.md#assert) or runtime [fault](evaluation.md) occurs; subsequent tests still run after a failure.
- Each test starts with freshly initialized file-level `var`s.
- `hidl test --only WORDS` runs an exact description match, or all tests containing `WORDS`.
- `hidl test scripts/Shop.hor` runs tests in that file with full project context.
- Unless marked `@scene` ([Tests in a scene](games.md#tests-in-a-scene)), no game engine runs; top-level game-dependent values like `let first = scenes.Main;` fail only if read by a test.
- Published games exclude all `test` blocks.

```hor file=tests.hor
namespace Shop;

test "a rope has its name" { assert Item { name: "rope" }.name == "rope"; }
```

```sh
hidl test
```
```text
ok tests.hor: a rope has its name
1 passed
```

### Tests with parameters

Parameterized tests generate input cases automatically:

- Spaces with at most 2,000 combinations run exhaustively; larger spaces run 200 cases (minimum range bounds, maximum bounds, then random biased toward small values).
- Range bounds may reference earlier parameters.

```hor file=steps.hor
namespace Shop;

test "a step to the right stays inside" (width: int in 1 to 64, x: int in 0..width) {
    let right = min(x + 1, width - 1);
    assert right >= x && right < width;
}
```

```sh
hidl test --only right
```
```text
ok steps.hor: a step to the right stays inside, 200 cases
1 passed
```

- Supported parameter types: numbers, `bool`, `text`, vectors, enums, unions, structs of those, `list<T>` of those, and nullable (`?`) variants.
- Unbounded numbers range within `±1,000,000,000`; strings and lists generate up to 16 elements; inputs violating type invariants are discarded.
- On failure in sampled runs, `hidl test` shrinks to the minimal counterexample failing at the same site, prints only that case's output, and prints `--seed N` to replay.
- Each case resets file-level `var`s, and all cases share the test's `test_limit`; `@scene` tests can't take parameters.

```text
FAIL sums.hor: a sum stays small
  sums.hor:4: `a + b < 100` is false
    left:  100
    right: 100
    given: a: 1, b: 99
    use `--seed 4711` to repeat the same cases
```

### Time

- `await 2s` advances a virtual clock immediately with no wall-clock sleep.
- Exceeding `run.test_limit` (default `60s`) in either virtual or wall-clock time fails the test at its active line.
- Blocking native library calls (such as sleeping subprocesses) can't be canceled; the runner aborts and reports skipped remaining tests.

```text
FAIL tests.hor: the shop opens
  tests.hor:12: not done after 60 s, it waits
```

### In the debugger

- Launch a single test via `"test": "description"` in editor launch config or `hidl debug FILE --test "description"`.
- Virtual time applies, failed `assert` breaks at the failing line, parameterized tests start on the minimal failing case (or first case if passing), and `"seed"`/`--seed` replays a specific seed.
- Editing while paused re-runs with the same inputs; `@scene` tests require `horizon-player`.

### Lists and programs

- `hidl test --list` prints test metadata without executing.
- `--message-format json` streams one JSON object per test on stdout (compile errors use `hidl check` format):

| Field | Value |
| --- | --- |
| `test`, `file`, `line` | Description and location (`--list` emits only these plus `scene`) |
| `scene` | Scene path or `null` |
| `result` | `"passed"`, `"failed"`, or `"skipped"` (scene tests skip when `horizon-player` is absent) |
| `ticks`, `ms` | Game ticks (`null` without scene) and wall-clock milliseconds |
| `cases`, `seed` | Case count and replay seed, or `null` |
| `reason`, `at` | Failure/skip reason and `{ file, line }`, or `null` |
| `printed`, `kept` | Tail of output (max 200 lines / 16 KB, failing case only for parameterized tests) or `null`; `kept` is `null` |

- Final summary reports `passed`, `failed`, and `skipped`; `hidl test` exits `0` only if every selected test passed (skipped tests cause non-zero exit).
