//! Suggestions in a layout: the parts, their properties and what those can be.
use hidl_services::{
    Analysis,
    analysis::{Completion, Position},
};

fn at(text: &str) -> Vec<Completion> {
    let caret = text.find('|').expect("a caret");
    let line = text[..caret].matches('\n').count();
    let column = text[..caret]
        .rsplit('\n')
        .next()
        .unwrap()
        .encode_utf16()
        .count();
    let mut analysis = Analysis::new();
    analysis
        .set_file("layouts/a.layout.hor", text.replacen('|', "", 1))
        .unwrap();
    analysis
        .completions("layouts/a.layout.hor", Position::new(line, column))
        .unwrap()
}

fn labels(text: &str) -> Vec<String> {
    at(text)
        .into_iter()
        .map(|item| item.candidate.label)
        .collect()
}

fn has(labels: &[String], wanted: &str) -> bool {
    labels.iter().any(|label| label == wanted)
}

#[test]
fn a_word_says_what_it_does() {
    let words = at("compositor.stack({ fill: | });");
    let said = |word: &str| {
        let item = words.iter().find(|item| item.candidate.label == word);
        item.and_then(|item| item.candidate.documentation.clone())
            .unwrap_or_default()
    };
    assert_eq!(
        said("horizontal"),
        "As wide as its parent has room for. The height stays its own."
    );
    let mut all: Vec<_> = ["none", "horizontal", "vertical", "both"].map(said).into();
    all.sort_unstable();
    all.dedup();
    assert!(
        all.len() == 4 && all.iter().all(|text| !text.is_empty()),
        "{all:?}"
    );
}

#[test]
fn compositor_makes_every_part_there_is() {
    let parts = labels("let hud = compositor.|");
    for wanted in [
        "stack",
        "label",
        "progress_bar",
        "number_box",
        "tree_view",
        "group",
        "form",
    ] {
        assert!(has(&parts, wanted), "{wanted} in {parts:?}");
    }
    for unwanted in ["row", "column", "progress"] {
        assert!(!has(&parts, unwanted), "{unwanted} can't be made");
    }
    let items = at("let hud = compositor.lab|");
    assert_eq!(items[0].candidate.label, "label");
    assert_eq!(
        items[0].candidate.insert_text.as_deref(),
        Some("label({\n    $0\n})")
    );
    for item in at("let hud = compositor.|") {
        assert!(
            item.candidate.documentation.is_some(),
            "{} has no text",
            item.candidate.label
        );
    }
}

#[test]
fn a_part_offers_its_properties_and_those_of_every_part() {
    let button = labels("let ok = compositor.button({\n    label: \"OK\",\n    |\n});");
    for wanted in ["parent", "anchor", "size", "on_click", "tone", "icon"] {
        assert!(has(&button, wanted), "{wanted} in {button:?}");
    }
    for unwanted in ["label", "columns", "let", "if", "abs"] {
        assert!(!has(&button, unwanted), "{unwanted} in {button:?}");
    }
    assert!(has(&labels("let g = compositor.grid({ | });"), "columns"));
    assert_eq!(
        labels("let ok = compositor.button({\n    prim|\n});")[0],
        "primary"
    );
    let label = at("let t = compositor.label({ te| });");
    assert_eq!(
        label[0].candidate.insert_text.as_deref(),
        Some("text: \"$0\"")
    );
}

#[test]
fn a_property_offers_what_it_can_be() {
    let inside = |line: &str| labels(&format!("let a = compositor.stack({{\n    {line}\n}});"));
    assert_eq!(inside("direction: |"), ["vertical", "horizontal"]);
    assert_eq!(inside("direction: \"|\""), ["vertical", "horizontal"]);
    assert_eq!(inside("anchor: \"top|\"")[0], "top");
    assert_eq!(inside("visible: |"), ["true", "false"]);
    assert_eq!(inside("pos: |"), ["vec(0, 0)"]);
    assert!(inside("tooltip: \"|\"").is_empty());
    let quoted = at("let a = compositor.stack({\n    direction: |\n});");
    assert_eq!(
        quoted[0].candidate.insert_text.as_deref(),
        Some("\"vertical\"")
    );
}

#[test]
fn a_parent_is_a_part_above_that_can_hold_others() {
    let text = "let hud = compositor.stack({});\nlet title = compositor.label({});\nlet box = compositor.panel({});\n\
                let coins = compositor.label({\n    parent: |\n});";
    assert_eq!(labels(text), ["box", "hud"]);
}

#[test]
fn code_in_a_layout_is_code() {
    let body = labels(
        "let gap = 4;\nlet a = compositor.button({\n    on_click: func() {\n        ga|\n    },\n});",
    );
    assert!(has(&body, "gap"), "{body:?}");
    assert!(has(
        &labels("let gap = 4;\nlet a = compositor.stack({ spacing: ga| });"),
        "gap"
    ));
    assert!(has(&labels("let a = com|"), "compositor"));
}
