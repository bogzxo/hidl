//! The warning for `x += await …`, which loses what others add to `x` while it waits.
use hidl_compiler::{Module, Profile, Severity, TypingMode, compile_report};

fn found(source: &str) -> Vec<(String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    assert!(output.diagnostics.iter().all(|d| !d.severity.is_error()), "{source}\n{:?}", output.diagnostics);
    let told = output.diagnostics.into_iter().filter(|d| d.code == "W019");
    told.map(|d| {
        assert!(matches!(d.severity, Severity::Warning));
        (d.site.span.text(source).unwrap().to_owned(), d.message)
    })
    .collect()
}

fn purse(body: &str) -> String {
    format!(
        "var total = 0;
async func later(n: int): int {{ await 1fr; n }}
func slow(n: int): int {{ await 1fr; n }}
func quick(n: int): int {{ n }}
class Purse {{
    public:
    var coins: int = 0;
    var seen: int = 0;
    func gets(n: int) {{ this.coins += n; total += n; }}
    {body}
}}"
    )
}

#[test]
fn what_others_add_during_a_wait_is_not_lost_without_a_word() {
    let says = |target: &str, value: &str| {
        format!(
            "`{target}` is read before the wait and set behind it, so what others change in between is lost. Wait first, as in \
             `let more = {value}; {target} += more;`."
        )
    };
    for (body, target, value) in [
        ("func fills() { this.coins += await later(3); }", "this.coins", "await later(3)"),
        ("func fills() { coins += 1 + await later(3); }", "coins", "1 + await later(3)"),
        ("func fills() { total += await later(3); }", "total", "await later(3)"),
        // A plain function that waits holds up this line as well.
        ("func fills() { this.coins += slow(3); }", "this.coins", "slow(3)"),
        // Nobody else sets it, but this can run twice at a time.
        ("async func fills() { this.seen += await later(3); }", "this.seen", "await later(3)"),
    ] {
        assert_eq!(found(&purse(body)), [("+=".to_owned(), says(target, value))], "{body}");
    }
}

#[test]
fn a_sum_that_nobody_disturbs_is_fine() {
    for body in [
        "func fills() { let more = await later(3); this.coins += more; }",
        "func fills() { this.coins = await later(3); }",
        "func fills() { this.coins += quick(3); }",
        "func fills() { this.seen += await later(3); }",
        "func fills(): int { var sum = 0; for i in 0..3 { sum += await later(i); } sum }",
        "func fills() { let go = async () => { await 1fr; }; go(); this.coins += 1; }",
    ] {
        assert_eq!(found(&purse(body)), [], "{body}");
    }
}
