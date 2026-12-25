# Extensions of Hex

An extension is a [project](build.md) in a folder of its own that says what it
is in `extension`. Everything it can do with the editor stands behind `hex.`,
without a `using` and without `dependencies`.

```hor file=project.hor
project {
    name: "To do",
    namespace: Todo,
    version: 1.0.0,
    entry: Todo.main,
    typing: strict,
    authors: "bogz",
    extension: {
        about: "Every TODO of the file in a menu, and in Problems.",
        settings: {
            tag: { title: "Tag", about: "The word that is looked for.", default: "TODO" },
            in_problems: { title: "In Problems", default: true },
        },
    },
}
```

```hor file=main.hor
namespace Todo;

func found(): list<hex.Problem> {
    let found: list<hex.Problem> = [];
    for at, line in hex.lines() ?? [] {
        let column = core.text.index_of(line, settings.tag);
        if column >= 0 {
            found.push({ message: core.text.trim(line), line: at + 1, column: column + 1, severity: hex.Severity.warning });
        }
    }
    return found;
}

@command("Go to a TODO", shortcut: "Ctrl+Alt+T")
func go_to_one() {
    let all = found();
    let picked = await hex.menu(all.map(one => one.message), about: all.map(one => $"line {one.line}"));
    if picked != null {
        hex.select({ line: all[picked].line, column: all[picked].column });
    }
}

func keep_up(file: text) {
    if settings.in_problems {
        hex.problems(file, found());
    }
}

func main() {
    hex.on_open(keep_up);
    hex.on_save(keep_up);
}
```

- **`@command("…")`** puts a function into the palette of Hex, and on some keys with
  `shortcut`. It takes nothing and gives nothing.
- **`entry`** is the function Hex starts when a folder is opened. It says what else
  the extension waits for, and is done. Without an `entry` the extension runs only when
  one of its commands is picked, so it costs nothing until then.

A function that shows a menu or asks for a text waits for the user with `await`, and the
rest of Hex goes on in the meantime. `await 200ms` waits as well, and none of
that waiting counts. Between two waits an extension has a second, or Hex stops it.

Each function given to `hex.on_save` and the others like it runs by itself. If
one waits or fails, the next has its turn all the same. What `hex.on_tab` runs
has 50 ms, because somebody waits for the key. After that Tab is an indent, and
Hex says which extension was too slow. If such a function waits, the key is taken.

`name`, `version` and `authors` are shown in the list of extensions, with
`about` below them.

## Settings

Hex shows a row for each entry in `settings` and keeps what the user chooses.
In the script `settings.tag` is what it is at the moment. The `default` says
what kind it is:

| `default` | In Hex | In the script | What else it may have |
| --- | --- | --- | --- |
| `true`, `false` | A switch | `bool` | |
| `"TODO"` | A line of text | `text` | `kind: path` for one that names a file |
| `"low"` with `choices` | A list | `text` | `choices: { low: { title: "Low", about: "…" }, high: {} }` |
| `4` | A whole number | `int` | `least`, `most` and `step` |
| `4.0` | A number | `float` | the same |

A script changes one with `hex.set_setting("tag", "FIXME")`. A name that isn't
there is R001. The names `settings` and `Settings` are taken in a project with
settings.

An extension may read and write what a setting of `kind: path` names, so only the
user picks one. `hex.set_setting` can put it back to its `default` and nothing
else, and a path that stands in `default` opens nothing by itself.

Every setting may have a `title` and an `about`. Without a `title` the name is
shown, `trailing_commas` as "Trailing commas".

## Files

An extension reads and writes in the folder that is open, in `hex.kept_folder()`
and what the user picked in a setting of `kind: path`. What it keeps goes into
`hex.kept_folder()`, `hex.write($"{hex.kept_folder()}/mine.hor", …)`, which an
update leaves alone.

Its own folder is only there to be read, with `hex.read` and `hex.data`. It is as
it was when the extension started, so a file that comes later isn't seen, and
neither are links, hidden files and folders such as `build` and `out`. Writing there, into
the folder of another extension or into the files of Hex is a mistake, also if
that folder is the one that is open. So is writing to `.git`, `.hex` or a
`*.hex-workspace`, wherever it is.

