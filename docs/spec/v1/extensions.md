# Extensions for Hex

A Hex extension is a project in its own folder with an `extension` block in `project.hor`. The editor API is available under `hex.` without `using` or `dependencies`.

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

- `@command("...")` registers a zero-parameter, void function in Hex's command palette with an optional `shortcut`.
- `entry` runs when a folder opens to register event handlers and then returns.
- Omitting `entry` defers loading until one of the extension's commands is invoked.
- Interactive calls (`hex.menu`, `hex.prompt`, `await 200ms`) suspend via `await` without blocking Hex.
- Time spent suspended in `await` doesn't count against execution limits.
- Between waits, an extension may run for up to 1 second per invocation and up to 2 seconds in `main` before Hex stops it.
- Event handlers (`hex.on_save` and similar) run independently so one waiting or failing handler doesn't block others.
- `hex.on_tab` has a 50 ms limit, after which Tab indents normally and Hex reports the slow extension.
- If a `hex.on_tab` handler suspends on `await`, the Tab key counts as handled.
- The Extensions list displays `name`, `version`, `authors`, and `about`.
- As in every project, `name` must be non-empty and contain no invisible characters or `/ \ : * ? " < > |` (see [`build.md`](build.md#the-project-file)).

## Settings

Hex renders a Settings row for each key in `settings` and exposes values as `settings.<key>`. The `default` determines the type:

| `default` | UI control | Script type | Extra fields |
| --- | --- | --- | --- |
| `true`, `false` | Switch | `bool` | |
| `"TODO"` | Text field | `text` | `kind: path` for file paths |
| `"low"` with `choices` | List | `text` | `choices: { low: { title: "Low", about: "..." }, high: {} }` |
| `4` | Integer | `int` | `least`, `most`, `step` |
| `4.0` | Number | `float` | `least`, `most`, `step` |

- `hex.set_setting(name, value)` updates a setting programmatically.
- Unknown setting names report `R001`.
- In projects with `settings`, the identifiers `settings` and `Settings` are reserved.
- **Path access restriction:** extensions can read and write paths chosen in `kind: path` settings, so only the user may select them.
- `hex.set_setting` can only reset a `kind: path` setting to its `default`, and a `default` path doesn't grant access by itself.
- Every setting accepts optional `title` and `about`.
- Omitting `title` humanizes the key name (for example, `trailing_commas` becomes `"Trailing commas"`).

## Files

- Extensions can read and write in the open workspace folder, in `hex.kept_folder()`, and in user-selected `kind: path` targets.
- Data stored in `hex.kept_folder()` is preserved across extension updates.
- The extension's own folder is read-only via `hex.read` and `hex.data` and reflects files as they existed at startup.
- Files added after startup, symlinks, hidden files, and `build`/`out` folders aren't exposed from the extension's folder.
- **Protected paths:** writing to the extension's folder, another extension's folder, Hex's files, `.git`, `.hex`, or `*.hex-workspace` always fails—even when open in the workspace.
- Paths on other drives or hosts fail unless open in the workspace or selected via `kind: path`.
- `hex.find_up` accepts a bare filename such as `"Cargo.toml"`.
- Passing a name containing a directory separator to `hex.find_up` fails.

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
