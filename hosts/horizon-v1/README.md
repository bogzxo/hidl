# HIDL v1 on Horizon

WP-4.1 lives in its own workspace. The ordinary language and Fighter2D
workspaces have no dependency on this one. The production path uses local
horizon-scene, core, input, layout and graphics crates and their transitive
dependencies. This build does not enable the input hardware feature or
use Horizon's legacy scripting crate. See the [local hashes](evidence/sources.sha256)
and [dependency lock](Cargo.lock). Hashes describe the checkout at this
run, include local edits and can change during upstream development.

## Component contract

Attach `HidlSystem::new` to an entity with `World::add`. The chosen
module must define `tick(frame:dynamic)`. Map each input with `bind`.
Provide a recorder that observes or replaces each named virtual button
state. The engine owner supplies InputState as a resource, pumps fixed
updates and calls end_frame after all consumers. The callback supplies
the owner's index, generation, world position, dt in seconds, one-based
tick and action rows with down, pressed, released and repeated states.
The script has no lookup by raw entity index and can only move its owner.

The result has a world position and a layout. See the
[indicator module](examples/buttons.hor). Layout uses horizontal or
vertical stack order with up to 1,024 sized, named and colored children.
Measurement and arrangement use Horizon. Draw records a readable
ordered command list and production DrawList. Replay accepts a Canvas.
A fault halts the component with the previous transform and paint intact.
Inspect the fault and VM before replacing a failed component. This
contract covers rectangular layout and paint. It does not implement the
entire layout DSL, localization or two-way controls. The original layout
case in the language suite remains pending.

## Local checks

Run `cargo test --locked --offline --test scene` and
`cargo clippy --locked --offline --all-targets -- -D warnings` here.
Both passed locally on Windows x64. Tests exercised keyboard and gamepad
edges, parent transforms, slot reuse, a rejected paint, scene draw and
the engine CPU canvas. The first example build exposed a borrow carried
across World::draw. Taking the tick number before drawing fixed it.

## World snapshots (WP-4.2)

`WorldCheckpoint` wraps Horizon's `World::snapshot`, `World::restore`, and
`SnapshotCodecs` at clean tick boundaries. Each `HidlSystem` component encodes
its complete canonical payload (`entry`, `tick`, `inputs`, `paints`, and
`Checkpoint::to_bytes()`) directly into `WorldSnapshot` with no opaque
side-table IDs. `World` structure and `HidlSystem` metadata decode from bytes;
the VM reconstructs from an owned immutable `Checkpoint` matched by exact
canonical payload bytes, and `InputState` is managed faithfully outside `World`
with atomic rollback on error. See [snapshots.md](../../docs/agent/runtime/snapshots.md).
Note: WP-4.2 source implementation and type checks are in place; runtime test
execution and WP-4.2 exit-gate verification are deferred per active direction.