A path on another computer or another drive is a mistake in every function that
takes one, unless a folder there is open or the user picked it in a setting.
`hex.find_up` looks for a plain name such as `"Cargo.toml"`, and one with a
folder in it is a mistake too.

## Everything behind `hex.`

<!-- This part is written by the test `the_functions_of_hex_are_all_here`, from the library itself. -->

| | |
| --- | --- |
| `struct Position { line: int, column: int }` | A place in the file on screen. The first line is 1, and so is the first column. |
| `struct Selection { text: text, from: Position, to: Position, caret: Position }` | What is selected, and where. `caret` is one of its two ends. |
| `struct Problem { message: text, line: int, column: int = 1, warning: bool = false }` | Something that `problems` shows. As a warning it is yellow and not red. |
| `enum Side { left, right }` | The two sides of the window beside the text. |
| `version(): text` | The version of Hex, `"1.4.0"`. |
| `folder(): text` | The folder the extension is in. |
| `title_note(message: text)` | Writes something small into the title bar, in place of what the extension wrote there before. |
| `say(message: text)` | Says something in the bar at the bottom, behind the name of the extension. |
| `warn(message: text)` | Says in the bar at the bottom what went wrong. |
| `command(name: text, run: func(), shortcut: text? = null)` | Puts a command into the palette, and on some keys if `shortcut` names them, as in `"Ctrl+Alt+E"`. A second one of the same name takes the place of the first. |
| `setting(name: text): dynamic` | What the user chose for one of the `settings` in `project.hor`, or its `default`. |
| `set_setting(name: text, value: dynamic)` | Changes one of the extension's settings, as if the user had done it. |
| `show_side(side: Side, shown: bool = true)` | Shows or hides one side of the window. |
| `side_shown(side: Side): bool` |  |
| `file(): text?` | The path of the file on screen, `null` if there is none or it was never saved. |
| `lines(first: int = 1, last: int? = null): list<text>?` | The lines of the file on screen as they are typed, from `first` to `last` with both, or all of them. `null` if there is no file. |
| `caret(): Position?` | Where the caret is, `null` if there is no file. |
| `selection(): Selection?` | What is selected. `text` is empty and both ends are the caret if nothing is, and it is `null` if there is no file. |
| `select(from: Position, to: Position? = null)` | Selects from one place to another, or puts the caret at `from`. |
| `replace(from: Position, to: Position, written: text, caret: int? = null)` | Puts `written` in place of what is between two places, as one step to undo. The caret then stands behind it, or behind so many letters of it as `caret` says. |
| `problems(file: text, found: list<Problem>)` | Shows these in Problems for a file, in place of what the extension had shown for it. |
| `open(path: text)` | Opens a file, as if the user had picked it. |
| `exists(path: text): bool` |  |
| `read(path: text): text?` | What is in a file, `null` if it isn't there or can't be read. |
| `write(path: text, content: text)` | Writes a file, with the folders it needs. The file on screen changes there and can be undone. |
| `find_up(from: text, name: text): text?` | The nearest file or folder of this name in the folders around `from`. |
| `copy(content: text)` |  |
| `copied(): text` | What was copied last, in Hex or anywhere else. |
| `menu(choices: list<text>): int?` | Shows a menu and waits until one of these is picked. Gives its place, 0 for the first, or `null` if none was. |
| `prompt(title: text, message: text = "", value: text = "", button: text = "OK"): text?` | Asks for one line of text and waits for it. `null` if the user changed their mind. |
| `every(time: duration, run: func())` | Runs something over and over, with `time` between, a tenth of a second at least. |
| `after(time: duration, run: func())` | Runs something once, after `time`. |
| `on_open(run: func(text))` | Runs `run` with the path of a file when it was opened and is on screen. |
| `on_save(run: func(text))` | Runs `run` with the path of a file when it was saved. |
| `on_change(run: func(text))` | Runs `run` with the path of the file on screen when it was typed into. |
| `on_tab(run: func(): bool)` | Runs `run` when Tab is pressed. It says whether it did something, and if not Tab is an indent as always. |
| `on_setting(run: func(text))` | Runs `run` with the name of a setting when the user changed it. |
| `watch(path: text, run: func(text))` | Runs `run` with the path of this file when another program changed it. |
