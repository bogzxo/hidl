# Reading on after a mistake

[What the parser does then](syntax.md#errors-and-going-on-after-them) is tested with
the files in [recovery.tsv](recovery.tsv). [recovery-spans.tsv](recovery-spans.tsv)
has what it says about each. Both have one row for each entry and tabs between
the cells.

## The files

`source` is the file. In it stand `\n`, `\r`, `\t`, `\\`, and `\xFF` for a single byte.
`bytes` is its length, and `diagnostics` how many messages it gets. `mode` is one of
three:

- `recover`: exactly the messages of the other table, in this order.
- `clean`: no message. The rows of the other table are signs that are easily taken
  for another one, such as `%` in `50%` and in `50 % 7`.
- `bytes`: a file that isn't UTF-8. The message is at the first wrong byte.

`survivors` are the names that are still known afterwards, each with the byte
it stands at. `outer.inner` is `inner` in `outer`. A dash means none.

## The messages

`start` and `end` are bytes from the beginning of the file, and `end` is behind the
last one. `anchor` is the text there, or `EOF` for the end of the file. P001 stands in
front of its anchor and P002 behind the word before it. `detail` is what is missing or
of which kind the mistake is. `opener` is the byte of the bracket or quote that was
never closed.
