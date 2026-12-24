//! `item in all`, what it refuses, where, and with which words.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

fn errors(source: &str, mode: TypingMode) -> Vec<(String, String)> {
    let output = compile_report(
        &[Module {
            path: "t.hor",
            source,
        }],
        Profile::Debug,
        mode,
    );
    let errors = output
        .diagnostics
        .into_iter()
        .filter(|d| d.severity.is_error());
    errors
        .map(|d| {
            (
                d.site.span.text(source).unwrap().to_owned(),
                format!("{} {}", d.code, d.message),
            )
        })
        .collect()
}

#[test]
fn it_looks_into_what_holds_something() {
    let declared = "enum Mood { calm, wary } struct Hit { at: int } class Dog { }";
    for (ty, line) in [
        ("list<int>", "1 in all && 1.5 in all"),
        ("list<Mood>", "Mood.calm in all"),
        ("list<Hit>", "Hit { at: 1 } in all"),
        ("list<Dog>", "Dog() in all"),
        ("map<text, int>", "\"a\" in all"),
        ("text", "\"a\" in all"),
        ("int", "all in 0..4 && !(all in (2..3)) && all in [1, 2]"),
        ("float", "all in 0..4"),
        ("frozen list<int>", "3 in all"),
    ] {
        let source = format!("{declared} func f(all: {ty}): bool => {line};");
        for mode in [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict] {
            assert_eq!(errors(&source, mode), [], "{source}");
        }
    }
}

#[test]
fn it_says_what_can_never_be() {
    for (ty, line, place, says) in [
        (
            "list<int>",
            "\"a\" in all",
            "\"a\"",
            "text is never in a list<int>.",
        ),
        (
            "map<text, int>",
            "1 in all",
            "1",
            "`in` asks a map for a key, which is a text, and this is int.",
        ),
        (
            "text",
            "1 in all",
            "1",
            "Only a text can be in a text, and this is int.",
        ),
        (
            "int",
            "1 in all",
            "all",
            "`in` looks into a list, a map, a text or a range, and this is int.",
        ),
        ("Dog", "1 in all", "all", "and this is Dog."),
    ] {
        let source = format!("class Dog {{ }} func f(all: {ty}): bool => {line};");
        let found = errors(&source, TypingMode::Checked);
        let [(at, message)] = &found[..] else {
            panic!("{source}\n{found:?}")
        };
        assert_eq!(at, place, "{source} {message}");
        assert!(message.contains(says), "{source} {message}");
    }
}
