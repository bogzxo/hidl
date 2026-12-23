# WP-6.2 preparation

The only plan prerequisite is WP-6.1. Its local gate and the frozen
WP-2.5 comparison have passed. This document contains no WP-6.2 pass result.

## Current inputs

The [type checker](types.md) emits verified MIR. Records carry
module-qualified names. The general member path emits a dynamic
`Member` operation. C3 currently stores a position hint per bytecode
site, checks the name at that position, then scans on a miss. No value
or heap handle is retained by the hint. A position alone cannot prove
the identity of a struct or the type of its result.

## Implementation order

1. Give the verified module deterministic record layouts with field
   identity, declaration order and type. Preserve open extras separately
   from declared offsets. Extend MIR text, round-trip tests and verifier
   errors together. Reject invalid owners, offsets and result types.
2. Add the Dev and Release inference pass. Track reachable edges,
   constants and type facts for SSA values, with per-function return
   summaries. Revisit dependent calls and block parameters until stable.
   Widen conflicting facts conservatively. Do not evaluate a trapping
   operation on a dead edge. Preserve I7 sites, I8 arithmetic and I9
   boundaries. Debug remains the unoptimized reference path.
3. Replace a proved struct read with a checked fixed-offset LoadField.
   Keep dynamic reads for unknown receivers and open extras. Tie dynamic
   sites to VM-local layout identities with a generic fallback. Verify
   keys on misses and handle insertion, removal, reinsertion, layout
   changes, GC slot reuse and snapshot restoration. Never cache pointers
   into arena storage. Keep cache state out of deterministic snapshots.
4. Verify every pass in tests. Compare values, faults, sites, insertion
   order and replay bytes across profiles. Include dead branches, loops,
   recursive summaries, differing nominal records with identical fields,
   alternating loose layouts, stale handles and failed dynamic guards.
   Keep inlining, escape analysis and check elimination in WP-6.3.

## Performance evidence

Use identical sources and outputs with passes enabled and disabled in
matched release builds. Separate repeated typed reads, nested struct
loops and polymorphic loose access. Record cache hits, misses and
instructions outside the timing runs. Preserve raw paired samples and
the slow cases. Agree on the numeric interpretation of “several times
faster” before measuring. A single cache hit count cannot pass the gate.
