# What happens when a program runs

Execution is sequential on one thread unless `thread` or `par` is used. Interpreter, JIT, and AOT compilation produce identical values, side-effect ordering, and runtime errors.

## Names, control and calls

- `let` prevents rebinding, though a list, map, or object referenced by `let` remains mutable.
- `var` allows rebinding, and `const` evaluates once at startup.
- Every block, loop iteration, and `match` arm introduces its own lexical scope.
- **Destructuring:** `let (a, b) = pair;` unpacks a tuple, `let [a, b] = list;` unpacks a list (`V003` if too short), and `let {x, y} = point;` unpacks struct fields.
- **Conditions:** `if`, `while`, and `match` guards require `bool`, with no truthy or falsy coercions.
- **Block values:** the final expression without `;` is the block's value.
- Non-void functions must produce a value on every path.
- Bare `return;` and void functions yield `null`, and storing the result of a void call reports `T010`.
- **Call evaluation:** the callee evaluates first, then arguments from left to right, then the call executes.
- Named arguments follow positional arguments and require a statically resolved target.
- In a behaviour, component calls such as `me.door.show("a", loud: true)` resolve statically, preferring script methods over engine methods.
- **Default parameters:** omitted defaults evaluate fresh per call after supplied arguments, with access to earlier parameters and enclosing scope.
- Statically resolved calls may omit any default using named arguments, while other calls may omit trailing defaults only.
- **Passing semantics:** lists, maps, and class instances pass by reference, and all other types pass by value.
- **Closures:** capture outer bindings by reference and observe mutations.
- **`it`:** in single-parameter callback position, creates an implicit lambda (`list.map(it * 2)`).
- **Assignment order:** the target evaluates first, then the right-hand side, then the store.
- Compound assignment `x += f()` adds to `x`'s pre-call value regardless of where `x` is stored.
- Partial updates such as `speed.y = f()` preserve sibling fields as modified during `f()`.
- Exception: vectors inside a `dynamic` tuple such as `any.x.y = f()` preserve pre-call sibling fields.
- **`match`:** evaluates its scrutinee once and tests arms top to bottom, evaluating `when` guards only after a pattern matches.
- Multi-pattern arms such as `0, 1 => "few"` can't bind union payloads (`circle(_), box(_, _) => ...`, `P004`).
- Bare identifiers in patterns match enum or union variants, or an unquoted word matching a `text` value of that exact spelling—never new `let` bindings or `const` variables (compare variables with `_ when n == most => ...`).
- A pattern that can't match the scrutinee reports `T010`.
- When a non-null result type is required, every arm must produce that type (`T010`).
- Such a `match` must also cover every possible value, including `null` if nullable (`T006`).

```hor run
func less(a: int, b: int): int => a - b;

func size(n: int): text => match n {
    0 => "none",
    _ when n < 10 => "few",
    _ => "many",
};

func main() {
    println(less(b: 1, a: 5));
    println($"{size(0)} {size(3)} {size(30)}");

    var count = 0;
    let add = () => { count += 1; };
    add();
    add();
    println(count);

    var turns: list<func(): int> = [];
    for i in 0..3 { turns.push(() => i * 10); }
    println(turns[2]());

    let (low, high) = (1, 9);
    let word = high > low ? "up" : "down";
    println(word);
}
```
```text
4
none few many
2
20
up
```

## Operators and values

