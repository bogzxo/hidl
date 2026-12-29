# Projects, options and builds

## project.hor

```hor file=project.hor
project {
    name: "Sales",
    namespace: Sales,
    version: 1.0.0,
    authors: "Ann Lee",
    entry: Sales.Main.main,
    typing: strict,
    uses: [fs, net],
    options: { offline: false },
    run: { options: { offline: true }, test_limit: 90s },
}
```

```hor file=scripts/Main.hor
namespace Sales.Main;

@if(target.os == "windows")
const HOME = "USERPROFILE";
@if(target.os != "windows")
const HOME = "HOME";

@if(config.offline)
func prices(): text => "from the last file";
@if(!config.offline)
func prices(): text => "from the server";

func main() {
    println(prices());
    @if(profile.debug) println(HOME.length > 0);
}
```

```sh
hidl run .
```
```text
from the last file
```

| Field | Meaning |
| --- | --- |
| `entry` | Entry function (`Namespace.function`); games use `entry_scene` instead |
| `typing` | `strict` (recommended for new code), `checked` (allows some inference), or `loose` |
| `uses` | Capability allowlist (omitting `uses` allows all capabilities) |
| `options` | Compile-time flags read via `@if(config.name)` and overridden with `hidl build -D offline=true` |
| `run`, `build` | Per-mode option and limit overrides |
| `dependencies` | Map of project `name` to version (`{ tools: 1.2.0 }`, quoted if containing spaces), passed on CLI as `hidl run . ../tools` |
| `rust_plugins` | Native Rust plugins ([plugins.md](plugins.md)) |
| `lints` | Per-warning level overrides (`{ W008: deny }` with `allow`, `warn`, or `deny`) |

- Scripts can live in any subdirectory (conventionally `scripts/`), and any nested directory with its own `project.hor` is a separate project.
- `@if(…)` conditionally compiles the following declaration or statement (`target.os` is `"windows"`, `"macos"`, `"linux"`, or `"web"`, and `profile.debug` is `false` in release builds).
- Put `namespace` at the top of every file.
- `private` restricts a declaration to its file, `internal` restricts it to the project, and `public` (or unmarked) exposes it to dependent projects, so mark library helpers `internal`.

## CLI commands

| Command | Purpose |
| --- | --- |
| `hidl new NAME [--2d \| --app]` | Scaffold a CLI project, 2D game, or [windowed app](windows.md) |
| `hidl check .` | Validate code (`--perf-report` for [speed](speed.md), `--message-format json` for tooling) |
| `hidl test .` | Run tests (`--only WORDS`, `--list`, `--seed N`) |
| `hidl run . -- ARGS` | Run project or single script (`hidl run FILE.hor`) |
| `hidl build . -o NAME` | Compile a standalone native executable without embedding source |
| `hidl fmt .` | Format code (`--check` verifies formatting without writing) |
| `hidl bench FILE.hor` | Benchmark `main` (native vs interpreter) |
| `hidl COMMAND --help` | Print all flags for a subcommand |
