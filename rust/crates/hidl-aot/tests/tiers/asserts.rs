//! `assert condition, "what is wrong";`: what it says about something that isn't so, what it asks on the way, and that it is the
//! same on every machine. A published game leaves the lines out.
use super::apart::machines;
use super::change::wrong;
use super::*;
use hidl_compiler::types::TypingMode;

const ASSERTS: &str = r#"var log: text = "";
func next() { }
func told(): text { core.text.trim(log) }
func note(what: text) { log += $"{what}; "; }
func failed(error: Error) { note(core.text.replace($"{error.code} {error.line} {error.message}", "\n", "|")); }
func asked(n: int): int { note($"asked {n}"); n }
func says(): text { note("said"); "own words" }

class Dog { public: var age: int = 3; }
struct Item { name: text, price: int? = null }

func both_sides(n: int) {
    let half: float = 0.5;
    let words = ["a", "b"];
    let other = ["a"];
    try { assert n == 4; } catch (error) { failed(error); }
    try { assert half * 2 > n; } catch (error) { failed(error); }
    try { assert words == other; } catch (error) { failed(error); }
    try { assert "a b" != $"a {words[1]}"; } catch (error) { failed(error); }
    try { assert 250ms < 0.2s; } catch (error) { failed(error); }
}
func sides() { both_sides(3); }

func in_words(n: int) {
    try { assert n < 3, $"{n} is too much"; } catch (error) { failed(error); }
    assert n > 1, says();
    try { assert n > 5, says(); } catch (error) { failed(error); }
    try { assert false; } catch (error) { failed(error); }
    try { assert false, "never"; } catch (error) { failed(error); }
}
func words() { in_words(3); }

// Each is asked once, and none behind the one that isn't so.
func one_by_one(n: int) {
    try { assert n > 1 && n > 2 && n > 7 && n > 0; } catch (error) { failed(error); }
    try { assert 0 < n < 9 < n; } catch (error) { failed(error); }
    try { assert n > 7 || n == 2; } catch (error) { failed(error); }
    try { assert !(n > 1); } catch (error) { failed(error); }
}
func parts() { one_by_one(3); }

func known(item: Item, it: dynamic): int {
    assert item.price != null;
    assert it is Dog, "no dog";
    item.price * 2 + it.age
}
func knows() {
    note($"{known(Item { name: "rope", price: 4 }, Dog())}");
    try { note($"{known(Item { name: "rope" }, Dog())}"); } catch (error) { failed(error); }
    try { note($"{known(Item { name: "rope", price: 4 }, 3)}"); } catch (error) { failed(error); }
}
test "a test may do something" {
    assert asked(3) == 3;
}
"#;

fn line(text: &str) -> usize {
    ASSERTS.lines().position(|line| line.contains(text)).unwrap() + 1
}

#[test]
fn an_assert_says_the_same_on_every_machine() {
    let all = machines(ASSERTS);
    let first = line("assert n == 4");
    let sides = format!(
        "V013 {first} `n == 4` isn't so|  left:  3|  right: 4; V013 {} `half * 2 > n` isn't so|  left:  1|  right: 3; \
         V013 {} `words == other` isn't so|  left:  [\"a\", \"b\"]|  right: [\"a\"]; \
         V013 {} `\"a b\" != $\"a {{words[1]}}\"` isn't so|  left:  \"a b\"|  right: \"a b\"; \
         V013 {} `250ms < 0.2s` isn't so|  left:  250ms|  right: 200ms;",
        first + 1, first + 2, first + 3, first + 4
    );
    let first = line("assert n < 3");
    let words = format!(
        "V013 {first} 3 is too much|  `n < 3` isn't so|  left:  3|  right: 3; \
         said; V013 {} own words|  `n > 5` isn't so|  left:  3|  right: 5; \
         V013 {} Nothing should get to this line; V013 {} never;",
        first + 2, first + 3, first + 4
    );
    let first = line("assert n > 1 && n > 2");
    let parts = format!(
        "V013 {first} `n > 7` isn't so|  left:  3|  right: 7; V013 {} `9 < n` isn't so|  left:  9|  right: 3; \
         V013 {} `n > 7 || n == 2` isn't so; V013 {} `!(n > 1)` isn't so;",
        first + 1, first + 2, first + 3
    );
    let first = line("assert item.price != null");
    let knows = format!("11; V013 {first} `item.price != null` isn't so; V013 {} no dog|  `it is Dog` isn't so;", first + 1);
    let expected = [("sides", sides), ("words", words), ("parts", parts), ("knows", knows)];
    let expected = expected.map(|(name, said)| (name, &*said.leak()));
    let wrong = wrong(&all, &expected);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The lines behind one count on it that something is there, so that part stays, and everything else goes.
#[test]
fn a_published_game_leaves_out_what_only_the_author_can_get_wrong() {
    let source = r#"
var asked: int = 0;
class Dog { public: var age: int = 3; }
func ask(): int { asked += 1; asked }
func plain(n: int): int { assert n > 5, "too small"; assert false; n }
func there(n: int?): int { assert n != null && n > 100; n * 2 }
func dog(it: dynamic): int { assert it is Dog; it.age }
func fails(call: func(): int): bool { try { call(); false } else { true } }
func plays(): int => plain(3) + there(4) + dog(Dog());
func stops(): bool => fails(() => there(null)) && fails(() => dog(3));
test "nobody tests there" { assert ask() == 1; }
"#;
    let modules = [Module { path: PATH, source }];
    let resolution = hidl_compiler::resolve(&modules);
    let run = |is_published: bool| {
        let schema = hidl_compiler::gameplay::WorldSchema { is_published, ..Default::default() };
        let program = hidl_compiler::bytecode::compile_gameplay_with(&resolution, Profile::Release, &schema, TypingMode::Checked).unwrap();
        let mut vm = Vm::load(program).unwrap();
        prepare(&mut vm, false);
        ["plays", "stops"].map(|name| {
            let id = vm.program().lookup(PATH, name).unwrap();
            vm.call(id, &[]).map(|value| format!("{value:?}")).unwrap_or_else(|_| "fails".into())
        })
    };
    assert_eq!(run(true), [format!("Int({})", 3 + 8 + 3), "Bool(true)".into()]);
    // This profile writes a fault that nobody catches into the log and gives nothing.
    assert_eq!(run(false), ["Null", "Bool(true)"]);
}
