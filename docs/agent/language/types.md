# Types and guards

WP-6.1 checks annotations while building typed MIR. Use the C2 entry
point below for a resolved project. Normal compilation exposes the same
type diagnostics under `CompileError::Type`. A failed compile has no
executable code. Unsupported constructs keep a separate lowering error.

```rust
use hidl_compiler::{Module, resolve, types, mir};
let files = [Module {
    path: "move.hor",
    source: "func active(x: dynamic): frames => x; let start: frames = 3;",
}];
let resolved = resolve(&files);
let module = types::check(&resolved).unwrap();
let printed = mir::print(&module).unwrap();
assert_eq!(mir::parse(&printed).unwrap(), module);
```

## Boundaries

I7 retains the source site on MIR and emitted code. I9 covers parameter
binding, returns, stores, captured cells, casts, struct materialization
and collection mutation. A dynamic value crossing a typed boundary runs
`GuardType` or the boolean specialization. A collection keeps its contract
against the full generational handle. Push and indexed writes check this
contract immediately before mutation even through an untyped alias.
Record construction validates fields before publication. Tuple annotations
check both arity and component types. Script tuples are immutable.

A V002 violation pauses Debug at the instruction, defers the Dev pause to
the tick boundary and unwinds the Release host call to null with a log.
Static failures carry a source span. T004 identifies incompatible units,
T005 an invalid motion, T009 an invalid numeric literal and T010 other
type contradictions. Report the original source slice when showing a fix.

## Typed lists

A file under `typing: checked` or `strict` without a `loose;` header checks
`list<T>` while it compiles. `T` is one of `int`, `f32`, `float`, `bool`,
`text`, a unit, `vec2`, `vec3`, `vec4`, a struct, an enum or a sealed class.
The type follows the list through variables, fields, parameters, results,
literals, `xs[i]`, `xs[^i]`, `xs[i] = v`, `xs[i] += v`, `push`, `pop`, `len`,
`filter` and both forms of `for`. A value of another type is T010, reported at
the value: `A list<int> cannot hold '"a"', which is text.`

- `[]` is a list of whatever type the place it goes to asks for. A binding
  without an annotation takes the type of its items when they all have the
  same one: `let xs = [1, 2]` is a `list<int>`. An empty or mixed literal
  there stays dynamic.
- `list`, `list<dynamic>` and lists of behaviours, open or abstract classes,
  nullable values or other lists stay dynamic. There is no type named `any`.
- `for` visits the elements the list had when the loop began. The compiler
  leaves out the copy when the body cannot change the list.
- `pop` on an empty list faults like `xs[^1]`: V003 with index -1, length 0.
- An instance or enum element may be null, as a field of that type may.
- A list argument reaches a `thread func` frozen. A parameter declared
  `list<T>` receives a list of its own instead, in every typing mode.

Dynamic code and the host can still hold a typed list. The runtime checks the
elements once when a list first becomes a `list<T>` and each write a script
makes after that. The host may write behind this check, so every typed read
compares the type of the element and faults with V002 when it differs.

Loose files compile as before and none of this applies to them.

## Unknown members

In the same files a member that the type of its receiver does not have is
T010, reported at the name, with a suggestion where there is a close one:
`list<int> has no member 'remove_at'. Did you mean 'remove'?` Without this
check the access would fault with V004 when the line runs. It covers `list<T>`,
text, `Buffer<T>`, tasks, vectors, tuples, structs, enums and sealed classes,
and assignments as well as reads.

A name is accepted when the type does not say everything the value has:
`dynamic`, maps, frozen values, open structs, behaviours, and classes that are
open, abstract or have a base.

## Awaiting a time

`await 30fr`, `await 500ms` and `await 2s` wait that long and give null, as
`await wait(30fr)` does. So does a variable, field or other expression that
holds a frame count or duration, also behind `dynamic`. What a call gives back
is its result, so `await cooldown()` is the duration `cooldown` returned.

A block used as a value is worth its last expression. If it ends in an
assignment, a declaration or a loop, it is worth null, as in the arm
`Mood.Idle => { mood = Mood.Chase; }` of a `match`.

## Scalars and dimensions

- The owner chose int for 1, float for 1.0 and explicit f32 for narrow
  values. Here int is wrapping i64, float is f64 and f64 is also accepted
  by name. A direct f32 literal rounds once. A typed f32 peer can supply
  context for a real literal. A number written as an argument takes the float
  type of the parameter, also if only the running call finds out what it calls.
  A write to a field of a value of unknown class, or to a typed list or map
  behind such a value, follows the same rule. A calculated `float` never changes
  by itself. The call or the write fails with V002, and `as f32` behind
  the value converts it. Assignment does not retype division. I8
  requires zero integer divisors to trap and no implicit float fusion.
- F8, SD2 and SD33 give a bare literal the unit of its target field.
  Length defaults to px, angle to deg, duration to ms and frames to fr.
  Explicit px, pt, em, %, deg, fr, ms and s keep their dimensions.
  Length can retain a relative value until a layout context is supplied.
  The VM uses `UnitContext` for dpi, em size and extent. A missing factor
  fails conversion. Seconds and milliseconds convert directly.
- Frames use signed integral arithmetic. Frame and time operations cannot
  mix implicitly. Host `UnitContext::convert` can cross that boundary with
  a positive finite rate and rejects fractional frame results.
- Motion accepts a literal or literal text constant with numpad directions
  and distinct buttons. Standalone examples use P and K. Pass an explicit
  host alphabet to `types::check_with_buttons` and then emit that MIR.
  The verifier and runtime read the same alphabet.

## Verification and scope

Run `cargo test --locked -p hidl-runtime --test types` and repeat with
`--release`. Each build exercises all three script profiles. Also run
`cargo test --locked -p hidl-compiler --test bytecode` and
`cargo run --locked -p hidl-conformance -- --available`. See
[conformance](conformance.md) for the pending inventory.

This implementation covers scalar and flat tuple annotations, typed
collections and data structs. General inference and field specialization
belong to WP-6.2, nominal declarations to WP-6.5 and typing modes and
flow narrowing to WP-6.6. General constant evaluation belongs to WP-2.8.
The type pass does not establish a VM timing win, remote CI or final
owner acceptance.
