# HIDL v1 syntax API

`hidl-syntax` parses complete HIDL source files and maintains an incremental line-based token cache for editor edits. It depends only on the Rust standard library and feeds spans downstream to the compiler and [register VM](../runtime/vm.md).

- Retain the original UTF-8 source string whenever inspecting spans or diagnostics.
- A closing generic `>` can share a scanner token with a following `=`, so intersect token spans with the type node before reading contextual punctuation.
- The parser emits `Unary` for `await` and `FromEnd` for caret (`^`) bounds, leaving suspension, bounds, and guard semantics to later phases.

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

- Node IDs belong to a single parse, and the flat arena stores children before their parents.
- Each node stores a half-open UTF-8 byte span plus name and operator spans where applicable.
- Use `Ast::operators` for comparison-chain operators in order and `Ast::tokens_in` for punctuation and modifiers.
- Bare interpolation splices store their identifier span, while expression splices store their child expression.
- Literal spellings are preserved verbatim (`1` is `int`, `1.0` is `float`, and `f32` is explicit).
- Setting `retain_trivia: true` preserves whitespace, an optional BOM, and comments (multiline block comments emit one token per physical line, and `documentation` requires retained trivia and skips at most one line break between doc lines).
- Use `parse_document` for one-shot scene or prefab parsing: it shares the grammar and diagnostics, keeps no token array, stores all nodes in two lists, and borrows from the source text.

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

- Use `parse_bytes` to validate UTF-8 at ingress: invalid UTF-8 emits `L001` with an empty tree covering the full byte range and an EOF token.
- Inputs larger than 1 GB are rejected with `L001`.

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

- Edit byte ranges refer to the pre-edit source, and invalid ranges leave the document unchanged.
- The line cache records outgoing comment, interpolation, and splice states with opener spans.
- Edits rescan the touched line (accounting for CRLF boundaries) and stop at the first aligned suffix whose input state matches.
- Lines keep original scan coordinates while packed end indices shift on length changes, and pending shifts apply when owned tokens or diagnostics are materialized.
- Only lexing is incremental: compact parsing borrows the stream while AST construction still processes the whole file.
- Every syntax diagnostic has error severity and exposes opener or offending spans via `related()`.
- Diagnostic codes: `L002` malformed numbers (version components fit `u32`), `L003` escapes/comments/interpolation, `P001`/`P002` missing punctuation at insertion points, `P003`/`P004` expected or misplaced syntax, `P005` invalid assignment targets or control flow, and `P006` unquoted splices.
- Surviving declarations remain inspectable when errors occur.
- Hard implementation limits cap recursive descent at 64 nested parser contexts and the scanner at 256 stacked modes (separate from VM call depth).
- Run `cargo test --locked -p hidl-syntax` from `rust/` for syntax, corpus, edit, fuzz smoke, and doctest suites.
- Run `cargo test --release --locked -p hidl-syntax --test fuzz` with `HIDL_FUZZ_CASES=250000` for extended deterministic fuzzing and `HIDL_FUZZ_SEED` for alternate inputs (the binary caps memory at 1 GB).

## Editor measurements

Run `cargo bench --locked -p hidl-syntax --bench edits`. The benchmark uses 6,000 CRLF lines (345,783 bytes, 114,001 compact tokens) with BOM, interpolation, calls, and comments, toggling `10` to `20` or `200` on zero-based lines 1 and 3,000 (1 warm-up batch plus 7 timed batches of 400 edits, or 8 edits with compact parse and drop). Reference medians (ns/op, Windows Ryzen 5 5600X, rustc 1.100.1, 20 December 2026, paired release builds; observations only, not CI thresholds):

| Location | Operation | Before | After |
| --- | --- | ---: | ---: |
| Start | Same length | 72,500 | 1,055 |
| Start | Length change | 152,366 | 9,074 |
| Start | Length change and parse | 10,841,387 | 8,611,762 |
| Middle | Same length | 29,024 | 996 |
| Middle | Length change | 60,576 | 4,822 |
| Middle | Length change and parse | 10,537,150 | 9,046,837 |
