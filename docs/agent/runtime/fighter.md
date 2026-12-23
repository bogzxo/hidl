# Fighter2D interpreter comparison · WP-2.5

**Local gate passed.** The [accepted run](#accepted-run) used the frozen
third candidate before WP-3.2. Earlier measurements remain historical.

Local Windows x64 run on 20 December 2026. Ryzen 5 5600X, rustc 1.100.1,
.NET SDK 11.0.100. These are elapsed times for standalone script calls.
No game, engine, frame simulation or rendering was run.

| Behavior | C# median ns/tick | VM median ns/tick | C# time / VM time |
| --- | ---: | ---: | ---: |
| Masher | 387.746 | 322.717 | 1.20× |
| Jumper | 630.365 | 519.109 | 1.21× |
| Turtle | 906.953 | 649.419 | 1.40× |
| Runner | 657.637 | 463.559 | 1.42× |

All 36 measured pairs favored the VM in this run. The
[raw rows](../../../rust/tests/conformance/results/fighter-windows-x64.tsv)
preserve the order within each pair. Each behavior had ten untimed warm-up
samples and nine measured samples per interpreter. Each sample used a
fresh runtime and 65,536 calls carrying the behavior's mutable state
across ticks. The same 4,096 prepared views repeated sixteen times.
The reference checked every sample against its first output. The VM
compared every output byte with the saved reference after each timer
stopped. All 2,359,296 measured VM ticks and all warm-up ticks matched.

After correcting the C2 compile signature, a fresh release build
[repeated the comparison](../../../rust/tests/conformance/results/fighter-recheck-windows-x64.tsv).
All output bytes matched again and the VM won all 36 paired timings.
The following medians retain the second run independently so that
run-to-run variation is visible.

| Behavior | C# median ns/tick | VM median ns/tick | C# time / VM time |
| --- | ---: | ---: | ---: |
| Masher | 361.990 | 311.954 | 1.16× |
| Jumper | 602.007 | 524.998 | 1.15× |
| Turtle | 902.940 | 666.838 | 1.35× |
| Runner | 634.035 | 482.521 | 1.31× |

## Workload and assumptions

The read-only source was Fighter2D's Assets/data/dummy_behaviours.hor,
with SHA-256 `B2C0999D811C2ADE46256ED4E0A97C63FE0CF1E1D8A101BE8D473AB5E06662D3`
in the original Windows checkout. To support both checkout line endings,
the harness checks SHA-256 `E9A46AD2C687F79E85A3868AD3FDA3ACE609E0A3F3188FC44C1B0E8C62D1EF83`
after normalizing CRLF to LF.
The [Rust driver](../../../rust/tests/conformance/examples/fighter.rs)
uses all four bodies and all three stateful press helpers. In an isolated
copy only, both interpreters consume the same two substitutions.

- Replace the unseeded pick of A, B, X or Y with the input `view.pick`.
  This supplies a deterministic button for every tick.
- Replace `math.abs(view.dx) > 0` with `view.dx != 0`. All dx inputs
  are finite integers exactly representable by both interpreters.

The reference uses the current C# HIDL interpreter source compiled in
Release for net11.0. It runs the behavior object, looks up its original
lambdas and calls `HIDLRuntime.Invoke` with a prebuilt argument array.
The Rust driver lifts each lambda body into a named function and changes
mutable let bindings to var. Helper signatures annotate the button, held
text and can_press bool. Behavior inputs and outputs are dynamic.
The VM uses the Release profile and stable Cargo release build with thin
LTO and one codegen unit. The interpreters use their own numeric types.
There are no hardcoded behavior implementations or predicted outputs.

For view index i the distance is 73i modulo 310. dx is zero every eleventh
index and alternates sign otherwise. The trace includes changing control,
reach, move, grounded, facing and recovery flags. The driver gives the
complete formulas. Both use prepared objects carrying the same fields
and a nested opponent object. Each timer includes invocation and encoding
the returned button or ordered pair. The VM additionally ends the tick
and originally explicitly released returned lists. The reference uses ordinary
.NET collection. Parsing, translation, compilation, view setup, IPC and
output comparison are outside both timers.

### WP-2.3 collector measurement

The current driver roots the 4,096 views outside timing. Returned lists
become garbage and automatic collections count inside timing. The
[initial GC build](../../../rust/tests/conformance/results/fighter-gc-initial-windows-x64.tsv)
lost all four median comparisons. The C# medians were also much lower
than in the earlier comparison. After adding a fast path for ticks below
the allocation threshold, pooling empty short-list buffers, moving return
values and separating bounded dispatch, the
[updated build](../../../rust/tests/conformance/results/fighter-gc-windows-x64.tsv)
won 35 of 36 paired samples. All output bytes matched in both runs.

| Behavior | Initial C# / VM ns | Updated C# / VM ns |
| --- | ---: | ---: |
| Masher | 211.708 / 274.832 | 371.780 / 278.082 |
| Jumper | 315.697 / 435.394 | 641.418 / 600.789 |
| Turtle | 434.894 / 524.846 | 985.599 / 602.405 |
| Runner | 360.789 / 414.172 | 646.683 / 412.907 |

Two further runs of the same fixed interval build showed a narrow Jumper
regression. The [clean harness run](../../../rust/tests/conformance/results/fighter-gc-repeat-windows-x64.tsv)
measured 522.032 / 547.346 ns and a
[third run](../../../rust/tests/conformance/results/fighter-gc-third-windows-x64.tsv)
measured 604.919 / 627.638 ns. Both runs matched all outputs and favored
the VM on Masher, Turtle and Runner. Jumper allocates short lists frequently.

The [adaptive interval](../../../rust/tests/conformance/results/fighter-gc-adaptive-windows-x64.tsv)
and its [repeat](../../../rust/tests/conformance/results/fighter-gc-adaptive-repeat-windows-x64.tsv)
put Jumper within 1% in both directions. Masher lost the first run by
about 2.5%. The final revision bounds reusable list buffers by the heap
cap and constructs list literals directly in the interpreter dispatch.

The [final run](../../../rust/tests/conformance/results/fighter-gc-final-windows-x64.tsv)
and [repeat](../../../rust/tests/conformance/results/fighter-gc-final-repeat-windows-x64.tsv)
matched all 4,718,592 timed outputs combined. Both include automatic GC.
The VM won 58 of 72 timed pairs. Jumper lost one median comparison and
won the other. A consistent four-behavior speed win remains unconfirmed.

| Behavior | Final C# / VM ns | Repeat C# / VM ns | Pairs favoring VM |
| --- | ---: | ---: | ---: |
| Masher | 378.273 / 285.976 | 354.417 / 291.281 | 14/18 |
| Jumper | 540.927 / 583.568 | 601.303 / 595.764 | 8/18 |
| Turtle | 821.770 / 597.031 | 836.787 / 602.876 | 18/18 |
| Runner | 523.685 / 408.636 | 604.716 / 421.587 | 18/18 |

The machine was shared and the reference times varied substantially.
Only compare the interpreters within each run. These measurements cannot
isolate the performance impact of the changes.

### WP-1.5 work in progress

The [struct build](../../../rust/tests/conformance/results/fighter-shapes-windows-x64.tsv)
and its [repeat](../../../rust/tests/conformance/results/fighter-shapes-repeat-windows-x64.tsv)
matched all 4,718,592 timed output bytes and won 21 and 25 of 36 paired
samples respectively. Both runs favored the VM on Turtle and Runner by
median time and the reference on Masher and Jumper. The original WP-2.5
local win has not reproduced across all four behaviors on this build.

| Behavior | First C# / VM ns | Repeat C# / VM ns |
| --- | ---: | ---: |
| Masher | 208.351 / 217.818 | 209.816 / 213.341 |
| Jumper | 358.444 / 456.557 | 426.712 / 459.447 |
| Turtle | 492.499 / 464.085 | 465.698 / 436.726 |
| Runner | 346.295 / 316.171 | 332.350 / 300.491 |

The byte alphabet assigns 1 through 9 respectively to none, towards,
away, jump, block, A, B, X and Y. Pairs use one nibble per button in
return order. SHA-256 digests of the four 65,536-byte reference traces
follow.

| Behavior | Output |
| --- | --- |
| Masher | `F77C86BDB895985F4E3710749F63BE38245AFABED6CCC3A498BE5609658DFB8F` |
| Jumper | `09BE13B879D69815C986C87234FDDC24680D923FEF6F2842AC30FDBCAB528217` |
| Turtle | `AA4C408D7C90B01EE398BB16C9A702C1696683E6E3321766EEE959EE69BBA336` |
| Runner | `2A3E984262825D93D23912561735A6363224E14959C1CA6700B24201A52716B2` |

## Repeating the local measurement

The [optional harness](../../../rust/tests/conformance/reference/compare.ps1)
requires Windows PowerShell, stable Rust, .NET 11 and the original sibling
Fighter2D checkout. It verifies the LF-normalized workload digest, builds
the reference from read-only includes, regenerates the deterministic
workload and checks all four output digests before paired timing.
Reference sources use a .txt suffix to stay outside SDK compile globs.
Generated files and paired.tsv remain under the ignored target/fighter.
The Rust workspace and CI have no .NET dependency. From rust run

```powershell
powershell -NoProfile -File tests/conformance/reference/compare.ps1
```

The coordinator waits for both child processes and permits one sample
at a time, alternating the starting interpreter in ABBA order.
The timers use Stopwatch and Instant. Early separate-process runs
showed substantial scheduler and JIT warm-up variation. The initial
paired implementation was slower for Jumper. Inline register operands,
local PC dispatch and empty short-list buffer reuse preceded the final
comparison. These single-machine numbers apply to this deterministic
workload. They do not measure the full game or random-number generation.

## Historical operation counts

WP-2.5 performance was reopened. No speed claim follows from
these counts. A coordinated quiet window was required for paired reruns.
The harness honors an external CARGO_TARGET_DIR for the Rust build.
Only the normal release binary can enter paired mode.

After generating the reference inputs, run
`cargo run --release --locked -p hidl-conformance --example fighter --features vm-stats`.
It checks every output for one trace of 65,536 ticks per behavior.
The instrumented build reports counts only and cannot supply timings.

| Behavior | Instructions | Frame pushes | Member reads | Key comparisons | List literals | Sweeps |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Masher | 1,051,957 | 98,449 | 130,475 | 336,469 | 0 | 1 |
| Jumper | 1,570,033 | 108,832 | 188,896 | 620,656 | 52,064 | 4 |
| Turtle | 2,354,544 | 138,576 | 273,664 | 1,076,400 | 0 | 1 |
| Runner | 1,742,149 | 110,401 | 190,063 | 415,546 | 0 | 1 |

The first collection includes the rooted input objects. Jumper reclaimed
49,161 rows. Its literal buffers provided 104,128 element slots in total,
counting each reuse. Literal construction now reserves the known length,
tracing reserves initial work space from the root count bounded by the
slot count, and capture-free calls skip a redundant second handle lookup.
The instruction, frame, field, list and sweep counts and output bytes
matched before and after. This does not establish elapsed-time benefit.

### Quiet-window candidate · 20 December 2026

Windows x64 MSVC, rustc and cargo 1.100.1, .NET SDK 11.0.100. The candidate
was built before adding C7 with `cargo build --locked --release -p hidl-conformance --example fighter`.
Set CARGO_PROFILE_RELEASE_LTO to thin and CARGO_PROFILE_RELEASE_CODEGEN_UNITS
to 1. Use the default features without vm-stats. This local record identifies
one exact build. Rebuilds on other hosts may have different executable hashes.

| Artifact | SHA-256 |
| --- | --- |
| release/examples/fighter.exe under CARGO_TARGET_DIR | `39C693AF1FFFBF589054D79203E2D99346A26B4B0E43C618755E70CD5FBAC64D` |
| target/fighter/bin/Release/net11.0/Reference.dll under rust | `5F0C0AF4932448C52F2002AAAFFF24672EDDE484CC101AFEC821345988C1ACC0` |
| Rust driver | `BA356AF838119A0FC8FE7CAC77EF324B810EFC148E00BDA7EBC0C3E33E1B5A59` |
| paired.ps1 | `7B8728DCFAE313B374D1DD92E43780A05C0C7C1671C54F0BB644DA4C20007F5C` |
| compare.ps1 | `9F8C62FF014378A759197B4AB186C2A0F912A7C8D7A60E7DDA8FDE94A0AE3670` |
| Cargo.lock at build | `A18AF6251E67EC3011AC7E6ECB92A069B8A9D7AD593850E4DCF6FA68E74B6801` |

Use compare.ps1 for a clean build. For an already prepared pair, verify
both binary hashes and the four reference traces, set CARGO_TARGET_DIR to
the preserved build directory and run `powershell -NoProfile -File tests/conformance/reference/paired.ps1`
from rust. The coordinator performs no rebuild. The .NET working directory,
trace files and paired.tsv stay under target/fighter regardless of the
Rust build directory.

### Reserved window with contention · 20 December 2026

The preserved candidate and reference above ran twice, from 14:36:06 to
14:36:14 and from 14:36:16 to 14:36:23 SAST. Both workers exited successfully.
Both runs passed every output assertion, all four pinned trace hashes before
and after each run, and the 72-row order check. Workload SHA-256 was
`494751D529F683BEC18A46E28F182A45443D873EA2D78993CE15DB07A8B8B2C7`.
The script orders both warm-ups and timed samples by global index modulo
four. C# starts at zero and three, VM starts at one and two.

| Behavior | [Run 1](../../../rust/tests/conformance/results/fighter-contended-1436-1.tsv) C# / VM median ns | [Run 2](../../../rust/tests/conformance/results/fighter-contended-1436-2.tsv) C# / VM median ns | VM wins out of 9 per run |
| --- | ---: | ---: | ---: |
| Masher | 370.462 / 310.371 | 326.579 / 276.672 | 9, 8 |
| Jumper | 596.898 / 597.656 | 627.034 / 602.876 | 5, 6 |
| Turtle | 866.479 / 675.542 | 936.128 / 673.019 | 9, 9 |
| Runner | 625.917 / 462.982 | 671.729 / 486.183 | 9, 9 |

System CPU samples over roughly one second before, between and after runs
were 100%, 100% and 88.15%. Process deltas included compilation, scanning,
Roslyn and a GPU test. A second preflight at 14:37:20 measured 51.32% CPU
over 3.32 seconds, so no further comparison ran. These records establish
output equality. This attempt left the WP-2.5 performance gate open.

### Preflight only · 20 December 2026, 15:24:30–15:27 SAST

The original candidate, reference, driver, paired script, workload and
four trace hashes matched before the reserved slot. Preflight required
less than 15% combined CPU over at least three seconds and no active
compiler, scan, graphics test or heavy background command. At 15:24:30
combined CPU was 35.00% over 3.388 seconds. T3 used 54.42% of one core.
At 15:25:23 combined CPU was 30.86% over 3.379 seconds. A background
Claude process used 112.37% of a core. Neither the paired comparison nor
the Hex editor latency measurement ran. The concurrent-load samples do
not supply a runtime result.

A separate tooling build ran from 15:25:32 to 15:26:05 SAST, after
the second preflight finished. It overlapped neither preflight and
there was no measured comparison during that build.

## Second candidate

On 20 December the [emitter](../../../rust/crates/hidl-compiler/src/bytecode.rs)
assigned dense site numbers to object member instructions. The
[VM](../../../rust/crates/hidl-runtime/src/vm/mod.rs) keeps one machine
word per site, initially zero. It validates the receiver handle and checks
that the current key at that position matches. On a miss it searches
in insertion order and remembers the successful position. A hint holds
no object, value or root. Returned values still undergo handle validation.
Maps retain their own lookup. Neither a hit nor a miss alters the step
count. Comparing the same key twice on a miss counts twice.

Branches with no register copies on either arm dispatch directly to the
selected PC. Other branches retain simultaneous copies. Boolean guards
copy the boolean payload on success, preserving the usual boundary fault
path. Integer pairs produce inline integer or boolean results directly.
Division and remainder errors still publish the faulting PC. The emitter
preserves one instruction per original operation or terminator. No input
name, behavior or source pattern selects these paths.

### Counts before and after

The instrumented command above ran both before and after the change.
All 262,144 output bytes matched at each pass. The instruction, frame,
register, read, branch, boolean guard, integer operation, list, buffer
capacity, sweep, survivor and reclaimed counts matched in both passes.

| Behavior | Key comparisons before | After | Hint hits | Direct branches / total | Boolean guards | Integer operations |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Masher | 336,469 | 130,494 | 130,472 | 189,783 / 189,783 | 128,922 | 62,414 |
| Jumper | 620,656 | 188,907 | 188,893 | 244,297 / 273,785 | 127,216 | 154,210 |
| Turtle | 1,076,400 | 273,695 | 273,659 | 341,824 / 526,864 | 170,224 | 190,496 |
| Runner | 415,546 | 190,078 | 190,059 | 265,590 / 355,542 | 97,087 | 185,884 |

These are structural changes. They establish no elapsed-time result.
The [tests](../../../rust/crates/hidl-runtime/tests/vm.rs) alternate
object layouts, change and remove fields, interleave a map, invalidate a
cached child and check both branch destinations at the exact step cutoff.

### Build and checks

Use a fresh external CARGO_TARGET_DIR. Keep the first candidate unchanged.
Set CARGO_PROFILE_RELEASE_LTO to thin, CARGO_PROFILE_RELEASE_CODEGEN_UNITS
to 1 and CARGO_BUILD_JOBS to 1. Use the same toolchain as the first build.
Run `cargo build --locked --release -p hidl-conformance --example fighter --bin hidl-conformance`.
The normal release build excludes vm-stats. Hashes identify these local
artifacts. The C# reference, Rust driver, scripts, workload and four
reference outputs retained their earlier hashes.

| Artifact | SHA-256 |
| --- | --- |
| release/examples/fighter.exe | `BDBD06C447DD5AB4101CCBC88A8AE0DF71D5AB3F2A0524FE8E40D14BF4EB15C5` |
| release/hidl-conformance.exe | `A66632CA91A14C207122502CFD77876F24A14D73E7E84BB36894CEC1C8101EEE` |
| Cargo.lock | `0EAE18730F5983AA88F2A7453B3A675981101C84E04548084EED50242520EF76` |
| crates/hidl-compiler/src/bytecode.rs | `12859BC5E02C2E1F4CD773F7272C537B2D37A8858064FF1E30568AD9D324BE39` |
| crates/hidl-runtime/src/vm/mod.rs | `59BD30BC23927336934923C2EF90488788280F03D67DD8BE3682453E838E6E99` |

The staged conformance executable reproduced all 87 VM observations.
Both native workspace builds passed 168 tests each, with 250,000 syntax
fuzz cases in release. The 87 VM observations and 76 stage outcomes
matched the fixtures in both builds. Strict conformance exited 2 with
41 complete and 35 pending. Formatting, all-target checks, all-feature
Clippy and rustdoc with warnings denied, wasm32 checks, release Wasm C3,
five support-only collector tests and the local spec checker passed.
Nightly Miri passed 14 VM tests with vm-stats and four bytecode tests.
Remote CI and review remain open.

### Reserved comparison procedure

Use isolated copies of the inputs under the external temporary directory
so that the C# worker writes only its own traces. Check all hashes before
and after each run. On this Windows host, GetLogicalProcessorInformationEx
reports six physical cores, each with two logical processors. Log per-CPU
and system utilization for five full one-second intervals and record
background process CPU deltas. Require both siblings below 10% throughout
and no competing build, test, scan or heavy job. Prefer system usage
below 15%. When only global load exceeds the threshold, label the result
core-isolated and retain system load separately.

Choose the physical core with the lowest sibling peak before measuring,
breaking ties by the other sibling peak then processor number. Pin only
the two new workers after their ready signals and before warm-up, both
to the same less busy logical processor. Keep it fixed across both runs.
Use the unchanged 76-round ABBA schedule, ten warm-ups and nine measured
pairs per behavior. Record worker exits, every row, system and per-core
load during each run and a fresh five-second check between runs and
after the second. Keep interrupted data and classify any interference
as inconclusive. Require exact traces, VM checks and a lower VM median
for every behavior in each of the two runs. Never pool runs or drop rows.

### Strict window, 20 December 2026, 15:47–15:51 SAST

The [CPU observations](../../../rust/tests/conformance/results/fighter-strict-1547-load.tsv)
cover three attempts. The first two started at 15:47:10 and 15:48:10,
with 32.82% and 28.85% global load respectively. No core qualified.
End-point CPU deltas grouped by program, as percentages of one logical
processor, were T3 Code 59.18/19.36, codex 22.69/19.67, mitcad-cli
13.19/12.89, git 9.20/7.69 and Hex 8.59/5.84. These deltas omit
processes that finished between snapshots. The coordinator separately
reported a workspace ripgrep around 15:47:27 and rustfmt at 15:48:09.858
from an atlas audit that ended by 15:48:30. Neither attempt launched
the comparison workers.

At 15:49:20 global load was 10.04%, with peaks of 4.74% on CPU 5 and
4.84% on sibling 4. Both new workers ran on CPU 5 from 15:49:25.344
to 15:49:31.245. They exited successfully with all four traces and
binary hashes intact. The [72 original rows](../../../rust/tests/conformance/results/fighter-strict-1549-1.tsv)
have SHA-256 `57C4AA9E2749C5EE63312DF0E32EA35523EE33159E6269798224D9E2BB14BED3`
with CRLF. Every pair favored the VM, but sibling 4 averaged 16.72%
while the workers ran. Postflight global load was 25.23% and the sibling
peaked at 26.86%. The strict controller stopped before set two.
**Inconclusive.** The separate analysis measurement did not run.

### Balanced protocol under persistent background load

This is a separate, predeclared experiment. Previous rows are never used
as samples in it. The [controller](../../../rust/tests/conformance/reference/controlled.ps1)
requires the pinned binaries and reference files above. The language
has no dependency on this Windows-only harness. The harness uses Windows
PowerShell, .NET and Python 3.10+ for the read-only Windows topology
query. The [scorer](../../../rust/tests/conformance/reference/paired_stats.rs)
uses the Rust standard library. From the Rust workspace, set `$out` to
an existing external evidence directory and `$first` and `$second` to
the respective build roots.

```powershell
$src = 'tests/conformance/reference/paired_stats.rs'
rustc --edition 2024 -D warnings --test -O $src -o "$out/scorer-tests.exe"
& "$out/scorer-tests.exe"
rustc --edition 2024 -D warnings -O $src -o "$out/paired-stats.exe"
$runner = 'tests/conformance/reference/controlled.ps1'
powershell -NoProfile -File $runner -Artifacts $out -FirstBuild $first -Candidate $second
```

The last command verifies metadata without starting workers. For a reserved
run append `-Measure -Begin $start -End $stop` with approved ISO timestamps
including time zone. Allow at least four minutes. The independent analysis
run needs a further minute and its own quiet preflight.

1. Sample all logical CPUs and the system over ten seconds. Minimize the
   larger of each physical core's two mean loads, breaking ties by smaller
   load then logical index. Pin both newly launched workers to the less
   busy logical processor after ready and before warm-up. Keep that CPU
   across all launches. Leave all existing processes alone.
2. Reject the whole attempt for known build, test or scan activity, mean
   system usage at least 60%, sibling usage at least 40%, or any background
   application's aggregate CPU time at least one logical processor's
   capacity. Apply these cutoffs at preflight, over each complete launch,
   and for ten seconds after the last launch. Apply the 40% limit to both
   siblings before and after. Keep incomplete data. Interference missed
   by process snapshots still makes the result inconclusive if known.
3. Use two separate sets of eight fresh worker pairs. Each launch runs
   the original 76 rounds in the same behavior order, ten warm-ups and
   nine measured pairs per behavior. Odd launches use the original ABBA
   order starting with C#. Even launches invert the starting tier in
   every round. Each worker checks 65,536 ticks per sample. Verify pinned
   inputs and all output hashes around each launch, both exit codes,
   every row's order and all 87 VM outcomes before and after the sets.
4. Keep the workers' original wall timers. Record cumulative process
   kernel plus user CPU time in 100 ns units immediately before sending
   go and immediately after reading the result line, before reading the
   next ready signal. For warm-ups the only response is ready. Exclude
   warm-ups from scoring. Process CPU includes response overhead and
   may include early next-sample setup before the coordinator wakes.
   Retain zero deltas from clock quantization. Reject missing or regressing
   counters and any tier total below 32 quanta of 15.625 ms per behavior
   and set. Compare only totals for the 72 measured samples per tier.
5. Within each behavior and set require a lower VM wall median, a median
   of the 72 paired VM/C# wall ratios below one, a one-sided 95th percentile
   bootstrap bound below one and a lower VM CPU total. Compute each even
   median as the mean of both central values. Bootstrap whole launches
   within each starting order, drawing four launches with replacement
   from each group of four. Enumerate all 65,536 equally weighted draws
   and take rank 62,260 of the resulting ratio medians, counting from one.
   No outlier filtering, retries within a set, pooling or rounded comparisons.

Keep `raw.tsv` with each first response, `controls.tsv` with all 2,432
normalized records, `cpu.tsv`, application summaries and the metadata log.
Run `paired-stats.exe <path-to-controls.tsv>` to reproduce the estimates.
Exit 0 means the numeric tests passed, 2 means a comparison failed and
1 means invalid input. The controller exits 3 on a load rejection.
Numeric results alone cannot establish the gate without the workload,
trace and contention checks.

### Balanced preflights, 20 December 2026, 16:08–16:14 SAST

Both [ten-second preflights](../../../rust/tests/conformance/results/fighter-balanced-1608-preflights.tsv)
rejected the attempt before any worker started. At 16:08:10 system
usage averaged 58.36%, CPU 9 averaged 39.16% and sibling 8 averaged
40.88%. The combined dotnet processes consumed 239.93% of a logical
CPU. At 16:09:20 system usage averaged 55.05%, CPU 8 averaged 37.30%
and sibling 9 averaged 41.04%. The combined cwm-roslyn-navigator
processes consumed 284.82% of a logical CPU. No timing or control
rows were produced. Both attempts retained their metadata and grouped
process reports. No process affinity was changed.

The Windows controller hash was
`049636CEE43D2E57403BAF2DB87BBF769E2562FA19E1DE1DBC000448C04FD3EC`.
The scorer source hash was
`C689B540041AD87ABAF3A2B5C6A6F8D866FF6CC7DB11F102C13AEE74605B3389`.
Four scorer tests and a synthetic 2,432-row controller rehearsal passed.
The synthetic worker adds two million CPU ticks on ready to check that
this wait stays outside the measured counter interval. Synthetic rows
are excluded from performance evidence.

## Third candidate

WP-6.1 changed the checked MIR and runtime. The first two staged binaries
remain intact. The separate third ThinLTO build uses the same release flags
and workload as the second. Both native builds and the staged runner match
[90 VM observations](../../../rust/tests/conformance/results/vm-types-windows-x64.tsv),
including the original 87 with identical step counts. The separate
`vm-stats` run matched the 262,144 reference bytes and reproduced all
four earlier counter records. This check contributes no latency samples.

| Windows x64 artifact | SHA-256 |
| --- | --- |
| Fighter worker | `9EBA755D2F6A380C0CB323DE5D420680300EB09F7457ECE7AB3BE4B915FE3C72` |
| Conformance runner | `CD656C7C30622797836A4E93DEC06442710A7DAEBFE140D959A4AAA4A92ABE2A` |
| VM observations | `56624D0AD8C1ACF6EA1B3BE276D7CD0B022A7CA2EECC311728FC6AFFE10E0B36` |
| External controller copy | `CD0735F9F6ABE29BE9E0BCE1B2F3C4177480AAA06EC8E5894D2B300B6089FC5E` |

The controller copy changes only the candidate hashes, VM report name and
hash, and corresponding line and profile counts (91 and 90). The topology,
scorer, reference, load thresholds and acceptance tests are unchanged.

### Rejected window on 20 December 2026, SAST

The [CPU records](../../../rust/tests/conformance/results/fighter-balanced-1641-load.tsv)
show the first preflight at 16:40:00 failed with 68.42% system CPU and
62.70% on the chosen sibling. No worker started. The second preflight
began at 16:40:52.563 and passed with 41.37% system CPU. Both workers
ran on CPU 9. Launch 1 of set 1 ran from 16:41:03.812 to 16:41:09.415.
Both processes exited successfully with hashes intact. System CPU was
30.36% and sibling 8 averaged 6.70%. The coordinator observed active
cargo and rustc processes using 8.1753% and 0.2819% of one logical CPU
respectively. The process summary grouped applications by name. Package
identity and creation times are unavailable.

The controller rejected the launch and stopped under the build exclusion.
The [raw replies](../../../rust/tests/conformance/results/fighter-balanced-1641-raw.tsv)
and [controls](../../../rust/tests/conformance/results/fighter-balanced-1641-controls.tsv)
retain all 152 observations, including warm-ups. No partial set enters
the scorer or a future comparison.

## Accepted run

20 December 2026, 17:02:35.950 to 17:04:16.896 SAST. Both sets ran on
CPU 8. System usage peaked at 18.14% across launch averages. Sibling 9
peaked at 1.86%. No process exclusion fired. The team confirmed all other
jobs remained idle. Both checks of 90 VM observations passed. All 32 workers
exited successfully and the four output traces matched bit for bit. The
first attempt completed with no retries. Full conformance, remote CI and
owner approval remain separate.

Each row covers 72 measured pairs, distributed across eight fresh pairs of
workers. Each worker checked 65,536 output bytes per sample. The medians
are ns per tick. The paired VM/C# ratio and its one-sided 95% bootstrap
bound use the unrounded comparisons in the scorer.

| Set | Behavior | C# | VM | Paired ratio | Upper 95% | C# CPU ms | VM CPU ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | Masher | 295.0565 | 199.2310 | 0.684083202 | 0.703378154 | 1656.25 | 906.25 |
| 1 | Jumper | 515.8705 | 344.3895 | 0.672676533 | 0.856826334 | 2281.25 | 1671.875 |
| 1 | Turtle | 495.6345 | 413.6310 | 0.842622550 | 0.858201307 | 2562.5 | 2031.25 |
| 1 | Runner | 365.1785 | 291.8220 | 0.795650691 | 0.810350701 | 1828.125 | 1265.625 |
| 2 | Masher | 324.2265 | 198.8730 | 0.610818523 | 0.711719441 | 1890.625 | 875 |
| 2 | Jumper | 544.9535 | 344.2215 | 0.638290645 | 0.658402984 | 2500 | 1640.625 |
| 2 | Turtle | 603.5585 | 413.3710 | 0.686435434 | 0.818498551 | 2718.75 | 1921.875 |
| 2 | Runner | 398.5745 | 290.4845 | 0.729971424 | 0.792415563 | 1953.125 | 1234.375 |

All 2,432 [worker responses](../../../rust/tests/conformance/results/fighter-1702-raw.tsv)
match the [controls](../../../rust/tests/conformance/results/fighter-1702-controls.tsv).
This includes 1,280 warm-ups. All zero CPU deltas remain in the
[scores](../../../rust/tests/conformance/results/fighter-1702-estimates.tsv).
See the [CPU samples](../../../rust/tests/conformance/results/fighter-1702-load.tsv)
and [controller log](../../../rust/tests/conformance/results/fighter-1702-log.txt).
The saved log abbreviates the temporary directory. The original scores
were UTF-16. The tab-separated copy preserves the numbers as ASCII.

The exact local commands used the pre-WP-3.2 workspace and external
controller copy described above. Adding C5 changed the lockfile.
For a repeat use the verified external working directory
`$env:TEMP/hidl-slot2-51ac3ccd/frozen-1702-inputs` with the original
lockfile and a new approved interval. Reproduce the scores without any
timed work from the current Rust workspace using the final command alone.

```powershell
$d="$env:TEMP/hidl-slot2-51ac3ccd"
powershell -NoProfile -File "$d/controlled3.ps1" -Artifacts $d -FirstBuild "$env:TEMP/hidl-v2-candidate-51ac3ccd" -Candidate "$env:TEMP/hidl-v2-candidate3-51ac3ccd" -Measure -Begin 2026-12-20T17:02:12+02:00 -End 2026-12-20T17:08:15+02:00
& "$d/paired-stats.exe" tests/conformance/results/fighter-1702-controls.tsv
```
