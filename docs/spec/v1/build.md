# Projects and programs

## The project file

A folder with a `project.hor` is a project, and all scripts in it and in the
folders below belong to it.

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

| Field | |
| --- | --- |
| `name` | Letters, digits, spaces, `_` and `-`. Another project asks for it by this name |
| `namespace` | What the names of its scripts begin with. No two projects of a program may have the same, or one inside the other (R003) |
| `version` | Three numbers |
| `entry` | The function a program starts with, `func main()`, or `func main(args: list<text>): int` for the words of the command line and the number it ends with. Without `: int` nobody asks what it gives. It is a name and no text (T007) and can't be `private` (R002) |
| `entry_scene` | The file of the scene a game starts with, such as `"scenes/Main.scene.hor"` |
| `typing` | `loose`, `checked` or `strict`, see [typing modes](types.md#typing-modes). Without it a project is `checked`. The project that is started or given away decides, whatever those that it uses say |
| `allow_loose` | The namespaces in which a file may say `loose;` |
| `dependencies` | Other projects this one uses, `{ tools: 1.2.0 }` |
| `options` | What can be chosen when it is built, see [below](#leaving-parts-out) |
| `run`, `build` | How it is played and how it is given away, see [below](#playing-and-giving-away) |
| `lints` | How loud a [warning or a hint about speed](diagnostics.md) is, `{ W008: deny, S004: allow }`. There are `allow`, `warn` and `deny`. In a script `// hidl: allow(W008)` silences it for one line. Another code is an error (C006) |
| `uses` | What it may use of the computer: `fs`, `net`, `process`, `env`, `clock`, `entropy`, `ffi`, `ui`. What isn't named isn't there. Without this field all of it is |
| `rust_plugins` | The plugins written in Rust that it loads |
| `layers`, `tags` | The names a [game](games.md) has for them |
| `actions` | What a player can do and [with which keys](games.md#keys), `{ open_map: [M, Pad.Y] }` |
| `keep` | Files a game is published with although nothing names them |
| `authors` | Who made it, a text |
| `save_folder` | The folder in which a game [keeps what its players reach](games.md#what-a-game-keeps), a text that every system takes for a folder. Without it `name` and `authors` decide |
| `extension` | That it is an [extension of Hex](extensions.md), and its settings |

A project that others use needs `name`, `namespace` and `version`, and a program or
a game that is given away needs a `name`. One that is only checked and started
needs none of them. Without a `namespace` each script says its own, which can't be
one of another project (R003), and one that doesn't is on its own. The file is only read, so
nothing in it can be worked out, and a function in it is an error. A few more
fields are for the windows of Hex, and any other is an error.

**Dependencies** stand behind the project on the command line, as in `hidl run
shop ../tools`, and each needs exactly the version that is asked for. A project
sees what is `public` in those it names itself, not in those they need.
`hidl build` writes a `project.lock.hor` with a sum of all their files.

## Playing and giving away

`run` counts whenever a project is started from here, by Hex, `hidl run`, `hidl
test` or `hidl debug`. `build` counts for what is given away, by Publish in Hex
and by `hidl build`. Both may be missing, and so may each of their fields.

To play with `cheats` and never give them away, the project above gets a line in
one of the blocks, `run: { history: 60s, options: { cheats: true } }`. Only the
blocks of the project that is started or given away count. A dependency has its
`options` as they stand beside their names.

| Field | In `run` | In `build` | |
| --- | --- | --- | --- |
| `history` | `30s` | `0s` | How far a running game can go back in time, at most `600s`. `0s` keeps nothing |
| `history_memory` | `256` | `256` | The most megabytes that may take. Whichever is reached first counts, this or `history` |
| `snapshots` | `true` | `false` | Whether snapshots of the running game can be saved and loaded |
| `debug` | always | `false` | A build for people who test. `profile.debug` is true in it |
| `deny_warnings` | never | `false` | A warning ends the build |
| `test_limit` | `60s` | never | How long one [test](#tests) may take, at most `3600s` |
| `options` | | | Other values for the `options` of the project |
| `code` | `machine` | `machine` | `interpreted` reads the scripts step by step, which is many times slower. It only shows whether a mistake lies in the compiler |

A field that is unknown is C006, here and in the project itself, and an editor
offers to take it out. One in the wrong block or of the wrong kind is C005. The
first three only mean something for a game with scenes. Where nothing is kept, a
mistake in a script may not show its variables, since the tick before it is
needed for that.

What the command line says counts more than either block: `--code interpreted`,
`--debug`, `--deny-warnings` and `-D cheats=true`. With `=false` behind it a
switch is off although the project turns it on.

## Leaving parts out

`@if(…)` in front of a declaration, a member of a class, a field or a statement
keeps it only if the condition holds. What is left out is read, but neither
looked up nor checked, so it may use names that are only there on another
system.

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

| | |
| --- | --- |
| `target.os` | `"windows"`, `"macos"`, `"linux"`, `"web"`, `"android"` or `"ios"` |
| `target.arch` | `"x86_64"`, `"aarch64"` or `"wasm32"` |
| `profile.debug` | `false` in what is given away, or else `true` |
| `config.cheats` | The option of that name in `project.hor`, or what `-D cheats=…` says. It is a number, a text or a `bool` |

A condition has `==`, `!=`, `!`, `&&` and `||`, and nothing else. Anything else,
a system that doesn't exist, or an option nobody has declared is C005. These
names are known only there, so a script that needs one later says `@if(…) const`
as above. Scenes, prefabs and layouts have no `@if` (P004).

## The commands

What they work on is a script, a folder with a project, or nothing for the
folder you are in. Behind it stand the folders of the dependencies.

| | |
| --- | --- |
| `hidl new NAME` | Makes a folder with a new project, a terminal program or with `--2d` a small 2D game. Nothing that is there is written over |
| `hidl run` | Runs it. What stands behind `--` are its `args`. A game with scenes runs in the player, which takes them. A script that is saved meanwhile is [reloaded](games.md#changing-a-game-while-it-runs), and a line on stderr says so, or why not |
| `hidl check` | Says what is wrong with it without running it. `--perf-report` adds what makes it slow. `--sources-only` is for a copy of a project without its images, sounds and models, and says nothing about files that are missing |
| `hidl test` | Runs its [tests](#tests) |
| `hidl build` | Makes one file of it that runs without HIDL, machine code for this kind of computer with no source in it. `-o` is its name, and on Windows `.exe` is put behind it where that is missing. `profile.debug` is `false` in it. A game with scenes is published in Hex |
| `hidl fmt` | Writes a script, or all in a folder, the way all are written. `--check` only asks |
| `hidl debug`, `hidl dap`, `hidl lsp` | What editors speak with |

`hidl --help` has them all. A program ends with the number that `main` gives,
and with 1 when it fails or can't be built. Texts of errors go to stderr. It runs
as long as it takes, Ctrl+C ends it, and its lists, maps and objects may take 4 GB.

`hidl run` and `hidl debug` turn a script into machine code while it runs. That
and `--code interpreted`, which goes through it step by step, give the same results.

## Tests

A test is a function without parameters whose name begins with `test_` and
that gives a `bool`. `true` is good. `false` or a [fault](evaluation.md) is not,
and the others still run. Each starts with fresh `var`s of the file. One that gives
`false` is run once more to say which part of its last `&&` was wrong, and of a
comparison both sides. One that throws a text says that text and where it was thrown,
so `throw $"{n} coins, not 3";` tells more than `false`. `hidl test --only NAME` runs
the tests with `NAME` in their names. No game runs beside a test, unless it is
[one in a scene](games.md#tests-in-a-scene). A value of a file that needs one, such as `let first =
scenes.Main;`, is a fault only for a test that reads it.

```hor file=tests.hor
namespace Shop;

func test_a_rope_has_its_name(): bool => Item { name: "rope" }.name == "rope";
```

```sh
hidl test
```
```text
ok tests.hor test_a_rope_has_its_name
1 passed
```

Waiting takes no time in a test. `await 2s` moves its clock two seconds on and goes
on at once. A test may take as long as `test_limit` in the `run` of the project says,
`60s` if it says nothing, by its own clock and by that of the computer. One that isn't
done by then fails at the line it was on.

```text
FAIL tests.hor test_the_shop_opens: not done after 60 s, it waits (tests.hor:12)
```

A call of the library that sleeps or waits for another program can't be ended. The run
stops there, and says how many tests it didn't come to.

`hidl test --list` says which tests there are and runs none. `--message-format json` is
for programs. Each test is one line on stdout as soon as it is over, and what it prints
goes to stderr. Mistakes in the scripts come as `hidl check` tells them.

| Field | |
| --- | --- |
| `test`, `file`, `line` | Its name and where it begins. With `--list` the line has only these and `scene` |
| `scene` | The file of its scene, or `null` for a test without one |
| `result` | `passed`, `failed` or `skipped`. A test in a scene is skipped where there is no `horizon-player` |
| `ticks` | How many ticks of the game it took, or `null` for a test without a scene |
| `ms` | How long it took |
| `reason` | Why it failed or was skipped, or `null` |
| `at` | The `file` and `line` where it failed. `null` if it gave `false`, because then `reason` has the line |
| `kept` | `null` |

The last line counts them in `passed`, `failed` and `skipped`. `hidl test` ends with 0 only
if all of them passed, so one that was skipped doesn't look as if it were good.
