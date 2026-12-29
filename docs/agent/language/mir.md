# HIDL v1 MIR

Typed SSA intermediate representation built in `hidl-compiler` from lexical resolution, lowered to [register bytecode](../../../rust/crates/hidl-compiler/src/bytecode.rs) and executed on the [register VM](../runtime/vm.md) or native tiers.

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

- Pass an unmodified `Resolution` to `mir::lower` (any resolver error stops lowering).
- `LowerError::Unsupported` reports source-site errors, type mismatches, and limits, while `LowerError::Invalid` indicates an internal compiler defect.
- No partial module escapes on error.
- The MIR module owns source strings to preserve byte spans, UTF-8 boundaries, and file identities.
- Module initializers follow resolved dependency order, leading `FnId`s map to module frames followed by functions, top-level functions are addressable independently of initializers, and nested closures record their lexical parent.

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

- `Builder::new` creates a sealed entry block whose parameters are formal arguments followed by captured cells.
- Declare explicit join parameters before the first incoming edge, use `var`/`write`/`read` for mutable locals, and seal each block once all predecessors are known (sealing a loop header before back edges is a caller error).
- Discard the builder after any construction error.
- Reading an undefined local in an open block inserts an incomplete block parameter patched upon sealing using an iterative worklist to avoid cycle recursion (redundant join parameters are valid).
- Each function owns separate 32-bit local arenas for blocks, instructions, and values.
- `Unit` results can't flow into value operands.
- Mutable captured locals use shared cells forwarded through intermediate parents, and captured range variables allocate fresh cells per iteration.
- Run `verify(&module)` after construction and after every pass: it checks storage ownership, signatures, captures, definition uniqueness, operand/edge types, reachability, terminators, effects, UTF-8 spans, and dominance via reverse-postorder immediate dominators.
- Verification guarantees IR consistency, while script safety still relies on runtime guards and resource limits.

## Current lowering boundary

| Area | Supported | Deferred or rejected |
| --- | --- | --- |
| Files and names | Standalone imports, function declarations, single-name let and var, lexical references, global initialization and stores | Empty files, packages, namespaces, project settings, annotations, const evaluation, macros and staging |
| Values | Scalars, dynamic, versions, functions, scalar lists and text-keyed maps, loose objects, [simple data structs](shapes.md), spreads, tuple destructuring, [units, motion and flat tuples](types.md) | General generics, nested tuple signatures, vectors, components, advanced struct members and classes |
| Expressions | Prefix sign and not, numeric arithmetic, text concatenation, equality, ordered chains, conditional, AND, OR, dynamic or null coalescing, dynamic guard casts | Match, membership, general ranges as values, checked typing modes, try |
| References | Direct variables, compound assignments, dynamic member and index reads, indexed assignment, optional dynamic chains, slices, flat destructuring | Member stores, compound index stores, nested patterns and implicit receivers |
| Functions | Named functions, arrows, explicit lambdas, positional direct and dynamic calls, nested captures, return and tail results, await over a supplied token, frame count or duration | Named or default arguments, generics, implicit it, recursive captures, use before capture allocation and host bindings |
| Control | Blocks, if/else, while, single-variable exclusive integer ranges, ordered collection iteration with one or two bindings, break and continue | Statements after an unconditional exit and exceptional control flow |

- Unannotated parameters default to `dynamic`, and calls require a known signature or dynamic callee.
- Forward and recursive calls require an explicit return annotation unless the function returns void (no `=>` and no value `return`).
- Conditional branches must converge to matching types after contextual conversion.
- AST lowering depth is capped at 48 levels, checked iteratively before descent.
- Evaluation runs left to right with callee first, compound assignment targets evaluated once before RHS, short-circuiting on logical/comparison/optional chains (parentheses end `?.`), and template holes evaluated once in order.
- Potential traps and checks remain in their originating block.
- `int` lowers to wrapping `i64` (`i64::MIN / -1` wraps, division by zero traps via `Binary::integer`), `float` to `f64`, direct `f32` literals round once, mixed comparisons retain original operand types, and floating-point ops don't fuse.
- In Dev and Release, the `Joins` pass removes single-value and unread block parameters, while Debug keeps them for variable inspection.

## Typed list instructions

Emitted only for `checked` and `strict` files, where list operands have type `list.T` and elements have type `T`:

| Text | Operands | Result | Effects | Traps |
| --- | --- | --- | --- | --- |
| `list.new` | items | `list.T` | rwt | heap limit |
| `list.copy` | list | `list.T` | rwt | heap limit |
| `list.len` | list | int | r | never |
| `list.get:U` | list, index | `T` | rt | bounds, element of another type |
| `list.set:U` | list, index, value | unit | rwt | bounds, heap limit |
| `list.push` | list, value | unit | rwt | heap limit |
| `list.pop` | list | `T` | rwt | empty list, element of another type |

- `U` is `1` when bounds checks were statically proved (never covering element type checks).
- Element types include `vec2`, `vec3`, `vec4`, `clsN`, and `enmN` (the last five appear only inside list instructions).
- `for` loops lower to `list.copy`, `list.len`, and counted `list.get` loops, then the bounds pass elides the copy, drops checks, and hoists length when intervening code can't mutate a list of that element type (only Release inspects callees, because hot reload can replace them).
- Native tiers manipulate numeric and up-to-3-lane vector lists inline through handle, address, and length, while lists of `text`, `u8`, `motion`, and units stay on helpers or the interpreter.

## Text format version 1

- `mir::print` verifies before emitting canonical LF text, while `mir::parse` accepts LF and CRLF, rejects duplicate or sparse IDs without index-sized allocation, and verifies.
- Header is `mir 1`, source rows quote path and text (escapes `\\`, `\"`, `\s`, `\r`, `\n`, `\t`, `\uXXXXXX`), storage rows record owner/type/mutability, initializers run in listed order, and `thread` rows list thread functions in ascending ID order.
- Function types spell `fn32` while `f32` always means 32-bit float.
- Function headers list source, span, optional parent, result, parameter types, and captured cells after `|`.
- Float constants encode hexadecimal IEEE bit patterns, branch edges list true then false separated by `|`, effects use `!pure` or ordered `r`/`w`/`c`/`t` (reads, writes, calls, traps), spans are half-open byte offsets, and explicit trap terminators encode `V001`–`V004`.
- Run `cargo test --locked -p hidl-compiler --test all -- mir:: mir_invalid::` from `rust/`.
