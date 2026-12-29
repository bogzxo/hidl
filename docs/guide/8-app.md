# 8. Desktop apps

A HIDL desktop app combines three parts (requires only chapters 1–3, no game APIs):

- A **state class** holding data and actions.
- A **layout** (`.layout.hor`) bound to that class's `public` members.
- `ui.run(...)` to open the window and run the event loop until closed.

Desktop apps have access to the full standard library (`fs`, `http`, `process`, etc.).

## Project structure and layouts

Scaffold a starter app:

```sh
hidl new Tasks --app
```

Run it with `hidl run .` or **F5** in Hex. Two files define the app:

```hor file=scripts/Main.hor
namespace Tasks;

struct Task { title: text, done: bool = false }

/// What is in the window. The layout names its members, and changes them.
class App {
public:
    var tasks: list<Task> = [];
    var title: text = "";
    /// Where the tasks are kept. A test has none, so it writes nothing.
    var file: text? = null;
    open: int => this.tasks.filter(task => !task.done).length;

    func add() {
        if this.title == "" { return; }
        this.tasks.push(Task { title: this.title });
        this.title = "";
        this.save();
    }

    async func clear() {
        if await ui.confirm("Delete completed tasks?", yes: "Delete", danger: true) {
            this.tasks = this.tasks.filter(task => !task.done);
            this.save();
        }
    }

    func load(file: text) {
        this.file = file;
        this.tasks = json.try_parse(fs.try_read_text(file) ?? "") ?? [];
    }

    func save() {
        if this.file != null { json.write_file(this.file, this.tasks, true); }
    }
}

func main(): int {
    let app = App();
    app.load(path.join(fs.data_dir("Tasks"), "tasks.json"));
    ui.run(app, layouts.main, title: "Tasks", size: (480, 560))
}
```

- Members referenced by a layout must be `public`. Computed properties (`open`) update automatically when their dependencies change.
- Methods mutate the state class only; the UI re-renders automatically.
- `fs.data_dir("Tasks")` returns the platform app-data directory, creating it if missing.
- `ui.run` blocks until the window closes and returns the process exit code.

```hor file=layouts/main.layout.hor
layout for App
stack main {
    stack entry {
        direction: horizontal,
        textbox title { placeholder: "New task", text: title, on_submitted: add() },
        button add { label: "Add", primary: true, enabled: title != "", on_pressed: add() },
    },
    scroll {
        stack tasks {
            fill: horizontal,
            for task in tasks {
                toggle { label: task.title, state: task.done, on_changed: save() },
            },
        },
    },
    stack below {
        direction: horizontal,
        label left { $"{open} of {tasks.length} left" },
        button clear { label: "Delete completed", enabled: open < tasks.length, on_pressed: clear() },
    },
}
```

`layout for App` binds all identifiers in the layout to `App` and type-checks them at compile time.

- **Widgets:** `kind [name] { ... },` (name is optional; trailing comma separates siblings).
- **Containers:** `stack` arranges children vertically by default, or horizontally with `direction: horizontal`. `scroll` adds scrolling.
- **Two-way bindings:** editable properties (`text`, `state`, `value`) read from and write back to the bound variable. Binding a read-only or computed member requires an `on_changed` handler (`hidl check` enforces this).
- **Events:** `on_pressed`, `on_changed`, and `on_submitted` (Enter key). `value` holds the new widget value inside handlers (`on_changed: search(value)`).
- **Control flow:** `if` and `for` work inside layouts.

Use **Ctrl+Space** for widget/property completion, or see [Layouts: elements](reference.md#layouts-elements).

## Input validation

Set `error` on an input widget to a `text?` expression. Non-null strings display in red below the field; `null` clears the error.

```hor part=scripts/Main.hor
    func problem(): text? => this.title.length > 40 ? "Maximum 40 characters" : null;
```
```hor part=layouts/main.layout.hor
        textbox title { label: "Title", text: title, error: problem() },
```

Disable invalid actions directly with `enabled: title != ""` when an error message isn't needed.

## Dialogs and async actions

Use `async func` for handlers that await dialogs or I/O without blocking the UI thread:

| Call | Returns |
| --- | --- |
| `await ui.confirm("Delete?", yes: "Delete", danger: true)` | `bool` |
| `await ui.open_file("Open", endings: ["txt"])` | `text?` (selected path or `null`) |
| `await ui.save_file("Save", name: "list.txt")` | `text?` (selected path or `null`; doesn't write the file) |

- `ui.close()` closes the window programmatically.
- Blocking library calls like `http.get` and `process.run` yield automatically and don't freeze the window.
- A button ignores repeated clicks while its async handler is still awaiting.
- Offload CPU-heavy work to a `thread func`; see [3. Concurrency, errors, projects, and tests](3-time-and-files.md).

```hor check
class Feed {
public:
    var lines: list<text> = [];
    var is_loading: bool = false;

    async func load(url: text) {
        this.is_loading = true;
        let response = try http.get(url) else null;
        this.lines = response != null && response.ok ? core.text.split(response.body, "\n") : ["No response"];
        this.is_loading = false;
    }
}
```

## Themes

Apps follow the OS light/dark theme by default. Set `theme: dark`, `theme: light`, or bind `theme: theme_var` (holding `"system"`, `"dark"`, or `"light"`) on the root widget.

## Testing

Because state lives in a plain class, unit tests run headlessly without a display:

```hor file=scripts/Tests.hor
namespace Tasks;

test "a task is added once" {
    let app = App();
    app.title = "Milk";
    app.add();
    app.add();
    assert app.tasks.length == 1;
    assert app.open == 1;
    assert app.title == "";
}
```

Run `hidl test .` to execute all tests.

## Debugging

**F5** in Hex opens the window with the debugger attached, and `hidl debug .` does the same for other editors. Breakpoints stop in `main` and in every function that an event of the layout calls.

- While the program is stopped, its window doesn't respond.
- Breakpoints in functions that a layout calls to draw itself are ignored.

## Hot reload

While running under `hidl run .`, saving a script or layout updates the open window within a second.

- Live field values persist across reloads.
- Changed field initializers apply only to newly constructed instances; restart to reinitialize existing instances.
- Compile errors keep the previous program running and report diagnostics in the window corner and terminal.

## Publishing

`hidl build . -o tasks` builds a self-contained native executable (`tasks.exe` on Windows, without opening a console window) for the host platform.

For a larger example (search, validation, file export, theme switching), see [`examples/apps/notebook`](../../examples/apps/notebook/scripts/Main.hor).
