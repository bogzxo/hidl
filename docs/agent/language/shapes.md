# Data structs · WP-1.5

Use a struct for an ordered record with required fields, constraints or
defaults. Use a loose object for unstructured input. The C2 checker
describes fields and builds construction plans. Defaults run as ordinary
verified instructions in the VM (D1, D2, D10, D14, I7, I9, I12).

```rust
use hidl_compiler::{Module, Profile, try_compile};
let source = r#"
/// A movable item
struct Panel {
    /// Copy the final anchor unless supplied.
    pivot: int = this.anchor,
    @range(0, 10) anchor: int = 4,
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

Use `///` above the field (SD28, SD37). Give the constructor a name
or supply a target on an immutable binding (SD15). The optional primary
field receives an unnamed value (SD32). A bare flag supplies true (SD31).
Only a final ellipsis permits additional keys. Explicit fields run once
in source order and can read earlier keys through `this` (SD17).
Missing defaults run in the declaring module. An override can break a
default cycle. Nullable omissions become null and explicit null suppresses
a default. Lists are fresh per construction. Iteration follows supplied
keys, then omitted fields in declaration order. The layout index is
independent of iteration. Stored fields are read-only in this subset.

Call `structs::analyze(&resolve(modules))` for all available diagnostics,
or `try_compile` for a program. Unknown, repeated or missing keys give
T003. For example, `cancle` suggests `cancel`. An invalid range or a
known bad scalar literal gives T010. A cycle gives R004 with the field
path. A repeated column or short row gives T008. Dynamic inputs cross
a VM type guard and integer range check before publication. An unhandled
failure pauses in Debug, waits for the tick boundary in Dev and returns
null with a log in Release.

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

SD19 tables check names and widths, then apply the same field plans as
ordinary literals. Named structs can reference later declarations. MIR
records carry module-qualified identities. Distinct declarations with
identical fields remain distinct types. A script conversion from dynamic
uses checked MIR functions to materialize loose objects. Existing records
must match the target. A shallow `with` copies all stored values, so changes
do not rerun defaults. Spreads and replacements preserve key positions.
Lists and text-keyed maps retain element guards across script aliases,
including after a sweep. Invalid replacements trap before writing.
Host calls expecting a nominal argument require an already checked
record. To take raw host input, expose a dynamic parameter and convert
it in the script as in `read`.

## Layered settings

Use `let effective = layer(defaults, user);` for two or more statically
compatible records (SD20). The [settings fixture](../../spec/v1/examples/settings.hor)
runs in all three profiles. Each operand contributes its supplied fields
in insertion order. Later explicit values replace in place, including
null and entire lists. The struct converter then runs omitted defaults
against the merged input. A copy made with `with` supplies the copied
fields. The snapshot preserves the supplied field count. A lexical
declaration named layer shadows the builtin. Incompatible structs fail
lowering. The builtin currently requires a direct call.

## Limits and checks

See the [v1 construction rules](../../spec/v1/types.md). The C2 data
record subset covers required, nullable, primary and open fields, integer
ranges, scalar and record collections, selected imports, fresh defaults
and nominal identity. A dynamic conversion with a cyclic default graph
is rejected conservatively. A static override can break such a cycle.
Expansion stops at eight simultaneous default expressions, 16 nested
constructors per function or 65,536 expanded fields. Host collection
mutators remain trusted. The VM validates script alias writes and typed
entry points. Dynamic collections must already hold checked elements.
General nested collection types, inference, methods, live computed
members, styles, dotted properties, enum and unit checking and direct
offset loads remain outside this data-record pass. The legacy C# struct
APIs and old union syntax are outside v1 (SD21, SD22, SD28, SD37).
The moves and theme fixtures still need enum cases and visual builtins.

Run `cargo test --locked --test shapes` and
`cargo test --locked -p hidl-compiler --doc` from rust. The
[checker tests](../../../rust/crates/hidl-compiler/tests/shapes.rs) and
[VM tests](../../../rust/crates/hidl-runtime/tests/shapes.rs) adapt
[the struct examples](../../shapes.md) to the pinned v1 grammar.
Formal acceptance, agent context review and remote CI are pending.
