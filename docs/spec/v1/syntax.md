# Words, signs and how they are read

Lexical rules, punctuation, operator precedence, disambiguation, and error recovery. Formal syntax is in [grammar.ebnf](grammar.ebnf).

## Characters and words

- Source files are UTF-8; a leading UTF-8 BOM is allowed.
- Source spans are measured in byte offsets.
- Spaces, tabs, line breaks, and comments separate tokens; line breaks never terminate statements.

```hor run
// A comment to the end of the line.
/* A comment that can go over
   several lines. */

/// What stands behind three strokes describes what comes next.
let answer = 42;

func main() {
    println(answer);
}
```
```text
42
```

- **Identifiers:** ASCII letters (`a`–`z`, `A`–`Z`) or `_`, followed by ASCII letters, digits, or `_`.
- Identifiers are case-sensitive (`Hero` and `hero` differ); PascalCase for types/namespaces and snake_case elsewhere are convention only.
- **Reserved keywords:** `let`, `var`, `const`, `func`, `if`, `else`, `while`, `for`, `in`, `return`, `throw`, `break`, `continue`, `true`, `false`, `null`, `this`, `new`, `try`, `catch`, `await`, `as`, `with`, `comptime`, `ref`.
- Reserved keywords are allowed after `.`, after `@`, and as struct/literal field names.
- All other language words (`match`, `scene`, `on`, etc.) are contextual keywords.
- **Numbers:** `42`, `1_000_000`, `0xff`, `1.5`, `2e3`. A `.` requires a digit on both sides, and at most one `_` may separate adjacent digits.
- **Unit literals:** a unit suffix immediately follows the digits (`px`, `%`, `em`, `pt`, `deg`, `fr`, `ms`, `s`), so `50%` is a unit literal while `50 % 7` is modulo.
- **Sizes and versions:** `320x240` and `1.2.0` lex as single tokens.
- **Strings:** double-quoted, single-line literals supporting `\"`, `\\`, `\n`, `\r`, `\t`, `\0`, and `\u{1F980}`.
- **Interpolated strings:** start with `$"`, evaluate `{ ... }` expressions, and escape literal braces as `{{` and `}}`.
- Invalid tokens produce `L001` (character), `L002` (number), or `L003` (unterminated string/comment or bad escape).

```hor run
func main() {
    let n = 3;
    println("one\ttwo \u{e9} \"three\"");
    println($"{n} times {n} is {n * n}, and {{n}} is no value");
    println(7 % 4);
}
```
```text
one	two é "three"
3 times 3 is 9, and {n} is no value
3
```

## Commas, semicolons and braces

- **Data uses commas:** struct fields, object/map literals, enum/union variants, `match` arms, and entries in scenes, prefabs, and layouts.
- Trailing commas are allowed and inserted by the formatter on multiline items.
- **Code uses semicolons:** `let`/`var`, expression statements, `return`, `=>` functions, class members, and struct methods.
- **Braced statements omit `;`:** functions, classes, `if`, and statement-position `match`.
- At the end of a block, a `;` after `match` suppresses its value as the block's result.
- In data files, nested entities and block entries take a trailing comma.
- The final expression of a block omits `;` to act as the block's value.
- Using `,` in place of `;` (or vice versa) reports `P002` with the expected separator.
- `hidl fmt` preserves existing line breaks and wraps lines exceeding 120 characters at the outermost delimiter; long strings and comments aren't wrapped.

## Where rules overlap

Operator precedence from highest to lowest:

| Operators | Associativity |
| --- | --- |
| `a.b` `a?.b` `a[i]` `a(x)` `a as T` `a with { }` | Left |
| `!a` `-a` `+a` `await a` | Prefix |
| `*` `/` `%` | Left |
| `+` `-` | Left |
| `a..b` `a to b` | Non-associative |
| `<` `<=` `>` `>=` | Chained (`0 < x < 9`) |
| `a is Dog` `a in b` | Non-associative |
| `==` `!=` | Chained |
| `&&` | Left |
| `\|\|` | Left |
| `??` | Right |
| `a ? b : c` | Right |
| `x => ...`, `try ... else ...`, `try ... catch (error) ...` | Right |

- Assignment is a statement, not an expression (`if (a = 1)` is a syntax error).
- `{` opens a block at statement start, or after `=>`, `try`, `else`, and `catch`; elsewhere in expression position it opens a typed literal.
- Return an untyped object from a lambda with `x => new { a: x }`.
- `Name { ... }` constructs a struct; inside unparenthesized `if`/`while`/`for` conditions, the first `{` starts the body, so wrap struct literals in parentheses.
- `if (a) b` allows an unbraced body; `if a { b }` requires braces. `else` binds to the nearest `if`.
- `(a)` groups an expression; `(a, b)` constructs a tuple.
- `name:` at the start of an argument specifies a named argument.
- `a < b` is always comparison; generic type arguments never appear at call sites.
- `x as int?` binds `?` to the type; write `(x as int) ? a : b` for a conditional expression.
- A bare identifier in a literal means `name: true` (for example, `bold` in a style); parenthesize it to pass a `@primary` value.
- Nesting guarantees: at least 200 chained `else if`, 200 `+` terms, 100 chained calls (`a.b().c()`), and 25 nested blocks; excessive depth reports `P003`.
- Inside `table`, `|` separates cells; wrap `||` inside a cell in parentheses.

## Errors and going on after them

- Parsing continues to EOF after syntax errors so later diagnostics and declarations remain available.
- Missing `;` or `,` is reported after the preceding token; missing closing brackets are reported before the next token along with the opening span.
- Unparseable tokens skip to the next `,`, `;`, closing bracket, or declaration start.
- Cascading errors caused by an earlier syntax error are suppressed.

Recovery test fixtures are documented in [recovery.md](recovery.md).
