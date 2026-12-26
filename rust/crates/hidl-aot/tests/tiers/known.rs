//! Compiled code finds the slots of an instance through a table of addresses.
//! Everything that moves, shares, replaces or frees those slots has to be seen:
//! each scenario first runs a script so that the table is filled, then changes
//! the world from outside or inside, and runs it again on every tier.
use super::*;
use hidl_runtime::Handle;

const SHIPS: &str = r#"
class Ship(at: f32) { public:
    var x: f32 = at;
    var fuel: int = 100;
    var pair: vec2 = vec2(1.0, 2.0);
    var next: Ship = null;
    func burn(n: int) { this.fuel -= n; this.x += 0.5; }
}
class Rock(at: f32) { public:
    var x: f32 = at;
    var fuel: int = 7;
    var pair: vec2 = vec2(3.0, 4.0);
    var next: Ship = null;
}
func fleet(n: int): list<Ship> {
    let all: list<Ship> = [];
    for (i in 0..n) { all.push(Ship(i as f32)); }
    for (i in 1..n) { all[i].next = all[i - 1]; }
    all
}
func rock(): list<Rock> => [Rock(1.0)];
func fly(all: list<Ship>): f32 {
    var sum: f32 = 0.0;
    for (s in all) {
        s.x = s.x * 0.5 + 1.0;
        s.fuel -= 1;
        s.pair = s.pair + vec2(0.5, 0.25);
        sum = sum * 0.5 + s.x + s.fuel as f32 + s.pair.y;
    }
    sum
}
func read(all: list<Ship>): f32 {
    var sum: f32 = 0.0;
    for (s in all) { sum = sum * 0.5 + s.x + s.fuel as f32 + s.pair.y; }
    sum
}
func follow(all: list<Ship>): int {
    var s: Ship = all[all.length - 1];
    var sum: int = 0;
    while (s != null) { s.burn(1); sum += s.fuel; s = s.next; }
    sum
}
// Every new instance may move the table while the old ones are in use.
func build(all: list<Ship>, n: int): f32 {
    let first: Ship = all[0];
    var sum: f32 = 0.0;
    for (i in 0..n) {
        first.fuel += 1;
        let s: Ship = Ship(i as f32);
        s.next = first;
        all.push(s);
        s.burn(2);
        first.x += s.x;
        sum = sum * 0.5 + s.next.x + all[all.length / 2].fuel as f32;
    }
    sum + first.fuel as f32
}
"#;

fn ships() -> Tiers {
    Tiers::in_profiles(|profile| lists::checked(SHIPS, profile))
}
fn run(vm: &mut Vm, name: &str, args: &[Value]) -> Value {
    let id = vm.program().lookup(PATH, name).unwrap();
    let v = vm.call(id, args).unwrap();
    assert!(vm.fault().is_none(), "{name}: {:?}", vm.fault());
    v
}
/// The result of a call as text, or its fault with the line.
fn say(vm: &mut Vm, name: &str, args: &[Value]) -> String {
    let id = vm.program().lookup(PATH, name).unwrap();
    let v = vm.call(id, args);
    let said = match vm.fault() {
        Some(f) => format!("{:?} line {} {:?}", f.reason, f.line, f.site.span),
        None => show(vm, &v.unwrap()),
    };
    // Compiled code of Release does not count.
    let steps = (vm.program().profile() != Profile::Release).then(|| vm.steps());
    vm.abandon();
    let _ = vm.finish_tick();
    format!("{name}: {said} {steps:?}")
}
fn list(v: &Value) -> Handle<hidl_runtime::List> {
    let Value::List(h) = v else { panic!("{v:?}") };
    *h
}
fn item(vm: &Vm, all: &Value, i: usize) -> Handle<hidl_runtime::Object> {
    let Value::Object(h) = vm.heap().list(list(all)).unwrap()[i] else {
        panic!("an instance")
    };
    h
}
/// Fields of the ships that are alive, without following references.
fn state(vm: &Vm, all: &Value) -> String {
    let ships = vm.heap().list(list(all)).unwrap().iter().map(|v| {
        let Value::Object(h) = v else {
            return format!("{v:?}");
        };
        let Ok(fields) = vm.heap().object(*h) else {
            return "gone".into();
        };
        let plain = fields.iter().filter(|(_, v)| !v.is_reference());
        format!(
            "{:?}",
            plain
                .map(|(k, v)| (k.as_str(), show(vm, v)))
                .collect::<Vec<_>>()
        )
    });
    ships.collect::<Vec<_>>().join("\n")
}