- **Short-circuiting:** `&&`, `||`, `? :`, `??`, and `?.` evaluate left to right and skip unneeded operands.
- On a `null` receiver, `?.` skips the entire rest of the member or call chain (including arguments) and yields `null`.
- `??` checks `null` only.
- Chained comparisons such as `0 < x < 9` evaluate `x` once.
- **Equality:** numbers compare by mathematical value across numeric types, and strings compare by character.
- Tuples, vectors, structs, and union cases compare structurally.
- Lists, maps, class instances, and functions compare by reference identity (`core.list.equal` and `core.map.equal` compare contents).
- Cross-type comparisons such as `1 == "1"` and comparisons against a fresh list or map literal such as `items == [1, 2]` report `T010`.
- **Strings:** `+` concatenates strings only, while `$"{v}"` formats any value.
- String `length`, indexing, slicing, and `<` operate on characters.
- **Indexing and slicing:** indices start at `0`, `^1` indexes from the end, and out-of-bounds indexing reports `V003`.
- Slices return a new list or string: `list[1..3]` takes indices `1` and `2`, `[..2]` starts at the beginning, and `[2..]` runs to the end.
- Missing map keys return `null`, while missing object fields report `V004`.
- **List methods:** `length`, `push(item)`, `pop()`, `insert(index, item)`, `remove(index)`, and `clear()` mutate the list for all references.
- Higher-order list methods (`map`, `filter`, `find`, `any`, `all`, `sort_by`, `min_by`, `max_by`) take a function, while `sum()` takes no arguments and adds numbers together.
- `find`, `min_by`, and `max_by` return `null` when empty, and `sum()` preserves element type (`0` when empty).
- **Map methods:** `length`, `remove(key)` (returning the removed value or `null`), and `clear()`.
- Refilling a list or map after `clear()` avoids reallocating a new collection.
- On an untyped map, `data.length` returns the `"length"` key if present.
- There are intentionally no `contains`, `first`, `last`, `slice`, `is_empty`, `count`, `each`, or `reduce` methods (use `in`, `[0]`, `[^1]`, `[a..b]`, `.length == 0`, `.filter(...).length`, and `for`).
- **`sort_by`, `min_by`, `max_by`:** keys must be all numbers or all strings.
- Ties preserve original order (`min_by` and `max_by` return the first), and `NaN` keys report `V007`.
- **Allocation guards:** oversized list or map allocations abort with `V006` before allocating, and oversized library strings abort with `V007`.
- **`in`:** checks list element equality, map key presence (not values), plain-object field presence, substring containment, or numeric range membership.
- Range membership checks half-open `1..4` and inclusive `1 to 4`, including floating-point values such as `1.5`.
- Impossible `in` types report `T010`, a `null` right operand reports `V004`, and `!(x in all)` negates membership.
- **Ranges:** `1 to 4` is inclusive, `1..4` is half-open, and inverted ranges like `4..1` are empty.
- Ranges appear only after `in` or inside `[...]` (`list[1 to 3]` requires both bounds).
- `to` is contextual elsewhere, and a `for` loop with `to` up to maximum `int` reports `V002`.
- **`for` loops:** iterate over a snapshot of the list at loop entry so mutations during iteration don't affect traversal.
- Maps and objects preserve insertion order during iteration.
- Loops support `for i, x in list`, `for k, v in map`, and tuple, list, or vector destructuring (`T010` or `V003` on arity mismatch).
- **Vectors:** support componentwise `+`, `-`, `*`, scalar scaling, and swizzles (`.xy`, `.zyx`, `.rgba`).
- Vector component writes such as `v.x = 1` or `me.position.x += 1` replace the variable's vector without mutating copies, evaluate the base once, and require an assignable target (`T010` on `let`, parameters, or calls).
- Only the written component changes: modifications made to other components during `f()` in `v.x = f()` or `v.x += f()` are kept, and `+=` reads `v.x` before evaluating the right side.

```hor run
struct Item { name: text }

func main() {
    let list = [1, 2, 3, 4];
    println(list[1..3]);
    println(list[^1]);

    for x in list { if x < 3 { list.push(x * 10); } }
    println(list);

    println(Item { name: "a" } == Item { name: "a" });
    let same = list;
    println(same == list && core.list.equal(list, [1, 2, 3, 4, 10, 20]));
    println(2 in list && !(2 in 0..2) && "Ann" in "Anna");

    let nobody: Item? = null;
    println(nobody?.name ?? "nobody");
    println("héllo"[1..3].length);
    println(vec3(1, 2, 3).zx * 2);
}
```
```text
[2, 3]
4
[1, 2, 3, 4, 10, 20]
true
true
true
nobody
2
vec2(6, 2)
```

- **Formatting:** `println` formats values in source syntax (`[1, 2]`, `Item { name: "a" }`, `Mood.angry`, `100ms`), omitting quotes on top-level strings.
- Floats print shortest round-trip digits (`1.0` prints `1`), cyclic lists print `…`, and entities print their name.

## Numbers

