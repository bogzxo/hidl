use hidl_compiler::{Module, Profile, try_compile};
use hidl_debug::reload::{Error, prepare};
use hidl_runtime::{Trap, Value, Vm, vm::Reason};

fn image(src: &str, profile: Profile) -> Vm {
    let mut vm = Vm::load(
        try_compile(
            &[Module {
                path: "match.hor",
                source: src,
            }],
            profile,
        )
        .unwrap(),
    )
    .unwrap();
    vm.initialize().unwrap();
    vm.finish_tick().unwrap();
    vm
}
fn tick(vm: &mut Vm) -> Value {
    let id = vm.program().lookup("match.hor", "tick").unwrap();
    let value = vm.call(id, &[]).unwrap();
    vm.finish_tick().unwrap();
    value
}
/// What `tick` gives, as text. A list that nobody else has is only there until the tick is over.
fn shown(vm: &mut Vm) -> String {
    let id = vm.program().lookup("match.hor", "tick").unwrap();
    let value = vm.call(id, &[]).unwrap();
    let shown = vm.heap().show(&value);
    vm.finish_tick().unwrap();
    shown
}
fn get(vm: &Vm, name: &str) -> Value {
    let (&id, _) = vm
        .program()
        .global_names()
        .iter()
        .find(|(_, (_, n))| n == name)
        .unwrap();
    vm.global(id).unwrap().clone()
}
const BEFORE: &str = "struct State{x:int,obsolete:int=5} var score=2; var data=State{x:7}; var alias=data; func tick(){ score+=1;return score; }";
const AFTER: &str = "struct State{x:int,newValue:int=this.x+3} var data=State{x:99}; var alias=data; var score=0; func on_reload(old:dynamic){score+=old.data.obsolete;} func tick(){score+=data.newValue;return score;}";
#[test]
fn migration_is_atomic_preserves_aliases_and_runs_hook_once() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(BEFORE, profile);
        let state = get(&vm, "data");
        assert_eq!(tick(&mut vm), Value::Int(3));
        let original = vm.heap().snapshot().to_bytes();
        assert!(prepare(&vm, "match.hor", "func broken(").is_err());
        let bad = prepare(
            &vm,
            "match.hor",
            r#"struct State{x:text} var data=State{x:"bad"}; var score=5;"#,
        )
        .unwrap();
        assert!(matches!(vm.apply_reload(bad),Err(Error::Field(n)) if n.ends_with("State.x")));
        let trap = prepare(
            &vm,
            "match.hor",
            &AFTER.replace("old.data.obsolete", "old.data.missing"),
        )
        .unwrap();
        assert!(matches!(vm.apply_reload(trap), Err(Error::Hook(_))));
        assert_eq!(original, vm.heap().snapshot().to_bytes());
        assert_eq!(tick(&mut vm), Value::Int(4));
        let change = prepare(&vm, "match.hor", AFTER).unwrap();
        let stale = prepare(&vm, "match.hor", AFTER).unwrap();
        let report = vm.apply_reload(change).unwrap();
        assert_eq!(
            (report.migrated, report.retained, report.hook),
            (1, 3, true)
        );
        assert!(matches!(vm.apply_reload(stale), Err(Error::Stale)));
        assert_eq!(get(&vm, "alias"), state);
        assert_eq!(get(&vm, "data"), state);
        let Value::Object(h) = state else { panic!() };
        let fields = vm.heap().object(h).unwrap();
        assert_eq!(fields.get("obsolete"), None);
        assert_eq!(fields.get("x"), Some(&Value::Int(7)));
        assert_eq!(fields.get("newValue"), Some(&Value::Int(10)));
        assert_eq!(fields.supplied(), 1);
        assert_eq!(tick(&mut vm), Value::Int(19));
        assert_eq!(tick(&mut vm), Value::Int(29));
    }
}
#[test]
fn release_refuses_replacement() {
    let vm = image(BEFORE, Profile::Release);
    assert!(prepare(&vm, "match.hor", AFTER).is_err());
}

#[test]
fn suspended_callers_keep_the_whole_old_dispatch_table_across_two_saves() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(
            "var score=0;func bonus():int=>5;func inner(a:dynamic,b:dynamic):int{let first:int=await a;let second:int=await b;score+=first+second;return score+bonus();}func task(a:dynamic,b:dynamic):int=>inner(a,b)+bonus();",
            profile,
        );
        let id = vm.program().lookup("match.hor", "task").unwrap();
        let a = vm.pending().unwrap();
        let b = vm.pending().unwrap();
        let Err(Trap::Suspended(one)) = vm.call(id, &[a, b]) else {
            panic!()
        };
        let update = "let n=100; var score=50;func task(a:dynamic,b:dynamic):int=>score+n;";
        let change = prepare(&vm, "match.hor", update).unwrap();
        assert!(matches!(vm.apply_reload(change), Err(Error::Busy)));
        vm.finish_tick().unwrap();
        vm.apply_reload(prepare(&vm, "match.hor", update).unwrap())
            .unwrap();
        let task = vm.program().lookup("match.hor", "task").unwrap();
        assert_eq!(vm.program().entry(task).unwrap().version, 2);
        assert_eq!(
            vm.call(task, &[Value::Null, Value::Null]),
            Ok(Value::Int(100))
        );
        let Err(Trap::Suspended(two)) = vm.resume(one, Value::Int(3)) else {
            panic!()
        };
        vm.finish_tick().unwrap();
        let newest = "var score=99;func tick()=>score+200;";
        vm.apply_reload(prepare(&vm, "match.hor", newest).unwrap())
            .unwrap();
        assert_eq!(vm.resume(two, Value::Int(4)), Ok(Value::Int(17)));
        assert_eq!(vm.resume(two, Value::Int(5)), Err(Trap::StaleHandle));
        assert_eq!(tick(&mut vm), Value::Int(207));
    }
}

