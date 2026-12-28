# Replay, replay-check mode, snapshot ring and reverse execution

Snapshot retention, deterministic replay verification, reverse execution, and fix-and-resume built on [recorder.md](recorder.md) and [snapshots.md](snapshots.md).

## Snapshot ring

- `hidl_debug::SnapshotRing<S>` stores owned tick-boundary snapshots under a `Retention` policy.
- Each `Tier { every, span }` retains snapshots whose age is at most `span` ticks and whose tick is a multiple of `every` (the newest snapshot is always retained).
- `max_entries` and optional `max_bytes` evict the oldest snapshots first.
- Default `Retention::for_rate(60)` keeps every tick for 10 seconds and every 10th tick for 1 minute.
- Heap slab pages share copy-on-write (64-row logical pages, not OS pages), so a snapshot copies only page pointers, the handle table, and the interned name set.
- `SnapshotRing::footprint` counts each distinct page once and reports `retained_bytes` beside unshared `copied_bytes`.
- Pushing a tick at or before the newest entry forks the timeline, dropping retained entries from that tick onward and incrementing `RingStats::forks`.

## Replay and replay-check mode

Implement `hidl_debug::TickHost` (`capture`, `restore`, `state_bytes`, and `run_tick(tick, recorder)`) so every non-deterministic input flows through the recorder.

- `replay::run(host, recorder, ring, ticks, options)` executes ticks, pushes boundary snapshots into `ring`, and records the SHA-256 of `state_bytes` as an `External` effect named `hidl.state` every `options.digest_every` ticks.
- Passing `Recorder::replaying_from(rec, Strict, 0, 0)` replays a recording and verifies every digest, returning `ReplayError::Digest` on mismatch.
- `replay::verify(host, recording, ring, options)` restores each retained snapshot, runs a windowed replay via `Recorder::replaying_from` to the next snapshot, and checks byte-for-byte state equality (`ReplayError::State` with first differing offset, lengths, and digests).
- Effect mismatches within a verified window report `ReplayError::Effects` via `Recorder::window_report`.
- `hidl_debug::ScriptHost` adapts a single VM calling `tick()`, `tick(n: int)`, or `tick(n: int, clock: int)` (reading time via `Recorder::record_clock` and draining logs via `take_output`).

```rust
use hidl_debug::{Recorder, RecordingHeader, Retention, ScriptHost, SnapshotRing, replay};
use std::rc::Rc;
fn check(vm: hidl_runtime::Vm, tick: hidl_compiler::mir::FnId) -> Result<(), String> {
    let mut host = ScriptHost::new(vm, tick)?;
    let mut ring = SnapshotRing::new(Retention::default()).map_err(|e| e.to_string())?;
    let recorder = Recorder::recording(RecordingHeader::current("my-host"));
    let options = replay::Options::default();
    replay::run(&mut host, &recorder, &mut ring, 0..600, options).map_err(|e| e.to_string())?;
    let recording = Rc::new(recorder.finish().map_err(|e| e.to_string())?);
    replay::verify(&mut host, &recording, &ring, options).map_err(|e| e.to_string())?;
    Ok(())
}
```

### Command line

- `hidl replay record [--ticks N] [--entry NAME] [--digest-every N] [--rate HZ] [--out FILE] INPUT` runs `N` ticks of `NAME` (defaults `600` and `tick`), verifies replay across the ring, optionally writes `FILE`, and prints ring footprint and capture time.
- `hidl replay verify RECORDING INPUT` rejects recordings from another version, CPU family, or source text, replays strictly from tick `0` checking every digest and effect, and runs replay-check mode over the replayed ring (noting when another build of the same version diverges).

## Reverse execution and time travel

Execution positions are `(tick, step)`, where `step` counts debugger boundaries since entry start so re-execution lands identically.

- **Within an entry:** every DAP session (including `hidl debug`) checkpoints the VM before entry.
- `stepBack` and `reverseContinue` restore the entry origin, scan silently for the target (previous line boundary at any depth, or previous breakpoint/data breakpoint/entry), and re-execute to stop there with matching hit counts, watches, and locals.
- Within-entry reverse execution is unavailable after `hidl/patch` in the same entry or on VMs that can't be checkpointed (stateful effects or attached interceptors).
- **Across ticks:** a host driving one `Pump` entry per tick implements `hidl_debug::PumpHost` (`capture`, `restore` via `Pump::restore_vm`, `begin_tick`, `end_tick`, optional `reloaded`) with a `hidl_debug::TimeTravel` controller.
- `TimeTravel::begin` snapshots idle boundaries with DAP hit counts, `TimeTravel::end` closes the tick and marks divergence, and after `TimeTravel::attach(&mut pump)` the host dispatches `Pump::take_travel` to `TimeTravel::service`.
- Backward search restores the nearest snapshot, re-executes with `Recorder::fork_from`, scans ticks silently for marks, and stops at the target or at the oldest retained tick's entry.
- `hidl/jumpToTick` stops at the requested tick's entry.

