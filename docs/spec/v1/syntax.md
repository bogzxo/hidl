# Reading the v1 grammar

[grammar.ebnf](grammar.ebnf) defines the token language. This chapter supplies
scanner and disambiguation rules. Both are review drafts. The syntax tree must
represent unresolved constructs without loading a project, consulting a type
table or running a macro. [Examples](cases.tsv) are complete input files.

## Scanner contract

Read well-formed UTF-8 with an optional initial BOM. Keep offsets in original
bytes, zero based and half open, including the BOM in offsets. EOF is the
zero-width token at byte length. CRLF counts as one line break. Accept LF and
CR too. Line and character coordinates are derived views. An invalid byte
sequence is L001 at the first invalid sequence. Never normalize text.

The EBNF uses single-quoted terminals, juxtaposition, alternatives, grouping,
optional brackets and zero-or-more braces. Each production ends in a semicolon.
Comments in the grammar are enclosed by `(*` and `*)`. The lexical section
matches contiguous source characters. In earlier productions terminals are
whole tokens and trivia may occur between tokens. Identifiers in keyword
positions match complete words only.

| Primitive | Meaning |
| --- | --- |
| START | ASCII letter or underscore |
| CONTINUE | START or DIGIT |
| DIGIT | ASCII 0 through 9 |
| HEXDIGIT | DIGIT or A through F in either case |
| STRING_CHAR | Unicode scalar except double quote, backslash, CR or LF |
| INTERP_CHAR | STRING_CHAR except opening and closing braces |
| EOF | End of source |

The proposed ASCII identifier set keeps generated paths predictable pending
review. Identifiers are case-sensitive. SD23 uses PascalCase for user types
and snake_case for values, members and functions. Namespace segments may use
PascalCase. Builtins, unit names and registered component kinds have their
declared spelling. Style violations are lint diagnostics, never lookup aliases.

Discard space, tab, line breaks, line comments starting with `//` and
non-nested block comments delimited by `/*` and `*/`. Preserve their spans
and contents on request. An initial `///` on a comment line forms documentation
(SD28, SD37) for the next declaration, field or option through annotations.
Join adjacent doc lines with LF after stripping one leading space. A blank line
breaks attachment. Docs survive imports and appear at every use of the field.
Migration may remove an entry comment only when its normalized text equals
the attached field documentation. Comments never terminate statements.

Prefer the longest complete token except under these rules.

1. A word scanner consumes all CONTINUE characters. The proposed hard words
   are `let var const func if else while for in return break continue true false
   null this new try await comptime switch as with ref quote`. Other word
   terminals are contextual at the start of their productions. After a dot,
   as a property name, in a named argument label, or after `@`, accept even
   hard words as names. A declaration name cannot be a hard word. Contextual
   words can be ordinary names outside their distinctive forms.
2. SD1, SD34 and D16 give numeric token priority to hex, three-component
   versions, sizes, suffixed measures, real then decimal. A leading `0x`
   commits to hex. A size requires a nonzero leading width and decimal
   height. No leading zeroes in a size's width. Use a target-typed pair for
   zero width. Decimal points require a digit on each side. A pair of dots
   starts a range and three dots start spread. Version components are unsigned
   32-bit integers. Underscores may occur only singly between digits of one
   component. The sign outside an exponent is a unary operator. Invalid
   separators, missing hex digits, unknown suffixes, incomplete exponents and
   numeric tails followed directly by an identifier character produce L002.
   Match `em` as a unit before considering an incomplete exponent.
3. A percent sign adjacent to a numeric token is its suffix. To take a
   remainder after a numeric literal, separate tokens or parenthesize the
   dividend. A percent after a name or closing delimiter is an operator.
   Adjacency matters inside tokens only. Newlines never stand for separators.
4. A string opens with a double quote. An escape of the form `\u{...}`
   contains one to six hex digits encoding a scalar outside the surrogate
   range. The other escapes denote a literal quote, backslash, LF, CR, tab or
   NUL respectively. No implicit interpolation occurs. For SD3, `$"` pushes
   interpolated text mode. Doubled braces are literal. A single opening brace
   pushes expression mode until its matching brace. Strings, comments and
   nested interpolations balance independently. Unmatched braces, invalid
   escapes, unterminated comments or strings are L003. A lone dollar starts
   SD4 or SD35. Backticks are splice prefixes only inside a quote (P006).
5. Recognize multi-character punctuation first, including `<=>`, `...`,
   `?.`, `??`, `=>`, `->`, comparisons, logical operators, compound
   assignments and `..`. There is no shift token. In a type argument list
   split a closing `>=` into the closing angle and assignment as needed.
   Inside the outermost table braces a bar closes a cell or opens a row.
   Adjacent closing and opening bars are two delimiters, including across
   trivia. Parenthesize a cell's logical OR, so the nested expression uses
   ordinary punctuation. Header and rows have at least one column. Rows
   always have their own leading and trailing bars.
6. Unknown punctuation, including the former directive prefix, is L001.
   A relex checkpoint must preserve open comments, quote and interpolation
   modes and delimiter depths. Resume until both tokens and outgoing state
   match the old line. Rebase downstream spans by the edit distance in bytes.

