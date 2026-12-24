# Speed

`hidl run` and Horizon turn functions into machine code while they run. A published game and `hidl build` have it from
the start. A function is machine code as a whole or not at all. The results are the same either way.

## What stays with the interpreter

`hidl check --perf-report .` says it for every function, with the reason:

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

`hot` is what runs in every tick or on another core, and only there the report gives hints. `SIMD` means several
numbers at once.

## What makes it faster

- Keep loops with much arithmetic in functions of their own, and texts with holes outside them.
- Give everything a type. The numbers `static ops` and `dynamic` of the report show where one is missing. A script
  without a project is `loose`, and what is in its lists isn't known. `--typing checked` changes that.
- `Buffer<f32>(n)` for many numbers, with `for i in 0..buffer.length`.
- Make lists and objects before the loop.
- Don't mix `f32` and `float` in one calculation.
- `par map` and `thread func` use more cores. What they get is copied, unless it is `frozen`. Use them for what takes
  longer than a picture.

The [table of codes](../../../../docs/spec/v1/diagnostics.md#speed) has the hints of the report, and how to silence one.

## Measuring

`hidl bench FILE.hor` runs `main` with machine code and without and compares. For a game look at a whole frame, not at
one function.
