# Namespaces and package visibility · WP-1.8

C9 reads explicit package directories. C2 resolves in-memory files without
filesystem access. From the Rust workspace run the following example.

```sh
cargo run --locked -p hidl-cli -- check --packages crates/hidl-cli/tests/fixtures/app crates/hidl-cli/tests/fixtures/library
```

Each root supplies a project.hor and package-relative .hor sources. The CLI
skips nested packages, symlinks, .git and target. It reports resolution
diagnostics using UTF-8 byte ranges, including declaration sites. Its exit
code only describes resolution. It never downloads dependencies, invokes a
build hook, changes a manifest or loads a game engine.

```rust
use hidl_compiler::{Module, Profile, compile_resolved, packages::{Package, resolve_packages}};
let app = Package {
    manifest: Module {
        path: "project.hor",
        source: r#"project { name: "game", namespace: Game, version: 1.0.0 }"#,
    },
    modules: &[
        Module { path: "m.hor", source: "namespace Game.Math; internal let n: int = 7;" },
        Module { path: "a.hor", source: "using Game.Math; func main(): int => n;" },
    ],
};
let res = resolve_packages(&[app]).unwrap();
assert!(res.errors.is_empty());
assert_eq!(res.groups, [vec![1], vec![0]]);
let program = compile_resolved(&res, Profile::Release).unwrap();
assert!(program.lookup("game/a.hor", "main").is_some());
```

## Resolution contract

- `parse_manifest` reads the package name, namespace, three-part version and
  direct dependencies. A name is any text that `packages::naming::wrong_name`
  has nothing against. `word_of` and `namespace_of` make the word for files
  and the namespace from it, for `hidl new`, `hidl build` and Hex alike. A key
  in `dependencies` has only ASCII letters, digits, blanks, `-` and `_`. Versions
  match exactly. The optional static entry is a qualified reference with
  its source span. The [CLI](cli.md) checks it against linked functions
  before execution. Staging, options and lockfiles belong to the build
  work. A manifest error carries its path and byte range.
- `resolve_packages` returns source errors in the usual Resolution. Check
  errors before consulting project metadata. A canonical path begins with
  package name and slash. Duplicate files, escaping paths, namespace tree
  overlaps and invalid imports fail. A file defaults to the package root.
  Direct dependencies alone expose roots. Imports never re-export names.
- Nearest lexical bindings precede members and file declarations. The current
  namespace precedes explicit imports, then direct wildcard names and builtins.
  A tie reports R001 at use with competing sites. R002 relates an inaccessible
  declaration. R003 reports conflicts. Explicit selectors are checked even
  when unused. A wildcard excludes children. Qualified names and annotations
  use the same global slots as imports.
- Initialization follows dependency order including qualified references.
  Within cycles the canonical path breaks ties. R004 includes the cycle path
  and the referenced initializer. Deferred function bodies may refer forward.
- Project metadata indexes visibility, partial fragments and declared members.
  Compatible partial declarations share one identity. The first part defines
  the global slot. Labels reset at every part. Class members start private.
  Primary constructor parameters stay lexical. The checker rejects exposure
  of restricted named types in public annotations and checks statically
  identifiable member reads and construction keys. Full generic, inherited,
  dynamically typed and inferred member dispatch needs the later type system.
  Merged partial execution is explicitly unsupported.
- `compile_resolved` carries the original project resolution and struct names
  into lowering. The standalone `resolve` and `compile` APIs still accept
  path-based imports. Project execution tests exercise the existing VM
  subset in Debug, Dev and Release.

## Verification

Run `cargo test --locked -p hidl-compiler -p hidl-cli -p hidl-conformance packages`.
The compiler tests use the original project, imports, visibility and behavior
examples. A reduced Moves and Support context isolates name lookup from
units, contextual enum values and asset references. These tests do not
claim the complete Fighter context. The separate conformance gate now
links the original moves.hor, the real imports or visibility source and
a Fighter.Support fixture containing a Move and a private secret helper.
Check R002 and the related declaration independently of the two unresolved
enum cases in moves. The name bindings for Move, Loop and moves resolve.
Full checked references still require F10.
Use `cargo +nightly miri test --locked -p hidl-compiler --test all packages::` for
the in-memory path. CLI tests spawn the binary on the native host.
