use hidl_syntax::{Ast, Document, NodeId, NodeKind as N, ParseOptions, TokenKind as K, lex, parse, spoken};

const FULL: ParseOptions = ParseOptions {
    retain_trivia: true,
};

fn clean(src: &str) -> Ast {
    let result = parse(src, FULL);
    assert!(result.errors.is_empty(), "{src:?} {:?}", result.errors);
    std::sync::Arc::unwrap_or_clone(result.ast)
}

#[test]
fn lexical_distinctions_and_non_normalized_text() {
    let src = "1 1.0 1e3 2.5E-1 2em 8ms 9% 9 % 2 1..4 1.2.3 ... 0x123456 764x28 0x10 50_000px";
    let t = lex(src, ParseOptions::default());
    assert!(t.errors.is_empty());
    assert_eq!(
        t.tokens.iter().map(|t| t.kind).collect::<Vec<_>>(),
        [
            K::Decimal,
            K::Real,
            K::Real,
            K::Real,
            K::Measure,
            K::Measure,
            K::Measure,
            K::Decimal,
            K::Punctuation,
            K::Decimal,
            K::Decimal,
            K::Punctuation,
            K::Decimal,
            K::Version,
            K::Punctuation,
            K::Hex,
            K::Size,
            K::Hex,
            K::Measure,
            K::Eof
        ]
    );
    for bad in ["1e+", "4f", "0x_", "1__2", "12abc", "0x1g", "1._", "01x2"] {
        let result = lex(bad, FULL);
        if bad == "1._" {
            assert_eq!(result.tokens[0].kind, K::Decimal);
            assert_eq!(result.tokens[1].kind, K::Punctuation);
        } else {
            assert_eq!(result.errors[0].code, "L002", "{bad}");
            assert_eq!(result.errors[0].span.text(bad), Some(bad));
        }
    }
    let text = r#"let s = "é é \u{1f980}";"#;
    let ast = clean(text);
    assert_eq!(
        ast.tokens
            .iter()
            .map(|t| t.span.text(text).unwrap())
            .collect::<String>(),
        text
    );
    for bad in [
        r#""\u{d800}""#,
        r#""\u{110000}""#,
        r#""\u{}""#,
        r#"$"unmatched }""#,
    ] {
        assert_eq!(lex(bad, FULL).errors[0].code, "L003");
    }
}

#[test]
fn numeric_diagnostics_locate_the_fault_after_edits() {
    let mut doc = Document::new("x\n9__8 0x 12ticks 1.2.4_294_967_296 4294967295.0.0");
    for prefix in ["long", "x"] {
        let end = doc.source().find('\n').unwrap();
        let stats = doc.edit(0..end, prefix).unwrap();
        assert_eq!(stats.reused_suffix, 1);
        let src = doc.source();
        let got = doc.lexed(FULL);
        assert_eq!(got, lex(src, FULL));
        assert_eq!(got.errors.len(), 4);
        for (diag, (token, offset, bad)) in got.errors.iter().zip([
            ("9__8", 2, "_"),
            ("0x", 2, ""),
            ("12ticks", 2, "t"),
            ("1.2.4_294_967_296", 16, "6"),
        ]) {
            assert_eq!(diag.code, "L002");
            assert_eq!(diag.severity, hidl_syntax::Severity::Error);
            assert_eq!(diag.span.text(src), Some(token));
            let fault = diag.related().next().unwrap();
            assert_eq!(fault.start, diag.span.start + offset);
            assert_eq!(fault.text(src), Some(bad));
        }
    }
}

#[test]
fn documentation_follows_annotations_and_stops_at_blank_lines() {
    let src = "\u{feff}/// Person\r\n@reflect\r\nstruct Person {\r\n    /// One\r\n    /// Two\r\n    value: int in 0 to 4,\r\n    /// Detached\r\n\r\n    other: int\r\n}";
    let ast = clean(src);
    let docs = |name| {
        let i = ast
            .nodes
            .iter()
            .position(|n| {
                matches!(n.kind, N::Shape | N::Field)
                    && n.name.and_then(|s| s.text(src)) == Some(name)
            })
            .unwrap();
        ast.documentation(i, src)
    };
    assert_eq!(docs("Person").as_deref(), Some("Person"));
    assert_eq!(docs("value").as_deref(), Some("One\nTwo"));
    assert!(docs("other").is_none());
    assert_eq!(
        ast.tokens
            .iter()
            .filter(|t| t.kind == K::DocComment)
            .count(),
        4
    );
}

#[test]
fn precedence_associativity_and_postorder() {
    let src = "let x = a + b * c < d <= e && f ?? g ?? h;";
    let ast = clean(src);
    let child = |id: usize, i: usize| ast.nodes[id].children[i];
    let op = |id: usize| ast.nodes[id].operator.unwrap().text(src).unwrap();
    let first = child(child(ast.root, 0), 0);
    assert_eq!(op(first), "??");
    assert_eq!(op(child(first, 1)), "??");
    let conjunction = child(first, 0);
    assert_eq!(op(conjunction), "&&");
    let chain = child(conjunction, 0);
    assert_eq!(ast.nodes[chain].kind, N::CompareChain);
    assert_eq!(ast.nodes[chain].children.len(), 3);
    let sum = child(chain, 0);
    assert_eq!(op(sum), "+");
    assert_eq!(op(child(sum, 1)), "*");
}

#[test]
fn nested_interpolation_and_contextual_punctuation() {
    let src = r#"let out = $"{{{new { x: $"[{f("}")}]" }.x}}}";
let grid: list<map<text, int>>=[];
let a: list<int>=[];
let matrix: list<Pair> = table { | key | value || 1 | (x || y) || 2 | false | };
let mid = group[1..^1];
let f = (v: int) => v > 0 ? v : -v;
let guard = match x { yes when ready => 1, _ => 0 };
let options = new { for: 4, if: true };
"#;
    let ast = clean(src);
    for (kind, count) in [
        (N::Interpolation, 2),
        (N::Hole, 2),
        (N::Row, 2),
        (N::Lambda, 1),
        (N::Slice, 1),
        (N::Conditional, 1),
        (N::Switch, 1),
    ] {
        assert_eq!(
            ast.nodes.iter().filter(|n| n.kind == kind).count(),
            count,
            "{kind:?}"
        );
    }
}

#[test]
fn layout_staging_and_syntactic_faults() {
    let ast = clean(
        "layout\n@preview { text: \"ok\" }\npanel root { label heading { $., bold }, if active { wrap }, on open => show() }",
    );
    let root = &ast.nodes[ast.nodes[ast.root].children[1]];
    assert_eq!(root.kind, N::Layout);
    assert_eq!(ast.nodes[root.children[0]].kind, N::Annotation);
    assert_eq!(ast.nodes[root.children[1]].kind, N::Construction);
    for (src, code) in [
        ("let if = 1;", "P003"),
        ("layout\npanel a {} panel b {}", "P004"),
        ("continue;", "P005"),
        ("let missing = ; let retained = 2;", "P003"),
    ] {
        assert!(
            parse(src, FULL).errors.iter().any(|d| d.code == code),
            "{src}"
        );
    }
}

#[test]
fn required_elements_and_relation_boundaries() {
    clean(
        "using Example.{one, two,}; let (a, b): (int, int) = (1, 2); let test: func(): bool = () => a in b && c in d;",
    );
    clean("expects { @hidden count: int = 1, }");
    for src in [
        "using Example.;",
        "import {} from \"file\";",
        "expects {}",
        "let x: (int) = 1;",
        "let x: func int = 1;",
        "let (a) = pair;",
        "let [] = items;",
        "let x = match value {};",
        "let x = a in b in c;",
    ] {
        assert!(
            parse(src, FULL).errors.iter().any(|e| e.code == "P003"),
            "{src}"
        );
    }
}

#[test]
fn missing_initializer_preserves_next_declaration_and_enclosing_closer() {
    for src in [
        "let broken = \nlet next = 2;",
        "func f() { let broken = } let next = 2;",
    ] {
        let parsed = parse(src, FULL);
        assert_eq!(parsed.errors.len(), 1, "{src}: {:?}", parsed.errors);
        assert_eq!(parsed.errors[0].code, "P003");
        let ast = parsed.ast;
        let last = &ast.nodes[*ast.nodes[ast.root].children.last().unwrap()];
        assert_eq!(last.kind, N::Let);
        assert_eq!(last.name.unwrap().text(src), Some("next"));
    }
}

