//! `velocity.x += 1`: one part of a vector or a tuple in every place that keeps one.
use super::*;
use hidl_compiler::{compile_report, types::TypingMode};

const PARTS: &str = r#"
struct Spot { x: int, y: int }
class Ball(start: vec2) {
    public:
    var at: vec2 = start;
    var turn: vec3 = vec3(1, 2, 3);
    var cell: (int, int) = (4, 5);
    var any: dynamic = start;
    func push(): vec2 { at.x += 2; this.at.y = 9; at }
}
class Count { public: var x: float = 1.0; var calls: int = 0; }
var top: vec3 = vec3(1, 2, 3);
var asked: int = 0;

func next(): int { asked += 1; 0 }
func locals(): list<dynamic> {
    var a: vec2 = vec2(1, 2);
    a.x = 5;
    a.y *= 3.5;
    var b: vec4 = vec4(1, 2, 3, 4);
    b.w -= 1;
    b.r = 0.5;
    var c = (1, 2);
    c.y += 4;
    [a, b, c.x, c.y]
}
func globals(): vec3 { top.z = 1; top.x += top.y; top }
func fields(): list<dynamic> {
    let ball = Ball(vec2(1, 2));
    let pushed = ball.push();
    ball.at.x /= 4;
    ball.turn.y = -1;
    ball.cell.x *= 10;
    [pushed, ball.at, ball.turn, ball.cell.x, ball.cell.y]
}
func items(): list<dynamic> {
    let spots: list<vec2> = [vec2(1, 2), vec2(3, 4)];
    spots[next()].x += 10;
    spots[^1].y = 0;
    let named: map<text, vec2> = { "a": vec2(1, 1) };
    named["a"].y -= 3;
    let balls = [Ball(vec2(0, 0))];
    balls[next()].at.y = 7;
    [spots[0], spots[1], named["a"], balls[0].at, asked]
}
func unknown(): list<dynamic> {
    let ball: dynamic = Ball(vec2(1, 2));
    ball.any.x += 3;
    ball.at.x = 8;
    ball.any.y = 0.5;
    var pair: dynamic = (1, "b");
    pair.x = 3;
    var count: dynamic = Count();
    count.x += 1;
    let given: dynamic = new { at: vec3(1, 2, 3), inside: new { x: 1 } };
    given.at.z *= 2;
    given.inside.x = 6;
    [ball.any, ball.at, pair.x, pair.y, count.x, given.at, given.inside.x]
}
func captured(): vec2 {
    var a: vec2 = vec2(1, 2);
    let more = () => { a.x += 1; };
    more();
    more();
    a
}
func looped(n: int): vec2 {
    var a: vec2 = vec2(0, 0);
    for i in 0..n { a.x += 0.5; if a.x > 2 { a.y -= 1; } }
    a
}
func none(): dynamic { var a: dynamic = null; a.x = 1; a }
func number(): dynamic { var a: dynamic = 4; a.x += 1; a }
func third(): dynamic { var a: dynamic = vec2(1, 2); a.z = 1; a }
"#;

#[test]
fn one_part_of_a_vector_changes_and_the_others_stay() {
    let t = Tiers::in_profiles(|profile| lists::checked(PARTS, profile));
    let said = t.check(&[
        ("locals", vec![]),
        ("globals", vec![]),
        ("fields", vec![]),
        ("items", vec![]),
        ("unknown", vec![]),
        ("captured", vec![]),
        ("looped", vec![int(7)]),
        ("none", vec![]),
        ("number", vec![]),
        ("third", vec![]),
    ]);
    let vector = |lanes: &[f32]| {
        format!(
            "vec {:08x?}",
            lanes.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        )
    };
    let wanted = [
        vec![
            vector(&[5.0, 7.0]),
            vector(&[0.5, 2.0, 3.0, 3.0]),
            "Int(1)".into(),
            "Int(6)".into(),
        ],
        vec![vector(&[3.0, 2.0, 1.0])],
        vec![
            vector(&[3.0, 9.0]),
            vector(&[0.75, 9.0]),
            vector(&[1.0, -1.0, 3.0]),
            "Int(40)".into(),
            "Int(5)".into(),
        ],
        vec![
            vector(&[11.0, 2.0]),
            vector(&[3.0, 0.0]),
            vector(&[1.0, -2.0]),
            vector(&[0.0, 7.0]),
            "Int(2)".into(),
        ],
        vec![
            vector(&[4.0, 0.5]),
            vector(&[8.0, 2.0]),
            "Int(3)".into(),
            vector(&[1.0, 2.0, 6.0]),
            "Int(6)".into(),
        ],
        vec![vector(&[3.0, 2.0])],
        vec![vector(&[3.5, -3.0])],
    ];
    for ((result, _), wanted) in said.iter().zip(&wanted) {
        let result = result.as_ref().unwrap();
        let mut at = 0;
        for one in wanted {
            let found = result[at..].find(one.as_str());
            at += found.unwrap_or_else(|| panic!("{one} in {result}")) + one.len();
        }
    }
    for (result, _) in &said[wanted.len()..] {
        assert!(result.is_err(), "{result:?}");
    }
}

