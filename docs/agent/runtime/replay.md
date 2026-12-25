# Replay, replay-check mode, snapshot ring and reverse execution

WP-5.2 (replay-check mode), WP-5.3 (snapshot ring) and the first part of
WP-5.4 (reverse execution) build on the [recorder](recorder.md) and the
[tick-boundary checkpoints](snapshots.md). They implement I2, I3 and I13
for C3 and C5.

## Snapshot ring (WP-5.3)

`hidl_debug::SnapshotRing<S>` keeps owned tick-boundary snapshots under a
`Retention` policy. Each `Tier { every, span }` keeps a snapshot when its
age is at most `span` ticks and its tick is a multiple of `every`. The
newest snapshot is always kept. `max_entries` and the optional `max_bytes`
evict the oldest snapshots first. `Retention::for_rate(60)` (the default)
keeps every tick for 10 seconds and every 10th tick for one minute.

Heap slab pages are shared copy-on-write. A heap snapshot copies only page
pointers, the handle table and the interned name set. The first write to a
shared page copies that page (64 rows). `SnapshotRing::footprint` counts each
distinct page once and reports `retained_bytes` next to `copied_bytes`, the
size without sharing. Page sizes are logical 64-row pages, not OS pages. An
OS-page copy-on-write store would need a raw allocator, and Q8 is still open.

Pushing a tick at or before the newest entry starts a new timeline: retained
entries from that tick on are dropped and `RingStats::forks` counts it.

## Replay and replay-check mode (WP-5.2)

Implement `hidl_debug::TickHost` for a host: `capture`, `restore`,
`state_bytes` (canonical same-build bytes) and `run_tick(tick, recorder)`.
Every non-deterministic input of a tick must go through the recorder.

- `replay::run(host, recorder, ring, ticks, options)` runs ticks and pushes
  one snapshot per boundary into the ring. At each boundary whose tick is a
  multiple of `options.digest_every`, it records the SHA-256 of the state
  bytes as an `External` effect named `hidl.state`. With a recording
  recorder this records a session. With `Recorder::replaying_from(rec,
  Strict, 0, 0)` it replays one and checks every recorded digest. A mismatch
  is `ReplayError::Digest` at the exact tick.
- `replay::verify(host, recording, ring, options)` is replay-check mode. For
  each pair of consecutive retained snapshots it restores the earlier one,
  starts a windowed replay at the effect position stored with it
  (`Recorder::replaying_from`), re-runs the ticks to the later one and
  compares the state bytes byte for byte. A difference is
  `ReplayError::State` with the first differing byte, both lengths and both
  digests. The effects of each window must equal the recorded ones
  (`Recorder::window_report`), or the result is `ReplayError::Effects`.

`hidl_debug::ScriptHost` is a `TickHost` for one VM that calls a script
function per tick: `tick()`, `tick(n: int)` or `tick(n: int, clock: int)`.
The clock is read through `Recorder::record_clock`. Module globals carry
state between ticks. Script log lines are returned by `take_output`.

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

- `hidl replay record [--ticks N] [--entry NAME] [--digest-every N] [--rate HZ] [--out FILE] INPUT`
  records N ticks (default 600) of the tick function (default `tick`), runs
  replay-check mode over the ring and optionally saves the recording.
- `hidl replay verify RECORDING INPUT` rejects a recording from another
  version, CPU family or source text. It then replays it from tick 0 under
  the strict policy, checks every digest and every effect, and runs
  replay-check mode on the replayed ring. If a recording of another build
  with the same version goes another way, the message says so, as its
  states can differ.

Both print the snapshot ring footprint and the time spent capturing.

## Reverse execution and time travel (WP-5.4)

A position is (tick, step). The step counts debugger boundaries since the
current entry started, so it repeats exactly when the entry re-runs.

**Within an entry** (any DAP session, including `hidl debug`): before each
entry the adapter checkpoints the VM (the entry origin). `stepBack` and
`reverseContinue` restore the origin and re-execute silently to find the
target, then re-execute again to land on it. Breakpoint hit counts, global
watches, local variable tables and the line state match a forward stop.
`stepBack` goes to the previous line boundary at any depth;
`reverseContinue` to the previous breakpoint or data breakpoint stop, or to
the entry. It is unavailable after `hidl/patch` in the same entry and for
VMs that cannot be checkpointed (stateful effects, an attached interceptor).

**Across ticks** (host-driven sessions): a host that runs one `Pump` entry
per tick implements `hidl_debug::PumpHost` (`capture`, `restore` with
`Pump::restore_vm`, `begin_tick`, `end_tick`, optional `reloaded`) and owns a
`hidl_debug::TimeTravel`. `TimeTravel::begin` snapshots the host at every
idle boundary into its ring, with the DAP hit counts. `TimeTravel::end`
finishes the tick and marks divergence. After `TimeTravel::attach(&mut
pump)`, the pump queues `stepBack`, `reverseContinue`, `hidl/jumpToTick` and
`hidl/fixAndResume` as a `Travel`, which the host passes to
`TimeTravel::service` after `Pump::take_travel`. The controller searches
backwards tick by tick: it restores the nearest snapshot, re-executes with
recorded effects (`Recorder::fork_from`) and scans each tick silently for
line, breakpoint and data marks. It then re-executes to the target and stops
there. When nothing earlier is retained it stops at the entry of the oldest
retained tick. `hidl/jumpToTick` stops at the entry of that tick.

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

