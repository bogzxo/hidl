use hidl_services::analysis::{
    Analysis, AssetEntry, SEMANTIC_TOKEN_MODIFIERS, SEMANTIC_TOKEN_TYPES,
};

#[test]
fn tags_resolved_words_and_preserves_lexical_colors_for_unknown_words() {
    let mut analysis = Analysis::new();
    let path = "ui.layout.hor";
    let source = concat!(
        "func draw(value: int) { let frozen_value = value; return frozen_value; }\n",
        "let config = { missing_key: unknownCall(), world: world };\n",
        "let sprite = prefabs.hero; let bad = prefabs.unknown;\n",
        "let output = fs.read_text(\"asset\"); let duration = 12fr;",
    );
    analysis.set_file(path, source).unwrap();
    analysis.knowledge_mut().assets.push(AssetEntry {
        path: "hero.prefab.hor".into(),
        kind: "prefab".into(),
    });
    let tokens = analysis.semantic_tokens(path).unwrap();
    let token_at = |fragment: &str, offset| {
        let byte = source.find(fragment).unwrap() + offset;
        let pos = analysis.position(path, byte).unwrap();
        tokens
            .iter()
            .find(|token| token.line == pos.line && token.start == pos.character)
    };
    let assert_kind = |fragment, offset, kind, modifier: Option<&str>| {
        let token = token_at(fragment, offset).unwrap_or_else(|| {
            panic!("missing semantic token for {fragment:?} +{offset}; tokens={tokens:?}")
        });
        assert_eq!(SEMANTIC_TOKEN_TYPES[token.token_type as usize], kind);
        if let Some(modifier) = modifier {
            let bit = SEMANTIC_TOKEN_MODIFIERS
                .iter()
                .position(|&name| name == modifier)
                .unwrap();
            assert_ne!(token.modifiers & (1 << bit), 0);
        }
    };

    assert!(token_at("missing_key:", 0).is_none());
    assert!(token_at("unknownCall(", 0).is_none());
    assert!(token_at("world: world", 0).is_none());
    assert!(token_at("prefabs.unknown", "prefabs.".len()).is_none());
    assert_kind("draw(", 0, "function", Some("declaration"));
    assert_kind("value:", 0, "parameter", None);
    assert_kind(
        "return frozen_value",
        "return ".len(),
        "variable",
        Some("readonly"),
    );
    assert_kind(
        "world: world",
        "world: ".len(),
        "variable",
        Some("worldScope"),
    );
    assert_kind("prefabs.hero", "prefabs.".len(), "prefab", None);
    assert_kind("fs.read_text", "fs.".len(), "function", None);
    assert_kind("12fr", 0, "unit", None);
}

#[test]
fn once_and_when_are_colored_where_they_are_words() {
    let mut analysis = Analysis::new();
    let source = "once func open() { }\nfunc f(n: int) {\n    once n > 1 { open(); }\n    when n > 1 { open(); }\n    let once = 1;\n    \
                  let when = once + 1;\n    print(when);\n}\nclass Lamp {\n    var change: int = 1;\n    on change change { println(this.change); }\n    \
                  func set() { this.change = 2; }\n}\nfunc g() { Lamp(); }\n";
    analysis.set_file("m.hor", source).unwrap();
    assert!(analysis.diagnostics("m.hor").unwrap().is_empty());
    let tokens = analysis.semantic_tokens("m.hor").unwrap();
    let kind = |fragment: &str, offset: usize| {
        let at = analysis.position("m.hor", source.find(fragment).unwrap() + offset).unwrap();
        let token = tokens.iter().find(|token| token.line == at.line && token.start == at.character);
        token.map(|token| SEMANTIC_TOKEN_TYPES[token.token_type as usize])
    };
    for (fragment, offset, wanted) in [
        ("once func", 0, "keyword"),
        ("once n", 0, "keyword"),
        ("when n", 0, "keyword"),
        ("once = 1", 0, "variable"),
        ("when = once", 0, "variable"),
        ("= once +", 2, "variable"),
        ("(when)", 1, "variable"),
        ("on change change", 3, "keyword"),
        // As the variables of a class are everywhere.
        ("on change change", 10, "variable"),
    ] {
        assert_eq!(kind(fragment, offset), Some(wanted), "{fragment}");
    }
    // Behind a dot the editor colors it, as every other member.
    assert_eq!(kind("this.change =", 5), None);
}

