# What happens when a program runs

Everything happens in the order it is written, on one thread, unless `thread`
or `par` stands there. A program does the same whether it is interpreted, compiled
while it runs or compiled before: the same results in the same order, and the
same mistake at the same place.

## Names, control and calls

- **Names.** `let` can't be set again, `var` can. That is about the name. A list
  or an object behind a `let` can still be changed. `const` is a `let` that is
  worked out once at the start. Each block, each turn of a loop and each arm of
  a `match` has names of its own.
- **Several at once.** `let (a, b) = pair;` takes a tuple apart, `let [a, b] =
  list;` a list, `let {x, y} = point;` a struct by the names of its fields. A
  list that is too short is V003.
- **`if`, `while` and `match` ask for a `bool`** or a value to compare. Nothing
  else counts as true or false.
- **The value of a block** is its last expression without a semicolon. So a
  function, an arm, and an `if` with an `else` can be a value. If a function has
  a result, every way through it has to give one. `return` alone, or a function
  without a result, gives `null` to whoever asks. Where nothing can come out of
  a function, whoever keeps what it gives gets an error (T010), as in
  `let a = this.show();`.
- **A call** works out the function, then the values from left to right, then
  goes in. A name in front of a value says which parameter it is for. Those
  without a name come first. A name can stand there only if it is clear which
  function is called. In a behaviour it is also clear for a component, as in
  `me.door.show("a", loud: true)`. That means the function with this name that
  takes these arguments, one of a script before one of the engine.
- **A parameter with a default value**, `by: int = 10`, can be left out of the
  call. The function works the value out each time it is missing, after the ones
  that were given. It can use the parameters before it and what the function
  itself can use. In a call that says which function it means, any of them can
  be left out by naming the others. In any other call only the last ones can.
- **A list, a map, an object of a class** is handed on as itself, so a function
  can change it. Everything else is handed on as a value.
- **A function that uses a name from around it** keeps that very name, and sees
  what others do to it.
- **`it`** in a place that wants a function with one parameter makes one:
  `list.map(it * 2)`.
- **Setting something** works out what stands on the left, then what stands on
  the right, and then sets it. `x += f()` adds to the `x` from before the call,
  wherever `x` is kept. Where one part of a value is set, `speed.y = f()`, the
  others are those from after the call. Only a tuple in a `dynamic` with a vector
  in it, `any.x.y = f()`, keeps them from before.
- **`match`** looks at its value once and at the arms from top to bottom. What
  stands behind `when` is asked only if the case fits. The first arm that fits
  is the one, and the others are not worked out. An arm with several cases,
  `0, 1 => "few"`, fits if one of them does. Those of a union can't name what
  they hold then, only `circle(_), box(_, _) => …` (P004).
  A name in front of the arrow is a case, or a text beside a text, and never a
  `let`. One that can't fit is T010, `_ when n == most => …` asks for a value.
  Where a type is wanted that can't be `null`, every arm has to give a value of
  it (T010), and there has to be an arm for each value that can come (T006), for
  `null` too if the value may be that.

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
    let word = if high > low { "up" } else { "down" };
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

- **From left to right.** `&&`, `||`, `? :`, `??` and `?.` leave out what they
  don't need. If there is nothing in front of `?.`, the whole rest of the chain
  is left out, with everything in its brackets, and the result is `null`. `??`
  looks only for `null`. `0 < x < 9` works `x` out once.
- **Equal** are numbers of the same size, whatever their type, and texts with the
  same characters. Tuples, vectors, structs and cases are equal if what they
  hold is. Lists, maps, objects and functions are equal only to themselves. Types
  that can't be equal, such as `1 == "1"`, are T010, and so is `==` with a list or
  map that is written out, as in `items == [1, 2]`, since that one is new.
  `core.list.equal(a, b)` and `core.map.equal(a, b)` compare what two of them hold.
