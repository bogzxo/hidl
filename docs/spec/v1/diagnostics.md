# Diagnostic contract

The [recovery appendix](recovery.md) supplies exact ranges and survivor names
for L001–L003 and P001–P006. These identifiers are proposed stable keys for the corpus. The leading letter
selects the responsible stage. Messages render names and types from the failing
source. Severity is error except W codes (warning) and V codes (runtime fault).
Report independent static errors in canonical file and byte order, then by code.
Suppress derivative errors on an already invalid node. Use the first failing
operation in evaluation order for runtime failures. Preserve the expected
and actual types, source range, call trace, related declarations and macro
provenance where applicable. Never emit an address as the identity of a value.

| Code | Condition | Primary location and action |
| --- | --- | --- |
| L001 | Invalid character or encoding | Offending bytes. Remove unsupported directive syntax. |
| L002 | Malformed numeric token | Full token. Identify the first invalid digit, separator or suffix. |
| L003 | Malformed text or unterminated token | Escape or unmatched delimiter. Relate its opener. |
| P001 | Missing closing delimiter | Insertion point before next token. Name opener and expected closer. |
| P002 | Missing separator | End of the last token before it, or the other separator that stands there. Write the required comma or semicolon. |
| P003 | Expected expression, type or declaration | Unexpected token or EOF. Report the expected category. |
| P004 | Invalid header, member or statement form | First incompatible token. Explain the enclosing context. |
| P005 | Invalid assignment target or misplaced control flow | Target or keyword. Name the missing enclosing construct. |
| P006 | Splice outside a quote | Backtick. Explain the required quote scope. |
| P007 | Old form | The word. Name the new form and write it if one text replaces the other: `shape` is `struct`, `x switch { }` is `match x { }`, `vec(1, 2)` is `(1, 2)`, `prefab` says `2d` or `3d`. In a game also the old name of a field, such as `position` for `at`, and a known name in quotes, such as `"coin"` where a tag stands. Forms of C, C#, Java and JavaScript get it too, one for each place: `int x = 1;`, `void main() { }`, `f(int a)`, `x++`, `for (int i = 0; i < 3; i++)`, `fn` and `function` for `func`, `->` before the type of a result. |
| R001 | Unknown or ambiguous name | Failing segment. Suggest the nearest visible name or qualify a tie. |
| R002 | Inaccessible declaration | Use site. Relate the declaration and its visibility. |
| R003 | Duplicate binding, conflicting namespace or inconsistent partial | Second declaration. Relate the first. |
| R004 | Initialization or default dependency cycle | Closing edge. Include the dependency path. |
| W001 | Implicit dynamic in checked mode | Unconstrained binding. Suggest its annotation. |
| T001 | Implicit dynamic in strict mode | Same site as W001. Require a type or explicit dynamic. |
| T002 | Unsafe nullable use | Access. Suggest a guard or safe chain. |
| T003 | Unknown, duplicate or missing field | Key or whole literal for absence. Suggest a close name and list required fields. |
| T004 | Incompatible units | Operation. Show both dimensions and the conversion context needed. |
| T005 | Invalid target-specific literal | Literal. Show expected grammar and offending segment. |
| T006 | Non-exhaustive or unreachable arm | Match keyword or hidden pattern. List uncovered cases. |
| T007 | Wrong checked reference kind | Operand. Show required target kind and available path. |
| T008 | Invalid table header or row | Column or whole row. Report expected names and width. |
| T009 | Numeric literal out of range or invalid conversion | Literal including unary sign when applicable. Show destination type. |
| T010 | Type, call, override, generic, mutability or constraint failure | Mismatched operand. Relate signature and expected type or bounds. |
| T011 | A part, property or value a layout can't have, or an invalid preview or localization | Entry. Name the nearest part, property or value, or identify the locale, key or missing placeholder. |
| T016 | Member of a value that may be null, in strict mode | Member. Name the value to check first. |
| T019 | Unknown member of the engine's world, or an unknown layer, tag or file | Failing segment. Suggest the nearest name, or list them if they are few. |
| C001 | Forbidden staged effect or input | Call or read. Show denied capability and staged caller. |
| C002 | Staged budget exceeded | Operation or loop back-edge. Include limit and staged stack. |
| C003 | Expansion or query cycle, invalid splice or result | Invocation. Show producer and expansion chain. |
| C004 | Explicit compile error or trap during required evaluation | Original fault. Include message, nested code and trace. |
| C005 | Invalid project option, hook or dependency | Definition or flag. Suggest a valid name and expected type. |
| V001 | Integer division or remainder by zero | Arithmetic expression. Preserve operands. |
| V002 | Failed dynamic check, invalid operation, non-callable or bad cast | Violating boundary. Name expected and actual types. |
| V003 | Invalid index or slice | Subscript. Include bounds and length. |
| V004 | Null receiver or missing member/function | Access. Include name when available. |
| V005 | Stale or foreign handle | Dereference. Identify the value kind. |
| V006 | Step, depth, heap or cancellation limit | Operation or check point. Include limit and consumed budget. |
| V007 | Denied or failed effect, or caught host panic | Host call. Include safe host diagnostic and effect identity. |
| V008 | Dynamic initialization cycle or invalid migration | Closing dependency or field. Include the chain or migration step. |

A project with a `scene 3d` or a `prefab 3d` is checked against the engine as well.
Its scripts and its 3D documents report R001 for an unknown component, T003 for an unknown field,
T010 for a wrong value, argument, choice or write, and T019 for an unknown member. W001 to W003 of the
world (a behaviour that is not attached, a missing sibling, an unknown prefab) are errors there.
In 2D a script gets T019 for a member that a component of the engine does not have, and T010 for a write to
one that can only be read. Nothing else is reported there.

For spelling fixes rank candidates in the applicable scope by edit distance
then lexical name. Offer an automatic correction only for a unique closest
candidate at distance at most two. A compiler can diagnose a statically
proven invalid boundary as T010. A legal dynamic operation must retain its
runtime check. Fault outcomes are described in [evaluation](evaluation.md).
