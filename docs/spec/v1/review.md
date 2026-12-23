# Decisions for review

## Authority and conflicts

On 20 December 2026 the owner authorized dependent work packages to
proceed individually once prerequisite local exit tests pass. The C1
baseline is approved for implementation. Remote CI, context review and
final language sign-off remain separate and pending.

The owner confirmed Q6 on 20 December 2026. A plain whole literal infers
int, a literal with a decimal point infers float, and an explicit f32
annotation selects single precision. This resolves the literal model.
[Numeric details](evaluation.md#numeric-core-and-q6) distinguish proposals
from the separate I8 arithmetic requirements.

| Tension | Governing decision and reading used here |
| --- | --- |
| Legacy struct sketch uses quoted alternatives, bracket types and old doc comments | D10, D14, SD21–22, SD28 and SD37 govern. Retain the field defaults, open tail, per-instance evaluation and diagnostic placement from the struct design. |
| SD29 shows a text tag, F5 shows an at-prefixed key and F6 shows a string asset call | D16 requires checked tags and assets. SD4, SD27 and SD35 reserve dollar for localization and at-sign for annotations. Keep historical reads as calls. |
| F4 shows whitespace-separated arguments and F8 cites SD3 for frames | SD9 requires commas. SD2 owns suffixes. SD3 owns interpolation. |
| SD15 gives a type followed by an optional name, SD18 introduces anonymous objects | A bare braced expression needs a target. An arrow followed by braces starts a block. Use new for a loose object, or an explicit type for a shaped arrow result. |
| SD16 requires commas while F1 examples can omit separators around children | Apply commas to all neighboring entries. Single-child examples need none. Table bars delimit columns and rows independently. |
| Strict Release aims for zero guards | I9 applies to every unchecked boundary, including explicit dynamic and host calls. Remove only proven redundant checks. |
| Structs have value equality but C3 uses handles | D14 defines script equality. Compare stored fields for structs and identity for classes. A heap identity alone cannot implement struct equality. |
| Debug traps pause while SD45 permits recovery | Proposed interpretation limits I4's host outcome to unhandled faults. Confirm the caught-fault policy below. |
| D16 names generated namespaces while import and config APIs still take text | Apply the plan's explicit standalone file-import and config APIs. Bind literal option names to option declarations. Indexed assets, tags and declarations require checked targets. |
| WP-1.1 requires examples to parse under WP-1.2, which depends on WP-1.1 | On 20 December 2026 the owner approved this draft as the WP-1.2 parser baseline. Final sign-off remains open and requires checking all 52 original examples. |

## Proposed clarifications awaiting review

These are proposed defaults, not additional approved decisions.

1. **Recovery.** The [supplemental expectations](recovery.md) identify
   provisional choices for partial declarations, repeated headers and EOF.
2. **Numeric details.** Use i64 and binary64 for int and float, accept f64 as
   an alias, infer exponents as float and non-color hex as int. Use truncating
   integer division, wrapping minimum divided by −1, and f64 for mixed
   int/f32. Preserve f32 for same-type operations. Confirm the promotion,
   exact comparison and canonical newly produced NaN rules. No change to I8.
3. **Parsing.** Adopt ASCII identifiers initially, UTF-8 byte spans,
   contextual keywords, adjacent percent as a suffix, and a bar on each side
   of every table row. Require parentheses around cell-level logical OR and a
   lone variable used as a primary argument. Require names on styled nested
   components where a property would otherwise be ambiguous. Decide whether
   broader identifiers or a different table separator are wanted before final sign-off.
4. **Evaluation.** Adopt scalar-based text indexing, shallow snapshot iteration,
   nullable missing map entries, strict boolean conditions, shallow spread
   and with, and explicit presence tracking for layered settings. Confirm
   the initial text-key restriction on maps. D14 does not settle these.
5. **Faults.** Let try recover ordinary expression and awaited faults before
   applying I4. Keep cancellation and resource limits uncatchable. A debugger
   may opt to break on a caught fault. Confirm this interpretation. Keep the
   stated Release outcome until Q9 changes it.
6. **Authoring.** Confirm the motion alphabet and direction rules with game
   authors, file-stem localization, the curve interpolation default, state
   precedence, migration input binding and primary/style disambiguation.
   Treat component metadata and unit conversion context as host inputs.
7. **Types and build.** Require default-callable bases initially. Use invariant
   generics, declaration-order defaults with dependency resolution, and
   namespace-subtree exemptions. Permit direct unconditional build option
   registration and type-check inactive branches in isolation. Confirm these
   limits and the syntax-node kinds for quotes and generators.

The Q6 literal model and parser sequencing carry owner confirmation. The other
architecture questions keep their original status. Platform support, tier
performance and editor integration cannot be inferred from a language draft.
