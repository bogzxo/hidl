# Pure standard library

WP-2.6 supplies C6 through C3's C7-compatible engine export registry.
Install once before initializing the program. No OS capability or source
of entropy is installed. The host chooses the seed. I3 requires any
external seed acquisition to be recorded separately. This code exercises
D2, D9, D11, SD6, SD21, SD41, SD42, I3, I5, I6, I7, I8, I9 and I12.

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

- `core` is a sealed, rooted namespace. A lexical declaration wins.
  The module entries use dynamic calls with checked arity. Query
  `hidl_std::exports()` for the parameter names, result and route.
- `core.text` offers `length`, `trim`, `upper`, `lower`, `contains`,
  `slice(value, start, end)`, `split(value, separator)` and
  `join(items, separator)`. Lengths and end-exclusive slice offsets use
  Unicode scalar values. Case mapping uses the Rust toolchain's Unicode
  tables. Splitting on an empty separator fails.
- Use `core.list.slice`, `concat` and `reverse` for fresh shallow lists.
  Typed lists support `.filter(it > 0)` and `.map(x => x + 1)`.
  The compiler takes a shallow snapshot and emits budgeted VM loops.
  Use `core.map.keys`, `values`, `contains`, `with(map, key, item)`
  and `without(map, key)`. Replacement preserves the insertion position.
- `core.format.render("{{{}}}", [5])` returns `"{5}"`. Empty placeholders
  consume one scalar each. Double the braces for literal braces.
- `core.json.parse` returns ordered maps for objects. `core.hidl.parse`
  reads data literals such as `new {name:"A", scores:[1,2,],}`, allowing
  ASCII identifier keys, line comments and trailing commas. It evaluates
  no code. Both grammars use JSON strings and decimal numbers. Integers
  must fit i64. Fractional and exponent forms produce finite f64 values.
  Each module has `stringify(value)`. Encoding preserves field order,
  emits aliases by value and rejects cycles, non-finite numbers and
  non-data values. Encoding a narrow float loses the width tag on read.
  Neither codec is a VM snapshot. Limits are 1 MiB of UTF-8 per text input
  or output, 65,536 data nodes, 4,096 fields per data object, 48 nested
  containers and the host heap budget. Failed reads can leave unreachable
  allocations for the ordinary tick sweep.
- `core.math` accepts float or f32, preserving width, with both arguments
  the same width for `atan2`, `pow` and `hypot`. Unary operations are
  `sin cos tan asin acos atan exp exp2 log log2 log10 sqrt cbrt floor ceil
  round trunc abs`. Angles are radians. NaNs are canonicalized. The pinned
  Rust libm 0.2.16 force-soft-floats feature overrides transitive arch
  defaults. The golden for exp(1) records the implementation's one-ULP
  difference from correctly rounded e.
- `core.random.bits(seed, index)` uses zero-based SplitMix64 positions
  with wrapping integer arithmetic. `core.random.unit(seed, index)`
  converts the high 53 bits to a double in [0,1). No hidden stream state.

- `vec` takes two to four numeric lanes rounded to f32. Use xyzw
  components, swizzles, equal-width addition or subtraction and right-hand
  scalar multiplication or division. `len` and `typeof` use `core.value`.
  The `math` alias names `core.math`. Integer abs wraps at the minimum.
  `random.pick(list)` advances a deterministic heap stream. The host may
  call `Heap::seed_random`. Snapshots preserve this stream as VM state.

## Cargo features

`system` is on by default and holds everything that needs an operating
system: files, processes, sockets, HTTP, windows, the clock, the
environment and `ffi`. With `default-features = false` the crate keeps
every function that needs no capability and compiles for wasm32, Android
and iOS. `hidl_std::exports()` returns the same list in both builds, so a
script sees the same functions on every platform.
`tests/pure_library.rs` holds that list. Check the small build with
`cargo test --locked -p hidl-std --no-default-features` and
`cargo check --locked -p hidl-std --no-default-features --target wasm32-unknown-unknown`.

## Faults and checks

A missing installation yields V002. Unknown members give V004. A stale
input gives V005. Wrong arity or width, duplicate keys, invalid ranges,
malformed data or invalid formatting give V007 with the message of the host at the
call site. Filter predicates must produce a boolean.

Run from the Rust workspace with `cargo test --locked -p hidl-std` and
`cargo test --locked -p hidl-std --release`. For the shared golden checks
use `cargo run --locked -p hidl-std --example vectors` and
`cargo +nightly miri run --locked -p hidl-std --example vectors --target aarch64-pc-windows-msvc`.
Build the same example for wasm32-unknown-unknown and invoke its exported
`main(0,0)` in Node. A mismatch traps. See the workspace README for
the local results and outstanding checks.
