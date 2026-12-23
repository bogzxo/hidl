# The HIDL language

This is what HIDL does today, rule by rule. If you want to learn the language,
begin with the [guide](../../guide/README.md). If you want to know what
exactly happens, you are right here.

1. [Words, signs and how they are read](syntax.md), with the
   [grammar](grammar.ebnf)
2. [Files, names, types and making values](types.md)
3. [What happens when a program runs](evaluation.md)
4. [Projects and programs](build.md)
5. [Games: scenes, behaviours, layouts](games.md)
6. [The codes of errors and warnings](diagnostics.md)
7. [The standard library](library.md), and
   [the names and components of the engine](../../guide/reference.md)

## Not there yet

HIDL says so in one sentence (T010 or T020) if you write one of these.

- What a class takes over from its base class, and an object of a class in the
  place of one of its base class. Abstract functions and interfaces work.
- Values for parameters of plain functions that are left out. Parameters of
  classes can have them.
- Functions in a struct.
- Members that are worked out when they are read.
- `x in list`. In `for x in list` it is there.
- `static` members of a class.
- `$name` for texts in several languages.
- One pattern in another, as in `let (a, (b, c)) = …`.

## How this is tested

Every example here is run by a test, and what stands below it is what it
prints. That is `hidl-cli/tests/guide.rs`.

More cases stand in [cases.tsv](cases.tsv), one in each row. `source` is the
script, or `@` for the file `examples/{id}.hor`. `phase` says where it ends.
`pass` runs to its end. `lex`, `parse`, `resolve` and `check` are refused with
the `code` at the text in `anchor`, `warn` gets a warning there, and `trap`
fails there while it runs. If the text stands in the script several times,
`@` and a number behind it say at which byte. `section` is a heading of the
chapter. `context` is what the script finds around it:

| Context | |
| --- | --- |
| `script` | Nothing but the standard library |
| `checked`, `strict` | The same, with that typing |
| `standalone` | The files next to it |
| `package` | Another package that exports some names |
| `effects` | A clock and a file that is fetched, both played by the test |
| `project` | A `project.hor` with options |

What the parser does after an error stands in [recovery.md](recovery.md).
`cargo test` in `rust` runs all of it.
