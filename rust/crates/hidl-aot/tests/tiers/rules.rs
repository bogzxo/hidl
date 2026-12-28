//! Ranges of what is declared, `current: int in 0 to max`: when each is looked at, what is said about a value outside of it and
//! in which line, the same on every machine.
use super::apart::{machines, runs};
use super::change::wrong;
use super::*;
use hidl_compiler::types::TypingMode;

/// Each test counts the lines from here. Whatever is known before the program runs is told then, so `same` and `later` hide a
/// value.
const RULES: &str = r#"var log: text = "";
func next() { } func same(n: int): int => n; func later<T>(what: T): T => what;
func told(): text { core.text.trim(log) }
func note(what: text) { log += $"{what}; "; }
func failed(error: Error) { note($"{error.code} {error.line} {error.message}"); }

func local(by: int) {
    var speed: int in 0 to 10 = 3;
    speed += by;
    note($"{speed}");
}
func locals() {
    local(7);
    try { local(8); } catch (error) { failed(error); }
    var share: float in 0 to 1 = 1;
    var left: float in 0 to 0.3 = 0.3;
    for _ in 0..3 { left -= 0.1; }
    note($"{left < 0}");
    try { let wide: float in 0..share = share; note($"{wide}"); } catch (error) { failed(error); }
}

class Bar { public:
    var max: int in 1 to 30 = 6;
    var current: int in 0 to this.max = this.max;
    func hurt(by: int) { this.current -= by; }
    func safe(by: int) {
        this.current -= by;
        if this.current < 0 { this.current = 0; }
    }
    func both(max: int, current: int) { this.max = max; this.current = current; }
    func early(by: int): int {
        this.current -= by;
        if this.current < -5 { return 1; }
        this.current = 0;
        2
    }
}
func fields() {
    let bar = Bar();
    bar.hurt(4);
    bar.safe(9);
    note($"{bar.current}");
    try { bar.hurt(1); } catch (error) { failed(error); }
    note($"{bar.current}");
    bar.both(30, 30);
    try { bar.both(3, 4); } catch (error) { failed(error); }
    bar.both(3, 3);
    try { bar.max = 2; } catch (error) { failed(error); }
    note($"{bar.early(4)}");
    try { bar.early(9); } catch (error) { failed(error); }
}
func from_outside(bar: Bar, by: int) {
    bar.current += by;
    note("then");
}
func outside() {
    let bar = Bar();
    from_outside(bar, -1);
    try { from_outside(bar, 2); } catch (error) { failed(error); }
}
func each(by: int) {
    let bars = [Bar(), Bar(), Bar()];
    bars[1].current = 2;
    for bar in bars {
        bar.current -= by;
        note($"{bar.current}");
    }
}
func rounds() {
    each(2);
    try { each(3); } catch (error) { failed(error); }
}

struct Price { least: int in 0.. = 0, most: int in this.least to 100 = 100, now: int in least to most = most }
func structs() {
    note($"{Price {}.now} {Price { least: 5, now: 5 }.now}");
    try { Price { least: same(-1) } } catch (error) { failed(error); }
    let least = 60;
    try { note($"{Price { least: least, most: 50 }.now}"); } catch (error) { failed(error); }
    let price = Price { least: 5 };
    try { note($"{(price with { now: 4 }).now}"); } catch (error) { failed(error); }
}

func paid(count: int in 1 to 9, each: int in 1.. = 2): int in 0 to 20 => count * each;
func bought(count: int): int {
    let much =
        paid(count);
    much
}
func calls() {
    note($"{bought(3)}");
    try { bought(0); } catch (error) { failed(error); }
    try { note($"{paid(9, 3)}"); } catch (error) { failed(error); }
    let twice = (n: int in 0 to 5) => n * 2;
    note($"{twice(4)}");
    try { twice(6); } catch (error) { failed(error); }
}

class Shop { public:
    var items: list<text> = [];
    var chosen: int in 0 to this.items.length - 1 = 0;
    var wanted: int? in 0..this.items.length = null;
    func add(item: text) { this.items.push(item); }
    func take(): text? { this.items.pop() }
}
func lists() {
    let shop = Shop();
    shop.chosen = 0;
    try { shop.chosen = same(-1); } catch (error) { failed(error); }
    shop.chosen = 0;
    shop.add("rope");
    shop.add("lamp");
    shop.chosen = 1;
    shop.wanted = 1;
    shop.wanted = null;
    try { shop.take(); } catch (error) { failed(error); }
}