const WAITS: &str = "class Node(number: int) { public: var id: int = number; var size: int = 7; }
struct Spot { x: int }
union Goal { Rest, Reach(far: int), Never }
let made: list<Node> = [];
var goal: Goal = Goal.Rest;
func hold(answer: dynamic): int { let n: int = await answer; let node = Node(n); made.push(node); goal = Goal.Reach(n); node.id }
func look(): int { var all = 0; for node in made { all += node.id * 100 + node.size; } all }
";
/// What `hold` gives with the 5 it waited for while `text` became the script, and what `look` finds of it then.
fn waits_over(text: &str, profile: Profile, compiled: bool) -> (Option<Reason>, Value) {
    let mut vm = image(WAITS, profile);
    let find = |vm: &Vm, name| vm.program().lookup("match.hor", name).unwrap();
    if compiled {
        vm.compile_with(std::sync::Arc::new(hidl_native::Compiler));
    }
    let answer = vm.pending().unwrap();
    let hold = find(&vm, "hold");
    let Err(Trap::Suspended(one)) = vm.call(hold, &[answer]) else { panic!("it waits") };
    vm.finish_tick().unwrap();
    vm.apply_reload(prepare(&vm, "match.hor", text).unwrap()).unwrap();
    assert!(!compiled || vm.await_native(std::time::Duration::from_secs(60)));
    let given = vm.resume(one, Value::Int(5));
    let why = vm.fault().map(|fault| fault.reason.clone());
    assert_eq!(given == Ok(Value::Int(5)), why.is_none(), "{given:?}");
    vm.abandon();
    vm.finish_tick().unwrap();
    let look = find(&vm, "look");
    let seen = vm.call(look, &[]).unwrap();
    assert!(vm.fault().is_none(), "{:?}", vm.fault());
    (why, seen)
}

/// Compiled code finds a field by the number of the class and its place, so an object with an old number would be taken
/// for one of another class, and one with the old order would have its fields mixed up.
#[test]
fn a_function_that_waited_makes_nothing_that_is_taken_for_something_else() {
    for (profile, compiled) in [(Profile::Debug, false), (Profile::Dev, false), (Profile::Dev, true)] {
        for (old, new) in [
            ("class Node", "class Extra(number: int) { var size: int = 7; var id: int = number; }\nclass Node"),
            ("struct Spot", "struct Front { y: int }\nstruct Spot"),
            ("enum Goal", "enum Mood { Calm }\nenum Goal"),
            ("{ Rest, ", "{ Sleep, Rest, "),
            ("var id: int = number; var size: int = 7;", "var size: int = 7; var id: int = number;"),
            ("var id: int", "var more: int = 1; var id: int"),
            ("Never }", "Never, Last }"),
        ] {
            let found = waits_over(&WAITS.replace(old, new), profile, compiled);
            assert_eq!(found, (None, Value::Int(507)), "{profile:?} {compiled} {new}");
        }
        // What it makes is no longer there, or holds something else.
        for (old, new) in [
            ("struct Spot { x: int }", ""),
            (", Never }", " }"),
            ("Reach(far: int)", "Reach(far: int, fast: bool)"),
        ] {
            let call = if new.contains("fast") { "Reach(n, true)" } else { "Reach(n)" };
            let found = waits_over(&WAITS.replace(old, new).replace("Reach(n)", call), profile, compiled);
            assert_eq!(found, (Some(Reason::Overtaken), Value::Int(0)), "{profile:?} {compiled} {new}");
        }
    }
}

/// The numbers stay over many reloads, also those of what is gone meanwhile and comes back.
#[test]
fn what_is_gone_leaves_its_number_empty() {
    let text = "class A { public: var x: int = 1; } class B { public: var x: int = 2; } struct S { a: int } struct T { b: int }
enum E { One, Two } enum F { Three } func tick(): int => B().x * 10 + (T { b: 3 }).b;";
    let mut vm = image(text, Profile::Dev);
    let numbers = |vm: &Vm| {
        let program = vm.program();
        let classes = program.classes().iter().map(|class| class.name.clone());
        let cases = program.enums().iter().flat_map(|one| &one.variants).map(|case| (case.name.clone(), case.tag));
        (classes.collect::<Vec<_>>(), program.mir().records.clone(), cases.collect::<Vec<_>>())
    };
    let (first, had) = (numbers(&vm), vm.shared_program().clone());
    let less = text.replace("class A { public: var x: int = 1; } ", "class C { } ").replace("struct S { a: int } ", "").replace("One, ", "Zero, ");
    vm.apply_reload(prepare(&vm, "match.hor", &less).unwrap()).unwrap();
    assert_eq!(tick(&mut vm), Value::Int(23));
    let (classes, structs, cases) = numbers(&vm);
    assert_eq!(classes, ["$gone:A", "B", "C"]);
    assert_eq!(structs, ["$gone:match.hor::S", "match.hor::T"]);
    assert_eq!(cases, [("Zero".to_owned(), 3), ("Two".to_owned(), 1), ("Three".to_owned(), 2)]);
    let lacks = vm.shared_program().clone();
    assert!(!had.is_numbered_as(&lacks));
    vm.apply_reload(prepare(&vm, "match.hor", text).unwrap()).unwrap();
    assert_eq!(tick(&mut vm), Value::Int(23));
    let (classes, structs, cases) = numbers(&vm);
    assert_eq!((&classes[..2], classes[2].as_str(), structs, cases), (&first.0[..], "$gone:C", first.1, first.2));
    // What it knew is there again, and what was gone already when it began can't end it by coming back.
    assert!(had.is_numbered_as(vm.program()));
    let without = text.replace("class A { public: var x: int = 1; } ", "").replace("struct S { a: int } ", "");
    vm.apply_reload(prepare(&vm, "match.hor", &without).unwrap()).unwrap();
    let lacks = vm.shared_program().clone();
    vm.apply_reload(prepare(&vm, "match.hor", text).unwrap()).unwrap();
    assert!(lacks.is_numbered_as(vm.program()));
}

