# HIDL in Rust

Rust workspace for the HIDL language toolchain, runtime, and compiler.

```sh
cargo test --workspace
cargo run -p hidl-cli -- run hello.hor
```

| Crate | Purpose |
| --- | --- |
| `hidl-syntax` | Lexing, parsing, and formatting for scripts, scenes, prefabs, and layouts |
| `hidl-compiler` | Name resolution, type checking, engine schemas, MIR, and bytecode emission |
| `hidl-runtime` | Register VM, heap, GC, coroutines, worker threads, snapshots, and hot reload |
| `hidl-std` | Pure and OS-backed standard library |
| `hidl-native` | JIT compilation to native machine code |
| `hidl-aot` | Ahead-of-time native compilation for standalone programs and published games |
| `hidl-debug` | Breakpoints, time travel, effect recording, replay, and DAP server |
| `hidl-services` | Editor analysis, completions, diagnostics, LSP server, and layout tooling |
| `hidl-cli` | `hidl` command-line executable |
| `hidl-bind` | Procedural macros for binding Rust functions and contracts to scripts |
| `hidl-ffi`, `hidl-plugin-sdk` | Native Rust plugin ABI and SDK |
| `hidl-git` | Structural diff and merge for `.hor` files |
| `hidl-bench` | Performance benchmarks |

- `tests/conformance` runs the specification test suite ([conformance.md](../docs/agent/language/conformance.md)).
- Read [v1.md](../docs/agent/language/v1.md) before changing language syntax, semantics, or diagnostics.
