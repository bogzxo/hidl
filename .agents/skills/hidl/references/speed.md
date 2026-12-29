# Speed

`hidl run` and Horizon JIT-compile functions to native code while running; `hidl build` and Hex (**Scripts: Bytecode + Native**) compile ahead of time. Each function compiles as a whole or stays in the interpreter with identical semantics.

## Diagnosing VM fallbacks

`hidl check --perf-report .` lists every function's compilation tier and any fallback reason:

```hor report
struct Body { x: f32 = 0, v: f32 = 0 }

// Machine code.
func moved(body: Body, dt: f32): Body => body with { x: body.x + body.v * dt };
func turned(turn: quat, by: angle): quat => turn * quat.axis_angle(vec3(0, 1, 0), by);
func whole(xs: list<float>): float { var sum = 0.0; for x in xs { if x > 0 { sum += x; } } sum }
func pushed(xs: Buffer<f32>, by: f32) { for i in 0..xs.length { xs[i] += by; } }

// Not this.
func shown(n: int): text => $"{n}";
func both(a: int, b: int): (int, int) => (a, b);
func safe(n: int): int => try 10 / n else 0;
func later(): int { await 1ms; 1 }
func untyped(x) => x * 2;
func longer(time: duration): duration => time * 2;

func main() { println(moved(Body { v: 1 }, 0.5)); }
```
```text
::moved [cold] [AOT]
::turned [cold] [AOT]
::whole [cold] [AOT]
::pushed [cold] [AOT+SIMD]
::shown [cold] [VM-Fallback: `Format` needs the interpreter]
::both [cold] [VM-Fallback: `Tuple` needs the interpreter]
::safe [cold] [VM-Fallback: `TryEnter` needs the interpreter]
::later [cold] [VM-Fallback: `Measure` needs the interpreter]
::untyped [cold] [VM-Fallback: parameter 1 has no type]
::longer [cold] [VM-Fallback: parameter 1 of type Measure(Ms)]
```

- `hot` marks functions invoked every tick or on worker threads (performance hints appear on `hot` functions only), and `SIMD` indicates vectorized loops.

## Optimization checklist

- Isolate numeric loops in dedicated functions, keeping string formatting, tuples, `try`, `await`, and unit measures outside them.
- Annotate all types—check `static ops` vs `dynamic` in the report and always type empty lists (`let xs: list<int> = [];`).
- Store dense numeric arrays in `Buffer<f32>(n)` and iterate with `for i in 0..buffer.length`.
- Allocate lists and objects outside hot loops.
- Avoid mixing `f32` and `float` inside one expression.
- Offload multi-millisecond work to `thread func` or `par map` (arguments are deep-copied unless `frozen`, see [time-and-tasks.md](time-and-tasks.md)).

## Measuring

- `hidl bench FILE.hor` compares native vs interpreter execution of `main` (for games, profile full frame time rather than isolated functions).
