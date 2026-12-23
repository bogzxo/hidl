# Speed

`hidl run` and Horizon turn functions into machine code while they run. A published game and
`hidl build --aot` have it from the start. A function is machine code as a whole or not at all. The
results are the same either way.

## What stays with the interpreter

`hidl check --perf-report .` says it for every function, with the reason. These keep one there:

| In the function | Reason in the report |
| --- | --- |
| A parameter or a result that is a `text` | `type Str` |
| `$"{n}"` | `Format` |
| `item with { … }`, `new { … }` | `Object` |
| `(a, b)` | `Tuple` |
| `try` | `TryEnter` |
| `await 1ms` | `Measure` |

So keep loops with much arithmetic in functions of their own, and texts outside them. Lists, maps, lambdas,
classes, `Buffer`, `math`, `clamp` and functions for threads are machine code.

## What makes it faster

- Give everything a type. The numbers `static ops` and `dynamic` of the report show where one is missing.
- `Buffer<f32>(n)` for many numbers, with `for i in 0..buffer.length`. `[AOT+SIMD]` means several at once.
- Make lists and objects outside the loop.
- Don't mix `f32` and `float` in one calculation.
- `par map` and `thread func` use more cores. What they get is copied, unless it is `frozen`.

The [table of codes](../../../../docs/spec/v1/diagnostics.md#speed) has the hints of the report, and how to silence one.

## Measuring

`hidl bench --compare-aot FILE.hor` runs `main` both ways and compares. For a game look at a whole
frame, not at one function.
