# Data structs

`struct` defines an ordered record with required fields, constraints, and defaults (use loose objects for unstructured input). `hidl-compiler` validates field schemas and lowers default evaluation to ordinary verified VM instructions.

```rust
use hidl_compiler::{Module, Profile, try_compile};
let source = r#"
/// A movable item
struct Panel {
    /// Copy the final anchor unless supplied.
    pivot: int = this.anchor,
    anchor: int in 0 to 10 = 4,
    @primary name: text,
    bold: bool = false,
    note: text?,
    ...
}
let first = Panel { "title", anchor: 7, bold, extra: true };
let other: Panel = { name: "body" };
"#;
let p = try_compile(&[Module { path: "panels.hor", source }], Profile::Debug).unwrap();
let panel = &p.shapes()[0];
assert_eq!(panel.offset("pivot"), Some(0));
assert_eq!(panel.field("pivot").unwrap().documentation.as_deref(),
           Some("Copy the final anchor unless supplied."));
```

- Place `///` doc comments immediately above each field.
- Construct a struct by naming its type or via contextual target typing on an immutable binding.
- `@primary` marks the single optional positional field, and bare flags evaluate to `true`.
- Only a trailing `...` permits extra keys.
- Explicit fields evaluate once in source order and may read earlier keys through `this`.
- Omitted defaults run in the declaring module, and an explicit override can break a default cycle.
- Omitted nullable fields default to `null`, while explicit `null` suppresses a field's default.
- Default lists allocate fresh per construction.
- Iteration order visits supplied keys first, then omitted fields in declaration order (independent of layout offset).
- Stored struct fields are read-only.
- Call `structs::analyze(&resolve(modules))` for diagnostics without lowering, or `try_compile` for a compiled program.
- Unknown, duplicate, or missing keys report `T003` with spelling suggestions (such as `cancle` -> `cancel`).
- Invalid ranges or bad scalar literals report `T010`, default cycles report `R004` with the field path, and repeated table columns or short rows report `T008`.
- Dynamic inputs pass through a VM type guard and integer range check before publication.
- Unhandled dynamic validation failures pause in Debug, defer to the tick boundary in Dev, and return `null` with a log entry in Release.

## Nested records, collections and tables

```rust
use hidl_compiler::{Module, Profile, try_compile, mir};
let source = r#"
struct Phase { start: int, end: int = this.start + 1 }
struct Move { phases: map<text, Phase>, cancel: int = 0 }
let jab = Move { phases: { active: { start: 3 } } };
let other = jab with { cancel: 4 };
let rows: list<Phase> = table { | start | | 1 | | 5 | };
func read(raw: dynamic): Phase => raw;
let adapted = read(new { start: 7 });
"#;
let p = try_compile(&[Module { path: "moves.hor", source }], Profile::Debug).unwrap();
assert_eq!(p.mir().records[0], "moves.hor::Phase");
let text = mir::print(p.mir()).unwrap();
assert_eq!(mir::parse(&text).unwrap(), *p.mir());
```

- `table` literals validate column names and row widths, then apply the same field plans as struct literals.
- Structs may reference structs declared later in the file.
- MIR records carry module-qualified nominal identities so distinct declarations with identical fields stay distinct types.
- Conversions from `dynamic` materialize loose objects through checked MIR functions, while existing records must match the target nominal type.
- Shallow `with` copies stored values without re-running defaults, and spreads or replacements preserve key positions.
- Lists and text-keyed maps keep element type guards across aliases and GC sweeps, trapping invalid replacements before mutating.
- Host calls expecting a nominal record require an already checked value (expose a `dynamic` parameter and convert in script, as in `read`, to accept raw host data).

## Layered settings

- `layer(defaults, user)` merges two or more statically compatible records (see [settings.hor](../../spec/v1/examples/settings.hor), which runs in Debug, Dev, and Release).
- Each operand contributes its supplied fields in insertion order, with later explicit values replacing earlier ones in place (including `null` and entire lists).
- Omitted defaults run afterward against the merged input.
- A record built with `with` contributes its copied fields, and snapshots preserve the supplied field count.
- A lexical binding named `layer` shadows the built-in, incompatible structs fail lowering, and `layer` requires a direct call.

## Limits and checks

- Normative construction rules live in [types.md](../../spec/v1/types.md).
- Dynamic conversions reject cyclic default graphs conservatively, even when a static override could break the cycle.
- Construction expansion stops at 8 simultaneous default expressions, 16 nested constructors per function, or 65,536 expanded fields.
- Host collection mutators are trusted, while the VM checks script alias writes and typed entry points (dynamic collections must already contain checked elements).
- Run `cargo test --locked shapes` and `cargo test --locked -p hidl-compiler --doc` from `rust/`.
- Tests live in [compiler shapes.rs](../../../rust/crates/hidl-compiler/tests/shapes.rs) and [runtime shapes.rs](../../../rust/crates/hidl-runtime/tests/shapes.rs) covering [struct declarations](../../spec/v1/types.md#declarations).