```text
match pump.state() {
    Idle     => travel.begin(&mut host)?,
    Returned => travel.end(&mut host)?,
    Running  => forward(pump.poll(4096)?),
    Stopped  => {}
    _        => break,
}
// per client packet: forward(pump.receive(p)?);
// if let Some(t) = pump.take_travel() { travel.service(&mut host, t)?; }
// forward(pump.poll(0)?);
```

- After rewind, the forked recorder replays matching recorded effects and switches to live recording on divergence (the next snapshot replaces the retained future, and failed requests emit an `output` event and restore the prior position).
- For non-DAP `TickHost` hosts, `replay::seek(host, timeline, ring, tick, options)` restores the nearest snapshot, re-runs strictly to `tick` (failing on divergence or digest mismatch), and returns a fork recorder.

### Divergence marking

- `SnapshotRing::markers` records `Diverged` for live effect divergence or differing state digests, and `Reload` for boundary code swaps (populated by `replay::run`, `TimeTravel::end`, and rewind landings).
- `hidl/timeline` returns markers with `tick`, `step`, `sequence`, `kind`, and `detail`.

## Fix-and-resume

1. A trap pauses execution at the faulting line, and stepping back inspects the cause.
2. Client sends `hidl/fixAndResume { path, source }` with the edited module.
3. The candidate compiles first (compile errors fail the request while leaving the session paused on old code).
4. Under a `TimeTravel` host, the faulting tick's start snapshot restores (failing if evicted), the code swaps at that boundary, the retained future drops with a `Reload` marker, and the pump resets to idle so the next `TimeTravel::begin` re-runs the tick with recorded inputs (`Recorder::soften_state_digests` permits expected state changes while differing effects mark divergence).
5. Without a host controller (`hidl debug` or a plain `Pump`), the entry origin restores, remaining initializers run under old code, the swap applies, and the entry re-runs immediately.
6. Execution continues past the old fault if fixed, traps again otherwise, and returns to the prior fault if the runtime rejects the swap (restarting at a boundary guarantees no active frame runs mismatched layouts).

- For `TickHost`, `replay::fix_and_resume(host, timeline, ring, tick, apply)` runs steps 3–4 using `apply` (such as `WorldHost::reload(path, source)`) and returns `Resumed` with the fork recorder and tick result.

## Horizon worlds (`horizon-hidl-v1`, feature `timeline`)

- `WorldHost::new(world, dt)` implements `TickHost` over `World::fixed_update(dt)` and `WorldCheckpoint`.
- Construct each `HidlSystem` with `WorldHost::input()` so mapped input samples record through `record_input` (`set_live_input` feeds live input only on live ticks).
- State bytes combine ECS world bytes with each `HidlSystem` VM, faulted systems fail the tick with line and code, and `WorldHost::reload` / `HidlSystem::reload` swap code at boundaries and clear faults.

## DAP timeline requests

- `hidl/timeline` returns `tick`, `step`, `reverse` (`available`, `acrossTicks`, or `reason`), retention policy, footprint, counters, `markers`, and a page of up to 128 retained ticks via `start` and `count` with effect positions.
- `hidl/jumpToTick { tick }` queues a jump handled by `TimeTravel::service`, or for `Pump::enable_timeline` by taking the travel request, restoring the host world, and calling `Pump::rewind_to(tick)` (preserving breakpoints, hit counts, and global watches).

## Tasks after going back

- Checkpoints retain all in-flight tasks (`all`, `race`, and waiters).
- `Vm::restore` preserves completed `thread func` outcomes across rewinds in `vm/known_tasks.rs` for 1,024 ticks and 64 MiB of values so identical re-invocations finish on the same tick without recomputing (evicted entries re-execute).

## Not yet covered

- `hidl/liveValues` and a combined `PumpHost` + `WorldHost` driver for per-`HidlSystem` Horizon debugging aren't implemented.
