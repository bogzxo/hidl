//! A value that may be null has the type its declaration says when it is
//! there, and a number written behind `??` takes that type.
use hidl_compiler::{Module, Profile, compile_report, types::TypingMode};
use hidl_runtime::{Value, Vm};

const SOURCE: &str = r#"
class Foe(h: int) { public:
    var hp: int = h;
    var speed: f32 = 1.5;
    var slow: f32? = null;
    var next: Foe? = null;
    var marks: list<f32> = [2.0];
    func rest(): f32? { this.slow }
}
func nobody(): Foe? { null }
func none(): f32? { null }
func same(x: f32?): f32? { x }
func written(): f32? { 0.5 }
func half(x: f32?): f32 { x ?? 0.5 }
func pick(x: f32?, n: int): f32 { let y = x ?? match n { 2 => { return 9.0; }, _ => 1.0 }; y * n as f32 }

func through_a_chain(): f32 { nobody()?.speed ?? 0.5 }
func through_two(): f32 { Foe(1)?.next?.speed ?? 0.5 }
func through_a_part(): f32 { if (nobody()?.marks[0..1] == null && Foe(1).marks[0..1].length == 1) { return 0.5; } 2.0 }
func of_a_map(): f32 { let m: map<text, f32> = {}; m["a"] ?? 0.5 }
func of_a_parameter(): f32 { half(null) }
func of_a_variable(): f32 { let x: f32? = null; let y = x ?? 0.5; y }
func of_a_field(): f32 { let f = Foe(2); f.slow ?? 0.5 }
func of_a_call(): f32 { none() ?? 0.5 }
func one_after_the_other(): f32 { let x: f32? = null; x ?? none() ?? 0.5 }
func in_a_sum(): f32 { let x: f32? = null; (x ?? 0.25) * 2.0 }
func with_a_whole_number(): f32 { let x: f32? = null; (x ?? 1) - 0.5 }
func with_what_is_there(): f32 { let f = Foe(2); f.slow = 0.5; f.slow ?? 3.0 }
func with_a_written_one(): f32 { half(0.5) }
func with_a_written_variable(): f32 { let x: f32? = 0.5; let y = x ?? 2.0; y }
func only_if_there(): f32 { let x: f32? = 0.5; if (x != null) { return x; } 2.0 }
func after_a_change(): f32 { var x: f32? = null; x = 0.5; if (x == null) { return 2.0; } x }
func handed_on(): f32 { let x = same(0.5); if (x == null) { return 2.0; } x }
func returned(): f32 { let x = written(); if (x == null) { return 2.0; } x }
func given_back(): f32 { let f = Foe(2); f.slow = 0.5; let x = f.rest(); if (x == null) { return 2.0; } x }
"#;

#[test]
fn a_number_behind_coalescing_has_the_type_of_what_is_missing() {
    let sources = [Module {
        path: "main.hor",
        source: SOURCE,
    }];
    for profile in [Profile::Dev, Profile::Debug, Profile::Release] {
        let made = compile_report(&sources, profile, TypingMode::Checked);
        let program = made
            .program
            .unwrap_or_else(|| panic!("{:?}", made.diagnostics));
        let names: Vec<_> = SOURCE
            .split("func ")
            .filter_map(|f| f.split_once("(): f32 ").map(|(name, _)| name))
            .collect();
        assert_eq!(names.len(), 19);
        let mut vm = Vm::load(program).unwrap();
        let mut wrong = Vec::new();
        for name in names {
            let id = vm.program().lookup("main.hor", name).unwrap();
            let given = vm.call(id, &[]);
            if given != Ok(Value::F32(0.5)) {
                let why = vm.fault().map(|f| f.reason.clone());
                wrong.push((name, given, why));
            }
            vm.abandon();
        }
        assert!(wrong.is_empty(), "{profile:?} {wrong:#?}");
        let pick = vm.program().lookup("main.hor", "pick").unwrap();
        let left = vm.call(pick, &[Value::Null, Value::Int(2)]);
        assert_eq!(left, Ok(Value::F32(9.0)));
    }
}

/// What stands in a place gets the type of the place, also behind a `?` and in a list, a map or a tuple. Each function
/// would give `false`, or stop, if its value stayed what it was.
const PLACES: &str = r#"
enum Way { Up, Down }
struct Spot { x: int = 1, y: int = 7 }
struct Mark { weight: float? = null, spot: Spot? = null }
class Kept { public:
    var spot: Spot? = null;
    var counts: map<text, int>? = null;
    var ways: list<Way>? = null;
    var named: map<text, Way>? = null;
    var share: float? = 1;
    var where: vec2? = (1, 2);
}
func any(value: dynamic): dynamic => value;
func half(of: float?): float => of == null ? 0.0 : of / 2;
func far(spot: Spot?): int => spot == null ? 0 : spot.y;
func made(): Spot? => ({ x: 5 });
func at_b(of: map): int => of["b"] as int;
func early(quick: bool): Spot? { if quick { return { x: 5 }; } null }

