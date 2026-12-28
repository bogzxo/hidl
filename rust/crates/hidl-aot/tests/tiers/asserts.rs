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

// What the message says behind both sides, or the right side where they are enough.
func at_last(error: Error) { note(core.text.trim(core.text.split(error.message, "\n")[^1])); }
struct Page { title: text, lines: list<text>, size: (int, int) }
func up_to(n: int): list<int> {
    var all: list<int> = [];
    for i in 0..n { all.push(i); }
    all
}
func long_ones(n: int) {
    var other = up_to(n);
    try { assert core.list.equal(up_to(n), up_to(n + 1)); } catch (error) { at_last(error); }
    other[371] = 5;
    try { assert core.list.equal(up_to(n), other); } catch (error) { at_last(error); }
    let story = core.text.repeat("the quick brown fox jumps over the lazy dog. ", 9);
    try { assert story == core.text.replace(story, "lazy", "tired"); } catch (error) { at_last(error); }
    try { assert story == story + "The end"; } catch (error) { at_last(error); }
    let lines = ["one"];
    let page = Page { title: story, lines: lines, size: (3, 4) };
    try { assert page == Page { title: story, lines: lines, size: (3, 5) }; } catch (error) { at_last(error); }
    try { assert page == Page { title: story, lines: ["one"], size: (3, 4) }; } catch (error) { at_last(error); }
    let pages: map<text, Page> = { "first": page };
    let more: map<text, Page> = { "first": page, "last": page };
    try { assert core.map.equal(pages, more); } catch (error) { note(core.text.trim(core.text.split(core.text.split(error.message, "\n")[^1], " {")[0])); }
}
func long() { long_ones(400); }

func looked_for(n: int, word: text) {
    let words = ["a", "b"];
    let ages: map<text, int> = { "Ann": 3 };
    try { assert word in words; } catch (error) { failed(error); }
    try { assert word in ages; } catch (error) { failed(error); }
    try { assert n in 1 to 2; } catch (error) { failed(error); }
    try { assert n in 0..words.length; } catch (error) { failed(error); }
    let (one, two) = (Dog(), Dog());
    try { assert one == two; } catch (error) { failed(error); }
    try { assert core.list.equal(words, [word]); } catch (error) { failed(error); }
}
func places() { looked_for(3, "c"); }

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
         V013 {} `words == other` isn't so|  left:  [\"a\", \"b\"]|  right: [\"a\"]|  \
         `==` asks whether both are one list, and `core.list.equal` compares what they hold; \
         V013 {} `\"a b\" != $\"a {{words[1]}}\"` isn't so|  left:  \"a b\"|  right: \"a b\"; \
         V013 {} `250ms < 0.2s` isn't so|  left:  250ms|  right: 200ms;",
        first + 1, first + 2, first + 3, first + 4
    );
    let long = "They differ at [400], which only the right one has, 400; They differ at [371], 371 on the left and 5 on the right; \
        They differ at [35], …\"rown fox jumps over the lazy dog. the quick brow\"… on the left and \
        …\"rown fox jumps over the tired dog. the quick bro\"… on the right; \
        They differ at [405], where the left text ends and the right one goes on, …\"umps over the lazy dog. The end\"; \
        They differ at size[1], 4 on the left and 5 on the right; \
        Both hold the same at lines, but a list and a map are only equal to themselves; \
        They differ at [\"last\"], which only the right one has, Page;"
        .to_owned();
    let first = line("assert word in words");
    let places = format!(
        "V013 {first} `word in words` isn't so|  left:  \"c\"|  right: [\"a\", \"b\"]; \
         V013 {} `word in ages` isn't so|  left:  \"c\"|  right: {{ \"Ann\": 3 }}; \
         V013 {} `n in 1 to 2` isn't so|  left:  3|  right: 1 to 2; \
         V013 {} `n in 0..words.length` isn't so|  left:  3|  right: 0..2; \
         V013 {} `one == two` isn't so|  left:  Dog {{ age: 3 }}|  right: Dog {{ age: 3 }}|  An object of a class is only equal to itself; \
         V013 {} `core.list.equal(words, [word])` isn't so|  left:  [\"a\", \"b\"]|  right: [\"c\"];",
        first + 1, first + 2, first + 3, first + 5, first + 6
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
    let expected = [("sides", sides), ("long", long), ("places", places), ("words", words), ("parts", parts), ("knows", knows)];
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
