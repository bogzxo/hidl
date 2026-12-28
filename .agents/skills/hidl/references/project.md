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
| `entry` | The function that starts, `Namespace.function`. A game has `entry_scene` instead |
| `typing` | `strict` asks for a type everywhere and is right for new projects. `checked` lets some out, `loose` checks little |
| `uses` | What the program may use of the computer. What isn't named is an error. Without the field everything is allowed |
| `options` | Constants that `@if(config.name)` asks for. `hidl build -D offline=true` sets one |
| `run`, `build` | Other settings for running it here, and for giving it away |
| `dependencies` | Other projects by the `name` in their `project.hor`, `{ tools: 1.2.0 }`, in quotes if it has a space. Give their folders behind the project: `hidl run . ../tools` |
| `rust_plugins` | [Plugins](plugins.md) |
| `lints` | `{ W008: deny }` with `allow`, `warn` or `deny` for a warning |

Scripts may lie in any folder, by custom in `scripts/`. A folder with a `project.hor` of its own is another project.

- `@if(…)` keeps the declaration or statement behind it only if the condition holds. `target.os` is `"windows"`, `"macos"`, `"linux"` or `"web"`,
  `profile.debug` is false in what is given away.
- `namespace` at the top of each file. `private func` stays in its file, `internal` in the project, `public` is for projects that depend on this one.
  They also see what has no such word, so mark the helpers of a library `internal`.

## Commands

| Command | |
| --- | --- |
| `hidl new NAME`, with `--2d` or `--app` | A new terminal program, 2D game or [application with a window](windows.md) |
| `hidl check .` | Errors and warnings. `--perf-report` adds [speed](speed.md), `--message-format json` is for tools |
| `hidl test .` | `--only WORDS`, `--list`, `--seed N` |
| `hidl run . -- ARGUMENTS` | `hidl run FILE.hor` for a single file |
| `hidl build . -o NAME` | One executable for this kind of computer. The source isn't in it |
| `hidl fmt .` | `hidl fmt --check .` only asks |
| `hidl bench FILE.hor` | Measures `main` |
| `hidl COMMAND --help` | All options |