- **Texts** can be put together with `+`, but only with texts. `$"{value}"` makes
  a text of anything. Length, places and pieces of a text are counted in
  characters, and `<` compares character by character.
- **Places** begin at 0. `list[^1]` is the last one. `list[1..3]` is a new list
  with those at 1 and 2, `[..2]` begins at the beginning and `[2..]` ends at the
  end. A place that isn't there is V003. A map gives `null` for a key it doesn't
  have. A field that isn't there is V004.
- **A list has** `length`, `push(item)`, `pop()`, `insert(index, item)`,
  `remove(index)` and `clear()`, which change it for all who have it, and
  `map`, `filter`, `find`, `any`, `all`, `sort_by`, `min_by` and `max_by`, which
  take a function. `find`, `min_by` and `max_by` give `null` if there is no item.
  `list.sum()` adds numbers together. It gives what the list holds, an `int` for a
  `list<int>`, and 0 for an empty one.
  **A map has** `length`, `remove(key)`, which gives what stood there or `null`,
  and `clear()`. Filling a list or map again after `clear()` costs less than
  making a new one. Of a map whose type isn't known, `data.length` is what stands at
  the key `length`, if there is such a key.
- **There is one way to ask the rest.** `x in list` says whether it is in there,
  `list[0]` and `list[^1]` are the first and the last, `list[1..3]` is a part,
  `list.length == 0` says that it is empty, `list.filter(…).length` counts some of
  them, and a `for` does something with each. So there is no
  `contains`, `first`, `last`, `slice`, `is_empty`, `count`, `each` or `reduce`, and
  none of them is to be added.
- **`sort_by`, `min_by` and `max_by`** go by numbers alone or by texts alone. Of
  items with the same value the first one stays first, and `min_by` and `max_by`
  give the first. A value that is no number, as `0.0 / 0.0` gives, is V007.
- **What is too large stops the script** where it would be made, before its memory
  is taken: V006 for a list or map that the scripts' memory has no room for, and
  V007 for a text of the library that would get too long.
- **`x in all`** says whether a list has something equal to `x`, whether `x` is a
  key of a map or a field of a plain object, or whether it is a part of a text.
  What a map holds under its keys doesn't count. `x in 1..4` holds
  from 1 up to 4 without the 4, also for `1.5`, and `x in 1 to 4` with the 4. What can never be in there, such
  as `"a"` in a `list<int>`, is T010, and `in` with `null` behind it is V004.
  `!(x in all)` asks the other way round.
- **`1 to 4`** is 1, 2, 3 and 4, and **`1..4`** is 1, 2 and 3. Both stand behind
  `in` or in square brackets and are no values of their own. The other way
  round, as `4..1` or `4 to 1`, they are empty. `list[1 to 3]` has the items at 1,
  2 and 3, and there it needs both ends. `to` is a name everywhere else. A `for`
  can't go up to the largest `int` with it, that is V002.
- **`for x in list`** goes over what is in the list when it begins. What you put
  in or take out meanwhile doesn't change that. `for i, x in list` has the place
  too, `for k, v in map` the key and the value. Names in brackets take each item
  apart, a tuple, a list or a vector, `for (a, b) in pairs` and `for i, (a, b) in
  pairs`. More names than parts are T010 or V003. Maps and objects keep the order
  in which things were put in.
- **Vectors** are added, subtracted and multiplied number by number, `v * 2`
  takes each one times 2. `v.x`, `v.xy` and `v.zyx` read some of them, `r g b a`
  do the same for colors. `v.x = 1` and `v.x += 1` make a vector with another
  number there and put it where `v` stands, so nobody else who has the old one
  sees a change. That goes through several parts, `me.position.x += 1`, reads what stands
  in front once, and needs a place that can be set: a `let`, a parameter or the
  result of a call is T010. Only that number changes: what `f` does to the others
  in `v.x = f()` and `v.x += f()` stays. As everywhere, `+=` reads `v.x` before
  the right side.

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

