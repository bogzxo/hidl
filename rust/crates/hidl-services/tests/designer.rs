//! The changes a layout designer makes, as edits of the code somebody wrote.

use hidl_services::analysis::{DesignValue, DesignerOp, apply_designer_ops};

const LAYOUT: &str = "layout
// The page.
stack page {
    spacing: 4,
    label title { text: \"Hi\" }, // first
    // The two buttons.
    button yes { text: \"Yes\" },
    button no { text: yes.text },
}
";

fn changed(text: &str, op: DesignerOp) -> String {
    apply_designer_ops("x.layout.hor", text, &[op])
        .unwrap()
        .text
}

fn refused(text: &str, op: DesignerOp) -> String {
    apply_designer_ops("x.layout.hor", text, &[op])
        .unwrap_err()
        .message
}

fn code(parent: &str, index: Option<usize>, code: &str) -> DesignerOp {
    DesignerOp::InsertCode {
        parent: parent.into(),
        index,
        code: code.into(),
    }
}

fn wrap(nodes: &[&str], name: &str) -> DesignerOp {
    let nodes = nodes.iter().map(|id| (*id).to_owned()).collect();
    DesignerOp::WrapComponents {
        nodes,
        kind: "panel".into(),
        name: Some(name.into()),
    }
}

#[test]
fn a_property_is_set_and_nothing_else_moves() {
    let set = |name: &str, value| DesignerOp::SetProperty {
        node: "0.0".into(),
        name: name.into(),
        value,
    };
    assert_eq!(
        changed(LAYOUT, set("text", DesignValue::Text("Ho".into()))),
        LAYOUT.replace("\"Hi\"", "\"Ho\"")
    );
    assert_eq!(
        changed(LAYOUT, set("anchor", DesignValue::Word("top".into()))),
        LAYOUT.replace("\"Hi\"", "\"Hi\", anchor: top")
    );
}

/// Whatever is worked out while the layout runs is one expression. Two of them, or the end of the property, would change more.
#[test]
fn a_property_takes_any_expression_and_only_one() {
    let set = |code: &str| DesignerOp::SetProperty {
        node: "0.0".into(),
        name: "text".into(),
        value: DesignValue::Expression(code.into()),
    };
    for code in [
        "$\"GOLD {scene.Hero.coins}\"",
        "yes.text + \"!\"",
        "state.open ? \"Close\" : \"Open\"",
        "name_of(1)",
    ] {
        assert_eq!(changed(LAYOUT, set(code)), LAYOUT.replace("\"Hi\"", code));
    }
    for code in ["", "1, 2", "1; 2", "1); let b = (2", "(1", "\"a\" }, label b { text: \"c\""] {
        assert!(
            refused(LAYOUT, set(code)).contains("isn't a single HIDL expression"),
            "{code}"
        );
    }
}

#[test]
fn copied_code_goes_in_with_what_is_in_it_and_with_free_names() {
    let copy = "// The two buttons.\nbutton yes { text: \"Yes\" },\nstack more {\n    label yes_2 { text: yes.text },\n}";
    let after = changed(LAYOUT, code("0", Some(1), copy));
    assert_eq!(
        after,
        LAYOUT.replace(
            "    // The two buttons.\n",
            "    // The two buttons.
    button yes_3 { text: \"Yes\" },
    stack more {
        label yes_2 { text: yes_3.text },
    },
    // The two buttons.\n"
        )
    );
    // Into something that is empty, and at the end.
    let empty = "layout\nstack page {\n    panel box {},\n}\n";
    assert_eq!(
        changed(empty, code("0.0", None, "label a { text: \"A\" }")),
        "layout\nstack page {\n    panel box {\n        label a { text: \"A\" },\n    },\n}\n"
    );
}

#[test]
fn code_that_is_no_component_is_refused() {
    for wrong in [
        "",
        "text: \"a\"",
        "let a = compositor.label({});",
        "label a { } }, stack b { label c {}",
    ] {
        let why = refused(LAYOUT, code("0", None, wrong));
        assert!(why.contains("component"), "{wrong}: {why}");
    }
}

#[test]
fn components_are_put_into_a_new_one_with_their_comments() {
    assert_eq!(
        changed(LAYOUT, wrap(&["0.2", "0.0"], "group")),
        "layout
// The page.
stack page {
    spacing: 4,
    panel group {
        label title { text: \"Hi\" }, // first
        button no { text: yes.text },
    },
    // The two buttons.
    button yes { text: \"Yes\" },
}
"
    );
    let line = "layout\nstack page { label a {}, label b {}, label c {} }\n";
    let after = changed(line, wrap(&["0.1", "0.2"], "group"));
    assert_eq!(
        after.split_whitespace().collect::<Vec<_>>().join(" "),
        "layout stack page { label a {}, panel group { label b {}, label c {}, }, }"
    );
}

#[test]
fn only_neighbours_are_grouped() {
    let nested = "layout\nstack page {\n    panel box { label a {} },\n    label b {},\n}\n";
    assert!(refused(nested, wrap(&["0.0.0", "0.1"], "group")).contains("with the same parent"));
    assert!(refused(nested, wrap(&["0"], "group")).contains("root"));
    assert!(refused(nested, wrap(&["0.1"], "a")).contains("duplicate component name"));
}

#[test]
fn removing_the_last_inline_property_drops_its_comma() {
    let start = "layout\nstack hud {\n    label coins { text: \"COINS\", size: 120x24 },\n}\n";
    let remove = |name: &str| DesignerOp::RemoveProperty {
        node: "0.0".into(),
        name: name.into(),
    };
    assert_eq!(changed(start, remove("size")), start.replace(", size: 120x24", ""));
    assert_eq!(changed(start, remove("text")), start.replace("text: \"COINS\", ", ""));

    let inline = "layout\nstack page { label a {}, label b {} }\n";
    assert_eq!(
        changed(inline, DesignerOp::RemoveComponent { node: "0.1".into() }),
        "layout\nstack page { label a {} }\n"
    );
}

#[test]
fn wrapping_or_moving_the_last_inline_component_keeps_the_comma_before_it() {
    let inline = "layout\nstack page { label a {}, label b {} }\n";
    let wrapped = changed(inline, wrap(&["0.1"], "group"));
    assert_eq!(
        wrapped.split_whitespace().collect::<Vec<_>>().join(" "),
        "layout stack page { label a {}, panel group { label b {}, }, }"
    );
    let moved = changed(
        inline,
        DesignerOp::MoveComponent {
            node: "0.1".into(),
            parent: "0".into(),
            index: None,
        },
    );
    assert_eq!(
        moved.split_whitespace().collect::<Vec<_>>().join(" "),
        "layout stack page { label a {}, label b {}, }"
    );
}
