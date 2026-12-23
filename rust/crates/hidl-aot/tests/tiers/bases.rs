//! Objects of a class in the place of one it builds on. Compiled code finds the slots of both in the same places,
//! and which function a call reaches depends on the object.
use super::*;

const FARM: &str = r#"
open class Animal(name: text, legs: int = 4) {
    var x: f32 = 1.0;
    var steps: int = 0;
    var next: Animal = null;
    event moved(by: int);
    func count(): int => steps + legs;
    open func speed(): int => 1;
    open func walk(by: int): int { steps += by * speed(); moved(by); steps }
    func title(): text => $"{name}{legs}";
}
class Dog(name: text): Animal(name) {
    var steps_of_its_own: int = steps + 7;
    var y: f32 = 2.0;
    override func speed(): int => 3;
    override func walk(by: int): int { y += 1.0; base.walk(by + 1) + steps_of_its_own }
}
open class Bird(name: text): Animal(name, legs: 2) {
    var y: int = 5;
    override func speed(): int { y += 1; y }
}
class Parrot: Bird("polly") { override func speed(): int => base.speed() * 10; }
class Snake: Animal("snake", legs: 0) { }

func farm(): list<Animal> => [Animal("thing"), Dog("rex"), Bird("tit"), Parrot(), Snake()];

func walk(rounds: int): int {
    let all = farm();
    var sum = 0;
    for i in 0..rounds {
        for animal in all { sum = (sum * 7 + animal.walk(i) + animal.speed() + animal.count()) % 100003; }
    }
    sum
}
// The same slot is written through one type and read through the other.
func both(n: int): float {
    let dog = Dog("rex");
    let animal: Animal = dog;
    var sum = 0.0;
    for i in 0..n {
        dog.x = dog.x + 1.5;
        let seen = animal.x;
        animal.x = seen * 0.5;
        dog.steps = dog.steps + 1;
        animal.steps += 2;
        sum += dog.x as float + dog.steps as float + animal.steps as float;
    }
    sum
}
func linked(n: int): int {
    let all = farm();
    for i in 1..all.length { all[i].next = all[i - 1]; }
    var sum = 0;
    for i in 0..n {
        var at: Animal = all[all.length - 1];
        while at != null { at.steps += 1; sum += at.steps; at = at.next; }
    }
    sum
}
func heard(): int {
    var sum = 0;
    let dog = Dog("rex");
    dog.moved += by => { sum += by; };
    let animal: Animal = dog;
    animal.moved += by => { sum += by * 100; };
    dog.walk(4);
    sum
}
func titles(): text {
    var all = "";
    for animal in farm() { all = $"{all} {animal.title()}"; }
    all
}
func back(which: int): f32 {
    let animal = farm()[which];
    let dog = animal as Dog;
    dog.y
}
func only(dog: Dog): int => dog.steps_of_its_own;
func given(which: int): int {
    let all: dynamic = farm();
    only(all[which])
}
"#;

#[test]
fn an_object_in_the_place_of_one_of_its_base_class_agrees() {
    let t = Tiers::in_profiles(|profile| lists::checked(FARM, profile));
    let calls = [
        ("walk", vec![int(1)]),
        ("walk", vec![int(40)]),
        ("both", vec![int(50)]),
        ("linked", vec![int(20)]),
        ("heard", vec![]),
        ("titles", vec![]),
        ("back", vec![int(1)]),
        ("back", vec![int(3)]),
        ("back", vec![int(0)]),
        ("given", vec![int(1)]),
        ("given", vec![int(2)]),
    ];
    let said = t.check(&calls);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    assert!(texts[4].contains("505"), "{}", texts[4]);
    assert!(texts[5].contains("thing4 rex4 tit2 polly2 snake0"), "{}", texts[5]);
    for wrong in [7, 8, 10] {
        assert!(texts[wrong].contains("Object { wanted: \\\"Dog"), "{}", texts[wrong]);
    }
}

