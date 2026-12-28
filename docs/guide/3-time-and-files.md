# 3. Time, tasks and many files

## Waiting

`await` waits without holding anything else up.

```hor run
func boil(): text {
    await 20ms;
    "tea"
}

func main() {
    println("The water is on.");
    println($"Here is your {await boil()}.");
}
```
```text
The water is on.
Here is your tea.
```

Times have their unit behind them: `250ms`, `2s`, and `30fr` for thirty steps of
a game. In a game a door can open, wait two seconds and close again in three
lines, while everything else goes on.

Whoever calls a function that waits, waits with it. For two at the same time
there are `all`, which waits for each of them, and `race`, which takes the first
one and ends the others. `within` ends one that takes too long:

```hor run
func boil(what: text, time: duration): text {
    await time;
    what
}

func main() {
    println(await all(boil("tea", 20ms), boil("rice", 40ms)));
    println(await race(boil("tea", 20ms), boil("rice", 10s)));
    println(try await boil("rice", 10s) within 20ms else "still hard");
}
```
```text
("tea", "rice")
tea
still hard
```

A function that is ended this way stops where it waits and does nothing more.
What it did before stays done, so let it change what others see behind its last
`await`, or let whoever began it put things right.

## Something that goes on beside you

An `async func` doesn't hold up whoever calls it. It begins at the call, runs up
to its first `await`, and goes on beside you from there. The call gives a
`Task`, and with that you can ask, pause, stop or wait:

```hor run
async func boil(what: text, time: duration): text {
    println($"The {what} is on.");
    await time;
    println($"The {what} is ready.");
    what
}

func main() {
    let tea = boil("tea", 40ms);
    let rice = boil("rice", 10s);
    println("Meanwhile I lay the table.");
    rice.stop();
    println($"Rice {rice.running}, tea {tea.running}.");
    println($"I drink {await tea}.");
}
```
```text
The tea is on.
The rice is on.
Meanwhile I lay the table.
Rice false, tea true.
The tea is ready.
I drink tea.
```

- `task.running` is `true` until it is through or stopped.
- `task.paused = true` holds it, `false` lets it go on. Its times stand still
  meanwhile, and everything that it began itself stands still with it.
- `task.stop()` ends it at its `await`. Whoever waits for it gets an error, so
  `try await task else …` has another value for that.

So there are three kinds of functions that take their time. Take a plain `func`
where the caller should wait, an `async func` where the caller goes on, and a
`thread func`, which comes next, where there is much to work out.

In a game a task ends with the entity whose script began it. Keep it in a
variable, `var round: Task? = null;`, if you want to stop it later, and look at it
before you begin another, as in
`if round == null || !round.running { round = walk_around(); }`.

## What happens only once

Many things in a game happen the first time and never again, and others each
time that something begins. `once` and `when` say that, and you need no variable
that remembers it:

```hor run
class Guard {
public:
    var distance: float = 100;

    func look_around() {
        once this.distance < 20 { println("Who are you?"); }
        when this.distance < 20 { println("Stand still!"); }
    }
}

func main() {
    let guard = Guard();
    for distance in [50, 10, 5, 40, 15] {
        guard.distance = distance;
        guard.look_around();
    }
}
```
```text
Who are you?
Stand still!
Stand still!
```

- `once` runs the first time that its condition is true. After that nobody even
  asks for it any more.
- `when` runs each time that its condition becomes true. At 10 it does, at 5 it
  is still true, and at 15 it has become true again. An `if` in its place would
  run three times.
- Each guard remembers for itself. A second one asks who you are as well.
- `when` in a `match` is something else. There it says when a case counts.

A function can be `once` too. Its first call does the work, and each later one
gives what came out then:

```hor run
once async func boil(): text {
    println("The water is on.");
    await 20ms;
    "tea"
}

func main() {
    boil();
    println($"A cup of {await boil()}.");
    println($"A cup of {await boil()}.");
    boil.reset();
    println($"Another cup of {await boil()}.");
}
```
```text
The water is on.
A cup of tea.
A cup of tea.
The water is on.
Another cup of tea.
```

A `once async func` gives every caller the same task. So you can call it in each
tick and still begin only one. `reset()` behind its name lets it run again, and
ends one that still runs.

What was done counts from the moment in which the block begins. If it waits, it
doesn't begin a second time meanwhile, and if it fails, it isn't tried again.
And it belongs to the object, not to a call: a `once` in an `async func` doesn't
run again when you call the function again. For something that every call does
once, take a variable in the function.

## What happens when a variable changes