**Printed** a value looks as it does in a script, `[1, 2]`, `Item { name: "a" }`,
`Mood.angry`, `100ms`. A text stands in quotes only inside of something else.
Numbers have as many digits as it takes to read the same number back, so `1.0`
is printed as `1`. A list that is in itself has `…` in that place, and an entity
is printed with its name alone.

## Numbers

- **`int`** has 64 bits. What doesn't fit begins again at the other end. `/`
  between two of them gives a whole number, cut off towards zero, and `%` has the
  sign of the left one. Dividing by zero is V001, and dividing by a `0` that is
  written there is T010 already, unless a `try` stands around it.
- **`float` and `f32`** follow IEEE 754. Dividing by zero gives `Infinity` or
  `NaN`, and nothing fails. `NaN` is equal to nothing, not even itself.
- **Two of different types.** An `int` with a `float` or an `f32`, or an `f32`
  with a `float`, gives a `float`. A number that is written out takes the type of
  the other side, so `x * 2` stays an `f32` if `x` is one.
- **`as`** cuts a `float` off towards zero for an `int`, and takes the nearest
  number if it is too large.
- **Handing one on.** Where a `float` is wanted, an `int` or an `f32` becomes one
  by itself: as a value for a function, a result, in a field, a list or a map. It
  makes no difference whether its type is known beforehand or shows only while
  the program runs. Every other way can lose something and needs an `as`, such as
  `x as int` or `x as f32`. Without it that is T010, or V002 if the type shows
  late. A number that is written out takes the type of its place, if it fits
  (T009). A list stays what it is: one of `int` is none of `float`.
- **The library** takes its values as any function does, so `math.pow(n, 2)` works
  with an `int` and `core.text.upper(n)` is T010. What it gives has the type its
  table says.
