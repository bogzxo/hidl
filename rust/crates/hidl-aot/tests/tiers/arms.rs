//! Several values in front of one arrow, and pairs that a `for` takes apart.
use super::*;

const ARMS: &str = r#"
enum Mood { calm, happy, angry, tired }
union Shape { round(r: float), square(side: float), none }
var asked: int = 0;

func next(n: int): int { asked += 1; n }
func pace(mood: Mood): int { match mood { calm, tired => 1, happy => 2, angry => 3 } }
func bonus(mood: Mood, rich: bool): int {
    match mood { calm, happy when rich => 10, happy, angry => 5, _ => 0 }
}
func area(shape: Shape): float { match shape { round(_), square(_) => 1.5, none => 0.0 } }
func kind_of(text: dynamic): text { match text { "+", "-" => "sum", "*", "/" => "product", 1, 2, 3 => "number", _ => "none" } }
func moods(): list<int> { [pace(Mood.calm), pace(Mood.happy), pace(Mood.angry), pace(Mood.tired)] }
func bonuses(): list<int> {
    [bonus(Mood.calm, true), bonus(Mood.calm, false), bonus(Mood.happy, true), bonus(Mood.happy, false), bonus(Mood.angry, true)]
}
func areas(): list<bool> { [area(Shape.round(2.0)) == 1.5, area(Shape.square(1.0)) == 1.5, area(Shape.none) == 0.0] }
func signs(): list<bool> { [kind_of("-") == "sum", kind_of("/") == "product", kind_of(3) == "number", kind_of("x") == "none"] }
func once(): list<int> { let got = match next(3) { 1, 2 => 0, 3, 4 => 7, _ => 9 }; [got, asked] }

func pairs(): list<dynamic> {
    let all: list<(text, int)> = [("a", 1), ("b", 2)];
    var names = "";
    var sum = 0;
    for name, count in all { sum += count.y * 100; }
    for (name, count) in all { names = names + name; sum += count; }
    for i, (name, count) in all { sum += i * 10; }
    [names == "ab", sum]
}
func loose(): list<dynamic> {
    let all: dynamic = [(1, 2, 3), (4, 5, 6)];
    var sum = 0;
    for (a, b, c) in all { if a == 1 { continue; } sum += a * 100 + b * 10 + c; }
    let named: map<text, (int, int)> = { "x": (1, 2) };
    var keys = "";
    for key, (low, high) in named { keys = keys + key; sum += low + high; }
    [sum, keys == "x"]
}
"#;

#[test]
fn an_arm_takes_several_values_and_a_loop_takes_pairs_apart() {
    let wanted = [
        ("moods", "1 2 3 1"),
        ("bonuses", "10 0 10 5 5"),
        ("areas", "true true true"),
        ("signs", "true true true true"),
        ("once", "7 1"),
        ("pairs", "true 313"),
        ("loose", "459 true"),
    ];
    let t = Tiers::in_profiles(|profile| lists::checked(ARMS, profile));
    let said = t.check(&wanted.map(|(name, _)| (name, vec![])));
    for ((name, wanted), (result, _)) in wanted.iter().zip(&said) {
        let result = result.as_ref().unwrap();
        let items = wanted.split(' ').map(|item| match item {
            "true" => "\"Bool(true)\"".to_owned(),
            number => format!("\"Int({number})\""),
        });
        assert_eq!(
            *result,
            format!("[{}]", items.collect::<Vec<_>>().join(", ")),
            "{name}"
        );
    }
}
