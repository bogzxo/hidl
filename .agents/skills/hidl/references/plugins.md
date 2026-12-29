# Plugins in Rust

A plugin is a Rust `cdylib` that exposes any crates.io dependency to HIDL. Check `lib-*.md` first (files, HTTP, regex, crypto, and archives are built in) or use `ffi` for direct C library calls.

```text
hidl plugin new textkit      creates plugins/textkit/
hidl plugin build textkit    needs cargo; writes plugins/textkit.hor
hidl plugin list
```

Register the plugin in `project.hor` (and include `ffi` in `uses` whenever `uses` is set):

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

Add crates under `[dependencies]` in `plugins/textkit/Cargo.toml` (keeping `hidl-plugin-sdk`) and implement `src/lib.rs`:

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

- Supported plugin types are `int`, `float`, `text`, `bool`, `bytes`, `list`, `map`, and `dynamic`.
- Argument extractors are `args.int(i)`, `float`, `boolean`, `text`, `bytes`, `list`, and `map`.
- Return variants are `Value::Null`, `Bool`, `Int`, `Float`, `Text`, `Bytes`, `List`, and `Map`.

Invoke via the generated module (`using App.Plugins.textkit;`) or `ffi.plugin`:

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
no problems found
```

- Arguments and results cross the plugin boundary as JSON, so batch work into coarse calls instead of tight loops.
- **Native code warning:** plugins run unsandboxed native code with full process privileges.
- On Windows, very deep project paths can trigger linker failure (`LNK1104`).
