# World and VM snapshots at tick boundaries

Tick-boundary snapshots capture and atomically restore a Horizon `World`, every hosted `HidlSystem` VM, an idle DAP `Pump`, and externally managed `InputState`.

## In-memory typed snapshot vs. byte deserialization

`WorldCheckpoint`, `Vm::checkpoint` / `Checkpoint`, `Pump::checkpoint` / `PumpCheckpoint`, and `Dummy::checkpoint` / `DummyCheckpoint` are owned, immutable in-memory snapshots for same-build rollback and time travel, holding no references to live mutable state.

- **Decoded from canonical bytes:** the entire Horizon ECS `WorldSnapshot` (world identity, pass, sequence counter, slots, generations, visited flags, transform samples, entity metadata and hierarchy, free list, roots, waiting queue, and sorted resources) plus each `HidlSystem`'s `entry`, `tick`, `inputs`, and `paints`.
- **Reconstructed from owned in-memory typed state:** each `HidlSystem`'s `Vm` (matched by exact byte equality of the canonical payload against the owned `Checkpoint` and restored on a fresh allocation branch) and the externally managed `Option<InputState>`.
- **No opaque side-table IDs:** every `HidlSystem` payload inside `WorldSnapshot` stores the complete canonical component and VM checkpoint bytes (`HZHSYS\x01\x00` + `HIDL-VM\x01`).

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

- Use `WorldCheckpoint::capture_with` and `WorldCheckpoint::restore_with` to register extra typed codecs on `SnapshotCodecs` (for example, an idle `hidl_debug::dap::Pump`).
- Compare `WorldCheckpoint::canonical_bytes()` (combining `WorldSnapshot` and canonical `InputState`) or `WorldCheckpoint::world_bytes()` to verify byte-for-byte replay parity.

## Copy-on-write pages and state bytes

- Heap snapshots share slab pages copy-on-write with the live heap so `Vm::checkpoint` copies only page pointers, the handle table, globals, and interned names.
- `Checkpoint::to_state_bytes` encodes mutable script state without the program image for per-tick comparison, while `to_bytes` encodes both.
- A fresh VM whose module initializers haven't all run can still be checkpointed, running remaining initializers on the next entry after restore.
- `PumpCheckpoint` records the session's finished tick count.
- With the `timeline` feature, `WorldCheckpoint` implements `Pages` and `horizon_hidl_v1::WorldHost` supports replay, rewind, and fix-and-resume (see [replay.md](replay.md)).

## External `InputState` management

- Horizon's `World::snapshot` rejects live `InputState` as an unregistered resource (`SnapshotError::UnknownResource`).
- `WorldCheckpoint` removes `Option<InputState>` from `world.resources` during `World::snapshot` and restores it via a drop guard even on error.
- On `restore`, the prior `InputState` stays untouched if `World::restore` fails and is replaced with the snapshotted clone only after commit.

## Common mistakes and errors

- Snapshotting mid-tick or with pending commands fails with `SnapshotError::ActivePass`, `SnapshotError::PendingCommands`, or `Trap::Busy` (finish the tick via `Vm::finish_tick` or `Pump::finish_tick` first).
- Restoring into a different `World` or `Vm` fails atomically with `SnapshotError::WorldMismatch` or `Trap::ForeignSnapshot`.
- Snapshotting a faulted `HidlSystem` or unregistered component or resource fails with `SnapshotError::CodecEncode`, `SnapshotError::UnknownComponent`, or `SnapshotError::UnknownResource` without mutating the world.
- `Vm::checkpoint` rejects active stateful effects, bound host components, or unowned heap roots with `Trap::InvalidProgram`.
- Handles live at capture stay valid after restore, while handles allocated in the discarded future fail with `Trap::StaleHandle`.

## Toolchain checks

- Run `cargo check --locked --offline` in `rust/` and in `hosts/horizon-v1/`.
