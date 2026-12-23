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
        ["target", "config", "profile"]
    );
    assert_eq!(labels("@if(pro|) func f() { }")[0], "profile");
    assert_eq!(labels("@if(profile.|) func f() { }"), ["debug"]);
    assert_eq!(labels("@if(target.|) func f() { }"), ["os", "arch"]);
    assert_eq!(
        labels("@if(target.os == |) func f() { }")[..2],
        ["windows", "macos"]
    );
    assert_eq!(labels("@if(target.arch == |) func f() { }")[0], "x86_64");
    assert_eq!(
        labels("@if(profile.debug && config.|) func f() { }"),
        ["trace", "level"]
    );
}

#[test]
fn the_same_names_in_a_script_are_its_own() {
    // Here `target` is a variable like any other.
    let own = labels("func f(target: text) { let a = target.|; }");
    assert!(!own.iter().any(|label| label == "arch"), "{own:?}");
}

/// The codes of what is reported, in a script alone and in one of a project.
fn codes(source: &str) -> [Vec<&'static str>; 2] {
    [false, true].map(|in_project| {
        let mut analysis = Analysis::new();
        if in_project {
            analysis
                .set_file("project.hor", PROJECT.to_owned())
                .unwrap();
        }
        analysis.set_file("a.hor", source.to_owned()).unwrap();
        let found = analysis.diagnostics("a.hor").unwrap();
        found.iter().map(|found| found.code).collect()
    })
}

#[test]
fn both_sides_of_a_condition_are_there() {
    let none: [Vec<&str>; 2] = Default::default();
    let twice = "@if(target.os == \"web\") func a(): int => 1;\n@if(target.os != \"web\") func a(): int => 2;\n\
                 func b(): int => a();";
    assert_eq!(codes(twice), none);
    let members = "class A { public: @if(profile.debug) func a(): int => 1; @if(!profile.debug) func a(): int => 2; }";
    assert_eq!(codes(members), none);
    let wrong = "@if(target.os == \"window\") func a(): int => 1;";
    assert_eq!(codes(wrong), [["C005"], ["C005"]]);
    let twice = "func a(): int => 1; func a(): int => 2;";
    assert_eq!(codes(twice), [["R003"], ["R003"]]);
}