A bar shows the health of a player, and the health changes in five places. Write
what follows from it once, behind the variable:

```hor run
class Player {
public:
    var health: int = 100;

    on change health(old) {
        println($"{old} becomes {this.health}.");
        if this.health == 0 { println("The end."); }
    }
    func hurt(by: int) { this.health = max(0, this.health - by); }
}

func main() {
    let player = Player();
    player.hurt(30);
    player.hurt(0);
    player.health = 10;
    player.hurt(50);
}
```
```text
100 becomes 70.
70 becomes 10.
10 becomes 0.
The end.
```

- `on change health(old)` runs right behind each assignment to `health`, whoever
  makes it. `old` is the value from before. Leave the brackets out if you don't
  need it.
- It runs only if the value is another one. `player.hurt(0)` starts nothing, and
  nor does the first value that a variable gets.
- What is inside of a list isn't the value of the variable. After
  `this.items.push("key")` it is still the same list, so no hook runs. Call a
  function there that does both.
- In the hook you can set the variable itself, for example to keep it below 100.
  That doesn't start the hook again.
- A hook can wait, for example with `await 2s`. Whoever made the assignment goes on
  meanwhile.

In a game the hook of a variable that a `tween` moves runs in each tick in which it
moves. It runs as well when you try another value in Hex's Inspector while the game
runs.

A hook also runs when a script gives a variable what it had saved. So a
bar is right after loading, and nobody has to think of it. A sound or a flash
isn't wanted there. Set a `bool` such as `this.is_loading` around that assignment, and
ask for it in the hook.

## Work beside the game

A `thread func` runs on another core. You get its result with `await`.

```hor run
thread func sum_to(n: int): int {
    var sum = 0;
    for i in 1 to n { sum += i; }
    sum
}

func main() {
    println(await sum_to(100));
    let (small, big) = await all(sum_to(10), sum_to(1000));
    println($"{small} and {big}");
}
```
```text
5050
55 and 500500
```

It gets copies of what you pass and can't see the variables of the game, so two
of them can never write to the same thing. Objects aren't copied, so it has no
`this` either, and gets the values it needs, as in `await this.far(this.width)`.
HIDL reports it if you try something else. Use it
for what takes long: a new piece of a world, a path through a maze. It has the
library as everywhere, `math` and `random` too:

```hor run
thread func hills(width: int): list<float> {
    var heights: list<float> = [];
    for x in 0..width {
        heights.push(round(sin(x) * 10));
    }
    heights
}

func main() {
    println(await hills(5));
}
```
```text
[0, 8, 9, 1, -8]
```

`par map` does the same for each item of a list:

```hor run
func main() {
    println(par map([1, 2, 3], n => n * n));
}
```
```text
[1, 4, 9]
```

## Something may go wrong

`try` takes another value if something fails.

```hor run
func main() {
    println(try core.text.int("12") else 0);
    println(try core.text.int("twelve") else 0);
}
```
```text
12
0
```

`catch` tells you what went wrong. And with `throw` a function of your own says
that it can't do what was asked:

```hor run
func half(n: int): int {
    if n % 2 != 0 { throw $"{n} has no half"; }
    n / 2
}

func main() {
    for n in [4, 5] {
        try {
            println(half(n));
        } catch (error) {
            println(error.message);
        }
    }
}
```
```text
2
5 has no half
```

Without the `try` the program ends there and prints the message and its line.

## Keep something

`json.stringify` makes a text of a value. To get the value back, write its type in
front of `json.parse`:

```hor run
struct Score { name: text, points: int = 0, best: duration? }
struct Save { level: int, scores: list<Score> }

func main() {
    let save = Save { level: 3, scores: [Score { name: "Ann", points: 12, best: 90s }] };
    let kept = json.stringify(save);
    println(kept);

    let again: Save = json.parse(kept);
    println(again.scores[0].points);
}
```
```text
{"level":3,"scores":[{"name":"Ann","points":12,"best":"90000ms"}]}
12
```

A field that isn't in the text gets its default value, so a file from before you
added `points` still works. If something is wrong, the message says where, as in
`scores[2].name is missing`. `json.try_parse` gives `null` instead.
`json.write_file("save.json", save, true)` and `json.read_file` do the same with a
file.

A duration needs its unit. Files that other programs write often have a bare
number there. Read it as the `int` it is, and give it the unit yourself:

```hor run
struct Song { title: text, length_ms: int }

func main() {
    let song: Song = json.parse("{ \"title\": \"Rain\", \"length_ms\": 1500 }");
    let length = song.length_ms * 1ms;
    println(length + 500ms);
}
```
```text
2000ms
```

