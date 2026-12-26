//! Instances and cases that may be null. The mark in `Foe?` costs nothing: a
//! field behind a test for null, or behind `?.`, is read from its slot.
use super::*;
use hidl_compiler::{compile_report, mir::Op, types::TypingMode};

const MAYBE: &str = r#"
union Mood { calm, angry(how: int) }
class Foe(h: int) { public:
    var hp: int = h;
    var speed: f32 = 1.5;
    var next: Foe? = null;
    var mood: Mood? = null;
    func hit(n: int): int { this.hp -= n; this.hp }
}
func foes(n: int): Foe? {
    var first: Foe? = null;
    for (i in 0..n) { let f = Foe(i + 1); f.next = first; if (i % 2 == 0) { f.mood = Mood.angry(i); } first = f; }
    first
}
func health(f: Foe?): int { if (f == null) { return -1; } f.hp }
func behind(f: Foe?): int { f?.next?.hp ?? -2 }
func far(f: Foe?): int { f?.next?.next?.hp ?? -3 }
func last(f: Foe?): bool { f?.next == null }
func angry(f: Foe?): int { let m = f?.mood; match m { angry(how) => how, _ => -4 } }
func mood(m: Mood?): bool { m == null }
func strike(f: Foe?, n: int): int { f?.hit(n) ?? 0 }
func faster(f: Foe?): f32 { (f?.speed ?? 0.5) * 2.0 }
func either(f: Foe?): int { let g = f ?? Foe(30); g.hp }
func open(value: dynamic): dynamic => value;
func careless(f: Foe?): int { let there: Foe = open(f); there.hp + 1 }
func swap(f: Foe?): int { var at: Foe? = f; var n: int = 0; while (at != null) { n += at.hp; at = at.next; } n }

func all(n: int): int {
    let f = foes(n);
    let words = health(f) + behind(f) * 10 + angry(f) * 100 + strike(f, 2) * 1000 + either(f) * 7;
    words + swap(f) + (last(f) ? 5 : 0) + (mood(f?.mood) ? 3 : 0) + (faster(f) * 4.0) as int
}
func deep(n: int): int { far(foes(n)) }
func lost(n: int): int { careless(foes(n)) }
"#;

fn checked(profile: Profile) -> Program {
    let sources = [Module {
        path: PATH,
        source: MAYBE,
    }];
    let made = compile_report(&sources, profile, TypingMode::Checked);
    made.program
        .unwrap_or_else(|| panic!("{:?}", made.diagnostics))
}

#[test]
fn what_may_be_null_is_the_same_everywhere() {
    let calls = ["all", "deep", "lost"].map(|name| {
        let counts = 0..5;
        counts.map(move |n| (name, vec![int(n)]))
    });
    let calls: Vec<_> = calls.into_iter().flatten().collect();
    let seen = Tiers::in_profiles(checked).check(&calls);
    let faults = seen.iter().filter(|(result, _)| result.is_err()).count();
    // The check asks about every null it can see, so only what comes out of a `dynamic` still stops here.
    assert_eq!(faults, 1, "{seen:?}");
}

#[test]
fn what_may_be_null_is_compiled_and_has_slots() {
    let program = Arc::new(checked(Profile::Dev));
    let jit = JitModule::compile(program.clone()).unwrap();
    for (id, f) in program.mir().functions.iter() {
        if program.mir().initializers.contains(&id) {
            continue;
        }
        assert_eq!(jit.unsupported(id), None, "{}", f.name);
        if f.name != "strike" {
            let asked = |op: &Op| matches!(op, Op::Member(_));
            assert!(!f.insts.values().any(|i| asked(&i.op)), "{}", f.name);
        }
    }
}
