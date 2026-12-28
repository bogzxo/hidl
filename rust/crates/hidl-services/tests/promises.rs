//! `requires`, `ensures` and `invariant` in an editor: where they are offered, what stands behind them, and what is said
//! about them.
use hidl_services::{
    Analysis,
    analysis::{Position, SEMANTIC_TOKEN_TYPES},
};

const PURSE: &str = "/// What somebody has.
class Purse { public:
    var gold: int = 10;
    var is_open: bool = false;
    invariant this.gold >= 0 when this.is_open;
    /// Takes the price out.
    func pay(price: int, tip: int = 0): int
        requires price > 0
        requires tip < price when tip != 0
        ensures result == old(this.gold) - price - tip
    {
        this.gold -= price + tip;
        return this.gold;
    }
    func name_of(id: int?): text requires id != null ensures result.length > 0 => $\"{id}\";
}
func buys(purse: Purse) { purse.pay(3, tip: 1); }
";

/// What is offered at the `|` of `typed`, which stands where `source` has its `§`.
fn offered(source: &str, typed: &str) -> Vec<String> {
    let caret = source.find('§').unwrap() + typed.find('|').unwrap();
    let text = source.replace('§', &typed.replace('|', ""));
    let mut app = Analysis::new();
    app.set_file("m.hor", text).unwrap();
    let all = app.completions("m.hor", app.position("m.hor", caret).unwrap()).unwrap();
    all.into_iter().map(|item| item.candidate.label).collect()
}

fn purse() -> Analysis {
    let mut app = Analysis::new();
    app.set_file("m.hor", PURSE).unwrap();
    app
}

fn at(app: &Analysis, around: &str, text: &str) -> Position {
    let from = PURSE.find(around).unwrap();
    app.position("m.hor", from + around.find(text).unwrap() + 1).unwrap()
}

#[test]
fn nothing_is_wrong_with_the_purse() {
    assert_eq!(purse().diagnostics("m.hor").unwrap(), []);
}

/// The words of a rule are offered where one can stand, and only there.
#[test]
fn a_rule_is_offered_behind_the_head_of_a_function() {
    let class = "class Purse { public:\n    var gold: int = 1;\n    §\n}\n";
    let top = "var most: int = 3;\n§\n";
    for source in [class, top] {
        for typed in ["func f(n: int) |", "func f(n: int): int |", "func f(n: int): int\n        |", "func f(n: int) requires n > 0 |", "func f(n: int)\n    requires n > 0\n    |"] {
            let all = offered(source, typed);
            assert!(["requires", "ensures"].iter().all(|word| all.iter().any(|label| label == word)), "{typed}: {all:?}");
            assert_eq!(all.iter().any(|label| label == "when"), typed.contains("requires"), "{typed}: {all:?}");
        }
        for typed in ["func f(n: int |", "func f(n: int) { return; |", "func f(n: int): int => n |", "|", "let a = 3 |"] {
            let all = offered(source, typed);
            assert!(!all.iter().any(|label| label == "requires"), "{typed}: {all:?}");
        }
    }
    let twice = offered(class, "func f(n: int) requires n > 0 when n != 3 |");
    assert!(!twice.contains(&"when".to_owned()) && twice.contains(&"ensures".to_owned()), "{twice:?}");
    // Below the rules comes the body, where a statement begins.
    let body = offered(class, "func f(n: int)\n        requires n > 0\n    {\n        |\n    }");
    assert!(["return", "let", "n", "this"].iter().all(|word| body.iter().any(|label| label == word)), "{body:?}");
}

#[test]
fn an_invariant_is_offered_beside_the_fields() {
    for source in ["class Purse { public:\n    var gold: int = 1;\n    §\n}\n", "struct Span { from: int, §, to: int }\n", "component Health { most: int = 3, § }\n", "behaviour Door { var open: float = 0.0;\n    §\n}\n"] {
        assert!(offered(source, "|").contains(&"invariant".to_owned()), "{source}");
    }
    for source in ["enum Mood { calm, § }\n", "§\n", "func f() { § }\n"] {
        assert!(!offered(source, "|").contains(&"invariant".to_owned()), "{source}");
    }
}