/// In a file that doesn't check its types, where only the running program knows what is in a list.
#[test]
fn a_place_counted_from_the_end_of_a_list_that_says_nothing() {
    const LOOSE: &str = r#"
class Enemy { public: var x: int = 1; var at: vec2 = vec2(1, 2); }
func enemies() {
    let all = [Enemy(), Enemy()];
    all[^1].x = 5;
    all[^2].x += 1;
    all[^1].at.y = 7;
    return [all[0].x, all[1].x, all[1].at];
}
func plain() {
    let all = [1, 2, 3];
    all[^1] = 9;
    all[^3] += 4;
    return all;
}
func places() {
    let all = [vec2(1, 2), vec2(3, 4)];
    all[^1].x = 8;
    return all;
}
func outside() { let all = [1]; all[^2] = 3; return all; }
"#;
    let t = Tiers::in_profiles(|profile| {
        let sources = [Module {
            path: PATH,
            source: LOOSE,
        }];
        let output = compile_report(&sources, profile, TypingMode::Loose);
        assert!(output.program.is_some(), "{:?}", output.diagnostics);
        output.program.unwrap()
    });
    let said = t.check(&[
        ("enemies", vec![]),
        ("plain", vec![]),
        ("places", vec![]),
        ("outside", vec![]),
    ]);
    let results: Vec<_> = said.iter().map(|(result, _)| result.as_ref()).collect();
    let bits = |x: f32| format!("{:08x}", x.to_bits());
    let wanted = [
        vec!["Int(2)".into(), "Int(5)".into(), bits(1.0), bits(7.0)],
        vec!["Int(5)".into(), "Int(2)".into(), "Int(9)".into()],
        vec![bits(1.0), bits(2.0), bits(8.0), bits(4.0)],
    ];
    for (result, wanted) in results.iter().zip(&wanted) {
        let result = result.unwrap();
        let mut at = 0;
        for one in wanted {
            let found = result[at..].find(one.as_str());
            at += found.unwrap_or_else(|| panic!("{one} in {result}")) + one.len();
        }
    }
    assert!(results[3].is_err(), "{:?}", results[3]);
}

/// `hp += hurt();`, where the call changes `hp`: what is added to is the value from before it, wherever that is kept.
#[test]
fn what_is_added_to_is_read_before_the_call() {
    const CALLS: &str = r#"
class Body {
    public:
    var hp: int = 10;
    var any: dynamic = 10;
    event died(by: int);
    func hurt(): int { hp = 4; any = 4; 1 }
    func own(): int { hp += hurt(); hp }
    func loose(): dynamic { any -= hurt(); any }
}
var top: int = 10;
func hurt(): int { top = 4; 1 }
func global(): int { top = 10; top += hurt(); top }
func own(): int => Body().own();
func loose(): dynamic => Body().loose();
func outside(): dynamic { let body: dynamic = Body(); body.hp += body.hurt(); body.hp }
func taken(): dynamic { let body: dynamic = Body(); body.hp -= body.hurt(); body.hp }
func times(): dynamic { let body: dynamic = Body(); body.hp *= body.hurt(); body.hp }
func object(): dynamic {
    let one: dynamic = new { hp: 10 };
    let change = () => { one.hp = 4; 1 };
    one.hp += change();
    one.hp
}
func heard(): dynamic {
    var sum = 0;
    let body: dynamic = Body();
    body.died += by => { sum += by; };
    body.died(3);
    sum
}
"#;
    let t = Tiers::in_profiles(|profile| lists::checked(CALLS, profile));
    let calls = ["global", "own", "loose", "outside", "taken", "times", "object", "heard"];
    let said = t.check(&calls.map(|name| (name, vec![])));
    for ((name, (result, _)), wanted) in calls.iter().zip(&said).zip([11, 11, 9, 11, 9, 10, 11, 3]) {
        let result = result.as_ref().unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(result.contains(&format!("Int({wanted})")), "{name}: {result}");
    }
}

