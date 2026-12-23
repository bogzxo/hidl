# HIDL conformance · WP-1.6 and WP-2.5

The [local draft](../../spec/v1/README.md) is pinned for reproducibility as
of 20 December 2026. Final language approval, context review and remote CI
remain open. Q6 confirms `1` as int, `1.0` as float and explicit f32.
Keep the [numeric authority column](../../spec/v1/numeric.tsv) intact.
Promotion, NaN representation and other draft choices remain reviewable.

From [rust](../../../rust), run the following commands.

```sh
cargo test --locked -p hidl-syntax --test corpus
cargo test --locked -p hidl-conformance
cargo run --locked -p hidl-conformance -- --available
cargo run --locked -p hidl-conformance -- --raw
cargo run --locked -p hidl-conformance -- --require-all
```

The first command includes the separate [recovery appendix](../../spec/v1/recovery.md),
with 19 additional inputs, 22 diagnostics and 52 surviving declarations.
The second tests the harness, including both checkout line endings and
rejection of incorrect observations. The third runs every row to its
current limit and prints tab-separated results. A missing fixture, changed
input, unexpected diagnostic, changed stage, invalid MIR or round-trip
mismatch fails the run. The fourth prints all VM observations, instruction
counts, fault traces and logs. The final command is the default strict gate.
It returns 2 while any requirement is outstanding. The
[native workflow](../../../.github/workflows/hidl-runtime.yml) runs the
workspace tests and prints the available-stage report. Require strict
success on each tier once its adapters and dependencies are present.

## Fixtures and revision control

The [21 section files](../../../rust/tests/conformance/sections) cover the
20 named language subsections and the diagnostic contract exactly once.
Grammar, review notes and indexes support those sections. The first row
names the document and heading. Read the remaining rows as UTF-8 TSV with
one header and no escaping. Each source is a complete program.

| Field | Meaning |
| --- | --- |
| id, source | A unique case. `@` loads the [original](../../spec/v1/examples) by id, including its [manifest](../../spec/v1/cases.tsv) context and expectations. Other sources are standalone loose scripts. |
| phase, code, anchor | Required outcome and stage. Anchors select exact UTF-8 byte ranges in the raw source. A repeated token uses `token@byteOffset`. P001 and P002 insert at the anchor start. A warning permits compilation and execution. |
| floor | Stage at the pinned WP-1.6 baseline. The runner requires at least this coverage and explicitly checks each advancement. Resolver success here covers lexical names and standalone imports, with later constructs deferred. |
| needs | Original dependencies. Use the current report for outstanding owners and gaps. |
| observations | Ordered facts separated by vertical bars. For values use `selector=type:value`. Sequences preserve order. `@numeric` expands all typed rows for the id. Trap metadata includes the entry and relevant operand, type, bound or limit data. Diagnostic metadata records suggestions, related locations and recovery requirements. |

The [89 SHA-256 entries](../../../rust/tests/conformance/baseline.sha256)
cover all 52 originals, 14 draft and corpus files, 21 sections and two
support files. Hash UTF-8 with CRLF converted to LF and retain every other
byte, including the final newline. The runner never rewrites this file.
Review changes to inputs and their digests together. Keep original examples
and expectations intact when extending coverage. Add a separate case for a
smaller supported program. Rerun the structural checker and both corpora.

The [deferred list](../../../rust/tests/conformance/support/deferred.tsv)
pins the unresolved names in source order or the first unsupported MIR
operation for each blocked row. These are regression checks on current
limitations. None satisfies a requested diagnostic. For example, T009
requires a checker diagnostic even if lowering already rejects the literal.
Keep this file as a historical baseline. The runner asserts all changed
rows explicitly. WP-2.6 discharges the pipeline row through typed list
operations, inference and a checked observation of both captions.

## Local stage results and owner clarification

On 20 December 2026 the owner authorized unlocking dependent work when
all VM-owned cases and the local Fighter2D comparison pass. This
clarifies sequencing for the dependency cycle. The strict suite, remote
CI, context review and final specification approval stay open.

All 76 programs, including the 52 unmodified examples and 24 additional
cases, run through the scanner and parser to EOF with both trivia settings.
Of the 68 with clean syntax, the runaway loop and denied clock stop
during staging. The remaining 66 reach the regular module resolver.

| Last stage | Count | Result |
| --- | ---: | --- |
| Scanner | 3 | Expected lexical errors |
| Parser | 14 | Five expected parse errors and nine missing environments or names |
| Package lookup | 1 | Imports linked. Checked member references and enum cases remain pending. |
| Resolver | 11 | Five expected diagnostics including visibility R002 and six pending lowering cases |
| Compile time | 2 | C002 after 1,024 VM steps at while with spin in the trace, C001 at clock() with zero effects |
| Suspension | 1 | Original later() returned (1, offline) after 40 ticks and two ordered effects. General handlers and durable replay remain open. |
| Build | 1 | Static option discovery and checked namespace exclusions on iOS and Linux |
| Struct checker | 2 | Compiler rejection with exact T003 suggestion and T008 width and sites |
| Type checker | 4 | T004, T005 and both T009 cases match at the specified spans |
| Verified MIR | 2 | W001 and T001 await WP-6.6 |
| VM | 35 | 27 value cases and eight trap cases passed in all three profiles |