/// Two files may each have a class of the same name.
/// Somebody makes a new file, or clears one, and saves it before writing the first word.
#[test]
fn a_file_with_nothing_in_it_is_one_that_does_nothing() {
    let modules = [Module { path: "match.hor", source: "var score=0; func tick(){ score+=1; return score; }" }, Module { path: "new.hor", source: "" }];
    for (profile, compiled) in [(Profile::Debug, false), (Profile::Dev, false), (Profile::Dev, true), (Profile::Release, true)] {
        let mut vm = Vm::load(try_compile(&modules, profile).unwrap()).unwrap();
        if compiled {
            vm.compile_with(std::sync::Arc::new(hidl_native::Compiler));
            assert!(vm.await_native(std::time::Duration::from_secs(60)));
        }
        vm.initialize().unwrap();
        vm.finish_tick().unwrap();
        assert_eq!(tick(&mut vm), Value::Int(1));
        if profile == Profile::Release {
            continue;
        }
        for text in ["var most=5;", "", "// Nothing yet\n"] {
            vm.apply_reload(prepare(&vm, "new.hor", text).unwrap()).unwrap();
            vm.finish_tick().unwrap();
        }
        let with = vm.prepare_symbols(&hidl_compiler::resolve(&[modules[0], Module { path: "new.hor", source: "// Nothing yet\n" }]), true).unwrap();
        vm.apply_reload(with).unwrap();
        assert_eq!(tick(&mut vm), Value::Int(2));
    }
}

#[test]
fn a_class_is_known_by_its_file_too() {
    let modules = |front| [Module { path: "a.hor", source: front }, Module { path: "b.hor", source: "class Node { public: var x: int = 1; }" }];
    let before = try_compile(&modules(""), Profile::Dev).unwrap();
    let after = before.replacement(&hidl_compiler::resolve(&modules("class Node { public: var y: int = 2; }"))).unwrap();
    let fields: Vec<_> = after.classes().iter().map(|class| class.fields[0].0.as_str()).collect();
    assert_eq!(fields, ["x", "y"]);
    assert!(before.is_numbered_as(&after));
}

#[test]
fn deleted_targets_trap_and_are_never_rebound_to_unrelated_functions() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(
            "func old()=>5; var callbacks={f:old}; func tick()=>callbacks.f();",
            profile,
        );
        let Value::Object(o) = get(&vm, "callbacks") else {
            panic!()
        };
        let Some(Value::Closure(h)) = vm.heap().object(o).unwrap().get("f").cloned() else {
            panic!()
        };
        let after = "func other()=>42; var callbacks={f:other}; func tick()=>callbacks.f();";
        vm.apply_reload(prepare(&vm, "match.hor", after).unwrap())
            .unwrap();
        assert_eq!(vm.call_closure(h, &[]), Err(Trap::FunctionRemoved));
        let id = vm.program().lookup("match.hor", "tick").unwrap();
        let _ = vm.call(id, &[]);
        assert_eq!(vm.fault().unwrap().reason, Reason::FunctionRemoved);
        vm.abandon();
        vm.finish_tick().unwrap();
        let put_back = "func old()=>7;var callbacks={f:old};func tick()=>old();";
        vm.apply_reload(prepare(&vm, "match.hor", put_back).unwrap())
            .unwrap();
        assert_eq!(vm.call_closure(h, &[]), Err(Trap::FunctionRemoved));
        assert_eq!(tick(&mut vm), Value::Int(7));
    }
}

/// What nothing can change while the program runs is what the script says, and keeps what it holds until that changes.
#[test]
fn a_let_is_worked_out_anew_if_what_it_is_made_from_changed() {
    for profile in [Profile::Debug, Profile::Dev] {
        let text = "const PACE=1; let twice=PACE*2; let seen=[0]; let once=seen.length; var score=0;
            func tick(){ seen.push(1); score+=1; return twice*100+seen.length*10+score; }";
        let mut vm = image(text, profile);
        assert_eq!((tick(&mut vm), get(&vm, "once")), (Value::Int(221), Value::Int(1)));
        let mut text = text.to_owned();
        for (old, new, value) in [
            ("PACE=1", "PACE=3", 632),
            // A second time, and nothing but a function.
            ("PACE=3", "PACE=4", 843),
            ("score+=1", "score+=2", 855),
            ("[0]", "[0,0,0]", 847),
        ] {
            text = text.replace(old, new);
            vm.apply_reload(prepare(&vm, "match.hor", &text).unwrap()).unwrap();
            assert_eq!(tick(&mut vm), Value::Int(value), "{new}");
        }
        assert_eq!(get(&vm, "once"), Value::Int(3));
    }
}

