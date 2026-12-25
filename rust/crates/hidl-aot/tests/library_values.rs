//! The library takes its values as a function of a script with the same parameters does.
use hidl_aot::{LoadedAotImage, compile_aot_image};
use hidl_compiler::{Module, Profile, Program, compile};
use hidl_native::JitModule;
use hidl_runtime::Vm;
use std::rc::Rc;

fn compiled(source: &str, profile: Profile) -> Program {
    let module = Module {
        path: "a.hor",
        source,
    };
    compile(&[module], profile)
}
fn furnish(mut vm: Vm) -> Vm {
    hidl_std::install(&mut vm, hidl_std::Capabilities::full()).unwrap();
    vm.bindings_mut().install_math().unwrap();
    vm
}

/// The interpreter, the JIT and an image of `source`.
fn machines(source: &str, profile: Profile) -> [Vm; 3] {
    let program = compiled(source, profile);
    assert!(program.error().is_none(), "{source} {:?}", program.error());
    let program = Rc::new(program);
    let jit = JitModule::compile(program.clone()).unwrap();
    let image = compile_aot_image(&program).unwrap();
    let image = LoadedAotImage::from_bytes(&image.image_bytes).unwrap();
    let machine = || Vm::from_shared(program.clone(), Default::default()).unwrap();
    let of_image = Vm::from_shared_arc(image.program().clone(), Default::default()).unwrap();
    let mut machines = [machine(), machine(), of_image].map(furnish);
    assert!(jit.install(&mut machines[1]));
    assert!(image.install(&mut machines[2]));
    machines
}
/// What a function without parameters gives or faults with.
fn run(vm: &mut Vm, name: &str) -> String {
    let id = vm.program().lookup("a.hor", name).unwrap();
    let given = vm.call(id, &[]);
    match vm.fault() {
        Some(fault) => format!("{}", fault.reason),
        None => vm.heap().show(&given.unwrap()).to_string(),
    }
}

/// Names and types of the library, without `core.`.
fn functions() -> impl Iterator<Item = (&'static str, Vec<&'static str>, &'static str)> {
    hidl_std::catalog().into_iter().map(|entry| {
        let takes = entry.params.iter().map(|(_, ty)| *ty).collect();
        (
            entry.name.strip_prefix("core.").unwrap(),
            takes,
            entry.result,
        )
    })
}

