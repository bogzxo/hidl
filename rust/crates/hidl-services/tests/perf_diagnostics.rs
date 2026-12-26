//! Tests for 4-severity LSP diagnostics, safe `Fix`-only quick fixes, `source.fixAll.hidl`,
//! and live isolation/performance diagnostics (`C001–C005`, `S002`, `S004`, `S005`).

use hidl_services::{
    Analysis,
    analysis::{Applicability, Severity, WorkspaceEdit},
    lsp::{
        json::Json,
        wire::{read_message, write_message},
    },
    serve_lsp_io,
};
use std::io::Cursor;

fn apply_edits(analysis: &Analysis, path: &str, edit: &WorkspaceEdit) -> String {
    let mut text = analysis.text(path).expect("source text").to_owned();
    let Some(edits) = edit.changes.get(path) else {
        return text;
    };
    let mut byte_edits: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|e| {
            let start = analysis.offset(path, e.range.start).expect("start offset");
            let end = analysis.offset(path, e.range.end).expect("end offset");
            (start, end, e.new_text.as_str())
        })
        .collect();
    byte_edits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (start, end, replacement) in byte_edits {
        text.replace_range(start..end, replacement);
    }
    text
}

fn lsp_open_and_collect_diagnostics(uri: &str, source: &str) -> Vec<Json> {
    let mut input = Vec::new();
    let mut init = Json::object();
    init.insert("jsonrpc", Json::from("2.0"));
    init.insert("id", Json::Int(1));
    init.insert("method", Json::from("initialize"));
    init.insert("params", Json::object());
    write_message(&mut input, &init).expect("write initialize");

    let mut initialized = Json::object();
    initialized.insert("jsonrpc", Json::from("2.0"));
    initialized.insert("method", Json::from("initialized"));
    initialized.insert("params", Json::object());
    write_message(&mut input, &initialized).expect("write initialized");

    let mut doc = Json::object();
    doc.insert("uri", Json::from(uri));
    doc.insert("languageId", Json::from("hidl"));
    doc.insert("version", Json::Int(1));
    doc.insert("text", Json::from(source));
    let mut did_open_params = Json::object();
    did_open_params.insert("textDocument", doc);
    let mut did_open = Json::object();
    did_open.insert("jsonrpc", Json::from("2.0"));
    did_open.insert("method", Json::from("textDocument/didOpen"));
    did_open.insert("params", did_open_params);
    write_message(&mut input, &did_open).expect("write didOpen");

    let mut shutdown = Json::object();
    shutdown.insert("jsonrpc", Json::from("2.0"));
    shutdown.insert("id", Json::Int(2));
    shutdown.insert("method", Json::from("shutdown"));
    shutdown.insert("params", Json::Null);
    write_message(&mut input, &shutdown).expect("write shutdown");

    let mut exit = Json::object();
    exit.insert("jsonrpc", Json::from("2.0"));
    exit.insert("method", Json::from("exit"));
    exit.insert("params", Json::Null);
    write_message(&mut input, &exit).expect("write exit");

    let mut output = Vec::new();
    serve_lsp_io(Cursor::new(input), &mut output).expect("serve_lsp_io");

    let mut reader = Cursor::new(output);
    let mut published = Vec::new();
    while let Ok(Some(msg)) = read_message(&mut reader) {
        if msg.get("method").and_then(Json::as_str) == Some("textDocument/publishDiagnostics")
            && let Some(diags) = msg
                .get("params")
                .and_then(|p| p.get("diagnostics"))
                .and_then(Json::as_array)
        {
            published.extend(diags.iter().cloned());
        }
    }
    published
}

#[test]
fn prose_help_on_isolation_diagnostic_does_not_produce_replace_with_quickfix() {
    let source = r#"
var shared_counter: int = 0;

thread func worker(n: int): int {
    shared_counter + n
}
"#;
    let mut analysis = Analysis::new();
    analysis.set_file("main.hor", source).unwrap();

    let diags = analysis.diagnostics("main.hor").unwrap();
    let iso = diags
        .iter()
        .find(|d| d.code.starts_with("C00"))
        .unwrap_or_else(|| panic!("expected C00x isolation diagnostic, got: {diags:#?}"));
    assert!(iso.severity.is_error());

    let actions = analysis
        .code_actions("main.hor", iso.location.range)
        .unwrap();
    assert!(
        !actions.iter().any(|a| a.title.starts_with("Replace with ")),
        "human prose advice must never generate a destructive 'Replace with' quick fix: {actions:#?}"
    );
}

