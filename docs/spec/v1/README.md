# The HIDL language

Normative language specification for HIDL v1. For a tutorial, see the [guide](../../guide/README.md).

1. [Words, signs and how they are read](syntax.md), with the [grammar](grammar.ebnf)
2. [Files, names, types and making values](types.md)
3. [What happens when a program runs](evaluation.md)
4. [Projects and programs](build.md)
5. [Games: scenes, behaviours, layouts](games.md)
6. [Extensions of Hex](extensions.md)
7. [The codes of errors and warnings](diagnostics.md)
8. [The standard library](library.md), and [Engine API reference](../../guide/reference.md)

## Not there yet

Unimplemented features rejected with `T010` or `T020`:

- `$name` for localized string keys.
- Nested destructuring patterns such as `let (a, (b, c)) = ...`.

## How this is tested

- Every example in this specification is checked by `hidl-cli/tests/guide.rs` against the output shown below it.
- [cases.tsv](cases.tsv) holds conformance test rows where `source` is inline code or `@` for `examples/{id}.hor`.
- `phase` `pass` runs a case to completion.
- `phase` `lex`, `parse`, `resolve`, or `check` expects rejection with `code` at `anchor`.
- `phase` `warn` expects a warning at `anchor`, and `trap` expects a runtime failure at `anchor`.
- An `@<byte>` suffix on `anchor` disambiguates repeated text by byte offset.
- `section` names the chapter heading that defines the rule.
- `context` selects the test environment:

| Context | Environment |
| --- | --- |
| `script` | Standard library only |
| `checked`, `strict` | Standard library with that typing mode |
| `standalone` | Sibling files on disk |
| `package` | A dependency package exporting symbols |
| `effects` | Mocked clock and fetched file |
| `project` | A `project.hor` manifest with build options |

Parser error recovery tests are documented in [recovery.md](recovery.md). Run the full suite with `cargo test` in `rust/`.
