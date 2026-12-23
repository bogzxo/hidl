# Evaluation and faults

The bytecode VM defines observable behavior (D2, I1). All tiers must preserve
the ordered host calls, writes, results and first failing operation, including
its source range. A provably failing operation cannot be hoisted before a
conditional or removed as dead code. A compiler may fold a deterministic trap
to a trap instruction with the original span. Required constant evaluation
reports that trap as a compile error.

## Bindings, control and calls

1. Enter a lexical scope for each module, function, block, arm and iteration.
   Resolve declarations before evaluating initializers. Reading a local before
   its initializer finishes is invalid. A declaration may shadow an outer
   binding. Duplicate declarations in one scope fail except compatible
   partials. `let` freezes the binding, `var` permits assignment, and `const`
   requires an embeddable compile-time value (SD11). Binding immutability
   does not freeze a list or class. Constants are transitively immutable.
2. Destructuring evaluates the right side once, checks all names, keys and
   exact arities, then introduces bindings together. Object selection binds
   keys by name. Sequence patterns bind in position order. A failing pattern
   exposes no partial bindings.
3. Evaluate a callee, including its receiver, once before arguments. Evaluate
   arguments left to right, bind positionals before named arguments, reject
   unknown names, duplicates and missing required parameters. Evaluate omitted
   defaults in parameter order at call time in the callee's lexical scope with
   earlier parameters in scope. A bound method retains its receiver.
   Arguments pass values, including shared reference identities.
4. A block yields its final unterminated expression (SD42). An `if` with an
   `else` whose blocks both yield something is such an expression: at the end of
   a function it is the result. Fallthrough with
   no value and a bare return mean no result. A procedure call in a value
   position is an error when known and yields null through a dynamic call.
   A value-returning function must return a compatible value on every reachable
   path. `return` targets the innermost function or lambda. `break` and
   `continue` target the innermost loop in that function. A while condition is
   tested before each iteration. No implicit truthiness. Conditions require bool.
5. A closure captures the cell, including for a mutable local shared by two
   closures (SD38). Each iteration gets fresh cells. An expression with a free
   `it` supplied where a one-parameter function is expected forms an implicit
   lambda (SD41). The innermost such parameter binds it. An explicit lambda or
   a lexically bound name takes precedence. Without a known function target,
   use an explicit lambda. Chaining uses ordinary method calls (SD26).
   `filter` and `map` of a list take a lambda, an expression with `it` or the
   name of a function, also where the type of the list is not written.
6. Assignment evaluates receiver and subscript once before the right side.
   Compound assignment also reads the old value before the right side.
   Apply operator, validate, then store once. Previous effects remain on a
   failed store. Targets must denote mutable bindings, fields, elements or
   subscriptions. No assignment through optional chains, computed fields or
   swizzles.
7. In a match evaluate the subject once. Test arms in order. A pattern binds
   payloads only inside its guard and result. A false guard resumes the search.
   The first successful arm alone evaluates its result. Require coverage of
   all union/enum cases plus null if allowed, or a wildcard. Other subjects
   require a wildcard unless bool coverage is complete. Guarded arms never
   prove coverage. Duplicated unconditional cases and arms hidden by a
   wildcard are errors (SD25). See [match](examples/match.hor).

## Operators and values

- Evaluate operands left to right. Logical AND, logical OR, conditional and
  null coalescing skip the unselected operand. Coalescing tests only null.
  Optional member access on null skips the entire remaining contiguous chain,
  including argument and index expressions. Parentheses end the chain.
  A missing member on a non-null object still fails. A relational chain
  evaluates each operand at most once and stops at its first false comparison.
  Compare numbers by the numeric rules, text lexicographically by scalar value,
  and ordered units after conversion. Equality never coerces text to numbers.
- Null equals only null. Compare booleans, text, enum tags and checked references
  by value or referred declaration. Compare tuples, records, vectors and tagged
  unions by matching nominal type, case and stored elements. Struct comparison
  excludes computed members and includes open fields by name. Lists, maps,
  loose objects, classes and closures use identity. Mutable references break
  structural recursion. Reject recursive by-value layouts without indirection.
  A value copy preserves identity of referenced members.
