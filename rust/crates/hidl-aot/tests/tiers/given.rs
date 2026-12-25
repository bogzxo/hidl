//! Calls that leave out values, which the default values of the parameters stand in for.
use super::*;

const FIGHT: &str = r#"
var asked: int = 0;
func next(): int { asked += 1; asked }

func hurt(health: int, by: int = 10, armor: float = 0.5, twice: int = by * 2): int => health - (by as float * armor) as int - twice;
func first(health: int): int => hurt(health);
func second(health: int): int => hurt(health, 20) * 1000 + hurt(health, armor: 1, by: 4);
func holes(health: int): int => hurt(health, twice: 1) * 1000 + hurt(health, armor: 1.0);
func counted(n: int = next()): int => n;
func each_time(): int => counted() * 100 + counted(7) * 10 + counted();
func label(name: text = "nobody", at: vec2 = (1, 2), all: list<int> = [1, 2], other: text? = null): text => $"{name} {at.x + at.y} {all.length} {other ?? "none"}";
func labels(): text { let one = label(); $"{one}|{label("a", all: [3])}|{label(other: "b")}" }
func deep(n: int, step: int = 1): int => if n <= 0 { 0 } else { step + deep(n - step) };
func many(rounds: int): int { var sum = 0; for i in 0..rounds { sum = (sum + hurt(i) + deep(i % 4)) % 100003; } sum }

open class Fighter(power: int) { public:
    var armor: int = 3;
    let strength: int = power;
    open func hit(by: int = strength, extra: int = armor + 1): int { armor += 1; by * 10 + extra }
    func cry(what: text = "ow", times: int = armor): text => $"{what}{times}";
    func twice(): int => hit() + this.hit(1);
    func own(by: int = power * 2): int => by;
    func apart(): int => hit(extra: 0);
}
abstract class Beast { public: abstract func bite(by: int = 5, deep: int = by + size()): int; func size(): int => 2; }
class Wolf: Beast { public: override func bite(by: int, deep: int): int => by * 100 + deep; }
open class Guard: Fighter(2) { public:
    var worn: int = 40;
    override func hit(by: int, extra: int): int => base.hit(by + worn, extra);
}
class Boss: Guard { public: override func hit(by: int, extra: int): int => base.hit(by) + extra; }
extend Fighter { func rest(hours: int = 8, more: int = hours * this.armor): int => hours + more; }

func fighter(): int { let one = Fighter(6); one.hit(1) * 10000 + one.hit(2, 3) * 100 + one.twice() }
func boss(): text {
    let boss: Fighter = Boss();
    $"{boss.hit()} {boss.hit(1)} {boss.hit(1, 2)} {boss.hit(extra: 1)} {boss.apart()} {boss.own()}"
}
func resting(): int { let one = Fighter(6); one.rest() * 100 + one.rest(1) + one.rest(more: 3) * 10000 }
func cries(): text { let one = Fighter(1); let any: dynamic = one; $"{one.cry()} {any.cry("a")} {one.cry(times: 9)} {any.cry()}" }
func wolf(): int { let one: Beast = Wolf(); one.bite() * 10000 + one.bite(1) + one.bite(deep: 0) }
func fights(rounds: int): int {
    let wolf: Beast = Wolf();
    let one = Fighter(1);
    var sum = 0;
    for i in 0..rounds { sum = (sum * 3 + wolf.bite() + wolf.bite(i) + one.hit(i) + one.hit(i, extra: 4)) % 100003; }
    sum
}
func values(): int {
    let any: dynamic = hurt;
    let inside = 5;
    func near(n: int = inside, more: int = inside + n): int => n * 10 + more;
    any(100) * 10000 + near(1) * 100 + near(more: 3) * 100 + near(2, 3)
}
func pairs(): int { let all = [10, 20].map(hurt); all[0] as int + all[1] as int }
func too_few(): int { let any: dynamic = hurt; any() }
func too_many(): int { let any: dynamic = hurt; any(1, 2, 3.0, 4, 5) }
"#;

#[test]
fn values_that_a_call_leaves_out_are_worked_out_everywhere() {
    let t = Tiers::in_profiles(|profile| lists::checked(FIGHT, profile));
    let calls = [
        ("first", vec![int(100)], "Int(75)"),
        // 100 - 10 - 40 and 100 - 4 - 8.
        ("second", vec![int(100)], "Int(50088)"),
        ("holes", vec![int(100)], "Int(94070)"),
        ("each_time", vec![], "Int(172)"),
        ("labels", vec![], "nobody 3 2 none|a 3 1 none|nobody 3 2 b"),
        ("deep", vec![int(4)], "Int(4)"),
        ("many", vec![int(300)], "Int(37800)"),
        // 1 and 4, then 2 and 3, then 6 and 6 with 1 and 7.
        ("fighter", vec![], "Int(142383)"),
        ("boss", vec![], "428 420 418 428 428 4"),
        ("resting", vec![], "Int(113204)"),
        ("cries", vec![], "ow3 a3 ow9 ow3"),
        ("wolf", vec![], "Int(5070603)"),
        ("fights", vec![int(50)], "Int(17323)"),
        ("values", vec![], "Int(756923)"),
        ("too_few", vec![], "Err"),
        ("too_many", vec![], "Err"),
    ];
    let given: Vec<_> = calls
        .iter()
        .map(|(name, args, _)| (*name, args.clone()))
        .collect();
    let said = t.check(&given);
    for ((name, _, wanted), said) in calls.iter().zip(&said) {
        let said = format!("{said:?}");
        assert!(said.contains(wanted), "{name} {wanted} {said}");
    }
}

/// A call that leaves values out is compiled as any other, and nothing is made for it.
#[test]
fn a_call_that_leaves_values_out_costs_no_object() {
    let source = "class Foe { public: var health: int = 0; func hurt(by: int = 3, armor: int = 1): int { health += by - armor; health % 7 } }
open class Near { public: var size: int = 2; open func far(by: int = 3, more: int = 1): int => by + size * more; }
class Far: Near { public: override func far(by: int, more: int): int => by - size * more; }
func main(rounds: int): int {
    let foe = Foe(); let near: Near = Far(); var sum = 0;
    for i in 0..rounds { sum += foe.hurt() + foe.hurt(i) + foe.hurt(armor: 2) + near.far(more: 4) + near.far(i); }
    sum
}";
    for profile in [Profile::Release, Profile::Dev] {
        let t = Tiers::of(lists::checked(source, profile));
        let id = t.program.lookup(PATH, "main").unwrap();
        assert_eq!(t.jit.unsupported(id), None);
        for (short, _) in t
            .program
            .mir()
            .twins
            .iter()
            .filter(|(_, of)| t.program.mir().functions[**of].name == "hurt")
        {
            assert_eq!(t.jit.unsupported(*short), None);
        }
        let mut vm = t.vm();
        assert!(t.jit.install(&mut vm));
        let objects = |vm: &mut Vm, rounds| {
            vm.call(id, &[Value::Int(rounds)]).unwrap();
            vm.heap().used_bytes()
        };
        let few = objects(&mut vm, 1);
        let many = objects(&mut vm, 1000);
        assert!(many <= few * 2, "{few} and {many} bytes");
    }
}