#[test]
fn code_with_base_classes_is_native() {
    let t = Tiers::of(lists::checked(FARM, Profile::Release));
    let program = &t.program;
    for name in ["walk", "both", "linked"] {
        let id = program.lookup(PATH, name).unwrap();
        assert_eq!(t.jit.unsupported(id), None, "{name}");
    }
}

#[test]
fn a_field_can_ask_a_function_and_one_without_a_value_is_a_fault() {
    let t = Tiers::in_profiles(|profile| {
        lists::checked(
            r#"
class Early { let seen: int = count(1); var legs: int = 2; var near: f32 = 0.5; var all: list<int> = [4]; var name: text = "a";
    func count(which: int): int => match which { 1 => 7, 2 => legs, 3 => (near * 2.0) as int, 4 => all[0], _ => name.length };
}
class Late(which: int) { let seen: int = count(); var legs: int = 9; var near: f32 = 0.5; var all: list<int> = [4]; var name: text = "a";
    func count(): int => match which { 1 => 7, 2 => legs, 3 => (near * 2.0) as int, 4 => all[0], _ => name.length };
}
open class Below { let seen: int = count(); open func count(): int => 1; }
class Above: Below { var legs: int = 2; override func count(): int => legs; }
func early(): int { let one = Early(); one.seen * 10 + one.count(2) + one.count(3) + one.count(4) }
func late(which: int): int => Late(which).seen;
func above(): int { let one = Above(); one.seen * 10 + one.count() }
"#,
            profile,
        )
    });
    let late = |which| ("late", vec![int(which)]);
    let said = t.check(&[("early", vec![]), ("above", vec![]), late(1), late(2), late(3), late(4), late(5)]);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    assert!(texts[0].contains("77") && texts[1].contains("12") && texts[2].contains('7'), "{texts:?}");
    for wrong in &texts[3..] {
        assert!(wrong.contains("Err((\"Boundary {"), "{wrong}");
    }
}

#[test]
fn is_asks_what_an_object_is() {
    let t = Tiers::in_profiles(|profile| {
        lists::checked(
            r#"
open class Animal(name: text) { public: var next: Animal? = null; func title(): text => name; }
open class Dog(name: text): Animal(name) { public: var bones: int = 2; }
class Puppy: Dog("pup") { }
class Cat: Animal("cat") { public: var lives: int = 9; }
class Empty { }
class Bone { public: var bones: int = 40; }
func zoo(): list<Animal> => [Animal("thing"), Dog("rex"), Puppy(), Cat()];
func score(animal: Animal): int {
    if animal is Dog && animal.bones > 1 { return animal.bones * 10; }
    if !(animal is Cat) { return 1; }
    let lives = () => animal.lives;
    animal.lives + lives()
}
func all(rounds: int): int {
    var sum = 0;
    for i in 0..rounds {
        for animal in zoo() {
            if animal is Dog { animal.bones += i; sum += animal.bones; } else { sum += 1; }
            sum += score(animal);
        }
    }
    sum
}
func kinds(which: int): text {
    let any: dynamic = [1, "a", null, Bone(), Empty(), Puppy(), new { bones: 3 }][which];
    $"{any is Dog} {any is Bone} {any is Empty}"
}
func last(): bool { let one = Animal("one"); one.next is Dog }
"#,
            profile,
        )
    });
    let mut calls = vec![("all", vec![int(1)]), ("all", vec![int(30)]), ("last", vec![])];
    calls.extend((0..7).map(|which| ("kinds", vec![int(which)])));
    let said = t.check(&calls);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    // 1 and 1, 2 and 20 for each dog, 1 and 18.
    assert!(texts[0].contains("Int(65)"), "{}", texts[0]);
    assert!(texts[2].contains("false"), "{}", texts[2]);
    for (which, is) in [(0, "false false false"), (2, "false false false"), (3, "false true false"), (4, "false false true"), (5, "true false false")] {
        assert!(texts[3 + which].contains(is), "{which} {}", texts[3 + which]);
    }
}
