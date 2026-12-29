# HIDL

HIDL is a statically typed language for games, command line programs, servers and desktop apps. Ranges are part of the type, functions have preconditions and postconditions, and tests with parameters try many values or all of them.

[Website](https://bogzxo.github.io/hidl) · [Guide](docs/guide/README.md) · [Specification](docs/spec/v1/README.md) · [Changes](CHANGELOG.md)

## Install

- **Windows (x64):** Unpack [hidl-5.0.0-windows-x64.zip](https://github.com/bogzxo/hidl/releases/download/v5.0.0/hidl-5.0.0-windows-x64.zip) and add its folder to `PATH`.
- **macOS 13 or later (Apple silicon):** Unpack [hidl-5.0.0-macos-arm64.tar.gz](https://github.com/bogzxo/hidl/releases/download/v5.0.0/hidl-5.0.0-macos-arm64.tar.gz) and add its folder to `PATH`. The programs aren't checked by Apple, so macOS may block their first start. Allow them in System Settings, Privacy & Security.
- **Linux (x64, glibc 2.35 or later):** Unpack [hidl-5.0.0-linux-x64.tar.gz](https://github.com/bogzxo/hidl/releases/download/v5.0.0/hidl-5.0.0-linux-x64.tar.gz) and add its folder to `PATH`.

`hidl` is also included in [Hex](https://bogzxo.github.io/hex).

## First Example

Save this as `stars.hor`:

```hor run
namespace Shelf;

type Stars = int in 0 to 5;

func better(a: Stars, b: Stars): Stars
    ensures result >= a && result >= b
{
    if a > b { a } else { b }
}

test "the better rating is one of the two" (a: Stars, b: Stars) {
    let best = better(a, b);
    assert best == a || best == b;
}

func main() {
    println($"The best rating is {better(3, 5)}.");
}
```
```text
The best rating is 5.
```

`hidl run stars.hor` runs it. `hidl test stars.hor` runs the test with all 36 combinations.

`hidl new NAME` creates a project, with `--app` one with a window and with `--2d` a 2D game. `hidl --help` lists all commands.

## Build from Source

```sh
git clone https://github.com/bogzxo/hidl
cd hidl/rust
cargo run -p hidl-cli -- --help
```

[rust/README.md](rust/README.md) lists the crates.

## Related Projects

- [Horizon](https://github.com/bogzxo/horizon): the game engine that runs games written in HIDL
- [Hex](https://github.com/bogzxo/hex): the editor, with completion, a debugger and scene editing for HIDL

## License

[MIT](LICENSE). Licenses of included software are in [THIRD_PARTY.md](THIRD_PARTY.md).
