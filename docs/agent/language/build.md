# Project builds and typed options

Use WP-2.9 to choose a target, set configuration and guard declarations
before compiling a project. This implements the D15 build sandbox,
D16 namespace and option references, SD10 conditional compilation,
SD13 functions and I6 budgets. The version 1 draft remains provisional.

The static reader takes no evaluator. Use it for help and project indexing.

```rust
use hidl_compiler::{Module, build::Recipe, stage::Data};
let source = r#"project {
    name: "arena", namespace: Arena, version: 1.0.0, entry: Arena.main,
    options: {
        /// Report each transition.
        trace: false,
    },
}
func build(b: Build) {
    b.option("level", int, default: 0);
    if (config.trace) b.define(nameof(level), 2);
    if (target.os == ios) b.exclude(Arena.DebugTools);
}"#;
let r = Recipe::read(Module { path: "project.hor", source })?;
assert_eq!(r.options["trace"].doc, "Report each transition.");
assert_eq!(r.options["level"].default, Data::Int(0));
# Ok::<(), String>(())
```

Declare Arena.DebugTools in a separate module. The executable entry in
main.hor accepts a list of text and returns an int.

```hidl
namespace Arena;
@if(config.trace) func trace(): int => config.level;
@if(debug) func debug_only(): bool => true;
comptime if (target.has_jit) { const native = 10; } else { const native = 1; }
func main(args: list<text>): int => native + config.level;
```

Use `hidl build --help` in the project root. Static options and direct
unconditional Build.option calls accept bool, int, float and text defaults.
Attach documentation with consecutive triple-slash lines. Overrides use
`-D name=value`. Target selectors are `platform` and `arch`. The target
records os, arch and has_jit. Use `--profile debug|dev|release` for
profile.name (Debug, Dev or Release). The debug shorthand selects Debug.
Use `config.has("level")` to test presence. A hook runs once per cache
identity with a frozen input view. Its assignments to checked definition
slots and exclusions take effect after the hook succeeds. Hook errors,
misspelled options, invalid conversions, conflicting names and unresolved
exclusions report C005. A missing retained entry reports R001. See the
[staging guide](comptime.md) for C001 through C004.

The following commands emit verified textual MIR to standard output.
Use `hidl run` with the same overrides to execute on the local VM.
The first sample returns 12, the second 1. These commands do not invoke
native code generation. The iOS selector changes configuration locally.

```sh
hidl build -D platform=linux -D trace=true
hidl build -D platform=ios -D trace=false --profile release
```

Pass dependency directories after the root path. Builds create
`project.lock.hor` with sorted package names, versions and hashes of
dependency inputs. An existing different lock requires manual review.
Static help and `check --packages` skip both hooks and lock creation.
The compiler caches queries in memory. Separate CLI processes start fresh.
Typing metadata is collected here. Complete mode enforcement and data
baking remain WP-6.6 and WP-7.3.

Run `cargo test --locked -p hidl-std --test configuration` for original
draft fixtures and `cargo test --locked -p hidl-cli --test build` for
end-to-end output verification.
