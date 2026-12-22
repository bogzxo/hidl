# C1 formatter · WP-1.3

Use `hidl_syntax::format(&ast)` for a complete HIDL source file. The tree
retains the input so either trivia setting works. Format after parsing,
then reparse to obtain spans for the new file.

```rust
use hidl_syntax::{format, parse, ParseOptions};
let file = parse("/// Count\nlet n=1+2;", ParseOptions::default());
assert!(file.errors.is_empty());
assert_eq!(format(&file.ast), "/// Count\nlet n = 1 + 2;\n");
```

Statements and block members use one line each. Use four spaces per
level, LF line endings and a final newline. Literal contents and comment
text are preserved. Documentation stays attached through annotations,
with blank lines retained when they break attachment. The formatter
does not add missing punctuation. Inspect parser diagnostics first.
For example, a missing semicolon still reports P002. Files with scanner
or parser errors keep their original UTF-8 text. Use
`hidl_syntax::formatter::format_bytes` for file input. Invalid UTF-8
returns an error before formatting. The AST from L001 alone cannot
recreate ill-formed bytes.

Run `cargo test --locked -p hidl-syntax --test format` and
`cargo test --locked -p hidl-syntax --doc` from rust.
Implements SD3, SD9, SD16, SD21, SD28 and SD37. CLI integration is WP-3.1.
