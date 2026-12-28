# 8. An app with a window

An app is a program that shows a window and does what somebody presses. It has
the whole library, so it reads files, asks servers and starts other programs.

It has three parts, and you write each of them once:

- **A class** knows what is in the window and what can be done with it.
- **A layout** says what it looks like. It names the members of the class.
- **`ui.run`** shows the two until somebody closes the window.

You need the first three chapters for this one, and none of the games.

## The first one

```sh
hidl new Tasks --app
```

Go into the folder and start it with `hidl run .`, or open it in Hex and press
F5. There is a list of tasks. You can add one, tick it off and delete what is
done, and all of it is there again the next time. Two files make it.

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

- What the layout shows is `public`. `open` is worked out from the others, and
  the window has it right without being told.
- The functions change the class and nothing else. The window follows by itself.
- `fs.data_dir("Tasks")` is the folder where the computer keeps what belongs to
  this app. It is made if there is none.
- `ui.run` ends when the window is closed, and gives the exit code for `main`.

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

`layout for App` says whose members the names below are. So `title` is
`app.title`, `add()` is `app.add()`, and a name that the class doesn't have is an
error while you type.

- **A part** has a kind and a name, as in `button add { … }`. The name can be
  left out. Behind the braces stands a comma.
- **`stack`** puts its parts below each other, or beside each other with
  `direction: horizontal`. `scroll` can hold more than there is room for.
- **`text: title`** goes both ways. The field shows the variable, and what
  somebody types is in the variable. The same is true of `state`, `value` and the
  others that somebody can change. What can't be changed, such as a computed member,
  needs an `on_changed`, or `hidl check` reports it.
- **`on_pressed: add()`** is what happens. `on_changed` comes after every change and
  `on_submitted` with Enter. `value` in such a call is what the part says now, as in
  `on_changed: search(value)`.
- **`if` and `for`** are those of the language.

Ctrl+Space lists the parts and their properties, and
[the reference](reference.md#layouts-elements) says what each is for.

## Wrong input

A field takes an `error`. As long as it is a text, it stands in red below the field,
and with `null` nothing does:

```hor part=scripts/Main.hor
    func problem(): text? => this.title.length > 40 ? "Maximum 40 characters" : null;
```
```hor part=layouts/main.layout.hor
        textbox title { label: "Title", text: title, error: problem() },
```

Ask for more only when it matters. `enabled: title != ""` keeps a button grey, which
needs no words at all.

## Asking somebody

Some things need an answer first. A function that waits for one is an `async func`:

| Call | What it gives |
| --- | --- |
| `await ui.confirm("Delete it?", yes: "Delete", danger: true)` | `true` or `false` |
| `await ui.open_file("Open", endings: ["txt"])` | a path, or `null` |
| `await ui.save_file("Save", name: "list.txt")` | a path, or `null`. It writes nothing |

`ui.close()` closes the window as if somebody had done it.

What waits for a person takes `await`. A call of the library, such as `http.get` or
`process.run`, has the same form as in a console program and doesn't stop the window
either. A button takes no press while its function still waits. Something that
calculates for a second belongs into a `thread func`, see
[Time, tasks and many files](3-time-and-files.md).

```hor check
class News {
public:
    var lines: list<text> = [];
    var is_loading: bool = false;

    async func load(address: text) {
        this.is_loading = true;
        let answer = try http.get(address) else null;
        this.lines = answer != null && answer.ok ? core.text.split(answer.body, "\n") : ["No response"];
        this.is_loading = false;
    }
}
```

## Light and dark

An app looks as the computer does, light or dark. `theme: dark` or `theme: light` at
the outermost part decides it, and `theme: theme` leaves it to a variable with
`"system"`, `"dark"` or `"light"` in it.

## Testing it

The class needs no window, so a test makes one and calls its functions:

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

`hidl test .` runs them. It takes a moment, and works on a computer without a
display too.

## Changing it while it runs

`hidl run .` opens the window. Save a script or a layout, and the window shows the
change within a second. The variables keep their values, so the list is as long as
before and the text in a field stays. A file with an error changes nothing. The
window goes on with the old program, and the error stands in its corner and in the
terminal.

The value behind a variable of a class counts for new objects only. Start the
program again to see it in the one that is there.

## Publishing it

`hidl build . -o tasks` makes one file, `tasks.exe` on Windows, with the program and
everything it needs to run. Nothing has to be installed for it, and it opens no
terminal. It runs on the kind of computer it was built on.

A bigger app is [`examples/apps/notebook`](../../examples/apps/notebook/scripts/Main.hor):
notes with a search, a title that has to be right, export into a file, and a
choice between light and dark.
