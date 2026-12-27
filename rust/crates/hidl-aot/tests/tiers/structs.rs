//! Functions of a struct, which get it behind their other values.
use super::*;

const SHAPES: &str = r#"
enum Mood { Calm, Angry }
struct Rect {
    x: float = 0,
    width: float,
    height: float = width,

    func area(): float => width * height;
    func grown(by: float = 1): Rect => this with { width: width + by, height: this.height + by };
    func holds(at: float): bool { return at >= x && at < x + width; }
    func twice(): float => area() * 2;
    func fact(n: int): int => n <= 1 ? 1 : n * fact(n - 1);
}
struct Circle { r: float, func area(): float => 3.0 * r * r; }
struct Pair<A> { first: A, second: A, func swap(): Pair<A> { return { first: second, second: first }; } }
struct Inner { n: int = 1, func plus(k: int): int => n + k; }
struct Outer {
    inner: Inner,
    names: list<text> = [],
    mood: Mood = Mood.Calm,

    func deep(): int => inner.plus(5) + this.inner.n;
    func each(): list<int> => [1, 2].map(k => k * inner.n);
    func show(): text => $"{names} {inner.n} {mood == Mood.Calm}";
    func same(other: Outer): bool => other.inner.n == inner.n;
    thread func heavy(k: int): int => inner.n * k;
}
func areas(n: int): float {
    var sum = 0.0;
    var one = Rect { width: 2 };
    for i in 0..n { sum += one.area() + one.twice(); if one.holds(i as float) { one = one.grown(by: 0.5); } }
    sum
}
func any(n: int): float {
    let shapes: list<dynamic> = [Rect { width: 2, height: 3 }, Circle { r: 1 }, Rect { width: 4 }.grown()];
    var sum = 0.0;
    for i in 0..n { for shape in shapes { sum += shape.area() as float; } }
    sum
}
func fact(n: int): int => Rect { width: 1 }.fact(n);
func outer(n: int): text {
    let one = Outer { inner: Inner { n: n }, names: ["a"] };
    let same = one.same(one with { inner: Inner { } });
    $"{one.deep()} {one.each()} {one.show()} {same}"
}
func swapped(a: int, b: int): int { let pair: Pair<int> = { first: a, second: b }; pair.swap().first }
func apply(f: dynamic, x: int): int => f(x);
func taken(n: int): int { let plus = Inner { n: n }.plus; apply(plus, 10) + plus(1) }
func maybe(n: int): int { let one: Inner? = n > 0 ? Inner { n: n } : null; one?.plus(1) ?? -1 }
func wrong(n: int): int { let one: dynamic = [Inner { }, Circle { r: 1 }, 5, null][n]; one.plus(1) }
"#;

#[test]
fn functions_of_structs_agree() {
    let t = Tiers::in_profiles(|profile| lists::checked(SHAPES, profile));
    let said = t.check(&[
        ("areas", vec![int(1)]),
        ("areas", vec![int(60)]),
        ("any", vec![int(20)]),
        ("fact", vec![int(6)]),
        ("outer", vec![int(1)]),
        ("outer", vec![int(4)]),
        ("swapped", vec![int(1), int(2)]),
        ("taken", vec![int(7)]),
        ("maybe", vec![int(0)]),
        ("maybe", vec![int(3)]),
        ("wrong", vec![int(0)]),
        ("wrong", vec![int(1)]),
        ("wrong", vec![int(2)]),
        ("wrong", vec![int(3)]),
    ]);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    for (at, wanted) in [(0, 12.0f64), (2, 680.0)] {
        assert!(
            texts[at].contains(&format!("{:016x}", wanted.to_bits())),
            "{at} {}",
            texts[at]
        );
    }
    for (at, wanted) in [
        (3, "720"),
        (4, "7 [1, 2] ["),
        (5, "4 true false"),
        (6, "Int(2)"),
        (7, "Int(25)"),
        (8, "-1"),
        (9, "Int(4)"),
        (10, "Int(2)"),
    ] {
        assert!(texts[at].contains(wanted), "{at} {}", texts[at]);
    }
    for wrong in &texts[11..] {
        assert!(wrong.contains("Err("), "{wrong}");
    }
}

#[test]
fn code_with_functions_of_structs_is_native() {
    let t = Tiers::of(lists::checked(SHAPES, Profile::Release));
    for name in ["areas", "any", "fact", "maybe"] {
        let id = t.program.lookup(PATH, name).unwrap();
        assert_eq!(t.jit.unsupported(id), None, "{name}");
    }
}

const BOUNDS: &str = r#"
struct Tune { name: text, rate: f32 in 0 to 0.5 = 0.25, lives: int in 1 to 3 = 2 }
func rate(of: f32): f32 => Tune { name: "a", rate: of }.rate;
func lives(of: int): int => Tune { name: "a", lives: of }.lives;
func taken(raw: dynamic): Tune => raw;
func whole(): text => taken({ name: "b", rate: 0.5 as f32 }).name;
func nameless(): text => taken({ rate: 0.5 as f32 }).name;
"#;

#[test]
fn what_does_not_fit_in_a_struct_is_told_by_its_name() {
    let t = Tiers::new(BOUNDS);
    let said = t.check(&[
        ("rate", vec![f32(0.5)]),
        ("lives", vec![int(3)]),
        ("whole", vec![]),
        ("rate", vec![f32(0.75)]),
        ("rate", vec![f32(-0.25)]),
        ("lives", vec![int(0)]),
        ("lives", vec![int(4)]),
        ("nameless", vec![]),
    ]);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    for fits in &texts[..3] {
        assert!(fits.contains("Ok("), "{fits}");
    }
    let rate = |of: &str| format!("'rate' goes from 0 to 0.5, and {of} is outside of that.");
    let lives = |of: i32| format!("'lives' goes from 1 to 3, and {of} is outside of that.");
    let name = "'name' is missing, and Tune has no value for it to start with.".to_owned();
    for (wrong, why) in texts[3..].iter().zip([rate("0.75"), rate("-0.25"), lives(0), lives(4), name]) {
        assert!(wrong.contains(&why), "{wrong} {why}");
    }
}
