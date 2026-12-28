# Conditional compilation and project builds

`build::choose` evaluates `@if(...)` directives on raw script text before name resolution, keeping declarations, members, fields, and statements only when their conditions hold ([specification](../../spec/v1/build.md#leaving-parts-out)).

- Conditions read `target.os`, `target.arch`, `profile.debug`, and `config.<option>` from `project.hor` using `==`, `!=`, `!`, `&&`, and `||`.
- Excluded spans are replaced with spaces of identical byte length so every downstream diagnostic, breakpoint, and stack span matches the original file.
- All later passes—including hot reload and native images—operate on the filtered text.

```rust
use hidl_compiler::{Module, build::{Data, Recipe, Target, choose}, packages::Purpose};
let source = r#"project {
    name: "arena", namespace: Arena, version: 1.0.0, entry: Arena.main,
    options: {
        /// Report each transition.
        trace: false,
    },
}"#;
let recipe = Recipe::read(Module { path: "project.hor", source })?;
assert_eq!(recipe.options["trace"].doc, "Report each transition.");
assert_eq!(recipe.options["trace"].default, Data::Bool(false));

let target = recipe.target(Purpose::Run, &["trace=true".into()], Target { os: "web".into(), ..Target::default() })?;
let script = "@if(config.trace) let a = 1; @if(target.os == \"windows\") let b = 2;";
let chosen = choose(script, &target).unwrap().unwrap();
assert_eq!(chosen.trim(), "let a = 1;");
assert_eq!(chosen.len(), script.len());
# Ok::<(), String>(())
```

- The CLI maps `--target` to `target`, `--debug` to `profile.debug`, and `-D name=value` to `config` options.
- Running `hidl build --help` inside a project lists its declared `options` and their doc comments.
- Horizon applies `build::choose` on script load and every hot reload, setting `profile.debug` to `false` in published native images.
- Editor analysis keeps both branches active, permits duplicate declarations when at least one is guarded by `@if`, and reports unsatisfiable conditions with `C005`.
- Whether a `config` option exists is validated at build time.
- Building writes `project.lock.hor` with dependency versions and hashes, and an existing differing lockfile requires manual review.
