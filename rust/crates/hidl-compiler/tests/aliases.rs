//! Type aliases, `type Percent = int in 0 to 100;`: that they are only another name, and what of them is wrong.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

/// The file, the place, the code and the text of each mistake.
fn mistakes(files: &[(&str, &str)]) -> Vec<(String, String, &'static str, String)> {
    let modules: Vec<_> = files.iter().map(|&(path, source)| Module { path, source }).collect();
    let output = compile_report(&modules, Profile::Debug, TypingMode::Checked);
    let wrong = output.diagnostics.iter().filter(|one| one.severity.is_error());
    // The compiler numbers the files in the order of their paths.
    let mut files = files.to_vec();
    files.sort_unstable();
    let mut all: Vec<_> = wrong
        .map(|one| {
            let (path, source) = files[one.site.file];
            (path.to_owned(), one.site.span.text(source).unwrap().to_owned(), one.code, one.message.clone())
        })
        .collect();
    assert!(output.program.is_some() == all.is_empty(), "{files:?}\n{:?}", output.diagnostics);
    all.sort();
    all
}

#[track_caller]
fn fine(source: &str) {
    assert_eq!(mistakes(&[("t.hor", source)]), [], "{source}");
}

#[track_caller]
fn wrong(source: &str, place: &str, code: &str, says: &str) {
    let all = mistakes(&[("t.hor", source)]);
    let [(_, at, own, message)] = &all[..] else { panic!("{source}\n{all:?}") };
    assert_eq!((at.as_str(), *own), (place, code), "{source} {message}");
    assert!(message.contains(says), "{source}\n{message}");
}

#[test]
fn an_alias_is_another_name_for_a_type() {
    for source in [
        "type Id = int; struct Item { id: Id, next: Id? = null } func f(id: Id): int => Item { id: id + 1, next: 3 }.id;",
        "type Foe = Enemy; class Enemy { public: var life = 3; } func hit(foe: Foe): int { foe.life -= 1; foe.life } let left = hit(Enemy());",
        "type Row = list<int>; type Grid = list<Row>; func corner(grid: Grid): int => grid[0][0]; let n = corner([[1, 2], [3]]);",
        "type Rule = func(int): bool; func fits(rule: Rule, n: int): bool => rule(n); let even = fits((n) => n % 2 == 0, 4);",
        "type Rule = func(int): bool; class Filter { public: var rule: Rule? = null; func use(rule: Rule) { this.rule = rule; } }",
        "type Pair = (int, text); func word(pair: Pair): text { let (_, word) = pair; word } let w = word((1, \"a\"));",
        "type Prices = map<text, int>; func price(all: Prices): int => all[\"rope\"] ?? 0; let p = price({ \"rope\": 3 });",
        "enum Side { left, right } type Hand = Side; func f(hand: Hand): int => match hand { left => 1, right => 2 }; let h: Hand = left;",
        "union Shape { dot, circle(r: int) } type Form = Shape; func f(form: Form): int => match form { dot => 0, circle(r) => r };",
        "class Enemy { } type Foe = Enemy; func f(it: dynamic): bool => it is Foe; func g(it: dynamic): Foe => it as Foe;",
        "type Foes = list<Enemy>; class Enemy { public: var life = 3; } func f(foes: Foes): int { var n = 0; for foe in foes { n += foe.life; } n }",
        "func first<T>(all: list<T>): T => all[0]; type Id = int; func f(ids: list<Id>): Id => first(ids);",
        // The order makes no difference, and one may stand for another one.
        "let a: C = 3; type C = B; type B = A; type A = int;",
        // It isn't reserved.
        "struct Token { type: text } func f(type: text): text => Token { type: type }.type; let type = f(\"a\");",
        // One that may be null, with a `?` behind it.
        "type Maybe = int?; let a: Maybe = null; let b: Maybe? = 3;",
    ] {
        fine(source);
    }
}

#[test]
fn a_mistake_names_the_type_and_not_the_alias() {
    for (source, place, code, says) in [
        ("type Id = int; let a: Id = \"no\";", "\"no\"", "T010", "int"),
        ("type Row = list<int>; let a: Row = [1, \"no\"];", "\"no\"", "T010", "int"),
        ("type Foe = Enemy; class Enemy { public: var life = 3; } func f(foe: Foe): int => foe.lief;", "lief", "T010", "life"),
        ("type Rule = func(int): bool; func f(rule: Rule): bool => rule(\"no\");", "\"no\"", "T010", "int"),
        ("type Foe = Enmy; class Enemy { }", "Enmy", "R001", "Unknown name 'Enmy'"),
        ("class Enemy { } func f(it: dynamic): bool => it is Enmy;", "Enmy", "R001", "Unknown name 'Enmy'"),
        ("type Id = int; func f(it: dynamic): bool => it is Id;", "Id", "T010", "`is` asks for a class, and Id is none"),
    ] {
        wrong(source, place, code, says);
    }
}

#[test]
fn an_alias_that_needs_itself_is_a_mistake() {
    wrong("type A = list<A>;", "A", "R004", "'A' stands for itself, so it is no type");
    wrong("type A = B; type B = A; let a: B = 3;", "A", "R004", "'A' and 'B' stand for each other, so none of them is a type");
    wrong("type A = B; type B = map<text, C>; type C = A?;", "A", "R004", "'A', 'B' and 'C' stand for each other");
}