#[test]
fn a_value_that_is_none_is_named_and_no_comma_is_missed_before_it() {
    for src in ["let keys = { a: func, b: 2 };", "let keys = { a: return, b: 2 };", "struct P { x: ) , y: int }"] {
        let first = parse(src, FULL).errors.into_iter().min_by_key(|error| error.span.start).expect(src);
        let place = src.find(": ").expect(src) + 2;
        assert_eq!((first.code, first.span.start), ("P003", place), "{src}: {first:?}");
    }
    let parsed = parse("let keys = { a: func, b: 2 };", FULL);
    assert_eq!(parsed.errors.len(), 1, "{:?}", parsed.errors);
}

#[test]
fn incremental_nested_modes_carry_through_physical_lines() {
    let src = "let s = $\"{f(\r\n  /* start\n  more */\n  $\"{3}\")}\";\rlet ready = true;\n";
    let mut doc = Document::new(src);
    assert!(doc.parse(FULL).errors.is_empty());
    for (from, to) in [
        ("more", "🌍"),
        ("*/", "* "),
        ("* ", "*/"),
        ("{3}", "{{3}}"),
        ("\r\n", "\r"),
        ("\r", "\r\n"),
    ] {
        let i = doc.source().find(from).unwrap();
        doc.edit(i..i + from.len(), to).unwrap();
        assert_eq!(doc.lexed(FULL), lex(doc.source(), FULL));
        assert_eq!(doc.parse(FULL), parse(doc.source(), FULL));
    }
}

#[test]
fn world_documents_preserve_v2_entity_trees_and_overrides() {
    let scene = r#"
scene 2d
entity Parent: prefabs.player {
    x: 3,
    Sprite2D sprite { visible: true },
    sprite.color: 0xa99bff,
    remove shadow,
    on clicked => activate(),
    entity Child {
        Sprite2D sprite { visible: false }
    }
}
"#;
    let ast = clean(scene);
    assert_eq!(ast.source(), scene);
    let nodes = &ast.nodes;
    let header = &nodes[nodes[ast.root].children[0]];
    assert_eq!(header.kind, N::Scene);
    let parent = &nodes[header.children[0]];
    assert_eq!(parent.kind, N::Entity);
    assert_eq!(
        nodes[parent.children[0]].span.text(scene),
        Some("prefabs.player")
    );
    let body = &nodes[parent.children[1]];
    assert_eq!(
        body.children
            .iter()
            .map(|&node| nodes[node].kind)
            .collect::<Vec<_>>(),
        [
            N::Property,
            N::Construction,
            N::Property,
            N::Remove,
            N::Handler,
            N::Entity
        ]
    );
    let path = &nodes[nodes[body.children[2]].children[0]];
    assert_eq!(path.span.text(scene), Some("sprite.color"));
    assert_eq!(
        nodes[body.children[3]].name.unwrap().text(scene),
        Some("shadow")
    );

    // The file has the name, and nothing stands around what is in it.
    for (wrapped, at) in [
        ("prefab 2d Player { entity Root { entity Child { Transform pose {} } } }", "Player"),
        ("scene 3d { entity Camera {}, entity Lamp {} }", "{"),
    ] {
        let errors = parse(wrapped, FULL).errors;
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].span.text(wrapped), Some(at));
        assert!(errors[0].message.contains("`. The content starts in the next line"), "{errors:?}");
    }
    for header in ["prefab 2d", "prefab 3d", "scene 3d", "scene 2d"] {
        let source = format!("{header}\nentity Root {{ position: (0, 1, 0) }}");
        let ast = clean(&source);
        let root = &ast.nodes[ast.nodes[ast.root].children[0]];
        assert_eq!(
            root.kind,
            if header.starts_with("scene") {
                N::Scene
            } else {
                N::Prefab
            },
            "{header}"
        );
        assert_eq!(ast.nodes[root.children[0]].kind, N::Entity, "{header}");
    }
    let bad = "prefab 2d entity Root { Sprite sprite {}, entity sprite {} }";
    let errors = parse(bad, FULL).errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].span.text(bad), Some("sprite"));
}

#[test]
fn a_world_document_may_name_its_namespace() {
    for header in ["prefab 2d", "scene 3d"] {
        for rest in [
            "entity Root { position: (0, 1) }",
            "settings { gravity: 9.8 }\nentity Root {}",
        ] {
            let source = format!("{header}\nnamespace game.player;\n{rest}");
            let ast = clean(&source);
            let root = &ast.nodes[ast.nodes[ast.root].children[0]];
            let kinds: Vec<_> = root.children.iter().map(|&n| ast.nodes[n].kind).collect();
            assert_eq!(kinds[0], N::Namespace, "{source}");
            assert_eq!(kinds.last(), Some(&N::Entity), "{source}");
            let path = ast.nodes[root.children[0]].children[0];
            assert_eq!(ast.nodes[path].span.text(&source), Some("game.player"));
        }
    }
    let twice = "prefab 2d\nnamespace a;\nnamespace b;\nentity Root {}";
    assert!(!parse(twice, FULL).errors.is_empty());
}

