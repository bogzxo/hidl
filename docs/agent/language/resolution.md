# Resolving standalone HIDL v1 files

`hidl_compiler::resolve` performs lexical name resolution on a closed slice of UTF-8 modules with script-root-relative paths. It parses each module once without filesystem access, build hooks, macro expansion, host calls, or execution.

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

- Input files sort by canonical UTF-8 path (both `/` and `\` are accepted).
- Import string literals decode escapes before joining with the importing directory.
- Absolute paths, drive prefixes, duplicate module identities, and root-escaping paths are errors.
- Paths are case-sensitive with no implicit `.hor` extension or symlink resolution.
- Module IDs index `files` and initial module frames.
- Declarations register before selectors link, defaulting to `public`, and standalone imports exclude `private` and `internal` items.
- Imported slots keep their original identity and never re-export.
- File declarations shadow explicit imports, lexical scopes shadow both, and duplicate selectors anchor at the second selector while relating the first.
- Iterative graph passes produce dependency-first strongly connected groups, ordering cycle members and independent ready groups by canonical path.
- Function signatures may refer across module cycles, while eager reads of uninitialized globals report `R004` (dynamic initialization cycles through calls are caught at run time with `V008`).
- Slots allocate in declaration order per scope and are never recycled within a frame.
- Blocks predeclare named bindings before initializers, parameters enter scope after their defaults, loop variables enter scope after the iterable, and destructuring, unbraced branches, and `match` arms keep separate bindings.
- Property keys, labels, and plain quoted text don't read variables, while interpolation splices resolve in the enclosing scope.
- Use `Reference.access` for code generation or `Resolution::target` for go-to-definition (built-in type names have no source slot).
- Closures capture outer variables by reference in first-use order, forwarding cells through intermediate frames.
- Combine `captured` and `per_iteration` to allocate fresh cells per loop iteration.
- Slot IDs are local to one `Resolution`.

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

- Errors sort by file, byte offset, and code using half-open UTF-8 byte spans.
- `R001` covers missing or ambiguous names, `R002` inaccessible selectors, `R003` duplicate declarations or identities, and `R004` early reads.
- Spelling suggestions pick a unique visible name within edit distance 2 (ties list candidates in lexical order without auto-fix, and invalid imports never bind a guess).
- Partial results remain available for editor navigation.
- `deferred` records syntax handled by later passes: member access, receiver typing, contextual `it`, pattern constructors, localization, staging, project settings, and namespace imports (member access still resolves its lexical receiver).
- For manifest-driven projects, use [packages.md](packages.md).
- Run `cargo test --locked -p hidl-compiler` from `rust/` (native stress tests cover 4,000 modules, 20,000 chained members, and 10,000 malformed editor buffers, reduced under Miri).
