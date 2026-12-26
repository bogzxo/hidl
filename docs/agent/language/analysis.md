# Editor analysis · WP-3.4

[Analysis](../../../rust/crates/hidl-services/src/analysis.rs) is C8's
in-memory interface. It consumes canonical UTF-8 virtual paths separated by
slashes. It never reads project files from disk or runs scripts. Load files
using `set_file`, then declare the package directories explicitly through
`set_package_roots`. Each selected directory must contain a project.hor.
Other files use standalone relative imports. Changes to manifests, imports
and file membership become visible on the next query.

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

Editor positions count zero-based lines and UTF-16 units. Ranges are
half-open. Conversion rejects out-of-range offsets, split UTF-8 characters,
split surrogate pairs and the interior of a CRLF. LF, CRLF and lone CR are
line boundaries. Document updates require the last returned document
version. Invalid edits leave both version and source intact. An identical
write leaves the current revision unchanged.

The same API exposes diagnostics with code, related locations and suggestion,
hover, goto, references including declarations, and C1 formatting. Navigation
uses resolved slots and original declaration spans across imports, captures
and shadowing. A project-wide reference request visits file indexes in path
order. Querying an unresolved name yields no target. The struct checker
reports its existing errors after successful name resolution. Missing
dependencies and invalid manifests use the manifest's location.

## Queries and invalidation

[Salsa queries](../../../rust/crates/hidl-services/src/analysis/queries.rs)
memoize line indexes, compact C1 parses, import and namespace summaries,
project configuration, reachable inputs, C2 results, struct members, basic
types, diagnostics and usage counts. C2 consumes the cached compact syntax
and checks its source against the current text. Its result includes the
actual file lookup after visibility, precedence and ambiguity checks. The
editor path can retain recovered package declarations while diagnostics
still block compilation. A separate full-trivia parse supplies documentation
on demand.

An imported file edit may invalidate its consumers. A standalone file
outside that dependency closure retains its parse and resolution. Package
queries consider the active namespace, imports, configured manifests and
possible qualified namespace roots. Lookup is conservative for a qualified
root. Collective usage ranking depends on the whole project's identifiers.
Per-file `counts` records query executions so tests can distinguish a cache
hit from recomputing an identical result. These counts measure query runs,
excluding internal C2 work such as rechecking structs within a linked group.

## Completions

The [provider registry](../../../rust/crates/hidl-services/src/analysis/completion.rs)
classifies expression, type, field and member contexts. It offers visible
symbols, language names and missing fields, including incomplete source.
Providers can supply additional candidates through `register_provider`.
Candidates are deduplicated by label. Case-insensitive subsequence matches
are ranked by prefix quality, required fields, expected type, project
frequency, acceptance recency and caller-supplied runtime evidence. Ties
use label order. Resolve details only for selected items. Any source or
configuration revision invalidates previous completion handles, as does
using them with another analysis instance.

Type information is limited to the implemented C2 subset and local
inference for literals, annotations, constructors, simple aliases and
loose objects. This pass cannot promise complete inherited, generic,
dynamic or macro-generated members. Host metadata providers, the full
completion catalogue, LSP transport and live debugger integration remain
separate work. No host or engine is required.

## Validation and measurement

Run `cargo test --locked -p hidl-services --test all analysis::` for
[semantic tests](../../../rust/crates/hidl-services/tests/analysis.rs).
