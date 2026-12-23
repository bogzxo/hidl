#[path = "../../../../docs/spec/v1/recovery.rs"]
#[allow(dead_code)]
mod recovery;

use hidl_syntax::{Ast, ParseOptions, TokenKind as K, format, missing_commas, parse, parse_bytes};
use std::{fs, path::Path};
const FULL: ParseOptions = ParseOptions {
    retain_trivia: true,
};
fn comments(ast: &Ast) -> Vec<(K, &str)> {
    ast.tokens
        .iter()
        .filter(|t| matches!(t.kind, K::BlockComment | K::DocComment | K::Comment))
        .map(|t| (t.kind, t.span.text(ast.source()).unwrap()))
        .collect()
}
fn check(id: &str, src: &str) -> String {
    let full = parse(src, FULL);
    let result = format(&full.ast);
    assert_eq!(
        result,
        format(&parse(src, ParseOptions::default()).ast),
        "{id} compact"
    );
    if !full.errors.is_empty() {
        assert_eq!(src, result, "{id} recovery");
        return result;
    }
    let after = parse(&result, FULL);
    let padded = format!("{}  \r\n  ", src);
    assert_eq!(
        format(&parse(&padded, FULL).ast),
        result,
        "{id} noncanonical whitespace or fallback"
    );
    assert!(after.errors.is_empty(), "{id}: {:?}", after.errors);
    assert_eq!(format(&after.ast), result, "{id} not stable");
    assert_eq!(comments(&full.ast), comments(&after.ast), "{id} comments");
    assert_eq!(
        full.ast.nodes.len(),
        after.ast.nodes.len(),
        "{id} node count"
    );
    for (i, (a, b)) in full.ast.nodes.iter().zip(&after.ast.nodes).enumerate() {
        assert_eq!(
            (a.kind, &a.children),
            (b.kind, &b.children),
            "{id} node {i}"
        );
        if a.name.is_some() {
            assert_eq!(
                full.ast.documentation(i, src),
                after.ast.documentation(i, &result),
                "{id} docs {i}"
            );
        }
        if a.children.is_empty() {
            let tokens = |tree: &Ast, span| {
                tree.tokens_in(span)
                    .iter()
                    .filter(|t| !t.kind.is_trivia())
                    .map(|t| t.span.text(tree.source()).unwrap().to_owned())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                tokens(&full.ast, a.span),
                tokens(&after.ast, b.span),
                "{id} leaf {i}"
            );
        }
    }
    if !src.trim().is_empty() {
        assert!(result.ends_with('\n'), "{id} missing newline: {result}");
    }
    result
}

#[test]
fn canonical_comments_types_interpolation_and_control_flow() {
    let src = "\u{feff}/// Count\r\n@range(0,4)\r\nfunc count(xs:list<int>,a:int):int{let s=$\"x:{a+1}\";// keep\r\nif(a>0){return -a;}else{return xs[^1];}}";
    assert_eq!(
        check("function", src),
        "\u{feff}/// Count\n@range(0, 4) func count(xs: list<int>, a: int): int {\n    let s = $\"x:{a+1}\"; // keep\n    if (a > 0) {\n        return -a;\n    } else {\n        return xs[^1];\n    }\n}\n"
    );
    assert_eq!(
        check("separate", "/// next\n\nlet x=1;"),
        "/// next\n\nlet x = 1;\n"
    );
    assert_eq!(
        check("block", "let x=/*one\r\n  two*/3;"),
        "let x = /*one\r\n  two*/ 3;\n"
    );
    assert_eq!(
        check("declaration", "let a:map<text,list<int>>={};"),
        "let a: map<text, list<int>> = {};\n"
    );
    assert_eq!(
        check("list", "let xs:list<int>=[1,2];let n=xs[1..^1];"),
        "let xs: list<int> = [1, 2];\nlet n = xs[1..^1];\n"
    );
    assert_eq!(check("condition", "let x=a?b:c;"), "let x = a ? b : c;\n");
    assert_eq!(check("empty", "   "), "");
}

#[test]
fn structure_and_declarations() {
    let src = "shape Pair<A,B>{/// trailing\n first:A,\n/// second\nsecond:B,}let x=Pair{first:1,second:2};";
    assert_eq!(
        check("shape", src),
        "shape Pair<A, B> { /// trailing\n    first: A,\n    /// second\n    second: B,\n}\nlet x = Pair {\n    first: 1,\n    second: 2\n};\n"
    );
    assert_eq!(
        check("table", "let t=table{|a|b||1|2|};"),
        "let t = table {\n    | a | b |\n    | 1 | 2 |\n};\n"
    );
    assert_eq!(
        check("import", "import{x,y}from \"p.hor\";"),
        "import { x, y } from \"p.hor\";\n"
    );
}