/// Run the same thing on the interpreter, the JIT and a loaded image.
fn same(scenario: impl Fn(&mut Vm) -> Vec<String>) -> Vec<String> {
    let t = ships();
    let entry = t.program.lookup(PATH, "fly").unwrap();
    assert_eq!(t.jit.unsupported(entry), None);
    let mut vm = t.vm();
    let expected = scenario(&mut vm);
    let mut vm = t.vm();
    assert!(t.jit.install(&mut vm));
    assert_eq!(scenario(&mut vm), expected, "T1");
    let mut vm = t.image_vm();
    assert!(t.image.install(&mut vm));
    assert_eq!(scenario(&mut vm), expected, "T2-S");
    for t in &t.development {
        let mut vms = t.vms(Default::default());
        let [vm, jit, image, counting] = vms.each_mut().map(|vm| scenario(vm));
        assert_eq!(jit, vm, "T1 {:?}", t.profile);
        assert_eq!(image, vm, "T2-S {:?}", t.profile);
        assert_eq!(counting, vm, "T1 counting {:?}", t.profile);
        let [vm, .., counting] = vms.map(|vm| vm.line_execution_counts());
        assert_eq!(counting, vm, "{:?}", t.profile);
    }
    expected
}
/// A fleet whose slots compiled code knows, kept alive.
fn known(vm: &mut Vm, n: i64) -> Value {
    let all = fleet(vm, n);
    std::mem::forget(vm.heap_mut().root(list(&all)).unwrap());
    all
}
/// The same until enough is allocated for a collection.
fn fleet(vm: &mut Vm, n: i64) -> Value {
    let all = run(vm, "fleet", &[Value::Int(n)]);
    run(vm, "fly", std::slice::from_ref(&all));
    run(vm, "follow", std::slice::from_ref(&all));
    vm.finish_tick().unwrap();
    all
}

#[test]
fn instances_made_in_the_loop() {
    for n in [1, 5, 63, 64, 65, 400] {
        same(|vm| {
            let all = known(vm, 3);
            let mut out = vec![say(vm, "build", &[all.clone(), Value::Int(n)])];
            for name in ["fly", "follow", "read"] {
                out.push(say(vm, name, std::slice::from_ref(&all)));
            }
            out.push(state(vm, &all));
            out
        });
    }
}

#[test]
fn a_released_instance_faults_where_it_is_read() {
    let out = same(|vm| {
        let all = known(vm, 5);
        let gone = item(vm, &all, 2);
        vm.heap_mut().release(&Value::Object(gone)).unwrap();
        let mut out = vec![say(vm, "read", std::slice::from_ref(&all))];
        out.push(say(vm, "follow", std::slice::from_ref(&all)));
        out.push(state(vm, &all));
        // Another ship takes the same row and handle slot.
        run(vm, "fleet", &[Value::Int(3)]);
        out.push(say(vm, "read", std::slice::from_ref(&all)));
        out.push(say(vm, "fly", std::slice::from_ref(&all)));
        out.push(state(vm, &all));
        out
    });
    assert!(out[0].contains("line"), "{out:?}");
    assert!(out[3].contains("line"), "{out:?}");
}

#[test]
fn collected_rows_are_used_again() {
    same(|vm| {
        let all = known(vm, 4);
        let mut out = Vec::new();
        for round in 0..6 {
            // Garbage of the same class, known to compiled code before it goes.
            let dead = run(vm, "fleet", &[Value::Int(3000)]);
            out.push(say(vm, "fly", &[dead]));
            vm.finish_tick().unwrap();
            out.push(say(vm, "build", &[all.clone(), Value::Int(round)]));
            out.push(say(vm, "fly", std::slice::from_ref(&all)));
        }
        out.push(state(vm, &all));
        out
    });
}

#[test]
fn a_snapshot_keeps_what_it_saw() {
    same(|vm| {
        let all = known(vm, 70);
        let before = state(vm, &all);
        let snapshot = vm.heap().snapshot();
        let bytes = snapshot.to_bytes();
        let mut out = vec![say(vm, "fly", std::slice::from_ref(&all))];
        out.push(say(vm, "follow", std::slice::from_ref(&all)));
        assert_eq!(snapshot.to_bytes(), bytes, "written through a shared page");
        assert_ne!(state(vm, &all), before);
        out.push(state(vm, &all));

        vm.heap_mut().restore(&snapshot).unwrap();
        assert_eq!(state(vm, &all), before);
        out.push(say(vm, "fly", std::slice::from_ref(&all)));
        out.push(say(vm, "build", &[all.clone(), Value::Int(9)]));
        out.push(state(vm, &all));
        assert_eq!(snapshot.to_bytes(), bytes, "written after the restore");
        vm.heap_mut().restore(&snapshot).unwrap();
        assert_eq!(state(vm, &all), before);
        out
    });
}

