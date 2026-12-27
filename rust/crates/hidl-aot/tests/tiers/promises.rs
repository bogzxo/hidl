//! `requires`, `ensures` and `invariant`: when each is looked at, what is said about it and in which line, the same on every
//! machine.
use super::apart::machines;
use super::change::wrong;
use super::*;
use hidl_compiler::types::TypingMode;

/// Each test counts the lines from here.
const RULES: &str = r#"var log: text = "";
func next() { }
func told(): text { core.text.trim(log) }
func note(what: text) { log += $"{what}; "; }
func failed(error: Error) { note($"{error.code} {error.line} {error.message}"); }

func take(amount: int, limit: int = 5): int
    requires amount > 0
    requires amount <= limit when limit != 0
{
    return amount * 2;
}
func calls() {
    note($"{take(5)} {take(50, 0)}");
    try { take(-3); } catch (error) { failed(error); }
    try { take(6); } catch (error) { failed(error); }
}

class Purse { public:
    var gold = 10;
    var paid: list<int> = [];
    func pay(amount: int): int
        requires 0 < amount && amount < 100
        ensures result == old(this.gold) - amount
        ensures this.paid.length == old(this.paid.length) + 1 when amount != 13
    {
        this.gold -= amount;
        if amount == 7 { return this.gold - 1; }
        if amount != 8 { this.paid.push(amount); }
        this.gold
    }
}
func pays() {
    let purse = Purse();
    note($"{purse.pay(3)} {purse.pay(13)}");
    try { purse.pay(7); } catch (error) { failed(error); }
    try { purse.pay(8); } catch (error) { failed(error); }
    try { purse.pay(100); } catch (error) { failed(error); }
    purse.paid = [];
    note($"{purse.pay(1)}");
}

class Door { public:
    var is_open = false;
    var has_key = false;
    var needs_key = true;
    invariant this.has_key when this.is_open && this.needs_key;
    func open() { this.is_open = true; }
    func unlock() { this.is_open = true; this.has_key = true; }
}
func doors() {
    let door = Door();
    try { door.open(); } catch (error) { failed(error); }
    door.unlock();
    door.is_open = false;
    door.has_key = false;
    door.needs_key = false;
    door.open();
    try { door.needs_key = true; } catch (error) { failed(error); }
}

struct Span {
    from: int,
    to: int,
    invariant from <= to,
    func size(): int ensures result >= 0 => to - from;
    invariant size() < 100,
}
func structs(by: int) {
    note($"{Span { from: 1, to: by }.size()}");
    try { Span { from: by, to: 1 } } catch (error) { failed(error); }
    let span = Span { from: 0, to: 9 };
    try { note($"{(span with { to: 100 }).size()}"); } catch (error) { failed(error); }
}
func made() { structs(3); }

class Shop { public:
    var items: list<text> = [];
    var most = 2;
    func is_full(): bool => this.items.length > this.most;
    invariant !this.is_full();
    func add(item: text) { this.items.push(item); }
}
func shops() {
    let shop = Shop();
    shop.add("a");
    shop.add("b");
    try { shop.add("c"); } catch (error) { failed(error); }
    shop.items = [];
    shop.add("a");
    try { shop.most = 0; } catch (error) { failed(error); }
}

open class Animal { public:
    var legs = 4;
    invariant this.legs >= 0;
    open func hurt(by: int in 0 to 3): int in 0 to 9
        requires by != 2
        ensures result == old(this.legs) - by
    {
        this.legs -= by;
        this.legs
    }
}
class Spider: Animal { public:
    var lies = false;
    invariant this.legs != 5;
    override func hurt(amount: int): int ensures result < 8 {
        this.legs -= amount;
        if this.lies { return this.legs + 1; }
        return this.legs;
    }
}
func hurts(animal: Animal, by: int) {
    try { note($"{animal.hurt(by)}"); } catch (error) { failed(error); }
}
func replaced() {
    let spider = Spider();
    spider.legs = 9;
    hurts(spider, 1);
    spider.legs = 9;
    hurts(spider, 2);
    hurts(spider, 4);
    hurts(spider, 3);
    spider.lies = true;
    hurts(spider, 0);
    spider.lies = false;
    hurts(spider, 1);
    spider.legs = 1;
    hurts(spider, 3);
    // What this function wrote to is looked at once more when it ends.
    spider.legs = 4;
}

func sorted(items: list<int>): list<int>
    requires items.length > 0
    ensures result.length == items.length
    ensures result.all(one => one >= result[0])
{
    if items[0] == 9 { return items; }
    return items.sort_by(one => one);
}
func named(name: text?): int requires name != null ensures result > 0 => name.length;
func others() {
    note($"{sorted([3, 1, 2])[0]} {named("ab")}");
    try { sorted([]); } catch (error) { failed(error); }
    try { sorted([9, 1]); } catch (error) { failed(error); }
    try { named(null); } catch (error) { failed(error); }
    try { named(""); } catch (error) { failed(error); }
}
"#;

