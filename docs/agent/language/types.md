# Types and guards

`hidl_compiler::types::check` validates type annotations and emits verified typed MIR. Compilation surfaces type errors as `CompileError::Type` and produces no executable code on failure.

```rust
use hidl_compiler::{Module, resolve, types, mir};
let files = [Module {
    path: "move.hor",
    source: "func active(x: dynamic): frames => x; let start: frames = 3;",
}];
let resolved = resolve(&files);
let module = types::check(&resolved).unwrap();
let printed = mir::print(&module).unwrap();
assert_eq!(mir::parse(&printed).unwrap(), module);
```

## Boundaries

- Source spans are preserved on every MIR instruction and emitted bytecode instruction.
- Typed boundaries—parameters, returns, stores, captured cells, casts, struct materialization, and collection mutations—emit `GuardType` or a boolean guard when crossing from `dynamic`.
- Collections bind their element contract to the full generational handle, checking `push` and indexed writes before mutating even through untyped aliases.
- Struct construction validates fields before publication, and tuple annotations check arity and element types (script tuples are immutable).
- Runtime `V002` failures pause immediately in Debug, defer to the tick boundary in Dev, and unwind the host call to `null` with a log entry in Release.
- Static errors carry source spans: `T004` incompatible units, `T005` invalid motion, `T009` invalid numeric literal, and `T010` other type mismatches.

## Typed lists

In `typing: checked` or `strict` files without `loose;`, `list<T>` is checked statically when `T` is `int`, `f32`, `float`, `bool`, `text`, a unit type, `vec2`, `vec3`, `vec4`, a struct, an enum, or a sealed class. Typing tracks through variables, fields, parameters, returns, literals, `xs[i]`, `xs[^i]`, `xs[i] = v`, `xs[i] += v`, `push`, `pop`, `len`, `filter`, and `for` loops, reporting `T010` on mismatched values.

- `[]` adopts its expected list type from context.
- An unannotated binding infers `list<T>` from homogeneous elements (`let xs = [1, 2]` -> `list<int>`), while empty or mixed literals stay dynamic.
- Bare `list`, `list<dynamic>`, and lists of behaviours, open or abstract classes, nullable types, or nested lists stay dynamic (there is no `any` type).
- `for` iterates over the elements present at loop entry, eliding the snapshot copy when the loop body can't mutate the list.
- Calling `pop` on an empty list faults like `xs[^1]` with `V003` (index `-1`, length `0`).
- Class instance and enum list elements may be `null`.
- Untyped list arguments arrive frozen in `thread func`, whereas a parameter declared `list<T>` receives a fresh mutable copy in every typing mode.
- When dynamic or host code interacts with a `list<T>`, the runtime validates all elements on initial adoption, checks every subsequent script write, and validates typed reads against host writes with `V002`.
- `loose;` files skip static list typing.

## Unknown members

- In `checked` and `strict` files, reading or writing an unknown member on `list<T>`, `text`, `Buffer<T>`, tasks, vectors, tuples, structs, enums, or sealed classes reports `T010` with closest-name suggestions instead of waiting for runtime `V004`.
- Member names stay unchecked on `dynamic`, maps, frozen values, open structs, behaviours, and open, abstract, or derived classes.

## Awaiting a time

- `await` on a frame count or duration literal, variable, field, or `dynamic` expression suspends for that span and yields `null`.
- `await cooldown()` awaits the duration returned by `cooldown()`.
- A block used as a value evaluates to its final expression, or to `null` if it ends in an assignment, declaration, or loop.

## Scalars and dimensions

- `int` is wrapping `i64`, `float` or `f64` is `f64`, and `f32` is explicit (`1` is `int`, `1.0` is `float`, and direct `f32` literals round once).
- A typed `f32` peer or parameter supplies context for numeric literals, including across dynamic calls and unknown-class field, list, or map writes.
- Computed `float` values never narrow implicitly and fail with `V002` unless cast with `as f32`.
- Assignment doesn't retype division, integer division by zero traps, and floating-point operations don't fuse implicitly.
- Bare numeric literals adopt the target field's default unit: `px` for length, `deg` for angle, `ms` for duration, and `fr` for frames (explicit `px`, `pt`, `em`, `%`, `deg`, `fr`, `ms`, and `s` keep their dimensions).
- Relative lengths remain unresolved until evaluated with a `UnitContext` supplying DPI, em size, and extent (missing factors fail conversion).
- `s` and `ms` convert directly without a `UnitContext`.
- Frames use signed integer arithmetic and can't mix implicitly with time (`UnitContext::convert` bridges them given a positive finite frame rate and rejects fractional frame counts).
- `motion` validates literals and string constants against numpad directions plus distinct buttons, defaulting to `P` and `K`.
- Pass a custom button alphabet to `types::check_with_buttons` before emitting MIR.

## Verification and scope

- Run `cargo test --locked -p hidl-runtime --test all types::` in debug and `--release` modes (each runs Debug, Dev, and Release script profiles).
- Run `cargo test --locked -p hidl-compiler --test all bytecode::` and `cargo run --locked -p hidl-conformance` (see [conformance.md](conformance.md)).
