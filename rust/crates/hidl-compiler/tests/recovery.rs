use hidl_compiler::{Module, resolve};

/// Editor inputs can reach C2 before a parse succeeds. Check provenance and
/// every cross-arena index even on highly malformed source.
#[test]
fn malformed_editor_buffers() {
    let pieces = [
        "let ",
        "var ",
        "const ",
        "func ",
        "for ",
        "if ",
        "while ",
        " in ",
        "else ",
        " quote ",
        " \x60",
        "class ",
        "import ",
        " from ",
        "\"m\"",
        "namespace ",
        "shape ",
        "x",
        " it ",
        " this ",
        "arg",
        "n",
        "2",
        "0x",
        "()",
        "||",
        "=>",
        "(",
        ")",
        "{",
        "}",
        ";",
        "=",
        ":",
        ",",
        "[",
        "]",
        "?",
        "=>",
        "switch ",
        "true ",
        "\r\n",
        "/*",
        "*/",
        "/// ",
        " #",
        " \u{feff}",
        "🦀",
        " $\"{",
        "\"",
        "on ",
        "@",
        ".",
    ];
    let mut state = 567890_u64;
    let mut draw = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as usize % n
    };
    for _ in 0..if cfg!(miri) { 5 } else { 10000 } {
        let mut source = String::new();
        for _ in 0..draw(60) {
            source.push_str(pieces[draw(pieces.len())]);
        }
        let r = resolve(&[Module {
            path: "m",
            source: &source,
        }]);
        for e in &r.errors {
            assert!(e.site.span.text(&source).is_some());
            assert!(e.related.iter().all(|s| s.span.text(&source).is_some()));
        }
        for reference in &r.references {
            let span = reference.site.span;
            assert!(span.text(&source).is_some());
            if let Some(slot) = r.target(reference) {
                assert_eq!(span.text(&source), Some(r.binding(slot).name.as_str()));
            }
        }
    }
}
