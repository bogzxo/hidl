//! `1 to 6` with its last number in it, and `1..6` without it: what is said about ranges that end one off.
use hidl_compiler::{Module, Profile, Severity, TypingMode, compile_report};

/// The code, the place and the fix of each hint and warning about a range.
fn told(source: &str) -> Vec<(&'static str, String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    assert!(output.diagnostics.iter().all(|one| !one.severity.is_error()), "{source}\n{:?}", output.diagnostics);
    let ranges = output.diagnostics.into_iter().filter(|one| matches!(one.code, "W021" | "W022"));
    ranges
        .map(|one| {
            assert!(matches!((one.code, one.severity), ("W021", Severity::Warning) | ("W022", Severity::Hint)));
            let [fix] = &one.fixes[..] else { panic!("{source}: {one:?}") };
            (one.code, one.site.span.text(source).unwrap().to_owned(), fix.edits[0].1.clone())
        })
        .collect()
}

fn in_a_loop(body: &str) -> String {
    format!(
        "class Bag {{ public: var items: list<int> = [1, 2]; func all() {{ for i in 0 to this.items.length {{ print(this.items[i]); }} }} }}
func go(xs: list<int>, word: text, ages: map<text, text>, any: dynamic, n: int, half: float) {{ {body} }}"
    )
}

#[test]
fn a_loop_up_to_the_length_reads_one_place_too_far() {
    let bag = ("W021", "0 to this.items.length".to_owned(), "0..this.items.length".to_owned());
    for body in [
        "for i in 0 to xs.length { print(xs[i]); }",
        "for (i in 1 to xs.length) { let x = xs[i] * 2; print(x); }",
        "for i in 0 to xs.length { if xs[i] > 2 { print(i); } }",
        "for i in 0 to xs.length { xs[i] = 3; }",
        "for i in 0 to xs.length { for x in 0..xs[i] { print(x); } }",
        "for i in 0 to word.length { print(word[i]); }",
        "for i in 0 to xs.length { if n > 3 { print(n); } print(xs[i]); break; }",
    ] {
        let all = told(&in_a_loop(body));
        assert_eq!(all[0], bag, "{body}");
        assert!(all.len() == 2 && all[1].0 == "W021" && all[1].1.contains(" to ") && all[1].2.contains(".."), "{body} {all:?}");
    }
    // Here it is right, or nobody can say.
    for body in [
        "for i in 0..xs.length { print(xs[i]); }",
        "for i in 0 to xs.length { print(i); }",
        "for i in 0 to xs.length - 1 { print(xs[i]); }",
        "for i in 0 to xs.length { if i < xs.length { print(xs[i]); } }",
        "for i in 0 to xs.length { if i == xs.length { break; } print(xs[i]); }",
        "for i in 0 to xs.length { if i > n { print(xs[i]); continue; } print(xs[i]); }",
        "for i in 0 to xs.length { let far = i < xs.length && xs[i] > 3; print(far); }",
        "for i in 0 to xs.length { print(i < xs.length ? xs[i] : 0); }",
        "for i in 1 to xs.length { print(xs[i - 1]); }",
        "for i in 0 to xs.length { print(try xs[i] else 0); }",
        "for i in 0 to xs.length { let late = () => xs[i]; print(i); }",
        "for i in 0 to ages.length { print(ages[$\"{i}\"] ?? \"\"); }",
        "for i in 0 to any.length { print(any[i]); }",
    ] {
        assert_eq!(told(&in_a_loop(body)), [bag.clone()], "{body}");
    }
}

#[test]
fn an_end_with_one_added_is_offered_the_word() {
    let first = |body: &str| told(&in_a_loop(body)).into_iter().filter(|one| one.0 == "W022").map(|one| (one.1, one.2)).collect::<Vec<_>>();
    for (body, old, new) in [
        ("for i in 1..n + 1 { print(i); }", "1..n + 1", "1 to n"),
        ("for (i in n..n * 2 + 1) { print(i); }", "n..n * 2 + 1", "n to n * 2"),
        ("print(xs[1..n + 1]);", "1..n + 1", "1 to n"),
    ] {
        assert_eq!(first(body), [(old.to_owned(), new.to_owned())], "{body}");
    }
    // Between other numbers `half in 0..n + 1` has 3.5 in it where n is 3, and `0 to n` hasn't.
    for body in ["for i in 1..n + 2 { print(i); }", "for i in 1 to n + 1 { print(i); }", "print(half in 0..n + 1);", "print(xs[..n + 1]);", "for i in 1..n { print(i); }"] {
        assert!(first(body).is_empty(), "{body}");
    }
}

#[test]
fn a_range_stands_where_something_goes_through_it() {
    let source = "func go(from: int, to: int): int { let a = from to to; a }";
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let errors: Vec<_> = output.diagnostics.iter().filter(|one| one.severity.is_error()).collect();
    assert!(errors.len() == 1 && errors[0].message.contains("A range is only allowed after `in` of a `for`, or in brackets"), "{errors:?}");
}
