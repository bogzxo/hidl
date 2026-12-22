//! Read the isolated comparison inputs generated under target/fighter.
//! Run with cargo run --release --locked -p hidl-conformance --example fighter
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Value, Vm};
use std::{fs, time::Instant};

const TICKS: usize = 65536;
const NAMES: [&str; 4] = ["Masher", "Jumper", "Turtle", "Runner"];

fn translate(input: &str) -> String {
    let input = input.replace("\r\n", "\n");
    let (helpers, body) = input.split_once("let behaviours = {").unwrap();
    let mut code = helpers
        .replace("let pressed_for", "var pressed_for")
        .replace("let pressing", "var pressing")
        .replace("func press(button)", "func press(button: text)")
        .replace("func held()", "func held(): text")
        .replace("func can_press()", "func can_press(): bool");
    for name in NAMES {
        let start = format!("\"{name}\": view => {{");
        let (_, tail) = body.split_once(&start).unwrap();
        let (statements, _) = tail.split_once("\n    }").unwrap();
        code.push_str(&format!(
            "func {name}(view: dynamic): dynamic {{{statements}\n}}\n"
        ));
    }
    code
}
fn make_views(vm: &mut Vm) -> Vec<Value> {
    use Value::{Bool, Int, Object, Text};
    let h = vm.heap_mut();
    (0..4096)
        .map(|i| {
            let distance = i * 73 % 310;
            let dx = if i % 11 == 0 {
                0
            } else if i % 2 == 0 {
                distance
            } else {
                -distance
            };
            let them = h.alloc_object().unwrap();
            h.set_field(them, "recovering", Bool(i % 13 < 6)).unwrap();
            let v = h.alloc_object().unwrap();
            for (k, x) in [
                ("in_control", Bool(i % 17 != 0)),
                ("distance", Int(distance)),
                ("dx", Int(dx)),
                ("in_range", Bool(distance < 80)),
                ("can_reach", Bool(distance < 95 && i % 7 != 0)),
                ("can_start_move", Bool(i % 5 != 0)),
                ("grounded", Bool(i % 23 < 12)),
                ("facing_away", Bool(i % 7 == 0)),
                ("pick", Text(["A", "B", "X", "Y"][(i % 4) as usize].into())),
                ("them", Object(them)),
            ] {
                h.set_field(v, k, x).unwrap();
            }
            Object(v)
        })
        .collect()
}
fn encode(vm: &Vm, value: &Value) -> u8 {
    match value {
        Value::Text(s) => match s.as_str() {
            "none" => 1,
            "towards" => 2,
            "away" => 3,
            "jump" => 4,
            "block" => 5,
            "A" => 6,
            "B" => 7,
            "X" => 8,
            "Y" => 9,
            _ => panic!("unexpected button"),
        },
        Value::List(h) => {
            let [a, b] = vm.heap().list(*h).unwrap() else {
                panic!("unexpected list")
            };
            encode(vm, a) * 16 + encode(vm, b)
        }
        _ => panic!("unexpected output: {value:?}, fault {:?}", vm.fault()),
    }
}
fn main() {
    if cfg!(debug_assertions) {
        panic!("use release")
    }
    let src = translate(&fs::read_to_string("target/fighter/workload.hor").unwrap());
    for name in NAMES {
        let expected = fs::read(format!("target/fighter/{name}.bin")).unwrap();
        assert_eq!(expected.len(), TICKS);
        let mut out = vec![0; TICKS];
        #[cfg(feature = "vm-stats")]
        assert!(
            !std::env::args().any(|s| s == "--paired"),
            "instrumented build cannot supply timings"
        );
        for sample in -10..9 {
            let code = try_compile(
                &[Module {
                    path: "dummy.hor",
                    source: &src,
                }],
                Profile::Release,
            )
            .unwrap();
            let id = code.lookup("dummy.hor", name).unwrap();
            let mut vm = Vm::load(code).unwrap();
            vm.initialize().unwrap();
            let views = make_views(&mut vm);
            let _roots: Vec<_> = views
                .iter()
                .map(|view| {
                    let Value::Object(h) = view else {
                        unreachable!()
                    };
                    vm.heap_mut().root(*h).unwrap()
                })
                .collect();
            if std::env::args().any(|s| s == "--paired") {
                println!("ready");
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).unwrap();
                assert_eq!(line.trim(), "go");
            }
            #[cfg(feature = "vm-stats")]
            vm.take_stats();
            let start = Instant::now();
            for (i, button) in out.iter_mut().enumerate() {
                let value = vm.call(id, std::slice::from_ref(&views[i & 4095])).unwrap();
                *button = encode(&vm, &value);
                vm.finish_tick().unwrap();
            }
            let ns = start.elapsed().as_secs_f64() * 1e9 / TICKS as f64;
            if let Some(i) = out.iter().zip(&expected).position(|(x, y)| x != y) {
                panic!(
                    "{name} tick {i} expected {} observed {}",
                    expected[i], out[i]
                );
            }
            if cfg!(feature = "vm-stats") {
                #[cfg(feature = "vm-stats")]
                println!("{name} {:?}", vm.take_stats());
                break;
            } else if sample >= 0 {
                println!("{name}\t{sample}\t{ns:.3}");
            }
        }
    }
}