## A project

A program of several files is a folder with a `project.hor`. `hidl new Shop`
makes one with a script and a test in it that runs at once, and this is what we
put there:

```hor file=project.hor
project {
    name: "Shop",
    namespace: Shop,
    version: 1.0.0,
    entry: Shop.Main.main,
    typing: checked,
}
```

`typing` says how strict HIDL is. `loose` lets you leave types out, `checked`
warns where one is missing, and `strict` wants every one. Without a word it is
`checked`, for a single file too, and that is a good place to stay.

```hor file=scripts/Goods.hor
namespace Shop.Goods;

struct Item {
    name: text,
    price: int in 0 to 1000 = 1,
}

func total(items: list<Item>): int {
    var sum = 0;
    for item in items { sum += item.price; }
    sum
}

private func secret(): text => "Only this file sees me.";
```

```hor file=scripts/Main.hor
namespace Shop.Main;
using Shop.Goods;

func main(args: list<text>): int {
    let bag = [Item { name: "rope", price: 4 }, Item { name: "lamp", price: 9 }];
    println($"{bag.length} things for {total(bag)} coins");
    0
}
```

```sh
hidl run
```
```text
2 things for 13 coins
```

- A file says which `namespace` it belongs to, and `using` brings the names of
  another one in. Files of the same namespace see each other without it.
- The `main` of a project takes the words of the command line and gives the
  number the program ends with. 0 means that all went well.
- `in 0 to 1000` is a rule. A price of 2000 is refused, and in Hex the field gets a
  slider.

`hidl build -o shop` makes a program out of it that runs without HIDL. A command
without a folder takes the one you are in. `hidl help` lists the commands.

## Tests

A test has a sentence that says what has to be so, and behind `assert` the question
whether it is. `hidl test` runs them all.

```hor file=scripts/Tests.hor
namespace Shop.Tests;
using Shop.Goods;

test "nothing costs nothing" { assert total([]) == 0; }

test "prices add up" {
    let one = Item { name: "rope", price: 4 };
    assert total([one, one]) == 8;
}
```

```sh
hidl test
```
```text
ok scripts/Tests.hor: nothing costs nothing
ok scripts/Tests.hor: prices add up
2 passed
```

A test ends at the first `assert` that isn't so, and says what stood on both sides.
With `== 9` in the last line it is:

```text
FAIL scripts/Tests.hor: prices add up
  scripts/Tests.hor:8: `total([one, one]) == 9` is false
    left:  8
    right: 9
```

`assert` works outside of tests too. It is for what can only be wrong if you made a
mistake, and a published game leaves these lines out. So nothing in them may change
anything, and what a player or a file can do wrong needs an `if`. A text behind it
says more than the question does.

```hor run
func share(coins: int, people: int): int {
    assert people > 0, "nobody is there to share with";
    coins / people
}

test "everybody gets the same" {
    assert share(9, 3) == 3;
    assert share(10, 3) == 3, "what is left over stays in the purse";
}

func main() { println(share(12, 4)); }
```
```text
3
```

A test can be given values. You write which there can be, and `hidl test` makes them up. If there
are few ways, it tries all of them, and otherwise 200, the ends of the ranges first.

```hor file=scripts/Purse.hor
namespace Shop.Purse;

func share(coins: int, people: int): int => coins / people;

test "nothing gets lost" (coins: int in 0 to 40, people: int in 1 to 6) {
    assert share(coins, people) * people + coins % people == coins;
}
```

```sh
hidl test --only lost
```
```text
ok scripts/Purse.hor: nothing gets lost, all 246 cases
1 passed
```

If one of them fails, you see the simplest that does. If you forget what is left over, as in
`assert share(coins, people) * people == coins;`, that is one coin for two:

```text
FAIL scripts/Purse.hor: nothing gets lost
  scripts/Purse.hor:6: `share(coins, people) * people == coins` is false
    left:  0
    right: 1
    given: coins: 1, people: 2
    case 8 of 246
```

`await 2s` takes no time in a test, only its clock goes on. A test that isn't done after
60 seconds, by that clock or by yours, fails and says the line it was on.
`run: { test_limit: 90s }` in `project.hor` gives all of them more.

`hidl test --only prices` runs those with `prices` in their sentence, and
`hidl test --list` only says which there are.

A test can also play a scene of a game, as the [next chapter](4-game-2d.md#a-test-that-plays)
shows.

Now you know the language. Next: [a small 2D game](4-game-2d.md).
