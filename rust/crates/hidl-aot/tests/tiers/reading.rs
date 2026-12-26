//! `let save: Save = json.parse(text)`: every kind of field there and back, and what is said about data that
//! doesn't fit.
use super::*;

const SAVES: &str = r#"
enum Mood { calm, wary, angry }
union Shape { dot, circle(r: float), rect(w: float, h: Size) }
struct Size { @range(0, 100) n: int = 5, func twice(): int => n * 2; }
struct Friend { name: text, friend: Friend?, mood: Mood = Mood.wary, }
struct Pair<A> { first: A, second: int }
struct Player {
    name: text, age: int = 7, size: Size, tags: list<text> = ["new"], likes: list<Mood>, mood: Mood?,
    friend: Friend?, by_name: map<text, Friend>, at: vec3 = vec3(1, 2, 3), pair: (int, Size), grid: list<list<Size>>,
    wait: duration = 2s, frames: frames = 3fr, half: percent = 50%, turn: angle = 90deg, wide: length = 3px,
    shapes: list<Shape>, any: dynamic, f: f32 = 0.1, floats: list<float>, aim: vec2?, ints: list<int>?, on: bool = true,
}
struct Save { version: int = 1, players: list<Player> }
struct Small { players: list<Small> = [], name: text, @range(0, 9) age: int = 1, mood: Mood?, wait: duration = 1s,
    at: vec2?, shape: Shape = Shape.dot, by: map<text, Small> = {}, pair: (int, int)? }

func player(): Player => Player {
    name: "Ann", size: Size { n: 3 }, likes: [Mood.calm, Mood.angry],
    friend: Friend { name: "Bo", friend: Friend { name: "Cy" } }, by_name: { "x y": Friend { name: "D" } },
    pair: (4, Size { n: 9 }), grid: [[Size { n: 1 }], []], ints: [1], aim: vec2(1, 2), floats: [1, 2.5],
    shapes: [Shape.dot, Shape.circle(2.5), Shape.rect(1, Size { n: 8 })], any: { a: [1, null] },
};
func both(): text => core.json.stringify(Save { players: [player(), player() with { name: "Zed", mood: angry }] });
func again(): bool {
    // The fields stand as in the struct from now on.
    let save: Save = core.json.parse(both());
    let text = core.json.stringify(save);
    let next: Save = core.json.parse(text);
    core.json.stringify(next) == text && text.length == both().length
}
func kinds(): text {
    let save: Save = core.json.parse(both());
    let one = save.players[0];
    let two = save.players[1];
    let same = one.at == player().at && one.pair == player().pair && one.friend == player().friend
        && one.wait == 2s && one.half == 50% && one.turn == 90deg && one.wide == 3px && one.frames == 3fr
        && one.shapes[1] == player().shapes[1] && one.shapes[2] == player().shapes[2] && one.aim == player().aim
        && one.f == player().f && one.likes[1] == Mood.angry && one.mood == null && two.mood == Mood.angry;
    $"{same} {one.grid[0][0].twice()} {one.friend?.friend?.mood == Mood.wary} {one.by_name["x y"]?.name} {one.any}"
}
func missing(): text {
    let size: Size = core.json.parse("{}");
    let all: list<Size> = core.json.parse("[{\"n\": 2.0, \"newer\": 4}, {}]");
    let map: map<text, list<Size>> = core.json.parse("{\"a\": [{}]}");
    let pair: Pair<Size> = core.json.parse("{\"first\": {}, \"second\": 4}");
    $"{size.n} {all[0].n} {all[1].n} {(map["a"] ?? [])[0].twice()} {pair.first.twice() + pair.second}"
}
func places(text: text): text {
    var size = Size { n: 1 };
    size = core.json.parse(text);
    let held: Pair<Size> = { first: core.json.parse(text), second: 1 };
    let maybe: Size? = core.json.try_parse(text);
    let other: Size = core.json.try_parse(text) ?? Size { n: 50 };
    let some = [1].map(it => core.json.parse(text) as Size);
    let sum = size.n + held.first.n + (maybe?.n ?? 0) + other.n + some[0].n + first(core.json.parse("[" + text + "]"));
    $"{sum + back(text).n + short(text).n}"
}
func first(all: list<Size>): int => all[0].n;
func back(text: text): Size { if text.length > 2 { return core.json.parse(text); } return Size { }; }
func short(text: text): Size => core.json.parse(text);
func quiet(text: text): text {
    let maybe: Size? = core.json.try_parse(text);
    let other: Size = core.json.try_parse(text) ?? Size { n: 50 };
    $"{maybe?.n ?? -1} {other.n}"
}
func simple(text: text): text {
    let mood: Mood = core.json.parse("\"calm\"");
    let number: float = core.json.parse("5");
    let raw = core.json.parse(text);
    $"{mood == Mood.calm} {number / 2} {raw["n"]}"
}
func tables(): text {
    let one: Small = core.toml.parse("name = \"t\"\nage = 3\n[[players]]\nname = \"u\"\nwait = \"20ms\"");
    $"{one.name} {one.age} {one.players[0].name} {one.players[0].wait == 20ms}"
}
func small(text: text): text { let one: Small = core.json.parse(text); one.name }
func late(text: text): text { let raw: dynamic = core.json.parse(text); named(raw) }
func named(one: Size): text => $"{one.n}";
"#;

