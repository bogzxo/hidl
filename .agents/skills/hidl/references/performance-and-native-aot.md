# Performance and NativeAOT

Verified against `hidl.exe` on 2026-12-22.

## Execution tiers

| Command | Tier |
|---|---|
| `hidl run`, `hidl test` | Bytecode VM |
| `hidl run --aot` | Native code where possible, VM for the rest |
| `hidl build --aot -o app.exe` | The same, precompiled into an executable |
| `horizon-player` | VM, or native when the game has a current `__hpak__/native/<arch>.hni` |

A function compiles whole or not at all. One unsupported construct keeps the entire function on the VM. Native and VM results are identical by design.

On a numeric loop over a `Buffer<f64>` plus integer arithmetic, `hidl bench --compare-aot` measured about 55 times faster warm on the development machine. Treat that as one data point. Code dominated by VM work gains little or nothing.

## Eligibility

### Compiles to native code

- Parameters and results of `int`, `bool`, `f32`, `float`, `vec2`, `vec3`, `vec4`, `list<T>`, `Buffer<T>`, structs, enums and class instances.
- `list<T>` where `T` is a number, `bool`, vector, struct, enum or class: index, assign, `len`, `for`, `push`, `pop`.
- `Buffer<T>` creation, loads, stores and `len`. Simple buffer loops can also use SIMD (`[AOT+SIMD]`).
- Reading struct fields and constructing structs with scalar or vector fields.
- Class methods that read and write typed fields.
- Enum construction and `match` over it, when payloads are scalar.
- Vector addition, subtraction and scaling, lanes and swizzles.
- Numeric casts, `if`, `while`, `for`, `break`, `continue`, early `return`.
- Module-level `var` and `let` of typed scalars.
- `math.sqrt floor ceil trunc abs sin cos tan asin acos atan atan2 exp exp2 log log2 log10 cbrt round pow hypot`, on `f32` or `float`. `atan2`, `pow` and `hypot` need both arguments the same width.
- `random.unit(seed, index)` and `random.bits(seed, index)`.

`math.*` compiles natively but does not work inside a Horizon game. See [Horizon games](horizon-games-and-scenes.md).

### Stays on the VM

| Construct | Reported reason |
|---|---|
| Module-level code | `module initialiser` |
| `thread func` | `thread function` |
| `frozen T` parameter | `parameter 1 of type Frozen` |
| `text` parameter or result, concatenation | `parameter 1 of type Str` |
| `main(args: list<text>)` | `parameter 1 of type List(Text)` |
| Interpolation `$"..."` | `` `Format` needs the interpreter `` |
| `new { }`, maps, class constructors | `` `Object` needs the interpreter `` |
| `struct with { }` | `` `Object` needs the interpreter `` |
| Lambdas, including `filter` and `map` | `` `Closure` needs the interpreter `` |
| Tuples | `` `Tuple` needs the interpreter `` |
| `try ... else` | `` `TryEnter` needs the interpreter `` |
| `await`, and any caller of an awaiting function | `may await` |
| `println` and other library calls | `core.println` |
| `math.clamp` and other names not listed above | `core.math.clamp` |
| Bare engine functions: `sin`, `sqrt`, `abs`, `min`, `max`, `clamp`, `move_toward`, `vec2`, ... | `` `Effect` needs the interpreter `` |
| Untyped, `dynamic` or nullable parameter | `parameter 1 has no type` |
| `behaviour` hooks and methods | `parameter 1 has no type`, `a captured variable has no type` |
| A closure capturing a mutable variable | `captures a variable that changes` |

## Reading the performance report

```text
hidl check --perf-report kernel.hor
```

Each line shows a function, `[hot]` or `[cold]`, and `[AOT]`, `[AOT+SIMD]` or `[VM-Fallback: reason]`. Every fallback is repeated as an `info[P016]` note. The `static ops` percentage does not decide eligibility; the badge does.

`main`, class constructors and `<init>` on the VM are normal. Look at your hot functions.

**Important:** the lints `P001` to `P012` run only when `INPUT` is a single `.hor` file. In project mode, `check` prints types, isolation and `P016` only. To lint a project's kernel, keep it in a module that checks on its own and run `check --perf-report` on that file.

## Performance lints

A function is hot when it is a `thread func`, is named `fixed_tick` or `frame_tick`, is a `par for` body, or is called by one of these. Cold functions get only `P002` and `P005`.

