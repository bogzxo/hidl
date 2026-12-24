//! `item in all`.
use super::*;

const ASKED: &str = r#"
enum Mood { calm, wary }
struct Hit { at: int, by: text }
class Dog { }

func lists(n: int): list<bool> {
    let all: list<int> = [1, 2, n];
    let real: list<float> = [0.5, 2.0];
    let hit = Hit { at: n, by: "a" };
    let dog = Dog();
    let dogs: list<Dog> = [dog];
    [n in all, 9 in all, 2.0 in all, 2 in real, 0.5 in real, hit in [Hit { at: n, by: "a" }], hit in [Hit { at: n, by: "b" }],
        dog in dogs, Dog() in dogs, Mood.calm in [Mood.wary, Mood.calm], "a" in ["b"], !(n in all), n in []]
}
func others(): list<bool> {
    let map: map<text, int> = { "a": 1 };
    let object: dynamic = new { a: null };
    ["a" in map, "b" in map, "a" in object, "b" in object, "ell" in "hello", "" in "", "hi" in "h"]
}
func ranges(n: int): list<bool> {
    [n in 0..4, n in (1..n), 0.5 in 0..1, 1 in 1..1, n in 0..n + 1]
}
func any(item: dynamic, all: dynamic): bool => item in all;
func texts(which: int): bool {
    let all: list<dynamic> = [["a", 1], new { a: 1 }, "abc", freeze(["a"]), freeze({ "a": 1 }), ("b", "a"), null, 5, Dog()];
    "a" in all[which]
}
func times(which: int): int {
    var asked = 0;
    let one = () => { asked += 1; return which; };
    if one() in one()..one() + 1 { return asked; }
    return -asked;
}
"#;

#[test]
fn what_is_in_something_is_the_same_everywhere() {
    let t = Tiers::in_profiles(|profile| lists::checked(ASKED, profile));
    let mut calls = vec![
        ("lists", vec![int(3)]),
        ("others", vec![]),
        ("ranges", vec![int(3)]),
        ("times", vec![int(3)]),
        ("any", vec![int(3), int(4)]),
    ];
    calls.extend((0..9).map(|which| ("texts", vec![int(which)])));
    let said = t.check(&calls);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    let bools = |all: &[u8]| {
        all.iter()
            .map(|&b| format!("\\\"Bool({})\\\"", b == 1))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let has = |at: usize, wanted: &str| {
        assert!(texts[at].contains(wanted), "{at} {wanted} {}", texts[at])
    };
    has(0, &bools(&[1, 0, 1, 1, 1, 1, 0, 1, 0, 1, 0, 0, 0]));
    has(1, &bools(&[1, 0, 1, 0, 1, 1, 0]));
    has(2, &bools(&[1, 0, 1, 0, 1]));
    has(3, "Int(3)");
    for at in [4, 11, 12, 13] {
        has(at, "Missing");
    }
    for at in 5..11 {
        has(at, "Bool(true)");
    }
}