/// In the condition stands what the function has, and behind `ensures` also what it gives.
#[test]
fn the_condition_of_a_rule_knows_its_names() {
    let class = "class Purse { public:\n    var gold: int = 1;\n    §\n}\n";
    let has = |typed: &str, wanted: &[&str]| {
        let all = offered(class, typed);
        assert!(wanted.iter().all(|word| all.iter().any(|label| label == word)), "{typed}: {all:?}");
        all
    };
    for typed in ["func f(price: int) requires | { }", "func f(price: int): int\n        requires |\n    { return 1; }", "func f(price: int) requires price > 0 when | { }"] {
        let all = has(typed, &["price", "this"]);
        assert!(["result", "old", "return", "requires"].iter().all(|word| all.iter().all(|label| label != word)), "{typed}: {all:?}");
    }
    has("func f(price: int): int ensures | { return 1; }", &["price", "this", "result", "old"]);
    has("func f(price: int): int ensures result > 0 when | { return 1; }", &["price", "this", "result", "old"]);
    has("func f(price: int): int ensures max(| { return 1; }", &["price", "this", "result", "old"]);
    has("func f(price: int): text ensures result.| { return \"\"; }", &["length", "trim"]);
    has("func f(price: int): int ensures old(this.|) > 0 { return 1; }", &["gold"]);
    has("invariant this.|;", &["gold"]);
    has("func f(name: text?) requires name != null requires name.| { }", &["length", "trim"]);
}

#[test]
fn hover_shows_the_rules_and_says_what_they_are_for() {
    let app = purse();
    let hover = |around: &str, text: &str| app.hover("m.hor", at(&app, around, text)).unwrap().unwrap_or_else(|| panic!("{around}"));
    let pay = hover("purse.pay(3", "pay");
    assert!(pay.declaration.starts_with("func pay(price: int, tip: int = 0): int") && pay.declaration.ends_with("- price - tip"), "{}", pay.declaration);
    assert_eq!(pay.documentation.as_deref(), Some("Takes the price out."));
    let named = hover("func name_of", "name_of");
    assert!(named.declaration.ends_with("ensures result.length > 0"), "{}", named.declaration);
    for (around, word, says) in [
        ("requires price", "requires", "before the function runs"),
        ("ensures result ==", "ensures", "after the function has run"),
        ("invariant this", "invariant", "true for each object"),
        ("when tip", "when", "The rule only applies if this condition is true, for example"),
        ("when this.is_open", "when", "The rule only applies if this condition is true, for example"),
        ("old(this", "old", "before the function ran"),
    ] {
        let hover = hover(around, word);
        assert_eq!(hover.name, word);
        assert!(hover.documentation.as_deref().unwrap_or_default().contains(says), "{around} {:?}", hover.documentation);
    }
    let result = hover("result == old", "result");
    assert_eq!((result.declaration.as_str(), result.documentation.as_deref()), ("result: int", Some("The result of `pay`.")));
    assert_eq!(hover("result.length", "result").declaration, "result: text");
    let to = app.goto("m.hor", at(&app, "result == old", "result")).unwrap().expect("the function");
    assert_eq!(to.range.start.line, 6);
}

/// A rule is renamed with what it names, and its own words have no other name.
#[test]
fn what_a_rule_names_is_renamed_with_it() {
    let app = purse();
    for (around, text, count) in [("price: int", "price", 5), ("tip < price", "tip", 6), ("- price", "price", 5), ("this.gold >= 0", "gold", 5)] {
        let edit = app.rename("m.hor", at(&app, around, text), "sum").unwrap().unwrap_or_else(|| panic!("{around}"));
        assert_eq!(edit.changes["m.hor"].len(), count, "{around}");
    }
    for (around, text) in [("result == old", "result"), ("old(this", "old"), ("requires price", "requires")] {
        let place = at(&app, around, text);
        assert!(app.prepare_rename("m.hor", place).unwrap().is_none(), "{text}");
        assert!(app.rename("m.hor", place, "sum").unwrap().is_none(), "{text}");
    }
}

#[test]
fn the_words_of_a_rule_have_their_colors() {
    let source = "func half(n: int): int requires n % 2 == 0 when n != 3 ensures result == old(n) => n / 2;\n\
                  class A { public: var requires = 1; invariant this.requires > 0; }\nfunc old(result: int): int => result;\n";
    let mut app = Analysis::new();
    app.set_file("m.hor", source).unwrap();
    let tokens = app.semantic_tokens("m.hor").unwrap();
    for (fragment, offset, wanted) in [
        ("requires n", 0, "keyword"),
        ("when n", 0, "keyword"),
        ("ensures", 0, "keyword"),
        ("result ==", 0, "variable"),
        ("old(n)", 0, "function"),
        ("old(n)", 4, "parameter"),
        ("invariant", 0, "keyword"),
        ("=> result", 3, "parameter"),
    ] {
        let place = app.position("m.hor", source.find(fragment).unwrap() + offset).unwrap();
        let token = tokens.iter().find(|token| token.line == place.line && token.start == place.character);
        assert_eq!(token.map(|token| SEMANTIC_TOKEN_TYPES[token.token_type as usize]), Some(wanted), "{fragment} {offset}");
    }
    // Behind `this.` it is the name of a field, and those have the color of plain text.
    let field = app.position("m.hor", source.find("this.requires").unwrap() + 5).unwrap();
    assert!(!tokens.iter().any(|token| token.line == field.line && token.start == field.character));
}
