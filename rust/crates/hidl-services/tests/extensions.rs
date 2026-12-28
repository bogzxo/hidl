//! Extensions of Hex in the editor.
use hidl_services::{Analysis, analysis::Position};

const PROJECT: &str = "project { name: \"todo\", namespace: Todo, version: 1.0.0, typing: strict, extension: { about: \"All of them.\", settings: { tag: { title: \"Tag\", about: \"What is looked for.\", default: \"TODO\" }, most: { default: 5 } } } }";

/// An extension with one script, and the place of `|` in it.
fn open(script: &str) -> (Analysis, Position) {
    let caret = script.find('|').expect("a caret");
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&["todo"]).unwrap();
    analysis.set_file("todo/project.hor", PROJECT).unwrap();
    analysis.set_file("todo/main.hor", script.replacen('|', "", 1)).unwrap();
    (analysis, Position::new(1, caret - script.find('\n').unwrap() - 1))
}

#[test]
fn what_hex_can_do_is_in_the_list_with_its_text() {
    let (analysis, place) = open("namespace Todo;\nfunc main() { hex.| }\n");
    let items = analysis.completions("todo/main.hor", place).unwrap();
    let labels: Vec<_> = items.iter().map(|item| item.candidate.label.as_str()).collect();
    for wanted in ["say", "menu", "selection", "Position", "every", "on_save"] {
        assert!(labels.contains(&wanted), "{wanted} {labels:?}");
    }
    // What Hex and its library have between them is nobody's affair.
    assert!(labels.iter().all(|label| !label.starts_with("__") && !matches!(*label, "call" | "runs" | "keep")), "{labels:?}");
}

#[test]
fn a_function_of_hex_has_a_text_and_no_place() {
    let (analysis, place) = open("namespace Todo;\nfunc main() { hex.sa|y(\"a\"); }\n");
    assert_eq!(analysis.diagnostics("todo/main.hor").unwrap(), []);
    let hover = analysis.hover("todo/main.hor", place).unwrap().expect("a text");
    assert!(hover.documentation.is_some_and(|text| text.starts_with("Shows a message in the status bar")));
    assert_eq!(analysis.goto("todo/main.hor", place).unwrap(), None);
    assert_eq!(analysis.rename("todo/main.hor", place, "tell").unwrap(), None);
    assert_eq!(analysis.file_paths(), ["todo/main.hor", "todo/project.hor"]);
}

#[test]
fn a_project_becomes_an_extension_while_it_is_open() {
    let (mut analysis, _) = open("namespace Todo;\nfunc main() { hex.say(\"a\"); }|\n");
    analysis.set_file("todo/project.hor", "project { name: \"todo\", namespace: Todo, version: 1.0.0 }").unwrap();
    assert_eq!(analysis.diagnostics("todo/main.hor").unwrap().len(), 1);
    analysis.set_file("todo/project.hor", PROJECT).unwrap();
    assert_eq!(analysis.diagnostics("todo/main.hor").unwrap(), []);
}

#[test]
fn the_settings_are_still_offered_while_a_line_of_the_project_is_not_finished() {
    let (mut analysis, place) = open("namespace Todo;\nfunc main() { println(settings.|); }\n");
    analysis.set_file("todo/project.hor", PROJECT.replace("most: {", "least: { default: }, most: {")).unwrap();
    let offered = analysis.completions("todo/main.hor", place).unwrap();
    let labels: Vec<_> = offered.iter().map(|item| item.candidate.label.as_str()).collect();
    assert!(labels.contains(&"most") && labels.contains(&"tag"), "{labels:?}");
    // The mistake is told all the same, and gone with it.
    let mistakes = |analysis: &Analysis| ["todo/project.hor", "todo/main.hor"].map(|path| {
        let found = analysis.diagnostics(path).unwrap();
        found.iter().filter(|one| one.location.path == "todo/project.hor").count()
    });
    assert_eq!(mistakes(&analysis), [1, 1]);
    analysis.set_file("todo/project.hor", PROJECT).unwrap();
    assert_eq!(mistakes(&analysis), [0, 0]);
    // One that could never be read has nothing to go on with.
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&["todo"]).unwrap();
    analysis.set_file("todo/project.hor", PROJECT.replace("most: {", "least: { default: }, most: {")).unwrap();
    analysis.set_file("todo/main.hor", "namespace Todo;\nfunc main() { println(settings.most); }\n").unwrap();
    assert_eq!(mistakes(&analysis), [1, 1]);
}

#[test]
fn a_project_somebody_writes_in_takes_nothing_from_another_one() {
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&["one", "two"]).unwrap();
    for name in ["one", "two"] {
        analysis.set_file(&format!("{name}/project.hor"), format!("project {{ name: \"{name}\", namespace: Main, version: 1.0.0 }}")).unwrap();
        analysis.set_file(&format!("{name}/main.hor"), "namespace Main;\nclass Ship { public: var fuel: int = 1; }\nlet ship = Ship();\nfunc tick() { println(ship.); }\n").unwrap();
    }
    analysis.set_file("one/project.hor", "project { name: \"one\", namespace: Main, version: }").unwrap();
    for name in ["one", "two"] {
        let offered = analysis.completions(&format!("{name}/main.hor"), Position::new(3, 27)).unwrap();
        assert!(offered.iter().any(|item| item.candidate.label == "fuel"), "{name}");
    }
}

#[test]
fn the_settings_are_members_with_their_types() {
    let (mut analysis, place) = open("namespace Todo;\nfunc main() { println(settings.|); }\n");
    let labels = |analysis: &Analysis| -> Vec<_> {
        analysis.completions("todo/main.hor", place).unwrap().into_iter().map(|item| item.candidate.label).collect()
    };
    // In the order of the alphabet, as the members of everything else.
    assert_eq!(labels(&analysis), ["most", "tag"]);
    // A new one is there as soon as it is written, and all of them are there again after a line that wasn't finished. What
    // is offered meanwhile is asked for below.
    let more = PROJECT.replace("most: {", "least: { default: 1 }, most: {");
    analysis.set_file("todo/project.hor", more.clone()).unwrap();
    assert_eq!(labels(&analysis), ["least", "most", "tag"]);
    analysis.set_file("todo/project.hor", more.replace("default: 1 }", "default: }")).unwrap();
    analysis.set_file("todo/project.hor", more).unwrap();
    assert_eq!(labels(&analysis), ["least", "most", "tag"]);

    let (analysis, place) = open("namespace Todo;\nfunc main() { println(settings.ta|g); }\n");
    assert_eq!(analysis.diagnostics("todo/main.hor").unwrap(), []);
    let hover = analysis.hover("todo/main.hor", place).unwrap().expect("a text");
    assert_eq!(hover.documentation.as_deref(), Some("What is looked for."));
}
