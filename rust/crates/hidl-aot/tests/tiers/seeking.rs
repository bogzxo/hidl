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
    [lamp?.name == "lamp", none == null, first?.price, asked,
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
    [seen, (row ?? [])[0], [1, 2, 3].sum()]
}
func added(): list<bool> {
    let whole: list<int> = [1, 2, 3]; let short: list<f32> = [0.5, 1.25]; let long: list<float> = [0.5, 1];
    let none: list<int> = []; let shorts: list<f32> = []; let longs: list<float> = [];
    let few: f32 = shorts.sum(); let many: float = longs.sum();
    let loose: dynamic = [1, 2.5]; let ints: dynamic = [4, 5]; let nobody: dynamic = [];
    [whole.sum() + 1 == 7, short.sum() == 1.75, long.sum() == 1.5, none.sum() == 0, few == 0.0, many == 0.0,
        whole.map(it * 2).sum() == 12, loose.sum() == 3.5, ints.sum() == 9, nobody.sum() == 0]
}
func adds_texts(): dynamic { let texts: dynamic = ["a"]; texts.sum() }
func adds_too_much(): int { let far = [9223372036854775807, 1]; far.sum() }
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
        ("added", "true true true true true true true true true true"),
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
    for (result, _) in t.check(&[("mixed", vec![]), ("grows", vec![]), ("adds_texts", vec![]), ("adds_too_much", vec![])]) {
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

const CLEARING: &str = r#"
struct Item { name: text, price: int }
func lists(): list<int> {
    let xs = [3, 1, 2];
    let same = xs;
    var seen = 0;
    for x in xs { seen += x; xs.clear(); }
    let left = xs.length;
    xs.push(7);
    [seen, left, same.length, same[0]]
}
func maps(): list<int> {
    let prices: map<text, int> = { "rope": 4, "lamp": 9 };
    let same = prices;
    var seen = 0;
    for name, price in prices { seen += price; prices.clear(); }
    let left = core.map.keys(prices).length;
    prices["axe"] = 5;
    [seen, left, core.map.keys(same).length, same["axe"] ?? 0]
}
func loose(): list<int> {
    let xs: dynamic = [1, 2];
    let prices: map<text, int> = { "a": 1 };
    let calls: map<text, dynamic> = { "clear": () => 5 };
    let entries: dynamic = prices;
    let own: dynamic = calls;
    xs.clear();
    entries.clear();
    [xs.length, core.map.keys(entries).length, own.clear(), core.map.keys(own).length]
}
func again(): list<int> {
    let items: list<Item> = [];
    var most = 0;
    for turn in 0..200 {
        items.clear();
        for i in 0..turn { items.push(Item { name: "rope", price: i }); }
        if items.length > most { most = items.length; }
    }
    [most, items.length]
}
func puts(): list<int> {
    let xs: list<int> = [2, 4];
    xs.insert(0, 1);
    xs.insert(xs.length, 5);
    xs.insert(2, 3);
    xs
}
func takes_out(): list<int> {
    let xs: list<int> = [5, 6, 7, 8];
    let first = xs.remove(0);
    let last = xs.remove(xs.length - 1);
    var seen = 0;
    for x in xs { seen += xs.remove(0); }
    [first, last, seen, xs.length]
}
func not_there(): int { let xs: list<int> = [1, 2]; xs.remove(2) }
func in_front(): int { let xs: list<int> = [1, 2]; xs.remove(-1) }
func beyond(): int { let xs: list<int> = [1]; xs.insert(2, 1); 0 }
func takes(): list<int> {
    let prices: map<text, int> = { "rope": 4, "lamp": 9, "length": 7 };
    let rope = prices.remove("rope") ?? 0;
    let none = prices.remove("rope") ?? -1;
    let open: dynamic = prices;
    [rope, none, prices.length, open.length, open.remove("lamp"), prices.length]
}
func ends(): list<int> {
    let items: list<Item> = [{ name: "rope", price: 4 }, { name: "lamp", price: 9 }, { name: "axe", price: 4 }, { name: "bow", price: 9 }];
    let none: list<Item> = [];
    let low = items.min_by(item => item.price);
    let high = items.max_by(it.price);
    let loose: dynamic = [3, 1, 2];
    [low?.name == "rope" ? 1 : 0, high?.name == "lamp" ? 1 : 0, none.min_by(it.price) == null ? 1 : 0, loose.max_by(n => n)]
}
func mixed_up(): list<int> {
    random.seed(4);
    let xs = [1, 2, 3, 4, 5, 6, 7, 8];
    let other = random.shuffle(xs);
    random.seed(4);
    var same = 0;
    for i, x in random.shuffle(xs) { if x == other[i] { same += 1; } }
    [other.sum(), same, xs[0], other.length, core.text.repeat("ab", 3).length, core.text.repeat("a", -1).length]
}
func many(): list<int> {
    let xs: list<int> = [];
    for i in 0..70000 { xs.push(i); }
    [core.list.reverse(xs).length, xs.min_by(-it) ?? 0, core.list.concat(xs, xs).length]
}
func empty(xs: list<int>) { xs.clear(); }
func shrinks(): int {
    let xs = [1, 2, 3];
    var sum = 0;
    for i in 0..xs.length { sum += xs[i]; if i == 1 { empty(xs); } }
    sum
}
"#;

#[test]
fn a_list_and_a_map_are_changed() {
    let wanted = [("lists", "6 0 1 7"), ("maps", "13 0 1 5"), ("loose", "0 0 5 1"), ("again", "199 199"),
        ("puts", "1 2 3 4 5"), ("takes_out", "5 8 13 0"), ("takes", "4 -1 2 7 9 1"), ("ends", "1 1 1 3"), ("mixed_up", "36 8 1 8 6 0"),
        ("many", "70000 69999 140000")];
    let t = Tiers::in_profiles(|profile| lists::checked(CLEARING, profile));
    let said = t.check(&wanted.map(|(name, _)| (name, vec![])));
    for ((name, wanted), (result, _)) in wanted.iter().zip(&said) {
        let items: Vec<_> = wanted.split(' ').map(|number| format!("\"Int({number})\"")).collect();
        assert_eq!(result.as_ref().ok(), Some(&format!("[{}]", items.join(", "))), "{name} {result:?}");
    }
    for name in ["beyond", "not_there", "in_front"] {
        let said = t.check(&[(name, vec![])]);
        assert!(said[0].0.as_ref().is_err_and(|why| format!("{why:?}").contains("Bounds")), "{name} {said:?}");
    }
    // The place is looked at again after the call.
    let said = t.check(&[("shrinks", vec![])]);
    assert!(said[0].0.is_err(), "{said:?}");
}
