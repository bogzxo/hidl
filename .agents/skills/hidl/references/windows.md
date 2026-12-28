# Windows

A program with a window has three parts: a class with the state, a layout that shows it, and `ui.run`, which connects the
two. The whole library is available, including files, HTTP and processes. `hidl new Tasks --app` creates such a project.

## A complete app

```hor file=project.hor
project {
    name: "Shopping",
    namespace: Shopping,
    version: 0.1.0,
    entry: Shopping.main,
    typing: checked,
}
```

```hor file=scripts/Main.hor
namespace Shopping;

struct Item { id: int, name: text, bought: bool = false }

/// The state of the window. The layout reads the public members, writes the variables and calls the functions.
class App {
public:
    var items: list<Item> = [];
    var name: text = "";
    var search: text = "";
    shown: list<Item> => this.items.filter(item => this.search in item.name);
    problem: text? => this.items.any(item => item.name == this.name) ? "Already in the list" : null;

    func add() {
        if this.name == "" || this.problem != null { return; }
        let id = (this.items.map(item => item.id).max_by(id => id) ?? 0) + 1;
        this.items.push(Item { id: id, name: this.name });
        this.name = "";
    }

    func set_bought(id: int, bought: bool) {
        this.items = this.items.map(item => item.id == id ? item with { bought: bought } : item);
    }

    async func clear() {
        if await ui.confirm("Delete bought items?", yes: "Delete", danger: true) {
            this.items = this.items.filter(item => !item.bought);
        }
    }
}

func main(): int => ui.run(App(), layouts.main, title: "Shopping", size: (420, 480));
```

```hor file=layouts/main.layout.hor
layout for App
stack main {
    stack entry {
        direction: horizontal,
        textbox name { label: "Item", text: name, error: problem, on_submitted: add() },
        button add { label: "Add", primary: true, enabled: name != "" && problem == null, on_pressed: add() },
    },
    textbox search { placeholder: "Search", text: search },
    scroll {
        stack list {
            fill: horizontal,
            for item in shown {
                toggle { label: item.name, state: item.bought, on_changed: set_bought(item.id, value) },
            },
            if shown.length == 0 { label none { "No items" } },
        },
    },
    button clear { label: "Delete Bought", enabled: items.any(item => item.bought), on_pressed: clear() },
}
```

```hor file=scripts/Tests.hor
namespace Shopping;

test "an item is added once" {
    let app = App();
    app.name = "Milk";
    app.add();
    app.name = "Milk";
    assert app.problem == "Already in the list";
    app.add();
    assert app.items.length == 1;
    app.set_bought(1, true);
    assert app.items[0].bought;
}
```

```sh
hidl check .
```
```text
no problems found
```
```sh
hidl test .
```
```text
1 passed
```

## Rules of a layout

- `layout for App` binds the file to a class. Plain names are its public members. Expressions are those of the language.
- The file `layouts/main.layout.hor` is the value `layouts.main`.
- The window updates after every change. There is no refresh call and no binding object.
- `text: name` on a `var` is two-way. The same applies to `state` (`toggle`), `value` (`slider`, `number_box`, `dropdown`),
  `index`, `selected` (`tabs`), `expanded` and `color`. With a computed member, an item of a computed
  list or an expression, add `on_changed` or `enabled: false`. `hidl check` reports a missing one.
- An event takes a call: `on_pressed: add()`. `value` in the call is the new value: `on_changed: set_bought(item.id, value)`.
  Events are `on_pressed`, `on_changed`, `on_submitted` (Enter), `on_opened` (double-click in a `list`), `on_closed`.
- Every entry ends with a comma, also behind `}`.
- Containers: `stack` (vertical, or `direction: horizontal`), `grid`, `scroll`, `panel`, `group`, `tabs`, `collapsible`.
  `fill: horizontal`, `vertical` or `both` takes the remaining space.
- Controls: `label`, `button`, `textbox`, `text_area` (several lines), `number_box`, `slider`, `toggle`, `dropdown`, `selector`, `list`, `table`,
  `progress_bar`, `image`, `color_picker`, `code_editor`.
- `label` and `error` of a field show a caption and a message below it. `theme: dark` on the outermost part overrides the
  system theme.

All parts with their properties and events: the pages `references/api-layouts.md`, `api-layouts-more.md` and `api-layouts-tools.md` of the skill
`horizon-games`. Games write `on_pressed: "play"` there, windows a call.

## Dialogs, files and slow work

`await ui.confirm(…)`, `await ui.open_file("Open", endings: ["csv"])` and `await ui.save_file("Save", name: "list.csv")` need
an `async func`. The last two return a path or `null` and don't touch the file. `ui.close()` closes the window.
`fs.data_dir("Shopping")` is the folder for the data of the app.

Only what waits for a person takes `await`. `http.get` and `process.run` have the same form as in a console program and suspend
only the function that calls them, so the window stays responsive. A button ignores presses while its function waits. Move long
calculations to a `thread func`.

## Run, press and screenshot without a display

`hidl run .` opens the window. With `HORIZON_WINDOW=background` it stays behind the others. `HORIZON_STEPS` names a file with
one step per line, and a step that fails ends the program with exit code 1:

```
press name
type Milk
press add
parts
shot shots/added.png
close
```

`press` clicks a part, given by its name or its text. `type` goes to the field that was pressed last. `parts` prints each part with
its name, kind, text and position. More steps: `key ctrl+a`, `wait 300` (milliseconds), `scale 150` (percent), `say done`.

The buttons of a dialog aren't parts. `key enter` takes the highlighted one, and `key tab` goes to the next. With `danger: true` the
highlighted one is "Cancel", so `key tab` and `key enter` confirm.

Set `HIDL_DATA_DIR` to a temporary folder, so that a run doesn't change the data of the user.

`hidl run .` reloads scripts and layouts when they are saved. Variables keep their values. On an error the old program goes on, and
the terminal prints `Not reloaded` and the error. `hidl build . -o tasks` makes a single executable that needs nothing else.

A function that fails doesn't end the program. The error is shown in the window and in the terminal.

A test has no window. Put the logic into the class and call its functions, as in `scripts/Tests.hor` above.

## Common errors

An event needs a call, not the name of a function:

```hor wrong=layouts/main.layout.hor
layout for App
stack main {
    button add { label: "Add", on_pressed: add },
}
```
```text
'on_pressed' takes a call, as in 'on_pressed: add()'
```

Names from HTML and other toolkits have a counterpart, which the message gives:

```hor wrong=layouts/main.layout.hor
layout for App
stack main {
    button add { label: "Add", on_click: add() },
}
```
```text
Use 'on_pressed'
```

A struct is a value. Its fields can't be changed, so replace the item, as `set_bought` does:

```hor wrong
struct Item { name: text, bought: bool = false }

func main() {
    var item = Item { name: "Milk" };
    item.bought = true;
}
```
```text
Fields of a struct can't be changed. Create a new one with `item = item with { bought: true }`
```

An arrow function has one expression. An assignment needs a block, `value => { this.search = value; }`.
`time.sleep_ms` blocks the window, `await 500ms` doesn't.
