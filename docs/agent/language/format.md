# Formatter

`hidl_syntax::format(&ast)` formats a parsed HIDL source file regardless of trivia retention. Reparse the output to obtain updated spans.

```rust
use hidl_syntax::{format, parse, ParseOptions};
let file = parse("/// Count\nlet n=1+2;", ParseOptions::default());
assert!(file.errors.is_empty());
assert_eq!(format(&file.ast), "/// Count\nlet n = 1 + 2;\n");
```

- Statements and block members occupy one line each with 4-space indentation, LF endings, and a trailing newline.
- Literal contents and comment text are preserved verbatim.
- Standalone comments stay on their own lines, while inline comments stay beside their tokens.
- Doc comments stay attached through annotations, preserving blank lines that break attachment.
- Missing punctuation isn't inserted except for scene and prefab commas, so a missing semicolon still reports `P002`.
- Files with lexer or parser errors keep their original UTF-8 text unchanged.
- Use `hidl_syntax::formatter::format_bytes` for raw file bytes to reject invalid UTF-8 before formatting (an `L001` AST can't reconstruct ill-formed bytes).
- In scenes and prefabs, every braced entry takes a trailing comma (including the final entry and child closing `}`), while top-level unbraced entities take no comma and have existing commas removed.
- Consecutive blank lines collapse to one, and blank lines at block boundaries are removed.
- `missing_commas` locates missing scene/prefab commas without modifying other formatting.

```rust
use hidl_syntax::{format, parse, ParseOptions};
let file = parse("scene 2d\nentity A { position: (0, 1),\n B b {} }", ParseOptions::default());
assert_eq!(format(&file.ast), "scene 2d\nentity A {\n    position: (0, 1),\n    B b {},\n}\n");
```

- Run `cargo test --locked -p hidl-syntax --test all format::` and `cargo test --locked -p hidl-syntax --doc` from `rust/`.
