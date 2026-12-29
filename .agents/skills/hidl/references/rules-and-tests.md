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

- Name each test as a sentence stating the expected property, using `assert cond;` (prints both sides on failure) or `assert cond, "reason";`.
- Parameterized tests run exhaustively up to 2,000 combinations or sample 200 cases above that and shrink failures.
- Parameterized test inputs support numbers, `bool`, `text`, enums, structs, and lists of those types.
- Always bound numeric test parameters with a range (for lists of numbers, wrap the ranged field in a `struct`, such as `struct Sample { ms: int in 0 to 1000 }`).
- Use parameterized tests for universal properties and plain tests for concrete examples and edge cases.
- `await 10s` advances virtual time instantly in tests, and individual tests time out after 60 s.
- Tests see public declarations in their namespace only (test private class behavior through public methods).
- Filter or reproduce test runs with `--only word`, `--list`, and `--seed 4711` (exit code is `1` if any test fails).

## Contracts

| Construct | Placement | When checked |
| --- | --- | --- |
| `hp: int in 0 to 100`, `in 0.. = 5`, `in 0 to max` | After the type of a field, parameter, variable, or return | Every assignment/call, plus statically in `hidl check` when known |
| `type Percent = int in 0 to 100;` | File top level for reused ranges | Same as inline ranges |
| `requires price > 0` | Between function signature and body | Before entry (failure reports the caller line) |
| `ensures result >= 0` | Between function signature and body (`result` and `old(expr)` allowed) | After return |
| `invariant this.has_key when this.is_locked;` | Inside class (ends with `;`) or struct (ends with `,`) | After any mutating function or external deserialization |
| `assert count > 0;` | Inside function body | At that statement |

- Contracts guard against program bugs only—validate user, file, and network input with `if` or `try` before calling contracted functions.
- Standalone executables from `hidl build` enforce all contracts.
- Published games keep only `assert` and unguarded `requires` whose predicate narrows types, nullability, or map keys (`!= null`, `== null`, `is`, `in`, including negated), plus invariants on deserialized external data—other `assert`s, `requires ... when ...`, `ensures`, and remaining `invariant`s are stripped, so contracts must never mutate state.
- Put each contract clause on its own line, without `;` on `requires` or `ensures`.
- Prefer range types over `requires`, and `requires` over an `if` that throws.

```hor wrong
func share(coins: int, people: int in 1 to 6): int => coins / people;

func main() { println(share(10, 0)); }
```
```text
error[T010]
```