| Code | Meaning | Fix |
|---|---|---|
| `P001` | An operation is still `dynamic` | Annotate the operands |
| `P002` | A parameter is `dynamic` but every caller passes one type | Add the annotation the message names |
| `P005` | `par for` uses an outer local and runs sequentially | Use `par map`, or accept a plain `for` |
| `P006` | `freeze` inside a hot loop | Freeze once, before the loop |
| `P007` | Allocation inside a hot loop | Allocate once and reuse |
| `P011` | `f32` and `f64` mixed | Make both sides one width |
| `P012` | Bounds check not eliminated | Loop as `for i in 0..buf.len` |
| `P016` | Function stays on the VM | Remove the construct in the reason |

No other `P` performance codes exist. `P001` to `P007` printed as **errors** are about the way it is written. `P007` is an old form and names the new one.

Silence one deliberate finding with a comment on the line or the line above:

```hor
thread func widen(n: int, a: f32): float {
    var total = 0.0;
    // hidl: allow(P011)
    for i in 0..n { total += a * 2.0; }
    total
}
```

`--message-format=json` prints one JSON object per line with `code`, `file`, `line`, `col`, `hot`, `cost`, `help` and `fixes`. Apply a fix automatically only when its `applicability` is `machine_applicable`.

## Choosing a container

| Type | Storage and behaviour | Use for |
|---|---|---|
| `Buffer<T>` | Packed, fixed length, `u8`/`int`/`f32`/`f64` only, eligible for SIMD | Numeric arrays, grids, signals, pixels |
| `list<T>` | Growable. Each read checks the element's type. `push` and `pop` call the runtime | Collections that change length, lists of vectors or structs |
| `struct` | Immutable. Cheap field reads. `with` runs on the VM | Records passed around |
| `class` | Mutable fields, native methods. Construction runs on the VM | Long-lived state updated in place |
| `map`, `new { }` | Dynamic, VM only | Configuration, JSON, glue |

## Slow and fast

### Untyped and allocating

Slow. The parameter is untyped and `filter` creates a closure, so the function stays on the VM.

```hor
func total_slow(xs): int {
    var total = 0;
    for x in xs.filter(x => x > 0) { total += x; }
    total
}
```

Fast:

```hor
func total_fast(xs: list<int>): int {
    var total = 0;
    for x in xs {
        if (x > 0) { total += x; }
    }
    total
}
```

### Lists of numbers versus buffers

```hor
func integrate(pos: Buffer<f32>, vel: Buffer<f32>, dt: f32) {
    for i in 0..pos.len {
        pos[i] = pos[i] + vel[i] * dt;
    }
}
```

### Missing math helpers

`math.clamp` forces the VM. This does not:

```hor
func clamp_f(x: float, lo: float, hi: float): float {
    if (x < lo) return lo;
    if (x > hi) return hi;
    x
}
```

### Updating state

Slow, because `with` runs on the VM:

```hor
struct Body { x: f32 = 0.0, v: f32 = 0.0 }

func step_slow(b: Body, dt: f32): Body => b with { x: b.x + b.v * dt };
```

Fast:

```hor
class Body {
    var x: f32 = 0.0;
    var v: f32 = 0.0;
public:
    func step(dt: f32) { x += v * dt; }
}
```

### A thin entry around a native kernel

`main` itself stays on the VM. Keep the work in functions it calls.

```hor
func kernel(n: int): float {
    let xs = Buffer<f64>(n);
    for i in 0..xs.len { xs[i] = (i % 100) as float; }
    var total = 0.0;
    for k in 0..50 {
        for i in 0..xs.len { total += xs[i] * 0.5; }
    }
    total
}

func main(args: list<text>): int {
    println(kernel(100000));
    0
}
```

### Worker inputs

Pass large read-only inputs as `frozen`, so the worker does not copy them:

```hor
thread func total_of(xs: frozen list<int>): int {
    var total = 0;
    for i in 0..xs.len { total += xs[i]; }
    total
}

func main(args: list<text>): int {
    let shared: frozen list<int> = [1, 2, 3];
    println(await total_of(shared));
    0
}
```

Read a frozen list by index. `for x in xs` over one is a runtime fault (`V002`), and with `--aot` a worker returns `null` instead of reporting it. `par map`, `filter`, `map` and `core.list.*` do not accept frozen lists either.

A worker runs on the VM. Use it to keep the calling thread responsive and to use more cores, not to make one computation faster. For a single heavy computation, a native `func` usually wins.
