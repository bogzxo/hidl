# Pure standard library

`hidl_std::install` registers the deterministic pure `core` library through `hidl-runtime`'s engine export registry before program initialization, granting no OS capabilities or ambient entropy (hosts supply the RNG seed and record external seed acquisition separately).

```rust
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Value, Vm};
let source = r#"
    func names(rows: list<text>) {
        rows.filter(it.length > 0).map(s => core.text.upper(s))
    }
    func main() => core.text.join(names(["a", "", "ß"]), "/");
"#;
let program = try_compile(&[Module { path: "main.hor", source }], Profile::Debug).unwrap();
let main = program.lookup("main.hor", "main").unwrap();
let mut vm = Vm::load(program).unwrap();
hidl_std::install(&mut vm, Default::default()).unwrap();
assert_eq!(vm.call(main, &[]), Ok(Value::Text("A/SS".into())));
```

## Calls

- `core` is a sealed rooted namespace shadowed by lexical bindings, whose entries check arity dynamically (`hidl_std::exports()` returns parameter names, return types, and routes).
- `core.text` provides `length`, `trim`, `upper`, `lower`, `contains`, `slice(value, start, end)`, `split(value, separator)`, and `join(items, separator)` using Unicode scalar offsets and Rust's Unicode case tables (empty `split` separator fails).
- `core.list` provides `slice`, `concat`, and `reverse` returning fresh shallow lists, while `.filter` and `.map` on typed lists lower to snapshotted budgeted VM loops.
- `core.map` provides `keys`, `values`, `contains`, `with(map, key, item)`, and `without(map, key)`, preserving insertion order on overwrite.
- `core.format.render("{{{}}}", [5])` formats positional `{}` placeholders for scalars with `{{`/`}}` escapes.
- `core.json.parse` and `core.hidl.parse` decode into ordered maps without executing code (`core.hidl.parse` also accepts unquoted ASCII keys, line comments, and trailing commas, with `i64` integers and finite `f64` floats).
- `stringify` preserves field order, expands aliases by value, drops `f32` width tags, and rejects cycles, non-finite numbers, and non-data values (neither codec is a VM snapshot).
- Data codec limits: 1 MiB UTF-8 per input or output, 65,536 nodes, 4,096 fields per object, 48 nested containers, and the host heap budget (failed parses may leave garbage for the next tick sweep).
- `core.math`—aliased as `math`—provides `exp`, `exp2`, `log`, `log2`, `log10`, `cbrt`, `trunc`, `pow`, and `hypot` returning `float` with canonicalized NaNs via pinned `libm 0.2.16` `force-soft-floats`.
- Common math builtins live in [bindings.md](bindings.md), and the `exp(1)` golden records its 1-ULP difference from correctly rounded *e*.
- `core.random.bits(seed, index)` and `core.random.unit(seed, index)` compute stateless SplitMix64 outputs (high 53 bits for `[0, 1)`), while `random.pick(list)` advances the snapshot-preserved heap stream seeded by `Heap::seed_random`.
- `vec` constructs 2- to 4-lane `f32` vectors with `xyzw` swizzles, equal-width `+`/`-`, and right-hand scalar `*`/`/`.
- `len` and `typeof` delegate to `core.value`, and integer `abs` wraps at `i64::MIN`.

## Cargo features

- The default `system` feature enables OS-backed modules (`fs`, `process`, `net`, `http`, `ws`, `ui`, `time`, `env`, `ffi`).
- Building with `--no-default-features` keeps all pure functions for `wasm32`, Android, and iOS while exposing the identical `hidl_std::exports()` list verified by `tests/pure_library.rs`.
- Verify the pure build with `cargo test --locked -p hidl-std --no-default-features` and `cargo check --locked -p hidl-std --no-default-features --target wasm32-unknown-unknown`.

## Faults and checks

- Missing installation traps with `V002`, unknown members with `V004`, stale handles with `V005`, and bad arity, width, duplicate keys, invalid ranges, malformed data, or format errors with `V007` (filter predicates must return `bool`).
- Run `cargo test --locked -p hidl-std` in debug and `--release` modes from `rust/`.
- Cross-target golden verification uses `cargo run --locked -p hidl-std --example vectors`, `cargo +nightly miri run --locked -p hidl-std --example vectors --target aarch64-pc-windows-msvc`, and invoking the `wasm32-unknown-unknown` build's exported `main(0, 0)` in Node.
