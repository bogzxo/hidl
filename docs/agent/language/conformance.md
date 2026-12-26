# The cases of the specification

[cases.tsv](../../spec/v1/cases.tsv) has a row for each case. The
[specification](../../spec/v1/README.md#how-this-is-tested) says what the columns mean.
`hidl-conformance` runs every case as debug, dev and release build, with the interpreter,
and compares what comes out. That machine code does the same is tested in `hidl-native` and `hidl-aot`.

```sh
cargo test -p hidl-conformance
cargo run -p hidl-conformance            # which cases there are
cargo run -p hidl-conformance -- --raw   # what each of them did
```

`expected` is a list of facts with `|` between them. `name=type:value` is a variable of the file
after the run, and the others are in [fixtures.rs](../../../rust/tests/conformance/src/fixtures.rs).

The parser has files of its own for [reading on after a mistake](../../spec/v1/recovery.md), which
`cargo test -p hidl-syntax --test all corpus::` reads.
