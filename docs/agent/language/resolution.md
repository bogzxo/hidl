# Resolving standalone HIDL v1 files

WP-1.4 implements C2 lexical resolution against the v1 parser baseline.
Supply a closed list of UTF-8 modules with script-root-relative paths.
Resolution parses each supplied file once. It performs no filesystem lookups,
build hooks, project evaluation, expansion, host calls or script execution.

```rust
use hidl_compiler::{resolve, Access, Module, Slot};

let result = resolve(&[
    Module { path: "main.hor",
             source: r#"import { high } from "data.hor"; func limit(x) => x + high;"# },
    Module { path: "data.hor", source: "let high = 9;" },
]);
assert!(result.errors.is_empty());
assert_eq!(result.groups, [vec![0], vec![1]]);
let high = &result.references[1];
assert_eq!(high.access, Access::Global(Slot { frame: 0, index: 0 }));
let binding = result.binding(result.target(high).unwrap());
assert_eq!(binding.name, "high");
assert_eq!(binding.site.file, 0);
assert_eq!(high.site.file, 1);
```

## From source to slots

- Files sort by canonical UTF-8 path. Both slash styles are accepted. Import
  literals decode escapes before joining the importing directory. Absolute
  paths, drive names, duplicate identities and root escapes are errors.
  Paths are case sensitive and have no implicit extension or symlink lookup.
- Module IDs index `files` and the initial module frames. Register declarations
  before linking selectors. Public is the default (SD12). Standalone imports
  exclude private and internal names. The imported slot retains its original
  identity. An import never re-exports a name. File declarations win over
  explicit imports and lexical scopes shadow both. Ambiguous selections
  diagnose the second selector and relate the first.
- Each import edge carries the literal's byte span and selected slots.
  Iterative graph passes produce dependency-first strongly connected groups.
  Files within a cycle and independent ready groups use path order. Function
  signatures can refer around a cycle. Eager reads of uninitialized variables
  report R004 and relate the import, when applicable, and binding. This
  checks direct lexical reads. Calling a function during initialization
  may expose dynamic cycles, which require the later V008 runtime check.
- Slots follow declaration order within each scope and are never recycled
  within a frame. A block predeclares its named bindings before initializers.
  Parameters become visible after their defaults. Iteration variables enter
  scope after the iterable. Destructuring, unbraced branches and switch arms
  keep separate bindings. Property keys, labels and quoted text do not read
  variables. Splices resolve in the quoting environment.
- Follow `Reference.access` for code generation or use `Resolution::target`
  to navigate to a declaration. Builtin type names have no source slot.
  Every closure shares the original captured variable by reference (SD38).
  Capture indices follow first use and forward through intermediate frames.
  Use `captured` and `per_iteration` together to allocate fresh cells in
  loops. Slot identities are local to one resolution.

```rust
use hidl_compiler::{resolve, Access, Module};

let result = resolve(&[Module {
    path: "counter.hor",
    source: "func f(x) { () => () => x }",
}]);
assert!(result.errors.is_empty());
let outer = &result.frames[2].captures[0];
let inner = &result.frames[3].captures[0];
assert_eq!(outer.source, Access::Local(0));
assert_eq!(inner.source, Access::Capture(0));
assert_eq!(outer.origin, inner.origin);
assert!(result.binding(inner.origin).captured);
```

## Diagnostics and limits

Errors sort by file, byte position and code. Source spans are half-open
UTF-8 byte ranges. R001 covers missing and ambiguous names, R002 inaccessible
selectors, R003 duplicate declarations or identities and R004 early reads.
Spelling corrections use a unique nearest visible name within two edits.
Ties give lexical candidate order without an automatic fix. Invalid imports
do not bind an arbitrary candidate. Partial results support editor navigation.

Inspect `deferred` alongside errors. It marks syntax needing a later pass,
including members, receiver typing, contextual it, pattern constructors,
localization, staging, project settings and namespace imports. Member access
resolves its lexical receiver. This pass cannot supply package declarations,
merge partial types, infer method signatures, expand generators or invent
host symbols. Files depending on those environments can still report unknown
names. Use [the package resolver](packages.md) for manifest-driven projects.
The standalone compile API continues to use file imports.

Run `cargo test --locked -p hidl-compiler` from the Rust workspace. Golden
tests cover slots, capture forwarding, import and diagnostic spans, cycle
order and input permutations. Native stress cases include 4,000 modules,
20,000 chained members and 10,000 malformed editor buffers. Miri reduces
those input sizes.
