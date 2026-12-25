//! A `duration` may be written in seconds wherever one is wanted, also where only the function that gets it knows that.
use super::*;

const WAITS: &str = r#"
class Clock(first: duration) {
    public:
    var time: duration = first;
    func change(time: duration): text => $"{time}";
    func later(time: duration = 2s): text => this.change(time);
    func twice(): text => this.change(1s) + this.later();
}
interface Changes { func change(time: duration): text; }
struct Nap { long: duration, func change(time: duration): text => $"{time}"; }
func free(time: duration): text => $"{time}";

func method(): text { let c = Clock(1s); let t = 1.5s; $"{c.change(1s)} {c.change(time: 2s)} {c.change(t)} {c.change(200ms)} {c.later()} {c.twice()}" }
func anyone(): text { let c: dynamic = Clock(1s); c.time = 3s; $"{c.change(1s)} {c.time}" }
func promised(): text { let c: Changes = Clock(1s); c.change(1s) }
func carried(): text { let d: dynamic = 1s; let t: duration = d; let nap = Nap { long: d }; $"{free(d)} {t} {nap.long} {nap.change(d)}" }
func called(): text { let f: dynamic = (time: duration) => $"{time}"; f(1s) }
func sums(): text { let d: dynamic = 1s; $"{d + 500ms} {d / 250ms} {d == 1000ms}" }
"#;

#[test]
fn seconds_are_a_duration_for_whoever_gets_them() {
    let t = Tiers::in_profiles(|profile| lists::checked(WAITS, profile));
    let calls = [
        ("method", "1000ms 2000ms 1500ms 200ms 2000ms 1000ms2000ms"),
        ("anyone", "1000ms 3000ms"),
        ("promised", "1000ms"),
        ("carried", "1000ms 1000ms 1000ms 1000ms"),
        ("called", "1000ms"),
        ("sums", "1500ms 4 true"),
    ];
    let said = t.check(&calls.map(|(name, _)| (name, vec![])));
    for ((name, wanted), said) in calls.iter().zip(&said) {
        let said = format!("{said:?}");
        assert!(said.contains(wanted), "{name} {wanted} {said}");
    }
}
