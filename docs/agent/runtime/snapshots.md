# World and VM snapshots at tick boundaries

Use tick-boundary snapshots to capture and atomically restore a Horizon `World`,
every hosted `HidlSystem` VM, an idle DAP `Pump`, and the externally managed
`InputState`. WP-4.2 implements the snapshot/restore foundation for R2, D5, D7,
I2, I3, I13, C3, C5, and C10.

## In-memory typed snapshot vs. byte deserialization

`WorldCheckpoint` (C10), `Vm::checkpoint` / `Checkpoint` (C3), `Pump::checkpoint`
/ `PumpCheckpoint` (C5), and `Dummy::checkpoint` / `DummyCheckpoint` are **owned,
immutable in-memory snapshots** for same-build rollback and time travel. They hold
no references to any live mutable `World`, `Vm`, `Pump`, or `InputState`.

- **Decoded from canonical bytes:** the entire Horizon ECS `WorldSnapshot`
  (world identity, pass, sequence counter, slots, generations, visited flags,
  transform samples, entity metadata and hierarchy, free list, roots, waiting
  queue, and sorted resources), plus each `HidlSystem`'s `entry`, `tick`,
  `inputs`, and `paints`.
- **Reconstructed from owned in-memory typed state:** each `HidlSystem`'s `Vm`
  (matched strictly by full-byte equality of the canonical `HidlSystem` payload
  against the owned `Checkpoint`, then constructed on a fresh allocation branch
  via `Checkpoint::restore`) and the externally managed `Option<InputState>`.
- **No opaque side-table identities in snapshot bytes:** every `HidlSystem`
  payload stored inside `WorldSnapshot` contains the complete canonical bytes
  of the component and its VM checkpoint (`HZHSYS\x01\x00` + `HIDL-VM\x01`).

## Host sequence

```rust
use horizon_hidl_v1::{LiveInput, WorldCheckpoint};
use horizon_scene::World;

fn rollback_tick(world: &mut World) -> Result<(), horizon_hidl_v1::SnapshotError> {
    // Capture at a clean tick boundary (after fixed_update and end_frame,
    // with no active pass and no pending deferred commands).
    let saved = WorldCheckpoint::capture(world)?;

    // Advance or mutate the world, then restore atomically.
    world.fixed_update(1.0 / 60.0);
    saved.restore(world, || Box::new(LiveInput))?;
    Ok(())
}
```

To include additional custom components or resources (such as a training host
holding an idle `hidl_debug::dap::Pump`), use `WorldCheckpoint::capture_with`
and `WorldCheckpoint::restore_with` to register extra typed codecs on the same
`SnapshotCodecs`.

To compare a straight run against a restored-and-replayed run byte for byte,
compare `WorldCheckpoint::canonical_bytes()` (which combines `WorldSnapshot`
bytes and the canonical `InputState` encoding) or `WorldCheckpoint::world_bytes()`.

## Copy-on-write pages and state bytes

Heap snapshots share slab pages copy-on-write with the live heap (WP-5.3),
so `Vm::checkpoint` costs the handle table, globals and name set rather than
the whole heap. `Checkpoint::to_state_bytes` encodes the mutable script state
without the program image, for per-tick comparison; `to_bytes` still encodes
both. A fresh VM whose module initializers have not all run can also be
checkpointed; restoring it runs the remaining initializers on the next entry.
`PumpCheckpoint` now records the session's finished tick count. With the
`timeline` feature, `WorldCheckpoint` implements the ring's `Pages` and
`horizon_hidl_v1::WorldHost` replays, rewinds and fixes worlds. See the
[snapshot ring, replay and time travel](replay.md).

## External `InputState` management

Horizon's `World::snapshot` intentionally rejects live `InputState` as an
unregistered resource (`SnapshotError::UnknownResource`). `WorldCheckpoint`
removes `Option<InputState>` from `world.resources` for the duration of
`World::snapshot` and always returns it via a drop guard, even on error. On
`restore`, the previous `InputState` is restored untouched if `World::restore`
fails, and replaced with the snapshotted clone only after `World::restore`
commits.

## Common mistakes and errors

- **Snapshotting mid-tick or with pending commands:** returns
  `SnapshotError::ActivePass`, `SnapshotError::PendingCommands`, or `Trap::Busy`.
  Always finish the tick (`Vm::finish_tick` / `Pump::finish_tick`) first.
- **Restoring into a different `World` or `Vm`:** rejected atomically with
  `SnapshotError::WorldMismatch` or `Trap::ForeignSnapshot` so two live worlds
  never alias `EntityId` or heap handle identities.
- **Snapshotting a faulted `HidlSystem` or unregistered component/resource:**
  rejected with `SnapshotError::CodecEncode`, `SnapshotError::UnknownComponent`,
  or `SnapshotError::UnknownResource` without mutating the live world.
- **Stateful host effects or external roots:** `Vm::checkpoint` rejects active
  stateful effects, bound host components, or unowned heap roots with
  `Trap::InvalidProgram`.
- **Stale handles after restore:** handles live at the checkpoint remain valid
  on the restored timeline; handles allocated in the discarded future fail with
  `Trap::StaleHandle` because each restore allocates on a fresh branch.

## Toolchain checks

Run `cargo check --locked --offline` in the Rust workspace (`hidl/rust`) and
in `hidl/hosts/horizon-v1` to type-check the snapshot APIs. Automated runtime
replay verification tests for WP-4.2 are deferred while core porting is in
progress.