#[test]
fn names_of_a_world_document_can_be_in_quotes() {
    let source = r#"scene 3d
entity Hero : "prefabs/player.prefab.hor" { position: (0, 1, 0) }
entity "My Thing" {
    BlockShape3D "the \"block\"" { size: (1, 2, 1) },
    "Left Arm".position: (1, 0, 0),
    body."mass": 3,
    remove "Old Hat",
    entity "Left Arm" : prefabs.arm {}
}
"#;
    let ast = clean(source);
    let find = |kind| {
        let nodes = ast.nodes.iter().filter(move |n| n.kind == kind);
        nodes
            .map(|n| n.name.and_then(|s| s.text(source)).map(spoken))
            .collect::<Vec<_>>()
    };
    let named = |names: &[&'static str]| names.iter().map(|&n| Some(n.into())).collect::<Vec<_>>();
    assert_eq!(find(N::Entity), named(&["Hero", "Left Arm", "My Thing"]));
    assert_eq!(find(N::Construction), named(&["the \"block\""]));
    assert_eq!(find(N::Remove), named(&["Old Hat"]));
    let of = |kind| {
        let nodes = ast.nodes.iter().filter(move |n| n.kind == kind);
        nodes
            .map(|n| n.span.text(source).unwrap())
            .collect::<Vec<_>>()
    };
    assert!(of(N::Literal).contains(&"\"prefabs/player.prefab.hor\""));
    let paths = [
        "position",
        "size",
        "\"Left Arm\".position",
        "body.\"mass\"",
        "prefabs.arm",
    ];
    assert_eq!(of(N::Path), paths);

    for (bad, code) in [
        // The same name twice, once in quotes.
        ("scene 2d entity Hero {} entity \"Hero\" {}", "P004"),
        ("scene 2d entity \"\" {}", "P003"),
        ("scene 2d entity Hero : \"\" {}", "P003"),
        ("scene 2d entity Hero : 3 {}", "P003"),
        ("scene 2d entity $\"a\" {}", "P003"),
        // Scripts have names without quotes.
        ("class \"My Thing\" {}", "P003"),
        ("let x = a.\"b\";", "P003"),
    ] {
        assert!(
            parse(bad, FULL).errors.iter().any(|e| e.code == code),
            "{bad}"
        );
    }
    // One mistake, one message.
    for bad in [
        "scene 2d entity \"\" { position: (0, 1) } entity Next {}",
        "scene 2d entity Hero : \"\" { position: (0, 1) }",
        "scene 2d entity Hero { remove \"\", position: (0, 1) }",
    ] {
        let errors = parse(bad, FULL).errors;
        assert_eq!(errors.len(), 1, "{bad}: {errors:?}");
        assert_eq!(errors[0].span.text(bad), Some("\"\""));
    }
    let inside = [
        ("scene 2d entity Hero { remove Arm.hand, position: (0, 1) }", "Arm.hand", "entity Arm { remove hand, }"),
        ("scene 2d entity Hero { remove \"Left Arm\".Hand.ring }", "\"Left Arm\".Hand.ring", "entity \"Left Arm\" { entity Hand { remove ring, } }"),
    ];
    for (bad, place, right) in inside {
        let errors = parse(bad, FULL).errors;
        assert_eq!(errors.len(), 1, "{bad}: {errors:?}");
        assert_eq!(errors[0].span.text(bad), Some(place));
        assert_eq!(errors[0].message, format!("Use `{right}` instead of `remove {place}`"));
    }
}

/// The text after every fix that is offered, and what was said.
fn fixed(source: &str) -> (String, Vec<&'static str>) {
    let mut errors = parse(source, FULL).errors;
    errors.sort_by_key(|e| e.span.start);
    let codes = errors.iter().map(|e| e.code).collect();
    let mut text = source.to_owned();
    for error in errors.iter().rev() {
        let (_, new) = error.fix().unwrap_or_else(|| panic!("{source}: {error:?}"));
        text.replace_range(error.span.start..error.span.end, new);
    }
    clean(&text);
    (text, codes)
}

#[test]
fn data_has_commas_and_code_has_semicolons() {
    for (bad, good) in [
        (
            "scene 2d\nentity A {\n  position: (0, 1) // here\n  B b { c: 1 d: 2 }\n  tag: x\n}",
            "scene 2d\nentity A {\n  position: (0, 1), // here\n  B b { c: 1, d: 2 },\n  tag: x\n}",
        ),
        (
            "scene 2d\nentity A { entity B {} entity C {}; remove d }",
            "scene 2d\nentity A { entity B {}, entity C {}, remove d }",
        ),
        (
            "scene 2d;\nentity A {},\nentity B {}",
            "scene 2d\nentity A {}\nentity B {}",
        ),
        ("struct A { a: int; b: int }", "struct A { a: int, b: int }"),
        ("enum A { a; b }", "enum A { a, b }"),
        (
            "layout\npanel root { label a {} label b {} }",
            "layout\npanel root { label a {}, label b {} }",
        ),
        (
            "project { name: \"a\" version: 1.0.0 }",
            "project { name: \"a\", version: 1.0.0 }",
        ),
        (
            "class A { var a: int = 1, let b: int = 2\n}",
            "class A { var a: int = 1; let b: int = 2;\n}",
        ),
        (
            "func a() { b(), c()\n\n    d() }",
            "func a() { b(); c();\n\n    d() }",
        ),
    ] {
        let (text, codes) = fixed(bad);
        assert_eq!(text, good);
        assert!(codes.iter().all(|&c| c == "P002"), "{bad}: {codes:?}");
    }
    // A function of a struct is code, and only its fields are data.
    clean("struct A { a: int, func b(): int { 1 } thread func c(): int => 2; func e() { } f: int }");
    let (text, codes) = fixed("struct A { a: int, func b(): int { 1 }, func c(): int => 2, f: int }");
    assert_eq!(text, "struct A { a: int, func b(): int { 1 } func c(): int => 2; f: int }");
    assert_eq!(codes, ["P002"; 2]);
}

#[test]
fn old_forms_name_the_new_ones() {
    for (old, new) in [
        ("shape A { a: int }", "struct A { a: int }"),
        (
            "partial shape A<T> { a: T }",
            "partial struct A<T> { a: T }",
        ),
        ("let a = vec(1, 2);", "let a = (1, 2);"),
        (
            "func f(x: A): int { switch (x) { a => 1 } }",
            "func f(x: A): int { match (x) { a => 1 } }",
        ),
        (
            "let a = switch x { a => 1 };",
            "let a = match x { a => 1 };",
        ),
        // One message for all cases of it.
        (
            "enum Order { wait, move(dx: float), hit(power: int) }",
            "union Order { wait, move(dx: float), hit(power: int) }",
        ),
    ] {
        assert_eq!(fixed(old), (new.into(), vec!["P007"]));
    }
    for (old, new) in [
        ("let a = f(x) switch { a => 1 };", "match x { }"),
        ("prefab\nentity A { position: (0, 1) }", "prefab 3d"),
        ("prefab { entity A {} }", "prefab 2d"),
        ("prefab A { entity A {} }", "prefab 2d"),
    ] {
        let errors = parse(old, FULL).errors;
        assert_eq!(errors.len(), 1, "{old}: {errors:?}");
        assert!(
            errors[0].code == "P007" && errors[0].message.contains(new),
            "{old}: {errors:?}"
        );
    }
    // The words are free for names.
    clean("let shape = 1; let switch = shape; struct A { shape: int, switch: int }");
    clean("scene 2d\nentity A { shape: box, Door switch {}, Door shape { switch: true } }");
}

/// A name in front of a body, and the start of a table everywhere else and where its first row follows.
#[test]
fn a_table_may_be_a_name() {
    for fine in [
        "func f() { let table = { a: 1 }; for k, v in table { print(k); } if table { } }",
        "func f() { for row in table { | a | | 1 | } { print(row.a); } }",
        "let t = table { | a | | 1 | };",
        "let y = a ? (x) : b => 3;",
    ] {
        assert_eq!(parse(fine, FULL).errors, [], "{fine}");
    }
    assert!(!parse("let t = table { };", FULL).errors.is_empty());
}

/// People come with habits of C, C#, Java and JavaScript. Each form gets one
/// message that shows the right one, and nothing else is said about it.
#[test]
fn habits_of_other_languages_get_one_clear_message() {
    for (old, new) in [
        ("func f() { int x = 1; g(x); }", "let x = …"),
        ("float speed = 4.5;", "var speed = …"),
        ("void main() { g(); }", "func main(…)'"),
        (
            "double add(double a, double b) { return a + b; }",
            "func add(…): float'",
        ),
        ("func f(int a, string b) { }", "'a: int'"),
        ("class A { int x = 1; void go(int by) { } }", "let x = …"),
        ("class A { public var x: int = 1; }", "Write `public:` on its own line"),
        ("func f() { par for i in 0..3 { g(i); } }", "Use `for`, or `let results = par map(items, item => …);` to run"),
        ("behaviour A { private func go() { } }", "Write `private:` on its own line"),
        ("func f() { var x = 1; x++; }", "+= 1"),
        ("func f() { name ??= g(1); }", "Use 'x = x ?? y'"),
        ("let f = (x: int): list<int> => [x];", "Use '(x: int) => …'"),
        ("let f = (): int => 3;", "Use '(x: int) => …'"),
        ("func f() { var x = 1; if x > 0 { x--; } }", "-= 1"),
        (
            "func f() { for (int i = 0; i < 3; i++) { g(i); } }",
            "for i in 0..10",
        ),
        (
            "func f() { for (let i = 0; i < 3; i += 1) { g(i); } }",
            "for i in 0..10",
        ),
        ("let a = 'one';", "double quotes"),
        ("func f(x: M) { match x { key => this.keys += 1, _ => g(), } }", "Write a block: '=> { this.keys += 1; }'"),
        ("func f(x: M) { match x { key => n = 1, _ => g(), } }", "Write a block: '=> { n = 1; }'"),
        ("let f = () => this.keys += 1;", "Write a block: '=> { this.keys += 1; }'"),
    ] {
        let errors = parse(old, FULL).errors;
        let first = errors.first().map_or("", |e| e.message.as_str());
        assert!(first.contains(new), "{old}: {errors:?}");
        let most = if old.starts_with("class") { 2 } else { 1 };
        assert!(errors.len() <= most, "{old}: {errors:?}");
    }
    assert_eq!(fixed("fn f() { }"), ("func f() { }".into(), vec!["P007"]));
    assert_eq!(
        fixed("func f() -> int { 1 }"),
        ("func f() : int { 1 }".into(), vec!["P007"])
    );
    // Every one of these is one mistake.
    for (old, new) in [
        ("async function f() { g(); }", "Asynchronous functions start with 'async func'"),
        ("async fn f() { g(); }", "Asynchronous functions start with 'async func'"),
        ("func f(x: M): int { match x { case a => 1, b => 2 } }", "Omit 'case', for example 'calm => 1,'"),
        ("func f(x: M): int { match x { a => 1, default: 2 } }", "'_ => …'"),
        ("func f(x: M): int { match x { a | b => 1, _ => 2 } }", "Separate several values of an arm"),
        ("func f(x: M): int { match x { a or b => 1, _ => 2 } }", "Separate several values of an arm"),
        ("func f(x: M): int { match x { \"+\" | \"-\" => 1, _ => 2 } }", "Separate several values of an arm"),
        ("func f(x: M): int { match x { a if x > 2 => 1, _ => 2 } }", "comes after 'when'"),
        ("func f(x: int): int { match x { 0..3 => 1, _ => 2 } }", "'_ when n in 0..10 => 1,'"),
        ("func f(x: M): int { match x { a -> 1, b => 2 } }", "Expected '=>' between"),
        ("func f() { for i in 0..=9 { g(i); } }", "Use 'to' for an inclusive range, for example '0 to 9'"),
        ("func f() { for i in 0..9 step 2 { g(i); } }", "Ranges have no step"),
        ("func f() { for (i in 0..9 by 2) { g(i); } }", "Ranges have no step"),
        ("func f() { for (x of xs) { g(x); } }", "'for x in list { }'"),
        ("func f() { for (const x of xs) { g(x); } }", "'for x in list { }'"),
        ("func f() { for (var x in xs) { g(x); } }", "' without a declaration keyword"),
        ("func f() { for (int x in xs) { g(x); } }", "' without a declaration keyword"),
        ("func f() { for var x in xs { g(x); } }", "' without a declaration keyword"),
        ("func f() { foreach (var x in xs) { g(x); } }", "'for x in list { }'"),
        ("func f() { foreach (x in xs) { g(x); } }", "'for x in list { }'"),
        ("func f() { foreach x in xs { g(x); } }", "'for x in list { }'"),
        ("func f(n: int) { if n = 3 { g(n); } }", "Use '==' to compare"),
        ("func f(n: int) { if (n = 3) { g(n); } }", "Use '==' to compare"),
        ("func f(n: int) { while (n = 3) { g(n); } }", "Use '==' to compare"),
        ("func f() { let p = new P(1); g(p); }", "'P(…)', or 'P { … }' for a struct"),
        ("func f() { for x : xs { g(x); } }", "'for x in list { }'"),
        ("func f() { let s = Stack<int>(); }", "'let all: Stack<int> = Stack();'"),
        ("func f() { let s = pair.0 + pair.1.x; }", "'[0]'"),
        ("func f() { let s = came[at]!; g(s); }", "'x ?? 0'"),
        ("func f() { let s = a & b; }", "'&&'"),
        ("func f() { let s = 1 << 3; }", "'n * 8'"),
        ("func f() { let s = a >> 3; }", "'n / 8'"),
        ("func f() { g($\"{total:F2} left\"); }", "core.text.to_fixed(total, 2)"),
        ("func f() { g($\"{id,3} left\"); }", "core.text.pad_end(name, 8)"),
        ("func f() { g(\"\"\"one\n  two of it\nthree\"\"\"); h(); }", "`\\n`"),
        ("func f() { g(\"one\n  two of it\nthree\"); h(); }", "`\\n`"),
        ("func f() { let g = func(x: int) { return x; }; g(1); }", "'(x: int) => { … }'"),
        ("func f() { g(func(): int { return 1; }, 2); }", "'(x: int) => { … }'"),
        ("func f() { xs.map(function(x) { return x * 2; }); }", "'(x: int) => { … }'"),
        ("let keys = { a: func() { return 1; }, b: 2 };", "'(x: int) => { … }'"),
        ("func f() { try { g(); } catch { h(); } }", "for example 'catch (error)'"),
        ("func f() { try { g(); } catch (Exception e) { h(e); } }", "Omit the type in 'catch (error)'. It is always 'Error'"),
        ("func f() { try { g(); } catch (e: Error) { h(e); } }", "Omit the type in 'catch (error)'. It is always 'Error'"),
        ("func f() { try { g(); } finally { h(); } }", "'finally' isn't supported. Place the code after the 'try'"),
        ("func f() { try { g(); } catch (e) { h(e); } finally { k(); } }", "'finally' isn't supported. Place the code after the 'try'"),
        ("func f() { g(); catch (e) { h(e); } }", "must follow its 'try'"),
        ("func f() { let x = try g(); h(x); }", "Expected 'else'"),
        ("func f() { throw new Error(\"no\"); }", "'throw \"There is no price\";'"),
        ("func f() { throw Exception(\"no\"); }", "'throw \"There is no price\";'"),
        ("func f() { raise \"no\"; }", "Use 'throw' instead of 'raise', for example 'throw \"There is no"),
        ("func f() { throw; }", "'throw' requires an error, for example 'throw \"There is no"),
        ("throw \"no\";", "is only allowed in a function"),
        ("func f() { let x = g() ?? throw \"no\"; h(x); }", "'if price == null { throw"),
        ("func f() { let x = g() ?? return; h(x); }", "'if price == null { return; }'"),
        ("func f(x: M): int { match x { a => 1, _ => throw \"no\" } }", "'{ throw"),
        ("func f() { let catch = 1; }", "'catch'"),
        ("clas Star { a: int = 1; }", "Did you mean 'class'?"),
        ("Class Star { a: int = 1; }", "Did you mean 'class'?"),
        ("behavior Walker(speed: int = 1) { on ready { g(); } }", "Did you mean 'behaviour'?"),
        ("strcut Point { x: int, y: int }", "Did you mean 'struct'?"),
        ("trait Named { func name(): text; }", "Use 'interface' instead of 'trait'"),
        ("fucn f(a: int) { g(a); }", "Did you mean 'func'?"),
        ("class A { fucn f(a: int) { g(a); } }", "Did you mean 'func'?"),
        ("class A { f(a: int): int { a } b: int = 1; }", "Functions start with 'func'"),
        ("main() { g(); }", "Functions start with 'func'"),
        ("grow(by: int): int { by + 1 }", "Functions start with 'func'"),
        ("class A { constructor(a: int) { this.a = a; } a: int = 1; }", "'class Coin(worth: int) { }'"),
        ("class A { A(a: int) { this.a = a; } a: int = 1; }", "'class Coin(worth: int) { }'"),
        ("func f() { Star first = pick(); g(first); }", "'let first = …'"),
        ("Star pick() { return g(1); }", "'func pick(…): Star'"),
        ("use Shop.Goods;\nusing Shop.Prices;\nfunc f() { g(); }", "Use 'using' instead of 'use'"),
        ("from shop import Goods;\nusing Shop.Prices;\nfunc f() { g(); }", "'using Shop.{ Goods };'"),
        ("func f() { if let x = g() { h(x); } }", "Write 'let x = …;' before it, then 'if x != null { }'"),
        ("func f() { if (let x = g()) { h(x); } else { h(1); } }", "Write 'let x = …;' before it"),
        ("func f() { if let Some(x) = g() { h(x); } }", "Write 'let x = …;' before it"),
        ("func f() { while let x: int = g() { h(x); } }", "Write 'let x = …;' before it"),
    ] {
        let errors = parse(old, FULL).errors;
        let first = errors.first().map_or("", |e| e.message.as_str());
        assert!(first.contains(new), "{old}: {errors:?}");
        let most = if old.contains("pair.0") { 2 } else { 1 };
        assert_eq!(errors.len(), most, "{old}: {errors:?}");
    }
    for (old, new) in [
        ("func f() { try { g(); } catch { h(); } }", "func f() { try { g(); } else { h(); } }"),
        ("func f() { try { g(); } catch (Exception e) { h(e); } }", "func f() { try { g(); } catch ( e) { h(e); } }"),
        ("func f() { try { g(); } catch (e: Error) { h(e); } }", "func f() { try { g(); } catch (e) { h(e); } }"),
        ("func f() { throw new Error(\"no\"); }", "func f() { throw (\"no\"); }"),
        ("func f(x: M): int { match x { case a => 1, b | c => 2 } }", "func f(x: M): int { match x {  a => 1, b , c => 2 } }"),
        ("func f() { for (x of xs) { g(x); } }", "func f() { for (x in xs) { g(x); } }"),
        ("func f() { for (var x in xs) { g(x); } }", "func f() { for ( x in xs) { g(x); } }"),
        ("func f() { foreach (x in xs) { g(x); } }", "func f() { for (x in xs) { g(x); } }"),
        ("func f(n: int) { if n = 3 { g(n); } }", "func f(n: int) { if n == 3 { g(n); } }"),
        ("clas Star { }", "class Star { }"),
        ("class A { f() { } }", "class A { func f() { } }"),
        ("use Shop.Goods;", "using Shop.Goods;"),
    ] {
        assert_eq!(fixed(old).0, new);
    }
    // While a line is typed, the one below it is none of its business.
    let half = parse("func f() { Star\n first = 3; }", FULL).errors;
    assert_eq!(half.iter().map(|error| error.code).collect::<Vec<_>>(), ["P002"], "{half:?}");
    // What only looks like it.
    clean("use(x); from = 3; trait.go(); func f() { record(x); let union = 1; impl[0] = 2; Grow(3); }");
    clean("func f(x: M): int { match x { a, b => 1, c, d when x > 2 => 2, e(_), g(_) => 3, \"+\", 1 => 4, _ => 5 } }");
    clean("func f() { for (a, b) in xs { } for i, (a, b) in xs { } for (i, x in xs) { } for ((a, b) in xs) { } }");
    clean("func f() { foreach(xs, g); let foreach = 1; foreach = 2; for int in xs { } for var_x in xs { } }");
    clean("func f() { let step = 1; let of = 2; let by = a < b; let c = N < 3 && 4 > (2); let d = !x; g(await x); }");
    clean("func f() { let t = $\"{a ? 1 : 2} {b}\"; let u = \"\"; let v = \"a\" + \"\"; }");
    assert_eq!(parse("func f(x: M): int { match x { a(n), b(_) => n, _ => 2 } }", FULL).errors.len(), 1);
    clean("func f(a: int): int { let b = a - -a; let c = a + (+b); c }");
    clean("let text = 1; let int = text; func fn(def: int): int => def;");
    clean("func f() { if fn(1) { g(); } let function = fn(2); match fn(3) { _ => g(), } }");
}

#[test]
fn a_letter_that_no_name_has_is_told_once_for_the_name() {
    for (source, name) in [("let é = 1;", "é"), ("let g = { a: 1, café_1: 2, b: 3 };", "café_1"), ("func f() { g(über); }", "über")] {
        let errors = parse(source, FULL).errors;
        let told: Vec<_> = errors.iter().map(|error| (error.code, error.span.text(source).unwrap())).collect();
        assert_eq!(told, [("L001", name)], "{source}: {errors:?}");
        assert!(errors[0].message.contains("a to z"), "{errors:?}");
    }
    clean("let g = { \"café\": 1, b: \"über\" }; // Schöne Grüße");
    assert!(!hidl_syntax::is_name("é") && !hidl_syntax::is_name("café") && hidl_syntax::is_name("_a1"));
}

/// Both sides are a value or a block, and what ends with a brace ends the statement, as it does behind an `if`.
#[test]
fn a_try_has_two_sides_and_ends_with_its_brace() {
    for fine in [
        "func f(): int { try g() else 0 }",
        "func f(): int { try g() catch (error) { print(error.message); 0 } }",
        "func f(): int { let x = try { g(); h() } catch (error) error.line; x }",
        "func f() { let x = try g() else { return; }; h(x); }",
        "func f() { for x in xs { let y = try g(x) catch (why) { print(why.message); continue; }; h(y); } }",
        "func f() { try { g(); } catch (error) { throw error; } }",
        "func f() { try g() else null; h(); }",
        "func f() { try try g() else h() catch (last) { k(last); } }",
        "class A { catch: int = 1; public: throw: int = 2; } func f(a: A) { g({ catch: a.catch, throw: a.throw }); }",
    ] {
        clean(fine);
    }
    let statements = |source: &str| {
        let ast = clean(source);
        let body = ast.nodes.iter().rfind(|node| node.kind == N::Function).unwrap().children.last().copied().unwrap();
        ast.nodes[body].children.iter().map(|&line| ast.nodes[line].span.text(source).unwrap().to_owned()).collect::<Vec<_>>()
    };
    let source = "func f() { try { g(); } catch (error) { h(); } (a).b(); try { g(); } else { h(); } [1, 2].each(k); }";
    assert_eq!(statements(source).len(), 4, "{:?}", statements(source));
    // Behind a value a ';' is needed, as behind any other.
    let errors = parse("func f() { try g() else h() k(); }", FULL).errors;
    assert_eq!(errors.iter().map(|error| error.code).collect::<Vec<_>>(), ["P002"], "{errors:?}");
}

/// Everybody who types has a broken member half of the time. What stands around it stays what it is.
#[test]
fn a_broken_member_is_told_of_in_its_own_lines_and_leaves_the_others_alone() {
    let whole = |broken: &str| {
        format!(
            "behaviour Bridge {{\n    var alarm: bool = false;\n    on ready {{ this.alarm = true; }}\n{broken}\n    func ring(): int {{ this.count }}\n    count: int = 3;\n    \
             async func cross() {{ await 1s; }}\n    on tick(dt) {{ this.ring(); }}\n}}\nfunc after() {{ }}\n"
        )
    };
    for broken in [
        "    on change this.alarm {\n        if this.alarm { ring(); } else { scene.Bell.stop(); }\n    }",
        "    on bell(old, new) of this { if a { b(); } }",
        "    var speed: = 3;",
        "    var = 3;",
        "    foo bar { a: 1 }",
        "    foo;",
        "    func (a: int) { a; }",
        "    func turn a: int { a; }",
        "    func turn(a int) { if (a > 1) { a; } }",
        "    : int = 4;",
        "    let",
        "    on",
        "    event",
        "    = 4;",
        "    this.alarm = { a: { b: 1 } };",
    ] {
        let source = whole(broken);
        let parsed = parse(&source, FULL);
        let lines = 4..4 + broken.lines().count();
        assert!(!parsed.errors.is_empty(), "{broken}");
        for error in &parsed.errors {
            let line = 1 + source[..error.span.start].matches('\n').count();
            // A name or a sign that is missed is missed in front of the next word.
            assert!(lines.contains(&line) || line == lines.end, "{broken}\n{error:?} in line {line}");
        }
        assert!(parsed.errors.len() <= 3, "{broken}\n{:#?}", parsed.errors);
        let ast = &parsed.ast;
        let class = ast.nodes.iter().find(|node| node.kind == N::Class).unwrap();
        let names: Vec<_> = class.children.iter().filter_map(|&id| ast.nodes[id].name).filter_map(|name| name.text(&source)).collect();
        for member in ["alarm", "ready", "ring", "count", "cross", "tick"] {
            assert_eq!(names.iter().filter(|name| **name == member).count(), 1, "{broken}\n{names:?}");
        }
        assert!(class.span.end < source.find("func after").unwrap() && source[..class.span.end].ends_with('}'), "{broken}");
    }
}

#[test]
fn a_condition_can_have_no_brackets() {
    let kinds = |source: &str| {
        clean(source)
            .nodes
            .iter()
            .map(|n| n.kind)
            .collect::<Vec<_>>()
    };
    for (with, without) in [
        (
            "if (a) { b(); } else if (c.d()) { }",
            "if a { b(); } else if c.d() { }",
        ),
        ("while (i < 3) { i += 1; }", "while i < 3 { i += 1; }"),
        ("for (i in 0..3) { b(i); }", "for i in 0..3 { b(i); }"),
        (
            "let x = if (a) { 1 } else { 2 };",
            "let x = if a { 1 } else { 2 };",
        ),
    ] {
        assert_eq!(kinds(with), kinds(without), "{without}");
    }
    let ifs = |source: &str| {
        let ast = clean(source);
        let node = ast
            .nodes
            .iter()
            .find(|n| matches!(n.kind, N::If | N::While))
            .unwrap();
        ast.nodes[node.children[0]]
            .span
            .text(source)
            .unwrap()
            .to_owned()
    };
    assert_eq!(ifs("if (a || b) && c { }"), "(a || b) && c");
    assert_eq!(ifs("while (a + 1).b() > 2 { }"), "(a + 1).b() > 2");
    assert_eq!(ifs("if (a) b();"), "a");
    assert_eq!(ifs("if (a) (b).c();"), "a");
    assert_eq!(ifs("if (a) { } (b).c();"), "a");
    assert_eq!(ifs("if a == (B { c: 1 }) { }"), "a == (B { c: 1 })");
    let errors = parse("func f() { if a return; }", FULL).errors;
    assert!(errors[0].message.contains("Expected '{'"), "{errors:?}");
}

#[test]
fn an_annotation_in_a_scene_is_said_once() {
    for source in [
        "scene 2d\n@if(target.os == \"web\") entity B { position: (0, 0) }\nentity A { }",
        "scene 2d\nentity A { position: (0, 0), @if(target.os == \"web\") Cam cam {}, }",
        "prefab 3d\nentity A { @group(\"A\") position: (0, 0, 0) }",
    ] {
        let parsed = parse(source, ParseOptions::default());
        let codes: Vec<_> = parsed
            .errors
            .iter()
            .map(|e| (e.code, e.span.text(source).unwrap()))
            .collect();
        assert_eq!(codes, [("P004", "@")], "{source}");
    }
}

#[test]
fn a_case_is_a_value_a_name_or_the_rest() {
    let wrong = |case: &str| {
        let source = format!("func f() {{ match x {{ {case} => 1, _ => 2 }} }}");
        let parsed = parse(&source, FULL);
        let found = parsed.errors.iter().map(|e| format!("{} {}", e.code, e.span.text(&source).unwrap()));
        found.collect::<Vec<_>>()
    };
    for case in ["(true, false)", "(1)", "[1, 2]", "-(1)", "!true", "\"a\".length()"] {
        assert_eq!(wrong(case), [format!("P004 {case}")]);
    }
    for case in ["1", "-1", "2.5, -2.5", "\"a\"", "$\"{a}\"", "true", "null", "calm", "Mood.calm", "circle(r)", "_ when x > 1"] {
        assert!(wrong(case).is_empty(), "{case} {:?}", wrong(case));
    }
}

/// `once` and `when` are words only where a statement or a function begins with them.
#[test]
fn once_and_when_begin_a_statement_and_are_names_elsewhere() {
    let words = |source: &str| {
        let ast = clean(source);
        let of = (0..ast.nodes.len()).filter_map(|id| ast.remembers(id).map(|word| (ast.nodes[id].span.start, word.to_owned())));
        let mut all: Vec<_> = of.collect();
        all.sort();
        all.into_iter().map(|(_, word)| word).collect::<Vec<_>>()
    };
    for (body, wanted) in [
        ("once a { b(); }", &["once"][..]),
        ("when a.b == c { d(); } e();", &["when"]),
        ("once (a) { b(); } once (a || b) && c { d(); }", &["once", "once"]),
        ("when !a { } when -a > 2 { } when [1, 2].contains(a) { } when 2 > a { }", &["when"; 4]),
        ("if a { once b { c(); } } else { when b { c(); } }", &["once", "when"]),
        ("for a in b { when a.c { d(); } }", &["when"]),
        ("once a { when b { c(); } }", &["once", "when"]),
        // Names, as they always were.
        ("once(a); once(a, b); once = 2; once.start(); once[2] = 3; once += 1; when(a); when = once; when - a;", &[]),
        ("let once: int = 1; let when = once; g(once: 1, when: 2); when is Dog; once as int;", &[]),
        ("let a = match b { landed(n) when n > 100 => 1, _ => 2 };", &[]),
    ] {
        assert_eq!(words(&format!("func f() {{ {body} }}")), wanted, "{body}");
    }
    let once = |source: &str| {
        let ast = clean(source);
        let of = (0..ast.nodes.len()).filter(|&id| ast.is_once(id)).filter_map(|id| ast.nodes[id].name);
        of.filter_map(|name| name.text(source)).map(str::to_owned).collect::<Vec<_>>()
    };
    let source = "once func a() { } func b() { } once async func c() { } async func d() { }";
    assert_eq!(once(source), ["a", "c"]);
    let source = "open class A { public: once func a() { } open once func b(): int { 1 } once: int = 1; func once() { } @note(\"once\") func c() { }\n    \
                  /// Runs once\n    func d() { } override once async func e() { } static once func f() { } var when: int = 1; func when() { } }";
    assert_eq!(once(source), ["a", "b", "e", "f"]);
}

/// `change` is a word only behind the `on` of a hook.
#[test]
fn a_hook_names_the_variable_it_belongs_to() {
    let hooks = |source: &str| {
        let ast = clean(source);
        let of = (0..ast.nodes.len()).filter_map(|id| Some((ast.nodes[id].span.start, ast.on_change(id)?)));
        let mut all: Vec<_> = of.collect();
        all.sort();
        let words = ast.remembering_words().filter_map(|(word, _)| word.text(source)).filter(|word| *word == "change").count();
        assert_eq!(words, all.len(), "{source}");
        all.into_iter().filter_map(|(_, name)| ast.nodes[name].span.text(source)).map(str::to_owned).collect::<Vec<_>>()
    };
    for (members, wanted) in [
        ("on change health(old) { f(old); } on change speed { g(); }", &["health", "speed"][..]),
        ("@note on change change(change) { } on  change\n on { }", &["change", "on"]),
        ("on change a() { } var change: int = 1; func f() { change.a(); on(change); }", &["a"]),
    ] {
        assert_eq!(hooks(&format!("class A {{ {members} }}")), wanted, "{members}");
        assert_eq!(hooks(&format!("behaviour A {{ on ready {{ }} {members} on tick(dt) {{ }} }}")), wanted, "{members}");
    }
    assert!(hooks("class A { on: int = 1; change: int = 2; }").is_empty());
}

/// Each of these is one mistake.
#[test]
fn a_hook_for_a_variable_that_is_written_wrongly_says_how() {
    for (source, says) in [
        ("class A { on change { f(); } var a: int = 1; }", "Expected a variable after `on change`, for example `on change"),
        ("behaviour A { on change(health) { f(); } var a: int = 1; }", "Expected a variable after `on change`, for example `on change"),
        ("class A { on change this.a(old) { f(); } }", "Omit `this.`"),
        ("class A { on change a(old, new) { f(); } }", "for example `on change a(old)`"),
        ("open class A { override on change a(old) { f(); } }", "Modifiers aren't supported on `on change`. The hook of the base"),
        ("class A { static on change a(old) { f(); } }", "Hooks can't be `static`"),
        ("struct A { a: int, on change a(old) { f(); } }", "`on change` is only supported in classes and behaviours"),
        ("behaviour A { on changed health(old) { f(); } }", "Use `on change health(old)`"),
    ] {
        let errors = parse(source, FULL).errors;
        assert_eq!(errors.len(), 1, "{source} {errors:?}");
        assert!(errors[0].message.contains(says), "{source} {errors:?}");
    }
}

/// Each of these is one mistake.
#[test]
fn a_once_in_the_wrong_place_says_where_it_goes() {
    for (source, says) in [
        ("func f() { once a { b(); } else { c(); } d(); }", "`once` doesn't support `else`"),
        ("func f() { when a { b(); } else if e { c(); } d(); }", "`when` doesn't support `else`"),
        ("func f() { once { b(); } d(); }", "Expected a condition after `once`, for example `once"),
        ("once thread func f() { } func g() { }", "A `thread func` can't be `once`. Use a `once async func` that"),
        ("behaviour A { once on tick(dt) { b(); } func g() { } }", "The engine calls this repeatedly, so it can't be `once`. Use"),
        ("open class A { public: once open func f() { } func g() { } }", "`once` comes after it: `open once func`"),
        ("func f() { once a b(); }", "Expected '{'"),
    ] {
        let errors = parse(source, FULL).errors;
        assert_eq!(errors.len(), 1, "{source} {errors:?}");
        assert!(errors[0].message.contains(says), "{source} {errors:?}");
    }
}

/// `to` stands between the two ends of a range, and it is a name everywhere else.
#[test]
fn a_range_can_have_its_last_value_in_it() {
    let ranges = |source: &str| {
        let ast = clean(source);
        let of = (0..ast.nodes.len()).filter(|&id| ast.takes_last(id)).map(|id| ast.nodes[id].span);
        let all: Vec<_> = of.filter_map(|span| span.text(source)).map(str::to_owned).collect();
        assert_eq!(ast.words_in_place().count(), all.len(), "{source}");
        all
    };
    for (body, wanted) in [
        ("for i in a to b { }", &["a to b"][..]),
        ("for (i in 1 to n + 1) { }", &["1 to n + 1"]),
        ("let a = x in 0 to n - 1 && y;", &["0 to n - 1"]),
        ("let a = !(x in 0.5s to 2s) || y in to to to;", &["0.5s to 2s", "to to to"]),
        ("let a = xs[1 to 3]; let b = xs[^3 to ^1]; let c = xs[1..3];", &["xs[1 to 3]", "xs[^3 to ^1]"]),
        ("let a = match n { _ when n in 1 to 3 => 1, _ => 2 };", &["1 to 3"]),
        ("while n in 1 to limit { n += 1; } if n in 1 to limit { }", &["1 to limit", "1 to limit"]),
        ("for i in (a) to (b) { } for i in f() to xs[0] { } for i in -3 to -1 { }", &["(a) to (b)", "f() to xs[0]", "-3 to -1"]),
        ("let to = 3; let b = to + 1; f(to: to, b); let c = { to: 1 }; let d = c.to.line; from * x + to;", &[]),
        ("var x = from * n + to; to = 3; to(4); to.x = 1; f(from, to);", &[]),
    ] {
        assert_eq!(ranges(&format!("func f() {{ {body} }}")), wanted, "{body}");
    }
    assert!(ranges("struct Way { from: int, to: int } func walk(to: Place) { } class A { var to: int = 1; }").is_empty());
}

/// Half of it is there while somebody types, and only that line is wrong.
#[test]
fn a_range_without_its_last_value_is_one_mistake() {
    for (body, says) in [
        ("for i in 1 to { g(i); }", "Expected the last value of the range after 'to', for example '1"),
        ("let a = xs[1 to];", "Expected the last value of the range after 'to', for example '1"),
        ("let a = n in 1 to;", "Expected the last value of the range after 'to', for example '1"),
        ("for i in 0..=9 { g(i); }", "Use 'to' for an inclusive range, for example '0 to 9'"),
        ("for i in 1 to 3 to 5 { g(i); }", "one start and one end"),
        ("for i in 1..3 to 5 { g(i); }", "one start and one end"),
    ] {
        let source = format!("func f() {{ {body} }}\nfunc after() {{ g(1); }}");
        let result = parse(&source, FULL);
        assert_eq!(result.errors.len(), 1, "{body} {:?}", result.errors);
        assert!(result.errors[0].message.contains(says), "{body} {:?}", result.errors);
        let functions = result.ast.nodes.iter().filter(|node| node.kind == N::Function).count();
        assert_eq!(functions, 2, "{body}");
    }
    assert_eq!(fixed("func f() { for i in 0..=9 { } }"), ("func f() { for i in 0 to 9 { } }".into(), vec!["P007"]));
    // The next line isn't the end of this one.
    let source = "func f() {\n    for i in 1 to\n    let b = 3;\n    g(b);\n}";
    let result = parse(source, FULL);
    assert!(result.ast.nodes.iter().any(|node| node.kind == N::Let), "{:?}", result.errors);
}

/// The range behind the type of what is declared. It belongs to the declaration and is no part of the type.
#[test]
fn a_range_stands_behind_a_type() {
    let ranges = |source: &str| {
        let ast = clean(source);
        let text = |id: Option<NodeId>| id.map_or("", |id| ast.nodes[id].span.text(source).unwrap()).to_owned();
        let limits = (0..ast.nodes.len()).filter_map(|id| Some((id, ast.limits(id)?)));
        let mut all: Vec<_> = limits
            .map(|(id, limits)| {
                let is_function = matches!(ast.nodes[id].kind, N::Function | N::Lambda);
                let (first, last) = ast.ends(limits);
                let sign = if ast.takes_last(limits) { " to " } else { ".." };
                let given = ast.given(id).filter(|_| !is_function);
                (ast.nodes[limits].span.start, format!("{}{sign}{}|{}", text(first), text(last), text(given)))
            })
            .collect();
        all.sort();
        all.into_iter().map(|(_, range)| range).collect::<Vec<_>>()
    };
    for (source, wanted) in [
        ("struct A { max: int in 1 to 30 = 6, now: int in 0 to max = max, n: int in 0..9 }", &["1 to 30|6", "0 to max|max", "0..9|"][..]),
        ("var a: int? in 0.. = null; var b: float in ..3.5 = 1; let c: angle in -90deg to 90deg = 0deg;", &["0..|null", "..3.5|1", "-90deg to 90deg|0deg"]),
        ("func f(n: int in 0 to 5, m: int in 1..n = 2): int in 0 to limit { return 1; }", &["0 to 5|", "1..n|2", "0 to limit|"]),
        ("func f(n: int): int in 0 to n => n;", &["0 to n|"]),
        ("let f = (n: int in 0 to 5, m: int in 1.. = 2) => n;", &["0 to 5|", "1..|2"]),
        ("behaviour A(speed: f32 in 1 to 20 = 3) { }", &["1 to 20|3"]),
        ("class A { public: var x: int in 0 to this.items.length - 1 = 0; }", &["0 to this.items.length - 1|0"]),
        ("union A { one(x: int in 0 to 5), two }", &["0 to 5|"]),
        ("component A { n: int in (a) to f(b, 2) = 3, in_all: bool = true }", &["(a) to f(b, 2)|3"]),
        // This asks whether something is in there, and gives no range to anybody.
        ("let a = x as int in 0..5; let b = x in 0 to 5;", &[]),
    ] {
        assert_eq!(ranges(source), wanted, "{source}");
    }
}

/// Half of it is there while somebody types, and only that line is wrong.
#[test]
fn a_range_that_is_not_whole_is_one_mistake() {
    for (source, says) in [
        ("struct A { max: int in }", "Expected a range after 'in', for example 'int in 0 to 100', or"),
        ("struct A {\n    max: int in\n    now: int = 3,\n}", "Expected a range after 'in', for example 'int in 0 to 100', or"),
        ("struct A { max: int in 5, now: int = 3 }", "Expected a range after 'in', for example 'int in 0 to 100', or"),
        ("var a: int in .. = 3;", "Expected a range after 'in', for example 'int in 0 to 100', or"),
        ("var a: int in 1 to = 3;", "Expected the last value of the range after 'to', for example '1"),
        ("var a: int in 0..=5;", "Ambiguous range. Use '0 to 5' for a range up to 5, or '0.. = 5'"),
        ("var a: list<int in 0 to 5> = [];", "Ranges are only supported on fields, variables and parameters"),
        ("var a: (int in 0 to 5, int) = (1, 2);", "Ranges are only supported on fields, variables and parameters"),
        ("var a: func(int in 0 to 5): int = b;", "Ranges are only supported on fields, variables and parameters"),
    ] {
        let source = format!("{source}\nfunc after(now: int) {{ g(1); }}");
        let result = parse(&source, FULL);
        assert_eq!(result.errors.len(), 1, "{source} {:?}", result.errors);
        assert!(result.errors[0].message.contains(says), "{source} {:?}", result.errors);
        assert!(result.ast.nodes.iter().any(|node| node.kind == N::Function), "{source}");
    }
}

/// Another name for a type, at the top of a file. The word isn't reserved.
#[test]
fn an_alias_names_a_type_with_its_range() {
    let source = "/// How much of it is there.\ntype Percent = int in 0 to 100;\ntype Rule = func(int): bool;\n@hidden\ntype Grid = list<list<int>>;";
    let ast = clean(source);
    let text = |span: hidl_syntax::Span| span.text(source).unwrap();
    let aliases: Vec<_> = ast.top().filter(|&id| ast.nodes[id].kind == N::Alias).collect();
    let told = aliases.iter().map(|&id| {
        let ty = ast.nodes[id].children.iter().find(|&&child| ast.nodes[child].kind == N::Type).unwrap();
        let limits = ast.limits(id).map_or("", |limits| text(ast.nodes[limits].span));
        (text(ast.nodes[id].name.unwrap()), text(ast.nodes[*ty].span), limits)
    });
    let told: Vec<_> = told.collect();
    assert_eq!(told, [("Percent", "int", "in 0 to 100"), ("Rule", "func(int): bool", ""), ("Grid", "list<list<int>>", "")]);
    assert_eq!(ast.documentation(aliases[0], source).as_deref(), Some("How much of it is there."));

    for source in [
        "var type = 3; type = 4; func f(type: int): int => type + 1;",
        "struct Token { type: text } let a = Token { type: \"a\" }; let b = a.type;",
        "func f() { let type = 3; type += 1; g(type); }",
    ] {
        clean(source);
    }
}

#[test]
fn an_alias_that_is_not_whole_or_stands_elsewhere_is_one_mistake() {
    for (source, says) in [
        ("type A = ;", "type"),
        ("type A =", "type"),
        ("type A = int", "';'"),
        ("type A = int in 0 to;", "Expected the last value of the range after 'to', for example '1"),
        ("type Pair<A, B> = (A, B);", "Type aliases can't have type parameters. Write out the type,"),
        ("type Side = Left | Right;", "`union`"),
        ("func f() { type A = int; }", "Type aliases are only allowed at the top level of a file"),
        ("class A { type B = int; }", "Type aliases are only allowed at the top level of a file"),
    ] {
        let source = format!("{source}\nfunc after(now: int) {{ g(1); }}");
        let result = parse(&source, FULL);
        assert_eq!(result.errors.len(), 1, "{source} {:?}", result.errors);
        assert!(result.errors[0].message.contains(says), "{source} {:?}", result.errors);
        assert!(result.ast.nodes.iter().any(|node| node.kind == N::Function), "{source}");
    }
}

/// `test` and `assert` are words only where a test and a statement begin.
#[test]
fn a_test_has_a_sentence_for_a_name() {
    let source = "test \"the gate opens\" { assert is_open; assert (a) == b, $\"{a}\"; }\n@scene(scenes.Yard, limit: 9s)\ntest \"it swings\" { }\ntest \"with values\"(n: int in 1 to 6, is_new: bool) { }";
    let ast = clean(source);
    let names: Vec<_> = (0..ast.nodes.len()).filter_map(|id| ast.test_name(id)).collect();
    assert_eq!(names, ["the gate opens", "it swings", "with values"]);
    let in_scenes: Vec<_> = ast.top().filter_map(|id| ast.test_name(ast.scene_test(id)?)).collect();
    assert_eq!(in_scenes, ["it swings"]);
    let asserts = ast.nodes.iter().filter(|node| node.kind == N::Assert);
    assert_eq!(asserts.map(|node| node.children.len()).collect::<Vec<_>>(), [1, 2]);
    let words = ast.words_in_place().map(|word| word.text(source).unwrap());
    let mut words: Vec<_> = words.collect();
    words.sort_unstable();
    assert_eq!(words, ["assert", "assert", "test", "test", "test", "to"]);

    for source in [
        "var test = 3; test = 4; let assert = test; f(test, assert); test.x = 1;",
        "func f(assert: bool) { assert = !assert; assert.x = 3; if test { } }",
        "struct S { test: int, assert: int } func test(a: int): int => a; let b = test(3);",
    ] {
        let ast = clean(source);
        assert!(ast.nodes.iter().all(|node| node.kind != N::Assert) && ast.words_in_place().count() == 0, "{source}");
    }
}

#[test]
fn a_test_that_is_not_whole_or_stands_elsewhere_is_one_mistake() {
    for (source, says) in [
        ("test gate_opens { assert true; }", "`test \"gate opens\" { … }`"),
        ("test $\"{n} coins\" { assert true; }", "The name of a test must be constant. Remove the `$`"),
        ("test \"\" { assert true; }", "Expected a test name, for example `test \"the gate opens\""),
        ("async test \"a\" { assert true; }", "without `async`"),
        ("func f() { test \"a\" { assert true; } }", "Tests are only allowed at the top level"),
        ("class A { test \"a\" { assert true; } }", "Tests are only allowed at the top level"),
        ("test \"a\": bool { assert true; }", "Tests have no return value. Use `assert`, for example `assert"),
        ("test \"a\" => 1 == 1;", "A test requires a block, for example `test \"two is two\""),
        ("test \"a\" { assert; }", "`assert` requires a condition, for example `assert stack.length"),
        ("test \"a\" { assert(a == b, \"why\"); }", "`assert` has no parentheses, for example `assert stack.length"),
        ("test \"a\" { assert a = b; }", "`==`"),
    ] {
        let errors = parse(source, FULL).errors;
        assert_eq!(errors.len(), 1, "{source} {errors:?}");
        assert!(errors[0].message.contains(says), "{source} {errors:?}");
    }
}

/// `requires`, `ensures` and `invariant` are words only where a rule stands, and `when` says where it counts.
#[test]
fn a_rule_stands_in_front_of_a_body_or_beside_the_fields() {
    let source = "func take(amount: int, limit: int in 0 to 9 = 3): int in 0 to 9\n    requires amount > 0\n    requires amount < limit when limit > 0\n    ensures result == amount\n{ return amount; }\nfunc half(n: int): int requires n % 2 == 0 => n / 2;\nstruct Span { from: int, to: int, invariant from <= to, func size(): int ensures result >= 0 => to - from; }\nbehaviour Door { var a = 1; invariant (this.a > 0) when this.a != 9; func b() { } }";
    let ast = clean(source);
    let rules: Vec<_> = (0..ast.nodes.len()).filter_map(|id| ast.rule(id)).collect();
    let text = |id: usize| ast.nodes[id].span.text(source).unwrap();
    let told: Vec<_> = rules.iter().map(|rule| (rule.word, text(rule.condition), rule.guard.map(text))).collect();
    assert_eq!(
        told,
        [
            ("requires", "amount > 0", None),
            ("requires", "amount < limit", Some("limit > 0")),
            ("ensures", "result == amount", None),
            ("requires", "n % 2 == 0", None),
            ("invariant", "from <= to", None),
            ("ensures", "result >= 0", None),
            ("invariant", "(this.a > 0)", Some("this.a != 9")),
        ]
    );
    let take = ast.top().next().unwrap();
    assert_eq!((ast.rules(take, "requires").count(), ast.rules(take, "ensures").count()), (2, 1));
    assert!(ast.limits(take).is_some() && ast.nodes[*ast.nodes[take].children.last().unwrap()].kind == N::Block);
    let words = ast.words_in_place().map(|word| word.text(source).unwrap());
    let mut words: Vec<_> = words.collect();
    words.sort_unstable();
    assert_eq!(words, ["ensures", "ensures", "invariant", "invariant", "requires", "requires", "requires", "to", "to", "when", "when"]);

    for source in [
        "var requires = 3; requires = 4; let ensures = requires; f(invariant, ensures); let when = 2;",
        "struct S { invariant: int, requires: int } class C { var invariant = 1; func requires(ensures: int): int => ensures; }",
        "func f() { let invariant = 3; invariant += 1; invariant(3); requires.x = 3; if ensures { } }",
    ] {
        let ast = clean(source);
        assert!((0..ast.nodes.len()).all(|id| ast.rule(id).is_none()) && ast.words_in_place().count() == 0, "{source}");
    }
}

#[test]
fn a_rule_that_is_not_whole_or_stands_elsewhere_is_one_mistake() {
    for (source, says) in [
        ("func f(n: int) requires { }", "`requires` requires a condition that is true before the function"),
        ("func f(n: int): int\n    ensures\n{ return n; }", "`ensures` requires a condition that is true after the function"),
        ("class A { var a = 1; invariant; func b() { } }", "`invariant` requires a condition that is always true"),
        ("class A {\n    invariant\n    func b() { }\n}", "`invariant` requires a condition that is always true"),
        ("struct A {\n    a: int,\n    invariant\n    b: int,\n}", "`invariant` requires a condition that is always true"),
        ("func f(n: int) requires n > 0 when { }", "`when` limits the rule with a condition"),
        ("func f(n: int) requires n > 0, n < 9 { }", "One condition per rule. Start each line with `requires`"),
        ("func f(n: int) requires n > 0, \"too small\" { }", "Rules don't take a message. The condition and both values are"),
        ("func f(n: int) requires n > 0; { }", "No `;` after a rule of a function. The body follows"),
        ("func f(n: int) require n > 0 { }", "Use `requires`"),
        ("func f(n: int) requires n > 0 if n != 3 { }", "Expected a condition after `when`"),
        ("class A { var a = true; invariant this.a => this.a; }", "`invariant b when a`"),
        ("struct A { a: bool, invariant a implies a }", "`invariant b when a`"),
        ("struct A { a: int, invariant a > 0; b: int }", "Entries are separated by ',', not ';'"),
        ("struct A { a: int, invariant a > 0 b: int }", "Expected ','"),
        ("class A { var a = 1; invariant this.a > 0 }", "Expected ';'"),
        ("class A { var a = 1; static invariant this.a > 0; }", "Modifiers aren't supported on an `invariant`"),
        ("class A { var a = 1; @on invariant this.a > 0; }", "Annotations aren't supported on an `invariant`"),
        ("interface A { func f(n: int) requires n > 0; }", "A function without a body"),
        ("interface A { invariant a > 0; }", "An `invariant` must be in the struct, component, class or"),
        ("extend int { invariant this > 0; }", "An `invariant` must be in the struct, component, class or"),
        ("behaviour A { on tick(dt) requires dt > 0 { } }", "Rules aren't supported on functions that the engine calls"),
        ("behaviour A { var a = 1; on change a(old) requires old > 0 { } }", "Rules aren't supported on functions that the engine calls"),
        ("test \"a\" (n: int) requires n > 0 { assert n > 0; }", "Test parameters are generated from their ranges, for example"),
        ("func f(n: int) { requires n > 0; }", "comes before the body"),
        ("func f(n: int): int { ensures result > 0; return n; }", "comes before the body"),
        ("func f(n: int) { invariant n > 0; }", "`invariant` is only allowed next to the fields of a struct,"),
    ] {
        let errors = parse(source, FULL).errors;
        assert_eq!(errors.len(), 1, "{source} {errors:?}");
        assert!(errors[0].message.contains(says), "{source} {errors:?}");
    }
}
