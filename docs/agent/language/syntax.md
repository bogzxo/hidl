# HIDL v1 syntax API

WP-1.2 provides C1 for parsing complete HIDL files and updating a token
cache after editor changes. It recognizes declarations, layout bodies, types,
expressions and staged syntax without resolving names or running macros.
Use it against the owner-approved parser baseline. Final language approval
is pending. The crate is engine-free and uses only Rust's standard library
(D1, D9, D12, I5). Source spans support I7 downstream.

The [register VM](../runtime/vm.md) consumes verified C2 output. Keep
the original UTF-8 source for diagnostics. A generic closing angle can
share a scanner token with the following assignment. Intersect token
spans with the type node before reading contextual punctuation. C1 emits
`Unary` for await and `FromEnd` for a caret bound. Only later stages
determine suspension, index validity and element guards.

## Parse source and inspect a declaration

```rust
use hidl_syntax::{parse, NodeKind, ParseOptions};

let source = "/// Count items\nlet count = 1;";
let parsed = parse(source, ParseOptions { retain_trivia: true });
assert!(parsed.errors.is_empty());
let ast = &parsed.ast;
let id = ast.nodes[ast.root].children[0];
assert_eq!(ast.nodes[id].kind, NodeKind::Let);
assert_eq!(ast.nodes[id].name.unwrap().text(source), Some("count"));
assert_eq!(ast.documentation(id, source).as_deref(), Some("Count items"));
```

Keep the matching source while reading spans. Node IDs belong to one parse.
The flat arena stores children before their parents. Each node carries a
half-open UTF-8 byte range, with name and operator anchors where applicable.
Use `Ast::operators` for comparison-chain operators in order and
`Ast::tokens_in` for punctuation and modifiers. A bare splice carries its
identifier span, an expression splice its child. The scanner retains literal
spellings, including decimal points and exponents. Q6 confirms int for 1,
float for 1.0 and explicit f32. Numeric conversion belongs to later work.

Retaining trivia preserves whitespace, the optional BOM and comments (SD28,
SD37). A multiline block comment has a token per physical line. Doc lookup
requires retained trivia and skips a single line break between doc lines.
A game that reads a scene or a prefab once uses `parse_document`. It has the
same grammar and the same messages, keeps no tokens, and borrows the text, so
what it returns can be kept after the tree is gone. All nodes are in two lists.

```rust
use hidl_syntax::{NodeKind, parse_document, spoken};

let source = "scene 3d\nentity \"Big door\" { position: (0, 1, 0) }";
let tree = parse_document(source).expect("no mistakes");
let scene = tree.children(tree.root()).next().unwrap();
let entity = tree.children(scene).next().unwrap();
assert_eq!(tree.kind(entity), NodeKind::Entity);
// `name` is as written, `spoken` takes the quotes away.
assert_eq!(spoken(tree.name(entity).unwrap()), "Big door");
```

Use `parse_bytes` to diagnose ill-formed UTF-8 at ingress. An L001 encoding
error yields an empty tree covering the original byte extent and an EOF token.
A text of more than 1 GB is refused with an L001 as well.

## Repair an edit and reuse unchanged lines

```rust
use hidl_syntax::{Document, EditError, ParseOptions, parse};

let mut file = Document::new("let title = \"雪\"\r\nlet next = 2;\nlet end = 3;");
let opts = ParseOptions::default();
let broken = file.parse(opts);
assert_eq!(broken.errors[0].code, "P002");
assert_eq!(broken.errors[0].insert, Some(";"));
let at = file.source().find('\r').unwrap();
let stats = file.edit(at..at, ";").unwrap();
assert_eq!(stats.rescanned, 1);
assert_eq!(stats.reused_suffix, 2);
assert!(file.parse(opts).errors.is_empty());
assert_eq!(file.parse(opts), parse(file.source(), opts));
let mid_scalar = file.source().find('雪').unwrap() + 1;
assert_eq!(file.edit(mid_scalar..mid_scalar, "x"), Err(EditError::InvalidRange));
```

Edit ranges refer to the current source before replacement. Invalid ranges
leave it unchanged. The cache stores outgoing comment, interpolation and
hole states with opening spans. It rescans the touched line, allowing for a
CRLF boundary, then stops at an aligned unchanged suffix with matching input
state, including shifted openers. Lines retain their original scan coordinates.
Only the packed end index shifts on length changes. The contiguous source
can also move bytes on insert or delete and line count changes can move
line records. Materializing owned tokens applies pending shifts, including
diagnostic anchors. Compact parsing borrows that stream. Flattening tokens
and building the AST still process the entire file. Only lexing is incremental.

Each C1 diagnostic has error severity. Use `related()` for opener and
offending spans. L002 covers the entire malformed number and marks the
first invalid part or missing digit. Version components fit u32.
L003 covers escapes, comments and
interpolation. P001/P002 identify missing punctuation at insertion points.
P003/P004 identify expected syntax or misplaced structure. P005 marks invalid
targets or control flow. P006 rejects unquoted splices. Continue inspecting
surviving declarations even if errors are present. The parser bounds recursive
descent at 64 nested parser contexts and the scanner at 256 stacked modes.
These are implementation limits for pathological input, separate from VM
call depth.

From the HIDL Rust workspace, run `cargo test --locked -p hidl-syntax`
for syntax, both corpus modes, edits, fuzz smoke tests and these examples.
Use `cargo test --release --locked -p hidl-syntax --test fuzz` with
`HIDL_FUZZ_CASES=250000` for a longer deterministic run, and
`HIDL_FUZZ_SEED` for other inputs. The program takes at most 1 GB of memory.

## Editor measurements

Run `cargo bench --locked -p hidl-syntax --bench edits`. The benchmark
uses 6,000 CRLF lines with a BOM, interpolation, calls and comments,
345,783 bytes and 114,001 compact tokens. It replaces 10 with 20 or 200
and back on zero-based lines 1 and 3,000. One warm-up batch precedes seven
timed batches of 400 edits or eight edits with compact parsing and drop.
Each edit rescans one line. Values are median ns per operation on a Windows
Ryzen 5 5600X, rustc 1.100.1, on 20 December 2026. The paired runs used
the saved pre-change executable and the same release workload afterward.

| Location | Operation | Before | After |
| --- | --- | ---: | ---: |
| Start | Same length | 72,500 | 1,055 |
| Start | Length change | 152,366 | 9,074 |
| Start | Length change and parse | 10,841,387 | 8,611,762 |
| Middle | Same length | 29,024 | 996 |
| Middle | Length change | 60,576 | 4,822 |
| Middle | Length change and parse | 10,537,150 | 9,046,837 |

The original path split and re-appended the suffix and rewrote token
spans on length changes. Host load varied, especially for the original
start edit (355,854 ns same-length in the first run). Use local repeats
for performance work. These are observations, never CI thresholds.