#[test]
fn corpus() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/spec/v1");
    let mut count = 0;
    for row in include_str!("../../../../docs/spec/v1/cases.tsv")
        .lines()
        .skip(1)
    {
        let id = row.split('\t').next().unwrap();
        let src = fs::read_to_string(dir.join(format!("examples/{id}.hor"))).unwrap();
        check(id, &src);
        count += 1;
    }
    assert_eq!(count, 52);
    for case in recovery::cases() {
        let file = hidl_syntax::formatter::format_bytes(&case.source);
        if let Ok(src) = std::str::from_utf8(&case.source) {
            assert_eq!(file.unwrap(), check(case.id, src));
        } else {
            assert!(file.is_err());
            assert_eq!(parse_bytes(&case.source, FULL).errors[0].code, "L001");
        }
        count += 1;
    }
    assert_eq!(count, 71);
    let harness = dir.join("../../../rust/tests/conformance");
    for file in fs::read_dir(harness.join("sections")).unwrap() {
        for row in fs::read_to_string(file.unwrap().path())
            .unwrap()
            .lines()
            .skip(2)
        {
            let id = row.split('\t').next().unwrap();
            let src = row.rsplit('\t').next().unwrap();
            if src != "@" {
                check(id, src);
                count += 1;
            }
        }
    }
    assert_eq!(count, 103);
    check(
        "library",
        &fs::read_to_string(harness.join("support/library.hor")).unwrap(),
    );
}

#[test]
fn scenes_and_prefabs_get_a_comma_after_every_entry() {
    let source = "scene 3d\nentity Hero:\"prefabs/player.prefab.hor\"{at:(0,1,0)}\nentity  \"My Thing\"{ \"Left Arm\" . at :(1,0,0)\n remove  \"Old Hat\" }";
    let expected = "scene 3d\nentity Hero: \"prefabs/player.prefab.hor\" {\n    at: (0, 1, 0),\n}\nentity \"My Thing\" {\n    \"Left Arm\".at: (1, 0, 0),\n    remove \"Old Hat\",\n}\n";
    assert_eq!(check("quoted names", source), expected);

    let source = "prefab\nnamespace  game.player ;\nentity Hero{at:(0,1)}";
    let expected = "prefab\nnamespace game.player;\nentity Hero {\n    at: (0, 1),\n}\n";
    assert_eq!(check("namespace", source), expected);

    // Children are neighbours like all others, entities beside each other in no brackets are declarations.
    let source = "prefab 3d\nentity A : prefabs.b { at: (0, 1, 0) tag: x\n  B b { shape: box size: (1, 2, 1) }\n  entity C {}\n  b.mass: 2\n b.more: { of: 1 } }, entity D {},";
    let once = check("world", source);
    let expected = "prefab 3d\nentity A: prefabs.b {\n    at: (0, 1, 0),\n    tag: x,\n    B b {\n        shape: box,\n        size: (1, 2, 1),\n    },\n    entity C {},\n    b.mass: 2,\n    b.more: {\n        of: 1,\n    },\n}\nentity D {}\n";
    assert_eq!(once, expected);
    assert_eq!(once, check("world twice", &once));
    let kinds = |s: &str| parse(s, FULL).ast.nodes.iter().map(|n| n.kind).collect::<Vec<_>>();
    assert_eq!(kinds(source), kinds(&once));
}

#[test]
fn comments_and_empty_lines_of_a_scene_stay() {
    let source = "// The first level.\n\nscene 2d\n\n\n/// Who plays.\nentity Hero {\n\n  at: (0, 1) // on the floor\n  // Behind everything.\n  layer: back /* for now */, tag: player\n\n  Body body { a: 1 }\n  // Nothing more.\n}\n\n// The end.\n";
    let expected = "// The first level.\n\nscene 2d\n\n/// Who plays.\nentity Hero {\n    at: (0, 1), // on the floor\n    // Behind everything.\n    layer: back, /* for now */\n    tag: player,\n\n    Body body {\n        a: 1,\n    },\n    // Nothing more.\n}\n\n// The end.\n";
    let once = check("comments", source);
    assert_eq!(once, expected);
    assert_eq!(once, check("comments twice", &once));
}

#[test]
fn missing_commas_are_found_all_at_once() {
    let fixed = |source: &str| {
        let ast = parse(source, FULL).ast;
        let mut missing: Vec<_> = missing_commas(&ast).collect();
        missing.sort_unstable();
        let mut text = source.to_owned();
        for &(at, _) in missing.iter().rev() {
            text.insert(at, ',');
        }
        (text, missing.iter().filter(|(_, last)| !last).count())
    };
    let source = "scene 2d\nentity A {\n  at: (0, 1) // here\n  B b { c: 1 d: 2, }\n  e: 3 /* , */ , f: { g: 1 }\n}\nentity H { i: 1 }\n";
    let expected = "scene 2d\nentity A {\n  at: (0, 1), // here\n  B b { c: 1, d: 2, },\n  e: 3 /* , */ , f: { g: 1, },\n}\nentity H { i: 1, }\n";
    assert_eq!(fixed(source), (expected.into(), 3));
    assert_eq!(fixed(expected), (expected.into(), 0));
    // In every other place a comma can't be left out.
    for good in [
        "scene 2d\nentity A { at: (0, 1), tag: b, }\nentity C { }",
        "let a = 1;\nlet b = { c: 1, d: 2 };",
        "scene 2d\nentity A { at: (0, 1 tag: b }",
    ] {
        assert_eq!(fixed(good), (good.into(), 0));
    }
}