#[test]
fn whole_and_short_numbers_become_floats() {
    // `random.float` goes on in its stream with each call.
    let of_floats = functions().filter(|(name, takes, _)| {
        takes.contains(&"float") && *name != "random.float" && !name.starts_with("ui.")
    });
    let mut source = String::from(
        "func late(f: dynamic, x: dynamic) => f(x);\n\
         func late2(f: dynamic, x: dynamic, y: dynamic) => f(x, y);\n\
         func any(x: dynamic): dynamic => x;\n\
         func half(x: float) => x * 0.5;\n",
    );
    let mut names = vec![];
    for (name, takes, result) in of_floats {
        let given = |number: &str| {
            let of = |ty: &&str| match *ty {
                "float" => number.to_owned(),
                "int" => "2".into(),
                "angle" => "40deg".into(),
                "vec4" => "vec4(0.2, 0.4, 0.6, 1.0)".into(),
                other => panic!("{name} takes {other}"),
            };
            takes.iter().map(of).collect::<Vec<_>>().join(", ")
        };
        let at = names.len();
        names.push(name);
        let mut calls = vec![
            format!("core.{name}({})", given("one")),
            format!("core.{name}({})", given("short")),
            format!("core.{name}({})", given("any(one)")),
            format!("core.{name}({})", given("any(short)")),
            format!("core.{name}({})", given("1")),
        ];
        if takes.len() < 3 {
            let late = ["late", "late2"][takes.len() - 1];
            calls.push(format!("{late}(core.{name}, {})", given("one")));
            calls.push(format!("{late}(core.{name}, {})", given("short")));
        }
        source.push_str(&format!(
            "func same_{at}() {{ let one = 1; let short: f32 = 1.0; let same = core.{name}({}); [{}] }}\n",
            given("1.0"),
            calls.iter().map(|call| format!("{call} == same")).collect::<Vec<_>>().join(", "),
        ));
        // A `float` whatever it was given, so it goes where one is wanted.
        if result == "float" {
            source.push_str(&format!(
                "func kept_{at}() {{ let short: f32 = 1.0; var kept: list<float> = []; \
                 kept.push(core.{name}({})); half(core.{name}({})); core.value.typeof(kept[0]) }}\n",
                given("short"),
                given("short"),
            ));
        }
    }
    assert!(names.len() > 11, "{names:?}");
    for profile in [Profile::Dev, Profile::Release] {
        let machines = machines(&source, profile);
        for (mut vm, kind) in machines.into_iter().zip(["interpreter", "JIT", "image"]) {
            for (at, name) in names.iter().enumerate() {
                let same = run(&mut vm, &format!("same_{at}"));
                assert!(
                    same.contains("true") && !same.contains("false"),
                    "{name} {kind} {profile:?} {same}"
                );
                if vm
                    .program()
                    .lookup("a.hor", &format!("kept_{at}"))
                    .is_some()
                {
                    assert_eq!(
                        run(&mut vm, &format!("kept_{at}")),
                        "float",
                        "{name} {kind}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_value_of_another_type_is_an_error_of_the_compiler() {
    let mut tried = 0;
    for (name, takes, _) in functions() {
        for (at, &ty) in takes.iter().enumerate() {
            let word = ty.trim_end_matches('?');
            let (wrong, found) = match word {
                "dynamic" => continue,
                "int" => (
                    "1.5 as float",
                    "float. Write `as int` behind the value to convert it",
                ),
                "float" | "number" | "vec4" => ("\"a\"", "text"),
                _ => ("1", "int"),
            };
            let given: Vec<_> = (0..takes.len())
                .map(|i| if i == at { wrong } else { "d" })
                .collect();
            let source = format!(
                "func f(d: dynamic) {{ core.{name}({}); }}",
                given.join(", ")
            );
            let error = format!("{:?}", compiled(&source, Profile::Dev).error());
            let expected = format!("Expected {word}, found {found}.");
            assert!(
                error.contains("T010") && error.contains(&expected),
                "{source}\n{error}"
            );
            tried += 1;
        }
        let one_more = vec!["d"; takes.len() + 1].join(", ");
        let source = format!("func f(d: dynamic) {{ core.{name}({one_more}); }}");
        let error = format!("{:?}", compiled(&source, Profile::Dev).error());
        // These two take what else there is to say about them.
        let open = matches!(name, "ui.checkbox" | "ui.slider");
        assert_eq!(
            error.contains("and here it gets"),
            !open,
            "{source}\n{error}"
        );
    }
    assert!(tried > 200, "{tried}");
}

#[test]
fn a_value_whose_type_shows_late_is_held_to_the_same_rule() {
    let source = r#"
        struct Hero { speed: float }
        class Box { var width: float = 0.0; }
        func any(x: dynamic): dynamic => x;
        func short(x: f32): dynamic => x;
        func half(x: float): float => x * 0.5;
        func whole(x: int): int => x;
        func narrow(x: f32): f32 => x;
        func late(f: dynamic, x: dynamic) => f(x);
        func put(l: list<float>, x: dynamic) { l.push(x); l[0] = x; }
        func set(b: dynamic, x: dynamic) { b.width = x; }

        func known() => [half(any(3)), half(short(2.5)), late(half, 3), late(half, short(2.5))];
        func lists() {
            var l: list<float> = [];
            put(l, 3);
            put(l, short(2.5));
            l.push(any(4));
            var m: map<text, float> = {};
            m["a"] = any(5);
            [core.json.stringify(l), core.json.stringify(m), core.value.typeof(l[2])]
        }
        func objects() {
            let b = Box();
            set(b, 3);
            let first = b.width * 0.5;
            b.width = any(5);
            let hero: Hero = any({ speed: 7 });
            [first, b.width * 0.5, hero.speed * 0.5]
        }
        func back_1() => whole(any(2.5));
        func back_2() => narrow(any(2));
        func back_3() => late(whole, 2.5);
        func text_1() => half(any("a"));
        func text_2() => math.exp(any("a"));
        func text_3() => late(math.exp, "a");
        func text_4() { var l: list<float> = []; put(l, "a"); }
        func text_5() => sqrt(any("a"));
        func inside() { let given = [1, 2]; let kept: list<float> = given; }
        func count() => late(math.pow, 2);
    "#;
    let expected = [
        ("known", "[1.5, 1.25, 1.5, 1.25]"),
        ("lists", r#"["[2.5,2.5,4.0]", "{\"a\":5.0}", "float"]"#),
        ("objects", "[1.5, 2.5, 3.5]"),
        (
            "back_1",
            "Type check failed: expected int, got float. Write `as int` behind the value to convert it",
        ),
        (
            "back_2",
            "Type check failed: expected f32, got int. Write `as f32` behind the value to convert it",
        ),
        (
            "back_3",
            "Type check failed: expected int, got float. Write `as int` behind the value to convert it",
        ),
        ("text_1", "Type check failed: expected float, got text"),
        ("text_2", "Type check failed: expected float, got text"),
        (
            "text_3",
            "math.exp can't take what it is given as its first value",
        ),
        ("text_4", "Type check failed: expected float, got text"),
        (
            "text_5",
            "sqrt can't take what it is given as its first value",
        ),
        (
            "inside",
            "Type check failed: expected a list or map of float, got one with int",
        ),
        ("count", "math.pow takes 2 values and is given 1"),
    ];
    for profile in [Profile::Dev, Profile::Release] {
        for (name, expected) in expected {
            // A machine keeps the fault it had.
            let machines = machines(source, profile);
            for (mut vm, kind) in machines.into_iter().zip(["interpreter", "JIT", "image"]) {
                assert_eq!(run(&mut vm, name), expected, "{name} {kind} {profile:?}");
            }
        }
    }
}

#[test]
fn functions_without_a_module_want_numbers() {
    for (call, says) in [
        ("sqrt(\"a\")", "Expected number, found text."),
        ("min(1, true)", "Expected number, found bool."),
        ("clamp(null, 1, 2)", "Expected number, found null."),
        ("sqrt()", "`sqrt` takes one value, and here it gets 0."),
        ("max(1, 2, 3)", "`max` takes 2 values, and here it gets 3."),
    ] {
        let source = format!("func f() {{ {call}; }}");
        let error = format!("{:?}", compiled(&source, Profile::Dev).error());
        assert!(error.contains(says), "{source}\n{error}");
    }
}