#[test]
fn running_frame_cannot_be_replaced_or_repeat_initializers() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image("var count=1;count+=2;func tick()=>count+1;", profile);
        let next = "var count=100;count+=500;let total=count+5;func tick()=>total;";
        let id = vm.program().lookup("match.hor", "tick").unwrap();
        let pending = prepare(&vm, "match.hor", next).unwrap();
        assert_eq!(vm.call(id, &[]), Ok(Value::Int(4)));
        assert!(matches!(vm.apply_reload(pending), Err(Error::Busy)));
        vm.finish_tick().unwrap();
        vm.apply_reload(prepare(&vm, "match.hor", next).unwrap())
            .unwrap();
        assert_eq!(tick(&mut vm), Value::Int(8));
    }
}
#[test]
fn paused_old_frame_finishes_before_publication() {
    let mut vm = image("func tick()=>2+3;", Profile::Debug);
    let id = vm.program().lookup("match.hor", "tick").unwrap();
    vm.debug_arm().unwrap();
    assert_eq!(vm.call(id, &[]), Err(Trap::DebugStop));
    let pending = prepare(&vm, "match.hor", "func tick()=>8;").unwrap();
    assert!(matches!(vm.apply_reload(pending), Err(Error::Busy)));
    let mut result = Err(Trap::DebugStop);
    for _ in 0..20 {
        result = vm.debug_step();
        if result != Err(Trap::DebugStop) {
            break;
        }
    }
    assert_eq!(result, Ok(Value::Int(5)));
    vm.finish_tick().unwrap();
    vm.apply_reload(prepare(&vm, "match.hor", "func tick()=>8;").unwrap())
        .unwrap();
    assert_eq!(tick(&mut vm), Value::Int(8));
}

#[test]
fn a_script_of_a_3d_project_reloads() {
    use hidl_compiler::{bytecode::compile_resolved, gameplay::schema::host_names, resolve_with_effects};
    const USES: &str = "func ground()=>physics3d.raycast(vec3(0.0,1.0,0.0),vec3(0.0,-1.0,0.0),2.0);func tick()=>1;";
    const PLAIN: &str = "func tick()=>1;";
    let document = Module { path: "bundle.scene.hor", source: "scene 3d" };
    let load = |modules: &[Module<'_>], is_3d| {
        let resolution = resolve_with_effects(modules, host_names(is_3d));
        let mut vm = Vm::load(compile_resolved(&resolution, Profile::Dev).unwrap()).unwrap();
        vm.initialize().unwrap();
        vm.finish_tick().unwrap();
        vm
    };
    let script = |source| Module { path: "match.hor", source };
    // It uses the names already, or its bundle says that it is 3D and it starts to use them.
    for mut vm in [load(&[script(USES)], true), load(&[document, script(PLAIN)], true)] {
        assert_eq!(tick(&mut vm), Value::Int(1));
        for n in [2, 3] {
            let change = prepare(&vm, "match.hor", &USES.replace("=>1;", &format!("=>{n};"))).unwrap();
            vm.apply_reload(change).unwrap();
            assert_eq!(tick(&mut vm), Value::Int(n));
        }
    }
    // Any other project still doesn't have them.
    assert!(prepare(&load(&[script(PLAIN)], false), "match.hor", USES).is_err());
}