let most: int = 4;
var level: int in 1 to most = 1;
var top: int = 3;
var under: int in 0 to top = 3;
func climb(by: int) { level += by; note("up"); level += 1; }
func variables() {
    climb(2);
    try { climb(1); } catch (error) { failed(error); }
    level = 1;
    top = 5;
    under = 5;
    try { top = 4; } catch (error) { failed(error); }
}

open class Animal { public: var legs: int in 0 to 4 = 4; }
class Spider: Animal { public:
    var eyes: int in 1 to 8 = 8;
    func grow() { this.legs = same(8); }
}
func based(animal: Animal) { animal.legs = same(5); }
func bases() {
    let spider = Spider();
    try { spider.grow(); } catch (error) { failed(error); }
    spider.legs = 4;
    try { based(spider); } catch (error) { failed(error); }
    spider.legs = 4;
    try { spider.eyes = same(0); } catch (error) { failed(error); }
}

func measures() {
    var wait: duration in 0.5s to 2s = 1s;
    wait = 500ms;
    try { wait = later(2100ms); } catch (error) { failed(error); }
    var turn: angle in -90deg to 90deg = 0deg;
    turn -= 90deg;
    try { turn -= 1deg; } catch (error) { failed(error); }
    var hold: frames in 1fr.. = 1fr;
    try { hold = later(0fr); } catch (error) { failed(error); }
    var maybe: int? in 1 to 3 = null;
    maybe = 3;
    maybe = null;
    try { maybe = same(4); } catch (error) { failed(error); }
}

func same_name() {
    var bar = Bar();
    bar.current = 7;
    bar = Bar();
    bar.current = 1;
}
func unknown(it: dynamic, by: int) { it.current = by; }
func others() {
    try { same_name(); } catch (error) { failed(error); }
    unknown(Bar(), 3);
    unknown({ current: 90 }, 91);
    try { unknown(Bar(), 7); } catch (error) { failed(error); }
}
"#;