func a_parameter(): bool => far({ x: 9 }) == 7 && far(null) == 0;
func a_result(): bool => (made()?.y ?? 0) == 7 && (early(true)?.y ?? 0) == 7 && early(false) == null;
func a_variable(): bool { var spot: Spot? = null; spot = { x: 4 }; spot.y == 7 }
func a_variable_that_is_there(): bool { var spot: Spot? = { x: 1 }; if spot != null { spot = { x: 4 }; } (spot?.y ?? 0) == 7 }
func a_field(): bool { let kept = Kept(); kept.spot = { x: 3 }; kept.spot.y == 7 }
func a_field_of_what_may_be_null(): bool { let kept: Kept? = Kept(); if kept == null { return false; } kept.spot = { x: 3 }; far(kept.spot) == 7 }
func the_start_of_a_field(): bool { let kept = Kept(); half(kept.share) == 0.5 && kept.where == vec2(1.0, 2.0) }
func a_field_of_a_struct(): bool { let mark = Mark { weight: 3, spot: { x: 2 } }; half(mark.weight) == 1.5 && far(mark.spot) == 7 }
func a_map(): bool { let kept = Kept(); kept.counts = { one: 1 }; kept.counts["two"] = 2; kept.counts.length == 2 }
func a_map_that_says_nothing_of_its_values(): bool { let all: map = {}; all["a"] = 2; let may: map? = { b: 1 }; all["a"] == 2 && may != null && at_b(may) == 1 && at_b({ a: 1, b: 2 }) == 2 }
func cases(): bool { let kept = Kept(); kept.ways = [Up, Down]; kept.named = { door: Down }; kept.ways[1] == Way.Down && kept.named["door"] == Way.Down }
func one_of_two(): bool { let spot: Spot? = far(null) == 0 ? { x: 2 } : null; let other: Spot? = if far(null) == 0 { ({ x: 2 }) } else { null }; far(spot) + far(other) == 14 }
func an_arm(): bool { let spot: Spot? = match far(null) { 0 => ({ x: 2 }), _ => null }; far(spot) == 7 }
func behind_two_question_marks(): bool { let none: Spot? = null; let spot: Spot? = none ?? { x: 2 }; far(spot) == 7 }

func a_whole_number(): bool { let n = 1; let share: float? = n; half(share) == 0.5 && half(n) == 0.5 }
func a_number_that_may_be_missing(): bool { let n: int? = 3; let none: int? = null; let share: float? = n; half(share) == 1.5 && half(none) == 0.0 }
func a_number_from_outside(): bool { let read = any(3); let share: float? = read; half(share) == 1.5 && half(any(null)) == 0.0 }
func a_struct_from_outside(): bool { let spot: Spot? = any({ x: 3 }); far(spot) == 7 }
func numbers_in_lists(): bool { let n = 1; let rows: list<list<float>> = [[1], [n, 2]]; rows[0][0] / 2 == 0.5 && rows[1][0] / 2 == 0.5 }
func numbers_that_may_be_missing(): bool { let all: list<float?> = [1, null, 3]; all.push(5); half(all[0]) == 0.5 && half(all[1]) == 0.0 && half(all[3]) == 2.5 }
func structs_in_lists(): bool { let rows: list<list<Spot>> = [[{ x: 2 }]]; let may: list<Spot?> = [{ x: 2 }, null]; rows[0][0].y == 7 && far(may[0]) == 7 }
func in_a_map_of_lists(): bool { let all: map<text, list<float>> = { a: [1] }; all["b"] = [3]; half((all["a"] ?? [])[0]) == 0.5 && half((all["b"] ?? [])[0]) == 1.5 }
func in_a_tuple(): bool { let pair: (float, Spot)? = (1, { x: 2 }); if pair == null { return false; } let (share, spot) = pair; half(share) == 0.5 && spot.y == 7 }
func nothing(): bool { let spot: Spot? = null; let share: float? = null; let kept = Kept(); kept.counts = null; spot == null && share == null && kept.counts == null }
"#;

#[test]
fn a_value_gets_the_type_of_its_place_behind_a_question_mark_and_in_a_list() {
    let sources = [Module { path: "main.hor", source: PLACES }];
    for profile in [Profile::Debug, Profile::Release] {
        let made = compile_report(&sources, profile, TypingMode::Checked);
        let mut vm = Vm::load(made.program.unwrap_or_else(|| panic!("{:#?}", made.diagnostics))).unwrap();
        let names: Vec<_> =
            PLACES.split("func ").filter_map(|f| f.split_once("(): bool").map(|(name, _)| name)).collect();
        assert_eq!(names.len(), 24);
        let mut wrong = Vec::new();
        for name in names {
            let id = vm.program().lookup("main.hor", name).unwrap();
            let given = vm.call(id, &[]);
            if given != Ok(Value::Bool(true)) {
                wrong.push((name, given, vm.fault().map(|f| f.reason.clone())));
            }
            vm.abandon();
        }
        assert!(wrong.is_empty(), "{profile:?} {wrong:#?}");
    }
}

/// It stops where the value gets in, and not at some use of it far behind that.
#[test]
fn a_place_with_a_question_mark_refuses_what_the_type_can_not_be() {
    for line in ["let name: text? = any(3);", "let share: float? = any(\"3\");", "let on: bool? = any(1);"] {
        let source = format!("func any(value: dynamic): dynamic => value;\nfunc go() {{ {line} }}\n");
        let made = compile_report(&[Module { path: "main.hor", source: &source }], Profile::Release, TypingMode::Checked);
        let mut vm = Vm::load(made.program.unwrap_or_else(|| panic!("{:#?}", made.diagnostics))).unwrap();
        let go = vm.program().lookup("main.hor", "go").unwrap();
        // Release goes on behind a fault and tells it here.
        let _ = vm.call(go, &[]);
        assert!(vm.fault().is_some(), "{line}");
    }
}