- **`sqrt`, `sin`, `clamp`** and the others without a module take every number, and
  what they give has the type that adding the numbers would give: `sqrt(x)` is an
  `f32` if `x` is one and a `float` for a `float`. Whole numbers stay whole in `abs`,
  `min`, `max` and `clamp`, and the others make a `float` of them. `atan2`, `asin`,
  `acos` and `atan` give an [angle](types.md#literals-that-depend-on-their-place).
  `lerp` and `move_toward` also go from one vector to another of the same size.
- **`pi`** is the number, and as good as one that is written out.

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

The functions for sines, roots and random numbers are in the
[library](library.md). They give the same digits on every system.

## When a variable changes

**`on change name(old) { … }`** in a class or a behaviour is a hook for one of its
variables. It runs right after each assignment that gives the variable another
value, before the next statement, whoever assigns and wherever that stands.

- **`old`** is the value from before and has the type of the variable. It can be
  left out, and it can have any name.
- **Another value** goes by the content for numbers, texts, vectors and structs,
  and by whether it is the same one for lists, maps and objects. `0.0` and `-0.0`
  are the same, and so are two values that are not a number.
- **Every assignment counts,** also `+=` and one to a part, so `this.place.x += 1`
  is one to `place`. What is put into a list or a map is none. A hook for a list
  or a map that nothing sets gets a hint (W016).
- **It doesn't run** for the first value, nor when Time Machine, a snapshot or a
  change of the script puts values back. It does run when a script assigns
  something that it got from `load`.
- **In its own hook** an assignment to the variable doesn't call it again. Two
  hooks that set each other's variable each run once for one assignment from
  outside. That holds up to the first `await` of a hook. Behind it an assignment is
  one like any other, and a hook that sets its own variable there gets a hint
  (W015), because it can go round for ever.
- **An assignment never waits.** A hook with an `await` goes on beside it, as an
  `async func` does. If a hook fails before that, the assignment fails with the
  same error. The variable keeps the new value, as what was done before stays done.
  Nothing goes on beside a `thread func`, so it can't make an object whose hook has
  an `await` (C003).
- **Which variables:** a `var` of the class or one that it has from another class
  and can use, and what stands in brackets behind the name of a behaviour. Not a
  `let`, nor one that is worked out or static (T010). A class has one hook for a
  variable (R003). If a class that it builds on has one too, that one runs first.
- Nobody can call a hook. Everywhere else `change` is a name like any other.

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

**`await`** waits and lets everything else go on: for a time such as `await 2s`,
for steps of a game such as `await 30fr`, or for a task. A function that waits
needs no word for it. Whoever calls it waits with it. So do `http.get` and the others that ask a server, and
`process.run`. If something is behind `await` that is there already,
nothing waits. A function that should go on without its caller is an `async func`. Outside of a function nothing can wait, neither with `await` nor
by calling a function that does. That is T010. Those of the library hold the program up there until they are through.

**Side by side.** A call that stands directly in `race(…)`, in `all(…)` or
before `within` is a task of its own:

- `await race(a(), b())` gives the result of the first one that is through and
  ends the others. `await all(a(), b())` gives all results as a tuple.
- `await a() within 2s` ends `a()` and fails if it takes longer. `try … else`
  takes another value then.
- **All of them begin**, from left to right and each up to where it waits first.
  What one of them begins itself comes before the one beside it.
  If several are through at the same time, the leftmost wins, and one that is
  through when its time ends was in time.
- A time can stand there too, and gives `null` once it is over, as in
  `race(ask(), 2s)`.
- **What is ended stops at its `await`**, together with all it waits for, and
  goes on no more. No statement is cut in two, but what it did before stays
  done. If it said `this.is_busy = true` before the wait, nobody takes that back.
- A mistake in one of them is the mistake of its task. It fails a `race` that it
  ends first, an `all` or a limit, and is lost with one that has lost already.
- In a game they belong to the entity that began them and go with it. Also if
  one of them is through at once, what stands behind the `await` may go on only
  in the next step.
- **Only the call itself.** With `let t = a();` before, or `a() ?? 1`, the call
  is an ordinary one, and nothing is left to be ended. The check refuses that,
  and where it can't know what `t` is, it fails while running.
- A `thread func` begins no plain function this way, only another `thread func`.

**`async func`** goes on beside its caller. A call of one gives a `Task`.

- **It begins at the call,** like a plain function, and runs up to its first
  `await`. Only then the caller goes on. Everything else of it comes in later
  steps. One that waits for nothing is through when the call gives its task.
- What stands behind its `:` is what its task gives. `async func tea(): text` is
  called as a `Task<text>`. The type of a task whose result doesn't matter is
  written `Task`.
- `async (time) => …` does the same as a function without a name. An `async func`
  of a class can be `open`, and what overrides it is an `async func` too.
- `await task` gives its result, as often as you ask. `all`, `race` and `within`
  take a call of one like any other, and a task that you hold already.
- **`task.running`** is `true` until it is through or stopped, also while it is
  paused.
- **`task.paused = true`** holds it at its `await`. Its times stand still, and
  what it began itself is held with it: other calls, tweens, limits. What it only waits
  for goes on, and so does a `thread func` that it began. A limit around it runs on. With `false` it has as much
  left as it had.
- **`task.stop()`** ends it at its `await`, together with what it began itself. If
  it stops itself, it ends at its next `await`. One that lost a race or took
  longer than its limit is stopped too, also if a variable holds it. To stop one
  that is through does nothing. `await` of a stopped one fails.
- **A mistake in it** is the mistake of whoever waits for it. If nobody does, it
  is reported a second later at the latest, and the program goes on.
- In a game it belongs to the entity whose script made the call, also if the
  function is one of another entity. It ends with that entity, and without one
  it ends with the scene.
- A `thread func` and the function of `par map` can't call one (C003), and the
  task of a `thread func` can't be paused (T010).
- Begun in every `on tick` with nothing in front of it, there would be one more
  of them sixty times a second. That gets a hint (W013).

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

**`once` and `when`** remember what they did.

- **`once condition { … }`** runs the first time that the condition is true. From
  then on the condition isn't worked out any more.
- **`when condition { … }`** runs each time that the condition becomes true, and
  also if it is true the first time. It runs again only after the condition was
  worked out here and was false.
- **`once func`** runs at its first call. What it gave then, every later call
  gives, whatever it is called with. A **`once async func`** gives every call the
  same `Task`. A plain one can't wait (T010).
- **It counts as done before it begins.** A block that waits doesn't begin a
  second time meanwhile, and one that fails isn't tried again. A `once func` that
  should give something and failed fails in each later call with the same error,
  and its message says that it is the one of the first call.
- **`name.reset()`**, right behind the name of a `once func`, lets it run again. If
  its task still runs, it is stopped first. No other function has `reset()`
  (T010).
- **What they remember belongs to the object** whose function they are in, for each
  place in the script and not for each call. In a function that belongs to no
  object the program remembers it. In a loop there is one memory for all rounds,
  and a condition that asks for the item of the loop gets a hint (W014).
- A `struct` has no room for it, and `extend` neither (P004). A `thread func` can't
  use them (C003), and their condition can't have an `await` (T010).
- An override of a `once func` is one too. Each of the two remembers for itself, so
  `base.open()` in it runs the one below once as well, and `reset()` is for both.
- All of them are names like any other elsewhere, such as in `let once = 1;`. In a
  `match`, `when` says when [a case counts](types.md#declarations).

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

**`thread func`** runs on another core. A call of one gives a `Task` at once.

- It gets copies of its values. It has no `me`, no `scene` and no `var` of the
  file (C001 to C005), and a `let` of the file it works out for itself. A
  `Buffer` isn't copied but moved, and whoever gave it away can't use it any more.
- Nobody copies an object. So a `thread func` of a class has no `this` and no
  `base`, and none takes an object or gives one, also not in a list (C001). Give
  it the values that it needs, as in `await this.far(this.width)`. It can make
  objects of its own.
- It waits for other tasks of its kind and not for a time or a frame, as nothing
  goes on beside it (C003).
- It has the whole library, but not what belongs to the thread of the program:
  open connections (`net`, `ws` and the server of `http`), plugins (`ffi`) and
  windows (`ui`), which are C003. What it prints comes with its result.
  `random` goes on from where the program is, so the same seed gives the same
  numbers here as well.
- `await task` gives its result, as often as you ask. `all`, `race` and `within`
  take a task as they take a call. A function may hand on a task that it was
  given or made.
- It ends in the middle of its work if `stop()`, a race or a limit ends it, since nobody
  sees what it does. It has `running` too, and can't be paused.
- **`par map(list, f)`** works on several cores and gives the list of all results
  in their order. `f` uses only what it is given (C002).
- A browser has no other cores for a game. There a task runs when the step of
  the game collects results, and the parts of `par map` run one after the other.
  The game does the same as elsewhere, but a long task holds the frame up.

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

**When something fails**, such as a place that isn't in a list, the function
ends there, and so does the one that called it, up to a `try` or to the outside.
What was done before stays done. `hidl run` prints the [code](diagnostics.md),
the place and the reason, and ends. What a game does then stands in
[its chapter](games.md#when-a-script-fails).

**`try a else b`** is `a`, or `b` if something in `a` fails. `try await task else
b` does the same for a task. Both sides are a value or a block, and a block may
have a `return`, a `break` or an `await` in it. A `try` that begins a statement
and ends with a block needs no `;`, as an `if` needs none.

**`try a catch (error) b`** is the same, and in `b` the name in the brackets is an
`Error` that says why `a` failed. It has a `message`, the `code`, the `file` and
the `line`. Any name can stand in the brackets.

**`throw`** makes the function fail. Behind it stands a text that says what is
wrong, and the code is V010. `throw error;` passes on what was caught, with the
place where it failed first.

What can't be caught is V006: a program that never ends, functions that call each
other too deep, no memory left, and being stopped from outside.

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

`assert condition;` says what has to be so at this line. If it isn't, the function fails there with V013, and the
message has the condition and what stood on both sides of its comparison. Behind a comma stands a text that says what
is wrong. It is only worked out when it is needed. Of `a && b` each side is asked for itself, so that the message names
the one that isn't so, and so is each part of `a < b < c`. Both sides are also told behind `in`, `core.list.equal` and
`core.map.equal`. Where they are long, a third line has the first place where they differ, `They differ at items[371].price,
2.5 on the left and 3 on the right`.

It is for what can only be wrong if the author of the script made a mistake, and an `if` is for what a player or a file
can do. A published game leaves these lines out. That is why nothing behind `assert` may change anything, wait or give
something else each time, which is T025. Only a [test](build.md#tests) may do that. Behind `assert x != null;` the
language knows that `x` is there, as behind an `if` that leaves, and `assert x is Dog;` works the same way. These two stay
in a published game, because the lines behind them count on them. `hidl run`, `hidl test` and a program of `hidl build` look
at all of them.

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
  `coins % 2 == 0` isn't so
  left:  1
  right: 0
```

`assert` is a name like any other everywhere else, and so is `test`.

```hor fails
func main() {
    assert 1 + 1 == 3;
}
```
```text
V013
```

## Rules

`requires`, `ensures` and `invariant` say what has to be so, each with one condition. A rule finds the mistake of
whoever writes the script. What a player or a file does is no mistake, so an `if` takes care of that.

- **`requires`** stands between the head of a function and its body, and is looked at before the function runs. If it
  isn't so, the function fails with V012 at the line that called it. The body and the rules below it know what it says,
  so behind `requires name != null` the name can be used.
- **`ensures`** stands in the same place and is looked at when the function is done, wherever it returns. If it isn't
  so, that is V011 at the rule. **`result`** is what the function gives, and **`old(count)`** what `count` was before the
  function ran. Of a list, a map or an object it takes what is compared, as in `old(this.items.length)`, because the list
  itself would be the same one afterwards (T010). A function that fails ensures nothing.
- **`invariant`** stands beside the fields of a struct, a component, a class or a behaviour and ends like a field there,
  with a `,` or a `;`. It is looked at when an object is made, when a function of the type that changed something is done
  or waits, and when somebody else changed something, at the latest at the end of a `try` around that. If it isn't so, that is V011 at the line that wrote last. So a function
  may change two fields one after the other. It names what belongs to the object and what never changes. A variable of the
  file and a parameter of the class are T025.
- **`when`** behind the condition says where the rule counts, `invariant this.has_key when this.is_open;`. Where it isn't
  so, the condition isn't asked, and it knows what the one behind `when` says, as in
  `requires name.length > 0 when name != null`.
- **A function may have as many of them** as it needs, each on a line of its own. They are looked at in the order in which
  they stand, behind the ranges of the parameters, and the first one that isn't so is told. The message has the
  condition and what stood on both sides of its comparison, as with [`assert`](#assert).
- **They only ask**, as an `assert` does, and anything else is T025. A published game leaves them out, except for a `requires` that says that
  something isn't `null`, and the invariants of what data from outside is made into.
- **What the engine calls has none**, `on tick(dt)` or `func on_contact(contact)`, because no line of a script calls it.
  Neither has a function without a body, and an interface and an `extend` have no `invariant` (P004).
- **Where a class builds on another one**, all invariants of both count. A function that replaces another one keeps the
  rules of that one and can add an `ensures`. It can't have a `requires` of its own, because who calls it may only know the
  class below. The rules of a function that can be replaced contain no function of their own and no parameter of the class.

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
V012: pay requires `price > 0`, and that isn't so
  left:  -5
  right: 0
0
V011: Span has the invariant `from <= to`, and that isn't so
  left:  3
  right: 1
```

The three words are names like any other everywhere else, and so are `result` and `old`.
