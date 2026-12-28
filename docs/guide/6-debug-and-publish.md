# 6. Finding mistakes, and giving the game away

## Look at a value

`println` works in a game as it does anywhere. Hex shows it below the game, and
it can print anything: a struct, a list, an entity.

```hor run
struct Item { name: text, price: int }

func main() {
    let bag = [Item { name: "rope", price: 4 }];
    println($"the bag is {bag}");
}
```
```text
the bag is [Item { name: "rope", price: 4 }]
```

## Stop and look around

Click to the left of a line in Hex, or press F9, and the game stops when it
gets there. You see every variable, you can open what is inside of it, and
change it. The last frame stays on the screen, and the game goes on when you say so.

| Key | What it does |
| --- | --- |
| F5 | Starts the game, or goes on |
| Shift+F5 | Ends it |
| F9 | A breakpoint at this line, or none |
| F10 | The next line |
| F11 | Into the function that is called here |
| Shift+F11 | Out of this function |
| Alt+F10 | One line **back**, in a program |

With a right click a breakpoint gets a condition such as `this.lives == 1`, or a
text to print without stopping.

The last key is worth a try. Hex remembers what the program did. If something is
wrong you don't have to start again and hope that it happens once more: go back
to the moment before, look, and go forwards again.

A game that runs doesn't go back by lines, but as a whole. Pause it in Engine and
press the comma key: each press takes the game back by one tick, and the period
key takes it forwards again.

## When a script fails

If a function fails while you play in Hex, the console names the file, the line
and the reason, and all scripts stand still so that you can look. The variables of
that moment are there too, without a breakpoint. Put the mistake
right, save, and the game goes on with the new script. A game that `hidl run`
started doesn't stop, and neither does one that was given away: it leaves out the
call that failed and does everything else.

What happens to the values when you save:

- Fields keep their values. A new one gets the value that stands in the script.
- A function that waits in an `await` finishes the way it began, and the next
  call is the new one.
- If the new text has a mistake, the game keeps the old script. Hex shows the
  mistake, and so does the terminal in which you wrote `hidl run`.

`on reload(old) { ... }` runs after such a change, if you need to work something out
again.

## Let the machine check

Rules that must hold can stand in tests, as in
[chapter 3](3-time-and-files.md#tests). Keep what a rule needs in functions that
only take values, then a test doesn't need a game. `hidl test` runs those of a
game too:

```hor run
func hurt(lives: int, damage: int): int => max(lives - damage, 0);

test "nobody has less than no lives" { assert hurt(1, 5) == 0; }

func main() { println(hurt(3, 1)); }
```
```text
2
```

What shows only while the game runs, such as whether a level can be won, is for
[a test that plays](4-game-2d.md#a-test-that-plays).

`typing: strict` in `project.hor` asks for a type everywhere. That is worth it
for a game that grows.

## Only here, only there

`@if` in front of a declaration, a field or a statement leaves it out of the
program unless the condition holds.

```hor run
@if(target.os == "web") const PLAYERS = 1;
@if(target.os != "web") const PLAYERS = 4;

func main() {
    println($"For up to {PLAYERS}.");
    @if(profile.debug) println("Only we see this.");
}
```
```text
For up to 4.
Only we see this.
```

| | |
| --- | --- |
| `target.os` | `"windows"`, `"macos"`, `"linux"`, `"web"`, `"android"` or `"ios"` |
| `target.arch` | `"x86_64"`, `"aarch64"` or `"wasm32"` |
| `profile.debug` | `true` while you work on it, `false` in what you give away |
| `config.cheats` | What `options: { cheats: false }` in `project.hor` says |

So that you have the cheats while you play and nobody else gets them, add a line
to `project.hor`: `run: { options: { cheats: true } }`. The block `run` is for
playing here and `build` for what you give away.

## Give it away

In Hex, open the scene and click **Publish...**. For each platform you select, you
get a folder with the game and its files. Scripts are included as bytecode. For
faster scripts, set **Scripts** to **Bytecode + Native**, which adds machine code
for that platform.

What your players [save](4-game-2d.md#a-menu-and-a-second-level) lies in a folder
that is named after the game and you, such as `Coin Run (Ann Lee)`. Before you give
a published game another name, write the folder down in `project.hor`, or everybody
begins anew: `save_folder: "Coin Run (Ann Lee)"`.

While a 3D game loads, it shows the mark of Horizon with its progress. Nothing asks
you to keep it. `loading_image: "assets/loading.png"` in `project.hor` shows your own
image, `loading_color: "#101014"` changes the color, and with `loading_screen: false`
there is none.

A program without a scene becomes one file, for the kind of computer you build it
on:

```
hidl build -o shop
```

## Where to go from here

- The [reference](reference.md) lists the components and what each field does.
  Hex shows the same text in code completion while you write.
- The samples in Hex, under **New Project**, are whole games to take apart.
- The [specification](../spec/v1/README.md) has the exact rules.
