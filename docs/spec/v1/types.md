# Resolution, typing and data construction

## Packages and names

The root manifest assigns one package name, version and root namespace.
A package owns its namespace tree. Reject two dependency identities claiming
the same tree. A file contributes to exactly one file-scoped namespace
under that root. An omitted namespace uses the root. Several files may
contribute disjoint declarations. A standalone script has a private module
scope and exports public declarations by file path.

1. Register package and file identities, then all declaration signatures.
   Merge explicitly partial declarations only when kind, parameters, bases,
   visibility and namespace agree. Order files by canonical package-relative
   UTF-8 path, then byte offset. This is also the tie-break for initialization.
2. A namespace using imports its direct accessible declarations without
   recursively importing child namespaces. A selector group imports exactly
   the named declarations. Standalone file imports resolve a canonical path
   relative to the importing file once. Reject paths outside the script root.
   No implicit re-export. A qualified path starts at a visible root or a
   resolved receiver. Resolve locals from nearest outward, then current
   members, file and namespace declarations, explicit imports, wildcard
   imports, then builtin names. Ties at a level are ambiguous. Within a
   construction, a sibling needs explicit `this` (SD17).
3. Top-level visibility defaults to public (SD12). Private means defining
   file at top level or declaring type as a member. Internal means package.
   A public signature cannot expose a less visible type. Class members begin
   private. Struct and interface members begin public. A visibility label
   affects subsequent members of that part until another label. No implicit
   public access to primary constructor parameters.
4. Resolve type signatures across cycles. Evaluate modules once in import
   dependency order, ordered by file within a cycle. Preserve source order
   of initializers and top-level statements within each file. Reject reads
   of an uninitialized global with the dependency chain. File imports are
   for standalone use. Projects use namespace imports.

See [imports](examples/imports.hor), [standalone import](examples/legacy_path.hor)
and [visibility failure](examples/visibility.hor).

## Typing modes (D10, D14, I9)

Select the command-line mode over the project's setting over loose. The
strict shorthand is equivalent to setting strict explicitly. Conflicting
command-line modes are an error. A namespace listed under allow_loose and
its descendants select loose. An explicit file-level loose header is permitted
only where the project allows that exemption, or in a standalone loose script.
Compiler-generated declarations inherit the destination mode.

| Rule | Loose | Checked | Strict |
| --- | --- | --- | --- |
| Known impossible operation or wrong annotation | error | error | error |
| Unconstrained binding, field, parameter or result | dynamic | W001 per implicit site | T001 per implicit site |
| Explicit dynamic | allowed | allowed | allowed |
| Possibly null receiver | runtime check | runtime check | prove non-null or use safe access |
| Anonymous record literal | structural loose object | inferred fields | require a known struct target |

Use expected types from annotations, return sites, members, parameter slots,
collection elements and match results. Infer locals from initializers.
Infer an unannotated function result from all reachable returns and its tail.
A missing result on one continuing path is incompatible with a required value.
Use an expected function type to infer lambda parameters. No inference from
arbitrary downstream calls to a public function. For unconstrained recursion,
require an annotation or apply the implicit dynamic rule. Equal branch types
join unchanged. Joining null and T gives T?. Combine numeric types by the
[numeric rules](evaluation.md). Otherwise use a unique common declared
supertype or the implicit dynamic rule. Empty collections need a target to
infer element types. Static contradictions stay errors in all modes.

Narrow stable paths on equality or inequality with null in each successor,
including short-circuit right operands and the successor of an early exit.
Merge by intersection of facts. Kill facts after reassignment, unknown calls
that may change a captured or mutable path, and suspension. Optional chaining
returns a nullable result. Coalescing narrows the remaining path. A checked
cast verifies its destination at the cast span. No unchecked reinterpretation
or string-to-number conversion.

Every dynamic-to-typed parameter, return, store, host result, collection
mutation and reload migration checks the target before publishing the value.
If a dynamic object enters a struct, validate it and materialize a complete
record. Retain an element contract on aliased collections so an untyped alias
cannot insert an invalid element. A guard may be omitted only with proof.
Strict Release still checks explicit dynamic boundaries when needed. See
[nullable flow](examples/nullable.hor) and [failed cast](examples/cast.hor).

## Nominal types

- A struct declares ordered data fields, methods and computed fields. Struct
  values compare by stored value. A `with` expression copies stored fields
  shallowly, applies explicit changes and rechecks constraints. Existing
  fields are already supplied, so a default depending on an overridden field
  does not rerun. Computed members remain live (SD14). A computed read runs
  the body against the current receiver. It has no setter. Detect recursive
  computed reads and report the member cycle.
- Class construction allocates identity, binds primary parameters and
  initializes the base then fields in declaration order. Proposed bases
  require a zero-argument or fully defaulted constructor. An abstract class
  cannot be instantiated. A class and its methods are sealed by default.
  A single open or abstract class base may precede nominal interfaces.
  An override must match a virtual or abstract signature and cannot narrow
  visibility. No property accessor syntax. A public computed member may
  expose private mutable state. Static members have no receiver.
- Interfaces are nominal and may inherit interfaces. A body supplies a
  default. Require an explicit implementation for conflicting defaults or
  remaining abstract members on a concrete type. An omitted method body is
  legal only for an abstract or interface declaration. Extensions add methods
  in visible namespaces, never storage. An applicable real member wins.
  Two applicable extensions at the same priority are ambiguous.