/// Types have numbers, and those of all that follow change when one is added.
#[test]
fn a_new_type_leaves_methods_and_collections_what_they_are() {
    const OLD: &str = "class Bag { var n: int = 1; } enum Mood { calm, angry } struct Point { x: int = 2 }
        class Walker { public:
            var bags: list<Bag> = [Bag()];
            var points: list<Point> = [Point {}];
            var moods: map<text, Mood> = {\"a\": Mood.angry};
            func step(): int {
                let more = () => this.bags.length;
                this.bags.push(Bag());
                this.points.push(Point { x: 3 });
                this.moods[\"b\"] = Mood.calm;
                return more() * 10 + this.points.length;
            }
        }
        let walker = Walker();
        func tick(): int { return walker.step(); }";
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(OLD, profile);
        assert_eq!(tick(&mut vm), Value::Int(22));
        for more in ["class Another { var y: text = \"\"; }", "enum Season { spring, fall }", "struct Size { w: f32 = 1.0 }"] {
            let next = format!("{more} {OLD}");
            let prepared = prepare(&vm, "match.hor", &next).unwrap();
            vm.apply_reload(prepared).unwrap();
            let before = tick(&mut vm);
            let back = prepare(&vm, "match.hor", OLD).unwrap();
            vm.apply_reload(back).unwrap();
            let Value::Int(before) = before else { panic!("{before:?}") };
            assert_eq!(tick(&mut vm), Value::Int(before + 11), "{more}");
        }
    }
}

/// Saves `next`, and gives the objects of plain classes what is new. Returns
/// what they miss.
fn save(vm: &mut Vm, next: &str) -> Vec<String> {
    let change = prepare(vm, "match.hor", next).unwrap();
    let before = vm.shared_program().clone();
    vm.apply_reload(change).unwrap();
    let missed = vm.catch_up_all(&before).unwrap();
    missed.iter().map(|missed| hidl_debug::describe_missed(vm.program(), missed)).collect()
}

const PURSE: &str = "var made = 0;
func next(): int { made += 1; return made; }
class Coin(worth: int, back: int = 3) { public:
    var id: int = next();
    var gold: int = worth;
    func total(): int { return this.gold; }
}
let coins: list<Coin> = [Coin(5), Coin(7)];
func tick(): int { return coins[0].total() * 100 + coins[1].total(); }
";

#[test]
fn objects_that_exist_get_the_new_fields_and_nothing_else() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(PURSE, profile);
        assert_eq!(tick(&mut vm), Value::Int(507));
        // From another field, a branch, a function, a parameter with a default and a new class.
        let more = PURSE
            .replace(
                "    func total(): int { return this.gold; }",
                "    var twice: int = this.gold * 2;
    var rich: bool = if this.gold > 6 { true } else { false };
    var behind: int = back;
    var lid: Lid = Lid();
    var more = () => this.gold + 1;
    func total(): int { return this.sum() + (if this.rich { 20 } else { 0 }) + this.behind + this.lid.n; }
    func sum(): int { return this.twice + this.more(); }",
            )
            .replace("class Coin", "class Lid { public: var n: int = next(); }\nclass Coin");
        assert_eq!(save(&mut vm, &more), Vec::<String>::new(), "{profile:?}");
        // The coins made 1 and 2, so their lids are 3 and 4, and no id was made again.
        assert_eq!(get(&vm, "made"), Value::Int(4));
        assert_eq!(tick(&mut vm), Value::Int((10 + 6 + 3 + 3) * 100 + 14 + 8 + 20 + 3 + 4));
        // The same text again gives nothing new.
        let again = more.replace("+ 1;\n", "+ 2;\n");
        assert_eq!(save(&mut vm, &again), Vec::<String>::new());
        assert_eq!(get(&vm, "made"), Value::Int(4));
    }
}

#[test]
fn a_field_that_needs_a_parameter_is_told() {
    let mut vm = image(PURSE, Profile::Dev);
    let more = PURSE.replace("var gold: int = worth;", "var gold: int = worth;\n    var first: int = worth;\n    var ok: int = 4;");
    let said = save(&mut vm, &more);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("match.hor:6: 'first' of Coin needs a parameter"), "{said:?}");
    assert!(said[0].ends_with("The ones that exist have 0 there"), "{said:?}");
    // A script can calculate with it, and an object made from now on has the parameter.
    let more = more.replace("return this.gold;", "return this.ok + this.first;");
    assert_eq!(save(&mut vm, &more), Vec::<String>::new());
    assert_eq!(tick(&mut vm), Value::Int(404));
    let more = more.replace("return coins[0]", "coins[1] = Coin(9); return coins[0]");
    assert_eq!(save(&mut vm, &more), Vec::<String>::new());
    assert_eq!(tick(&mut vm), Value::Int(413));
}

#[test]
fn a_new_field_without_its_parameter_is_empty_and_no_null() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(PURSE, profile);
        let fields = "var gold: int = worth;
    var a: f32 = if worth > 1 { 1.5 } else { 2.5 };
    var b: bool = worth > 1;
    var c: text = if worth > 1 { \"a\" } else { \"b\" };
    var d: list<int> = [worth];
    var e: map<text, int> = { \"n\": worth };";
        let sum = "this.d.push(3); this.e[\"k\"] = 4;
        return this.d.length * 10 + this.e[\"k\"] - 3 + (if this.b { 100 } else { 0 }) + this.c.length + (if this.a == 0.0 { 0 } else { 5 });";
        let more = PURSE.replace("var gold: int = worth;", fields).replace("return this.gold;", sum);
        let said = save(&mut vm, &more);
        assert_eq!(said.len(), 5, "{said:?}");
        assert_eq!(tick(&mut vm), Value::Int(1111), "{:?}", vm.fault());
    }
}

#[test]
fn a_start_value_that_fails_is_told_and_tried_again() {
    let mut vm = image(PURSE, Profile::Dev);
    let with = |value: &str| {
        let field = format!("var gold: int = worth;\n    var part: int = {value};");
        PURSE.replace("var gold: int = worth;", &field).replace("return this.gold;", "return this.part;")
    };
    let said = save(&mut vm, &with("10 / (this.gold - 5)"));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("match.hor:6: Division by zero: 10 / 0"), "{said:?}");
    // The first coin has 0 there until then, 10 / (7 - 5) is what the other has.
    assert_eq!(tick(&mut vm), Value::Int(5));
    assert_eq!(save(&mut vm, &with("10 / (this.gold - 4)")), Vec::<String>::new());
    assert_eq!(tick(&mut vm), Value::Int(1003));
}

#[test]
fn who_listens_to_an_event_still_does() {
    const BELL: &str = "class Bell {
public:
    event rung(by: int);
    func ring() { rung(4); }
}
var heard = 0;
let bell = Bell();
bell.rung += (by) => { heard += by; };
func tick(): int { bell.ring(); return heard; }
";
    let mut vm = image(BELL, Profile::Dev);
    assert_eq!(tick(&mut vm), Value::Int(4));
    let more = BELL.replace("    func ring()", "    var loud: bool = true;\n    event broken(by: int);\n    func ring()");
    assert_eq!(save(&mut vm, &more), Vec::<String>::new());
    assert_eq!(tick(&mut vm), Value::Int(8));
}

