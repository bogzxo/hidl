# Namespaces and package visibility

The CLI reads explicit package directories and passes in-memory modules to `hidl_compiler::packages::resolve_packages` without filesystem access during resolution.

```sh
cargo run --locked -p hidl-cli -- check --packages crates/hidl-cli/tests/fixtures/app crates/hidl-cli/tests/fixtures/library
```

- Each root supplies a `project.hor` and package-relative `.hor` files.
- Directory scanning skips nested packages, symlinks, `.git`, and `target`.
- Resolution diagnostics report UTF-8 byte ranges including declaration sites.
- `--packages` checks resolution only: it doesn't download dependencies, run build hooks, edit manifests, or load an engine.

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

- `parse_manifest` reads `name`, `namespace`, 3-part `version`, direct `dependencies`, and optional qualified `entry` with source span (manifest errors carry path and byte span).
- Package names are validated by `packages::naming::wrong_name`, while `word_of` and `namespace_of` derive file names and namespaces for `hidl new`, `hidl build`, and Hex.
- `dependencies` keys allow only ASCII letters, digits, spaces, `-`, and `_`, and versions must match exactly.
- Entry point signatures are validated against linked functions by the [CLI](cli.md) before execution.
- `resolve_packages` returns source errors in `Resolution` (inspect errors before reading project metadata).
- Canonical module paths begin with `<package>/`, and duplicate files, escaping paths, overlapping namespace trees, and invalid imports fail.
- A file without a `namespace` header defaults to its package root namespace.
- Only direct dependencies expose root namespaces, and imports never re-export names.
- Lookup precedence: nearest lexical binding, class members and file declarations, current namespace, explicit `using` imports, direct wildcard `using` imports, then built-ins.
- Ambiguous ties report `R001` with competing declaration spans, inaccessible names report `R002` with the declaration span, and conflicts report `R003`.
- Explicit import selectors are validated even when unused, and wildcard imports exclude child namespaces.
- Qualified names and annotations resolve to the same global slots as imports.
- Initialization follows dependency order (including qualified references), breaking ties within cycles by canonical path and reporting `R004` with the cycle path and initializer span.
- Deferred function bodies may reference later declarations.
- Project metadata indexes visibility, `partial` fragments, and declared members: compatible partial parts share one identity, the first part defines the global slot, visibility sections reset per part, class members default to `private`, and primary constructor parameters stay lexical.
- Public type annotations can't expose restricted named types, and statically identifiable member reads and struct keys are checked (merged partial execution isn't supported).
- `compile_resolved` preserves project resolution and struct names through lowering, while standalone `resolve` and `compile` keep path-based imports.

## Verification

- Run `cargo test --locked -p hidl-compiler -p hidl-cli -p hidl-conformance packages`.
- Run `cargo +nightly miri test --locked -p hidl-compiler --test all packages::` for the in-memory resolver path.
