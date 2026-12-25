# What a program is made for

`@if(…)` in front of a declaration, a member, a field or a statement leaves it
out unless the condition holds. The condition knows `target.os`, `target.arch`,
`profile.debug` and `config` with the `options` of `project.hor`, compares them
with `==` and `!=`, and has `!`, `&&` and `||`. The rules for the language are
in the [specification](../../spec/v1/build.md#leaving-parts-out).

`build::choose` does it on the text of one script, before anything is
resolved. What is left out becomes blank and no byte moves, so every place in
an error, a breakpoint or a stack is one of the file as it was written.
Everything behind it, reload and native images included, works with the text
that was chosen.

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

- `hidl` sets the target from `--target`, `profile.debug` from `--debug` and
  the options from `-D name=value`. `hidl build --help` in a project lists its
  options with their comments.
- Horizon does it for the scripts of a game when they are loaded and at every
  reload. `profile.debug` is false in a native image, which only a published
  game has.
- In the editor both sides are there. Two declarations of one name are allowed
  if a condition stands in front of one of them, and a condition that no
  project could answer is C005 there as well. Whether an option exists is only
  known when the program is made.
- Building writes `project.lock.hor` with the versions and hashes of the
  dependencies. Another lock that is already there has to be looked at by
  somebody.