#[test]
fn a_rule_that_is_broken_is_told() {
    let line = |text: &str| RULES.lines().position(|line| line.contains(text)).unwrap() + 1;
    let all = machines(RULES);
    let calls = format!(
        "10 100; V012 {} take requires `amount > 0`, and that isn't so\n  left:  -3\n  right: 0; \
         V012 {} take requires `amount <= limit` when `limit != 0`, and that isn't so\n  left:  6\n  right: 5;",
        line("take(-3)"),
        line("take(6)"),
    );
    let pays = format!(
        "7 -6; V011 {} pay ensures `result == old(this.gold) - amount`, and that isn't so\n  left:  -14\n  right: -13; \
         V011 {} pay ensures `this.paid.length == old(this.paid.length) + 1` when `amount != 13`, and that isn't so\n  left:  2\n  right: 3; \
         V012 {} pay requires `amount < 100`, and that isn't so\n  left:  100\n  right: 100; -22;",
        line("ensures result == old(this.gold)"),
        line("ensures this.paid.length"),
        line("purse.pay(100)"),
    );
    let doors = format!(
        "V011 {} Door has the invariant `this.has_key` when `this.is_open && this.needs_key`, and that isn't so; \
         V011 {} Door has the invariant `this.has_key` when `this.is_open && this.needs_key`, and that isn't so;",
        line("func open() { this.is_open"),
        line("door.needs_key = true;"),
    );
    let made = format!(
        "2; V011 {} Span has the invariant `from <= to`, and that isn't so\n  left:  3\n  right: 1; \
         V011 {} Span has the invariant `size() < 100`, and that isn't so\n  left:  100\n  right: 100;",
        line("Span { from: by, to: 1 }"),
        line("span with { to: 100 }"),
    );
    let shops = format!(
        "V011 {} Shop has the invariant `!this.is_full()`, and that isn't so; \
         V011 {} Shop has the invariant `!this.is_full()`, and that isn't so;",
        line("this.items.push(item)"),
        line("shop.most = 0;"),
    );
    let hurts = line("try { note($\"{animal.hurt(by)}\")");
    let replaced = format!(
        "V011 {own} hurt ensures `result < 8`, and that isn't so\n  left:  8\n  right: 8; \
         V012 {hurts} hurt requires `by != 2`, and that isn't so\n  left:  2\n  right: 2; \
         V012 {hurts} 'by' of hurt goes from 0 to 3, and 4 is outside of that.; 6; \
         V011 {name} hurt ensures `result == old(this.legs) - by`, and that isn't so\n  left:  7\n  right: 6; \
         V011 {write} Spider has the invariant `this.legs != 5`, and that isn't so\n  left:  5\n  right: 5; \
         V011 {name} The result of hurt goes from 0 to 9, and -2 is outside of that.;",
        own = line("override func hurt"),
        write = line("this.legs -= amount;"),
        name = line("override func hurt"),
    );
    let others = format!(
        "1 2; V012 {} sorted requires `items.length > 0`, and that isn't so\n  left:  0\n  right: 0; \
         V011 {} sorted ensures `result.all(one => one >= result[0])`, and that isn't so; \
         V012 {} named requires `name != null`, and that isn't so; \
         V011 {} named ensures `result > 0`, and that isn't so\n  left:  0\n  right: 0;",
        line("sorted([])"),
        line("ensures result.all("),
        line("named(null)"),
        line("func named("),
    );
    let wrong = wrong(&all, &[
        ("calls", calls.as_str()),
        ("pays", pays.as_str()),
        ("doors", doors.as_str()),
        ("made", made.as_str()),
        ("shops", shops.as_str()),
        ("replaced", replaced.as_str()),
        ("others", others.as_str()),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A published game asks none of them, but what says that something isn't `null` stays, and so does what comes from a file.
#[test]
fn a_published_game_leaves_the_rules_out() {
    let source = r#"struct Span { from: int, to: int = 9, invariant from <= to }
class Door { public: var is_open = false; var has_key = false; invariant this.has_key when this.is_open; }
func half(n: int): int requires n % 2 == 0 ensures result * 2 == n => n / 2;
func named(name: text?): int requires name != null => name.length;
func plays(): int {
    let door = Door();
    door.is_open = true;
    half(7) + Span { from: 20 }.from
}
func reads(data: text): bool { try { let span: Span = core.json.parse(data); true } else { false } }
func right(): bool => reads("{ \"from\": 3 }");
func reversed(): bool => reads("{ \"from\": 10 }");
func names(): bool { try { named(null) == 0 } else { false } }
"#;
    let modules = [Module { path: PATH, source }];
    let resolution = hidl_compiler::resolve(&modules);
    let schema = hidl_compiler::gameplay::WorldSchema { is_published: true, ..Default::default() };
    let program = hidl_compiler::bytecode::compile_gameplay_with(&resolution, Profile::Release, &schema, TypingMode::Checked).unwrap();
    let mut vm = Vm::load(program).unwrap();
    prepare(&mut vm, false);
    let mut said = |name: &str| {
        let id = vm.program().lookup(PATH, name).unwrap();
        format!("{:?}", vm.call(id, &[]).unwrap())
    };
    let told = ["plays", "right", "reversed", "names"].map(&mut said);
    assert_eq!(told, ["Int(23)", "Bool(true)", "Bool(false)", "Bool(false)"]);
}
