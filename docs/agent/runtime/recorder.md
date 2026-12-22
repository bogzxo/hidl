# Deterministic effect recorder and replay (WP-5.1)

Use `hidl_debug::Recorder` to capture, stream, persist, replay, and compare
every non-deterministic external effect at the host and `std/sys` boundary.
WP-5.1 implements D6, I2, I3, and the recording format foundation for R2/R4
and WP-5.2–WP-5.5.

## What is recorded (I3)

- **`Kind::Effect` host calls** (`#[hidl::export(effect)]`, `Bindings::install_effect`,
  and all `std/sys` capabilities): intercepted automatically when
  `recorder.attach_vm(&mut vm)` (or `HidlSystem::set_effect_interceptor`) is installed.
- **Host inputs, clocks, random seeds, and external events:** recorded through
  `Recorder::record_input`, `record_clock`, `record_random_seed`, and `record_external`
  with deterministic `(tick, step)` positions and chronological sequence numbers.
- **`Kind::Engine` calls are never intercepted:** on replay they execute for real
  against the restored engine snapshot.

## Host sequence

```rust
use hidl_debug::{Recorder, Recording, RecordingHeader, ReplayPolicy};
use hidl_runtime::Vm;

fn record_and_replay(vm: &mut Vm, script_bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let header = RecordingHeader::current("horizon-hidl-v1")
        .with_commit("0123456789abcdef")?
        .with_data_bytes("scripts/main.hor", script_bytes);

    let recorder = Recorder::recording(header);
    recorder.attach_vm(vm);
    recorder.set_tick(1);
    // Run ticks; Kind::Effect calls and host inputs enter the single log.
    let saved: Recording = recorder.finish()?;
    let bytes = saved.to_bytes()?;

    // Reload on the same CPU family (I2) and replay strictly or with divergence (I3).
    let loaded = Recording::from_bytes(&bytes)?;
    let replayer = Recorder::replaying(loaded, ReplayPolicy::AllowDivergence)?;
    replayer.attach_vm(vm);
    Ok(())
}
```

For large sessions, stream directly to any `Write` with `Recorder::streaming(header, writer)`
(or `StreamWriter` / `StreamReader`) using the same canonical `HIDLREC1` v1 binary format.

## Wire format and verification (`HIDLREC1` v1)

- Header: magic `HIDLREC1`, format version `1`, `cpu_family` (`std::env::consts::ARCH`),
  `build_id`, `host`, validated Git `commit` hash, and strictly sorted `data_hashes`
  (`BTreeMap<String, [u8; 32]>` SHA-256 digests).
- Frames: sequential little-endian `EffectRecord` frames carrying `sequence`, `(tick, step)`,
  `EffectKind`, `name`, portable `args` (`RecordedValue`), `EffectOutcome` (value or
  structured `RecordedError`), and a rolling SHA-256 `chain_hash`.
- Footer: total record count, final `chain_hash`, and a trailing SHA-256 digest of the
  entire byte stream. Truncation, trailing bytes, or single-bit corruption fail explicitly.

## Replay divergence and comparison

- **`ReplayPolicy::Strict`:** any effect mismatch or extra call beyond the recording fails
  with `RecorderError::ReplayMismatch` without running the live provider.
- **`ReplayPolicy::AllowDivergence`:** on the first mismatch (such as newly added code
  after fix-and-resume), the recorder marks `Recorder::divergence()` and executes live
  from that point onward on the forked timeline (I3).
- **`Recording::compare` / `Recorder::compare_against_recorded`:** returns
  `ComparisonReport::Matched` or pinpoints the first header, record, or length mismatch.

## Windowed replay from a snapshot (WP-5.2)

`Recorder::replaying_from(Rc<Recording>, policy, sequence, tick)` replays
from effect `sequence`, the `Recorder::position()` stored with a snapshot.
`Recorder::replaying_window(recording, policy, tick)` starts at the first
effect of `tick`. Observed effects continue the recorded sequence numbers and
chain hashes. `Recorder::window_report` compares them with the consumed
window; `finish` refuses a windowed replay. `recorder::compare_records`
compares two effect slices field by field. See [replay](replay.md).

`Recorder::fork_from(timeline, sequence, tick)` continues a timeline after a
rewind: the prefix is kept, the recorded future replays while it matches,
the first mismatch diverges and runs live (I3), and an exhausted future
switches to recording. `finish` works on a fork. `Recorder::timeline`
returns the observed effects plus the unreached recorded future.
`Recorder::is_live` says whether the next effect runs live.
`Recorder::soften_state_digests` lets `hidl.state` digests differ without
diverging after a code change; `Recorder::state_drift` reports the first.

## Common mistakes and errors

- **Unsupported runtime payloads:** passing closures, cells, coroutines, or cyclic object
  graphs across a recorded `Kind::Effect` boundary fails explicitly with
  `RecorderError::UnsupportedValue`.
- **Read-only `Bindings::invoke` with an active interceptor:** effect interception requires
  `Bindings::invoke_mut` / `invoke_mut_at` (which `Vm::call_host` always uses); read-only
  `invoke` returns `bindings::Error::Denied` rather than bypassing recording.
- **Cross-architecture replay:** `Recorder::replaying` rejects mismatched CPU families
  with `RecorderError::CpuFamilyMismatch` (I2); use `Recorder::replaying_unchecked` only
  for explicit cross-arch inspection.
- **Detaching before `Vm::checkpoint`:** `Vm::checkpoint` rejects an attached effect
  interceptor (`Trap::InvalidProgram`); detach with `take_effect_interceptor` at the
  snapshot boundary and re-attach after restore.

## Toolchain checks

Run `cargo check --locked --offline -j 2 -p hidl-runtime --all-features` and
`cargo check --locked --offline -j 2 -p hidl-debug` in `hidl/rust`. Runtime
replay verification tests for WP-5.1 are deferred while core porting is in progress.
