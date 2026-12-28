# Waiting, tasks and other cores

## Which kind of function

| Write | Its caller | For |
| --- | --- | --- |
| `func` with `await` in it | Waits until it is done | Steps one after the other |
| `async func` | Goes on. The call returns a `Task` | Something beside the caller, which may be paused or stopped |
| `thread func` | Goes on until it says `await` | Files, servers and long work, on another core |
| `once func`, `once async func` | Gets the result of the first call | Loading something at its first use |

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

- `await all(…)` runs all of them together and returns a tuple, `let (a, b) = await all(f(), g());`. `race` returns the first result and stops the others.
- What is stopped ends at its `await`. What it did before stays, so change shared state behind the last `await`.
- `task.running`, `task.paused = true`, `task.stop()`, `await task`. Waiting for a stopped task is an error: `try await task else null`.
- Times have a unit: `250ms`, `2s`. There are no minutes, write `300s`. `n * 1ms` makes one of a number, `time / 1ms` a number of a time.
- A task that nobody waits for ends with the program. `main` waits for what has to be finished.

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

- `once` and `when` replace a `bool` that remembers something. They belong into code that runs again and again, and each object remembers for itself.
- `on change` runs after each assignment of another value. `items.push(x)` is no assignment.
- They are members of a class or stand in its functions. A variable of a file can't have `on change`.

## Other cores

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

A `thread func` gets copies of its arguments and sees no `this`, no objects and no variables of the program. Give it what it needs.

- Work inside the library, such as `crypto.sha256` of large files or `http.get`, gains from it: four files take little longer than one.
- A loop of your own is a different matter. In this version most programs run it in the interpreter on other cores, and a plain call in machine code
  is then faster than four cores. One function in machine code that calls the library, such as `func say() { println(1); }`, is enough for that.
  Measure both ways with `time.instant_ns()` and keep the faster one.
- Machine code is made while the program starts. A task that begins before it is ready stays in the interpreter to its end, so measure
  after `await 1s`.
