//! `find`, `any`, `all` and `sort_by` of a list, with its type written down and without.
use super::*;

const SEEKING: &str = r#"
struct Item { name: text, price: int }
var asked: int = 0;

func dear(item: Item): bool { asked += 1; item.price > 4 }
func typed(): list<dynamic> {
    let items: list<Item> = [{ name: "rope", price: 3 }, { name: "lamp", price: 9 }, { name: "axe", price: 5 }];
    let lamp = items.find(item => item.price > 4);
    let none = items.find(it.price > 90);
    asked = 0;
    let first = items.find(dear);
    [lamp.name == "lamp", none == null, first.price, asked,
        items.any(item => item.price == 5), items.any(item => item.price == 6),
        items.all(item => item.price > 2), items.all(it.price > 3)]
}
func loose(): list<dynamic> {
    let items: dynamic = [3, 9, 5];
    let empty: dynamic = [];
    [items.find(n => n > 4), items.find(n => n > 90) == null, items.any(n => n == 5), items.all(n => n > 4),
        empty.any(n => true), empty.all(n => false)]
}
func sorted(): list<bool> {
    let items: list<Item> = [{ name: "rope", price: 3 }, { name: "lamp", price: 9 }, { name: "axe", price: 3 }];
    let cheap = items.sort_by(item => item.price);
    let dear = items.sort_by(item => -item.price);
    let named = items.sort_by(it.name);
    let far: dynamic = [vec2(3, 4), vec2(1, 0)];
    [cheap[0].name == "rope", cheap[1].name == "axe", cheap[2].name == "lamp", dear[0].name == "lamp", dear[1].name == "rope",
        named[0].name == "axe", items[0].name == "rope", far.sort_by(at => length(at))[0] == vec2(1, 0),
        items.sort_by(item => item.price == 9)[2].name == "lamp"]
}
func inside(): list<int> {
    let rows: list<list<int>> = [[1, 2], [3, 4], [5, 6]];
    var seen = 0;
    for row in rows { if row.any(n => n == 4) { continue; } seen += row[0]; }
    let row = rows.find(row => row.all(n => n > 2));
    [seen, row[0], core.list.sum([1, 2, 3])]
}
func mixed(): dynamic { [1, "a"].sort_by(it) }
func grows(): dynamic { let xs = [1, 2]; xs.sort_by(x => { xs.push(3); x }) }
"#;

#[test]
fn a_list_is_asked_and_sorted_by_a_function() {
    let wanted = [
        ("typed", "true true 9 2 true false true false"),
        ("loose", "9 true true false false true"),
        ("sorted", "true true true true true true true true true"),
        ("inside", "6 3 6"),
    ];
    let t = Tiers::in_profiles(|profile| lists::checked(SEEKING, profile));
    let said = t.check(&wanted.map(|(name, _)| (name, vec![])));
    for ((name, wanted), (result, _)) in wanted.iter().zip(&said) {
        let result = result
            .as_ref()
            .unwrap_or_else(|fault| panic!("{name} {fault:?}"));
        let items = wanted.split(' ').map(|item| match item {
            "true" | "false" => format!("\"Bool({item})\""),
            number => format!("\"Int({number})\""),
        });
        assert_eq!(
            *result,
            format!("[{}]", items.collect::<Vec<_>>().join(", ")),
            "{name}"
        );
    }
    for (result, _) in t.check(&[("mixed", vec![]), ("grows", vec![])]) {
        assert!(result.is_err(), "{result:?}");
    }
}

const BETWEEN: &str = r#"
struct Mover { at: vec3 }
func typed(from: vec2, to: vec2): list<bool> {
    [lerp(from, to, 0.5) == vec2(5, 2), lerp(from, to, 0) == from, move_toward(from, to, 100.0) == to,
        move_toward(from, from, 1) == from, move_toward(vec2(0, 0), vec2(0, 8), 2.0) == vec2(0, 2)]
}
func loose(from: dynamic): list<bool> {
    let to = vec3(0, 0, 4);
    let mover = Mover { at: move_toward(from, to, 1) };
    [mover.at == vec3(0, 0, 1), lerp(from, to, 0.25) == vec3(0, 0, 1), move_toward(1.0, 3.0, 0.5) == 1.5]
}
func between(): bool {
    all_true(typed(vec2(0, 0), vec2(10, 4))) && all_true(loose(vec3(0, 0, 0)))
}
func all_true(list: list<bool>): bool => list.all(it);
"#;

#[test]
fn a_vector_goes_to_another() {
    let t = Tiers::in_profiles(|profile| lists::checked(BETWEEN, profile)).with_math();
    let (said, _) = &t.check(&[("between", vec![])])[0];
    assert!(matches!(said, Ok(said) if said == "Bool(true)"), "{said:?}");
}