/// The range belongs to what is declared, also if it comes with the type.
#[test]
fn the_range_of_an_alias_counts_wherever_it_is_the_type_of_something() {
    for source in [
        "type Percent = int in 0 to 100; struct Health { now: Percent = 100, then: Percent? = null }",
        "type Percent = int in 0 to 100; func f(by: Percent): Percent => by; let a = f(3);",
        "type Percent = int in 0 to 100; type Share = Percent; class Bar { public: var now: Share = 50; }",
        "const MOST = 9; type Level = int in 1 to MOST; var level: Level = MOST;",
        "type Radius = float in 0..; union Shape { dot, circle(r: Radius) } let shape = Shape.circle(2);",
    ] {
        fine(source);
    }
    for (source, place, says) in [
        ("var a: Percent = 101;", "101", "'a' goes from 0 to 100, and 101 is outside of that."),
        ("var a: Percent? = -1;", "-1", "'a' goes from 0 to 100"),
        ("type Share = Percent; var a: Share = 101;", "101", "'a' goes from 0 to 100"),
        ("struct H { now: Percent } let h = H { now: 200 };", "200", "'now' goes from 0 to 100"),
        ("class H { public: var now: Percent = 1; } func f(h: H) { h.now = 200; }", "200", "'now' goes from 0 to 100"),
        ("func f(by: Percent) { print(by); } func g() { f(-3); }", "-3", "'by' goes from 0 to 100"),
        ("func f(): Percent => 300;", "300", "The result of f goes from 0 to 100"),
        ("func f() { let share: Percent = 300; print(share); }", "300", "'share' goes from 0 to 100"),
        ("union Reward { bonus(share: Percent) } let r = Reward.bonus(300);", "300", "'share' goes from 0 to 100"),
    ] {
        wrong(&format!("type Percent = int in 0 to 100; {source}"), place, "T010", says);
    }
}

#[test]
fn a_range_where_nobody_looks_at_it_is_a_mistake() {
    for (source, place, says) in [
        ("var a: list<Percent> = [];", "Percent", "`Percent` comes with a range, `in 0 to 100`, and nobody would look at it here."),
        ("var a: list<Percent> = [];", "Percent", "Write `int`, or make a `struct` with a field that has the range"),
        ("func f(all: map<text, Percent>) { print(all); }", "Percent", "nobody would look at it here"),
        ("var a: (Percent, text) = (3, \"a\");", "Percent", "nobody would look at it here"),
        ("var a: Percent in 0 to 5 = 3;", "in 0 to 5", "`Percent` comes with a range, `in 0 to 100`, so there can't be another one behind it"),
        ("type Low = Percent in 0 to 5;", "in 0 to 5", "so there can't be another one behind it"),
    ] {
        wrong(&format!("type Percent = int in 0 to 100; {source}"), place, "T010", says);
    }
}

#[test]
fn an_alias_only_stands_where_a_type_is_written() {
    for (source, place, says) in [
        ("class Boss: Foe { }", "Foe", "What a class builds on is named itself, and `Foe` is an alias. Write `Enemy`"),
        ("extend Foe { func f() { } }", "Foe", "`extend` names the class itself, and `Foe` is an alias. Write `Enemy`"),
        ("let foe = Foe();", "Foe", "`Foe` is an alias for `Enemy`, and an alias only stands where a type is written. Write `Enemy` here"),
        ("struct At { x: int } type Place = At; let a = Place { x: 3 };", "Place", "Write `At` here"),
        ("enum Side { left } type Hand = Side; let a = Hand.left;", "Hand", "Write `Side` here"),
        ("type Ids = list<int>; let a = Ids;", "Ids", "`Ids` is an alias for `list<int>`, and an alias only stands where a type is written."),
    ] {
        wrong(&format!("class Enemy {{ }} type Foe = Enemy; {source}"), place, "T010", says);
    }
}

/// Files of a package use each other's aliases. What stands behind one may have a name there that means something else, or none.
#[test]
fn an_alias_of_another_file_means_what_it_means_there() {
    let store = ("store.hor", "namespace Store;\nstruct Entry { count: int }");
    let toys = ("toys.hor", "namespace Toys;\nstruct Entry { name: text }");
    let types = (
        "types.hor",
        "namespace Game;\nusing Store.{Entry};\ntype Bag = list<Entry>;\nfunc bag(): Bag => [Entry { count: 3 }];\n\
         type Percent = int in 0 to 100;\nclass Enemy { public: var life = 3; }\ntype Foe = Enemy;",
    );
    let uses = (
        "a/uses.hor",
        "namespace Game;\nusing Toys.{Entry};\nfunc count(bag: Bag): int => bag[0].count;\nlet own: Entry = Entry { name: \"a\" };\n\
         func f(foe: Foe, by: Percent): int => foe.life - by - count(bag());\nlet n = f(Enemy(), 20);",
    );
    assert_eq!(mistakes(&[store, toys, types, uses]), []);
    assert_eq!(mistakes(&[uses, types, toys, store]), []);

    let far = ("b.hor", "namespace Game;\nlet k = f(Enemy(), 200);\nlet m: Bag = [3];\nfunc g(foe: Foe) => foe.name;");
    let found = mistakes(&[store, toys, types, uses, far]);
    let places: Vec<_> = found.iter().map(|(path, at, code, _)| (path.as_str(), at.as_str(), *code)).collect();
    assert_eq!(places, [("b.hor", "200", "T010"), ("b.hor", "3", "T010"), ("b.hor", "name", "T010")], "{found:?}");
}
