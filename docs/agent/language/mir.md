# HIDL v1 MIR

WP-2.2 builds typed SSA in C2 from lexical resolution. WP-2.5 adds
[register emission](../../../rust/crates/hidl-compiler/src/bytecode.rs)
and [execution](../runtime/vm.md). The same graph is intended for every
tier (D1, D3, I7). The v1 baseline remains provisional.

## Lower a file and inspect the result

```rust
use hidl_compiler::{resolve, Module};
use hidl_compiler::mir::{self, Binary, Effects, FnId, Op};

let source = "func safe(x: int): bool => x != 0 && 12 / x > 1;";
let resolved = resolve(&[Module { path: "test.hor", source }]);
let module = mir::lower(&resolved).unwrap();
let f = &module.functions[FnId(1)];
let divide = f.insts.values().find(|i| i.op == Op::Binary(Binary::Div)).unwrap();
assert_eq!(divide.span.text(source), Some("12 / x"));
assert!(divide.effects.contains(Effects::TRAP));
let text = mir::print(&module).unwrap();
assert_eq!(mir::parse(&text).unwrap(), module);
```

Use an unmodified result of `resolve`. A resolver error stops lowering.
`LowerError::Unsupported` carries the source site and reason, including
type mismatches and limits. `LowerError::Invalid` is a compiler defect.
No partially generated module escapes. The module owns the source strings
to preserve byte offsets, Unicode boundaries and file identity. Its
initializer list follows the resolved dependency order. The leading
function IDs correspond to module frames, followed by resolved function
frames. A top-level function is addressable independently of its file
initializer. Nested closures have a lexical parent.

## Build and verify SSA

```rust
use hidl_compiler::mir::*;
use hidl_syntax::Span;

let mut module = Module::default();
let source = module.files.push(SourceData { path: "x.hor".into(), text: "1".into() });
let span = Span { start: 0, end: 1 };
let mut f = Function::new("one", source, span);
f.result = Type::Int;
let mut b = Builder::new(f).unwrap();
let v = b.emit(Block(0), Op::Int(1), &[], Type::Int, span).unwrap();
b.end(Block(0), Term::Return(Some(v)), span).unwrap();
module.functions.push(b.finish().unwrap());
verify(&module).unwrap();
```

The builder creates a sealed entry block. Its parameters are the arguments
followed by captured cells. Declare explicit join parameters before the
first incoming edge. Use `var`, `write` and `read` for ordinary mutable
locals. Seal each destination when its final predecessor is known. Sealing
a loop header before its back edges is an error in the caller. Discard the
builder after any construction error.

Reading an undefined local in an open block creates an incomplete block
parameter. Sealing patches every incoming arm, including distinct edges
from the same predecessor. Reads in closed blocks follow single predecessors
or install a parameter before exploring joins. The work list avoids
recursion around cycles. Redundant join parameters are legal. Elimination
belongs to optimization.

Each function has separate 32-bit typed arenas for blocks, instructions
and values. IDs are local to that function. A value definition points to
one instruction or one parameter position. Uses occur in instruction
arguments, branch tests, edge arguments and returns. `Unit` results represent
statements or procedures. They cannot flow into a value position.
Mutable captured locals use shared cells. A descendant receives a cell
through each intervening parent. A captured range variable allocates a
fresh cell in the body on every visit.

Run `verify` after construction and every future rewrite. It checks
storage ownership, signatures, lexical captures, definition uniqueness,
operand and edge types, reachable blocks, terminators, effects and UTF-8
spans, including terminator spans. Immediate dominators are computed in
reverse postorder. Intervals in the dominator tree and instruction positions
check every use, including outgoing block arguments. Errors carry the
function, block and instruction when available. Verification establishes
IR consistency. Script safety still requires runtime guards and resource
checks in later tiers.

## Current lowering boundary

| Area | Supported | Deferred or rejected |
| --- | --- | --- |
| Files and names | Standalone imports, function declarations, single-name let and var, lexical references, global initialization and stores | Empty files, packages, namespaces, project settings, annotations, const evaluation, macros and staging |
| Values | Scalars, dynamic, versions, functions, scalar lists and text-keyed maps, loose objects, [simple data structs](shapes.md), spreads, tuple destructuring, [units, motion and flat tuples](types.md) | General generics, nested tuple signatures, vectors, components, advanced struct members and classes |
| Expressions | Prefix sign and not, numeric arithmetic, text concatenation, equality, ordered chains, conditional, AND, OR, dynamic or null coalescing, dynamic guard casts | Match, membership, general ranges as values, checked typing modes, try |
| References | Direct variables, compound assignments, dynamic member and index reads, indexed assignment, optional dynamic chains, slices, flat destructuring | Member stores, compound index stores, nested patterns and implicit receivers |
| Functions | Named functions, arrows, explicit lambdas, positional direct and dynamic calls, nested captures, return and tail results, await over a supplied token, frame count or duration | Named or default arguments, generics, implicit it, recursive captures, use before capture allocation and host bindings |
| Control | Blocks, if/else, while, single-variable exclusive integer ranges, ordered collection iteration with one or two bindings, break and continue | Statements after an unconditional exit and exceptional control flow |