- **`int`:** 64-bit two's-complement wrapping arithmetic, where `%` takes the left operand's sign.
- **Integer division:** `/` divides an `int` by an `int` into a whole number, rounding toward zero (`7 / 2` is `3`).
- Integer division by zero throws `V001`, or reports `T010` on a literal `0` outside `try`.
- **`float` and `f32`:** follow IEEE 754, where division by zero yields `Infinity` or `NaN` without failing and `NaN != NaN`.
- **Mixed arithmetic:** combining `int` with `float` or `f32`, or `f32` with `float`, yields `float`.
- A numeric literal adopts the sibling operand's type (`x * 2` stays `f32` when `x` is `f32`).
- **`as`:** truncates floats toward zero and saturates out-of-range `int` casts to the nearest `int`.
- **Implicit widening:** `int` and `f32` widen automatically to `float` in calls, returns, fields, lists, and maps, both statically and dynamically.
- Narrowing conversions require `as` (`T010` statically, `V002` dynamically).
- Numeric literals adopt contextual types if they fit (`T009`).
- Generic lists don't convert (`list<int>` isn't `list<float>`).
- **Library functions:** follow standard conversion rules (`math.pow(n, 2)` widens `int`, while `core.text.upper(n)` is `T010`).
- Library math and random functions produce identical digits across platforms (see [library.md](library.md)).
- **Unqualified math builtins (`sqrt`, `sin`, `clamp`, ...):** return the type that adding their arguments would produce, with `abs`, `min`, `max`, and `clamp` keeping `int` while others widen `int` to `float`.
- `atan2`, `asin`, `acos`, and `atan` return [`angle`](types.md#literals-that-depend-on-their-place).
- `lerp` and `move_toward` also interpolate between vectors of the same size.
- `pi` behaves like a numeric literal.

```hor run
func main() {
    println($"{7 / 2} {-7 / 2} {-7 % 3} {7 / 2.0}");
    println(9223372036854775807 + 1);
    println(1 / 0.0);
    let half: f32 = 0.5;
    println(half * 3);
    println(3.9 as int);
    let count = 16;
    let roots: list<float> = [sqrt(count), pi, half, count];
    println(roots);
    let short = math.pow(count, 0.5) as f32;
    println(short * half);
}
```
```text
3 -3 -1 3.5
-9223372036854775808
Infinity
1.5
3
[4, 3.141592653589793, 0.5, 16]
2
```

## When a variable changes

`on change name(old) { ... }` on a class or behaviour runs synchronously immediately after any assignment that changes `name`, regardless of who performs the write.

- `old` has the variable's type, may use any identifier, and may be omitted.
- Change detection compares by value for numbers, strings, vectors, and structs, and by reference identity for lists, maps, and objects (`0.0` equals `-0.0`, and `NaN` equals `NaN`).
- Compound assignments such as `+=` and component writes such as `this.place.x += 1` trigger hooks.
- In-place list or map mutations don't trigger hooks, and a hook on a list or map field that is never reassigned warns `W016`.
- Hooks don't fire on initial field values, Time Machine rewinds, snapshot restores, or hot reload.
- Hooks do fire when a script assigns a value returned by `load`.
- Self-assignment inside a hook doesn't re-trigger it before the first `await`, and mutually updating hooks each fire once per external write.
- Self-assignment after `await` triggers normally and warns `W015`.
- Assignments never block: hooks containing `await` continue concurrently after their first `await`.
- Errors before the first `await` propagate to the assignment while keeping the new field value.
- `thread func` can't construct objects with awaiting `on change` hooks (`C003`).
- Hooks apply only to accessible instance `var`s and behaviour parameters (not `let`, computed, or `static`, `T010`).
- A class may declare at most one hook per variable (`R003`), and base-class hooks run before subclass hooks.
- Hooks aren't directly callable, and `change` is contextual elsewhere.

```hor run
class Lamp {
public:
    var light: int = 0;
    var is_on: bool = false;

    on change light(old) {
        println($"{old} to {this.light}");
        this.light = min(this.light, 10);
        this.is_on = this.light > 0;
    }
    on change is_on { println(this.is_on ? "on" : "off"); }
}

func main() {
    let lamp = Lamp();
    lamp.light = 4;
    lamp.light = 4;
    lamp.light += 20;
    println(lamp.light);
    lamp.light = 0;
}
```
```text
0 to 4
on
4 to 24
10
10 to 0
off
```

## Waiting and faults

### `await` and combinators

- `await` suspends without blocking other tasks on a `duration`, `frames`, or `Task`.
- Awaiting an already-available value doesn't suspend.
- Plain `func` declarations need no keyword to `await`, and callers wait for them automatically (likewise for `http.get` and `process.run`).
- `await` and calling awaiting functions aren't allowed outside functions (`T010`), while awaiting library calls such as `http.get` and `process.run` block until completion at top level.
- Direct calls inside `race(...)`, `all(...)`, or before `within` spawn concurrent tasks:
  - `await race(a(), b())` returns the first result and cancels the rest.
  - `await all(a(), b())` returns all results as a tuple.
  - `await a() within 2s` cancels `a()` and throws on timeout.
- Combinator calls start left to right, each running eagerly to its first `await` (including nested spawns before siblings).
- Ties go to the leftmost branch, and a call completing right as its deadline expires succeeds.
- A bare duration inside `race(ask(), 2s)` yields `null` when it expires.
- Cancellation stops at the active `await` along with child tasks, without rolling back prior side effects.
- An error fails `all`, `within`, or a `race` where it finishes first, while errors on already-lost `race` branches are discarded.
- In games, combinator tasks belong to the spawning entity and stop when it is destroyed.
- Resumption after `await` in a game may occur on the next tick even if immediately ready.
- Combinators require direct calls or tasks (pre-evaluated `let t = a();` or `a() ?? 1` is rejected statically or at run time).
- Inside `thread func`, combinators accept only other `thread func` calls.

### `async func` and `Task`

- `async func` runs eagerly to its first `await`, then returns `Task<T>` (`Task` if the result type is ignored) and continues concurrently.
- An `async func` that never awaits returns an already completed task.
- Anonymous `async (time) => ...` lambdas and `open`/`override` methods are supported (overrides must also be `async func`).
- `await task` returns the task's result as many times as awaited, and `all`, `race`, and `within` accept existing task handles.
- `task.running` is `true` until completed or stopped, including while paused.
- `task.paused = true` suspends at `await`, freezes timers, and pauses child tasks, tweens, and inner timeouts (not externally awaited tasks, outer timeouts, or `thread func` tasks).
- Setting `task.paused = false` resumes with the remaining time preserved.
- `task.stop()` cancels at `await` along with child tasks (self-stop cancels at the next `await`).
- Stopping a completed task is a no-op, and awaiting a stopped task throws.
- A task that lost a race or exceeded its `within` limit is stopped even if held in a variable.
- Unawaited task errors are reported within 1 second without terminating the program.
- In games, tasks belong to the calling script's entity—even when calling a method on another entity—and end with that entity, or with the scene if unowned.
- `thread func` and `par map` can't call `async func` (`C003`).
- `thread func` tasks can't be paused (`T010`).
- Unconditional `async func` calls inside `on tick` or `on fixed_tick` warn `W013`.

```hor run
async func count(name: text, time: duration): int {
    var steps = 0;
    println($"{name} begins");
    while steps < 3 {
        await time;
        steps += 1;
    }
    println($"{name} is through");
    steps
}

func main() {
    let quick = count("quick", 5ms);
    let slow = count("slow", 10s);
    println(await quick);
    slow.paused = true;
    println($"{slow.running} {slow.paused}");
    slow.stop();
    println(slow.running);
    println(try await slow else -1);
}
```
```text
quick begins
slow begins
quick is through
3
true true
false
-1
```

### `once` and `when`

- `once condition { ... }` runs the first time `condition` is `true`, after which `condition` isn't evaluated again.
- `when condition { ... }` runs if `condition` is `true` on the first visit and runs again only after `condition` evaluates as `false` at that site and later becomes `true`.
- `once func` caches its first call's result regardless of later arguments and can't `await` (`T010`).
- `once async func` returns the same `Task` to every caller.
- Execution marks done on entry, so awaiting blocks don't re-enter and errors aren't retried.
- A failed value-returning `once func` replays the original error on later calls, noting that it came from the first call.
- `<name>.reset()` clears a `once func` or `once async func` (stopping any running task first), and reports `T010` on other functions.
- State is stored per object (or per program at top level) and per syntactic site.
- A loop site shares one state across iterations and warns `W014` if its condition reads the loop variable.
- `once` and `when` are disallowed in `struct` and `extend` (`P004`).
- `once` and `when` are disallowed in `thread func` (`C003`).
- `once` and `when` conditions can't `await` (`T010`).
- Overrides of `once func` must also be `once func`.
- Base and override maintain separate state (`base.open()` runs base once, and `reset()` resets both).
- Both `once` and `when` are contextual identifiers outside their keyword positions (in `match`, `when` introduces a pattern guard, see [Declarations](types.md#declarations)).

```hor run
class Door {
public:
    var angle: int = 0;

    func turn(to: int) {
        this.angle = to;
        once to > 0 { println("It squeaks."); }
        when to >= 90 { println("It is open."); }
    }
    once func key(): text {
        println("Under the mat.");
        "a key"
    }
}

func main() {
    let door = Door();
    for to in [0, 90, 100, 10, 95] { door.turn(to); }
    println($"{door.key()}, {door.key()}");
    door.key.reset();
    println(door.key());
    Door().turn(20);
}
```
```text
It squeaks.
It is open.
It is open.
Under the mat.
a key, a key
Under the mat.
a key
It squeaks.
```

### `thread func` and `par map`

- `thread func` runs on a worker thread and immediately returns a `Task`.
- Arguments copy by value, while `Buffer` moves and invalidates the caller's handle.
- File-level `let` bindings evaluate independently per worker.
- `me`, `scene`, and file-level `var`s are inaccessible in `thread func` (`C001`–`C005`).
- Class `thread func` methods have no `this` or `base` and can't accept or return class instances even inside lists (`C001`), though they may construct local objects.
- `thread func` may await only other `thread func` tasks, not timers or frames (`C003`).
- Thread-bound modules—`net`, `ws`, `http` server, `ffi`, and `ui`—are disallowed in `thread func` (`C003`).
- Printed output flushes with the task's result, and `random` continues deterministically from the program's seed.
- `await task` returns the result as often as asked, `all`/`race`/`within` accept task handles, and functions may pass tasks on.
- Cancellation via `stop()`, `race`, or `within` terminates mid-execution (`running` is supported, `paused` isn't).
- `par map(list, f)` maps across worker threads preserving order, and `f` can't capture outer variables (`C002`).
- In browsers (no threads), `thread func` runs when the step collects results, `par map` runs sequentially with identical results, and a long task holds up the frame.

```hor run
thread func sum_to(n: int): int {
    var sum = 0;
    for i in 1 to n { sum += i; }
    sum
}

func tea(time: duration): text {
    await time;
    "tea"
}

func main() {
    println(await tea(5ms));
    println(await all(tea(20ms), sum_to(10), sum_to(100)));
    println(await race(10s, tea(5ms)));
    println(try await tea(10s) within 20ms else "no tea");
    println(await sum_to(4) within 10s);

    println(par map([1, 2, 3], n => n * n));
}
```
```text
tea
("tea", 55, 5050)
tea
no tea
10
[1, 4, 9]
```

### Faults, `try`, and `throw`

- Runtime errors unwind the call stack to the nearest `try` without undoing prior side effects.
- Uncaught errors print [code](diagnostics.md), location, and message and exit (for games, see [When a script fails](games.md#when-a-script-fails)).
- `try a else b` and `try await task else b` evaluate `b` on error, accepting an expression or block on either side (blocks allow `return`, `break`, and `await`).
- A statement-level `try` ending in a block omits `;`.
- `try a catch (error) b` binds an `Error` with `message`, `code`, `file`, and `line` under any chosen identifier.
- `throw msg` raises `V010`.
- `throw error;` rethrows a caught `Error` preserving its original failure location.
- `V006` (step limit, stack overflow, out of memory, external cancellation) can't be caught.

```hor run
thread func third(list: list<int>): int => list[2];

func late(): int {
    await 5ms;
    [1, 2][5]
}

func main() {
    println(try [1, 2][5] else 0);
    println(try await third([1, 2]) else 0);
    println(try await third([1, 2, 3]) else 0);
    println(try await late() else 0);
}
```
```text
0
0
3
0
```

```hor run
struct Tea { name: text, price: int? = null }

func price_of(tea: Tea): int {
    let price = tea.price;
    if price == null { throw $"{tea.name} has no price"; }
    price
}

func main() {
    for tea in [Tea { name: "green", price: 3 }, Tea { name: "black" }] {
        try {
            println(price_of(tea));
        } catch (error) {
            println($"{error.message}, {error.code} in line {error.line}");
        }
    }
    let longest = try price_of(Tea { name: "white" }) catch (error) error.message.length;
    println(longest);
}
```
```text
3
black has no price, V010 in line 5
18
```

```hor fails
func main() {
    throw "There is no price";
}
```
```text
V010
```

```hor fails
func deep(n: int): int => deep(n + 1) + 1;

func main() {
    println(try deep(0) else 0);
}
```
```text
V006
```

## Assert

`assert` checks programmer assumptions (use `if` for player or file input).

- `assert condition[, message];` throws `V013` on `false`, printing the condition and evaluated operands (evaluating `message` only on failure).
- `a && b` and chained comparisons (`a < b < c`) evaluate piecemeal so the specific failing clause is reported.
- Operands also print for `in`, `core.list.equal`, and `core.map.equal`.
- Long collections add the first differing path (for example, `They differ at items[371].price, 2.5 on the left and 3 on the right`).
- Outside [tests](build.md#tests), assertion conditions must be pure (`T025`).
- `assert x != null;` and `assert x is Dog;` narrow `x` for the remainder of the block like a guarding `if`.
- In a published game, an `assert` stays if it checks `!= null` or `== null`, tests a type with `is`, or checks membership with `in`, including negated forms (`!(...)`) and kept clauses of `&&`.
- All other `assert` statements are left out in a published game.
- `hidl run`, `hidl test`, and `hidl build` executables evaluate all assertions.
- `assert` and `test` are contextual identifiers.

```hor run
struct Item { name: text, price: int? = null }

func half(coins: int): int {
    assert coins % 2 == 0, "somebody would get less";
    coins / 2
}

func price(item: Item): int {
    assert item.price != null;
    item.price * 2
}

func main() {
    println(half(8) + price(Item { name: "rope", price: 3 }));
    try { println(half(7)); } catch (error) { println($"{error.code}: {error.message}"); }
}
```
```text
10
V013: somebody would get less
  `coins % 2 == 0` is false
  left:  1
  right: 0
```

```hor fails
func main() {
    assert 1 + 1 == 3;
}
```
```text
V013
```

## Rules

`requires`, `ensures`, and `invariant` specify design-by-contract checks for programmer invariants (use `if` for external input).

- **`requires`:** placed between function signature and body and checked on entry after parameter ranges.
- A failed `requires` throws `V012` at the call site, and a passing `requires` narrows the body and following rules (such as `requires name != null`).
- **`ensures`:** placed in the same position and checked on every normal return (not on thrown errors), throwing `V011` at the clause on failure.
- Inside `ensures`, `result` is the return value and `old(expr)` captures a comparable pre-call value (`old(this.items.length)`, not a mutable reference, `T010`).
- **`invariant`:** declared beside the fields of a `struct`, `component`, `class`, or `behaviour`, ending in `,` or `;`.
- Invariants are checked on construction, on mutating method exit or `await`, and after external mutation when the writing function exits or at the end of an enclosing `try` block (`V011` at the last write).
- Invariants may reference only object state and constants (file `var`s and class constructor parameters report `T025`).
- **`when`:** guards any rule (`invariant this.has_key when this.is_open;`), skipping evaluation when false and narrowing the condition when true.
- Multiple clauses evaluate in declaration order after parameter ranges, with operand diagnostics matching [`assert`](#assert).
- All contract conditions must be pure (`T025`).
- In a published game, a `requires` without `when` stays for the same checks as `assert` (`!= null`, `== null`, `is`, `in`, also negated) and is left out otherwise.
- In a published game, a `requires` with `when` is always left out.
- In a published game, `ensures` and `invariant` are left out, except invariants on data deserialized from outside.
- Engine callbacks such as `on tick(dt)` and `func on_contact(contact)`, bodyless functions, interfaces, and `extend` can't declare rules (`P004`).
- Subclasses inherit all base invariants.
- Method overrides inherit base rules, may add `ensures`, and can't add `requires`.
- Rules on overridable methods can't contain nested functions or class constructor parameters (`T025`).
- `requires`, `ensures`, `invariant`, `result`, and `old` are contextual identifiers.

```hor run
class Purse {
public:
    var gold: int = 10;
    var is_locked: bool = false;
    var has_key: bool = false;
    invariant this.has_key when this.is_locked;

    func pay(price: int): int
        requires price > 0
        requires price < 100 when !this.has_key
        ensures this.gold == old(this.gold) - result
    {
        if price > this.gold { return 0; }
        this.gold -= price;
        return price;
    }
    func lock() {
        this.is_locked = true;
        this.has_key = true;
    }
}

struct Span { from: int, to: int, invariant from <= to }

func length(name: text?): int requires name != null => name.length;

func main() {
    let purse = Purse();
    let names: list<text?> = ["rope", null];
    println($"{purse.pay(3)} {purse.pay(30)} {length(names[0])}");
    try { purse.pay(-5); } catch (error) { println($"{error.code}: {error.message}"); }
    purse.lock();
    println(try purse.pay(200) else -1);
    try { Span { from: 3, to: 1 } } catch (error) { println($"{error.code}: {error.message}"); }
}
```
```text
3 0 4
V012: pay requires `price > 0`, but it is false
  left:  -5
  right: 0
0
V011: Span has the invariant `from <= to`, but it is false
  left:  3
  right: 1
```
