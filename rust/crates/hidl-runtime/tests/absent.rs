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