/// What has its value keeps it, and only what is new gets one, also where the compiler makes the code shorter.
#[test]
fn only_a_new_variable_gets_its_first_value() {
    const SHOP: &str = "var made = 0;
func next(): int { made += 1; return made; }
let area = 2 * 3 + 4;
let first = next();
let width = 5 * 6 + 1;
let names = [\"a\", \"b\"];
let second = next();
let size = if width > 30 { area * 2 } else { 10 };
func tick(): int { return made * 1000 + first * 100 + second * 10 + names.length; }
";
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(SHOP, profile);
        assert_eq!(tick(&mut vm), Value::Int(2122));
        let more = SHOP.replace("func tick", "let again = 5 * 6 + 1;\nlet third = next() + again - width;\nfunc tick");
        let more = more.replace("return made *", "return third * 100000 + again * 1000000 + made *");
        assert_eq!(save(&mut vm, &more), Vec::<String>::new());
        assert_eq!(tick(&mut vm), Value::Int(31_303_122), "{profile:?} {:?}", vm.fault());
        // One in the middle, between others that have theirs.
        let more = more.replace("let names", "let half = area / 2;\nlet fourth = next() * half;\nlet names");
        let more = more.replace("return third", "return fourth * 100000000 + third");
        assert_eq!(save(&mut vm, &more), Vec::<String>::new());
        assert_eq!(tick(&mut vm), Value::Int(2_031_304_122), "{profile:?} {:?}", vm.fault());
    }
}

const ZOO: &str = "var made = 0;
func next(): int { made += 1; return made; }
open class Animal(legs: int = 4) { public:
    var id: int = next();
    open func speak(): int { return 1; }
    func sum(): int { return speak() * 10 + legs; }
}
class Dog: Animal {
    var bones: int = 3;
    override func speak(): int { return 2; }
}
let all: list<Animal> = [Animal(), Dog()];
func tick(): int { return all[0].sum() * 100 + all[1].sum(); }
";

#[test]
fn objects_get_what_the_class_below_theirs_has_gained() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(ZOO, profile);
        assert_eq!(tick(&mut vm), Value::Int(1424));
        // A field, a function and one that uses both, for objects of both classes.
        let more = ZOO.replace("open func speak(): int { return 1; }", "var age: int = 5;
    open func speak(): int { return 1; }
    func old(): int { return age + 1; }").replace("+ legs;", "+ legs - 4 + old();");
        assert_eq!(save(&mut vm, &more), Vec::<String>::new(), "{profile:?}");
        assert_eq!(tick(&mut vm), Value::Int(1626));
        assert_eq!(get(&vm, "made"), Value::Int(2));
        // The class above begins to call what it replaces.
        let calls = more.replace("return 2;", "return base.speak() + 2;");
        assert_eq!(save(&mut vm, &calls), Vec::<String>::new());
        assert_eq!(tick(&mut vm), Value::Int(1636));
        // It has no function of its own any more, and then one again.
        let without = calls.replace("override func speak(): int { return base.speak() + 2; }", "");
        assert_eq!(save(&mut vm, &without), Vec::<String>::new());
        assert_eq!(tick(&mut vm), Value::Int(1616));
        assert_eq!(save(&mut vm, &more), Vec::<String>::new());
        assert_eq!(tick(&mut vm), Value::Int(1626));
        assert_eq!(get(&vm, "made"), Value::Int(2));
    }
}

#[test]
fn a_class_begins_to_build_on_another_one() {
    let source = |base: &str| {
        format!(
            "open class Named(name: int = 7) {{ public: var label: int = name; func named(): int {{ return label; }} }}
class Box(size: int){base} {{ var own: int = size; }}
let box = Box(3);
func tick(): dynamic {{ let it: dynamic = box; return it.own; }}"
        )
    };
    let mut vm = image(&source(""), Profile::Dev);
    assert_eq!(tick(&mut vm), Value::Int(3));
    let more = source(": Named").replace("return it.own;", "return it.own * 10 + it.named();");
    assert_eq!(save(&mut vm, &more), Vec::<String>::new());
    assert_eq!(tick(&mut vm), Value::Int(37));
}

#[test]
fn default_values_can_come_and_change() {
    const OLD: &str = "class Foe { var armor: int = 3; public: func hit(by: int, extra: int = 1): int => by * 10 + extra; }
        let foe: Foe = Foe(); func far(n: int, by: int): int => n + by; func tick(): int => foe.hit(2) + far(1, 1);";
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(OLD, profile);
        assert_eq!(tick(&mut vm), Value::Int(23));
        // The object that is there has the methods of the new file.
        let next = OLD
            .replace("extra: int = 1", "extra: int = armor * 2")
            .replace("by: int):", "by: int = 100):")
            .replace("far(1, 1)", "far(1)");
        save(&mut vm, &next);
        assert_eq!(tick(&mut vm), Value::Int(127));
        save(&mut vm, OLD);
        assert_eq!(tick(&mut vm), Value::Int(23));
    }
}