/// `velocity.y = jump();`, where the call changes the other part.
#[test]
fn what_the_new_value_changes_in_the_other_parts_stays() {
    const CALLS: &str = r#"
class Body {
    public:
    var speed: vec2 = vec2(5, 5);
    var any: dynamic = vec2(5, 5);
    var pair: (int, int) = (5, 5);
    var both: (vec2, int) = (vec2(5, 5), 5);
    func jump(): float { speed.x = 0; any = vec2(0, 5); pair.x = 0; both.x.x = 0; 9.0 }
    func whole(): int { jump(); 9 }
    func typed(): vec2 { speed.y = jump(); speed }
    func added(): vec2 { speed.y += jump(); speed }
    func untyped(): dynamic { any.y = jump(); any }
    func tuple(): dynamic { pair.y = whole(); pair }
    func inside(): dynamic { both.x.y = jump(); both }
    func inside_this(): dynamic { this.both.x.y = jump(); both }
    func inside_added(): dynamic { this.both.x.y += jump(); both }
    func untyped_added(): dynamic { any.y += jump(); any }
}
func typed(): vec2 => Body().typed();
func added(): vec2 => Body().added();
func untyped(): dynamic => Body().untyped();
func tuple(): dynamic => Body().tuple();
func inside(): dynamic => Body().inside();
func inside_this(): dynamic => Body().inside_this();
func inside_added(): dynamic => Body().inside_added();
func untyped_added(): dynamic => Body().untyped_added();
func swizzled(): dynamic { var a: dynamic = vec4(1, 2, 3, 4); a.xy = 1; a }
"#;
    let t = Tiers::in_profiles(|profile| lists::checked(CALLS, profile));
    let said = t.check(&[
        ("typed", vec![]),
        ("untyped", vec![]),
        ("tuple", vec![]),
        ("inside", vec![]),
        ("added", vec![]),
        ("inside_this", vec![]),
        ("inside_added", vec![]),
        ("untyped_added", vec![]),
        ("swizzled", vec![]),
    ]);
    let bits = |x: f32| format!("{:08x}", x.to_bits());
    let wanted = [
        vec![bits(0.0), bits(9.0)],
        vec![bits(0.0), bits(9.0)],
        vec!["Int(0)".into(), "Int(9)".into()],
        vec![bits(0.0), bits(9.0)],
        // The part itself is read before the call, and the others after it.
        vec![bits(0.0), bits(14.0)],
        vec![bits(0.0), bits(9.0)],
        vec![bits(0.0), bits(14.0)],
        vec![bits(0.0), bits(14.0)],
    ];
    for ((result, _), wanted) in said.iter().zip(&wanted) {
        let result = result.as_ref().unwrap();
        let mut at = 0;
        for one in wanted {
            let found = result[at..].find(one.as_str());
            at += found.unwrap_or_else(|| panic!("{one} in {result}")) + one.len();
        }
    }
    assert!(said[8].0.is_err(), "{:?}", said[8].0);
}

/// The same for a tuple in a list. What stands in front is worked out once.
#[test]
#[ignore = "row 163 of TEST.md, what the call changes in the tuple is lost. For the eleventh"]
fn what_the_new_value_changes_in_an_item_stays() {
    const ITEM: &str = r#"
var turns: int = 0;
var pairs: list<(vec2, int)> = [(vec2(1, 1), 1), (vec2(5, 5), 5)];
func next(): int { turns += 1; 1 }
func change(): float { pairs[1].x.x = 0; pairs[1].y = 7; 9.0 }
func item(): dynamic { turns = 0; pairs[next()].x.y = change(); (pairs[1].x.x, pairs[1].x.y, pairs[1].y, turns) }
"#;
    let t = Tiers::in_profiles(|profile| lists::checked(ITEM, profile));
    let said = t.check(&[("item", vec![])]);
    let bits = |x: f32| format!("f32 {:08x}", x.to_bits());
    let wanted = [bits(0.0), bits(9.0), "Int(7)".into(), "Int(1)".into()];
    assert_eq!(said[0].0.as_deref(), Ok(&*format!("{wanted:?}")));
}
