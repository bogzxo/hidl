# Recovery appendix · WP-1.1 review draft

The owner approved the v1 draft as a parser baseline on 20 December 2026.
Final specification acceptance remains open. This supplement leaves the
[original 52 cases](cases.tsv) intact. It extends the [diagnostic contract](diagnostics.md)
and [syntax rules](syntax.md) where a single substring cannot express several
faults, precise insertions or the scope of a surviving declaration.

## Data format

[Inputs](recovery.tsv) and [expected spans](recovery-spans.tsv) are UTF-8 TSV
with a header, no quoting and LF or CRLF record separators. Decode source and
anchor fields once, copying UTF-8 bytes literally except for these escapes.

| Escape | Result |
| --- | --- |
| `\\` | One backslash |
| `\r`, `\n`, `\t` | CR, LF, horizontal tab |
| `\xHH` | One byte given by two hex digits |

Reject other escapes. Never append a line ending, remove a BOM, normalize
Unicode or translate line endings in the decoded source. The bytes column
counts the resulting bytes. The invalid byte in bad_bytes is intentional.

- Join by id. For **recover** compare the complete ordered list of independent
  diagnostics, suppressing derivative errors from an already invalid node.
  For **clean** require zero diagnostics and find each indicated construct
  at its span. Clean rows describe selected token or expression distinctions,
  not a complete token dump. For **bytes** check the first ill-formed UTF-8
  sequence before constructing a string. There are no promised AST names
  for an undecodable file. Use the file entry point to EOF in both trivia
  modes. The diagnostics count excludes clean span observations.
- Each survivor is a required declaration name followed by an at sign and
  the first byte of its identifier. Dots qualify by enclosing *named*
  declarations, ignoring unnamed blocks. Check the exact leaf spelling,
  nesting and offset in source order. Match declarations, not identifier
  references. Additional malformed nodes may remain in the tree. A dash
  indicates no required survivor.
- Start and end are zero-based half-open offsets. Decode the anchor and
  compare at start, even when the same text occurs elsewhere. A nonempty
  primary span covers exactly the anchor. P001 inserts immediately
  before the anchor, P002 immediately behind the last token before it. The reserved anchor EOF means a zero-width range at
  byte length, including for P003 when no expression follows. The opener
  column gives a related opening byte or a dash. For P001/P002 detail is
  the missing punctuation. Other detail values classify the expected
  category or distinction independently of diagnostic wording.

## Witnesses

| Input | What must survive or be distinguished |
| --- | --- |
| encoded_lines | A 3-byte BOM, multibyte string and CRLF put L002 at [39,43) and P003 at [73,74). Keep lead, ok and next. |
| punctuation, bad_bytes | L001 marks a single unsupported character or a malformed byte. The subsequent L003 in punctuation points at the invalid escape and relates its quote. |
| bad_number, escape_eof | L002 owns the complete malformed token. L003 for an unclosed comment points at its opener. |
| separators, nested_body | P001 closes a call before its semicolon. P002 inserts a semicolon or a nested comma. P003 does not consume the enclosing body. Preserve render.inside, render.last and outside. |
| bad_header, missing_type | P004 marks the second namespace header. P003 at the field comma leaves Pair.right discoverable. |
| bad_target, control_scope | P005 marks a literal assignment target, a break crossing a function boundary and a return outside a function. Continue in the enclosing loop remains legal. |
| splice_scope | Both unquoted backticks are P006. The quote between them accepts its own splice. |
| close_eof, terminator_eof, initializer_eof | Distinguish a missing closing brace, missing semicolon and missing initializer at EOF. Report the missing expression without a derivative semicolon error. |
| percent, dots | Adjacent percent forms a measure. Separated percent and percent after a closing parenthesis denote remainder. Distinguish em, range, decimal point, version and spread. |
| interpolation, size_hex | Doubled braces, nested interpolation and localization coexist. Distinguish size from hex and a tuple. Q6 retains int for 1, float for 1.0 and explicit f32 for small. |

## Interpretation pending final review

The scanner and diagnostic rules already fix byte coordinates, opener
relationships and suppression of cascades. The detailed appendix proposes
which malformed nodes retain a declaration, how a duplicate contextual
header is recognized, and that a missing initializer at EOF has one primary
error. The raw-byte case tests the byte entry boundary without prescribing
replacement-character recovery. These are provisional diagnostics. No
numeric inference beyond the confirmed Q6 forms is settled by a clean span.
