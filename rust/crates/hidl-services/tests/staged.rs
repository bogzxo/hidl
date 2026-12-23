//! Suggestions in what is worked out while a project is built.
use hidl_services::{Analysis, analysis::Position};

const PROJECT: &str = "project {\n    name: \"Try\",\n    options: {\n        /// Report each step.\n        trace: false,\n        \
                       level: 3,\n    },\n}\n";

fn labels(text: &str) -> Vec<String> {
    let caret = text.find('|').expect("a caret");
    let mut analysis = Analysis::new();
    analysis
        .set_file("project.hor", PROJECT.to_owned())
        .unwrap();
    analysis
        .set_file("scripts/a.hor", text.replacen('|', "", 1))
        .unwrap();
    let items = analysis
        .completions("scripts/a.hor", Position::new(0, caret))
        .unwrap();
    for item in &items {
        if item.candidate.label == "trace" {
            assert_eq!(
                item.candidate.documentation.as_deref(),
                Some("Report each step.\n\nDefault: `false`")
            );
        }
    }
    items.into_iter().map(|item| item.candidate.label).collect()
}

#[test]
fn a_guard_offers_what_is_known_while_building() {
    assert_eq!(
        labels("@if(|) func f() { }"),
        ["target", "config", "debug", "profile"]
    );
    assert_eq!(labels("@if(de|) func f() { }")[0], "debug");
    assert_eq!(
        labels("@if(target.|) func f() { }"),
        ["os", "arch", "has_jit"]
    );
    assert_eq!(
        labels("@if(target.os == |) func f() { }")[..2],
        ["windows", "macos"]
    );
    assert_eq!(
        labels("@if(debug && config.|) func f() { }"),
        ["trace", "level"]
    );
    assert_eq!(labels("comptime if (target.arch == |) { }")[0], "x86_64");
    assert_eq!(
        labels("const os = comptime target.|;"),
        ["os", "arch", "has_jit"]
    );
}

#[test]
fn the_same_names_in_a_script_are_its_own() {
    // Here `target` is a variable like any other.
    let own = labels("func f(target: text) { let a = target.|; }");
    assert!(!own.iter().any(|label| label == "has_jit"), "{own:?}");
}