/// A table is all text, and its cells become what the struct has.
const SALES: &str = r#"
enum Kind { food, tool }
struct Sale { item: text, price: float, count: int = 1, kind: Kind = food, sold: bool = false, note: text?, off: float? }
func sales(data: text): text {
    let all: list<Sale> = core.csv.parse(data);
    var said = "";
    for sale in all { said += $"{sale.item} {sale.price * sale.count} {sale.kind == Kind.tool} {sale.sold} {sale.note} {sale.off};"; }
    said
}
func pairs(data: text): float { let all: list<(text, float)> = core.csv.parse(data, { headers: false }); all[1].y }
func plain(data: text): dynamic { let all = core.csv.parse(data); all[0]["price"] }
"#;

#[test]
fn a_table_becomes_structs() {
    let t = Tiers::in_profiles(|profile| lists::checked(SALES, profile));
    let said = t.check(&[
        (
            "sales",
            vec![text(
                "item,price,count,kind,sold,note,off\nrope,2.5,4,tool,true,new,\nbread,3,,,,,0.5\n",
            )],
        ),
        ("pairs", vec![text("a,1\nb,2.5\n")]),
        ("plain", vec![text("price\n4\n")]),
        ("sales", vec![text("item,price\nrope,2.5\nbread,cheap\n")]),
        ("sales", vec![text("item\nrope\n")]),
    ]);
    let wanted = [
        "rope 10 true true new null;bread 3 false false  0.5;",
        "f64 4004000000000000",
        "4",
        "[1].price should be a float and is \"cheap\"",
        "[0].price is missing",
    ];
    for (outcome, wanted) in said.iter().zip(wanted) {
        let outcome = format!("{outcome:?}").replace('\\', "");
        assert!(outcome.contains(wanted), "{wanted} {outcome}");
    }
}

fn text(value: &str) -> Arg {
    V(Value::Text(value.into()))
}

#[test]
fn data_becomes_structs_and_goes_back() {
    let t = Tiers::in_profiles(|profile| lists::checked(SAVES, profile));
    let said = t.check(&[
        ("again", vec![]),
        ("kinds", vec![]),
        ("missing", vec![]),
        ("places", vec![text("{\"n\": 7}")]),
        ("quiet", vec![text("{\"n\": 7}")]),
        ("quiet", vec![text("{\"n\": true}")]),
        ("quiet", vec![text("{")]),
        ("simple", vec![text("{\"n\": 7}")]),
        ("tables", vec![]),
    ]);
    let wanted = [
        "Bool(true)",
        "true 2 true D { \"a\": [1, null] }",
        "5 2 5 10 14",
        "56",
        "7 7",
        "-1 50",
        "-1 50",
        "true 2.5 7",
        "t 3 u true",
    ];
    for (outcome, wanted) in said.iter().zip(wanted) {
        let outcome = format!("{outcome:?}").replace('\\', "");
        assert!(outcome.contains(wanted), "{wanted} {outcome}");
    }
}

