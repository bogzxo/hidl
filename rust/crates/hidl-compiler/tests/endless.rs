//! The warning for a `while true` in a behaviour in which the game would stand still.
use hidl_compiler::{Module, Profile, Severity, TypingMode, compile_report};

fn found(source: &str) -> Vec<(String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    assert!(output.diagnostics.iter().all(|d| !d.severity.is_error()), "{source}\n{:?}", output.diagnostics);
    let told = output.diagnostics.into_iter().filter(|d| d.code == "W018");
    told.map(|d| {
        assert!(matches!(d.severity, Severity::Warning));
        (d.site.span.text(source).unwrap().to_owned(), d.message)
    })
    .collect()
}

const HELPERS: &str = "func counts(n: int): int { for i in 0..n { if i > 3 { return i; } } 0 }
func rests() { await 1fr; }
func fails() { throw \"no\"; }
func rests_below() { rests(); }
class Clock { public: var ticks: int = 0; func waits() { await 1fr; } func ticks_on() { this.ticks += 1; } }\n";

/// A behaviour whose `on ready` has this in it.
fn game(body: &str) -> String {
    format!(
        "{HELPERS}behaviour Guard(clock: Clock = Clock(), any: dynamic = null, asks: func(): bool = () => true) {{
    var n: int = 0;
    on ready {{ {body} }}
    func looks() {{ this.n += 1; }}
    func walks() {{ await 1fr; }}
}}"
    )
}

#[test]
fn a_loop_in_which_the_game_stands_still_is_told() {
    let message = "Nothing ends this loop and nothing waits in it, so the game stands still. `await 1fr;` in it goes on in the next tick.";
    for body in [
        "while true { this.n += 1; }",
        "while (true) { this.looks(); }",
        "while true { this.n = counts(this.n); println(this.n); }",
        "while true { this.clock.ticks_on(); }",
        // These leave only what is in the loop.
        "while true { for i in 0..3 { if i == 1 { break; } } }",
        "while true { let go = () => { return; }; go(); this.n += 1; }",
        "if this.n > 0 { while true { if this.n > 3 { continue; } this.n += 1; } }",
    ] {
        // A function that a variable holds may do anything.
        let expected = if body.contains("go()") { vec![] } else { vec![("while".to_owned(), message.to_owned())] };
        assert_eq!(found(&game(body)), expected, "{body}");
    }
}

#[test]
fn a_loop_that_waits_or_ends_is_fine() {
    for body in [
        "while true { this.n += 1; await 1fr; }",
        "while true { if this.n > 3 { break; } this.n += 1; }",
        "while true { if this.n > 3 { return; } this.n += 1; }",
        "while true { if this.n > 3 { throw \"no\"; } this.n += 1; }",
        "while true { this.walks(); }",
        "while true { rests(); }",
        "while true { rests_below(); }",
        "while true { fails(); }",
        "while true { this.clock.waits(); }",
        "while true { this.any.waits(); }",
        "while true { this.asks(); }",
        "while this.n < 3 { this.n += 1; }",
    ] {
        assert_eq!(found(&game(body)), [], "{body}");
    }
    // A program of its own may ask for a line again and again.
    assert_eq!(found("func main() { while true { println(1); } }"), []);
}