The [current stage report](../../../rust/tests/conformance/results/stages-vectors-windows-x64.tsv)
identifies every case's owner and first observed blocker. Twenty-one diagnostics
plus the manifest case and 35 VM cases completed. All 19 remaining rows appear as pending.
The strict command returns 2. No JIT or AOT case has run.
Compared with the [struct report](../../../rust/tests/conformance/results/stages-shapes-windows-x64.tsv),
integer_range, fraction_int, units, unit_mix and bad_motion now complete.
The struct follow-up checks both diagnostics through compile_resolved.
The local WP-1.5 data-record suite and WP-2.4 host macro checks have
passed separately. The [effects adapter](../../../rust/tests/conformance/src/effects.rs)
installs real VM-local callbacks and separately verifies the runtime clock grant.
The frozen third candidate passed the [local WP-2.5 comparison](../runtime/fighter.md#accepted-run).
This unlocks local dependent work. Later builds need their own performance evidence.

The [adapter](../../../rust/tests/conformance/src/vm.rs) emits verified
MIR, creates a fresh VM for each profile, runs dependency-ordered
initializers and applies ordered global reads and calls. It inspects
actual pauses, frame and heap state, Dev tick transitions and Release
return values and log lines. It compares each observation with
`Plan::check` before completing the row. The
[raw results](../../../rust/tests/conformance/results/vm-layers-windows-x64.tsv)
include 105 executions, with float bits preserved. The original 22 cases
account for 66 executions. List bounds, guarded casts, records, numbers,
paths, map order and object order add 21. The [type checker](types.md)
adds three runs of the eight-unit tuple. WP-2.6 adds three pipeline runs
at 126 steps apiece. [Staging](comptime.md) adds arithmetic and legacy_path
with 16 and six steps respectively per profile. All 99 prior observations
match the [staging report](../../../rust/tests/conformance/results/vm-stage-windows-x64.tsv).
The [build fixture](build.md) supplies the declared trace_level slot,
two Arena namespaces and hidl_std version 1.0.0. Both target settings
check the emitted symbols and run the original staged entry. The three
recorded profiles use the Linux configuration. Each returns 6 in 13 steps.
An additional Debug check runs the iOS configuration on the same local VM.
The cast case passes text to
read as specified. This runtime boundary uses a dynamic guard and
does not establish full strict-mode checking.

The [layering follow-up](shapes.md) adds three settings executions with
contrast 3 and owner dev. All 102 earlier observations are unchanged.
The compiler also prints and reparses the 37 verified programs including
both target variants of staged where applicable.
The [standalone library](../../../rust/tests/conformance/support/library.hor)
provides the private and public import cases. The original legacy_path
still imports the full arithmetic example. The [VM guide](../runtime/vm.md)
and [Fighter2D record](../runtime/fighter.md) cover the local WP-2.5 gate.

## Remaining environments and dependencies

Use the [fixture environments](../../spec/v1/README.md#fixture-environments)
and the per-row requirements. These local input choices make otherwise
unspecified results reproducible.

- Pair layout and panel under the welcome localization namespace. Supply
  North and South as runtime rows, enable debug, disable hover and use a
  764 px window. Also check omission of the hint with debug disabled.
  Check singular and plural English messages with counts 1 and 3.
- For migration use a revision 2 title of dash. For references set the
  release-tag startup to 6fr and supply a matching preview. Give strict
  motion checks the P and K alphabet. Ensure the invalid zero in 0P is
  identified within the literal.
- For effects resume after 40 ticks and fail the fetch. Grant the clock
  only to runtime. Limit staged spin to 1024 steps. Run the project with
  trace off for iOS and Linux and with JIT capability both absent and
  present. Compare macro generation before and after first demand.

The outstanding rows are grouped by primary owner below. See each
report row for additional dependencies. An intermediate unresolved name
or lowering limit cannot satisfy a later expected diagnostic.

| Owner | Outstanding cases |
| --- | --- |
| WP-1.5 structs | moves requires enum cases and theme requires visual builtins |
| WP-1.8 packages | imports links its names and awaits enum cases and F10 |
| WP-2.4 bindings | await needs general handlers and WP-5.1 replay |
| WP-4.1 host | layout |
| WP-6.5 nominal declarations | panel, match, behavior, types, missing_case |
| WP-6.6 typing modes | nullable, unchecked, untyped, null_read |
| WP-6.7 metaprogramming | macros |
| F5, F10, F19 | locales, references, bad_ref, versioned |

The six original VM-ready fault cases and two additional fault cases
check I4 at the VM boundary. [Trap sessions](../runtime/traps.md) exercise
debugger actions and host panic handling separately. Full conformance requires
additional packages including WP-4.1 and WP-6.7.
