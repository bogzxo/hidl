# Compile-time evaluation

WP-2.8 implements D15 through C2's `Evaluator` and the C3 reference VM.
The following example requires the runtime's `staging` feature.

```rust
use hidl_compiler::{Module, stage::{Budget, Cache, Context, Data}};
use hidl_runtime::stage::VmEvaluator;

let mut vm = VmEvaluator::default();
let mut cache = Cache::default();
let input = Module { path: "plan.hor", source:
    "comptime func twice(x:int):int => x*2; const width=comptime twice(8);" };
for _ in 0..2 {
    let out = cache.expand(&mut vm, input, &Context::default(), Budget::default())?;
    assert_eq!(out.constants["width"], Data::Int(16));
}
assert_eq!((cache.evaluations, cache.hits), (1, 1));
# Ok::<(), hidl_compiler::stage::Error>(())
```

The CLI supplies `hidl_std::evaluator()` for pure core functions. The
compiler builds a separate module per query from reachable local helpers,
constants and explicit context values. Only trusted pure descriptors may
be installed. A fresh VM has no application registry, clock or filesystem.
`read_input("table.txt")` requires a canonical path and declared UTF-8
bytes. Host-provided configuration is trusted compiler input. A runtime
grant has no effect here. C001 rejects unavailable names or effects,
C002 bounds execution, C003 rejects invalid expansion results and cycles,
and C004 reports a reached compile_error or trap.

The default module budget covers 100,000 instructions, 64 VM call frames,
65,536 generated nodes and 8 MiB of logical storage. The compiler charges
query source and syntax, peak VM usage and serialized data. The logical
limit excludes the native compiler's allocator overhead. The dependency
walker and serializer also cap recursion. The VM reports faults with
the staged call stack and original operation span. Output::original maps
generated ranges to the invoking syntax. Keep this map with the output
when translating later diagnostics.

Reuse the same Cache across requests with the same evaluator implementation.
Its in-memory hash keys compare generated code including helper trivia,
canonical module path, budgets and the entire frozen Context. Set version
when replacing a pure library. Include the lock, declared resources,
configuration and semantic inputs. Changes can conservatively invalidate
unrelated queries. Cache hits consume the same logical budget. A failed
query is never cached. No partially expanded module is returned.

Run `cargo test --locked -p hidl-std --test stage` and
`cargo test --locked -p hidl-cli --test commands`. The fixtures cover
branches, blocks, helper calls, table generation, source mapping, repeated
requests, transitive invalidation, traps, denied calls and the original
runaway loop. Compile-time helper lookup is module-local. General syntax
generation, build debugging and editor expansion remain WP-6.7.
