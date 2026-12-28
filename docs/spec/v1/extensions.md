# Extensions for Hex

An extension is a project in its own folder with an `extension` block in
`project.hor`. The API of the editor is available as `hex.`, without `using` or
`dependencies`.

```hor file=project.hor
project {
    name: "To do",
    namespace: Todo,
    version: 1.0.0,
    entry: Todo.main,
    typing: strict,
    authors: "bogz",
    extension: {
        about: "Lists the TODO comments of the active file in a menu and in Problems.",
        settings: {
            tag: { title: "Tag", about: "The word to search for.", default: "TODO" },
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

- **`@command("…")`** adds a function to the command palette of Hex, optionally with a
  `shortcut`. The function has no parameters and no return value.
- **`entry`** is the function that Hex runs when a folder is opened. It registers event
  handlers and returns. Without an `entry`, the extension only runs when one of its
  commands is selected, so it has no cost until then.

Functions that show a menu or ask for text wait for the user with `await`, without
blocking Hex. `await 200ms` waits as well. Waiting time isn't counted. Between two waits,
an extension can run for up to one second, and `main` for up to two, then Hex stops it.

Each handler passed to `hex.on_save` and similar functions runs independently. If one
waits or fails, the others still run. Handlers of `hex.on_tab` have a limit of 50 ms,
because the user is waiting for the key. After that, Tab indents, and Hex reports which
extension was too slow. If such a handler waits, the key counts as handled.

The list of extensions shows `name`, `version` and `authors`, with `about` below. As in
every project, `name` must start with a letter or digit and can only contain a-z, A-Z,
0-9, spaces, `-` and `_`.

## Settings

Hex shows a row for each entry in `settings` and stores the value. In scripts,
`settings.tag` is the current value. The `default` determines the type:

| `default` | In Hex | In scripts | Additional fields |
| --- | --- | --- | --- |
| `true`, `false` | Switch | `bool` | |
| `"TODO"` | Text field | `text` | `kind: path` for file paths |
| `"low"` with `choices` | List | `text` | `choices: { low: { title: "Low", about: "…" }, high: {} }` |
| `4` | Integer | `int` | `least`, `most` and `step` |
| `4.0` | Number | `float` | `least`, `most` and `step` |

Scripts change a setting with `hex.set_setting("tag", "FIXME")`. Unknown names are
reported as R001. In projects with settings, the names `settings` and `Settings` are
reserved.

An extension can read and write the files that a setting of `kind: path` names, so only
the user can select one. `hex.set_setting` can only reset it to its `default`, and a path
in `default` doesn't grant access by itself.

All settings can have a `title` and an `about`. Without a `title`, the name is used, for
example "Trailing commas" for `trailing_commas`.

## Files

Extensions can read and write in the open folder, in `hex.kept_folder()` and in paths
that the user selected in a setting of `kind: path`. Store data in `hex.kept_folder()`,
for example `hex.write($"{hex.kept_folder()}/mine.hor", …)`. Updates don't change it.

The extension's own folder is read-only, with `hex.read` and `hex.data`. It contains the
files as they were when the extension started. Files added later, links, hidden files
and folders such as `build` and `out` aren't available. Writing to this folder, to the
folder of another extension or to the files of Hex is an error, even if that folder is
open. The same applies to `.git`, `.hex` and `*.hex-workspace` in any location.

Paths on another machine or drive are an error in every function, unless a folder there
is open or the user selected the path in a setting. `hex.find_up` expects a file name
such as `"Cargo.toml"`. A name that contains a folder is an error.

## API of `hex.`

<!-- This part is written by the test `the_functions_of_hex_are_all_here`, from the library itself. -->

| | |
| --- | --- |
| `struct Position { line: int, column: int }` | Position in the active file. Lines and columns start at 1. |
| `struct Selection { text: text, from: Position, to: Position, caret: Position }` | The selected text and its range. `caret` is one of the two ends. |
| `enum Severity { error, warning, info }` | Severity of an entry in Problems. |
| `struct Problem { message: text, line: int, column: int = 1, severity: Severity = Severity.error }` | Entry in Problems, for `problems`. |
| `version(): text` | Version of Hex, for example `"1.4.0"`. |
| `folder(): text` | Folder of the extension, for reading its own files. Contains the files as they were when the extension started. Read-only, see `kept_folder` for writing. |
| `kept_folder(): text` | Folder for data that the extension stores for the user, for example `$"{hex.kept_folder()}/mine.hor"`. It always exists, and updates don't change it. |
| `title_note(message: text)` | Shows a short text in the title bar. Replaces the previous one of this extension. |
| `say(message: text)` | Shows a message in the status bar, after the name of the extension. |
| `warn(message: text)` | Shows a warning in the status bar. |
| `set_setting(name: text, value: dynamic)` | Changes a setting of the extension, as if the user had changed it. Settings of `kind: path` can only be reset to their default, because the extension can read and write the files they name. Only the user can select such a path. |
| `file(): text?` | Path of the active file, or `null` if there is none or it has never been saved. |
| `lines(first: int = 1, last: int? = null): list<text>?` | Lines of the active file including unsaved changes, from `first` to `last` inclusive, or all of them. `null` if there is no file. |
| `selection(): Selection?` | The current selection. Without one, `text` is empty and both ends are at the caret. `null` if there is no file. |
| `select(from: Position, to: Position? = null)` | Selects a range, or moves the caret to `from`. |
| `replace(from: Position, to: Position, written: text, caret: int? = null)` | Replaces a range with `written`, as a single undo step. The caret is placed after the new text, or `caret` letters after its start. |
| `indent(): text` | One level of indentation in the active file, a tab or spaces. Without a file, the one from the settings. |
| `problems(file: text, found: list<Problem>)` | Shows these entries in Problems for a file. Replaces the previous ones of this extension for that file. |
| `open(path: text)` | Opens a file in the editor. |
| `exists(path: text): bool` | Whether a file or folder exists. |
| `read(path: text): text?` | Content of a file, or `null` if it doesn't exist or can't be read. |
| `data(path: text): dynamic` | Content of a data file, for example `snippets { "for": { … } }`, as an object with its entries. `null` if the file doesn't exist or has errors. Errors are shown in Problems with their line. |
| `write(path: text, content: text)` | Writes a file and creates missing folders. If it is the active file, its text changes in the editor and can be undone. Use `kept_folder()` for data of the extension. The extension's own folder, other extensions, the files of Hex, and any `.git`, `.hex` or `*.hex-workspace` can't be written. |
| `find_up(from: text, name: text): text?` | The nearest file or folder with this name in `from` and its parent folders. `name` can't contain a folder. |
| `copy(content: text)` | Copies text to the clipboard. |
| `menu(choices: list<text>, about: list<text>? = null): int?` | Shows a menu and waits for a choice. Returns its index, starting at 0, or `null` if the menu was closed. `about` has a description for each entry, shown in small gray text. |
| `prompt(title: text, message: text = "", value: text = "", button: text = "OK"): text?` | Asks for a line of text and waits for it. Returns `null` if the user cancels. |
| `every(time: duration, run: func())` | Runs a function repeatedly, every `time`. The minimum is 100 ms. |
| `after(time: duration, run: func())` | Runs a function once, after `time`. |
| `on_open(run: func(text))` | Runs `run` with the path of a file after it was opened and shown. |
| `on_save(run: func(text))` | Runs `run` with the path of a file after it was saved. |
| `on_change(run: func(text))` | Runs `run` with the path of the active file after its text was edited. |
| `on_tab(run: func(): bool)` | Runs `run` when Tab is pressed. It returns whether it handled the key. If not, Tab indents as usual. The limit is 50 ms, because the user is waiting. If the function itself waits, for example for a menu, the key counts as handled. |
| `on_setting(run: func(text))` | Runs `run` with the name of a setting after the user changed it. |
| `watch(path: text, run: func(text))` | Runs `run` with the path of this file after another program changed it. |
