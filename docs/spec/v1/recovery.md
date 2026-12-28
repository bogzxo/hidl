# Reading on after a mistake

Parser error-recovery behavior ([syntax.md](syntax.md#errors-and-going-on-after-them)) is tested with two tab-separated files: [recovery.tsv](recovery.tsv) for inputs and [recovery-spans.tsv](recovery-spans.tsv) for expected diagnostics.

## The files

- `source`: input text using `\n`, `\r`, `\t`, `\\`, and `\xFF` byte escapes.
- `bytes`: input length in bytes.
- `diagnostics`: expected diagnostic count.
- `mode` `recover`: emits the exact diagnostic sequence listed in `recovery-spans.tsv`.
- `mode` `clean`: emits zero diagnostics, and rows in `recovery-spans.tsv` verify disambiguated tokens such as `%` in `50%` vs `50 % 7`.
- `mode` `bytes`: invalid UTF-8 input, with the diagnostic landing at the first invalid byte.
- `survivors`: declarations still recovered after errors with their byte offsets (`outer.inner` for nested names, or `-` for none).

## The messages

- `start` and `end`: half-open byte offsets from the start of the file.
- `anchor`: source slice at `[start..end]`, or `EOF`.
- `P001` anchors before its unexpected token.
- `P002` anchors after the preceding token.
- `detail`: missing delimiter or error kind.
- `opener`: byte offset of the unclosed bracket or quote.