#[test]
fn a_value_outside_of_its_range_is_told() {
    let all = machines(RULES);
    let wrong = wrong(&all, &[
        ("locals", "10; V011 9 'speed' goes from 0 to 10, and 11 is outside of that.; true; \
                    V011 19 'wide' is at least 0 and less than share, which is 1, and 1 is outside of that.;"),
        ("fields", "0; V011 25 'current' goes from 0 to this.max, which is 6, and -1 is outside of that.; -1; \
                    V011 30 'current' goes from 0 to this.max, which is 3, and 4 is outside of that.; \
                    V011 48 'current' goes from 0 to this.max, which is 2, and 3 is outside of that.; 2; \
                    V011 32 'current' goes from 0 to this.max, which is 2, and -9 is outside of that.;"),
        ("outside", "then; then; V011 53 'current' goes from 0 to this.max, which is 6, and 7 is outside of that.;"),
        ("rounds", "4; 0; 4; 3; -1; 3; V011 65 'current' goes from 0 to this.max, which is 6, and -1 is outside of that.;"),
        ("structs", "100 5; V011 77 'least' is at least 0, and -1 is outside of that.; \
                     V011 79 'most' goes from this.least, which is 60, to 100, and 50 is outside of that.; \
                     V011 81 'now' goes from least, which is 5, to most, which is 100, and 4 is outside of that.;"),
        ("calls", "6; V012 87 'count' of paid goes from 1 to 9, and 0 is outside of that.; \
                   V011 84 The result of paid goes from 0 to 20, and 27 is outside of that.; 8; \
                   V012 96 'n' goes from 0 to 5, and 6 is outside of that.;"),
        ("lists", "V011 109 'chosen' goes from 0 to this.items.length - 1, which is -1, so nothing fits, and it can only be 0 then, \
                   which it begins with.; \
                   V011 104 'chosen' goes from 0 to this.items.length - 1, which is 0, and 1 is outside of that.;"),
        ("variables", "up; up; V011 123 'level' goes from 1 to most, which is 4, and 6 is outside of that.; \
                       V011 130 'under' goes from 0 to top, which is 4, and 5 is outside of that.;"),
        ("bases", "V011 136 'legs' goes from 0 to 4, and 8 is outside of that.; V011 138 'legs' goes from 0 to 4, and 5 is outside of that.; \
                   V011 145 'eyes' goes from 1 to 8, and 0 is outside of that.;"),
        ("measures", "V011 151 'wait' goes from 0.5s to 2s, and 2100ms is outside of that.; \
                      V011 154 'turn' goes from -90deg to 90deg, and -91deg is outside of that.; \
                      V011 156 'hold' is at least 1fr, and 0fr is outside of that.; \
                      V011 160 'maybe' goes from 1 to 3, and 4 is outside of that.;"),
        ("others", "V011 165 'current' goes from 0 to this.max, which is 6, and 7 is outside of that.; \
                    V011 169 'current' goes from 0 to this.max, which is 6, and 7 is outside of that.;"),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A published game goes on where a rule would stop it, and still takes nothing wrong from a file.
#[test]
fn a_published_game_has_only_the_rules_for_data_from_outside() {
    let source = r#"struct Saved { gold: int in 0.. = 0, most: int = 9, spent: int in 0 to most = 0 }
union Reward { coins(count: int in 1 to 5), nothing }
class Purse { public: var gold: int in 0 to 10 = 1; }
var level: int in 1 to 3 = 1;
func half(n: int in 0 to 10): int in 0 to 2 => n / 2;
func plays(by: int): int {
    let purse = Purse();
    purse.gold = 20 * by;
    level = 7 * by;
    var speed: int in 0 to 5 = 1;
    speed = 6 * by;
    let made = Saved { gold: -3 * by };
    let reward = Reward.coins(8 * by);
    let count = match reward { coins(count) => count, nothing => 0 };
    purse.gold + level + speed + half(12 * by) + made.gold + count
}
func reads(data: text): int {
    let saved: Saved = core.json.parse(data);
    saved.gold + saved.spent
}
func fits(data: text): bool { try { reads(data); true } else { false } }
func right(): int => reads("{ \"gold\": 5, \"spent\": 4 }");
func none(): bool => fits("{ \"gold\": -5 }") || fits("{ \"spent\": 10 }") || fits("{ \"most\": 3, \"spent\": 4 }");
"#;
    let modules = [Module { path: PATH, source }];
    let resolution = hidl_compiler::resolve(&modules);
    let schema = hidl_compiler::gameplay::WorldSchema { is_published: true, ..Default::default() };
    let program = hidl_compiler::bytecode::compile_gameplay_with(&resolution, Profile::Release, &schema, TypingMode::Checked).unwrap();
    let mut vm = Vm::load(program).unwrap();
    prepare(&mut vm, false);
    let mut said = |name: &str, args: &[Value]| {
        let id = vm.program().lookup(PATH, name).unwrap();
        format!("{:?}", vm.call(id, args).unwrap())
    };
    let plays = 20 + 7 + 6 + 6 - 3 + 8;
    assert_eq!([said("plays", &[Value::Int(1)]), said("right", &[]), said("none", &[])], [format!("Int({plays})"), "Int(9)".into(), "Bool(false)".into()]);
}

/// Ranges that come with a type alias.
const ALIASES: &str = r#"var log: text = "";
func next() { }
func told(): text { core.text.trim(log) }
func note(what: text) { log += $"{what}; "; }
func failed(error: Error) { note($"{error.code} {error.line} {error.message}"); }

type Percent = int in 0 to 100;
type Share = Percent;
let most: int = 4;
type Level = int in 1 to most;

struct Split { own: Percent, rest: Percent? = null, now: Share = 0 }
class Bar { public:
    var now: Share = 50;
    var level: Level = 1;
    func add(by: int) { this.now += by; }
    func climb(by: int) { this.level += by; }
}
func fields() {
    let bar = Bar();
    bar.add(50);
    try { bar.add(1); } catch (error) { failed(error); }
    bar.now = 0;
    bar.climb(3);
    note($"{bar.level}");
    try { bar.climb(1); } catch (error) { failed(error); }
}
func structs(by: int) {
    note($"{Split { own: by }.own}");
    try { Split { own: by, rest: by + 100 } } catch (error) { failed(error); }
}
func made() { structs(3); }

func half(by: Percent): int => by / 2;
func twice(by: int): Share => by * 2;
func calls(by: int) {
    note($"{half(by)} {twice(by)}");
    try { half(by * 3); } catch (error) { failed(error); }
    try { twice(by + 1); } catch (error) { failed(error); }
}
func called() { calls(50); }

var place: Level = 1;
func climb(by: int) { place += by; }
func variables() {
    climb(3);
    try { climb(1); } catch (error) { failed(error); }
    place = 1;
    var left: Share = 1;
    for _ in 0..1 { left -= 1; }
    try { for _ in 0..1 { left -= 1; } } catch (error) { failed(error); }
}
"#;

#[test]
fn a_range_that_comes_with_an_alias_is_looked_at_too() {
    let line = |text: &str| ALIASES.lines().position(|line| line.contains(text)).unwrap() + 1;
    let outside = |place: usize, what: &str, now: i32| format!("V011 {place} '{what}' goes from 0 to 100, and {now} is outside of that.;");
    let all = machines(ALIASES);
    let level = |place: usize, what: &str| format!("V011 {place} '{what}' goes from 1 to most, which is 4, and 5 is outside of that.;");
    let of_calls = |by: usize, result: usize| {
        format!(
            "25 100; V012 {by} 'by' of half goes from 0 to 100, and 150 is outside of that.; \
             V011 {result} The result of twice goes from 0 to 100, and 102 is outside of that.;"
        )
    };
    let told = ["fields", "made", "called", "variables"].map(|name| runs(&all, name, &[]));
    assert_eq!(told, [
        format!("{} 4; {}", outside(line("this.now += by"), "now", 101), level(line("this.level += by"), "level")),
        format!("3; {}", outside(line("rest: by + 100"), "rest", 103)),
        of_calls(line("half(by * 3)"), line("func twice")),
        format!("{} {}", level(line("place += by"), "place"), outside(line("try { for _ in 0..1"), "left", -1)),
    ]);
}

const HOT: &str = r#"
class Known { public: var a: int in 0 to 30 = 6; var share: f32 in 0 to 1 = 0.5; }
class Timed { public: var a: int in 0 to 30 = 6; var share: f32 in 0 to 1 = 0.5; var left: duration in 0s to 9s = 3s; }
class Field { public: var limit: int = 30; var b: int in 0 to this.limit = 6; invariant this.limit >= 0; }
class Worked { public: var items: list<int> = [1, 2, 3]; var c: int in 0 to this.items.length * 10 = 6; }
struct Ruled { x: int in 0 to 9 = 1, y: int in 0 to 9 = 2 }
struct Ends { x: int in 0 to y = 1, y: int in 0 to 9 = 2, invariant x < 9, }
type Percent = int in 0 to 100;
func known(all: list<Known>, rounds: int) { for i in 0..rounds { for e in all { e.a = i % 20; e.share = 0.25; } } }
func field(all: list<Field>, rounds: int) { for i in 0..rounds { for e in all { e.b = i % 20; } } }
func worked(all: list<Worked>, rounds: int) { for i in 0..rounds { for e in all { e.c = i % 20; } } }
func ruled(rounds: int): int { var sum = 0; for i in 0..rounds { sum += Ruled { x: i % 3, y: 5 }.x; } sum }
func ends(rounds: int): int { var sum = 0; for i in 0..rounds { sum += Ends { x: i % 3, y: 5 }.x; } sum }
func half(n: int in 0 to 99): int in 0 to 50 { n / 2 }
func part(n: int, by: Percent): int requires n >= 0 ensures result <= n { n * by / 100 }
func calls(rounds: int): int { var sum = 0; for i in 0..rounds { sum += half(i % 90) + part(i, 50); } sum }
func local(rounds: int): int { var n: int in 0 to 9 = 0; for i in 0..rounds { n = i % 7; } n }

// The value lies outside for a moment each time.
func moments(rounds: int): int {
    let one = Known();
    var sum = 0;
    for i in 0..rounds { one.a += 13; if one.a > 30 { one.a -= 30; } sum = sum * 3 + one.a; }
    sum
}
func walks(rounds: int): text {
    let one = Timed();
    for i in 0..rounds { one.share += 0.375; one.share = clamp(one.share, 0.0, 1.0); if i % 4 == 3 { one.share = 0; } one.left = 2s; }
    $"{one.share} {one.a} {one.left}"
}
// Writes to one object after the other, where only the function of the class knows the end.
func counted(rounds: int): text {
    let all = [Worked(), Worked(), Worked()];
    for i in 0..rounds { for e in all { e.c = i; } }
    for e in all { e.c = 0; }
    let sum = all[0].c + all[1].c;
    try { for e in all { e.c = 5; e.c = rounds + 1; } } catch (error) { return $"{sum} {all[2].c}; {error.message}"; }
    "fine"
}
func makes(rounds: int): int { var sum = 0; for i in 0..rounds { sum += Known().a + Field().b * 3 + Worked().c * 7; } sum }
class Begins(most: int) { public: var items: list<int> = [1, 2]; var at: int in 0 to this.items.length = most; }
func begins(rounds: int): int { var sum = 0; for i in 0..rounds { sum += Begins(i % 5).at; } sum }
func breaks(rounds: int): int { let one = Known(); for i in 0..rounds { one.a = i; } one.a }
func too_much(n: int): int { var sum = 0; for i in 0..n { sum += half(i); } sum }
"#;

/// The sentence about a value that is outside is something for the interpreter, and the function around it is none.
#[test]
fn a_rule_takes_no_machine_code_away() {
    let t = Tiers::of(lists::checked(HOT, Profile::Release));
    let known = ["known", "field", "worked", "ruled", "ends", "half", "part", "calls", "local", "moments", "makes"];
    let of_rules = t.program.mir().functions.iter().filter(|(_, f)| (f.name.starts_with("<rules of ") || f.name.ends_with(" fits>")) && !f.params.contains(&hidl_compiler::mir::Type::Dynamic));
    let named = known.map(|name| t.program.lookup(PATH, name).unwrap());
    // An object is looked at once it is made, and making it stays in machine code.
    let makers = t.program.mir().functions.iter().filter(|(_, f)| ["Known", "Field"].contains(&&*f.name)).collect::<Vec<_>>();
    assert_eq!(makers.len(), 2);
    // A duration in a field has no machine code yet, with a rule or without.
    let of_rules = of_rules.filter(|&(id, _)| t.jit.unsupported(id) != Some("field `left` of type Measure(Ms)"));
    for id in named.into_iter().chain(of_rules.chain(makers).map(|(id, _)| id)) {
        assert_eq!(t.jit.unsupported(id), None, "{}", t.program.mir().functions[id].name);
    }
}

/// Where only a function works out what fits, each write calls it, and that is nothing rare. Handing over to the interpreter
/// for it cost a microsecond. Everything else about a rule stands behind something that is rare.
#[test]
fn what_every_write_needs_is_not_rare() {
    use hidl_compiler::mir::{Op, Type};
    let program = lists::checked(HOT, Profile::Release);
    let often = |name: &str| {
        let f = &program.mir().functions[program.lookup(PATH, name).unwrap()];
        let (mut seen, mut todo, mut calls) = (vec![], vec![hidl_compiler::mir::Block(0)], vec![]);
        while let Some(at) = todo.pop() {
            let block = &f.blocks[at];
            if seen.contains(&at) || block.insts.iter().any(|&i| f.insts[i].op == Op::Rare) {
                continue;
            }
            seen.push(at);
            let asks = block.insts.iter().map(|&i| &f.insts[i]).filter(|inst| matches!(inst.op, Op::Call | Op::Same));
            calls.extend(asks.map(|inst| f.values[inst.result].ty));
            todo.extend(block.end.iter().flat_map(|end| end.term.edges()).map(|edge| edge.target));
        }
        calls
    };
    assert_eq!(often("worked"), [Type::Bool]);
    assert_eq!(often("known"), []);
    assert_eq!(often("field"), []);
}

/// Writes where only a function works out what fits. It is looked at right behind the last one for certain to the same object.
const WORKED: &str = r#"var log: text = "";
func next() { } func same(n: int): int => n;
func told(): text { core.text.trim(log) }
func note(what: text) { log += $"{what}; "; }
func failed(error: Error) { note($"{error.code} {error.line}"); }

class Bag { public:
    var items: list<int> = [1, 2, 3];
    var at: int in 0 to this.items.length - 1 = 0;
    func put(n: int) { this.at = n; }
    func twice(a: int, b: int) { this.at = a; this.at = b; }
    func grow(n: int) { this.at += 1; this.items.push(n); }
    func early(n: int): int {
        this.at = n;
        if n > 5 { return n; }
        this.at = 0;
        return 1;
    }
}
func own() {
    let bag = Bag();
    bag.put(2);
    try { bag.put(3); } catch (error) { failed(error); }
    bag.twice(7, 1);
    try { bag.twice(1, 7); } catch (error) { failed(error); }
    bag.at = 2;
    bag.grow(4);
    note($"{bag.at} {bag.early(5)}");
    try { bag.early(6); } catch (error) { failed(error); }
}
func others(all: list<Bag>, a: int, b: int) {
    for bag in all {
        bag.at = bag == all[0] ? a : b;
        note($"{bag.at}");
    }
}
func each() {
    others([Bag(), Bag()], 1, 2);
    try { others([Bag(), Bag()], 8, 0); } catch (error) { failed(error); }
    try { others([Bag(), Bag()], 0, 9); } catch (error) { failed(error); }
}
func again(n: int) {
    let bag = Bag();
    for i in 0..n { bag.at = i; }
    note($"{bag.at}");
}
func rounds() { again(3); try { again(4); } catch (error) { failed(error); } }
func another() {
    var bag = Bag();
    bag.at = 5;
    bag = Bag();
    bag.at = 1;
}
func names() { try { another(); } catch (error) { failed(error); } }
func shorter() {
    let bag = Bag();
    bag.at = 2;
    bag.items.push(4);
    bag.items.pop();
    note($"{bag.items.length}");
    try { bag.items.pop(); } catch (error) { failed(error); }
}
func put_right() {
    let bag = Bag();
    bag.at = 9;
    try { bag.at = 1; } catch (error) { failed(error); }
    bag.at = same(8);
    try { note($"{[1][same(4)]}"); } catch (error) { note("none"); }
    bag.at = 0;
}
func stays_wrong() {
    let bag = Bag();
    bag.at = 9;
    try { note($"{[1][same(4)]}"); } catch (error) { note("none"); }
}
func tries() { put_right(); try { stays_wrong(); } catch (error) { failed(error); } }

open class Low { public: var all: list<int> = [1, 2]; var n: int in 0 to this.all.length = 1; }
class High: Low { public: var least: int = 1; invariant this.n >= this.least; }
func lower(low: Low, by: int) { low.n -= by; }
func below() {
    lower(Low(), 1);
    lower(High(), 0);
    try { lower(High(), 1); } catch (error) { failed(error); }
    try { lower(High(), -2); } catch (error) { failed(error); }
}
class Marked { public: var all: list<int> = [4, 2]; var i: int = 0; invariant this.all[this.i] > 0; }
func marks() {
    let one = Marked();
    one.all = [];
    one.all = [3];
    one.all[0] = -1;
    one.all[0] = 2;
    note($"{one.all[0]}");
    try { one.all[0] = -1; } catch (error) { failed(error); }
    one.all = [1, 2, 3];
    for i in 0..3 { one.i = i; }
}
class Share { public: var most: list<float> = [0.3]; var now: float in 0 to this.most[0] = 0.0; var part: float in 0 to this.most.length * 0.1 = 0.0; }
func shares() {
    let one = Share();
    for _ in 0..3 { one.now += 0.1; }
    one.part = 0.1 + 0.2 - 0.2;
    try { one.part = 0.2; } catch (error) { failed(error); }
}
func unknown(a: int, b: int) {
    var next = a;
    for bag in [Bag(), Bag()] {
        bag.at = next;
        note($"{bag.at}");
        next = b;
    }
}
func unknowns() {
    unknown(1, 2);
    try { unknown(8, 0); } catch (error) { failed(error); }
    try { unknown(0, 9); } catch (error) { failed(error); }
}
"#;

#[test]
fn a_range_that_is_worked_out_is_told_like_any_other() {
    let all = machines(WORKED);
    let wrong = wrong(&all, &[
        ("own", "V011 10; V011 11; 3 1; V011 14;"),
        ("each", "1; 2; 8; 0; V011 33; 0; 9; V011 33;"),
        ("rounds", "2; 3; V011 44;"),
        ("names", "V011 50;"),
        ("shorter", "3; V011 61;"),
        ("tries", "none; none; V011 73;"),
        ("below", "V011 80; V011 80;"),
        ("marks", "2; V011 95;"),
        ("shares", "V011 104;"),
        // What a list written on the spot has in it has no known type. So the object is looked at once the name means another one.
        ("unknowns", "1; 2; 8; V011 109; 0; 9; V011 109;"),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_function_with_a_rule_goes_on_after_it_looked() {
    // `clamp` comes from the host.
    let t = Tiers::in_profiles(|profile| lists::checked(HOT, profile)).with_math();
    let calls = [("counted", 30), ("moments", 40), ("walks", 30), ("breaks", 31), ("breaks", 40), ("makes", 30), ("begins", 3), ("begins", 30), ("too_much", 99), ("too_much", 101), ("calls", 200), ("ends", 7), ("local", 20)];
    let said = t.check(&calls.map(|(name, rounds)| (name, vec![int(rounds)])));
    let said: Vec<_> = said.iter().map(|said| format!("{said:?}")).collect();
    for (at, wanted) in [(0, "0 0; 'c' goes from 0 to this.items.length * 10, which is 30, and 31 is outside"), (2, "0.75 6 2000ms"), (3, "Int(30)"), (4, "39 is outside"), (5, "Int(1980)"), (6, "Int(3)"), (7, "3 is outside"), (9, "100 is outside"), (12, "Int(5)")] {
        assert!(said[at].contains(wanted), "{:?} {}", calls[at], said[at]);
    }
}

/// Writes in a `try`, and in front of one.
const TRIES: &str = r#"var log: text = "";
func next() { }
func told(): text { core.text.trim(log) }
func note(what: text) { log += $"{what}; "; }
func failed(error: Error) { note($"{error.code} {error.line}"); }
class Bar { public: var most: int in 0.. = 5; var now: int in 0 to this.most = 1; }
struct Item { count: int = 1, most: int = 5, invariant count <= most }

func set(bar: Bar, now: int): bool {
    try { bar.now = now; return true; } catch (error) { failed(error); }
    bar.now = 0;
    return false;
}
func returns() { let bar = Bar(); note($"{set(bar, 3)} {set(bar, 6)} {bar.now}"); }
func rounds() {
    let bar = Bar();
    for now in [2, 9, 4, 8, 3, 1] {
        try {
            bar.now = now;
            if now == 3 { break; }
            if now == 4 || now == 8 { continue; }
            note($"at {now}");
        } catch (error) {
            failed(error);
            bar.now = 0;
        }
    }
    note($"{bar.now}");
}
func nested() {
    let bar = Bar();
    try {
        bar.now = 7;
        try { bar.most = 3; } catch (error) { failed(error); }
        note("behind it");
    } catch (error) { failed(error); }
    bar.now = 2;
}
// Another mistake in the `try` doesn't make this one forgotten, and it isn't the one of the `try`.
func before(fails: bool) {
    let bar = Bar();
    bar.now = 9;
    try { if fails { throw "no"; } note("in"); } catch (error) { note("out"); }
}
func fails_before() { before(true); }
func fine_before() { before(false); }
func repaired() {
    let bar = Bar();
    bar.now = 9;
    try { note("in"); } catch (error) { note("never"); }
    bar.now = 5;
    note("fine");
}
func waits() {
    let bar = Bar();
    bar.now = 9;
    try { await 1fr; note("never"); } catch (error) { failed(error); }
    bar.now = 5;
    note("fine");
}
func read(data: text) { try { let item: Item = core.json.parse(data); note($"{item.count}"); } catch (error) { failed(error); } }
func with_more(by: int) { try { note($"{(Item {} with { count: by }).count}"); } catch (error) { failed(error); } }
func copies() { read("{ \"count\": 2 }"); read("{ \"count\": 7 }"); with_more(3); with_more(8); }
"#;

#[test]
fn a_try_gets_the_mistake_of_a_write_in_it() {
    let line = |text: &str| TRIES.lines().position(|line| line.contains(text)).unwrap() + 1;
    let set = format!("V011 {}; true false 0;", line("bar.now = now; return"));
    let rounds = format!("at 2; at 9; V011 {write}; V011 {write}; 3;", write = line("            bar.now = now;"));
    let nested = format!("V011 {}; behind it; V011 {};", line("bar.most = 3"), line("bar.now = 7;"));
    let outside = |log: &str, name: &str| {
        let place = line(name) + 2;
        format!("{log}; FAULT {place} 'now' goes from 0 to this.most, which is 5, and 9 is outside of that.")
    };
    let (fails, fine) = (outside("out", "func before("), outside("in", "func before("));
    let waits = format!("V011 {}; fine;", line("func waits()") + 2);
    let copies = format!("2; V011 {}; 3; V011 {};", line("func read("), line("func with_more("));
    let wrong = wrong(&machines(TRIES), &[
        ("returns", set.as_str()),
        ("rounds", rounds.as_str()),
        ("nested", nested.as_str()),
        ("fails_before", fails.as_str()),
        ("fine_before", fine.as_str()),
        ("repaired", "in; fine;"),
        ("waits", waits.as_str()),
        ("copies", copies.as_str()),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}
