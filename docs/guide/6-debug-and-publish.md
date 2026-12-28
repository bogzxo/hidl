# 6. Debugging, hot reload, and publishing

## Logging

`println` logs to Hex's output console in a game and accepts any value (structs, lists, entities).

```hor run
struct Item { name: text, price: int }

func main() {
    let items = [Item { name: "item_a", price: 4 }];
    println($"items: {items}");
}
```
```text
items: [Item { name: "item_a", price: 4 }]
```

## Debugging and time-travel

Click a line's gutter in Hex or press **F9** to toggle a breakpoint. Right-click a breakpoint to add a condition (`this.lives == 1`) or convert it to a logpoint. When hit, execution pauses, variables can be inspected or edited, and the last rendered frame stays visible.

| Key | Action |
|---|---|
| `F5` | Start or continue |
| `Shift+F5` | Stop |
| `F9` | Toggle breakpoint |
| `F10` | Step over |
| `F11` | Step into |
| `Shift+F11` | Step out |
| `Alt+F10` | Step back one line (recorded program history) |

For a running game in the Engine workspace, pause playback and press `,` to step back one tick or `.` to step forward one tick.

## Runtime errors and hot reload

When a script throws an uncaught error while playing in Hex, the console prints the file, line, and reason, and scripts pause with live variables available for inspection. Fix the code and save to hot-reload and resume. Under `hidl run` or in a published game, execution doesn't pause: the failing call is skipped and the game continues.

Hot-reload behavior on save:

- Existing field values persist; newly added fields take their script defaults.
- In-flight `await` calls finish under the previous code; subsequent calls run the updated code.
- If the saved file has compile errors, the previous script stays active and diagnostics appear in Hex or `hidl run` stderr.
- `on reload(old) { ... }` runs after a reload when state needs recomputing.

## Testing and strict typing

Keep pure game logic in value-taking functions so unit tests run without a scene; `hidl test` executes them alongside game scripts (see [Tests](3-time-and-files.md#tests)).

```hor run
func apply_damage(lives: int, damage: int): int => max(lives - damage, 0);

test "lives never go negative" { assert apply_damage(1, 5) == 0; }

func main() { println(apply_damage(3, 1)); }
```
```text
2
```

- For gameplay integration tests inside a scene, see [scene tests](4-game-2d.md#a-test-that-plays).
- Set `typing: strict` in `project.hor` as a project grows to turn unknown types (`T014`) and anonymous `new { ... }` objects (`T015`) into errors while keeping local type inference.

## Conditional compilation

`@if(condition)` before a declaration, field, or statement includes it only when `condition` is `true`. Excluded branches aren't type-checked.

```hor run
@if(target.os == "web") const PLAYERS = 1;
@if(target.os != "web") const PLAYERS = 4;

func main() {
    println($"max players: {PLAYERS}");
    @if(profile.debug) println("debug build");
}
```
```text
max players: 4
debug build
```

| Symbol | Values |
|---|---|
| `target.os` | `"windows"`, `"macos"`, `"linux"`, `"web"`, `"android"`, `"ios"` |
| `target.arch` | `"x86_64"`, `"aarch64"`, `"wasm32"` |
| `profile.debug` | `true` in development, `false` in release builds |
| `config.<name>` | Value from `options` in `project.hor` or `-D name=value` |

To enable options during development without shipping them, override them in `run` (`run: { options: { cheats: true } }`); `run` applies to local play and `build` applies to published builds.

## Publishing

Open the scene in Hex and select **Publish...** to export per-platform folders.

- **Scripts:** ships bytecode by default. Select **Bytecode + Native** to include native machine code for each target platform.
- **Save directory:** player saves (see [saving](4-game-2d.md#menus-multiple-scenes-and-saves)) default to a folder derived from project name and author (for example, `Coin Run (Ann Lee)`). **Before renaming a published game, pin `save_folder: "Coin Run (Ann Lee)"` in `project.hor` or players will lose access to existing saves.**
- **3D loading screen:** displays the Horizon logo and progress bar by default. Configure `loading_image: "assets/loading.png"`, `loading_color: "#101014"`, or `loading_screen: false` in `project.hor`.
- **Standalone programs (no scene):** compile to a single native executable for the current host platform:

```
hidl build -o shop
```

## Further reading

- [Engine API reference](reference.md): components, fields, and defaults (matches Hex code completion).
- **New Project** samples in Hex: complete runnable games.
- [Language specification](../spec/v1/README.md): complete language rules.