## Resolving overlapping productions

- The file header order is fixed. SD10 and F19 use self-delimiting headers
  without semicolons for version and layout. The loose and namespace headers
  take semicolons. A project block appears once in a project manifest.
  A layout file has exactly one top-level component node and may also have
  declarations and one contract. Declarations whose own bodies close with
  braces take no semicolon. Bindings, expression statements, expression-bodied
  functions and class computed members take one. In a shape, a field or
  computed member requires a comma whenever another member or `...` follows.
  A method is self-delimiting. Body entries require commas, including
  neighboring children. Trailing commas are accepted where shown (SD16).
- Prefer a declaration to the same statement at file scope. A standalone
  block wins at a statement boundary. An opening brace after an arrow always
  starts a block (SD18). In expression position a standalone braced body is
  an unresolved **target literal**. The checker needs a shape, map or config
  target. Use `new` for an anonymous object. A bare type-shaped path followed
  by an optional instance name, style and body forms a node expression
  (SD15). A node without an expected type may construct a named shape.
  A class call uses parentheses.
- Consume the longest dotted path, stopping before a selector group.
  Calls, subscripts and optional members continue a path as postfix operations.
  Within a body, prefer a named property to a node when a lone path is
  followed by a colon. A styled child must supply an instance name there.
  A two-name head followed by colon and style is a child. A bare single
  name at a comma or closing brace is a flag (SD31). Parenthesize a lone
  variable intended as a primary value. A path with a dot, literal, call or
  parenthesized expression can fill the primary field. A plain node in a layout
  becomes a child. Property and handler arrows take precedence over lambda
  interpretation. Only a single event name follows `on`.
- In a `when` layout condition, stop before the first unnested body brace.
  In the true branch of a ternary, stop before its unmatched colon. Parenthesize
  a constructed object or styled node if it would consume such a delimiter.
  In switch guards stop before the arm arrow. For an arrow after a name or
  balanced parameter list in other expression contexts prefer a lambda.
  Parentheses with one expression group it. A comma requires a second element
  for a tuple. A named argument label is recognized only at argument start.
  Stop a gradient argument at its top-level `at`. A call to a function named
  `at` at expression start remains an ordinary call.
- `comptime func` declares a staged function. A top-level staged block or
  branch holds items. A staged branch inside a function holds blocks.
  Otherwise `comptime` is a prefix expression. A quoted sequence can hold
  declarations, statements or a final expression. Splices are permitted only
  in its subtree. Parse quotes structurally even before expansion.
- Brackets containing an unparenthesized top-level range delimiter form a
  slice. A leading caret in a bound is from-end indexing. Otherwise parse a
  single expression index. Range endpoints are sums unless parenthesized.
  Else binds to the nearest unmatched if or try. In a block, only the final
  expression before the closing brace may omit the semicolon.
- Precedence from tightest to loosest is postfix, prefix, product, sum, range,
  relation, equality, logical AND, logical OR, null coalescing, ternary and
  lambda/try. Postfix chains and repeated binary groups associate left except
  for a comparison chain (SD43). Range and membership are non-associative.
  Coalescing, prefix, ternary and arrow bodies associate right. Assignment is
  a statement. A cast consumes one type. Its nullable suffix wins over a
  following ternary question mark, so group a cast before a ternary.

## Scenes and prefabs

A file that starts with `scene 2d`, `scene 3d` or `prefab` is a document. Its
only production is `document`. Entries in brackets have a comma after them, as in
every other body (SD16), neighbouring children included. Entities beside each
other in no brackets are declarations and have none.

```hor
scene 2d
entity Hero: prefabs.player {
    at: (0, 0),
    Sprite2D look {
        tint: 0xff5252,
    },
    control.speed: 160,
}
```

- Before 23 December 2026 these documents had no commas. They are still read: a
  comma can be missing after a block, at the end of a line and before `name:`.
  It is one P002 hint for the file, at the first place, and never an error.
  `hidl fmt` puts in all of them.

- A name can be in quotes, as in `entity "My Thing" { }`. That goes for
  entities, components, `remove` and the parts of a path such as
  `"Left Arm".at`. A script can only name what is an identifier, so an entity
  with a space in its name can't be reached through `nodes`.
- With quotes or without, a name is the same. Two siblings called `Hero` and
  `"Hero"` are P004. An empty name is P003.
- The base of an entity is a prefab by its name, `entity Player : prefabs.player`,
  or by its file, `entity Player : "prefabs/player.prefab.hor"`. A file is
  looked up from the folder of the document first, then from the project's.

## Syntax diagnostics and recovery

Every diagnostic carries a code, severity, primary byte range, message,
optional fix and ordered related ranges. Identify missing delimiters at the
next token's start, with a related opener. Unexpected text owns its full token
range. Keep invalid nodes and trivia where requested. Insert missing separators
when the next member or statement already starts. Otherwise skip balanced
input to a comma, semicolon, row bar, closing delimiter or next declaration
at the current depth. Do not consume the enclosing closer. Each recovery must
consume a token, insert once at that site or return to its caller. At EOF
close open constructs with diagnostics. Later valid declarations remain
discoverable. See [diagnostic catalog](diagnostics.md).
