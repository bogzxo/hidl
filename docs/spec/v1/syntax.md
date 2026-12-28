# Words, signs and how they are read

The [grammar](grammar.ebnf) says what can stand where. This chapter says what
the words and signs are, and which rule wins where two of them fit.

## Characters and words

A file is UTF-8. A mark for the byte order at its beginning is allowed. Places
in a file are counted in bytes. Between two words or signs there can be spaces,
tabs, line breaks and comments, as many as you like. A line break never ends
anything.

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

- **Names** begin with a letter from a to z, in either case, or with `_`, and go
  on with letters, digits and `_`. `Hero` and `hero` are two names. Types and
  namespaces are written `LikeThis`, everything else `like_this`. That is a
  custom and no rule.
- **Words that are never a name** are `let`, `var`, `const`, `func`, `if`,
  `else`, `while`, `for`, `in`, `return`, `throw`, `break`, `continue`, `true`,
  `false`, `null`, `this`, `new`, `try`, `catch`, `await`, `as`, `with`,
  `comptime` and `ref`. They are allowed after a dot, behind `@` and as the name of a
  field in a struct or a literal. All other words of the language,
  such as `match`, `scene` or `on`, mean something only in their place.
- **Numbers** are `42`, `1_000_000`, `0xff`, `1.5`, `2e3`. A dot has a digit on
  both sides, and one `_` can stand between two digits.
- **Numbers with a unit** have it right behind them: `px`, `%`, `em`, `pt`, `deg`,
  `fr`, `ms`, `s`. So `50%` is a measure, and `50 % 7` is a remainder.
- **Sizes** such as `320x240` and **versions** such as `1.2.0` are one word
  each.
- **Texts** stand in `"` and end on the same line. In them `\"`, `\\`, `\n`,
  `\r`, `\t`, `\0` and `\u{1F980}` stand for one character.
- **Texts with values** begin with `$"`. What stands in `{ }` is worked out, and
  `{{` and `}}` are plain braces.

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

Everything else is an error, L001 for a character, L002 for a number, L003 for
a text or a comment.

## Commas, semicolons and braces

- **Data has commas.** The fields of a struct, the entries of a literal, the
  cases of an enum or a union, the arms of a `match`, and everything in a scene,
  a prefab or a layout. Behind the last one a comma can stand, and it does if
  you write each on its own line.
- **Code has semicolons.** Behind `let`, a call, `return`, a function with `=>`,
  the members of a class, the functions of a struct.
- **What ends with a brace has nothing behind it**, neither a function nor a
  class nor an `if` nor a `match` that is a statement of its own. At the end of a
  block a `;` behind a `match` says that it isn't the value of the block. Only in
  data a comma stands there too, behind the entity in an entity and the entry in
  an entry.
- The last expression of a block has no semicolon if it is the value of the
  block.

The wrong one of the two is P002, and the right one stands in the message.
`hidl fmt` lays a file out the way it is done here. It keeps the line breaks that are there, and breaks a line of more
than 120 letters at its loosest place, such as the commas of the outermost brackets. A long text or comment stays.

## Where rules overlap

- **From tight to loose** the operators are

  | | |
  | --- | --- |
  | `a.b` `a?.b` `a[i]` `a(x)` `a as T` `a with { }` | to the left |
  | `!a` `-a` `+a` `await a` | |
  | `*` `/` `%` | to the left |
  | `+` `-` | to the left |
  | `a..b` `a to b` | once |
  | `<` `<=` `>` `>=` | in a row, `0 < x < 9` |
  | `a is Dog` `a in b` | once |
  | `==` `!=` | in a row |
  | `&&` | to the left |
  | `\|\|` | to the left |
  | `??` | to the right |
  | `a ? b : c` | to the right |
  | `x => …`, `try … else …`, `try … catch (error) …` | to the right |

  Assigning is a statement and no operator, so `if (a = 1)` is an error.
- **`{` at the beginning of a statement** opens a block. `{` where a value is
  wanted opens a literal, and its type comes from its place. Behind `=>`, `try`
  and the `else` or `catch` of a `try` it is always a block. A lambda that gives an object says `x => new { a: x }`.
- **`Name { … }`** makes a value of that struct. Around the condition of `if`,
  `while` and `for` you can leave the brackets out, and then the first `{` begins
  the block. There a literal needs brackets of its own.
- **`if (a) b` or `if a { b }`**. Without brackets around the condition the
  braces are needed. `else` belongs to the nearest `if`.
- **`(a)`** is `a`, and **`(a, b)`** is a tuple.
- **`name:`** at the beginning of an argument names it.
- **`a < b`** compares. Type arguments only stand in types, never at a call.
- **`x as int?`** takes the `?` as part of the type. Write `(x as int) ? a : b`
  for the other one.
- **A name alone in a literal** is `name: true`, as `bold` in a style. If it
  should be the value of the `@primary` field, write it in brackets.
- **How much can be in each other.** A row of 200 `else if`, of 200 values with
  `+` or of 100 calls, `a.b().c()`, is fine, and so are 25 blocks in each other.
  What is a good deal longer or deeper is P003 and says to give a part a name.
- **`|` in a `table`** divides the cells. An `||` in a cell stands in brackets.

## Errors and going on after them

A file with an error is still read to its end, so one mistake doesn't hide
another, and the editor knows the names below it. A missing `;` or `,` is
reported behind the word it belongs to, a missing bracket in front of the next
word, together with the one that was opened. What can't be read is skipped up to
the next comma, semicolon, closing bracket or declaration. Something that is
wrong already isn't reported a second time for what follows from it.

[recovery.md](recovery.md) has the files this is tested with.
