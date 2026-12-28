//! What the list has after a dot.
use hidl_services::{
    Analysis,
    analysis::{Completion, CompletionKind},
};
use std::{fs, path::Path};

/// A class with everything `this` can reach, and what a base and an `extend` add.
const HERO: &str = "struct Named { title: text }
class Being {
public:
    var age: int = 1;
}
class Hero : Being {
public:
    /// How much is left.
    var health: int = 3;
    var name = \"x\";
    var place: vec3 = vec3(1.0, 2.0, 3.0);
    var friends: list<Hero> = [];
    /// Takes some away.
    func hurt(by: int): bool { § }
private:
    var secret = 1;
}
extend Hero { func cheer(): text { \"\" } }
";
const WALKER: &str = "component Stats { coins: int = 0 }
behaviour Walker(speed: f32 = 290) for prefabs.player {
    expects { body: CharacterBody2D, stats: Stats }
    /// Which way.
    var facing: f32 = 1.0;
    func turn(by: float): bool { false }
    on fixed_tick(dt) { if (true) { while (true) { § } } }
}
";
const HAS: [&str; 8] = [
    "age", "cheer", "friends", "health", "hurt", "name", "place", "secret",
];
const LANES: [&str; 3] = ["x", "y", "z"];
/// What a list has itself, and what the library does with one.
const LIST: [&str; 22] = [
    "all", "any", "clear", "concat", "equal", "filter", "find", "index_of", "insert", "join",
    "length", "map", "max_by", "min_by", "pop", "push", "remove", "reverse", "slice", "sort",
    "sort_by", "sum",
];
const MAP: [&str; 8] = [
    "clear", "equal", "keys", "length", "remove", "values", "with", "without",
];
const TEXT: [&str; 15] = [
    "ends_with",
    "float",
    "index_of",
    "int",
    "length",
    "lower",
    "pad_end",
    "pad_start",
    "repeat",
    "replace",
    "slice",
    "split",
    "starts_with",
    "trim",
    "upper",
];

/// The list at `|` in `typed`, which stands at the mark of the file.
fn list(source: &str, typed: &str) -> (Analysis, Vec<Completion>) {
    let text = source.replace('§', typed);
    let caret = text.find('|').expect("a caret");
    let mut app = Analysis::new();
    app.set_file("m.hor", &text.replacen('|', "", 1)).unwrap();
    let items = app
        .completions("m.hor", app.position("m.hor", caret).unwrap())
        .unwrap();
    (app, items)
}

fn labels(source: &str, typed: &str) -> Vec<String> {
    let mut labels: Vec<_> = list(source, typed)
        .1
        .into_iter()
        .map(|item| item.candidate.label)
        .collect();
    labels.sort();
    labels
}

#[test]
fn this_has_the_members_of_the_class_wherever_it_is_typed() {
    for typed in [
        "this.|",
        "this.|\n        let after = 1;",
        "this.|\n        this.health = 2;",
        "let a = this.|",
        "let a = this.|;",
        "if (this.|) { }",
        "if (true) { for (i in 0..3) { this.| } }",
        "print(this.|)",
        "this.hurt(this.|)",
        "let of = this.friends.filter(it.health > this.|);",
        "let me_too = [1, this.|];",
        "this?.|",
    ] {
        assert_eq!(labels(HERO, typed), HAS, "{typed}");
    }
    assert_eq!(labels(HERO, "this.hea|")[0], "health");
}

#[test]
fn this_has_the_members_of_a_behaviour() {
    for typed in [
        "this.|",
        "this.|\n    let after = 1;",
        "me.body.velocity.x = this.|;",
    ] {
        assert_eq!(
            labels(WALKER, typed),
            ["facing", "speed", "turn"],
            "{typed}"
        );
    }
}

#[test]
fn this_has_the_fields_before_it_in_a_default() {
    let shape = "struct Phase { start: int, end: int = this.| }§";
    assert!(labels(shape, "").contains(&"start".to_owned()));
    let object = "let style = { accent: 1, wide: this.| };§";
    assert_eq!(labels(object, ""), ["accent"]);
    let extend =
        "class A {\npublic:\n    var x: int = 1;\n}\nextend A { func twice(): int { this.| } }§";
    assert_eq!(labels(extend, ""), ["twice", "x"]);
}

#[test]
fn values_have_the_members_of_their_type() {
    for (typed, expected) in [
        ("this.place.|", &LANES[..]),
        ("this.friends.|", &LIST),
        ("this.friends[0].|", &HAS),
        ("this.friends.pop().|", &HAS),
        ("for (friend in this.friends) { friend.| }", &HAS),
        ("this.friends.filter(it.|);", &HAS),
        ("let other = Hero(); other.|", &HAS),
        ("let v = vec2(1, 2); v.|", &LANES[..2]),
        ("(this.place * 2.0).|", &LANES),
        ("this.name.|", &TEXT),
        ("\"abc\".|", &TEXT),
        ("this.health.|", &["to_fixed"]),
        ("[1, 2].|", &LIST),
        ("let ages: map<text, int> = {}; ages.|", &MAP),
        ("let n: Named = { title: \"\" }; n.|", &["title"]),
        (
            "quat.|",
            &[
                "axis_angle",
                "from_euler",
                "identity",
                "look_at",
                "rotate_toward",
            ],
        ),
    ] {
        assert_eq!(labels(HERO, typed), expected, "{typed}");
    }
    let parameter = "class Hero { var health: int = 1; public: var armor: int = 2; }\nfunc heal(who: Hero) { who.| }§";
    assert_eq!(
        labels(parameter, ""),
        ["armor"],
        "what stands above `public:` is for the class itself"
    );
    let own = "class Hero(name: text) { var health: int = 1; func hits(who: Hero): bool => who.| }§";
    assert_eq!(labels(own, ""), ["health", "hits"], "also of another object of it");
}

#[test]
fn engine_names_have_the_members_of_the_engine() {
    for (typed, expected) in [
        ("me.|", "body"),
        ("me.|", "stats"),
        ("me.stats.|", "coins"),
        ("me.body.|", "velocity"),
        ("me.body.velocity.|", "x"),
        ("input.|", "axis"),
        ("world.|", "query"),
        ("let found = world.query(\"x\"); found.|", "filter"),
        ("for (one in world.query(\"x\")) { one.| }", "enabled"),
    ] {
        let labels = labels(WALKER, typed);
        assert!(
            labels.iter().any(|label| label == expected),
            "{typed} {labels:?}"
        );
    }
}

#[test]
fn rows_say_what_the_member_is() {
    let (app, items) = list(HERO, "this.|");
    let row = |name: &str| {
        items
            .iter()
            .find(|item| item.candidate.label == name)
            .unwrap()
    };
    assert_eq!(row("health").candidate.detail.as_deref(), Some("int"));
    assert_eq!(
        row("hurt").candidate.detail.as_deref(),
        Some("(by: int): bool")
    );
    assert_eq!(row("hurt").candidate.kind, CompletionKind::Function);
    let text = |name| {
        app.resolve_completion(row(name))
            .unwrap()
            .documentation
            .unwrap_or_default()
    };
    assert!(
        text("health").contains("How much is left."),
        "{}",
        text("health")
    );
    assert!(
        text("hurt").contains("Takes some away."),
        "{}",
        text("hurt")
    );
}

#[test]
fn what_fits_comes_first() {
    let first = |typed: &str, count: usize| {
        let mut first: Vec<_> = list(HERO, typed)
            .1
            .into_iter()
            .take(count)
            .map(|item| item.candidate.label)
            .collect();
        first.sort();
        first
    };
    for typed in [
        "let a: int = this.|;",
        "this.hurt(this.|);",
        "if (this.health > this.|) {}",
        "this.health = this.|;",
    ] {
        assert_eq!(first(typed, 2), ["age", "health"], "{typed}");
    }
    assert_eq!(first("if (this.|) {}", 1), ["hurt"]);
}

#[test]
fn a_card_has_the_whole_declaration() {
    let declared = |typed: &str, label: &str| {
        let (app, items) = list(HERO, typed);
        let item = items
            .iter()
            .find(|item| item.candidate.label == label)
            .unwrap();
        (
            item.row().0,
            app.resolve_completion(item).unwrap().declaration,
        )
    };
    let (row, card) = declared("this.|", "hurt");
    assert_eq!(row.as_deref(), Some("(by)"));
    assert!(card.starts_with("func hurt(by: int)"), "{card}");
    let (row, card) = declared("[1, 2].|", "push");
    assert_eq!(
        (row.as_deref(), card.as_str()),
        (Some("(item)"), "func push(item: int)")
    );
    assert_eq!(declared("[1, 2].|", "length").1, "length: int");
}

#[test]
fn an_argument_can_be_anything_that_is_there() {
    let (_, items) = list(
        HERO,
        "let strength: int = 2; let title = \"\"; this.hurt(|);",
    );
    let at = |label: &str| {
        items
            .iter()
            .position(|item| item.candidate.label == label)
            .unwrap()
    };
    assert!(at("strength") < at("title") && at("title") < at("true"));
    let has = |label: &str| items.iter().any(|item| item.candidate.label == label);
    assert!(!has("while") && !has("var"), "a value and no statement");
    // What the language has, unless something here has its name.
    assert!(at("clamp") < at("title"), "it gives a number");
    assert!(list(HERO, "this.hurt(\"a|\");").1.is_empty());
}

#[test]
fn a_call_says_what_it_takes() {
    let help = |typed: &str| {
        let text = HERO.replace('§', typed);
        let caret = text.find('|').unwrap();
        let mut app = Analysis::new();
        app.set_file("m.hor", &text.replacen('|', "", 1)).unwrap();
        let help = app
            .signature_help("m.hor", app.position("m.hor", caret).unwrap())
            .unwrap()
            .unwrap();
        let signature = &help.signatures[0];
        (
            signature.label.clone(),
            signature.documentation.clone().unwrap_or_default(),
            help.active_parameter,
        )
    };
    let (label, documentation, active) = help("this.hurt(|);");
    assert_eq!((label.as_str(), active), ("hurt(by: int): bool", 0));
    assert!(documentation.contains("Takes some away."));
    assert_eq!(
        help("math.pow([1, 2].length, |);").0,
        "core.math.pow(x: float, y: float): float"
    );
    assert_eq!(help("math.pow([1, 2].length, |);").2, 1);
}

#[test]
fn a_call_shows_default_values() {
    let text = "class Hero { public: var armor: int = 2; func hurt(by: int = 10, left: int = armor * 2): int => by - left; }
        func heal(hero: Hero, by: int = 5): int => by; func main() { let hero = Hero(); hero.hurt(); heal(hero, ); }";
    let mut app = Analysis::new();
    app.set_file("m.hor", text).unwrap();
    let help = |at: &str| {
        let caret = app
            .position("m.hor", text.find(at).unwrap() + at.len())
            .unwrap();
        let help = app.signature_help("m.hor", caret).unwrap().unwrap();
        (help.signatures[0].label.clone(), help.active_parameter)
    };
    assert_eq!(
        help("hero.hurt("),
        (
            "hurt(by: int = 10, left: int = armor * 2): int".to_owned(),
            0
        )
    );
    assert_eq!(
        help("heal(hero, "),
        ("heal(hero: Hero, by: int = 5): int".to_owned(), 1)
    );
}

#[test]
fn hover_knows_what_the_language_has() {
    let text = HERO.replace(
        '§',
        "let a = clamp(1, 2, 3); this.friends.push(this); return true;",
    );
    let mut app = Analysis::new();
    app.set_file("m.hor", &text).unwrap();
    let hover = |name: &str| {
        let at = app.position("m.hor", text.find(name).unwrap() + 1).unwrap();
        app.hover("m.hor", at).unwrap().unwrap()
    };
    assert_eq!(
        hover("clamp(").declaration,
        "func clamp(x: number, lo: number, hi: number): number"
    );
    assert_eq!(hover("push(").declaration, "func push(item: Hero)");
    assert!(hover("push(").documentation.unwrap().contains("at the end"));
}

#[test]
fn a_task_can_be_paused_and_stopped() {
    const WALK: &str = "async func walk(far: int): text { await 1s; \"there\" }\nthread func count(): int { 3 }\nfunc main() { § }\n";
    let own = ["paused", "running", "stop"];
    for typed in ["let task = walk(2); task.|", "let task = count(); task.|", "walk(2).|", "let both = race(walk(1), 2s); both.|"] {
        assert_eq!(labels(WALK, typed), own, "{typed}");
    }
    let text = WALK.replace('§', "let task = walk(2); task.stop(); task.paused = true; println(await task);");
    let mut app = Analysis::new();
    app.set_file("m.hor", &text).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    let hover = |name: &str| {
        let at = app.position("m.hor", text.find(name).unwrap() + 1).unwrap();
        app.hover("m.hor", at).unwrap().unwrap()
    };
    assert_eq!(hover("walk(far").declaration, "async func walk(far: int): text");
    assert_eq!(hover("stop(").declaration, "func stop()");
    assert_eq!(hover("task.stop").declaration, "let task: Task<text> = walk(2);");
}

/// The type of a variable is what a reader asks for, and `let` leaves it out.
#[test]
fn hover_says_the_type_that_only_the_value_tells() {
    const STARS: &str = "class Star { public:\n    var size = 3;\n}\nfunc pick(stars: list<Star>): Star? { stars[0] }\nfunc main() {
    let stars = [Star(), Star()];\n    var sum = 0;\n    let half = 0.5;\n    let typed: float = 3;\n    let first = pick(stars);
    let sizes = stars.map((one) => one.size);\n    let add = (a: int, b: int) => a + b;\n    let (left, right) = (1, \"two\");
    for (star in stars) { sum += star.size; }\n    for (i, own in stars) { sum += i * own.size; }\n    for (step in 0..3) { sum += step; }
    println($\"{sum} {half} {typed} {first} {sizes} {add} {left} {right}\");\n}\n";
    let mut app = Analysis::new();
    app.set_file("m.hor", STARS).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    for (at, says) in [
        ("size = 3", "var size: int = 3;"),
        ("stars = [", "let stars: list<Star> = [Star(), Star()];"),
        ("stars) {", "let stars: list<Star> = [Star(), Star()];"),
        ("sum += star", "var sum: int = 0;"),
        ("half =", "let half: float = 0.5;"),
        ("typed:", "let typed: float = 3;"),
        ("first =", "let first: Star? = pick(stars);"),
        ("sizes =", "let sizes: list<int> = stars.map((one) => one.size);"),
        // What a function takes stands in what it is set to.
        ("add =", "let add = (a: int, b: int) => a + b;"),
        ("one)", "one: Star"),
        ("left,", "let left: int"),
        ("right)", "let right: text"),
        ("star in", "star: Star"),
        ("i, own", "i: int"),
        ("own in", "own: Star"),
        ("step in", "step: int"),
    ] {
        let place = app.position("m.hor", STARS.find(at).unwrap()).unwrap();
        assert_eq!(app.hover("m.hor", place).unwrap().unwrap().declaration, says, "{at}");
    }
}

/// What can be one of two things is said only if there is one type for both. Nothing is better than half of it.
#[test]
fn hover_says_no_type_that_a_value_may_not_have() {
    for (value, ty) in [
        ("on ? 3 : null", "int?"),
        ("on ? null : 3", "int?"),
        ("on ? 3 : 4", "int"),
        ("on ? maybe(on) : 4", "int?"),
        ("on ? 3 : \"three\"", ""),
        ("if on { 3 } else { null }", "int?"),
        ("if on { 3 } else { return; }", "int"),
        ("maybe(on) ?? 4", "int"),
        ("maybe(on) ?? null", "int?"),
        ("0.5 * 3", "float"),
        ("3 * 0.5", "float"),
        ("5 / 2", "int"),
        ("2 * vec2(1, 2)", "vec2"),
        ("vec2(1, 2) / 2", "vec2"),
        ("[1, 2, 3]", "list<int>"),
        ("[1, \"two\"]", ""),
        ("[Star(), maybe(on)]", ""),
        ("stars.map(it.size)", "list<int>"),
        ("stars.map(one => one.size * 0.5)", "list<float>"),
        ("stars.map(one => one.size > 2 ? one : null)", "list<Star?>"),
        ("stars.map(one => { if on { return \"a\"; } one.size })", "list"),
        ("stars.map(of)", "list<float>"),
        ("stars.filter(one => one.size > 2).map(one => [one.size])", "list<list<int>>"),
    ] {
        let text = format!(
            "class Star {{ public:\n    var size = 3;\n}}\nfunc maybe(on: bool): int? => on ? 3 : null;\nfunc of(one: Star): float => 0.5;\n\
             func main(on: bool, stars: list<Star>) {{\n    let found = {value};\n    println($\"{{found}}\");\n}}\n"
        );
        let mut app = Analysis::new();
        app.set_file("m.hor", text.as_str()).unwrap();
        let place = app.position("m.hor", text.find("found").unwrap()).unwrap();
        let ty = if ty.is_empty() { String::new() } else { format!(": {ty}") };
        let said = app.hover("m.hor", place).unwrap().unwrap().declaration;
        assert!(said.starts_with(&format!("let found{ty} = ")), "{value} {said}");
    }
}

const DOOR: &str = "class Door { public:
    var angle: float = 0;
    once func open(): int { 1 }
    func close() { }
    func turn() { once this.angle > 1 { this.close(); } when this.angle > 2 { this.close(); } § }
}
once async func arrive(): text { await 1s; \"there\" }
func says(n: int): text { match n { 1 when n > 0 => \"a\", _ => \"b\" } }
func main() { Door(); }
";

#[test]
fn what_runs_once_can_be_reset() {
    for typed in ["this.open.|", "arrive.|"] {
        assert_eq!(labels(DOOR, typed), ["reset"], "{typed}");
    }
    // Neither can a function that runs each time, nor one that a variable holds.
    for typed in ["this.close.|", "let own = this.open; own.|", "let own = arrive; own.|"] {
        assert!(!labels(DOOR, typed).contains(&"reset".to_owned()), "{typed}");
    }
    // A call gives what it always gives.
    assert_eq!(labels(DOOR, "arrive().|"), ["paused", "running", "stop"]);
    let text = DOOR.replace('§', "this.open.reset(); arrive.reset(); for i in 1 to 9 { print(i); }");
    let mut app = Analysis::new();
    app.set_file("m.hor", &text).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    let hover = |name: &str| {
        let at = app.position("m.hor", text.find(name).unwrap() + 1).unwrap();
        let hover = app.hover("m.hor", at).unwrap().unwrap();
        (hover.name, hover.declaration, hover.documentation.unwrap_or_default())
    };
    assert_eq!(hover("reset(").1, "func reset()");
    for (place, name, written, says) in [
        ("once this", "once", "once condition { … }", "Runs the first time the condition is true and never again."),
        ("when this", "when", "when condition { … }", "each time the condition becomes true"),
        ("once func", "once", "once func name() { … }", "Runs on the first call. Later calls return the same result."),
        ("once async", "once", "once func name() { … }", "Runs on the first call. Later calls return the same result."),
        ("when n", "when", "value when condition => …", "This `match` case requires that the condition is true too."),
        ("to 9", "to", "first to last", "An inclusive range. `first..last` excludes the last value."),
    ] {
        let (named, declaration, documentation) = hover(place);
        assert_eq!((&*named, &*declaration), (name, written), "{place}");
        assert!(documentation.contains(says), "{place} {documentation}");
    }
}

/// They are offered where they can stand, and a condition behind them is a value like behind `if`.
#[test]
fn once_and_when_begin_a_statement_and_ask_something() {
    let has = |typed: &str, word: &str| labels(DOOR, typed).contains(&word.to_owned());
    for word in ["once", "when"] {
        assert!(has("|", word) && has(&format!("{word} true {{ | }}"), word), "{word}");
        assert!(!has("let a = |;", word) && !has("print(|);", word), "{word}");
        assert!(has(&format!("{word} |"), "true") && !has(&format!("{word} |"), "return"), "{word}");
    }
    let member = labels("class A { public:\n    §\n}\n", "|");
    assert!(member.contains(&"once".to_owned()) && !member.contains(&"when".to_owned()), "{member:?}");
}

/// `test` and `type` begin something at the top of a file, and `assert` stands wherever a statement does.
#[test]
fn a_test_an_assert_and_an_alias_are_offered_where_they_begin() {
    let top = |typed: &str| labels("class Lamp { }\n§\nfunc f() { }\n", typed);
    for word in ["test", "type"] {
        assert!(top("|").contains(&word.to_owned()), "{word}");
        assert!(!labels(DOOR, "|").contains(&word.to_owned()), "{word} in a function");
        assert!(!labels("class A { public:\n    §\n}\n", "|").contains(&word.to_owned()), "{word} in a class");
    }
    let inside = |typed: &str| labels("test \"a lamp\" {\n    let on = true;\n    §\n}\n", typed);
    assert!(inside("|").contains(&"assert".to_owned()) && labels(DOOR, "|").contains(&"assert".to_owned()));
    assert!(inside("assert |").contains(&"on".to_owned()) && !inside("assert |").contains(&"return".to_owned()));
    assert!(!inside("let a = |;").contains(&"assert".to_owned()));

    // The values that it is given are written as those of a function.
    let sizes = |typed: &str| labels("const MOST = 9;\ntest \"sizes\" §\n", typed);
    assert!(sizes("(size: |) { }").contains(&"int".to_owned()));
    assert!(sizes("(size: int in 1 to |) { }").contains(&"MOST".to_owned()));
    assert!(sizes("(size: int in 1 to 3, at: int in 0..|) { }").contains(&"size".to_owned()));
    assert!(sizes("(size: int in 1 to 3) {\n    assert |;\n}").contains(&"size".to_owned()));

    let source = "type Id = int;\ntest \"an id\" {\n    let one: Id = 3;\n    assert one == 3;\n}\n";
    let mut app = Analysis::new();
    app.set_file("m.hor", source).unwrap();
    for (place, name, says) in [
        ("type Id", "type", "An alias for a type, optionally with a range, for example `type"),
        ("test \"", "test", "hidl test"),
        ("assert one", "assert", "both sides"),
    ] {
        let at = app.position("m.hor", source.find(place).unwrap() + 1).unwrap();
        let hover = app.hover("m.hor", at).unwrap().unwrap_or_else(|| panic!("{place}"));
        assert_eq!(hover.name, name);
        assert!(hover.documentation.as_deref().unwrap_or_default().contains(says), "{place} {:?}", hover.documentation);
    }
}

/// Behind the beginning of a range, and nowhere else.
#[test]
fn a_range_is_offered_its_word() {
    let has = |typed: &str| labels(DOOR, typed).contains(&"to".to_owned());
    for typed in ["for i in 1 |", "for i in 1 t| { }", "let a = 3 in 1 |;", "print([1, 2, 3][0 |]);"] {
        assert!(has(typed), "{typed}");
    }
    for typed in ["|", "let a = 1 |;", "for i in |", "for i in 1 to 6 |", "for i in 1..6 |", "let a = 3 in 1 to 6 && 2 |;", "print([1 |]);", "let a = [1 |];"] {
        assert!(!has(typed), "{typed}");
    }
}

/// The range of a declaration, and in its ends what is there by then.
#[test]
fn a_range_behind_a_type_is_offered_its_words_and_names() {
    let health = "component Health { most: int = 6, §, speed: int = 1 }\nfunc walk(far: int, §2) { }\n";
    let field = |typed: &str| labels(&health.replace(", §2", ""), typed);
    assert!(field("now: int |").contains(&"in".to_owned()));
    assert!(field("now: int in 0 |").contains(&"to".to_owned()));
    let ends = field("now: int in 0 to |");
    assert!(ends.contains(&"most".to_owned()) && !ends.contains(&"to".to_owned()), "{ends:?}");
    let parameter = labels(&health.replace(" §,", "").replace("§2", "§"), "by: int in 0 to |");
    assert!(parameter.contains(&"far".to_owned()), "{parameter:?}");
}

const LAMP: &str = "open class Thing { public: var weight: float = 1.0; var parts: list<int> = []; let id: int = 1; }
class Lamp(watts: int): Thing { public:
    /// How bright.
    var light: int = watts;
    var is_on: bool = false;
    static var made: int = 0;
    on change light(old) { § }
    func set(to: int) { this.light = to; }
    $
}
";

/// `tip: 1` names the parameter, so both have one name, whatever is called.
#[test]
fn a_parameter_is_renamed_where_a_call_names_it() {
    let shop = "namespace Shop;\nclass Purse(coins: int) { public: func pay(price: int, tip: int = 0): int => price + tip; }\n\
                func twice(price: int): int => price * 2;\n";
    let uses = "namespace Shop;\nlet tip = 4;\nlet purse = Purse(coins: tip);\nlet paid = purse.pay(twice(price: 3), tip: tip);\n";
    let mut app = Analysis::new();
    // Only the files of a project know each other.
    app.set_package_roots(&[""]).unwrap();
    app.set_file("project.hor", "project { name: \"shops\", version: 1.0.0, }").unwrap();
    app.set_file("shop.hor", shop).unwrap();
    app.set_file("uses.hor", uses).unwrap();
    for (parameter, here, there) in [("tip: int", 2, 1), ("price: int)", 2, 1), ("coins: int", 1, 1), ("price: int,", 2, 0)] {
        let at = app.position("shop.hor", shop.find(parameter).unwrap()).unwrap();
        let edit = app.rename("shop.hor", at, "sum").unwrap().expect("an edit");
        let count = |path: &str| edit.changes.get(path).map_or(0, Vec::len);
        assert_eq!((count("shop.hor"), count("uses.hor")), (here, there), "{parameter}");
    }
    let at = app.position("uses.hor", uses.find("tip: tip").unwrap()).unwrap();
    assert_eq!(app.goto("uses.hor", at).unwrap().expect("the parameter").path, "shop.hor");
    assert_eq!(app.hover("uses.hor", at).unwrap().expect("the parameter").name, "tip");
}

#[test]
fn a_hook_for_a_variable_knows_what_there_is_and_what_it_had() {
    let member = |typed: &str| labels(&LAMP.replace("§", "").replace("$", "§"), typed);
    for typed in ["on change |", "on change |(old) { }"] {
        assert_eq!(member(typed), ["is_on", "parts", "weight"], "{typed}");
    }
    assert_eq!(member("on change i|"), ["is_on", "weight"]);
    assert_eq!(member("on |"), ["change"]);
    assert!(member("|").contains(&"on change".to_owned()));
    // The value from before has the type of the variable.
    assert!(labels(&LAMP.replace("$", ""), "old.|").contains(&"abs".to_owned()) || !labels(&LAMP.replace("$", ""), "old + |").is_empty());
    let typed = |typed: &str| {
        let item = list(&LAMP.replace("§", "").replace("$", "§"), typed).1.into_iter().find(|item| item.candidate.label == "weight");
        let item = item.unwrap().candidate;
        item.insert_text.unwrap_or(item.label)
    };
    assert_eq!(typed("on change |"), "weight(old) {\n\t$0\n}");
    assert_eq!(typed("on change |(before) { }"), "weight");

    let text = LAMP.replace("$", "").replace("§", "println(old);");
    let mut app = Analysis::new();
    app.set_file("m.hor", &text).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    let at = |name: &str, on: usize| app.position("m.hor", text.find(name).unwrap() + on).unwrap();
    let hover = |name: &str, on: usize| app.hover("m.hor", at(name, on)).unwrap().unwrap();
    let said = hover("change light", 1);
    assert_eq!((&*said.name, &*said.declaration), ("change", "on change name(old) { … }"));
    assert!(said.documentation.unwrap().contains("Runs each time this variable gets a different value. `old` is"));
    assert_eq!(hover("old)", 1).declaration, "old: int");
    let said = hover("change light", 8);
    assert_eq!((&*said.declaration, said.documentation.as_deref()), ("var light: int = watts;", Some("How bright.")));
    // It is the same variable as everywhere else.
    let there = app.goto("m.hor", at("change light", 8)).unwrap().unwrap();
    assert_eq!(there.range.start, at("light: int", 0));
    assert_eq!(app.references("m.hor", at("light: int", 0)).unwrap().len(), 3);
    let edit = format!("{:?}", app.rename("m.hor", at("light: int", 0), "glow").unwrap().expect("an edit"));
    assert_eq!(edit.matches("\"glow\"").count(), 3, "{edit}");
    let symbols = app.document_symbols("m.hor").unwrap();
    let names: Vec<_> = symbols[1].children.iter().map(|symbol| symbol.name.as_str()).collect();
    assert_eq!(names, ["light", "is_on", "made", "change light", "set"]);
}

/// Asks at every dot of real programs whether the member written there is offered.
#[test]
fn every_member_in_the_projects_is_offered() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../hidl-cli/tests/fixtures");
    let mut asked = 0;
    for project in ["world3d", "typed_lists"] {
        let root = fixtures.join(project);
        let (mut app, mut files, mut folders) = (Analysis::new(), Vec::new(), vec![root.clone()]);
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|end| end == "hor") {
                    let text = fs::read_to_string(&path).unwrap();
                    let name = path
                        .strip_prefix(&root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    app.set_file(&name, &text).unwrap();
                    files.push((name, text));
                }
            }
        }
        for (name, text) in files {
            let mut begin = 0;
            for line in text.split_inclusive('\n') {
                let start = begin;
                begin += line.len();
                if ["namespace", "using", "import", "//"]
                    .iter()
                    .any(|word| line.trim_start().starts_with(word))
                {
                    continue;
                }
                for (dot, _) in line.match_indices('.') {
                    let (before, after) = (&line[..dot], &line[dot + 1..]);
                    let receiver =
                        before.ends_with(|c: char| c.is_alphanumeric() || "_)]".contains(c));
                    let quoted = before.matches('"').count() % 2 == 1 || before.contains("//");
                    if !receiver || quoted || !after.starts_with(|c: char| c.is_alphabetic()) {
                        continue;
                    }
                    let member = after
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                        .unwrap();
                    let at = app.position(&name, start + dot + 1).unwrap();
                    let items = app.completions(&name, at).unwrap();
                    let labels: Vec<_> = items
                        .iter()
                        .map(|item| item.candidate.label.as_str())
                        .collect();
                    // The entry a project file names is a path of namespaces.
                    if name != "project.hor" {
                        assert!(
                            labels.contains(&member),
                            "{project} {name} {line} {member} {labels:?}"
                        );
                        assert!(items.iter().all(|item| !item.candidate.snippet), "{line}");
                        asked += 1;
                    }
                }
            }
        }
    }
    assert!(asked > 100, "{asked}");
}

/// The places of a name in a file, as line and column from one.
fn places(source: &str, name: &str) -> Vec<(usize, usize)> {
    let lines = source.lines().enumerate();
    lines
        .flat_map(|(line, text)| {
            let found = text.match_indices(name);
            found.map(move |(column, _)| (line, column))
        })
        .collect()
}

#[test]
fn a_member_is_found_and_renamed_from_everywhere_it_is_written() {
    let source = "class Hero {
public:
    /// How much is left.
    var health: int = 3;
    func hurt(by: int) { this.health -= by; }
}
class Rock {
public:
    var health: int = 9;
    func crack() { this.health = 0; }
}
func fight(who: Hero, rock: Rock) {
    who.health = 1;
    rock.health = who.health;
    let other = Hero();
    other.hurt(other.health);
}
";
    let mut app = Analysis::new();
    app.set_file("m.hor", source).unwrap();
    let places = places(source, "health");
    let (hero, rock) = ([0, 1, 4, 6, 7], [2, 3, 5]);
    for group in [&hero[..], &rock] {
        let of_group: Vec<_> = group.iter().map(|&at| places[at]).collect();
        for &(line, column) in &of_group {
            let at = hidl_services::analysis::Position::new(line, column + 2);
            let goto = app.goto("m.hor", at).unwrap().expect("a declaration");
            assert_eq!(goto.range.start.line, of_group[0].0, "{line}:{column}");
            let found: Vec<_> = app
                .references("m.hor", at)
                .unwrap()
                .iter()
                .map(|place| (place.range.start.line, place.range.start.character))
                .collect();
            assert_eq!(found, of_group, "{line}:{column}");
            assert!(app.prepare_rename("m.hor", at).unwrap().is_some());
            let edit = app.rename("m.hor", at, "left").unwrap().expect("an edit");
            assert_eq!(edit.changes["m.hor"].len(), of_group.len());
        }
    }
    let at = hidl_services::analysis::Position::new(places[1].0, places[1].1);
    let hover = app.hover("m.hor", at).unwrap().expect("a text");
    assert!(hover.documentation.unwrap_or_default().contains("How much"));
}

#[test]
fn what_a_behaviour_keeps_is_found_through_this() {
    let source = WALKER.replace('§', "this.facing = this.speed; this.turn(this.facing);");
    let mut app = Analysis::new();
    app.set_file("m.hor", &source).unwrap();
    for (name, count) in [("facing", 3), ("turn", 2), ("speed", 2)] {
        for (line, column) in places(&source, name) {
            let at = hidl_services::analysis::Position::new(line, column);
            assert_eq!(app.references("m.hor", at).unwrap().len(), count, "{name}");
        }
    }
}

#[test]
fn what_a_prefab_sets_goes_with_the_name() {
    let script = "component Stats { coins: int = 0 }
behaviour Walker(speed: f32 = 290) for prefabs.player {
    expects { stats: Stats }
    on fixed_tick(dt) { me.stats.coins += 1; let far = this.speed; }
}
";
    let prefab = "prefab 2d
entity Player {
  Stats stats {
    coins: 2
  },
  Walker walker {
    speed: 100
  }
}
";
    let mut app = Analysis::new();
    app.set_file("project.hor", "project Game {\n    dimension: d2,\n}\n")
        .unwrap();
    app.set_file("scripts/walker.hor", script).unwrap();
    app.set_file("prefabs/player.prefab.hor", prefab).unwrap();
    for name in ["coins", "speed"] {
        for (path, text) in [
            ("scripts/walker.hor", script),
            ("prefabs/player.prefab.hor", prefab),
        ] {
            for (line, column) in places(text, name) {
                let at = hidl_services::analysis::Position::new(line, column + 1);
                let found = app.references(path, at).unwrap();
                assert_eq!(found.len(), 3, "{name} {path}:{line} {found:?}");
                assert_eq!(
                    app.goto(path, at).unwrap().unwrap().path,
                    "scripts/walker.hor"
                );
                assert!(app.prepare_rename(path, at).unwrap().is_some());
                assert_eq!(
                    app.rename(path, at, "other")
                        .unwrap()
                        .unwrap()
                        .changes
                        .len(),
                    2
                );
            }
        }
    }
}

#[test]
fn a_name_that_is_there_already_is_refused() {
    let source = "class A {\npublic:\n    var x: int = 1;\n    var y: int = 2;\n}\n";
    let mut app = Analysis::new();
    app.set_file("m.hor", source).unwrap();
    let at = hidl_services::analysis::Position::new(2, 8);
    assert_eq!(
        app.rename("m.hor", at, "y"),
        Err(hidl_services::analysis::Error::NameTaken)
    );
    assert!(app.rename("m.hor", at, "z").unwrap().is_some());
}

/// A class that builds on another one, with the mark in a function of its own.
const DOG: &str = "interface Greets { func greet(): text; }
open class Animal(name: text): Greets {
    var steps: int = 0;
public:
    var age: int = 1;
    open func speak(): text => \"...\";
    func greet(): text => $\"{name} says {speak()}\";
}
class Dog(owner: text): Animal(owner) {
public:
    var bones = 0;
    override func speak(): text { § }
}
func call(animal: Animal, dog: Dog): text => animal.speak() + dog.speak() + dog.greet();
";

#[test]
fn a_class_has_the_members_of_the_one_below_it() {
    let own = ["age", "bones", "greet", "owner", "speak"];
    assert_eq!(labels(DOG, "this.|"), own);
    assert_eq!(
        labels(DOG, "let dog = Dog(\"Rex\"); dog.|"),
        ["age", "bones", "greet", "speak"]
    );
    assert_eq!(labels(DOG, "base.|"), ["greet", "speak"]);
    // Where `is` has said so, a name has the members of that class.
    let asked = DOG.replace("dog.greet()", "(animal is Dog ? animal.| : 1)");
    assert_eq!(labels(&asked, "\"\""), ["age", "bones", "greet", "speak"]);
    // Without anything in front they are there as well.
    let words = labels(DOG, "return |;");
    for word in ["age", "bones", "greet", "speak", "base"] {
        assert!(words.iter().any(|label| label == word), "{word} {words:?}");
    }
    assert_eq!(
        labels(DOG, "return a|;")
            .iter()
            .filter(|label| *label == "age")
            .count(),
        1
    );
    let elsewhere = DOG.replace("dog.greet()", "|");
    assert!(!labels(&elsewhere, "\"\"").contains(&"base".to_owned()));
    let between = DOG.replace("    var bones", "    o|\n    var bones");
    let words = labels(&between, "\"\"");
    assert!(
        words.contains(&"override".to_owned()) && words.contains(&"open".to_owned()),
        "{words:?}"
    );
}

#[test]
fn a_replaced_function_is_renamed_in_every_class() {
    let source = DOG.replace('§', "age += 1; this.age += 1; base.speak()");
    let mut app = Analysis::new();
    app.set_file("m.hor", &source).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    for (name, count) in [("speak", 6), ("age", 3), ("greet", 3)] {
        let places = places(&source, name);
        assert_eq!(places.len(), count);
        for &(line, column) in &places {
            let at = hidl_services::analysis::Position::new(line, column + 1);
            let found = app.references("m.hor", at).unwrap();
            assert_eq!(found.len(), count, "{name} {line}:{column} {found:?}");
            let edit = app.rename("m.hor", at, "other").unwrap().expect("an edit");
            assert_eq!(edit.changes["m.hor"].len(), count);
        }
    }
    let call = places(&source, "dog.speak")[0];
    let at = hidl_services::analysis::Position::new(call.0, call.1 + 5);
    assert_eq!(app.goto("m.hor", at).unwrap().unwrap().range.start.line, 11);
    // A name that one of the classes has already isn't free for the others.
    let first = places(&source, "speak")[0];
    let at = hidl_services::analysis::Position::new(first.0, first.1);
    assert!(app.rename("m.hor", at, "bones").is_err());
}

const POINT: &str = "struct Point {
    x: int,
    y: int = x,
    /// Both at once.
    func sum(more: int = 0): int { return x + this.y + more; }
    func twice(): Point => Point { x: this.sum(), y: sum() };
}
func main() {
    let point = Point { x: 1 };
    let other = Point { x: point.x, y: 2 };
    §
}
";

#[test]
fn a_struct_has_its_functions_everywhere() {
    let own = ["sum", "twice", "x", "y"];
    for typed in ["point.|", "point.twice().|", "let a = [point]; a[0].|"] {
        assert_eq!(labels(POINT, typed), own, "{typed}");
    }
    let inside = POINT.replace("return x", "this.|; return x");
    assert_eq!(labels(&inside, ""), own);
    let words = labels(&POINT.replace("return x", "|; return x"), "");
    for word in ["x", "y", "sum", "twice", "this"] {
        assert!(words.iter().any(|label| label == word), "{word} {words:?}");
    }
    // Between the braces of a new struct `this` is still the one around them.
    assert_eq!(labels(&POINT.replace("this.sum()", "this.|"), ""), own);

    let source = POINT.replace('§', "point.sum(more: 1); other.twice().sum();");
    let mut app = Analysis::new();
    app.set_file("m.hor", &source).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    for (name, count) in [("sum", 5), ("twice", 2)] {
        let places = places(&source, name);
        assert_eq!(places.len(), count);
        for &(line, column) in &places {
            let at = hidl_services::analysis::Position::new(line, column + 1);
            let found = app.references("m.hor", at).unwrap();
            assert_eq!(found.len(), count, "{name} {line}:{column} {found:?}");
            let edit = app.rename("m.hor", at, "other").unwrap().expect("an edit");
            assert_eq!(edit.changes["m.hor"].len(), count);
        }
    }
    let after = source.find("point.sum(").unwrap() + "point.sum(".len();
    let at = app.position("m.hor", after).unwrap();
    let help = app.signature_help("m.hor", at).unwrap().unwrap();
    assert_eq!(help.signatures[0].label, "sum(more: int = 0): int");
    let at = app.position("m.hor", after - 2).unwrap();
    let hover = app.hover("m.hor", at).unwrap().unwrap();
    assert!(hover.documentation.unwrap_or_default().contains("Both at"));
}

#[test]
fn the_fields_of_a_struct_are_renamed_where_its_functions_use_them() {
    let source = POINT.replace('§', "print(point.y);");
    let mut app = Analysis::new();
    app.set_file("m.hor", &source).unwrap();
    let declared = app
        .position("m.hor", source.find("y: int").unwrap())
        .unwrap();
    let found = app.references("m.hor", declared).unwrap();
    let lines: Vec<_> = found.iter().map(|place| place.range.start.line).collect();
    assert_eq!(lines, [2, 4, 5, 9, 10]);
}

const SHAPES: &str = "open class Shape {
public:
    var side: float = 1.0;
    /// How much room there is.
    open area: float => side * side;
    title: text => { return \"a\"; };
}
class Round: Shape {
public:
    override area: float => base.area * 3.0;
}
struct Size {
    width: int,
    area: int => width * 2;
}
extend Shape { half: float => this.area / 2.0; }
func call(shape: Shape, round: Round, size: Size): float => shape.area + round.area;
func other(size: Size): int { let shape = Round(); § }
";

#[test]
fn what_is_worked_out_looks_like_a_field() {
    let own = ["area", "half", "side", "title"];
    assert_eq!(labels(SHAPES, "shape.|"), own);
    assert_eq!(labels(SHAPES, "size.|"), ["area", "width"]);
    assert_eq!(
        labels(&SHAPES.replace("base.area", "base.|"), ""),
        ["area", "half", "title"]
    );
    assert_eq!(labels(SHAPES, "shape.title.|"), labels(SHAPES, "\"\".|"));
    for (typed, ty) in [
        ("shape.are|", "float"),
        ("size.are|", "int"),
        ("shape.hal|", "float"),
    ] {
        let items = list(SHAPES, typed).1;
        let item = &items[0].candidate;
        assert_eq!(item.kind, CompletionKind::Field, "{item:?}");
        assert_eq!(item.detail.as_deref(), Some(ty), "{item:?}");
        // Nothing is written behind it.
        assert_eq!(item.insert_text, None);
    }
    let inside = SHAPES.replace("base.area", "|base.area");
    let words = labels(&inside, "\"\"");
    assert!(
        ["area", "side", "title", "half"]
            .iter()
            .all(|word| words.iter().any(|label| label == word)),
        "{words:?}"
    );

    let source = SHAPES.replace('§', "print(shape.title); return size.area;");
    let mut app = Analysis::new();
    app.set_file("m.hor", &source).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    let at = |place: &str, behind: usize| {
        app.position("m.hor", source.find(place).unwrap() + behind)
            .unwrap()
    };
    let hover = |place, behind| app.hover("m.hor", at(place, behind)).unwrap().unwrap();
    let area = hover("shape.area", 7);
    assert!(
        area.declaration
            .contains("open area: float => side * side;"),
        "{area:?}"
    );
    assert_eq!(
        area.documentation.as_deref(),
        Some("How much room there is.")
    );
    assert_eq!(hover("title", 1).declaration, "title: text");
    // The members of the two classes have one name, the one of the struct has another.
    for (place, behind, count) in [
        ("shape.area", 7, 6),
        ("base.area", 6, 6),
        ("size.area", 6, 2),
    ] {
        let edit = app
            .rename("m.hor", at(place, behind), "room")
            .unwrap()
            .expect("an edit");
        assert_eq!(edit.changes["m.hor"].len(), count, "{place}");
    }
    let symbols = format!("{:?}", app.document_symbols("m.hor").unwrap());
    assert_eq!(symbols.matches("kind: Property").count(), 4, "{symbols}");
}

const HEROES: &str = "open class Hero {
public:
    /// How many there can be.
    static let most: int = 3;
    static func make(name: text): Hero => Hero();
    var health: int = most;
    func other(): text { let _a = most; return \"\"; }
private:
    static var made: int = 0;
}
class Boss: Hero { public: static let size: int = 2; }
func at(hero: Hero) { § }
let all = Hero.most;
";

#[test]
fn a_class_has_its_static_members_and_an_object_has_the_others() {
    assert_eq!(labels(HEROES, "Hero.|"), ["make", "most"]);
    assert_eq!(labels(HEROES, "Boss.|"), ["size"]);
    assert_eq!(labels(HEROES, "hero.|"), ["health", "other"]);
    assert_eq!(labels(HEROES, "Hero.make(\"\").|"), ["health", "other"]);
    assert_eq!(labels(HEROES, "Hero.most.|"), ["to_fixed"]);
    let inside = HEROES.replace("let _a = most", "let a = Hero.|");
    assert_eq!(labels(&inside, ""), ["made", "make", "most"]);
    let words = labels(&HEROES.replace("let _a = most", "let a = m|"), "");
    for word in ["most", "make", "made"] {
        assert!(words.iter().any(|label| label == word), "{words:?}");
    }
    let words = labels(HEROES, "m|");
    for word in ["most", "make", "made", "Hero.most"] {
        assert!(words.iter().all(|label| label != word), "{words:?}");
    }
    let words = labels(
        &HEROES.replace("    var health", "    st|\n    var health"),
        "",
    );
    assert!(words.iter().any(|label| label == "static"), "{words:?}");

    let source = HEROES.replace('§', "print(Hero.make(\"\").health + Hero.most);");
    let mut app = Analysis::new();
    app.set_file("m.hor", &source).unwrap();
    assert_eq!(app.diagnostics("m.hor").unwrap(), []);
    let at = |place: &str, behind: usize| {
        app.position("m.hor", source.find(place).unwrap() + behind)
            .unwrap()
    };
    for (place, behind) in [
        ("Hero.most", 6),
        ("let _a = most", 10),
        ("static let most", 12),
    ] {
        let hover = app.hover("m.hor", at(place, behind)).unwrap().unwrap();
        assert_eq!(hover.declaration, "static let most: int = 3;", "{place}");
        assert_eq!(
            hover.documentation.as_deref(),
            Some("How many there can be.")
        );
        let edit = app
            .rename("m.hor", at(place, behind), "limit")
            .unwrap()
            .expect("an edit");
        assert_eq!(edit.changes["m.hor"].len(), 5, "{place}");
    }
    let edit = app
        .rename("m.hor", at("class Hero", 7), "Person")
        .unwrap()
        .expect("an edit");
    assert_eq!(edit.changes["m.hor"].len(), 8);
    let symbols = format!("{:?}", app.document_symbols("m.hor").unwrap());
    for name in ["most", "make", "made", "size"] {
        assert!(symbols.contains(&format!("name: \"{name}\"")), "{symbols}");
    }
}

/// Items to buy, with the mark in a function of the file.
const SHOP: &str = "enum Mood { calm, angry }
struct Item { name: text, price: int, sold: bool = false, mood: Mood }
class Shop {
public:
    var items: list<Item> = [];
    var takings: float = 0.0;
    func best(): Item? { null }
    func sell(what: Item, count: int, polite: bool = true) { }
}
func amount(of: Item): int => of.price;
func show(line: text, times: int = 1) { }
func main() {
    let shop = Shop();
    let word = \"abc\";
    let most = 3;
    let item = shop.items[0];
    §
    let below = 1;
}
";

/// The first `count` rows of the list in the order they have.
fn rows(typed: &str, count: usize) -> Vec<String> {
    let items = list(SHOP, typed).1.into_iter().take(count);
    items.map(|item| item.candidate.label).collect()
}

#[test]
fn the_parameter_of_a_short_function_has_the_members_of_an_item() {
    let fields = ["mood", "name", "price", "sold"];
    for typed in [
        "shop.items.filter(i => i.|);",
        "shop.items.filter(i => i.|)",
        "shop.items.map(i => i.|);",
        "shop.items.find(i => !i.|);",
        "shop.items.sort_by(i => -i.|);",
        "shop.items.filter(i => i.price > 2 && i.|);",
        "shop.items.filter((i) => i.|);",
        "shop.items.filter(i => i.sold).map(other => other.|);",
        "for (one, kept) in [(1, shop.items[0])] { kept.| }",
    ] {
        assert_eq!(labels(SHOP, typed), fields, "{typed}");
    }
    assert_eq!(
        rows("let free = shop.items.filter(i => i.|);", 1),
        ["sold"],
        "a test is wanted"
    );
}

#[test]
fn a_name_is_offered_where_it_is_there() {
    let has = |typed: &str, label: &str| labels(SHOP, typed).iter().any(|own| own == label);
    assert!(!has("let a = |;", "below"), "it is declared further down");
    assert!(!has("let a = |;", "a"), "it is being declared");
    assert!(has("let a = 1; let b = |;", "a"));
    assert!(has("let (a, b) = (1, 2); let c = |;", "b"));
    assert!(!has("let c = |; let (a, b) = (1, 2);", "b"));
    assert!(
        !has("let a = shop.items.map(i => i.price); let b = |;", "i"),
        "of another function"
    );
    assert!(has("let a = shop.items.map(i => |);", "i"));
    assert!(has("if (most > 2) { let b = |; }", "most"));
}

#[test]
fn what_is_wanted_comes_first() {
    for (typed, first) in [
        ("let count: int = |;", "most"),
        ("let line: text = |;", "word"),
        ("let one: Item = |;", "item"),
        ("let a = most + |;", "most"),
        ("let a = shop.items[|];", "most"),
        ("for i in 0..| { }", "most"),
        ("show(|);", "word"),
        ("shop.sell(item, |);", "most"),
        ("let one = Item { price: | };", "most"),
        ("let all: list<int> = [|];", "most"),
        ("let a: text = if most > 1 { | } else { word };", "word"),
    ] {
        let rows = rows(typed, 4);
        // The name of an argument may stand in between, and nothing else.
        assert_eq!(rows[0], first, "{typed} {rows:?}");
    }
    let place = |typed: &str, label: &str| {
        let items = list(SHOP, typed).1;
        items
            .iter()
            .position(|item| item.candidate.label == label)
            .unwrap()
    };
    let typed = "let count: int = |;";
    assert!(
        place(typed, "amount") < place(typed, "shop"),
        "it gives an int"
    );
    assert!(place(typed, "most") < place(typed, "word"));
}

#[test]
fn an_argument_can_be_given_by_its_name() {
    let names = |typed: &str| -> Vec<String> {
        let items = list(SHOP, typed).1.into_iter();
        let names = items.map(|item| item.candidate.label);
        names.filter(|name| name.ends_with(':')).collect()
    };
    assert_eq!(names("show(|);"), ["line:", "times:"]);
    assert_eq!(names("show(word, |);"), ["times:"], "the first is given");
    assert_eq!(names("show(times: 2, |);"), ["line:"]);
    assert_eq!(
        names("shop.sell(shop.items.filter((a, b)), |);"),
        ["count:", "polite:"]
    );
    assert!(
        names("math.pow(|);").is_empty(),
        "the library takes them by their order alone"
    );
}

#[test]
fn a_struct_is_filled_in() {
    let items = list(SHOP, "let one = Item { | };").1;
    let labels: Vec<_> = items
        .iter()
        .map(|item| item.candidate.label.as_str())
        .collect();
    assert_eq!(labels, ["Fill 3 fields", "name", "price", "mood", "sold"]);
    let written = |at: usize| items[at].candidate.insert_text.as_deref();
    assert_eq!(
        written(0),
        Some("name: ${1:\"\"}, price: ${2:0}, mood: ${3:}")
    );
    assert_eq!(written(1), Some("name: "));
    let there = list(SHOP, "let one = Item { na|: word };").1;
    assert_eq!(there[0].candidate.insert_text, None, "its colon is there");
    let rest = list(SHOP, "let one = Item { name: word, | };").1;
    assert_eq!(rest[0].candidate.label, "Fill 2 fields");
}

#[test]
fn the_library_puts_a_value_into_its_brackets() {
    let (app, items) = list(SHOP, "let loud = word.upp|;");
    let row = &items[0].candidate;
    assert_eq!(
        (row.label.as_str(), row.detail.as_deref()),
        ("upper", Some("(): text"))
    );
    let mut text = app.text("m.hor").unwrap().to_owned();
    let mut edits = row.additional_edits.clone();
    edits.push((
        items[0].replacement,
        row.insert_text.clone().unwrap().replace("$0", ""),
    ));
    edits.sort_by_key(|(range, _)| (range.start.line, range.start.character));
    for (range, new) in edits.into_iter().rev() {
        let at = |place| app.offset("m.hor", place).unwrap();
        text.replace_range(at(range.start)..at(range.end), &new);
    }
    assert!(text.contains("let loud = core.text.upper(word);"), "{text}");
    let first = list(SHOP, "shop.items.|;").1;
    let place = |label: &str| {
        first
            .iter()
            .position(|item| item.candidate.label == label)
            .unwrap()
    };
    assert!(place("sort_by") < place("concat"), "its own come first");
}

#[test]
fn an_engine_event_is_no_member_from_outside() {
    let mut app = Analysis::new();
    let files = [
        ("project.hor", "project { name: \"T\", namespace: T }\n"),
        ("scenes/a.scene.hor", "scene 3d\n"),
        (
            "prefabs/orb.prefab.hor",
            "prefab 3d\nentity Orb {\n  Walker walker { },\n}\n",
        ),
        (
            "scripts/w.hor",
            "namespace T;\nbehaviour Walker for prefabs.orb {\n    func stop(how: text): bool { true }\n    on \
             ready { }\n    on fixed_tick(dt) { me.walker. }\n}\nbehaviour Lone {\n    on ready { me.position. }\n}\n",
        ),
    ];
    for (path, text) in files {
        app.set_file(path, text).unwrap();
    }
    let after = |typed: &str| {
        let at = files[3].1.find(typed).unwrap() + typed.len();
        let at = app.position("scripts/w.hor", at).unwrap();
        app.completions("scripts/w.hor", at).unwrap()
    };
    let walker = after("me.walker.");
    let labels: Vec<_> = walker
        .iter()
        .map(|item| item.candidate.label.as_str())
        .collect();
    assert_eq!(labels, ["stop"]);
    assert_eq!(
        walker[0].candidate.detail.as_deref(),
        Some("(how: text): bool")
    );
    assert_eq!(
        after("me.position.").len(),
        3,
        "nothing has it yet, and the project is in 3D"
    );
}

#[test]
fn what_the_library_gives_has_members() {
    let fields = ["mood", "name", "price", "sold"];
    for typed in [
        "core.list.reverse(shop.items)[0].|;",
        "for one in core.list.slice(shop.items, 0, 2) { one.| }",
        "random.pick(shop.items).|;",
        "let by_name: map<text, Item> = {}; core.map.values(by_name)[0].|;",
    ] {
        assert_eq!(labels(SHOP, typed), fields, "{typed}");
    }
    assert_eq!(labels(SHOP, "core.text.split(word, \" \")[0].|;"), TEXT);
    assert_eq!(
        rows("let half = lerp(vec2(0, 0), vec2(2, 2), 0.5); half.|;", 2),
        ["x", "y"]
    );
}

#[test]
fn a_type_of_the_library_has_members() {
    let answer = ["body", "bytes", "headers", "json", "ok", "status"];
    for typed in [
        "http.get(\"u\").|;",
        "let answer = http.get(\"u\"); answer.|;",
        "let answer: HttpResponse = http.get(\"u\"); answer.|;",
    ] {
        assert_eq!(labels(SHOP, typed), answer, "{typed}");
    }
    assert_eq!(labels(SHOP, "for found in regex.find_all(\"a\", \"b\") { found.| }"), ["end", "start", "text"]);
    let request = "let server = http.listen(\"127.0.0.1:0\"); let asked = server.next_request(5); if asked != null { asked.| }";
    assert!(labels(SHOP, request).contains(&"respond".to_owned()));
    assert_eq!(labels(SHOP, "http.get(\"u\").body.|;"), TEXT);

    let (_, items) = list(SHOP, "let server = http.listen(\"127.0.0.1:0\"); server.next|");
    assert_eq!(items[0].candidate.detail.as_deref(), Some("(timeout_ms: int): HttpRequest?"));
    let (_, items) = list(SHOP, "let answer: HttpRes|");
    assert_eq!(items[0].candidate.label, "HttpResponse");

    let text = SHOP.replace('§', "let answer: HttpResponse = http.get(\"u\"); println(answer.status);");
    let mut app = Analysis::new();
    app.set_file("m.hor", &text).unwrap();
    let hover = |name: &str| {
        let at = app.position("m.hor", text.find(name).unwrap() + 1).unwrap();
        app.hover("m.hor", at).unwrap().unwrap()
    };
    assert_eq!(hover("status)").declaration, "status: int");
    assert!(hover("status)").documentation.unwrap().contains("404"));
    assert!(hover("HttpResponse").documentation.unwrap().contains("Response of a server."));
}