Unannotated parameters are dynamic. A call needs a known signature or
dynamic callee. Supply a result annotation for forward or recursive calls
before return inference, unless the function plainly gives nothing: no arrow
and no `return` with a value. Conditional branches require matching types after
contextual conversion. Unsupported dynamic arithmetic, conflicting numeric
contexts and unsupported declarations stop lowering. Recursive lowering
is limited to 48 AST levels, checked iteratively before descent.

Operands and arguments are evaluated left to right. Calls keep the callee
first. A compound assignment reads its target once before the right side.
Logical branches, comparisons and optional chains skip unselected operands.
Parentheses end an optional chain. Template holes run once, in order.
All checks and potential traps stay in the block that performs them.

Q6 confirms whole literals as int, decimal-point literals as float and
explicit f32. The draft maps int to i64 and float to f64. Direct f32
literals round once. Arithmetic uses independent operand types before
assignment conversion. Mixed comparisons retain both original operands
to allow exact int/float comparison. I8 requires wrapping signed arithmetic,
the minimum divided by minus one to wrap, zero integer divisors to trap,
and IEEE operations without fusion. `Binary::integer` implements the signed
cases. Execution-tier floating-point behavior remains untested here.

Lowering hands every variable in scope to every block. In Dev and Release the
`Joins` pass removes the block parameters that can only be one value and those
nothing reads, so neither the interpreter nor compiled code copies them at the
turn of a loop. Debug keeps them for the variables of the debugger.

## Typed list instructions

Only checked and strict files produce these. The list operand has the type
`list.T`, and the element operand or result has the type `T`.

| Text | Operands | Result | Effects | Traps |
| --- | --- | --- | --- | --- |
| `list.new` | items | `list.T` | rwt | heap limit |
| `list.copy` | list | `list.T` | rwt | heap limit |
| `list.len` | list | int | r | never |
| `list.get:U` | list, index | `T` | rt | bounds, element of another type |
| `list.set:U` | list, index, value | unit | rwt | bounds, heap limit |
| `list.push` | list, value | unit | rwt | heap limit |
| `list.pop` | list | `T` | rwt | empty list, element of another type |

`U` is 1 when the optimizer proved the index is inside the list. It never
covers the type of the element. `T` is spelled as in other types, with
`vec2`, `vec3`, `vec4`, `clsN` for class N and `enmN` for enum N; the last
five exist only in lists. A `for` loop lowers to `list.copy`, `list.len` and a
counted loop of `list.get`. The bounds pass then replaces the copy by the list
itself, clears checks and hoists the length where no instruction or callee in
between may change a list of that element type. Only Release looks into
callees, because a hot reload may replace one.

The native tiers keep a typed list as its handle, address and length. Numbers
and vectors up to three lanes are read and written in place, other elements
through a helper. Lists of `text`, `u8`, `motion` and units stay with the
interpreter.

## Text format version 1

The printer verifies before emitting canonical LF. The parser accepts
LF and CRLF, rejects duplicate or sparse arena IDs without allocating
by the supplied index, then verifies. The header is `mir 1`. Source rows
contain a quoted path and quoted source. String escapes include backslash,
quote, `\s` for space, `\r`, `\n`, `\t` and `\u` plus six hex digits.
Storage rows specify owner, type and mutability. Initializers run in listed
order. A `thread` row names each function declared with that modifier, in
ascending order. The type of function 32 is `fn32`; `f32` is only ever the
float. A function header names its source, span, optional parent, result,
formal types and captured cells after a bar. Blocks list typed parameters.
Instructions list a result, opcode and operands. Floating constants use
hexadecimal IEEE payloads. Branch edges are true then false, separated by
a bar. Effects use `!pure` or ordered letters r, w, c and t for heap reads,
writes, calls and traps. Spans use half-open byte offsets. Explicit trap
terminators encode V001 through V004.

From the Rust workspace run `cargo test --locked -p hidl-compiler --test all -- mir:: mir_invalid::`.
The four file goldens cover loops, capture forwarding, guarded comparisons
and numeric/text literals. Tests seed malformed graphs and text, then
mutate source and serialized MIR independently. Miri uses smaller stress
counts.