After a rewind the session recorder is a fork: it replays the recorded future
while the run matches it, then records. The next snapshot after the landing
point replaces the retained future. A failed request is reported as an
`output` event and the controller returns to where it started.

For a `TickHost` without DAP, `replay::seek(host, timeline, ring, tick,
options)` restores the nearest snapshot and re-runs to the boundary at
`tick`. Any divergence or digest mismatch is an error there (I2). It returns
the fork recorder for later ticks.

### Divergence marking

`SnapshotRing::markers` lists where history forked: `Diverged` (an effect
the recording lacks or differs from, run live under I3, or a state digest
that differs) and `Reload` (code swapped in at a boundary).
`replay::run`, `TimeTravel::end` and every landing add markers.
`hidl/timeline` returns them as `markers` with `tick`, `step`, `sequence`,
`kind` and `detail`.

## Fix-and-resume (WP-5.5, R4, D8, I3, I10, I11)

1. A trap pauses the entry at the faulting line. Step back to find the cause.
2. Send `hidl/fixAndResume { path, source }` with the edited module.
3. The change is compiled first. A compile error answers the request and the
   session stays at the fault with the old code.
4. Under a host controller, the snapshot from the start of the faulting tick
   is restored (refused if none is retained), the code is swapped in at that
   boundary, the retained future is dropped and a `Reload` marker is added.
   The pump is left idle, so the host's next `TimeTravel::begin` re-runs the
   tick with live breakpoints. Recorded inputs keep replaying. Different
   state is expected and only marked (`Recorder::soften_state_digests`). A
   different effect runs live and marks the timeline as diverged (I3).
5. Without a host controller (`hidl debug`, a plain `Pump`), the entry origin
   is restored, any remaining module initializers run with the old code, the
   code is swapped in and the entry re-runs immediately.
6. If the fix holds, execution passes the old fault point. If not, it traps
   again. A swap the runtime refuses returns the session to the fault.

Because execution restarts at a tick or entry boundary, no frame runs code
whose layout changed (I11). Code swaps happen only at boundaries (I10).

For a `TickHost`, `replay::fix_and_resume(host, timeline, ring, tick,
apply)` does steps 3 and 4 and re-runs the tick. `apply` swaps the code in
(for Horizon, `WorldHost::reload(path, source)`). It returns `Resumed` with
the fork recorder to pass to `replay::run` for later ticks and the tick's
result, which is the new fault when the fix does not hold.

## Horizon worlds (`horizon-hidl-v1`, feature `timeline`)

`WorldHost::new(world, dt)` is a `TickHost` whose tick is one
`World::fixed_update(dt)` and whose snapshot is a `WorldCheckpoint`. Build
each `HidlSystem` with `WorldHost::input()` as its input recorder, so every
mapped input sample goes through the tick's recorder (`record_input`).
`set_live_input` feeds platform input only before ticks that run live; on a
replayed tick scripts receive the recorded samples. State bytes are the
ECS world bytes with each system's VM. A faulted system fails the tick with
its line and code. `WorldHost::reload` and `HidlSystem::reload` swap new code
in at a boundary and clear the fault.

## DAP timeline requests

`hidl/timeline` (any time after configuration) returns `tick`, `step`,
`reverse` (`available`, `acrossTicks`, or `reason`), and when a ring exists
its retention policy, footprint and counters, `markers`, and a page of
retained ticks (`start`, `count`, at most 128) with their effect positions.

`hidl/jumpToTick { tick }` queues a jump. A host controller performs it
through `TimeTravel::service`. A host with only the pump's own ring
(`Pump::enable_timeline`) takes the request with `Pump::take_travel`,
restores its own world, then calls `Pump::rewind_to(tick)`. Both keep
breakpoints, hit counts and global watches.

## Tasks after going back

A checkpoint keeps every task that is under way, `all` and `race` among them,
and who waits for them. `Vm::restore` also takes over what the machine knows of
the time after the checkpoint (`vm/known_tasks.rs`). A `thread func` task that
is started again with the same values by the same code ends in the tick it ended
in before, and is not worked on again. Any other task is a new one. This is
remembered for 1024 ticks and 64 MB of values. What is forgotten is worked on
again and may end in another tick.

## Not yet covered

Live values in `hidl/liveValues` remain WP-5.6. A Horizon host that runs a
DAP `Pump` per `HidlSystem` (so `PumpHost` and `WorldHost` combine) is not
written yet.