#[test]
fn machine_applicable_perf_fix_produces_preferred_quickfix_and_cleans_warning() {
    // `S002`: `dynamic` parameter where every call site passes a single concrete type (`int`),
    // or `S005`: mixed `f32`/`f64` arithmetic.
    let cases = [
        (
            "s002.hor",
            r#"
func double_val(x: dynamic): int {
    x + x
}
func main(): int {
    double_val(21)
}
"#,
            "S002",
        ),
        (
            "s005.hor",
            r#"
func scale(x: f32): f64 {
    x + 1.5
}
func main(): int {
    scale(2.0f) as int
}
"#,
            "S005",
        ),
    ];

    let mut verified_any = false;
    for (path, source, expected_code) in cases {
        let mut analysis = Analysis::new();
        analysis.set_file(path, source).unwrap();

        let diags = analysis.diagnostics(path).unwrap().to_vec();
        let Some(perf) = diags.iter().find(|d| d.code == expected_code) else {
            continue;
        };
        let has_machine_fix = perf
            .fixes
            .iter()
            .any(|f| f.applicability == Applicability::MachineApplicable);
        if !has_machine_fix {
            continue;
        }
        verified_any = true;

        let actions = analysis.code_actions(path, perf.location.range).unwrap();
        let quickfix = actions
            .iter()
            .find(|a| a.kind == "quickfix" && a.is_preferred)
            .unwrap_or_else(|| {
                panic!("expected preferred quickfix for {expected_code}, got: {actions:#?}")
            });
        assert!(
            actions.iter().any(|a| a.kind == "source.fixAll.hidl"),
            "expected source.fixAll.hidl action when MachineApplicable fixes exist: {actions:#?}"
        );

        let patched = apply_edits(&analysis, path, &quickfix.edit);
        assert_ne!(patched, source, "quickfix edit should modify source");
        analysis.set_file(path, &patched).unwrap();

        let after = analysis.diagnostics(path).unwrap();
        assert!(
            !after.iter().any(|d| d.severity.is_error()),
            "patched {path} should have 0 errors, got: {after:#?}\nsource:\n{patched}"
        );
        assert!(
            !after.iter().any(|d| d.code == expected_code),
            "patched {path} should clear {expected_code}, got: {after:#?}\nsource:\n{patched}"
        );
    }

    assert!(
        verified_any,
        "expected at least one of S002 or S005 to emit a MachineApplicable Fix"
    );
}

#[test]
fn a_list_made_in_a_hot_loop_publishes_lsp_warning_severity_2_and_compiles() {
    let source = r#"
thread func made(): int {
    var total: int = 0;
    for i in 0..8 {
        let pair = [i, i];
        total += pair.length;
    }
    total
}
"#;
    let mut analysis = Analysis::new();
    analysis.set_file("main.hor", source).unwrap();

    let diags = analysis.diagnostics("main.hor").unwrap();
    let s004 = diags
        .iter()
        .find(|d| d.code == "S004")
        .unwrap_or_else(|| panic!("expected S004 warning, got: {diags:#?}"));
    assert_eq!(s004.severity, Severity::Warning);
    assert_eq!(s004.severity.lsp_code(), 2);
    assert!(!s004.severity.is_error());

    // Compilation must still succeed with a program when only S004 warning is present.
    let report = hidl_compiler::compile_report(
        &[hidl_compiler::Module {
            path: "main.hor",
            source,
        }],
        hidl_compiler::Profile::Dev,
        hidl_compiler::TypingMode::Loose,
    );
    assert!(
        report.program.is_some(),
        "S004 warning must not fail compilation: {:#?}",
        report.diagnostics
    );

    // Verify LSP `textDocument/publishDiagnostics` emits severity == 2 and code == "S004".
    let published = lsp_open_and_collect_diagnostics("file:///main.hor", source);
    let lsp_s004 = published
        .iter()
        .find(|d| d.get("code").and_then(Json::as_str) == Some("S004"))
        .unwrap_or_else(|| panic!("expected S004 in LSP publishDiagnostics, got: {published:#?}"));
    assert_eq!(lsp_s004.get("severity").and_then(Json::as_i64), Some(2));
    assert_eq!(lsp_s004.get("source").and_then(Json::as_str), Some("hidl"));
}
