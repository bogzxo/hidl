# Editor analysis

[Analysis](../../../rust/crates/hidl-services/src/analysis.rs) provides the in-memory semantic query engine for editors using canonical slash-separated UTF-8 virtual paths, with no disk reads or script execution.

- Register files with `set_file` and package roots (each containing `project.hor`) with `set_package_roots`.
- Files outside configured package roots resolve using standalone relative imports.
- Updates to manifests, imports, and file membership take effect on the next query.

```rust
use hidl_services::analysis::{Analysis, Edit, Position};
let mut analysis = Analysis::new();
let version = analysis.set_file("main.hor", "let score = 1; let total = sc;").unwrap();
let caret = Position::new(0, 29);
let hits = analysis.completions("main.hor", caret).unwrap();
let item = hits.iter().find(|c| c.candidate.label == "score").unwrap();
assert!(analysis.resolve_completion(item).unwrap().definition.is_some());
analysis.accepted(item).unwrap();
analysis.document("main.hor").unwrap().update(Edit {
    version,
    range: item.replacement,
    replacement: "score",
}).unwrap();
assert!(analysis.diagnostics("main.hor").unwrap().is_empty());
assert!(analysis.resolve_completion(item).is_err());
```

## Editing and navigation

- Editor positions use 0-based lines and UTF-16 code units with half-open ranges.
- Offset conversion rejects out-of-range offsets, split UTF-8 code points, split surrogate pairs, and positions inside CRLF.
- LF, CRLF, and lone CR act as line boundaries.
- Document edits require the latest returned document version, leave source and version unchanged on error, and leave the revision unchanged on identical writes.
- Queries expose diagnostics (code, related spans, suggestion), hover, go-to-definition, references including declarations, and formatting.
- Navigation follows resolved slots and original declaration spans across imports, captures, and shadowing.
- Project-wide reference searches visit files in canonical path order, and unresolved identifiers yield no target.
- Struct checking runs after name resolution, and invalid manifests or missing dependencies anchor at the manifest span.

## Queries and invalidation

- [Salsa queries](../../../rust/crates/hidl-services/src/analysis/queries.rs) memoize line indexes, compact parses, import and namespace summaries, project configuration, reachable inputs, name resolution, struct members, basic types, diagnostics, and usage counts.
- Resolution consumes cached compact syntax trees and verifies source text equality.
- Recovered package declarations remain available to editor features even when diagnostics block compilation.
- Documentation comments are retrieved lazily from a separate full-trivia parse.
- Editing an imported file invalidates its dependents while leaving unrelated standalone files cached.
- Package queries track the active namespace, imports, manifests, and qualified namespace roots (conservatively for qualified roots).
- Project-wide usage counts depend on identifiers across the project.
- Per-file `counts` track Salsa query executions (excluding internal compiler work such as struct rechecking within a linked group).

## Completions

- The [provider registry](../../../rust/crates/hidl-services/src/analysis/completion.rs) classifies expression, type, field, and member contexts and accepts custom providers via `register_provider`.
- Candidates include visible symbols, language names, and unset fields even in incomplete source, deduplicated by label.
- Case-insensitive subsequence matches rank by prefix quality, required fields, expected type, project frequency, acceptance recency, caller-supplied runtime evidence, and label order as a tie-breaker.
- Completion details resolve lazily on selection.
- Any source or configuration edit—or querying another `Analysis` instance—invalidates prior completion handles.
- Static type inference in this layer covers literals, annotations, constructors, simple aliases, and loose objects, without full generic, inherited, dynamic, or macro-generated member resolution.

## Validation and measurement

- Run `cargo test --locked -p hidl-services --test all analysis::` to execute [analysis.rs](../../../rust/crates/hidl-services/tests/analysis.rs).