- `+` concatenates two strings. Interpolation evaluates holes once in order
  and uses invariant formatting. Text is immutable UTF-8. Length, slices
  and indexing count Unicode scalars, invalid indexes trap, and indexing
  returns a one-scalar string. No implicit normalization or locale comparison.
  Scalars are written as decimal integers, shortest
  round-tripping float decimals, lowercase booleans, `null`, `NaN`,
  `Infinity` and `-Infinity`. Every other value is written as in a script:
  `[1, 2]`, `{ "a": 1 }` for a map, `Item { name: "sword" }` for a struct or an
  instance of a class with its fields, `Color.green` and `Form.box(2, 3)` for a
  case, `vec3(1, 0, 0)`, `100ms`. A text inside another value stands in quotes. A
  value that holds itself has `…` in that place, a function is `<function>`, and
  an entity is written with its name alone, as `entity Hero`. `print` and
  `println` write the same, and so does the debugger. None of this can fail.
- Tuples have fixed arity and zero-based constant indexes. A vector has two to
  four f32 lanes (SD7). Add or subtract equal-width vectors lane by lane.
  Multiply or divide a vector by a scalar converted to f32. A one-lane swizzle
  reads a scalar. Two to four legal letters select lanes with repetition,
  producing a vector. Use xyzw on vectors, rgba on colors and w/h on sizes
  (SD44). An absent lane fails. Colors and sizes carry their own type.
- Ranges use an inclusive lower bound and exclusive upper bound (SD6).
  Iterating a reversed int range yields nothing. In a slice, missing endpoints
  mean zero and length. A from-end bound subtracts a nonnegative int from
  length. Check both bounds without wrapping. Require lower ≤ upper ≤ length
  and lower ≥ zero. A single index must be strictly below length. Slicing a
  list copies a shallow subsequence. A text slice yields text.
- A list iterates in index order. Two-variable iteration yields index then
  value, or key then value for a map or object. One variable yields values.
  I12 preserves insertion order. Replacing keeps the slot, removing and
  reinserting appends. Proposed iteration snapshots entries shallowly at loop
  entry, so mutation does not change remaining visits. Membership checks
  elements in a list, keys in a map/object, containment in a range or substring
  in text. A missing map subscript yields null. A missing declared field or
  loose property traps. No address, allocation ID or hash is script-visible.
  See [paths](examples/paths.hor) and [records](examples/records.hor).

## Numeric core and Q6

**Owner decision, 2026-12-20.** Infer `int` for `1` and `float` for
`1.0`. Use an explicit `f32` annotation when needed. The token's spelling
matters even when its mathematical value is integral. See
[numbers](examples/numbers.hor). I8 independently requires wrapping int
overflow, integer division-by-zero traps, IEEE arithmetic without implicit
fusion and shared Rust math functions.

**Draft refinements for review.** Map int to i64 and float to f64, with f64
as an explicit alias. Keep f32 distinct. Exponent notation, with or without a
point, infers float. Non-color hex infers int. Retain digits, sign operator,
radix, point and exponent through resolution. A literal directly expected as
f32 rounds to f32 once. No trailing f suffix. A whole literal directly expected
as float initializes float. A call that finds its function only when it runs
gives a literal to an `f32` or `float` parameter the same way, and so does a
write to a field, an entry or an element of a value of unknown type. Every other
number has the type it was calculated in. A parameter, a typed field, or an
entry or element of a typed collection that has another type is V002, at the
call or at the write. A typed f32 peer contextualizes a real literal to
f32. Otherwise default each operand independently before promotion. An outer
assignment never changes an operator's meaning. Sizes, versions, units, colors
and motion literals have their own contextual rules.

| [Numeric example](examples/numbers.hor) | Type | Value |
| --- | --- | --- |
| whole, fraction | int, float | 1, 1.0 |
| exponent, scaled | float, float | 1000.0, 0.25 |
| small, narrow | f32, f32 | 0.25, 0.5 |
| whole_div, real_div | int, float | 2, 2.5 |
| mixed, wide | float, float | 1.25, 1.25 |

