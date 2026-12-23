use hidl_services::{Kind, migrate};
use hidl_syntax::{ParseOptions, parse};

fn converted(source: &str) -> String {
    let (result, notes) = migrate(source);
    assert!(
        !notes.iter().any(|n| n.kind == Kind::Error),
        "{notes:?}\n{result}"
    );
    let parsed = parse(&result, ParseOptions::default());
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    result
}
#[test]
fn negative_zero_is_preserved_only_in_float_lanes() {
    let out = converted("let a=vec(-0,0,-0.0); let b=-0;");
    assert!(
        out.contains("vec3(-0.0,0,-0.0)") && out.ends_with("let b=-0;"),
        "{out}"
    );
    assert_eq!(converted(&out), out);
}
#[test]
fn lexical_scopes_and_legacy_mutation() {
    let out = converted(
        "let score = 0; func add() { score += 1; } func nested() { let score = 7; return score; }",
    );
    assert!(out.starts_with("var score"));
    assert!(out.contains("let score = 7;"));
    let out = converted("for (let theme in themes) { show(theme); }");
    assert!(!out.contains("let theme"));
}
#[test]
fn template_strings_and_comments_are_distinct() {
    let src = "// `untouched`\nlet s = \"`also untouched`\"; let label = `score: {box(\"}\")} \\{literal}`; let v = `{x}`;";
    let out = converted(src);
    assert!(out.starts_with("// `untouched`\nlet s = \"`also untouched`\";"));
    assert!(out.contains("$\"score: {box(\"}\")} {{literal}}\""));
    assert!(out.ends_with("$\"{x}\";"));
}
#[test]
fn data_documentation_shape_and_rounding() {
    let src = "// @doc Score\nshape Item { value: number } let a: Item = { value: 0.6 }; let b = { \"key\": 1, \"a-b\": 2 }";
    let out = converted(src);
    assert!(out.starts_with("/// Score"));
    assert!(out.contains("value: float"));
    assert!(out.contains("let a: Item = { value: 0.6000000238418579 }"));
    assert!(out.ends_with("let b = new { key: 1, \"a-b\": 2 };"));
    assert_eq!(converted(&out), out);
}
#[test]
fn layout_tree_keeps_relationships_and_sibling_order() {
    let src = "#define layout\nlet root = compositor.stack({ padding: vec(1, 2, 3, 4) });\nlet a = compositor.panel({parent: root});\nlet b = compositor.label({parent: root, text: \"@hud.title\", color: vec(1, 0, 0, 1)});\nlet c = compositor.button({parent:a, size:vec(40, 20)});";
    let out = converted(src);
    assert!(out.starts_with("layout\n"));
    assert!(out.contains("stack root {"));
    assert!(out.contains("padding: (1, 2, 3, 4)"));
    assert!(out.contains("text: $hud.title"));
    assert!(out.contains("color: 0xff0000ff"));
    assert!(!out.contains("parent:"));
    assert!(out.find("panel a").unwrap() < out.find("button c").unwrap());
    assert!(out.find("button c").unwrap() < out.find("label b").unwrap());
    assert_eq!(converted(&out), out);
}
#[test]
fn forests_and_dynamic_parents_require_review() {
    let (tree, notes) = migrate("#define layout\ncompositor.button({}); compositor.stack({});");
    assert!(tree.starts_with("layout\npanel {"));
    assert!(
        notes
            .iter()
            .any(|n| n.kind == Kind::Review && n.message.contains("Multiple roots"))
    );
    let (script, notes) = migrate("#define layout\ncompositor.label({parent: find()});");
    assert!(script.contains("compositor.label"));
    assert!(
        notes
            .iter()
            .any(|n| n.kind == Kind::Review && n.message.contains("imperative"))
    );
}
#[test]
fn manual_work_is_visible() {
    for src in [
        "#if defined(x)\nlet x = 1;\n#endif",
        "let x = `broken;",
        "let broken = [1,;",
    ] {
        assert!(migrate(src).1.iter().any(|n| n.kind == Kind::Error));
    }
    let (_, notes) = migrate("func draw(a = 2) { include(\"x.hor\"); host.show(a); }");
    for needle in ["host", "include", "null"] {
        assert!(
            notes
                .iter()
                .any(|n| n.kind == Kind::Review && n.message.contains(needle))
        );
    }
}
#[test]
fn truncated_utf8_legacy_input() {
    let src =
        "#define layout\n// 水\nlet a = compositor.label({ text: `🌍 {s}`, size: vec(1,2) });";
    for (i, _) in src.char_indices().step_by(if cfg!(miri) { 18 } else { 1 }) {
        let _ = migrate(&src[..i]);
    }
}