/// `test`, `assert` and `type` are words of the language only where a test, an `assert` or a type alias begins.
#[test]
fn the_words_of_tests_and_aliases_are_colored_where_they_are_words() {
    let mut analysis = Analysis::new();
    let source = "type Id = int;\ntest \"an id\" {\n    let type: Id = 3;\n    assert type == 3, \"no\";\n}\nfunc f(test: int, assert: int): int => test + assert;\nprint(f(1, 2));\n";
    analysis.set_file("m.hor", source).unwrap();
    assert_eq!(analysis.diagnostics("m.hor").unwrap(), []);
    let tokens = analysis.semantic_tokens("m.hor").unwrap();
    for (fragment, offset, wanted) in [
        ("type Id", 0, "keyword"),
        ("test \"", 0, "keyword"),
        ("assert type", 0, "keyword"),
        ("assert type", 7, "variable"),
        ("let type", 4, "variable"),
        ("(test", 1, "parameter"),
        ("+ assert", 2, "parameter"),
    ] {
        let at = analysis.position("m.hor", source.find(fragment).unwrap() + offset).unwrap();
        let token = tokens.iter().find(|token| token.line == at.line && token.start == at.character);
        assert_eq!(token.map(|token| SEMANTIC_TOKEN_TYPES[token.token_type as usize]), Some(wanted), "{fragment}");
    }
}

#[test]
fn what_the_inspector_shows_has_a_color_of_its_own() {
    let mut analysis = Analysis::new();
    let source = "component Lamp { glow: float = 2 }\nstruct Bulb { watts: int = 40 }\n";
    analysis.set_file("lamp.hor", source).unwrap();
    let tokens = analysis.semantic_tokens("lamp.hor").unwrap();
    let bit = SEMANTIC_TOKEN_MODIFIERS.iter().position(|&name| name == "exported").unwrap();
    let is_shown = |name: &str| {
        let at = analysis.position("lamp.hor", source.find(name).unwrap()).unwrap();
        let token = tokens.iter().find(|token| token.line == at.line && token.start == at.character);
        let token = token.unwrap_or_else(|| panic!("{name} has no color: {tokens:?}"));
        token.modifiers & (1 << bit) != 0
    };
    assert!(is_shown("glow"));
    assert!(!is_shown("watts"));
}

#[test]
fn to_is_colored_between_the_ends_of_a_range() {
    let mut analysis = Analysis::new();
    let source = "func f(to: int, xs: list<int>): int {\n    for i in 1 to 6 { print(i); }\n    let part = xs[0 to to];\n    part.length + to\n}\n";
    analysis.set_file("m.hor", source).unwrap();
    assert!(analysis.diagnostics("m.hor").unwrap().is_empty());
    let tokens = analysis.semantic_tokens("m.hor").unwrap();
    let kind = |fragment: &str, offset: usize| {
        let at = analysis.position("m.hor", source.find(fragment).unwrap() + offset).unwrap();
        let token = tokens.iter().find(|token| token.line == at.line && token.start == at.character);
        token.map(|token| SEMANTIC_TOKEN_TYPES[token.token_type as usize])
    };
    for (fragment, offset, wanted) in
        [("to: int", 0, "parameter"), ("to 6", 0, "keyword"), ("to to", 0, "keyword"), ("to to", 3, "parameter"), ("+ to", 2, "parameter")]
    {
        assert_eq!(kind(fragment, offset), Some(wanted), "{fragment} {offset}");
    }
}
