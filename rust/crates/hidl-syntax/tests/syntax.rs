use hidl_syntax::{Ast, Document, NodeKind as N, ParseOptions, TokenKind as K, lex, parse, spoken};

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
    let src = "\u{feff}/// Person\r\n@reflect\r\nshape Person {\r\n    /// One\r\n    /// Two\r\n    @range(0, 4) value: int,\r\n    /// Detached\r\n\r\n    other: int\r\n}";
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
let guard = x switch { yes when ready => 1, _ => 0 };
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
        "layout\n@preview { text: \"ok\" }\npanel root { label heading { $., bold }, when active { wrap }, on open => show() }",
    );
    let root = &ast.nodes[ast.nodes[ast.root].children[1]];
    assert_eq!(root.kind, N::Layout);
    assert_eq!(ast.nodes[root.children[0]].kind, N::Annotation);
    assert_eq!(ast.nodes[root.children[1]].kind, N::Construction);
    let staged = clean(include_str!("../../../../docs/spec/v1/examples/macros.hor"));
    for kind in [N::Quote, N::Splice, N::MacroCall, N::Generator, N::Generate] {
        assert!(staged.nodes.iter().any(|n| n.kind == kind), "{kind:?}");
    }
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
    clean("expects { @range(0, 5) count: int = 1, }");
    for src in [
        "using Example.;",
        "import {} from \"file\";",
        "expects {}",
        "let x: (int) = 1;",
        "let x: func int = 1;",
        "let (a) = pair;",
        "let [] = items;",
        "let x = curve();",
        "let x = value switch {};",
        "let x = a in b in c;",
        "let x = a < b matches C;",
        "macro func emit() {}",
        "generator items() {}",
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

    let prefab = "prefab Player { entity Root { entity Child { Transform pose {} } } }";
    let ast = clean(prefab);
    let header = &ast.nodes[ast.nodes[ast.root].children[0]];
    assert_eq!(header.kind, N::Prefab);
    assert_eq!(header.name.unwrap().text(prefab), Some("Player"));
    clean("scene 3d { entity Camera {} }");
    for header in ["prefab", "prefab 2d", "prefab 3d", "prefab 3d;", "scene 3d", "scene 2d;"] {
        let source = format!("{header}\nentity Root {{ at: (0, 1, 0) }}");
        let ast = clean(&source);
        clean(&format!("{header} {{ entity Root {{}} }}"));
        let root = &ast.nodes[ast.nodes[ast.root].children[0]];
        assert_eq!(root.kind, if header.starts_with("scene") { N::Scene } else { N::Prefab }, "{header}");
        assert_eq!(ast.nodes[root.children[0]].kind, N::Entity, "{header}");
    }
    let bad = "prefab { entity Root { Sprite sprite {} entity sprite {} } }";
    let errors = parse(bad, FULL).errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].span.text(bad), Some("sprite"));
}

#[test]
fn a_world_document_may_name_its_namespace() {
    for header in ["prefab", "prefab;", "prefab 2d", "scene 3d", "scene 2d;"] {
        for rest in [
            "entity Root { at: (0, 1) }",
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
    // The name of a prefab, as before.
    let named = "prefab namespace { entity Root {} }";
    let ast = clean(named);
    let root = &ast.nodes[ast.nodes[ast.root].children[0]];
    assert_eq!(root.name.unwrap().text(named), Some("namespace"));
    let twice = "prefab\nnamespace a;\nnamespace b;\nentity Root {}";
    assert!(!parse(twice, FULL).errors.is_empty());
}

#[test]
fn names_of_a_world_document_can_be_in_quotes() {
    let source = r#"scene 3d
entity Hero : "prefabs/player.prefab.hor" { at: (0, 1, 0) }
entity "My Thing" {
    BlockShape3D "the \"block\"" { size: (1, 2, 1) }
    "Left Arm".at: (1, 0, 0)
    body."mass": 3
    remove "Old Hat"
    entity "Left Arm" : prefabs.arm {}
}
"#;
    let ast = clean(source);
    let find = |kind| {
        let nodes = ast.nodes.iter().filter(move |n| n.kind == kind);
        nodes.map(|n| n.name.and_then(|s| s.text(source)).map(spoken)).collect::<Vec<_>>()
    };
    let named = |names: &[&'static str]| names.iter().map(|&n| Some(n.into())).collect::<Vec<_>>();
    assert_eq!(find(N::Entity), named(&["Hero", "Left Arm", "My Thing"]));
    assert_eq!(find(N::Construction), named(&["the \"block\""]));
    assert_eq!(find(N::Remove), named(&["Old Hat"]));
    let of = |kind| {
        let nodes = ast.nodes.iter().filter(move |n| n.kind == kind);
        nodes.map(|n| n.span.text(source).unwrap()).collect::<Vec<_>>()
    };
    assert!(of(N::Literal).contains(&"\"prefabs/player.prefab.hor\""));
    let paths = ["at", "size", "\"Left Arm\".at", "body.\"mass\"", "prefabs.arm"];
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
        assert!(parse(bad, FULL).errors.iter().any(|e| e.code == code), "{bad}");
    }
    // One mistake, one message.
    for bad in [
        "scene 2d entity \"\" { at: (0, 1) } entity Next {}",
        "scene 2d entity Hero : \"\" { at: (0, 1) }",
        "scene 2d entity Hero { remove \"\" at: (0, 1) }",
    ] {
        let errors = parse(bad, FULL).errors;
        assert_eq!(errors.len(), 1, "{bad}: {errors:?}");
        assert_eq!(errors[0].span.text(bad), Some("\"\""));
    }
}

#[test]
fn fields_of_a_world_document_need_no_comma() {
    let kinds = |source: &str| clean(source).nodes.iter().map(|n| n.kind).collect::<Vec<_>>();
    let commas = "prefab 3d\nentity A { B b { shape: box, size: (1, 2, -1), mask: [1, 2], on: true }, tag: x }";
    let none = "prefab 3d\nentity A { B b { shape: box size: (1, 2, -1) mask: [1, 2] on: true } tag: x }";
    assert_eq!(kinds(commas), kinds(none));
    // Only a field may follow, and only here.
    for bad in [
        "prefab 3d\nentity A { B b { shape: box 3 } }",
        "prefab 3d\nentity A { B b { shape: box size } }",
        "let a = { x: 1 y: 2 };",
    ] {
        assert!(parse(bad, FULL).errors.iter().any(|e| e.code == "P002"), "{bad}");
    }
}
