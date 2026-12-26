//! The hint for a `bool` that only remembers what `once` and `when` remember by themselves.
use hidl_compiler::{Module, Profile, Severity, TypingMode, compile_report};

fn found(source: &str) -> Vec<(String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    assert!(output.diagnostics.iter().all(|d| !d.severity.is_error()), "{source}\n{:?}", output.diagnostics);
    let told = output.diagnostics.into_iter().filter(|d| d.code == "W017");
    told.map(|d| {
        assert!(matches!(d.severity, Severity::Hint), "it is an offer");
        (d.site.span.text(source).unwrap().to_owned(), d.message)
    })
    .collect()
}

/// A door with `flag` and a function with `body`, which can also be all of the class.
fn door(body: &str) -> String {
    format!("class Door {{ var done: bool = false; public: var near: bool = true; var seen: int = 0; {body} }}\nfunc main() {{ let door = Door(); door.seen = 1; }}")
}

#[test]
fn a_field_that_only_remembers_is_offered_the_word_that_does_it() {
    let ran = "'done' only remembers that this ran.";
    for (body, place, says) in [
        ("func look() { if this.near && !this.done { this.done = true; this.seen += 1; } }", "!this.done", format!("{ran} `once` does that by itself, as in `once this.near {{ … }}`.")),
        ("func look() { if !this.done && this.near && this.seen < 4 { this.seen += 1; this.done = true; } }", "!this.done", format!("{ran} `once` does that by itself, as in `once this.near && this.seen < 4 {{ … }}`.")),
        ("func look() { if !this.done { this.done = true; this.seen += 1; } }", "!this.done", format!("{ran} A `once func` does that by itself.")),
        ("func look() { if !done { done = true; seen += 1; } }", "!done", format!("{ran} A `once func` does that by itself.")),
        ("func look() { if this.done { return; } this.done = true; this.seen += 1; }", "this.done", format!("{ran} A `once func` does that by itself, and `reset()` lets it run again.")),
        ("async func look() { if this.done { return; } this.done = true; await 1s; this.seen += 1; }", "this.done", format!("{ran} A `once async func` does that by itself, and `reset()` lets it run again.")),
        ("func look() { if this.near && !this.done { this.seen += 1; } this.done = this.near; }", "!this.done", "'done' only remembers whether this was true before. `when` does that by itself, as in `when this.near { … }`.".into()),
    ] {
        assert_eq!(found(&door(body)), [(place.to_owned(), says)], "{body}");
    }
}

/// Whatever else asks for the field or sets it would lose it, and some of these run another number of times than `once`.
#[test]
fn a_field_that_does_more_stays() {
    for body in [
        "func look() { if !this.done { this.done = true; } } func again() { this.done = false; }",
        "func look() { if !this.done { this.done = true; } print(this.done); }",
        "func look() { if !this.done { this.done = true; } else { this.seen += 1; } }",
        "func look() { if !this.done { this.seen += 1; if this.seen > 3 { return; } this.done = true; } }",
        "func look() { if !this.done || this.near { this.done = true; } }",
        "func look() { for i in 0..3 { if this.near && !this.done { this.done = true; } } }",
        "func look() { if this.near && !this.done { this.seen += 1; } this.done = this.seen > 1; }",
        "func look() { if this.near && !this.done { this.seen += 1; this.done = this.seen > 3; } }",
    ] {
        assert_eq!(found(&door(body)), [], "{body}");
    }
    let public = "class Door { public: var done: bool = false; func look() { if !this.done { this.done = true; } } }\nfunc main() { let door = Door(); door.look(); print(door.done); }";
    assert_eq!(found(public), []);
}
