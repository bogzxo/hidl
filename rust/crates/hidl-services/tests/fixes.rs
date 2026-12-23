//! What the menu of fixes offers.
use hidl_services::Analysis;

/// The titles offered for the first problem of `source`, the preferred one marked.
fn offered(source: &str) -> Vec<String> {
    let mut app = Analysis::default();
    app.set_file("main.hor", source).unwrap();
    let range = app.diagnostics("main.hor").unwrap()[0].location.range;
    let actions = app.code_actions("main.hor", range).unwrap();
    let mark = |preferred| if preferred { "*" } else { "" };
    actions
        .into_iter()
        .map(|action| format!("{}{}", mark(action.is_preferred), action.title))
        .collect()
}

#[test]
fn a_misspelled_name_is_changed_to_the_ones_next_to_it() {
    for (wrong, right) in [
        ("clmp(1.0, 0.0, 2.0)", "clamp"),
        ("prinln(\"a\")", "println"),
        ("pritnln(\"a\")", "println"),
    ] {
        let offered = offered(&format!("func go() {{ {wrong}; }}"));
        let first = offered.first().map(String::as_str);
        assert_eq!(
            first,
            Some(&*format!("*Change to `{right}`")),
            "{offered:?}"
        );
    }
    let offered = offered("func go() { zzyzx(1); }");
    assert!(offered.is_empty(), "{offered:?}");
}

#[test]
fn only_a_file_of_the_old_language_is_offered_the_migration() {
    let is_offered = |source: &str| {
        let mut app = Analysis::default();
        app.set_file("main.hor", source).unwrap();
        let end = hidl_services::analysis::Position::new(0, 1);
        let start = hidl_services::analysis::Position::new(0, 0);
        let range = hidl_services::analysis::Range { start, end };
        let actions = app.code_actions("main.hor", range).unwrap();
        actions
            .iter()
            .any(|action| action.title.starts_with("Migrate"))
    };
    // The migration would write 0.05 with all the digits of the old number.
    assert!(!is_offered(
        "func go(): float {\n    // same\n    // same\n    0.05\n}"
    ));
    assert!(is_offered(
        "func go() { for (let a in [1]) { println(a); } }"
    ));
    assert!(is_offered("shape Item { value: number }"));
}
