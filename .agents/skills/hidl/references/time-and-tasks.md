# Waiting, tasks and other cores

## Function kinds

| Declaration | Caller behavior | Use for |
| --- | --- | --- |
| `func` with `await` | Suspends until completion | Sequential async steps |
| `async func` | Continues immediately, returning a `Task` | Concurrent work that may pause or stop |
| `thread func` | Runs on a worker thread until awaited | Multi-millisecond CPU work and large files |
| `once func`, `once async func` | Returns cached result of the first call | Lazy one-time initialization |

```hor run
func boil(what: text, time: duration): text {
    await time;
    what
}

async func blink() {
    while true {
        await 1s;
        println("blink");
    }
}

func main() {
    let light = blink();
    println(await boil("tea", 20ms));
    println(await all(boil("tea", 20ms), boil("rice", 30ms)));
    println(await race(boil("tea", 20ms), boil("rice", 5s)));
    println(try await boil("rice", 5s) within 20ms else "not yet");
    println(light.running);
    light.stop();
    println(light.running);
}
```
```text
tea
("tea", "rice")
tea
not yet
true
false
```

- `await all(…)` runs tasks concurrently and returns a tuple (`let (a, b) = await all(f(), g());`).
- `await race(…)` returns the first completed result and stops the remaining tasks.
- Stopped tasks terminate at an `await` point with prior mutations preserved, so update shared state after the final `await`.
- Control tasks with `task.running`, `task.paused = true`, `task.stop()`, and `await task` (awaiting a stopped task throws, so wrap with `try await task else null`).
- Durations require `ms` or `s` units (no minutes—write `300s`).
- `10fr` counts game ticks and is not a `duration` (convert numbers with `n * 1ms` and `time / 1ms`).
- Unawaited tasks end when the program exits, so await any work that must finish in `main`.

## Once, when, on change

```hor run
class Player {
public:
    var health: int = 100;

    on change health(old) { println($"{old} to {this.health}"); }

    func look() {
        once this.health < 50 { println("First warning"); }
        when this.health < 50 { println("Low"); }
    }
}

func main() {
    let player = Player();
    for health in [40, 30, 80, 20] {
        player.health = health;
        player.look();
    }
}
```
```text
100 to 40
First warning
Low
40 to 30
30 to 80
80 to 20
Low
```

- `once` fires once per instance and `when` fires on every false-to-true transition in repeated code, replacing manual boolean flags.
- `on change` runs on reassignment to a different value only (`items.push(x)` does not trigger it).
- `once`, `when`, and `on change` belong inside classes (file-level variables cannot have `on change`).

## Worker threads

```hor run
func count_primes(from: int, to: int): int {
    var count = 0;
    for n in from..to {
        var is_prime = n > 1;
        var d = 2;
        while d * d <= n {
            if n % d == 0 {
                is_prime = false;
                break;
            }
            d += 1;
        }
        if is_prime { count += 1; }
    }
    count
}

thread func primes(from: int, to: int): int => count_primes(from, to);

func main() {
    let (low, high) = await all(primes(0, 5000), primes(5000, 10000));
    println(low + high);
    println(par map([5000, 10000], to => count_primes(0, to)));
}
```
```text
1229
[669, 1229]
```

- A `thread func` receives deep copies of its arguments and cannot access `this`, mutable objects, or module variables.
- Splitting multi-millisecond loops or heavy library work such as `crypto.sha256` across four `thread func` tasks scales near-linearly (for sub-millisecond work, call directly).
- `par map` has higher per-item overhead (roughly even with `map` at 40 items, ~2x faster at 600), so split performance-critical work into `thread func` chunks and measure with `time.instant_ns()`.
- A long task launched on the first line of a script may execute in the interpreter before background JIT compilation finishes.
