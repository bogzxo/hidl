# Plugins in Rust

The library itself is in [library.md](../../../../docs/spec/v1/library.md), and `uses` in `project.hor` says which parts of
the machine a program may reach, see [the project file](../../../../docs/spec/v1/build.md#the-project-file).

A plugin is a Rust `cdylib`, so it can use any crates.io crate.

```text
hidl plugin new textkit      creates plugins/textkit/
hidl plugin build textkit    needs cargo; writes plugins/textkit.hor
hidl plugin list
```

Add the plugin to the manifest, and `ffi` to `uses` if `uses` is present:

```hor file=app/project.hor
project {
    name: "app",
    namespace: App,
    version: 1.0.0,
    entry: App.Main.main,
    typing: checked,
    rust_plugins: [textkit],
    uses: [ffi],
}
```

Add crates under `[dependencies]` in `plugins/textkit/Cargo.toml`, keeping the `hidl-plugin-sdk` line. In `src/lib.rs`:

```rust
use hidl_plugin_sdk::prelude::*;

fn slugify(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Text(slug::slugify(args.text(0)?)))
}

hidl_plugin! {
    name: "textkit",
    version: "0.1.0",
    functions: [
        slugify(title: text) -> text: "Lower-case, dash-separated form of a title.",
    ]
}
```

- Plugin types are `int`, `float`, `text`, `bool`, `bytes`, `list`, `map` and `dynamic`.
- Argument readers: `args.int(i)`, `float`, `boolean`, `text`, `bytes`, `list`, `map`.
- Result variants: `Value::Null`, `Bool`, `Int`, `Float`, `Text`, `Bytes`, `List`, `Map`.

Call it through the generated module (`using App.Plugins.textkit;`) or directly:

```hor file=app/scripts/Main.hor
namespace App.Main;

func main(args: list<text>): int {
    println(ffi.plugin("textkit").call("slugify", ["Hello, World!"]));
    0
}
```

```sh
hidl check app
```
```text
nothing is wrong
```

Values cross as JSON, so don't call a plugin in a tight loop. Give it all the work in one call. A plugin is native code
and may do all that the program may. On Windows a very deep project path can make the link step fail (`LNK1104`).
