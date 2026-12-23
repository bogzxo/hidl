//! Completion, hover and signature help for the standard library.
use hidl_services::analysis::*;

fn analysis(source: &str) -> Analysis {
    let mut a = Analysis::new();
    a.set_file("m", source).unwrap();
    a
}

/// The position right after the last `needle`.
fn after(a: &Analysis, needle: &str) -> Position {
    a.position(
        "m",
        a.text("m").unwrap().rfind(needle).unwrap() + needle.len(),
    )
    .unwrap()
}

fn labels(source: &str, needle: &str) -> Vec<String> {
    let a = analysis(source);
    a.completions("m", after(&a, needle))
        .unwrap()
        .into_iter()
        .map(|c| c.candidate.label)
        .collect()
}

#[track_caller]
fn has(labels: &[String], wanted: &[&str]) {
    for name in wanted {
        assert!(labels.iter().any(|l| l == name), "{name} not in {labels:?}");
    }
}

#[test]
fn members_complete_under_every_spelling() {
    for source in [
        "let a = json.",
        "let a = core.json.",
        "let a = std.json.",
    ] {
        has(&labels(source, "json."), &["parse", "stringify"]);
    }
    has(&labels("let a = http.", "http."), &["get", "post"]);
    has(&labels("let a = std.", "std."), &["json", "fs", "path"]);
    has(&labels("let a = core.", "core."), &["json", "regex", "crypto"]);
}

#[test]
fn a_declaration_hides_the_library() {
    let found = labels("let json = 1; let a = json.", "json.");
    assert!(!found.iter().any(|l| l == "stringify"), "{found:?}");
}

#[test]
fn module_names_complete() {
    has(&labels("let a = jso", "jso"), &["json"]);
    has(&labels("let a = rege", "rege"), &["regex"]);
}

#[test]
fn functions_and_modules_have_hover_text() {
    let a = analysis("let a = fs.read_text(\"x\"); let b = \"fs.read_text\";");
    let hover = a
        .hover("m", a.position("m", 12).unwrap())
        .unwrap()
        .expect("hover on a function");
    assert_eq!(
        hover.declaration,
        "func core.fs.read_text(path: text): text"
    );
    assert_eq!(
        hover.documentation.as_deref(),
        Some("Read a whole UTF-8 file as text.")
    );
    let module = a
        .hover("m", a.position("m", 9).unwrap())
        .unwrap()
        .expect("hover on a module");
    assert_eq!(module.declaration, "module core.fs");
    // Nothing inside a string.
    assert!(a.hover("m", after(&a, "\"fs.read")).unwrap().is_none());
}

#[test]
fn signature_help_shows_optional_parameters() {
    let a = analysis("let a = std.http.get(\"u\", ");
    let help = a
        .signature_help("m", after(&a, "\"u\", "))
        .unwrap()
        .expect("signature help");
    assert_eq!(help.active_parameter, 1);
    let label = &help.signatures[help.active_signature].label;
    assert!(
        label.starts_with("core.http.get(") && label.contains("headers: map?"),
        "{label}"
    );
}
