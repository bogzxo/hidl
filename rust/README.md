# HIDL in Rust

```sh
cargo test --workspace
cargo run -p hidl-cli -- run hello.hor
```

| Crate | What it does |
| --- | --- |
| `hidl-syntax` | Reads and formats scripts, scenes, prefabs and layouts |
| `hidl-compiler` | Names, types, what the engine offers, and the way to bytecode |
| `hidl-runtime` | Runs bytecode: values, memory, waiting, threads, snapshots, reload |
| `hidl-std` | The library |
| `hidl-native` | Machine code while a program runs |
| `hidl-aot` | Machine code in a finished game or program |
| `hidl-debug` | Breakpoints, going back in time, recordings, the debug protocol |
| `hidl-services` | What an editor shows: help, completion, mistakes, layouts |
| `hidl-cli` | The command `hidl` |
| `hidl-bind` | Gives functions of Rust to scripts |
| `hidl-ffi`, `hidl-plugin-sdk` | Plugins in Rust |
| `hidl-git` | Compares and merges scripts by their structure |
| `hidl-bench` | Measurements |

`tests/conformance` runs [the cases of the specification](../docs/agent/language/conformance.md).
Before you change the language, read [this](../docs/agent/language/v1.md).
