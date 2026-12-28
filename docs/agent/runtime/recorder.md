# Deterministic effect recorder and replay

`hidl_debug::Recorder` captures, streams, persists, replays, and compares non-deterministic external effects at the host and `std/sys` boundary.

## What is recorded

- `Kind::Effect` host calls (`#[hidl::export(effect)]`, `Bindings::install_effect`, and `std/sys` capabilities) are intercepted automatically once `recorder.attach_vm(&mut vm)` or `HidlSystem::set_effect_interceptor` is installed.
- Host inputs, clocks, random seeds, and external events record via `Recorder::record_input`, `record_clock`, `record_random_seed`, and `record_external` with deterministic `(tick, step)` positions and sequential IDs.
- `Kind::Engine` calls are never intercepted and execute live against restored engine state during replay.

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

- For large sessions, stream to any `Write` via `Recorder::streaming(header, writer)` (or `StreamWriter` and `StreamReader`) using the same `HIDLREC1` v1 format.

## Wire format and verification (`HIDLREC1` v1)

- Header: magic `HIDLREC1`, format version `1`, `cpu_family` from `std::env::consts::ARCH`, `build_id`, `host`, validated Git `commit` hash, and sorted `data_hashes` (`BTreeMap<String, [u8; 32]>` SHA-256 digests).
- Frames: sequential little-endian `EffectRecord` entries carrying `sequence`, `(tick, step)`, `EffectKind`, `name`, portable `args` as `RecordedValue`, `EffectOutcome` (value or `RecordedError`), and rolling SHA-256 `chain_hash`.
- Footer: total record count, final `chain_hash`, and a whole-stream SHA-256 digest (truncation, trailing bytes, or single-bit flips fail decoding).

## Replay divergence and comparison

- `ReplayPolicy::Strict` fails on any mismatch or extra effect with `RecorderError::ReplayMismatch` without invoking the live provider.
- `ReplayPolicy::AllowDivergence` marks `Recorder::divergence()` on the first mismatch and executes live on the forked timeline from that point onward.
- `Recording::compare` and `Recorder::compare_against_recorded` return `ComparisonReport::Matched` or pinpoint the first header, record, or length mismatch.

## Windowed replay from a snapshot

- `Recorder::replaying_from(Rc<Recording>, policy, sequence, tick)` replays from a snapshot's `Recorder::position()`, and `Recorder::replaying_window(recording, policy, tick)` starts at the first effect of `tick` (see [replay.md](replay.md)).
- Observed effects continue recorded sequence numbers and chain hashes, compared via `Recorder::window_report` (`finish` refuses windowed replays, and `recorder::compare_records` compares slices field by field).
- `Recorder::fork_from(timeline, sequence, tick)` preserves the prefix after rewind, replays matching future effects, diverges live on the first mismatch, and switches to recording once the future runs out (`finish` works on forks).
- `Recorder::timeline` returns observed effects plus the unreached future, and `Recorder::is_live` reports whether the next effect will run live.
- `Recorder::soften_state_digests` lets `hidl.state` digests differ after a code edit without triggering divergence, and `Recorder::state_drift` reports the first difference.

## Common mistakes and errors

- Passing closures, cells, coroutines, or cyclic graphs across a recorded `Kind::Effect` boundary fails with `RecorderError::UnsupportedValue`.
- Effect interception requires `Bindings::invoke_mut` or `invoke_mut_at` (`Vm::call_host` uses it).
- Calling read-only `Bindings::invoke` with an active interceptor returns `bindings::Error::Denied` rather than bypassing recording.
- `Recorder::replaying` rejects mismatched CPU families with `RecorderError::CpuFamilyMismatch` (use `Recorder::replaying_unchecked` only for cross-arch inspection).
- `Vm::checkpoint` rejects an attached effect interceptor with `Trap::InvalidProgram` (detach with `take_effect_interceptor` at the snapshot boundary and re-attach after restore).

## Toolchain checks

- Run `cargo check --locked --offline -j 2 -p hidl-runtime --all-features` and `cargo check --locked --offline -j 2 -p hidl-debug` from `rust/`.
