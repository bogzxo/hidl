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

Run `cargo test --locked -p hidl-services --test analysis` for
[semantic tests](../../../rust/crates/hidl-services/tests/analysis.rs).
The [corpus runner](../../../rust/tests/conformance/examples/analysis.rs)
accepts an isolated output directory from the [migration audit](migration.md).
Use `cargo run --locked -p hidl-conformance --example analysis -- OUTPUT`.
The default pass validates hashes against the
[117-file report](../../../rust/tests/conformance/results/migration-windows-x64.tsv),
checks diagnostic coverage and compares hover with definition targets.
It inserts a character and restores the source in each file. Query counts
must reflect the original input and those two revisions alone. No timing
is collected in that mode.

The separate release-only `--measure` mode selects all 74 converted Hex
files. It verifies the hashes and primes the analysis before five rounds
of eight deterministic word positions per file and one edit per file in
each round. It emits 2,960 warm completions and 370 edit-to-completion
observations in nanoseconds, followed by nearest-rank p95 for each group.
Source restoration and printing are outside the measurements. Save all
rows with load and build metadata in an isolated quiet window. The target
is below 50 ms at p95. No latency result follows from a functional run.

## Local functional results, 20 December 2026

Windows x64 passed 166 workspace tests in each native build. Nightly Miri
passed all ten analysis tests with a reduced source-prefix sweep. Formatting,
all-target checks, all-feature Clippy, warning-denied rustdoc, Wasm checks,
the release Wasm runtime build, five independent collector tests and the
spec structure check passed. Both profiles reproduced all 87 VM observations
and the full 76-row stage report. Strict conformance exited 2 with 35 pending.

The two untimed corpus runs agreed at 936 positions across 117 files.
They returned 1,501 candidates and 95 definition targets. The 28 clean
inputs matched the migration report. The 1,510 diagnostics on the remaining
89 files include missing host and library names. All edits were restored.
Remote CI, complete R9 parity, full conformance, final review and language
approval remain open.

At 16:11:30 SAST on 20 December the independent five-second preflight
averaged 17.08% system CPU. This exceeded the 15% quiet-window rule.
No latency samples were taken. This attempt left WP-3.4 p95 open.

After WP-6.1, both untimed builds reproduced 936 positions, 1,501
candidates and 95 definitions on the same 117 files. The count became
1,512 diagnostics with 28 clean inputs. Both five-second idle preflights
ending at 16:41:16 and 16:42:02 SAST on 20 December failed. System CPU
averaged 34.92% with active build tools, then 29.36% without a process
blocker. Neither attempt produced latency samples.

## Controlled run protocol

The new protocol applies only to subsequent runs. The original 15% idle
condition remains intact. Ordinary unrelated CPU work on other cores may
qualify a run separately as representative background load. Do not combine
the two conditions. Keep a failed attempt in the same evidence directory.

Build the release example in a separate target directory. Run it first
with `--audit` to check the exact workload without latency measurements.
The [Windows controller](../../../rust/tests/conformance/reference/analysis.ps1)
also defaults to that rehearsal. Supply an existing external directory,
the full path and SHA-256 of the built example and the isolated converted
corpus. Run from the Rust workspace.

```powershell
$runner = 'tests/conformance/reference/analysis.ps1'
$hash = (Get-FileHash $worker).Hash
powershell -NoProfile -File $runner -Artifacts $out -Worker $worker -Corpus $corpus -Digest $hash
```

Only inside an approved slot, append `-Measure -Begin $start -End $stop`
with timestamps including the time zone. The controller needs 50 seconds
remaining when it starts. The worker preloads the corpus, blocks for
affinity assignment, runs the requests and waits again before export.
All timings cover the editor operation alone. File reads, restoration,
count checks, reporting and service construction are outside each sample.

- Cold requests use one fresh instance of Analysis per file, each with
  the complete 74-file workspace loaded. The first completion at the
  first word position includes semantic queries. Sharing that service
  across cold requests would prime other files through usage ranking.
- Warm and edit requests share one primed service using the original
  positions and order. Every edit inserts x and requests completion at
  the next UTF-16 position. Each restore verifies the original text.
  Parse and resolution counters must reach 11 for every document.
- Retain all 74 cold, 2,960 warm and 370 edit latencies, plus 370 untimed
  restoration checks. Save file, revision, cursor, round, candidates and
  seven cumulative query counts per observation. Report nearest-rank p95
  separately for each group and compare with 50 ms. Keep every spike.

Measure all logical processors and process CPU before, during and after.
Reject build, test and scan activity and system usage at or above 60%.
The five-second preflight chooses the least busy physical core by its
busier thread, then by the other thread and logical index. Both threads
must stay below 40% mean in the preflight and five-second postflight.
Pin only the new worker. Idle requires system usage below 15% and no
background process using 50% of a logical processor. Label other eligible
conditions as background. Require matching preflight and postflight
classes. The sibling must stay below 40% during execution. Allow two
15.625 ms clock quanta when testing worker utilization of at least 80%
and unexplained primary CPU of at most ten percentage points. Reject
observed interference or mixed conditions on review. Record process
classes and per-core utilization with the results.

## Accepted idle run

The first attempt on 20 December 2026 completed at 17:04:31.648 SAST.
All 3,774 [observations](../../../rust/tests/conformance/results/completion-1704-idle.tsv)
matched the untimed audit after excluding the timing column. This includes
370 restores and all query counts. No request exceeded 50 ms. The idle
condition passed locally. No background run was needed or collected.

| Operation | Requests | p95 ms | Maximum ms |
| --- | ---: | ---: | ---: |
| Cold | 74 | 11.6384 | 12.5187 |
| Warm | 2,960 | 0.0054 | 0.0443 |
| After edit | 370 | 1.8034 | 9.0427 |

[Telemetry](../../../rust/tests/conformance/results/completion-1704-telemetry.txt)
shows 1.17%, 10.76% and 3.01% system CPU before, during and after the run.
Worker utilization on CPU 10 was 99.22%, primary residual 0.78% and sibling
11 utilization 0.03%. The largest observed unrelated process used under
3% of one logical CPU. No build or scan exclusion fired. The team confirmed
the window was clear. The exact command used the isolated pre-WP-3.2
worker below. A frozen copy of the original binary is retained in
`$env:TEMP/hidl-slot2-51ac3ccd/frozen-1702-inputs/analysis.exe`.
For a repeat, use that copy and a new approved interval.

```powershell
$d="$env:TEMP/hidl-slot2-51ac3ccd"
$env:CARGO_TARGET_DIR="$env:TEMP/hidl-v1-types-51ac3ccd"
powershell -NoProfile -File tests/conformance/reference/analysis.ps1 -Artifacts $d -Worker "$env:CARGO_TARGET_DIR/release/examples/analysis.exe" -Corpus "$env:TEMP/hidl-r9-51ac3ccd-20261220/out6" -Digest 8B98C83D0CF2500E39B7EA4595FCF2FE3CA5D0F91450B451A7B3CA63890C50FC -Measure -Begin 2026-12-20T17:02:12+02:00 -End 2026-12-20T17:09:30+02:00
```
