# HIDL

HIDL is the language of games and applications made with Horizon. It has types,
it looks like the C family, and a running game goes on with a script as soon as
you save it.

```hor run
struct Item { name: text, price: int }

func main() {
    let bag = [Item { name: "rope", price: 4 }, Item { name: "lamp", price: 9 }];
    var total = 0;
    for item in bag {
        println($"{item.name} costs {item.price}");
        total += item.price;
    }
    println($"together {total}");
}
```
```text
rope costs 4
lamp costs 9
together 13
```

## Get it

HIDL is one program, `hidl`. For Windows it is in the zip of
[the newest release](https://github.com/bogzxo/hidl/releases/latest), with these
documents and a sample. Unpack it, open a terminal in its folder and try it:

```sh
hidl version
hidl run examples/sales -- examples/sales/sales.csv
```

Put the folder into `PATH` to have `hidl` everywhere. For Linux and macOS, and to
change HIDL itself, build it with [Rust](https://rustup.rs), on Windows with the
C++ build tools of Visual Studio as well:

```sh
cargo install --path rust/crates/hidl-cli
```

Hex, the editor, has the language built in and needs none of this. A game with
scenes needs `horizon-player` from Horizon beside `hidl`, or in a folder that
`PATH` names.

## Begin

```sh
hidl new Hello
cd Hello
hidl run
hidl test
```

`hidl new CoinRun --2d` makes a small 2D game in its place. `hidl help` lists the
commands.

| | |
| --- | --- |
| [The guide](docs/guide/README.md) | From the first line to a small 2D and a small 3D game |
| [The reference](docs/guide/reference.md) | What the engine gives a script |
| [The standard library](docs/spec/v1/library.md) | Files, web, JSON, CSV, processes, time |
| [The specification](docs/spec/v1/README.md) | The exact rules |
| [`examples`](examples/README.md) | A program for the terminal, and two windows |
| [`editors`](editors) | HIDL in VS Code and other editors |
| [`SKILL.md`](.agents/skills/hidl/SKILL.md) | The language on one page, for agents that write it |

HIDL is under [the MIT licence](LICENSE). [The change log](CHANGELOG.md) says what
is new and what a project has to change.