#[test]
fn a_field_becomes_a_computed_member_and_back() {
    let of = |area: &str, size: &str| {
        format!(
            "class Box {{ public: var side: int = 3; {area} }} struct Size {{ side: int, {size} }}
            let one = Box(); let two = Size {{ side: 4 }};
            func tick(): list<int> => [one.area, two.area];"
        )
    };
    let field = of("var area: int = 1;", "area: int = 2");
    let mut vm = image(&field, Profile::Debug);
    assert_eq!(shown(&mut vm), "[1, 2]");
    save(&mut vm, &of("area: int => side * side;", "area: int => side * side;"));
    assert_eq!(shown(&mut vm), "[9, 16]");
    save(&mut vm, &of("area: int => side * 2;", "area: int => side * 2;"));
    assert_eq!(shown(&mut vm), "[6, 8]");
    save(&mut vm, &field);
    assert_eq!(shown(&mut vm), "[1, 2]");
}

/// What belongs to a class itself keeps its value like a variable of the file, wherever it is written.
#[test]
fn a_class_keeps_its_static_members() {
    let of = |first: &str, by: &str| {
        format!(
            "class Hero {{ {first} public: static let most: int = 7; static var made: int = 1; static func make(): int {{ made += {by}; return made; }} }}
            func make(): int => 5;
            class Boss {{ public: static var made: int = 100; static func make(): int => made; }}
            func tick(): list<int> => [Hero.make(), Hero.most, make(), Boss.make()];"
        )
    };
    let mut vm = image(&of("", "1"), Profile::Debug);
    assert_eq!(shown(&mut vm), "[2, 7, 5, 100]");
    save(&mut vm, &of("", "10"));
    assert_eq!(shown(&mut vm), "[12, 7, 5, 100]");
    save(&mut vm, &of("static let more: int = 3;", "more"));
    assert_eq!(shown(&mut vm), "[15, 7, 5, 100]");
    save(&mut vm, &of("static let more: int = 4;", "more").replace("most: int = 7", "most: int = 8"));
    assert_eq!(shown(&mut vm), "[19, 8, 5, 100]");
}

const RULED: &str = r#"func later<T>(what: T): T => what;
type Share = float in 0 to 1;
struct Span { low: int, high: int = 9, invariant this.low <= this.high }
class Hero { public:
    var speed: float in 0 to 100 = 5;
    var room: int in 1 to 20 = 4;
    var bag: int in 0 to this.room = 1;
    invariant this.bag < 15;
}
class Foe { public:
    var speed: float in 0 to 100 = 5;
    var bag: int in 0 to 3 = 1;
}
var share: Share = 0.5;
var count: int in 0 to 9 = 1;
let hero = Hero();
let foe = Foe();
func said(what: dynamic): text { try { what(); return "well"; } catch (error) { return error.message; } }
func tick(): text {
    let [speed, other, bag, half, many, span] = [
        said(() => { hero.speed = later(60.0); }),
        said(() => { foe.speed = later(60.0); }),
        said(() => { hero.bag = later(5); }),
        said(() => { share = later(2.0); }),
        said(() => { count = later(8); }),
        said(() => Span { low: later(12) }),
    ];
    // A value that breaks a rule stays, and whoever writes next to the object hears of it again.
    hero.speed = 5;
    hero.bag = 1;
    foe.speed = 5;
    share = 0.5;
    count = 1;
    return $"{speed}|{other}|{bag}|{half}|{many}|{span}";
}
"#;

/// Each class, struct, type and variable has functions of its own for its rules, and those have to be found again as well.
#[test]
fn a_script_with_rules_changes_while_it_runs() {
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(RULED, profile);
        let said = |vm: &mut Vm| {
            let all = shown(vm);
            let all: Vec<_> = all.trim_matches('"').split('|').map(|line| line != "well").collect();
            <[bool; 6]>::try_from(all).unwrap()
        };
        assert_eq!(said(&mut vm), [false, false, true, true, false, true], "{profile:?}");
        // The range of one class only, and what stands around it stays.
        let slow = RULED.replacen("speed: float in 0 to 100", "speed: float in 0 to 50", 1);
        assert_eq!(save(&mut vm, &slow), Vec::<String>::new());
        assert_eq!(said(&mut vm), [true, false, true, true, false, true], "{profile:?}");
        // The other kinds, one after the other.
        let wide = slow.replace("type Share = float in 0 to 1", "type Share = float in 0 to 3");
        assert_eq!(save(&mut vm, &wide), Vec::<String>::new());
        assert_eq!(said(&mut vm), [true, false, true, false, false, true], "{profile:?}");
        let few = wide.replace("count: int in 0 to 9", "count: int in 0 to 8").replace("later(8)", "later(9)");
        assert_eq!(save(&mut vm, &few), Vec::<String>::new());
        assert_eq!(said(&mut vm), [true, false, true, false, true, true], "{profile:?}");
        let apart = few.replace("this.low <= this.high", "this.low != this.high");
        assert_eq!(save(&mut vm, &apart), Vec::<String>::new());
        assert_eq!(said(&mut vm), [true, false, true, false, true, false], "{profile:?}");
        // Another class with rules in front of them.
        let more = format!("class Wall {{ public: var width: int in 1 to 5 = 2; invariant this.width != 4; }}\n{apart}");
        assert_eq!(save(&mut vm, &more), Vec::<String>::new());
        assert_eq!(said(&mut vm), [true, false, true, false, true, false], "{profile:?}");
    }
}

