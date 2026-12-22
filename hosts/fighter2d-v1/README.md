# Fighter2D v1 CPU host

This independent workspace calls the full authored `behaviours.Turtle`
closure. C8 migrates the complete file, C2 builds debug bytecode and C3
initializes the module once. A retained C5 pump owns the VM. The Rust
adapter transfers the actual view, runs the closure and translates a
bounded result into button names. No Horizon dependency or engine build
is required for this library.

## R1 on 20 December 2026

The scripted acceptance check passed against running Fighter2D.Game
builds. The .NET process called Rust over its private standard streams at
`PlayerController.Step → DummyPlayerInput.Read → DummyScript.Read`. The
test client sent framed DAP requests to the Rust pump in process. The game
waited for the return value while the VM was stopped. The supplied
`Assets/data/dummy_behaviours.hor` has SHA-256
`b2c0999d811c2ade46256ed4e0a97c63fe0cf1e1d8a101be8d473ab5e06662d3`.
The source returned by DAP matched the whole migrated document,
`d1eadc09680dce4801c9173a5d3a4628345a6103836ae867fde864a5a5e5a84b`.
Both documents have the same line count. Lines 74 and 76 match exactly.
The debugger displays the migrated text. There is no general legacy source map.

At line 74, `if (poke != "none") return poke;`, the verified condition
`view.tick == 2 && view.in_control` stopped once. The local poke was
"none". The nested view had tick 2 and in_control true. Evaluation of
`view.tick + 10` produced integer 12. Next stopped at line 76,
`if (view.distance > 90) return "towards";`. Continue returned "block".
The original Button conversion set RightBumper, recorded as 256 in the
controller's input history. Both sessions compared the full 120-row
history to separate legacy builds with the original invocation untouched.

- [Scene session](evidence/scene/session.txt) and [baseline](evidence/scene/baseline.txt)
  use the project's SceneFight, ApproachAndKick, FakeFighter and NoEffects.
  Distance at the stop was 78.888916. The block held throughout the
  attack. Dummy health dropped to 99 and meter reached 3.
- [Player session](evidence/player/session.txt) and [baseline](evidence/player/baseline.txt)
  use two real Player instances with PlayerBody, PlayerBoxes, authored
  Blocky art and moves, alternate colors, CPU atlas packing, physics bodies
  and ground contacts. The test reads the practice-japan blueprint, uses its
  horizontal spawns and characters, and supplies a flat collision floor,
  ScriptedInput and NoEffects. It manually steps state and CPU physics.
  PhysicsWorld.Initialize sets up the debug renderer, so the entry enables
  the world and initializes the players and their components separately.
  Distance at the stop was 80. The dummy held block for 83 ticks, moved
  left for 26, right for six and pressed X for five. At tick 93 the
  opponent was recovering and X started punch_left with the jab sprite.
  All rows include both fighters' raw position, physics and velocity bits,
  ground state, move, phase, frame, status, health, meter, facing and sprite.

This meets the conditional stop, inspection and evaluation test in R1.
The host is a gameplay assembly with a test entry. The desktop executable,
platform, graphics device, map rendering, sound and physical input were
never launched. Other game content loaders and the registration path
still use the legacy language. Full Rust engine integration and complete WP-4.1 remain open.

## Reproduction

Run in Windows PowerShell with Rust, the .NET 11 SDK and cached dependencies.
Use a new C-drive temporary folder for each test. No package feed is used.
From this directory, with the workspace root in `$root`, run

```powershell
./test/run.ps1 -Fighter "$root/Fighter2D" -EngineRefs "$root/horizon/Horizon.UI/bin/Debug/net11.0" -Scratch (Join-Path $env:TEMP "hidl-game-test") -Player
```

Omit `-Player` for SceneFight. The test reads only project inputs and
installed build references. It writes generated projects, instrumentation,
artifacts and raw logs to scratch. The initial engine references in the
November game test directory failed to compile the current game, with
17 missing-type errors including FixedStepClock and SceneNode2D. The
working builds reference the December engine DLLs from Horizon.UI and
reuse game test dependencies for the other libraries. Both variants emit
the same pre-existing nullable warnings in Player.cs at 346 and 347.
The replay script requires Windows SDK location variables in the isolated
environment. Its first restricted environment omitted them and NuGet
configuration initialization failed before compilation.

The [player inputs](evidence/player/inputs.txt) and [scene inputs](evidence/scene/inputs.txt)
record the modified checkout at b4ffff7f, including six approved untracked
inputs, each original file's exact hash, the ten DLLs and the sole modified
game file in each bridge copy. The [player builds](evidence/player/builds.txt)
and [scene builds](evidence/scene/builds.txt) identify generated entry points
and binaries. Debug assembly hashes may include absolute build paths.
The baseline log keeps every controller row. The session log retains
requests, replies, events, view payloads and results. It substitutes the
verified document hash for the source response. Startup paths are omitted.
