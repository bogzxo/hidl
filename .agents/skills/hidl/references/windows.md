# Desktop windows

A windowed app connects a state class, a `.layout.hor` file, and `ui.run` with full standard-library access (files, HTTP, processes). Scaffold one with `hidl new Tasks --app`.

## Complete app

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

## Layout rules

- `layout for App` binds the layout to a class so bare names resolve to its `public:` members in standard HIDL expressions.
- `layouts/main.layout.hor` is referenced in code as `layouts.main`.
- The UI re-renders automatically after every state change with no manual refresh or binding objects.
- Binding a `var` to `text`, `state`, `value`, `index`, `selected`, `expanded`, or `color` is two-way (for example `state` on `toggle`, `value` on `slider`/`number_box`/`dropdown`, and `selected` on `tabs`).
- Binding a computed member, computed-list item, or expression requires `on_changed` or `enabled: false` (checked by `hidl check`).
- Events take call expressions such as `on_pressed: add()`, with `value` bound to the new control value in `on_changed: set_bought(item.id, value)`.
- Supported events are `on_pressed`, `on_changed`, `on_submitted` on Enter, `on_opened` on list double-click, and `on_closed`.
- Every entry in a layout ends with `,`, including after closing `}`.
- Containers are `stack` (vertical default, or `direction: horizontal`), `grid`, `scroll`, `panel`, `group`, `tabs`, and `collapsible`, with `fill: horizontal`, `vertical`, or `both`.
- Controls are `label`, `button`, `textbox`, `text_area`, `number_box`, `slider`, `toggle`, `dropdown`, `selector`, `list`, `table`, `progress_bar`, `image`, `color_picker`, and `code_editor`.
- `label` and `error` display field captions and validation messages, and `theme: dark` on the root overrides the system theme.
- Full control and property tables live in `horizon-games` (`references/api-layouts.md`, `api-layouts-more.md`, `api-layouts-tools.md`).
- Games use string event names like `on_pressed: "play"`, whereas desktop apps use function calls.

## Dialogs, storage and async work

- `await ui.confirm(…)`, `await ui.open_file("Open", endings: ["csv"])`, and `await ui.save_file("Save", name: "list.csv")` require an `async func`.
- `open_file` and `save_file` return a path or `null` without reading or writing disk.
- Close the window programmatically with `ui.close()`, and store app data under `fs.data_dir("Shopping")`.
- `http.get` and `process.run` need no `await` and suspend only the calling handler so the window remains responsive (buttons ignore repeat presses while their handler is suspended).
- Offload long CPU computations to a `thread func`.

## Automated driving, hot reload and testing

- `hidl run .` opens the window (`HORIZON_WINDOW=background` keeps it behind other windows).
- `HORIZON_STEPS` points to a line-delimited script file whose failing step exits with code `1`:

```
press name
type Milk
press add
parts
shot shots/added.png
close
```

- `press` clicks a widget by name or label, `type` enters text into the last pressed field, and `parts` prints each widget's name, kind, text, and bounds.
- Additional step commands are `key ctrl+a`, `wait 300` in milliseconds, `scale 150` in percent, and `say done`.
- Dialog buttons are not named widgets—use `key enter` for the focused button and `key tab` to move focus (`danger: true` focuses Cancel first, so `key tab` then `key enter` confirms).
- Set `HIDL_DATA_DIR` to a temporary directory during automated runs to avoid modifying real user data.
- `hidl run .` hot-reloads scripts and layouts on save while preserving variable values (on error the previous version keeps running and the terminal prints `Not reloaded`).
- Runtime errors inside handlers display in the window and terminal without crashing the app.
- Build a standalone binary with `hidl build . -o tasks`, and unit-test `App` methods directly because `hidl test` runs headless without a window.

## Common errors

Events require a call expression, not a bare function reference:

```hor wrong=layouts/main.layout.hor
layout for App
stack main {
    button add { label: "Add", on_pressed: add },
}
```
```text
'on_pressed' takes a call, as in 'on_pressed: add()'
```

Non-HIDL event names from HTML or other toolkits report the HIDL name:

```hor wrong=layouts/main.layout.hor
layout for App
stack main {
    button add { label: "Add", on_click: add() },
}
```
```text
Use 'on_pressed'
```

Struct fields are immutable, so replace the struct with `with`:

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

- Multi-statement or assignment arrow lambdas need braces (`value => { this.search = value; }`).
- `time.sleep_ms` freezes the UI thread—use `await 500ms`.
