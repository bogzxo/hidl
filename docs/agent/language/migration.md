# Migrating legacy source · WP-1.7

Use [the Rust service](../../../rust/crates/hidl-services/src/lib.rs) on
legacy (C#-era) input. C8 exposes `migrate(old_src) -> (String, Vec<Note>)`. The
[CLI](../../../rust/crates/hidl-cli/src/main.rs) accepts one path. Run
`cargo run --locked -p hidl-cli -- migrate path/to/source.hor` from the
Rust workspace. It writes HIDL v1 text to stdout and notes to stderr. On
blocking errors the CLI exits unsuccessfully with no source on stdout.
The library retains its candidate text for editor diagnostics. Neither
interface changes the source file or invokes a host.

## What changes

- C1 tokens distinguish comments, quoted text and legacy templates. Convert
  documented fields to triple-slash comments, templates to interpolation,
  loop bindings to the current form and missing final terminators to semicolons.
  Nested legacy templates and conditional preprocessor branches need review.
- C2 binding identities distinguish reassignment from shadowing. Only a
  reassigned binding becomes mutable. Untyped object literals use explicit
  construction. Named type annotations supply a construction context.
  The legacy types number and any map to float and dynamic.
- Legacy numbers used single precision. A decimal in a legacy document is read
  at f32 precision, then widened exactly. When the original spelling would
  give a different f64 value, the converter emits a round-tripping spelling.
  For example, 0.6 becomes 0.6000000238418579. Ordinary HIDL compilation and
  inference stay unchanged. Whole literals are int, decimal literals are
  float, and explicit f32 remains available. Arithmetic, overflow, division,
  precision at host boundaries and null defaults require review.
- The [layout pass](../../../rust/crates/hidl-services/src/layout.rs) groups
  children by declared parent. It preserves sibling order, converts layout
  vectors to tuples, converts exactly byte-representable colors and lifts
  localization paths out of strings. Multiple roots receive an anonymous
  panel and a review note. Validate stacking and traversal order. Design
  and hidden-layer calls still require the compositor. Dynamic parent graphs
  fall back to an imperative script with a review note.
- Other define flags remain metadata comments. Supply actual host declarations,
  imports and project settings separately. A Change records an edit, a Review
  identifies semantics to verify, and an Error blocks publication. Line zero
  addresses the whole file. This tool targets legacy source. Do not use it
  as a formatter on arbitrary current code.

## R9 audit, 20 December 2026

R9 remains open. The [per-file evidence](../../../rust/tests/conformance/results/migration-windows-x64.tsv)
lists every input path, exact source and output SHA-256, achieved stage,
unresolved names or compared globals, and a digest of observed values when
available. Input selection used tracked and non-ignored untracked .hor files
in Hex and Fighter2D. All sources, converted files, notes and C# reference
outputs were isolated on C. Neither application was built or launched.

| Source | Converted and parsed | Compiled and evaluated | Matched C# | Blocked at resolution |
| --- | ---: | ---: | ---: | ---: |
| Hex | 74 | 16 | 16 | 58 |
| Fighter2D | 43 | 12 | 12 | 31 |

All 117 output files passed a second migration without source changes or
blocking diagnostics. Every file has notes. Of the 89 unresolved inputs,
59 are converted component trees, 26 require vec alone, two require dusk,
one requires math and one requires len and typeof. No simulated host bindings
or fallback values count toward execution. Component semantics, the four
host scripts, vector support and the rest of R9 still require verification.

## WP-2.6 vector follow-up

The [separate comparison](../../../rust/tests/conformance/results/migration-vectors-windows-x64.tsv)
pins the same 117 input hashes. All 28 original matches retained their exact
bytes. A separate C-drive copy of the observer used the same DLL and added
only vector encoding for 26 newly evaluable inputs. The marker is ASCII v,
then a one-byte lane count and X, Y, Z, W as applicable in little-endian
IEEE binary32. The first run matched 53 of 54. Cammy's hitboxes differed at
byte 1212, the sign of zero in `vec(0.3125, -0)`. The original mismatched
value digest was `5163c08657cbd1f30169892e33fc9e931e448633dd3e379cc4bd30bdc56a2139`.
Migration now writes a negative float zero for that lane. Only Cammy's
converted hash changed. All 54 matched, 27 per project. The dummy behavior
compiled but needs a simulation host. Another 62 files still have resolver
diagnostics, including component trees, dusk references and a text reference.

Run the analysis example on the fresh output with `--vectors` for the
new manifest. The default input remains the historical snapshot. Initial
checks rejected Cammy against the old hash and the newly resolved moves
against the old stage. Each input now uses its own hash and the updated
resolution expectations. Both untimed passes reported 55 clean files,
793 diagnostics and 936 positions, with every edit restored.

## Repeating the audit

Run the [audit driver](../../../rust/tests/conformance/examples/migrate.rs)
using `cargo run --locked -p hidl-conformance --example migrate -- INPUT NEW_OUTPUT [REFERENCE]`.
Supply isolated source copies and a fresh output path. Each conversion
writes its candidate, notes and report row. A second conversion checks
idempotence. Resolution, bytecode emission and VM initialization are separate
steps. The data-only observer requires complete named globals. A missing
reference leaves an evaluated row. Different bytes produce a different row.
Inspect the stage column even when the audit command completes successfully.

For the local reference, a temporary .NET 11 console host loaded the pinned
[C# reference assembly](../runtime/fighter.md) and ran the original legacy
source once per data file in a fresh HIDLRuntime. It read each declared global
from UserScope in the order recorded by the driver's .names file. No
application, filesystem include or stubbed host was needed. Reference
files follow the source-relative path with a .bin extension.

Names and text use little-endian u64 UTF-8 byte counts and the bytes. Values
use one-byte ASCII tags. Null uses 0, bool uses t or f, text uses s, number
uses n followed by little-endian f64 bits. Exact integer and f32 widening
allows numeric comparison across representations. Lists use square brackets
around encoded elements. Objects use braces and a k tag before each key and
value pair in iteration order. The actual bytes are compared before recording
the digest. This covers complete data contents and order, excluding runtime
reference identity. Initial comparisons found five decimal precision
differences. All five matched after preserving legacy f32 values.

Run `cargo test --locked -p hidl-services -p hidl-cli --test migration` for
conversion, note routing and recovery. Miri can run the services tests
without launching subprocesses.

Local Windows x64 checks on 20 December 2026 passed 156 workspace tests
in each native profile, seven C8 migration tests under nightly Miri and
two CLI migration tests on the native host. Direct CLI runs reproduced
all 117 candidates and all 335 notes. Release and debug builds of the
audit driver emitted identical reports using the same Debug VM profile.
A mixed batch reported invalid UTF-8 and malformed syntax as blocked,
then evaluated a valid module. The full source, output and reference
hashes were rechecked against the isolated snapshot.

Formatting, all-target checks, all-feature Clippy, rustdoc, Wasm checks,
the release Wasm runtime build, five collector tests and the spec structure
check passed. Both native builds repeated the 87 VM observations. Strict
conformance still exited with code 2 and 35 pending cases. Remote CI,
formal review and final language approval are open.
