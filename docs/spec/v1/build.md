# Build phases, references and metaprogramming

## Manifest and staging (D13, D15)

Use [project.hor](examples/project.hor) with [staged.hor](examples/staged.hor).
The following processing order avoids making an entry point depend on its own
execution.

1. Read the project block as the builtin Project struct without invoking
   project code. Require a unique package name, root namespace, three-part
   version and a typed entry for executables. Read typing, allow_loose,
   dependencies and option declarations. Index symbolic paths now and
   resolve them against the declaration graph before emitting output.
   The generated project.lock.hor pins resolved packages and input identities.
   A static query may show unresolved paths but cannot execute build hooks.
2. Register option names, docs, types and defaults. Infer static option
   types from defaults. Proposed `Build.option` takes a literal name, a type
   value and a named default. Collect such direct, unconditional registrations
   before running the hook. Reject duplicate names, conflicting definitions,
   unknown command-line names, invalid conversions and repeated overrides.
   Apply typed `-D name=value` over defaults. The build help surface reads
   the same metadata and attached doc comments. Reserve target selectors for
   platform and architecture. Expose immutable config entries, config.has,
   target.os, target.arch, target.has_jit and profile.name. The debug
   shorthand is true only in Debug.
3. Run the optional build function once in the sandbox with a Build value.
   It may exclude a resolved namespace or define a typed configuration
   constant. A define name obtained with nameof must resolve to a declared
   option or definition slot. Reject build dependencies on excluded runtime
   bodies or a cyclic option computation. Freeze the resulting configuration.
4. Parse all source branches. Evaluate conditional annotations against frozen
   config and declared compile-time values. An annotation guards its single
   following declaration or entry. A staged conditional selects a block.
   Resolve and type-check both arms in isolated scopes. Untaken code emits no
   instructions, exports, runtime effects or compile-time effects. Structural
   macro expansion needed for checking remains sandboxed. A reference to a
   removed declaration from retained code fails. An untaken compile_error call
   is checked for correct signature without being executed.
5. Evaluate required constants and staged blocks in dependency order, breaking
   independent ties by module then source order. A staged expression runs once
   per cache identity and embeds its result. A staged block may emit checked
   declarations including constants visible in the enclosing scope.
   A comptime function cannot be invoked by runtime code. Ordinary functions
   callable at compile time must be transitively pure. A reached compile_error
   stops the query at its source span. A constant must serialize deterministically.
   Reject live closures, suspended frames and host resources in embedded data.
6. Validate the final entry signature, one list of text argument and an int
   result. Reject an excluded entry, invalid visibility or unresolved required
   dependency. Evaluate packaged data at build time in Release (D13) and
   at load time in development profiles. Runtime-loaded data uses the same
   language semantics and explicit host capabilities.

## Sandbox, query identity and diagnostics

Use the reference VM through C2's Evaluator interface supplied by the host
(C3 implements it). The compiler never imports the runtime implementation.
The build sandbox grants only typed configuration, declared input resources,
pure library functions, bounded syntax construction and scoped semantic
queries. Reject ambient file access, path traversal, clock, entropy, network,
process, environment, FFI, suspension or engine calls. This rule also applies
inside helpers, macros and dependency code. A runtime capability grant cannot
authorize an effect during compilation.

Account instruction steps, call depth, generated nodes and logical bytes per
query and transitively for its children. A budget fault is a compile error
with the complete staged call and expansion trace. Detect dependency cycles
before waiting on a query. Publish results only on success. No partial output
or writes escape a failed evaluation.

The cache identity covers the language/toolchain versions, source and reachable
code, instantiated types, syntax including queried trivia, frozen configuration
and target/profile, dependency lock, declared input identities and bytes,
semantic query results and budgets. Record the precise dependency edges.
Sort unordered inputs by canonical key. Ordered source lists retain their order.
Never key by absolute machine path, timestamp, address or thread scheduling.
An unchanged query reuses its result including provenance. An input change
invalidates dependent queries transitively. A changed generated type follows
normal reload rules at safe points. The planned build debugger can trace staged
calls and replay them with their recorded inputs.

## Macros and generators

- An annotation macro receives Syntax.Decl and returns a declaration list
  replacing that declaration in place. Preserve the original explicitly in
  the result when augmenting it. Remove the applied annotation first. Expand
  multiple annotations in lexical order. Resolve builtin annotations before
  user expansion. Reject repeated expansion cycles.
- A function macro receives unevaluated expression nodes and returns an
  expression. The exclamation suffix marks expansion. Arity and syntax kinds
  must match the macro signature. A splice containing an expression inserts
  syntax. Runtime evaluation happens once per use of that syntax. Introduce a
  hygienic temporary when using a value twice with one evaluation.
- A quote builds a syntax subtree. Backtick followed by an identifier or
  parenthesized staged expression splices a node, identifier or representable
  constant of the expected kind. One expression yields Syntax.Expr. One
  declaration yields Syntax.Decl. A sequence requires a list context.
  Reject a mismatched kind at its splice. Ordinary introduced names bind
  hygienically at definition scope with fresh local identities. Spliced syntax
  retains call-site bindings. Explicit ident(text) creates a caller-visible
  identifier, validated for spelling and collisions.
- A generated declaration publishes its promised kind and name before forcing
  its generator. On first demand resolve typed inputs, then run the generator
  once per cache identity. Require its list to define exactly one matching
  promised declaration and reject extra conflicting names. An asset-backed
  path grants access to that declared asset alone. No registry or runtime
  directory scan. See [macros](examples/macros.hor).
- Type-check expansions under the destination mode. Record definition,
  invocation, splice and generated ranges as an expanded-from chain. Primary
  blame goes to offending input syntax, otherwise the invocation. Preserve
  generated spans for diagnostics, debugging, hover and navigation. Expose
  syntax, field docs, annotations, ranges, function signatures and source spans
  through read-only compile-time semantic queries. A query on an unfinished
  expansion reports a cycle. Only opted-in reflected types retain field names
  and docs in Release. nameof returns the declared name after resolution.

## D16 checked references

A resolvable name binds to a declaration identity and kind. Rename updates the
use, hover exposes the target, and missing, ambiguous, invisible or wrong-kind
targets are static errors. A string never implicitly becomes a reference.
Plain qualified names in typed reference positions bind directly. F10's
explicit ref produces a checked reference to a named declaration without
evaluating its value. It cannot reference a temporary or a dynamic property.
References are independent of runtime arena handles.

| Domain | Required target |
| --- | --- |
| Entry and keybinding command | Accessible function of the required signature |
| Assets and generator inputs | Indexed resource of the requested kind in the declared input set |
| Task dependencies, styles and themes | Named declaration of the corresponding type |
| Golden comparison | Named golden of a compatible result type |
| Historical read | Typed tag plus a source expression resolved at that revision |
| Build exclusion and loose exemption | Declared namespace |
| Package dependency | Known package name and a three-component version token |

Generate stable namespaces from indexed folders, tables and repository refs.
Report normalized-name collisions with both origins. The historical read
function takes a tag and unevaluated expression. Evaluate against indexed
content at that revision without changing a checkout. The golden comparison
uses a checked right operand. These are syntax contracts for future features.
See [references](examples/references.hor). Source strings remain legitimate
for user text, option declarations, config.has keys, a standalone file import
(SD10 and module rules) and genuinely runtime-supplied paths. They cannot
replace an indexed asset, declaration, tag or namespace.
