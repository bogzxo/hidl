# HIDL v1 language specification · WP-1.1

**Review draft, 20 December 2026.** The architecture plan of 18 December
governs D and I identifiers. Q6 has a separate owner decision. This draft
proposes all further details needed to implement and test the language.
The owner authorized WP-1.2 against this baseline on 20 December 2026.
Final specification approval and CI acceptance remain open. The current
C# language is a migration input under R9. Existing Rust storage is independent
of this specification's approval.

## Reading order

1. [Lexical rules, parsing choices and recovery](syntax.md) accompany the
   [EBNF](grammar.ebnf). Both define the syntax.
2. [Evaluation](evaluation.md) covers calls, order, values, I8 arithmetic,
   Q6, suspension, replay and faults.
3. [Types and construction](types.md) covers declarations, scopes, packages,
   modes, nominal typing, inference, struct validation and ordered construction.
4. [Authoring](authoring.md) covers checked literals, layouts, localization,
   schema migration and their validation rules.
   The [library](library.md) lists every function a script finds without
   declaring it.
5. [Build and metaprogramming](build.md) covers D13, D15 and D16.
6. [Diagnostics](diagnostics.md) and [open decisions](review.md) identify
   failure points and proposals requiring review. See also the
   [agent guide](../../agent/language/v1.md).

## Corpus contract

The [recovery appendix](recovery.md) adds portable byte fixtures and exact
multi-error expectations. The original source files live in [examples](examples). The authoritative
index is [cases.tsv](cases.tsv). Inline words in prose denote tokens, names
or signatures. Keep new complete examples in the index. Files are UTF-8 with
one header row, tab separators, LF or CRLF, no quoting, and no embedded tabs
or newlines in cells. A dash marks a field that does not apply.

| Column | Consumer contract |
| --- | --- |
| id | Unique fixture stem. Read examples/{id}.hor as one complete file. |
| context | Environment for later semantic checks. Parsing always uses the file alone. |
| phase | Earliest expected diagnostic or pass. See below. |
| code | Required diagnostic identifier, independent of wording. |
| anchor | Unique exact source substring. Its byte range must overlap the primary range, or begin at the insertion point for P001. For P002 the insertion point is the end of the last token before it. |
| decisions | Space-separated plan keys. A case may witness several requirements. |
| expectation | Human-readable later behavior, including recovery checks. |

The [WP-1.2 runner](../../../rust/crates/hidl-syntax/tests/corpus.rs)
must enumerate **every row**, retain original bytes
and run the full file entry point to EOF in both trivia modes. For pass, warn,
resolve, check, comptime and trap expect zero scanner or parser diagnostics.
For lex and parse fixtures require the indicated diagnostic and anchor. Keep
other diagnostics available for review. A parse fixture must lex cleanly.
A diagnostic at an EOF insertion uses the end of the source. Verify surviving
declarations noted in the expectation. Never remove an example from the suite
to make the gate pass. Later checking and execution use the indicated stage.
Warnings permit successful compilation. A trap case runs as live script code,
with the cast case calling read with a text argument. Run each trap under
all profiles with I4 outcomes. [numeric.tsv](numeric.tsv) lists typed results
for named bindings using exact decimal values or positive Infinity, with
authority Q6, I8 or draft. Numeric rows are later evaluation checks.

### Fixture environments

| Context | Later setup |
| --- | --- |
| script | Standalone loose module, core library, live initializers. |
| strict | Same with strict checking and motion button alphabet P and K. |
| checked | Same with checked inference. |
| standalone | Resolve a file import beside the fixture. |
| package | Include moves.hor and Fighter.Support exporting moves.jab_2 of type Move and a private secret helper. |
| ui | Provide built-in component structs, primary text, style fields, hover state, window extent, debug bool, mutable state.filter text, actions.save procedure and rows of text. Treat layout and panel as the paired welcome layout, with title.focus and keys welcome.title, welcome.hint and toolbar.save. |
| locales | Register english as the en catalog. Use one for count 1 and other otherwise. |
| effects | Grant recorded wait, fetch_text and clock. In the await case invoke later, advance 40 frames and fail the fetch. |
| project | Combine project and staged files with Arena.Data, Arena.DebugTools, an int trace_level option, and hidl_std 1.0.0. |
| migration | Allow loose data and supply a revision 2 record with a text title. |
| meta | Supply the Syntax API and indexed assets.sprites.idle with path stem idle. |
| references | Index assets.ryu.jab, Hex.Commands.save, Themes.solstice, tasks.build, moves.jab_2, moves.sweep.startup, git.tags.release and goldens.welcome_wide. Supply a compatible preview result. |

### Local verification

From this directory, run the following commands with Rust installed. The
executable may have the .exe suffix on Windows. The workflow uses an isolated
runner. Local builds can pass an output path under rust/target.

```sh
rustc --edition=2024 -D warnings check.rs -o spec-check
./spec-check
```

The [checker](check.rs) verifies grammar references and delimiters, manifest
integrity, diagnostic anchors, decision coverage, typed numeric expectations
and local documentation links. It never tokenizes HIDL, executes examples or
substitutes for parser conformance. The [workflow](../../../.github/workflows/hidl-spec.yml)
runs only these structural checks. Run `cargo test --locked -p hidl-syntax`
from the Rust workspace to exercise the actual [parser and incremental
scanner](../../agent/language/syntax.md). The [Rust workflow](../../../.github/workflows/hidl-runtime.yml)
checks both corpora, recovery, edits and deterministic fuzz cases. Final
approval requires the full syntax run and owner sign-off.
