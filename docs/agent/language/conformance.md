# The cases of the specification

`hidl-conformance` executes every case in [cases.tsv](../../spec/v1/cases.tsv) (schema in [README.md](../../spec/v1/README.md#how-this-is-tested)) under Debug, Dev, and Release profiles on the interpreter and compares outputs. Native JIT and AOT parity are verified in `hidl-native` and `hidl-aot`.

```sh
cargo test -p hidl-conformance
cargo run -p hidl-conformance            # list cases
cargo run -p hidl-conformance -- --raw   # print per-case execution rows
```

- `expected` holds `|`-separated assertions, where `name=type:value` checks a file-level global and other assertion forms live in [fixtures.rs](../../../rust/tests/conformance/src/fixtures.rs).
- Parser error recovery tests ([recovery.md](../../spec/v1/recovery.md)) run via `cargo test -p hidl-syntax --test all corpus::`.