/// `foes.filter(foe => …)` and `foes.map(foe => …)` in one function are two of the same name.
#[test]
fn functions_that_nobody_gave_a_name_are_told_apart() {
    const TWO: &str = "let held = [];
func begin() { held.push(n => n + 1); held.push(n => n * 10); }
func drop_all() { held.clear(); }
func tick(): int => if held.length > 1 { held[0](5) * 1000 + held[1](5) } else { held.length };";
    let run = |vm: &mut Vm, name: &str| {
        let id = vm.program().lookup("match.hor", name).unwrap();
        vm.call(id, &[]).unwrap();
        vm.finish_tick().unwrap();
    };
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(TWO, profile);
        run(&mut vm, "begin");
        assert_eq!(tick(&mut vm), Value::Int(6050));
        let begin = |inside: &str| TWO.replace("held.push(n => n + 1); held.push(n => n * 10);", inside);
        for (inside, value) in [
            // One of them, one in front of both, that one gone again, and both at once.
            ("held.push(n => n + 1); held.push(n => n * 20);", 6100),
            ("held.push(n => 7); held.push(n => n + 1); held.push(n => n * 20);", 6100),
            ("held.push(n => n * 20); held.push(n => n + 1);", 6100),
            ("held.push(n => n + 1); held.push(n => n * 20);", 6100),
            ("held.push(n => n + 2); held.push(n => n * 30);", 7150),
        ] {
            assert_eq!(save(&mut vm, &begin(inside)), Vec::<String>::new());
            assert_eq!(tick(&mut vm), Value::Int(value), "{inside}");
        }
        // Which of the two is left can't be said, so the program stays as it is as long as somebody can call them.
        let one = begin("\nheld.push(n => n + 9);");
        let change = prepare(&vm, "match.hor", &one).unwrap();
        let refused = hidl_debug::describe_reload_error(&vm.apply_reload(change).unwrap_err());
        assert!(refused.starts_with("match.hor:2: The running program still holds this function"), "{refused}");
        assert_eq!(tick(&mut vm), Value::Int(7150));
        run(&mut vm, "drop_all");
        assert_eq!(save(&mut vm, &one), Vec::<String>::new());
        run(&mut vm, "begin");
        assert_eq!(tick(&mut vm), Value::Int(1));
    }
}

/// What a function takes from around it is only a matter for those that somebody holds.
#[test]
fn a_function_that_is_made_anew_may_use_other_variables() {
    const NEAR: &str = "var held: dynamic = () => 0;
func begin(by: int) { held = () => 100; }
func near(reach: int): int => [1, 5, 8, 12].filter(n => n < 6).length;
func tick(): int => near(10) + held();";
    for profile in [Profile::Debug, Profile::Dev] {
        let mut vm = image(NEAR, profile);
        assert_eq!(tick(&mut vm), Value::Int(2));
        let far = NEAR.replace("n < 6", "n < reach");
        assert_eq!(save(&mut vm, &far), Vec::<String>::new());
        assert_eq!(tick(&mut vm), Value::Int(3));
        let id = vm.program().lookup("match.hor", "begin").unwrap();
        vm.call(id, &[Value::Int(1)]).unwrap();
        vm.finish_tick().unwrap();
        assert_eq!(tick(&mut vm), Value::Int(103));
        let change = prepare(&vm, "match.hor", &far.replace("() => 100", "() => 100 + by")).unwrap();
        let refused = hidl_debug::describe_reload_error(&vm.apply_reload(change).unwrap_err());
        assert!(refused.starts_with("match.hor:2: This function uses other variables around it than before"), "{refused}");
        assert_eq!(tick(&mut vm), Value::Int(103));
    }
}

/// A question of the debugger, the names it needs and each save make another program, in which every function has to find
/// itself again.
#[test]
#[cfg_attr(miri, ignore = "it reads folders")]
fn every_example_takes_its_own_place() {
    use hidl_compiler::{bytecode::compile_resolved, gameplay::schema::host_names, mir::FnId, resolve_with_effects};
    fn scripts(folder: &std::path::Path, inside: &str, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = format!("{inside}{}", path.file_name().unwrap().to_string_lossy());
            if path.is_dir() {
                scripts(&path, &format!("{name}/"), out);
            } else if name.ends_with(".hor") {
                out.push((name, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let mut all = vec![];
    for folder in ["../../../docs/spec/v1/examples", "../hidl-aot/tests/fixtures", "../hidl-cli/tests/fixtures", "../hidl-services/templates", "tests/sessions"] {
        scripts(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(folder), "", &mut all);
    }
    let (mut tried, mut others) = (0, vec![]);
    for (path, source) in &all {
        let resolution = resolve_with_effects(&[Module { path, source }], host_names(true));
        let program = match compile_resolved(&resolution, Profile::Dev) {
            Ok(program) => program,
            Err(why) => {
                others.extend(why.lines(&resolution).into_iter().next());
                continue;
            }
        };
        let next = program.replacement(&resolution).unwrap_or_else(|why| panic!("{path}: {why}"));
        assert_eq!(next.parted(), [], "{path}");
        // What gives a behaviour what it lacks stands behind the others.
        assert!(next.function_count() >= program.function_count(), "{path}");
        for id in 0..program.function_count() as u32 {
            assert_eq!(next.function_slot(FnId(id)), id, "{path}");
        }
        tried += 1;
    }
    assert!(tried > 60, "only {tried} of {} scripts compile alone, {others:#?}", all.len());
}