#[test]
fn a_mistake_in_data_is_told_with_its_place() {
    let t = Tiers::in_profiles(|profile| lists::checked(SAVES, profile));
    let told = [
        (
            "{",
            "json.parse: EOF while parsing an object at line 1 column 1",
        ),
        (
            "{\"a\": 1, \"a\": 2}",
            "json.parse: \"a\" is there twice at line 1 column 12",
        ),
        (
            "[]",
            "the data should be a map with the fields of Small and is a list",
        ),
        ("{}", "json.parse: name is missing"),
        (
            r#"{"name": "a", "players": [{"name": "b"}, {"name": "c"}, {"age": 3}]}"#,
            "players[2].name is missing",
        ),
        (r#"{"name": 4}"#, "name should be a text and is 4"),
        (r#"{"name": null}"#, "name should be a text and is null"),
        (
            r#"{"name": "a", "age": 44}"#,
            "age is 44, and it goes from 0 to 9",
        ),
        (
            r#"{"name": "a", "age": 4.5}"#,
            "age should be an int and is 4.5",
        ),
        (
            r#"{"name": "a", "mood": "angri"}"#,
            "mood is \"angri\", and Mood only has calm, wary and angry",
        ),
        (
            r#"{"name": "a", "mood": 3}"#,
            "mood should be a case of Mood and is 3",
        ),
        (
            r#"{"name": "a", "wait": 250}"#,
            "wait should be a duration as in \"250ms\" and is 250",
        ),
        (
            r#"{"name": "a", "players": [{"name": "b", "wait": "2 m"}]}"#,
            "players[0].wait should be a duration as in",
        ),
        (
            r#"{"name": "a", "at": [1]}"#,
            "at should be a vec2 as in [1, 2] and is a list",
        ),
        (
            r#"{"name": "a", "pair": [1]}"#,
            "pair should have 2 values and has 1",
        ),
        (
            r#"{"name": "a", "pair": [1, "b"]}"#,
            "pair[1] should be an int and is \"b\"",
        ),
        (
            r#"{"name": "a", "shape": {"circle": ["a"]}}"#,
            "shape.circle[0] should be a float and is \"a\"",
        ),
        (
            r#"{"name": "a", "shape": "circle"}"#,
            "shape is \"circle\" with no value, and that case has one value",
        ),
        (
            r#"{"name": "a", "by": {"big one": {}}}"#,
            "by[\"big one\"].name is missing",
        ),
        (
            r#"{"name": "a", "players": {}}"#,
            "players should be a list and is a map",
        ),
    ];
    let mut calls: Vec<_> = told
        .iter()
        .map(|(data, _)| ("small", vec![text(data)]))
        .collect();
    calls.push(("late", vec![text("{}")]));
    let said = t.check(&calls);
    let wanted = told.iter().map(|(_, wanted)| *wanted);
    for ((outcome, _), wanted) in said
        .iter()
        .zip(wanted.chain(["got a map. Data becomes a Size"]))
    {
        let Err((reason, ..)) = outcome else {
            panic!("{wanted} {outcome:?}");
        };
        let reason = reason.replace('\\', "");
        assert!(reason.contains(wanted), "{wanted} {reason}");
    }
}

#[test]
fn a_type_that_data_cant_become_is_told_when_compiling() {
    let refused = |main: &str| {
        let source = format!(
            "class C {{ }} struct Q {{ c: C }} struct P {{ n: int }} func main() {{ {main} }}"
        );
        let program = compile(
            &[Module {
                path: PATH,
                source: &source,
            }],
            Profile::Release,
        );
        format!("{:?}", program.error().unwrap_or_else(|| panic!("{main}")))
    };
    for (main, wanted) in [
        (
            "let q: Q = core.json.parse(\"{}\");",
            "'c' of Q can't be read: C is a class",
        ),
        (
            "let q: C = core.json.parse(\"{}\");",
            "C is a class, and data only becomes a struct",
        ),
        (
            "let q: map<int, P> = core.json.parse(\"{}\");",
            "the names in the data are texts",
        ),
        (
            "let q: P = core.json.try_parse(\"{}\");",
            "gives `null` for data that doesn't fit, so the type is `P?`",
        ),
        (
            "let q: P = core.json.parse(\"{}\") ?? P { n: 1 };",
            "this one can't",
        ),
    ] {
        let said = refused(main);
        assert!(
            said.contains("T010") && said.contains(wanted),
            "{main} {said}"
        );
    }
}