Further proposed details within I8 follow.

- Parse decimal and hex magnitudes exactly before range checking. Reject an
  out-of-range typed int literal. Permit magnitude 2^63 only under unary
  minus for int minimum. A fractional literal cannot initialize int implicitly.
  Round floating literals once to destination precision, ties to even.
  Reject finite source literals that round to infinity. For mixed numeric
  arithmetic with no literal context, identical kinds remain unchanged, f64
  dominates and int mixed with f32 widens both to f64. Round int to its
  destination float once. Compare mixed int/float by exact mathematical value
  when finite, without rounding the int first.
- **I8** uses signed two's-complement i64. Negation, addition, subtraction
  and multiplication wrap modulo 2^64, reinterpreted as signed. Division
  truncates toward zero. Remainder has the dividend's sign. Both trap on
  integer divisor zero. The minimum divided by −1 wraps to minimum with
  remainder zero. Constant folding and compound stores obey the same rules.
  [Arithmetic](examples/arithmetic.hor) and [division fault](examples/div_zero.hor)
  exercise these semantics. See also [overflow](examples/overflow.hor).
- f32 and f64 follow IEEE 754 with round-to-nearest ties-to-even after each
  operation. Preserve signed zero and subnormals. No reassociation, implicit
  fused multiply-add or flush-to-zero. Nonzero finite divided by signed zero
  yields signed infinity. Zero over zero yields NaN. Floating remainder uses
  truncating quotient semantics and gives NaN for zero divisor or infinite
  dividend. Comparisons with NaN are false except inequality. Positive and
  negative zero compare equal. Copies and snapshots preserve exact bits.
  Proposed freshly generated NaNs use positive quiet canonical bits
  0x7fc00000 and 0x7ff8000000000000. Math library functions use shared Rust
  implementations. I2 only promises replay on the same build and CPU family.

## Suspension, faults and replay

An awaitable call starts in caller order and runs to completion or suspension.
Only `await` may suspend a script frame (SD24, F24). Evaluate its operand once.
An already completed result continues inline. Otherwise save the continuation,
locals, code version and pending handlers, then resume once with a value or
fault. A frame wait counts future host ticks. Proposed ready order is recorded
completion order with registration order for ties. Await is forbidden in
constant evaluation, initializers requiring synchronous values and computed
getters. Suspended code keeps its old version across tick-boundary reload
unless explicitly restarted (I10, I11).

`try` evaluates its protected operand once and evaluates the fallback only
for a recoverable fault, including an awaited failure (SD45). Preserve writes
and recorded effects. Unwind only to the innermost active handler. Fallback
faults propagate outward. Proposed uncatchable limits include exhausted step,
depth or memory budgets and cancellation. A fallback cannot grant a capability
or turn a compile-time diagnostic into a value.

I4 applies to an unhandled fault at the original operation. Debug pauses with
frames and heap intact. Dev pauses at the tick boundary with the original
trace. Release unwinds to the nearest host-to-script entry, logs the error
with source line and returns null there. Debug may patch the expression,
abandon the call or replay from the start of the tick after a fix (D8).
No ordinary script fault crosses the host as a Rust panic. Catch host panics
at the binding boundary. The debugger must distinguish foreign unsafe code.
Carry source and expansion spans through all lowerings (I5, I7).

Default depth is 256 and configurable. Debug and Dev enforce step budgets.
The VM counts instructions, native tiers instrument calls and loop back-edges.
Honor host cancellation at these checks (I6). D5 and I13 permit collection
only at deterministic allocation thresholds and tick boundaries. No observable
finalizers. Rooted references keep targets alive. Stale references trap.
Effects are recorded and replayed. Engine calls run against restored world
state (D6, I3). A newly demanded live effect forks the timeline. Every external
capability is denied by default (D11). See [await](examples/await.hor) and
[diagnostics](diagnostics.md).
