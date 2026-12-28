//! `1 to 6`, which has its last value in it.
use super::*;

fn real(x: f64) -> Arg {
    V(Value::F64(x))
}

const COUNTS: &str = r#"
func sum(from: int, last: int): int { var sum = 0; for i in from to last { sum = sum * 10 + i; } sum }
func same(from: int, last: int): bool { var all = 0; for i in from..last + 1 { all = all * 10 + i; } all == sum(from, last) }
func every(xs: list<int>): int { var sum = 0; for i in 0 to xs.length - 1 { sum += xs[i]; } sum }
func total(): int => every([1, 2, 3]) + every([]);
func once_asked(): int { var asked = 0; let last = () => { asked += 1; return 3; }; for i in 1 to last() { asked += 10; } asked }
func leaves(last: int): int { var sum = 0; for i in 1 to last { if i == 2 { continue; } if i == 5 { break; } sum += i; } sum }
func among(n: float): text => $"{n in 1 to 3} {n in 1..3} {2 in 3 to 1} {250ms in 0.2s to 0.25s} {90deg in 0deg to 90deg} {n as f32 in 1.5 to 3.0}";
func part(xs: list<int>, from: int, last: int): text { let part = xs[from to last]; $"{part.length} {part.sum()}" }
func parts(from: int, last: int): text => part([1, 2, 4, 8, 16], from, last);
func behind(): text { let xs = [1, 2, 4, 8, 16]; $"{xs[1 to ^1].sum()} {xs[^3 to ^2].sum()} {"hello"[1 to 3]}" }
func up_to(last: dynamic): int { var n = 0; for i in 9223372036854775800 to last { n += 1; } n }
"#;

#[test]
fn a_range_with_its_last_value_is_the_same_everywhere() {
    let t = Tiers::in_profiles(|profile| lists::checked(COUNTS, profile));
    let calls: [(&str, Vec<Arg>, &str); 16] = [
        ("sum", vec![int(1), int(4)], "1234"),
        ("sum", vec![int(4), int(1)], "Int(0)"),
        ("sum", vec![int(-2), int(-2)], "-2"),
        ("same", vec![int(3), int(8)], "true"),
        ("total", vec![], "Int(6)"),
        ("once_asked", vec![], "Int(31)"),
        ("leaves", vec![int(9)], "Int(8)"),
        ("among", vec![real(3.0)], "true false false true true true"),
        ("parts", vec![int(1), int(3)], "3 14"),
        ("parts", vec![int(2), int(1)], "0 0"),
        ("parts", vec![int(2), int(5)], "Bounds { index: 6, length: 5 }"),
        ("behind", vec![], "30 12 ell"),
        ("up_to", vec![int(i64::MAX - 1)], "Int(7)"),
        ("up_to", vec![int(i64::MAX)], "A `for` range can't include the largest int."),
        ("up_to", vec![real(2.5)], "Boundary { expected: Int, actual: F64 }"),
        ("sum", vec![int(i64::MAX), int(i64::MAX)], "A `for` range can't include the largest int."),
    ];
    let said = t.check(&calls.iter().map(|(name, args, _)| (*name, args.clone())).collect::<Vec<_>>());
    for ((name, _, wanted), said) in calls.iter().zip(&said) {
        let said = format!("{said:?}");
        assert!(said.contains(wanted), "{name} {wanted} {said}");
    }
}
