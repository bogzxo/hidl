//! Members of a class itself.
use super::*;

const HEROES: &str = r#"
open class Hero(name: text) { public:
    static let most: int = 3;
    static var made: int = 0;
    static let speeds: list<float> = [1.5, 2.5];
    static let first: Hero = Hero("first");
    let number: int = take();
    var hp: int = most * 10;

    static func take(): int { made += 1; return made; }
    static func make(name: text): Hero => Hero(name);
    static func same<T>(value: T): T => value;
    static func more(n: int, by: int = most): int => n + by;
    func fast(): float => speeds[1] + Hero.speeds[0];
    func say(): text => $"{name} {number} {hp}";
}
class Boss: Hero("Boss") {
public:
    static let most: int = 9;
    func all(): int => most * 10 + Hero.most;
}
func made(): list<dynamic> {
    let ann = Hero.make("Ann");
    let boss = Boss();
    [ann.say(), boss.say(), boss.all(), Hero.first.say(), Hero.made, ann.fast()]
}
func more(): list<int> => [Hero.more(1), Hero.more(1, 2), Hero.more(by: 5, n: 1), Hero.same(7)];
func values(): list<int> {
    let make = Hero.more;
    Hero.made = 20;
    Hero.made += 2;
    [make(1, 1), Hero.made, Hero.take(), Boss.most]
}
func summed(n: int): int {
    var sum = 0;
    for i in 0..n { sum += Hero.more(i) + Hero.most; }
    sum
}
"#;

#[test]
fn what_belongs_to_a_class_is_the_same_everywhere() {
    let t = Tiers::in_profiles(|profile| lists::checked(HEROES, profile));
    let calls = [
        ("made", vec![]),
        ("more", vec![]),
        ("values", vec![]),
        ("summed", vec![int(100)]),
    ];
    let said = t.check(&calls);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    for (at, wanted) in [
        (0, "Ann 2 30"),
        (0, "Boss 3 30"),
        (0, "Int(93)"),
        (0, "first 1 30"),
        (
            1,
            "[\\\"Int(4)\\\", \\\"Int(3)\\\", \\\"Int(6)\\\", \\\"Int(7)\\\"]",
        ),
        (
            2,
            "[\\\"Int(2)\\\", \\\"Int(22)\\\", \\\"Int(23)\\\", \\\"Int(9)\\\"]",
        ),
        (3, "Int(5550)"),
    ] {
        assert!(texts[at].contains(wanted), "{at} {wanted} {}", texts[at]);
    }
}
