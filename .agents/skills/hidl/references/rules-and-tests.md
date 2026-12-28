# Rules and tests

## Tests

```hor file=project.hor
project {
    name: "Bank",
    namespace: Bank,
    version: 0.1.0,
    typing: strict,
}
```

```hor file=scripts/Account.hor
namespace Bank;

type Money = int in 0..;

class Account(start: Money = 0) {
    var booked: list<int> = [];

public:
    var limit: Money = 1000;
    balance: int => start + booked.sum();
    invariant this.balance <= this.limit;

    /// Takes out as much as there is, at most `wanted`.
    func take(wanted: int): int
        requires wanted > 0
        ensures result <= wanted
        ensures this.balance == old(this.balance) - result
    {
        let taken = min(wanted, this.balance);
        booked.push(-taken);
        taken
    }

    func put(amount: Money): bool {
        if this.balance + amount > this.limit { return false; }
        booked.push(amount);
        true
    }
}
```

```hor file=scripts/Tests.hor
namespace Bank;

test "an empty account gives nothing" { assert Account().take(5) == 0; }

test "nobody takes out more than there is" (start: int in 0 to 1000, wanted: int in 1 to 2000) {
    let account = Account(start);
    let taken = account.take(wanted);
    assert taken + account.balance == start;
}

test "a full account refuses" {
    let account = Account(990);
    assert !account.put(20), "20 more are over the limit";
    assert account.balance == 990;
}

test "taking nothing is a mistake" {
    let account = Account(10);
    let why = try $"{account.take(0)}" catch (error) error.message;
    assert "requires" in why;
}
```

```sh
hidl test .
```
```text
4 passed
```

- The name is a sentence that says what is true. `assert condition;` shows both sides when it fails, `assert condition, "text";` adds a reason.
- **With parameters** the test runs for every combination up to 2,000, or for 200 of more, and shows the simplest one that fails. Types: numbers, `bool`, text, enums,
  structs and lists of them. Always give numbers a range. In a list that isn't possible: use a list of a
  struct whose field has one, `times: list<Sample>` with `struct Sample { ms: int in 0 to 1000 }`. Use it for rules that hold for all values, plain tests for examples and edge cases.
- `await 10s` takes no time in a test. A test fails after 60 s.
- Tests see everything that is public in their namespace. Members of a class above `public:` can't be read, so test what it does.
- `hidl test . --only empty` runs tests with this word, `--list` only shows them, `--seed 4711` repeats made-up values.
- The exit code is 1 if a test fails.

## Rules

| Write | Where | Checked |
| --- | --- | --- |
| `hp: int in 0 to 100`, `in 0.. = 5`, `in 0 to max` | Behind the type of a field, parameter, variable or result | At each assignment and call, and by `hidl check` where the value is known |
| `type Percent = int in 0 to 100;` | At the top of a file, for a range used twice | As above |
| `requires price > 0` | Between the head and the body of a function | Before it runs. The message shows the line of the caller |
| `ensures result >= 0` | The same place. `result` and `old(this.gold)` can be used | After it ran |
| `invariant this.has_key when this.is_locked;` | Among the members of a class. In a struct it ends with `,` as its fields do | After each function that changed something |
| `assert count > 0;` | In a function | At this line |

- A rule is for mistakes of the program. Input of a person, a file or a server is no mistake: test it with `if` or `try`, before it reaches a function with a rule.
- A program of `hidl build` checks rules too. A published game leaves `requires`, `ensures`, `invariant` and `assert` out, so they may not change anything.
- Each rule stands on a line of its own, without `;` for `requires` and `ensures`.
- Prefer a range over `requires`, and `requires` over an `if` that throws.

```hor wrong
func share(coins: int, people: int in 1 to 6): int => coins / people;

func main() { println(share(10, 0)); }
```
```text
error[T010]
```
