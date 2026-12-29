# HIDL v1 on Horizon

Standalone host workspace integrating HIDL v1 scripts with local `horizon-scene`, `core`, `input`, `layout`, and `graphics` crates.

- This workspace is separate from the main language workspace and Fighter2D.
- It omits the input hardware feature and Horizon's legacy scripting crate.
- Local checkouts and dependency pins are recorded in [sources.sha256](evidence/sources.sha256) and [Cargo.lock](Cargo.lock).

## Component contract

- Attach `HidlSystem::new` to an entity with `World::add`, supplying a module defining `tick(frame: dynamic)`.
- Map virtual buttons with `bind` and provide a recorder that observes or replaces each button state.
- The host supplies `InputState` as a resource, drives fixed updates, and calls `end_frame` after all consumers.
- Each tick callback receives the owner's index, generation, world position, `dt` in seconds, 1-based tick count, and action rows (`down`, `pressed`, `released`, `repeated`).
- Scripts have no lookup by raw entity index and can move only their owning entity.
- Output consists of a world position and a layout (see [buttons.hor](examples/buttons.hor)).
- Layouts support horizontal or vertical stack order with up to 1,024 sized, named, and colored children, measured and arranged by Horizon.
- Drawing records an ordered command list and production `DrawList` replayable onto a `Canvas`.
- A script fault halts the component while preserving its prior transform and paint so the host can inspect the fault and VM before replacement.
- Scope covers rectangular layout and paint only, excluding the full layout DSL, localization, and two-way controls.

## Local checks

- Run `cargo test --locked --offline --test scene`.
- Run `cargo clippy --locked --offline --all-targets -- -D warnings`.

## World snapshots

- `WorldCheckpoint` wraps `World::snapshot`, `World::restore`, and `SnapshotCodecs` at clean tick boundaries (see [snapshots.md](../../docs/agent/runtime/snapshots.md)).
- Each `HidlSystem` encodes its full canonical payload (`entry`, `tick`, `inputs`, `paints`, and `Checkpoint::to_bytes()`) directly in `WorldSnapshot` with no opaque side-table IDs.
- `World` structure and `HidlSystem` metadata decode from bytes, while each VM reconstructs from an owned immutable `Checkpoint` matched by exact canonical payload bytes.
- `InputState` is managed outside `World` with atomic rollback if restore fails.