#[test]
fn a_checkpoint_goes_back_and_on() {
    let t = ships();
    let scenario = |vm: &mut Vm, install: &dyn Fn(&mut Vm)| {
        // A checkpoint refuses roots the host holds.
        let all = fleet(vm, 5);
        let checkpoint = vm.checkpoint().unwrap();
        let mut out = vec![say(vm, "fly", std::slice::from_ref(&all))];
        out.push(state(vm, &all));
        vm.restore(&checkpoint).unwrap();
        install(vm);
        out.push(state(vm, &all));
        out.push(say(vm, "fly", std::slice::from_ref(&all)));
        out.push(state(vm, &all));
        let mut other = checkpoint.restore().unwrap();
        install(&mut other);
        out.push(say(&mut other, "read", std::slice::from_ref(&all)));
        assert_eq!(out[0], out[3]);
        assert_eq!(out[1], out[4]);
        out
    };
    let expected = scenario(&mut t.vm(), &|_| ());
    let jit = |vm: &mut Vm| assert!(t.jit.install(vm));
    let mut vm = t.vm();
    jit(&mut vm);
    assert_eq!(scenario(&mut vm, &jit), expected, "T1");
    let image = |vm: &mut Vm| assert!(t.image.install(vm));
    let mut vm = t.image_vm();
    image(&mut vm);
    assert_eq!(scenario(&mut vm, &image), expected, "T2-S");
}

#[test]
fn a_host_changes_members_of_known_instances() {
    type Change = fn(&mut Vm, Handle<hidl_runtime::Object>);
    let changes: [Change; 7] = [
        // The slots move to make room.
        |vm, h| {
            for name in ["a", "b", "c", "d", "e", "f", "g", "h"] {
                vm.heap_mut().set_field(h, name, Value::Int(1)).unwrap();
            }
        },
        // The slots behind it move down.
        |vm, h| {
            vm.heap_mut().remove_field(h, "x").unwrap();
        },
        |vm, h| {
            vm.heap_mut().remove_field(h, "burn").unwrap();
        },
        // Values of other types where compiled code expects its own.
        |vm, h| vm.heap_mut().set_field(h, "x", Value::Int(3)).unwrap(),
        |vm, h| vm.heap_mut().set_slot(h, 1, Value::Null).unwrap(),
        |vm, h| vm.heap_mut().set_slot(h, 2, Value::F64(2.0)).unwrap(),
        // No longer an instance of its class.
        |vm, h| vm.heap_mut().set_variant_tag(h, 3).unwrap(),
    ];
    for (i, change) in changes.into_iter().enumerate() {
        for name in ["read", "fly", "follow"] {
            if (i, name) == (2, "follow") {
                // The interpreter names the member, compiled code the call.
                continue;
            }
            same(|vm| {
                let all = known(vm, 5);
                let changed = item(vm, &all, 2);
                change(vm, changed);
                let first = say(vm, name, std::slice::from_ref(&all));
                let again = say(vm, name, std::slice::from_ref(&all));
                vec![first, again, state(vm, &all)]
            });
        }
    }
}

#[test]
fn another_class_in_the_list() {
    let out = same(|vm| {
        let all = known(vm, 5);
        let rocks = run(vm, "rock", &[]);
        let rock = Value::Object(item(vm, &rocks, 0));
        vm.heap_mut().list_set(list(&all), 3, rock).unwrap();
        let first = say(vm, "read", std::slice::from_ref(&all));
        vec![
            first,
            say(vm, "fly", std::slice::from_ref(&all)),
            state(vm, &all),
        ]
    });
    assert_eq!(out.len(), 3);
}

/// A reload moves the fields of the class and keeps the instances. It drops the
/// installed code, and the new program has types to compile with too.
#[test]
fn a_reload_moves_the_fields() {
    let changed = SHIPS
        .replace(
            "    var x: f32 = at;\n    var fuel: int = 100;\n",
            "    var fuel: int = 100;\n    var x: f32 = at;\n",
        )
        .replace("s.fuel -= 1;", "s.fuel -= 5;");
    let release = Vm::load(lists::checked(SHIPS, Profile::Release)).unwrap();
    let sources = [Module {
        path: PATH,
        source: changed.as_str(),
    }];
    let resolved = hidl_compiler::resolve(&sources);
    assert!(release.prepare_reload(PATH, &resolved).is_err());

    let scenario = |native: bool| {
        let program = Rc::new(lists::checked(SHIPS, Profile::Dev));
        let mut vm = Vm::from_shared(program, Default::default()).unwrap();
        let mut out = Vec::new();
        let all = run(&mut vm, "fleet", &[Value::Int(5)]);
        // It is used in many ticks.
        let _held = vm.heap_mut().root(list(&all)).unwrap();
        for round in 0..2 {
            let program = Rc::new((**vm.shared_program()).clone());
            let jit = JitModule::compile(program.clone()).unwrap();
            assert!(!vm.has_native(), "of the replaced program");
            assert!(!native || jit.install(&mut vm));
            for name in ["read", "fly", "follow", "fly"] {
                let args = std::slice::from_ref(&all);
                let id = program.lookup(PATH, name).unwrap();
                assert_eq!(jit.unsupported(id), None, "{name}");
                out.push(say(&mut vm, name, args));
            }
            out.push(state(&vm, &all));
            if round == 0 {
                vm.finish_tick().unwrap();
                let prepared = vm.prepare_reload(PATH, &resolved).unwrap();
                vm.apply_reload(prepared).unwrap();
            }
        }
        out
    };
    assert_eq!(scenario(true), scenario(false));
}