- Type parameters are invariant. Bind them positionally in type arguments and
  infer function type parameters by unifying argument types and expected
  result with the signature. Check each interface constraint after substitution.
  Reject unresolved or conflicting substitutions. Value calls have no explicit
  angle argument list (SD21). A target literal can supply an instantiated
  generic struct. See [types](examples/types.hor).
- Enums have distinct nominal cases. A bare case needs an expected enum
  (SD22). A qualified case works independently. A union is a tag and exactly
  one case payload. Cases with parameters require typed, distinct names.
  Matching binds the payload positionally with exact arity. Tags follow
  declaration order. See [match](examples/match.hor).
- Events keep ordered subscriptions, including repeated registrations.
  Add with plus-assignment, remove the most recent equal handler with
  minus-assignment. Only the declaring class may raise one. Dispatch
  snapshots the listener sequence on entry. Subscription changes are part
  of replayable state. Exported host types are sealed classes and may
  implement declared interfaces. See [behavior](examples/behavior.hor).

Structs and classes have fixed declared field offsets. Loose objects may use
hidden classes. Sealed dispatch is direct, virtual dispatch follows the actual
class and interface caches must preserve the same resolution. Union storage
reserves the largest payload. Reload migrates fields by name and validates
types and defaults. A changed class hierarchy rejects the swap.

## Construction algorithm

1. Resolve an explicit type or contextual target. A struct construction may
   bind an instance name in its enclosing scope. A targetless braced literal
   fails. An anonymous object uses SD18. Map literals take their key and
   value types from context. Lists use bracket literals. Proposed initial map
   keys are text. Computed keys must satisfy the key type.
2. Apply a style first. Evaluate explicit values, spreads and keys in source
   order once. Proposed spread copies own entries shallowly in iteration
   order. A later explicit field may replace a spread or style slot without
   moving it. Two explicit occurrences conflict. A dotted property builds
   nested entries. Reject crossing a scalar. A flag supplies true. One unnamed
   primary value fills the unique primary field. A second unnamed value or
   explicit duplicate fails. Children occupy a separate ordered sequence.
3. During explicit evaluation `this` exposes supplied earlier fields.
   Uninitialized reads fail. After explicit values, evaluate missing defaults
   in declaration order, resolving dependencies on other defaults on demand.
   Evaluate each once per instance in the declaration scope with the new
   receiver. Detect cycles and name every participating field. Fresh list
   defaults never alias another instance's list. A missing nullable field
   without a default becomes null. Explicit null never triggers a default.
   Missing required fields are errors on the whole literal.
4. Validate types and inclusive range constraints. Reject unknown fields at
   their keys with a nearest visible suggestion. A final ellipsis opens a
   struct to additional dynamic fields after the fixed prefix. Preserve extras
   in insertion order. Iterate supplied fields in insertion order, then
   missing defaults in declaration order, independently of physical offsets.
   A failed construction never publishes a partially initialized result.
5. A table needs a list-of-shape target. Resolve header names to unique stored
   fields. Check row widths, evaluate cells left to right in row order and
   construct one struct per row using the same defaults and checks (SD19,
   F34). A missing column can use a default. Empty cells are invalid.
6. The ordinary function layer (SD20) combines compatible records left to
   right. Proposed semantics preserve explicitly supplied fields over
   later omitted defaults, replace lists atomically, then fill remaining
   defaults. This requires retaining presence metadata for layered inputs.
   See [settings](examples/settings.hor) and [moves](examples/moves.hor).

## The 3D world

A project is 3D if one of its documents starts with `scene 3d` or `prefab 3d`. Only then do its scripts
see `physics3d`, `pipeline3d` and the types of the 3D engine, such as `CharacterBody3D` and `Hit3D`.
A script's own declaration of such a name wins over the engine's. All of it stands in one table,
`hidl-compiler/src/gameplay/schema/`, which the compiler, `hidl check` and the editor share.

What `me`, `nodes` and `scene` mean depends on the document a behaviour is written for or attached in:

| Expression | Type |
| --- | --- |
| `me.transform.at`, `.rotation`, `.orientation`, `.forward` | `vec3`, `vec3` in degrees, `quat`, `vec3` |
| `me.body` | The component of that name on the entity, or what `expects` says |
| `nodes.Pivot.arm.length` | The entity below `me`, its component, the type of the field |
| `physics3d.raycast(...)` | `Hit3D?`, so check it for `null` first |
| `me.animator.time`, `.play("Run", 0.2)`, `.stop()` | `float`, nothing, nothing |
| `pipeline3d.gi` | One of the names in the table |

An unknown member is an error, and so is a write to one that can only be read. A behaviour without a
target, or with one that isn't found, keeps dynamic nodes. If a behaviour is in several documents that
differ in a component, that component stays dynamic.

The engine calls these functions of a behaviour when something happens, if it has them:

| Function | When |
| --- | --- |
| `func on_hit(hit)` | In 2D, for each hit the entity took. `hit` has `damage`, `knockback` and `source` |
| `func on_contact(contact)` | In 3D, when something touches the entity and when it lets go. `contact` has `entity`, `began`, `sensor`, `point` and `normal` |
| `func on_finished(clip: text)` | In 3D, once in the tick in which an animation with `loop` off reaches its end. The `Animator3D` is on the entity. If it is on one below, the nearest entity above it whose behaviours have the function is told |

Two annotations tell more about a parameter or a field of a component:

| Annotation | On | Checked |
| --- | --- | --- |
| `@color` | `vec3` or `vec4` | The type |
| `@asset("model")`, or `"texture"`, `"sound"`, `"prefab"`, `"material"` | `text` | The type, the kind, and that the default names a file of the project |
