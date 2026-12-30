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
| `name` | Project name (non-empty, no invisible chars or `/ \ : * ? " < > \|`; libraries require leading letter or digit and `[A-Za-z0-9 _-]`) |
| `namespace` | Root namespace prefix; can't collide or nest across projects in one program (`R003`) |
| `version` | Semantic version (`major.minor.patch`) |
| `entry` | Entry function (`func main()` or `func main(args: list<text>): int`; return value ignored without `: int`; identifier, not string, `T007`; can't be `private`, `R002`) |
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
| `keep` | Additional files included in published games even when unreferenced |
| `authors` | Author string |
| `save_folder` | Cross-platform directory name for [player saves](games.md#what-a-game-keeps) (defaults from `name` and `authors`) |
| `loading_screen` | `false` disables the 3D loading screen (default `true`) |
| `loading_image` | Custom loading screen image replacing the Horizon logo (`PNG`, `JPEG`, or Aseprite path) |
| `loading_color` | Loading screen background hex color (`"#101014"`) |
| `simulate_ahead` | `true` [simulates the next frame during rendering](games.md#simulating-ahead) (default `false`) |
| `fixed_update_budget_share` | Fraction of a frame interval for fixed-tick catch-up, from `0` to `1` (default `0.5`). `0` disables the budget. |
| `fullscreen` | `true` starts the game in [full screen](games.md#full-screen) (default `false`) |
| `soft_body_motion` | `true` enables soft motion for animated characters in 3D games (default `true`) |
| `extension` | [Hex extension](extensions.md) metadata and settings |

- Libraries require `name`, `namespace`, and `version`.
- Published programs and games require `name`, while local check and run require none of these fields.
- Without `namespace`, each script declares its own non-overlapping namespace (`R003`) or stands alone.
- `project.hor` is a pure data file where expressions and function declarations are syntax errors.
- Unknown fields in `project.hor` report `C006`, aside from a few Hex window metadata fields.
- Pass dependency folders after the project on the CLI (`hidl run shop ../tools`), matching requested versions exactly.
- Dependency visibility is non-transitive, exposing only `public` items from direct dependencies.
- `hidl build` writes `project.lock.hor` recording dependency file checksums.

## Playing and giving away

`run` applies to Hex play, `hidl run`, `hidl test`, and `hidl debug`. `build` applies to Hex Publish and `hidl build`. Both blocks and all fields are optional; only the root project's blocks take effect, while dependencies use their own declared `options` defaults.

| Field | `run` default | `build` default | Description |
| --- | --- | --- | --- |
| `history` | `30s` | Disallowed | Time-travel buffer duration (`0s` disables; max `600s`; games only) |
| `history_memory` | `256` | Disallowed | Time-travel RAM limit in MB (earliest of `history` or `history_memory` caps; games only) |
| `snapshots` | `true` | Disallowed | Allow runtime state snapshots (games only) |
| `debug` | Disallowed (always on) | `false` | Sets `profile.debug = true` and retains debug drawing |
| `deny_warnings` | Disallowed | `false` | Fails build on any warning |
| `test_limit` | `60s` | Disallowed | Per-[test](#tests) timeout (max `3600s`) |
| `options` | — | — | Overrides for project `options` |
| `code` | `machine` | `machine` | `interpreted` forces bytecode VM (for diagnosing compiler bugs) |

- Unknown fields in `run`, `build`, or the project root report `C006`, and an editor offers to remove them.
- A field in the wrong block or with the wrong type reports `C005`.
- Published games record history only when attached to a debugger.
- When history isn't recorded, runtime faults may omit live variables because the prior tick isn't available.
- CLI flags (`--code interpreted`, `--debug`, `--deny-warnings`, `-D key=value`) override `project.hor`.
- Pass `=false` on the CLI to disable an option enabled in `project.hor`.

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

- Conditions permit only `==`, `!=`, `!`, `&&`, and `||`.
- Invalid operators, unknown targets, or undeclared options report `C005`.
- Compile-time symbols exist only inside `@if(...)` (bind them to `@if(...) const` for runtime use).
- Scenes, prefabs, and layouts don't support `@if` (`P004`).

## The commands

Commands target a script path, a project directory, or the current directory when omitted, followed by dependency directories.

| Command | Behavior |
| --- | --- |
| `hidl new NAME` | Scaffolds a CLI project (`--app` desktop app, `--2d` 2D game); never overwrites existing files; derives namespace from ASCII letters (fallback `MyProject`) |
| `hidl run` | Runs script, project, or game (arguments after `--` pass to `args`); hot-reloads saved scripts and logs reload status to stderr |
| `hidl check` | Type-checks without executing; `--perf-report` adds speed hints; `--sources-only` skips missing-asset errors on source-only copies; `--message-format json` prints one JSON object per diagnostic (including `project.hor`, with `null` `file` and `line` when locationless) |
| `hidl test` | Runs [tests](#tests) |
| `hidl build` | Compiles a self-contained native executable with `profile.debug = false` and no embedded source (`-o NAME` sets output, adding `.exe` on Windows; omitted `-o` uses the project name such as `my-tool` or `AdasYard`; games publish via Hex) |
| `hidl skill` | Prints the `skills` directory beside `hidl`, or prints a named skill (`hidl skill NAME`) |
| `hidl fmt` | Formats scripts (`--check` verifies without writing) |
| `hidl debug`, `hidl dap`, `hidl lsp` | Editor debugger and language-server protocols |

- Run `hidl --help` for the full option list.
- Exit code matches `main`'s return value, or `1` on compile or runtime error.
- Error messages print to stderr.
- No execution time limit applies (`Ctrl+C` interrupts), and lists, maps, and objects may use up to 4 GB of memory.
- `hidl run` and `hidl debug` compile to machine code at run time.
- Running with `--code interpreted` produces identical results.

## Tests

A top-level `test "description" { ... }` declares a test whose description must be unique within its file.

- A test returns nothing and passes when no [`assert`](evaluation.md#assert) or runtime [fault](evaluation.md) occurs.
- Remaining tests still run after a failure.
- Each test starts with freshly initialized file-level `var`s.
- `hidl test --only WORDS` runs an exact description match, or all tests containing `WORDS`.
- `hidl test scripts/Shop.hor` runs tests in that file with full project context.
- Unless marked `@scene` ([Tests in a scene](games.md#tests-in-a-scene)), no game engine runs beside a test.
- File-level values requiring a game (such as `let first = scenes.Main;`) fault only if read by a test.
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

- Parameter spaces with at most 2,000 combinations run exhaustively.
- Larger spaces run 200 cases: minimum range bounds first, maximum bounds next, then random values biased toward small numbers.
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
- Unbounded numbers range within `±1,000,000,000`, and strings and lists generate up to 16 elements.
- Generated values that violate type invariants are excluded.
- When any case fails, `hidl test` shrinks to the simplest case failing at the same site and suppresses output from other cases.
- Each run generates fresh random cases, and `hidl test --seed N` replays a prior run's cases.
- Each case resets file-level `var`s, and all cases share the test's `test_limit`.
- `@scene` tests can't take parameters.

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
- Blocking native library calls (such as sleeping subprocesses) can't be canceled, stopping the test run and reporting how many tests weren't reached.

```text
FAIL tests.hor: the shop opens
  tests.hor:12: not done after 60 s, it waits
```

### In the debugger

- Launch a single test via `"test": "description"` in editor launch config or `hidl debug FILE --test "description"`.
- Virtual time applies, and a failed `assert` breaks at its line like any other fault.
- Parameterized tests start on the simplest failing case, or the first case if all pass.
- `"seed"` in launch config or `--seed` on the CLI replays a specific seed from `hidl test`.
- Editing while paused re-runs the test with the same values.
- `@scene` tests require `horizon-player`.

### Lists and programs

- `hidl test --list` prints test metadata without running any test.
- `--message-format json` streams one JSON object per test on stdout (compile errors use `hidl check` format):

| Field | Value |
| --- | --- |
| `test`, `file`, `line` | Description and location (`--list` emits only these plus `scene`) |
| `scene` | Scene path or `null` |
| `result` | `"passed"`, `"failed"`, or `"skipped"` (scene tests skip when `horizon-player` is absent) |
| `ticks`, `ms` | Game ticks (`null` without scene) and wall-clock milliseconds |
| `cases`, `seed` | Case count (`null` if unparameterized) and replay seed (`null` if exhaustive or unparameterized) |
| `reason`, `at` | Failure/skip reason and `{ file, line }`, or `null` when outside any script |
| `printed`, `kept` | Tail of output (max 200 lines / 16 KB, failing case only for parameterized tests) or `null`; `kept` is `null` |

- The final JSON line reports totals for `passed`, `failed`, and `skipped`.
- `hidl test` exits `0` only if every selected test passed (skipped tests cause a non-zero exit).
