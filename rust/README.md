# HIDL v2 Rust workspace

The [independent gameplay host](../hosts/fighter2d-v2/README.md) meets
the R1 scripted DAP check on a running Fighter2D.Game build. Its two
CPU sessions each match 120 baseline ticks. This is a .NET process bridge.
Full desktop execution and WP-4.1 Rust engine coverage remain open.

WP-3.5 adds [system capabilities](../docs/agent/runtime/sys.md).
All nine operations across eight modules are opt-in C3 effects.
Four system tests passed natively and under Miri for denial, recording, playback, failures,
shadowing and installation. Both documentation examples, targeted Clippy
and the 13 stage, vector and conformance regression tests passed locally.
The test providers use memory only. Durable replay belongs to WP-5.1.

The [WP-2.6 follow-up](../docs/agent/language/migration.md#wp-26-vector-follow-up)
matched all 54 observable data files byte for byte. The
[latest stages](tests/conformance/results/stages-vectors-windows-x64.tsv)
show 57 complete and 19 pending, strict exit 2. All 105
[VM observations](tests/conformance/results/vm-layers-windows-x64.tsv)
were unchanged. Targeted Windows tests, Clippy and both untimed analysis
passes succeeded. R9 still needs host and layout work.

WP-2.9 adds [typed project builds](../docs/agent/language/build.md).
The [stage report](tests/conformance/results/stages-build-windows-x64.tsv)
has 52 complete and 24 pending rows with strict exit 2. The
[VM report](tests/conformance/results/vm-build-windows-x64.tsv)
contains 102 observations including the original staged entry point.
Both local Windows x64 configurations passed 233 tests each. Four
configuration tests passed under Miri. Formatting, Clippy, docs, Wasm,
standalone features, spec structure and untimed analysis passed. The CLI
outputs verified MIR. Native emission, CI and final review remain open.

WP-2.8 adds [VM-backed staging](../docs/agent/language/comptime.md).
The [stage report](tests/conformance/results/stages-stage-windows-x64.tsv)
now has 50 complete and 26 pending rows. The original runaway loop reports
C002 at while with spin in its trace after 1,024 steps. All 93 prior
observations and six new arithmetic and import runs are in the
[VM report](tests/conformance/results/vm-stage-windows-x64.tsv).
On Windows x64, 227 tests passed per native configuration and eight
staging tests passed under Miri. Formatting, Clippy, docs, Wasm, standalone
runtime checks, spec structure and untimed analysis passed. Strict exit 2,
physical ARM checks, CI and final review remain open.

WP-3.3 adds the [forward debugger and DAP](../docs/agent/runtime/dap.md)
and `hidl debug`. The local Windows x64 checks passed 217 tests each in
Debug and Release, including six bounded end-to-end DAP sessions. Miri
passed the two instruction and nine trap tests. Formatting, Clippy, docs,
Wasm and standalone feature checks, the untimed analysis sweep, the spec
structure check and the WP-2.6 reports passed with strict exit 2 for the
29 remaining rows. The Turtle fixture body matches all 323 characters
of the isolated WP-2.5 source after newline normalization. The live
Fighter2D host session required by R1 remains open. Q3 uses local DAP
framing and serde_json pending review. Reverse execution awaits WP-5.4.

WP-3.1 adds [CLI basics](../docs/agent/language/cli.md). Use
`cargo run --locked -p hidl-cli -- --help` for syntax. The
[integration fixtures](crates/hidl-cli/tests/fixtures) exercise static
project entry resolution, a linked dependency, standalone imports,
arguments, test isolation, diagnostics, migration and formatting.
The provisional test convention is a top-level zero-argument boolean
function named with a `test_` prefix. Each test gets a fresh VM sharing
only immutable bytecode. Run `cargo test --locked -p hidl-cli` and
repeat with `--release`.

On 20 December 2026 both local Windows x64 configurations passed 207
workspace tests, including 11 C9 checks. Clippy, formatting, documentation,
Wasm checks and runtime library build, feature checks, the untimed analysis
sweep and spec structure checks passed. The 93 VM and 76 stage rows matched
the WP-2.6 reports. Strict mode stayed at exit 2. The CLI ran the pipeline,
units, paths and records scripts. At this checkpoint numeric constants in
arithmetic and legacy_path still await WP-2.8. CI and review remain open.

WP-2.6 adds [pure core exports](../docs/agent/runtime/core.md) and
typed list pipelines. The [stage report](tests/conformance/results/stages-core-windows-x64.tsv)
has 47 complete and 29 pending rows. The [VM report](tests/conformance/results/vm-core-windows-x64.tsv)
contains all 90 prior observations unchanged plus the three executions
of the original pipeline. This build has no new timing evidence.

Local WP-2.6 checks passed 200 tests each in native Debug and Release
including the compiled context example and the release 250,000-case
syntax sweep. Miri passed all eight core integration tests. Formatting,
Clippy, rustdoc, all-target checks, standalone runtime feature checks,
Wasm checking and the release runtime library passed. Both native builds
matched the 93 VM and 76 stage rows, with strict exit 2. The untimed
117-file analysis restored every edit. CI and owner review remain open.

On 20 December 2026 the [vector example](crates/hidl-std/examples/vectors.rs)
executed 50 exact floating-point checks and three seeded integer checks
on Windows x64, in Miri 0.1.0 (1e69bab43c) targeting Windows AArch64,
and in Node v26.12.1 using release Wasm. All matched. The AArch64 run
interpreted target MIR on x64 with an offline Windows ARM sysroot built
from the installed nightly sources. A Linux ARM sysroot attempt lacked
the offline addr2line package. Native AArch64 code generation and
hardware execution remain unverified. These results establish neither
cross-platform rollback nor complete conformance.

```sh
cargo test --locked -p hidl-std
cargo test --locked -p hidl-std --release
cargo +nightly miri run --locked -p hidl-std --example vectors --target aarch64-pc-windows-msvc
cargo build --locked -p hidl-std --release --example vectors --target wasm32-unknown-unknown
node -e "const m=new WebAssembly.Instance(new WebAssembly.Module(require('fs').readFileSync(process.argv[1])),{});process.exitCode=m.exports.main(0,0)" "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/examples/vectors.wasm"
```

WP-3.2 adds [trap sessions](../docs/agent/runtime/traps.md), including
frame inspection, checked patch-and-resume, abandonment and V007 host
panic handling. Run `cargo test --locked -p hidl-debug` for the fault suite.

The WP-3.2 Windows x64 checks on 20 December 2026 passed 189 tests in
each native configuration. The nine debugger cases exercise registered
engine and effect exports, including caught host panics. Miri passed
those nine and the 14 VM regressions with bindings enabled. The host can
discard a pending Dev entry before the tick ends. Session actions wait
for the pause. The release syntax sweep used 250,000 cases. Both builds
matched the 90 frozen VM results and 76 stage rows. Strict mode exited
2 for 30 pending cases. Native checks, formatting, Clippy, rustdoc, Wasm
checking, a release Wasm library build and the standalone support checks
passed locally. The speed results below apply to the pre-WP-3.2 build.

WP-6.1 adds [type checking and guards](../docs/agent/language/types.md).
The [WP-6.1 report](tests/conformance/results/stages-types-windows-x64.tsv)
has 46 completed cases, including 90 VM observations across 30 programs.
The remaining 30 cases keep strict conformance open. See the
[Fighter2D record](../docs/agent/runtime/fighter.md) for the separate
WP-2.5 performance gate.

On 20 December 2026 the Windows x64 WP-6.1 build passed 179 tests in
each native configuration. Each of the ten type tests also completed
under Miri across separate invocations. The first invocation was stopped
after five successes for a reserved measurement window. The remaining
five passed on resumption. Miri also passed 14 VM and four emitter tests.
Formatting, checks, Clippy with all features, rustdoc, the release
250,000-case fuzz configuration, wasm32 checking, the release Wasm library,
five interpreter-free collector tests and the spec structure check passed.
Full conformance, CI, formal review and final language approval remain open.

The workspace contains C1 [syntax](crates/hidl-syntax/src/lib.rs) for WP-1.2,
C2 [resolution](crates/hidl-compiler/src/lib.rs) for WP-1.4 and
[MIR](crates/hidl-compiler/src/mir/mod.rs) for WP-2.2, and C3
[storage](crates/hidl-runtime/src/lib.rs) for WP-2.1. WP-2.5 adds the C2
[emitter](crates/hidl-compiler/src/bytecode.rs) and C3
[VM](crates/hidl-runtime/src/vm/mod.rs). The WP-1.6
[conformance suite](tests/conformance) consumes the compiler and syntax
APIs and uses software SHA-256 to pin fixture inputs. Each HIDL crate
forbids unsafe code. C2 uses the pure Rust cranelift-entity and smallvec
crates. C1 and the interpreter-free C3 support build use only the
standard library. The default C3 build also consumes C2 types. C7
[binding macros](crates/hidl-bind/src/lib.rs) use syn, quote and proc-macro2
at build time. No engine,
C# implementation or native library is required.

See the [agent guide](../docs/agent/runtime/values-and-heap.md) for checked
Rust examples. Run from this directory with stable Rust and a nightly that
provides Miri.

```sh
cargo fmt --all --check
cargo check --workspace --locked --all-targets
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo check --workspace --locked --target wasm32-unknown-unknown
cargo doc --workspace --locked --no-deps
cargo test --workspace --locked
cargo test --workspace --locked --release
cargo test --locked -p hidl-runtime --test types
cargo +nightly miri test --locked -p hidl-runtime --test types --test vm
cargo run --locked -p hidl-conformance -- --available
cargo run --locked -p hidl-conformance -- --raw
cargo check --locked -p hidl-runtime --no-default-features --features aot
rustup toolchain install nightly --profile minimal --component miri,rust-src
cargo +nightly miri setup
cargo +nightly miri test -p hidl-runtime --locked
cargo +nightly miri test -p hidl-syntax --locked --test syntax --test fuzz --test goldens
cargo +nightly miri test -p hidl-compiler --locked --tests
cargo bench --locked -p hidl-syntax --bench edits
cargo bench --locked --bench vectors
```

The [workflow](../.github/workflows/hidl-runtime.yml) checks native targets
on Windows, Linux and macOS, plus wasm32 compilation and Miri on Linux.
Miri exercises the runtime, resolver, MIR and selected syntax test binaries with reduced
input counts. Native tests read both fixture suites from disk.
The Rust API examples run as doctests.
Benchmarks are manual because timings depend on the host.

## Syntax checks

The [parser guide](../docs/agent/language/syntax.md) describes the API,
incremental lexing and implementation limits. The [corpus tests](crates/hidl-syntax/tests/corpus.rs)
check the 52 baseline files and 19 supplemental inputs in compact and
trivia-preserving modes. Later type and execution errors are valid syntax.
The [fuzz tests](crates/hidl-syntax/tests/fuzz.rs) exercise malformed UTF-8,
grammar fragments, deep nesting and 4,000 edits compared with fresh scans
and parses. Set `HIDL_FUZZ_CASES` to increase the default 10,000 generated
fragment and arbitrary-byte pairs. Full specification sign-off remains open.

## Formatter checks

The [WP-1.3 formatter](../docs/agent/language/format.md) has a
[full corpus test](crates/hidl-syntax/tests/format.rs). It checks 52
original programs, 19 recovery inputs, 24 additional conformance inputs
and the support library. The 95 UTF-8 files are stable in both trivia
modes. Invalid grammar is preserved, and the malformed UTF-8 file is
rejected. Valid inputs also reparse with equivalent trees and unchanged
comments and documentation. The extra retained source costs one shared
UTF-8 copy per parsed tree.

## Resolver checks

The [resolver guide](../docs/agent/language/resolution.md) covers file graph
ordering, lexical slots, captures, diagnostics and deferred work. Run
`cargo test --locked -p hidl-compiler` for [slot and diagnostic goldens](crates/hidl-compiler/tests/resolution.rs),
[module tests](crates/hidl-compiler/tests/modules.rs) and recovery checks.
The owner authorized local exit tests to gate dependent work on 20 December
2026. Remote CI, context review and final language approval remain pending.

## Local exit record · 20 December 2026

Windows x64, stable Rust 1.100.1. WP-1.2 passed its local gates before
WP-1.4 started. The combined workspace then passed 51 tests in each of
debug and release (19 syntax, 15 resolution, 17 runtime, including doctests).
Formatting, native all-target checks, Clippy and rustdoc with warnings
denied, and wasm32-unknown-unknown compilation passed. The release run used
250,000 generated source and arbitrary byte pairs. All 52 original and 19
supplemental fixtures ran in both trivia modes. The specification checker
reported 105 reachable productions, 22 supplemental errors and 52 required
surviving declarations. Local nightly Miri passed the 15 selected syntax
tests and all 13 resolver integration tests with reduced stress sizes.
The runtime's 17 Miri checks passed separately during WP-2.1.

The [editor measurements](../docs/agent/language/syntax.md#editor-measurements)
include full parse cost. Relexing remains incremental while parsing rebuilds
the AST. The resolver supports standalone file imports. Package visibility,
struct checking, typed member resolution, generated symbols and execution
remain outside WP-1.4. That local gate authorized WP-2.2 on the critical
path. WP-1.5 structs and WP-1.8 packages also depend on WP-1.4.

## Struct checks

WP-1.5 covers data record declaration and checking. See [the supported subset](../docs/agent/language/shapes.md)
and run `cargo test --locked --test shapes`. The [struct report](tests/conformance/results/stages-shapes-windows-x64.tsv)
had 35 cases pending. Two of those now match the precise struct diagnostics
and await acceptance. Existing fixtures and the historical reports remain
unchanged. Tables now execute through nominal list guards. Record conversion and shallow copies use checked MIR.

The earlier partial build on Windows x64 on 20 December 2026 passed 115 workspace
tests in each native build, including the structs example. Both builds
reproduced the 87 VM observations and the corresponding 76-row stage report.
The strict command still returned 2. The four compiler and five runtime
struct tests passed under nightly Miri. Formatting, Clippy, rustdoc,
all-target checks, Wasm checks, the release Wasm runtime build, the
interpreter-free support check and the spec structure checker passed.
These results leave remote CI and formal review open.

The expanded WP-1.5 data record suite passed locally on Windows x64 on
20 December 2026. The four checker and twelve VM tests cover the v2
adaptation of the Phase and Move examples, imported and dependent defaults,
fresh collections, typed table rows, alias writes across GC, dynamic
conversions and nominal identity across files. Each native build passed
123 tests. Both repeated all 87 VM observations and strict conformance
still exited 2. Nightly Miri passed the four compiler and twelve runtime
struct tests. Clippy with all features, rustdoc, the 250,000-case release
fuzz setting, Wasm workspace check and release runtime build, standalone
collector tests and grammar checks passed. This is a local sequencing
result. The [struct guide](../docs/agent/language/shapes.md) lists
unsupported combinations and later work.

## Binding macros

WP-2.4 depends on WP-2.1 alone. See the [host guide](../docs/agent/runtime/bindings.md)
and [boundary tests](crates/hidl-bind/tests/exports.rs). Run
`cargo test --locked -p hidl-bind` for routed calls, typed contracts and
compile-fail doctests. The host links C3 with the optional bindings feature.
This path can run without the compiler or VM. Capability policy,
a replay recorder and engine installation remain open.

WP-2.4 passed the local compile-fail gate on 20 December 2026. Missing,
conflicting and unknown routes produced the expected macro diagnostic.
An unsafe signature also failed. The three host integration tests and
two positive examples passed. Nightly Miri passed all three host tests.
The combined workspace passed 132 tests per native profile, all-feature
Clippy, rustdoc with warnings denied, formatting, native all-target and
Wasm checks, the release Wasm runtime build and the independent support
checks. Both builds reproduced the 87 VM observations and all 76 stage
rows. Strict conformance still returned 2 with 35 cases pending. The
workflow parsed locally. Remote CI, formal context review and final
language approval remain open. WP-1.8 is independent of WP-2.5.

## Package resolution

WP-1.8 adds [C2 package resolution](crates/hidl-compiler/src/packages.rs)
and [C9 static project loading](crates/hidl-cli/src/main.rs). See the
[package guide](../docs/agent/language/packages.md) for a runnable example,
diagnostic behavior and remaining type and build work. The [reserved
comparison](../docs/agent/runtime/fighter.md#reserved-window-with-contention--20-december-2026)
had substantial CPU contention. The later third candidate passed.

Windows x64 on 20 December 2026 passed 147 tests in each build, all
11 in-memory package tests under nightly Miri, Clippy with all features,
formatting, rustdoc, native all-target and Wasm checks, the release Wasm
runtime build and the independent collector tests. The 87 VM observations
and all 76 stage rows were unchanged in both builds. Strict mode returned
2 with 35 cases pending. The spec checker passed. Full conformance, remote
CI, context review and language sign-off remain open.

## Migration

WP-1.7 adds [C8 migration](crates/hidl-services/src/lib.rs) and the
`hidl migrate INPUT.hor` command. The [migration guide](../docs/agent/language/migration.md)
documents conversion rules, independent C# observations, the
[117-file report](tests/conformance/results/migration-windows-x64.tsv)
and how to reproduce the audit. R9 is open with 28 matched data files
and 89 blocked at name resolution.

## Editor analysis

WP-3.4 adds [C8 analysis](crates/hidl-services/src/analysis.rs), using
Salsa with macros and inventory enabled. See the
[analysis guide](../docs/agent/language/analysis.md) for checked edits,
provider registration, navigation, query invalidation and the separate
Hex latency harness. The local idle timing gate passed.

## MIR checks

See the [MIR guide](../docs/agent/language/mir.md) for the API, semantics,
text format and unsupported cases. Run
`cargo test --locked -p hidl-compiler --test mir --test mir_invalid`.
The [lowering tests](crates/hidl-compiler/tests/mir.rs) compare canonical
text with [four goldens](crates/hidl-compiler/tests/mir). The
[negative tests](crates/hidl-compiler/tests/mir_invalid.rs) inject definition,
dominance, branch, scope, effect, span and serialization defects.

WP-2.2 passed local exit checks on Windows x64 on 20 December 2026.
The workspace passed 68 tests in each of debug and release, including
15 MIR integration tests and two MIR doctests. Four canonical files round
tripped. The verifier rejected 34 seeded graph defects, and the reader
rejected 19 malformed text cases. Native stress runs used 20,000 text
mutations and 10,000 edited HIDL inputs per profile. All 15 MIR integration
tests passed under nightly Miri with reduced mutation counts. Formatting,
Clippy, rustdoc, all-target native checks, wasm32-unknown-unknown checking
and a release Wasm library build passed. These checks cover graph structure
and lowering. VM execution is covered below. Tier equivalence remains untested.

## WP-2.5 local checks · 20 December 2026

**Current status.** The [third candidate](../docs/agent/runtime/fighter.md#accepted-run)
passed the paired performance gate and all 90 VM checks before WP-3.2.
The [idle completion run](../docs/agent/language/analysis.md#accepted-idle-run)
passed WP-3.4. Earlier results below describe historical builds.

The owner authorized dependent work once all VM-owned cases and the
Fighter2D comparison pass locally. The [VM guide](../docs/agent/runtime/vm.md)
covers register allocation, embedding, suspension, limits and profile
behavior. The [conformance guide](../docs/agent/language/conformance.md)
records the pinned WP-1.6 inputs, current ownership and pending dependencies.

Before WP-6.1 all 29 VM cases passed on Windows x64 under Debug, Dev and Release.
The [87 observations](tests/conformance/results/vm-windows-x64.tsv)
include eight traps per profile. With twelve expected front-end
diagnostics, 41 of 76 cases completed. The
[35 outstanding cases](tests/conformance/results/stages-windows-x64.tsv)
keep the full gate open. The strict command
`cargo run --locked -p hidl-conformance -- --require-all` returned 2.
No draft, original example or fixture expectation changed.

All four [Fighter2D behaviors](../docs/agent/runtime/fighter.md) produced
identical button traces under deterministic inputs. The VM took
323–649 ns per tick by median, with C# time divided by VM time ranging
from 1.20 to 1.42 in the [first recorded run](tests/conformance/results/fighter-windows-x64.tsv).
The [post-review run](tests/conformance/results/fighter-recheck-windows-x64.tsv)
measured 312–667 ns per tick and ratios of 1.15 to 1.35. See the guide
for substitutions and limits of the comparison.

The workspace passed 92 Rust tests in both debug and release, zero ignored.
Release syntax fuzzing used 250,000 generated source and byte pairs. The
[execution stress tests](tests/conformance/tests/execution_fuzz.rs) compared
2,048 generated arithmetic programs with a wrapping Rust model. A separate
20,000-input run interleaved original and mutated programs. Of those,
2,876 compiled and reached the bounded VM. The others were rejected by
earlier stages and contribute no successful execution result. Formatting,
all-target native checks, warnings-denied Clippy and rustdoc, wasm32
checks, the dependency-free C3 support build, the structural checker and
workflow YAML validation passed. Local Miri passed the runtime, compiler
integration and selected syntax suites with reduced stress counts. After
the API correction, all four emitter tests, twelve VM tests and four C3
doctests passed under Miri again. Remote CI, context review and final
language approval remain pending.

### Architecture review

Compared against the 18 December Markdown plan with SHA-256
`5EBB8F25FD7BE4C3ACA6575A90BABCC65CB1BA88846F76328835C6886FFA62D5`.

- **Rule 5 and C2.** The initial compiler entry returned a Rust `Result`.
  The corrected [entry point](crates/hidl-compiler/src/bytecode.rs)
  returns `Program` directly. The separate `try_compile` keeps error
  propagation available. A rejected program retains its diagnostic,
  exposes no executable code and fails to load in every profile. The
  [embedding example](../docs/agent/runtime/vm.md#embedding) runs as a
  doctest. Debug sites are indexed by function and PC. WP-1.5 now
  supplies struct metadata. Optimized local-variable tracking remains open.
- **D1–D3, D9 and D12.** The engine-free Rust VM consumes register code
  emitted from the verified shared MIR. Native tiers, other hosts and
  their equivalence checks are outside this gate. Only the isolated
  measurement uses a C# reference. The comparison substitutes deterministic
  inputs on both sides as recorded in the benchmark guide.
- **Rules 1, 3 and 9.** The owner approved the parser baseline, local
  prerequisite checks and the narrower WP-2.5 sequencing decision.
  The draft is pinned for testing. These decisions leave the plan's
  full conformance, reviewed agent context, final specification and CI
  acceptance requirements in place. The strict report still exits 2.

## WP-2.3 collector

The [collector](crates/hidl-runtime/src/gc.rs) uses paged typed slabs
with stable live rows. It traces VM roots and typed host registrations
only when successful allocation counts reach the threshold at a tick
boundary. See the [host guide](../docs/agent/runtime/collection.md).

The [collection tests](crates/hidl-runtime/tests/collection.rs) include
a 50,000-node cycle, budget retries, stable addresses, discarded futures,
paused frames and suspended captures. Six-slab graphs use 16 seeds with
ten rounds of 80 vertices each. The independent reachability model checks
every row. Replaying from a checkpoint and in a fresh world reproduces
every sweep's bytes. Two VMs also compare output, GC statistics and heap
bytes over 2,048 ticks. Miri uses reduced stress counts.

The final collector build passed 101 tests in each native profile on
Windows x64. All 39 runtime Miri tests and doctests passed. The five
standalone collection tests also passed without the VM. Cargo
formatting, all-target checks, Clippy, rustdoc, the
wasm32 workspace check, release Wasm C3 build and interpreter-free
support check passed. Debug and release builds reproduced the original
87 observations and stage reports, including strict exit 2 for 35
outstanding cases. CI and formal review remain open.

The [optional comparison](../docs/agent/runtime/fighter.md#wp-23-collector-measurement)
now rebuilds from retained test inputs with an empty target/fighter.
All four output streams matched. Jumper's median speed varied across
runs, so consistent speed superiority is still open after adding GC.

## Storage contracts

- Each `Heap::with_limit(bytes)` creates one single-threaded world. A
  `Handle<T>` carries the logical 8-byte slot and generation plus a 4-byte
  host guard beside the tag. The table checks all three and the slab kind.
  Non-moving slabs reuse vacant rows. A slot retires after
  its final generation. Host guards never wrap.
- `Heap::validate` checks one value. `Heap::validate_graph` checks every
  reachable edge, including shared captures and suspended stacks. Use the
  latter when inspecting a whole host graph after explicit releases. It
  uses a temporary work list and one flag per table slot. A live root can
  contain a dangling reference. A bad edge traps even if the same slot has
  already been visited through a newer, valid reference.
- `Heap::snapshot()` clones the table, free chain, counters, intern pool
  and typed slabs. Edges stay handles. Cycles and aliasing require no graph
  traversal. `Heap::restore(&snapshot)` accepts only a checkpoint from that
  world. Restored slots keep their original guards. Future allocations use
  a new guard, so abandoned host references cannot alias replayed objects.
- `Snapshot::to_bytes()` encodes exact IEEE bits, UTF-8, table state, slab row
  order, insertion order, stack and capture contents, and allocation state
  in little endian. It excludes host guards, addresses, sharing of immutable
  text and vectors, spare capacity and padding. Use it for I2 comparisons on
  the same build and CPU family. Restore takes a typed in-memory checkpoint.
  Disk recordings and copy-on-write history belong to later work packages.
- The logical cap accounts for table slots (including reusable ones), live
  rows, populated entries, interned names and stored text/vec4 data. Ordinary
  text and vec4 payloads are conservatively charged per occurrence. The pool
  retains interned names until rewind or world destruction. Capacity slack,
  allocator metadata, host temporaries and checkpoints are outside the cap.
  The cap cannot recover from process-wide allocator exhaustion.
- A failed logical reservation leaves values, interned names, ordered keys,
  free slots, allocation count and used bytes unchanged. New keys and their
  first field or map entry are charged together. All fallible release
  accounting precedes removal from the slab.
- [WP-2.3 collection](../docs/agent/runtime/collection.md) traces registered
  host roots and VM state on due ticks. Snapshot version 3 includes the
  allocation interval, last sweep count, per-kind free chains and record identity.
  Closures store shared cells and coroutines store suspended data. WP-2.5 executes
  the supported subset. Maps currently cover text keys. Field lookup scans the
  ordered entries until later struct and cache work. The runtime preserves
  i64, f32 and f64 distinctly. See the [Q6 literal decision](../docs/spec/v2/evaluation.md#numeric-core-and-q6).

## Storage regression checks

[Boundary cases](crates/hidl-runtime/tests/boundaries.rs) derive sizes for
the current ABI, exercise six allocation kinds on fresh and recycled slots
and ten intern or store operations. Each must succeed exactly at the cap.
One byte below, two failures must leave identical snapshots and a retry
after making space must match a run without those failures.

[Mixed replay](crates/hidl-runtime/tests/mixed_replay.rs) checks all six
slabs against a model using insertion timestamps and raw float bits. Each
native run uses 16 seeds, 500 operations and three executions per seed.
Miri uses one 20-operation trace repeated three times and keeps the full
boundary matrix. Copied captures and frames from an abandoned timeline must
fail even if the complete replay bytes match. The existing branch and
generation checks already protect these lookups. These tests exercise that
contract independently of the new graph inspection API.

## Q2 vector decision

Store vec2 and vec3 inline. Store vec4 in an immutable shared `Rc<[f32; 4]>`.
This keeps every register at 16 bytes and avoids allocations for the common
2D and 3D updates. The all-inline enum occupies 24 bytes. The workspace
asserts the selected register size at compile time.

Local release measurements on a Ryzen 5 5600X, Windows x64, rustc 1.100.1.
Each cell reports median nanoseconds per register for update and clone/drop,
in that order, from one repeat of the final benchmark. The first three rows
use matching four-variant prototypes. The last row includes the complete
runtime tag set and clone/drop behavior.

| Layout | Bytes | Scalar-heavy | Mixed motion | vec4 only |
| --- | ---: | ---: | ---: | ---: |
| All inline | 24 | 2.25 / 3.73 | 6.08 / 3.69 | 1.04 / 3.98 |
| All shared | 16 | 3.66 / 6.00 | 32.36 / 11.18 | 35.87 / 4.44 |
| Hybrid | 16 | 2.63 / 4.16 | 7.91 / 7.42 | 36.81 / 4.39 |
| Runtime Value | 16 | 4.02 / 4.02 | 9.59 / 7.93 | 38.24 / 4.62 |

The benchmark uses 131,072 seeded registers over 24 steps, one warm-up and
seven timed samples. The scalar-heavy mix has 3% vec2, 1% vec3 and 1% vec4.
The motion mix has 25%, 40% and 5% respectively. Remaining registers are
f64. Each vector step mixes adjacent lanes and replaces the whole result.
Each shared result allocates. The copy phase clones and drops the register
buffer. Checksums must agree across layouts.

These are synthetic workloads. In two final runs, mixed hybrid updates took
7.48–7.91 ns versus 32.36–35.36 ns for all shared. A workload dominated by
changing vec4s pays a substantial allocation cost. Revisit that case with VM
profiles before changing the register width.
