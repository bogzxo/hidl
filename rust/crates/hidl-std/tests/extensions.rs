//! What is between Hex and an extension, with a small stand-in for Hex.
use hidl_compiler::{
    Module, Profile, compile_resolved,
    packages::{Package, extension, resolve_packages},
};
use hidl_runtime::{CoroutineData, Trap, Value, Vm};
use std::{cell::RefCell, rc::Rc};

const PROJECT: &str = "project { name: \"todo\", namespace: Todo, version: 1.0.0, typing: strict, extension: { about: \"All of them.\" } }";

const SCRIPT: &str = "namespace Todo;

func ask() {
    let picked = await hex.menu([\"One\", \"Two\"]);
    hex.say(picked == null ? \"none\" : $\"{picked}\");
}

func broken(file: text) {
    let none: list<int> = [];
    hex.say($\"{none[4]}\");
}

func main() {
    hex.on_save((file) => { ask(); });
    hex.on_save(broken);
    hex.on_save((file) => { hex.say($\"saved {file}\"); });
    hex.watch(\"a.txt\", (file) => { hex.say($\"changed {file}\"); });
    hex.on_tab(() => false);
    hex.on_tab(() => { hex.say(\"tab\"); return true; });
    hex.after(1s, () => { hex.say(\"once\"); });
    hex.every(1s, () => { hex.say(\"again\"); });
}
";

type Seen = Rc<RefCell<Vec<String>>>;

/// The extension after its `main`, what it has said since, and who listens for what.
fn started() -> (Vm, Seen, Seen) {
    let packages = [Package {
        manifest: Module { path: "project.hor", source: PROJECT },
        modules: &[Module { path: "main.hor", source: SCRIPT }],
    }];
    let resolution = resolve_packages(&packages).unwrap();
    assert!(resolution.errors.is_empty(), "{:?}", resolution.errors);
    let program = compile_resolved(&resolution, Profile::Dev).unwrap();
    let main = program.lookup("todo/main.hor", "main").unwrap();
    let mut vm = Vm::load(program).unwrap();
    hidl_std::install(&mut vm, hidl_std::Capabilities::default()).unwrap();
    let (said, listening) = (Seen::default(), Seen::default());
    let kept = said.clone();
    vm.bindings
        .install_effect("__hex_say", &[("message", "text"), ("bad", "bool")], "dynamic", move |_, values| {
            let Value::Text(message) = &values[0] else { panic!("{values:?}") };
            kept.borrow_mut().push(message.to_string());
            Ok(Value::Null)
        })
        .unwrap();
    let kept = listening.clone();
    vm.bindings
        .install_effect(
            "__hex_listen",
            &[("event", "text"), ("number", "int"), ("path", "dynamic")],
            "dynamic",
            move |_, values| {
                let [Value::Text(event), Value::Int(number), path] = values else { panic!("{values:?}") };
                let path = if let Value::Text(path) = path { format!(" {path}") } else { String::new() };
                kept.borrow_mut().push(format!("{event} {number}{path}"));
                Ok(Value::Null)
            },
        )
        .unwrap();
    let kept = listening.clone();
    vm.bindings
        .install_effect(
            "__hex_timer",
            &[("number", "int"), ("time", "dynamic"), ("again", "bool")],
            "dynamic",
            move |_, values| {
                let [Value::Int(number), _, Value::Bool(again)] = values else { panic!("{values:?}") };
                kept.borrow_mut().push(format!("timer {number} {again}"));
                Ok(Value::Null)
            },
        )
        .unwrap();
    vm.bindings
        .install_effect("__hex_menu", &[("choices", "dynamic"), ("about", "dynamic")], "dynamic", |heap, _| {
            let token = CoroutineData { function: u32::MAX, version: 0, pc: 0, stack: vec![] };
            Ok(Value::Coroutine(heap.alloc_coroutine(token).unwrap()))
        })
        .unwrap();
    vm.call(main, &[]).unwrap();
    (vm, said, listening)
}

fn call(vm: &mut Vm, number: i64, what: &str) -> Result<Value, Trap> {
    let path = format!("{}/{}", extension::LIBRARY.name, extension::LIBRARY.script.path);
    let entry = vm.program().lookup(&path, "call").expect("the entry for Hex");
    vm.call(entry, &[Value::Int(number), Value::Text(what.into())])
}

#[test]
fn hex_knows_what_each_function_waits_for() {
    let (_, said, listening) = started();
    let all = ["save 1", "save 2", "save 3", "file 4 a.txt", "tab 5", "tab 6", "timer 7 false", "timer 8 true"];
    assert_eq!(*listening.borrow(), all);
    assert_eq!(*said.borrow(), [""; 0]);
}

/// One function shows a menu, the next fails, and the third has its turn all the same.
#[test]
fn a_function_that_waits_or_fails_stops_no_other() {
    let (mut vm, said, _) = started();
    let Err(Trap::Suspended(menu)) = call(&mut vm, 1, "b.txt") else { panic!("a menu") };
    // Outside of Debug the host gets `null` and finds the fault.
    assert_eq!(call(&mut vm, 2, "b.txt"), Ok(Value::Null));
    assert_eq!(vm.fault().expect("there is no item 4").reason.code(), "V003");
    vm.forget_fault();
    assert_eq!(call(&mut vm, 3, "b.txt"), Ok(Value::Bool(true)));
    assert_eq!(*said.borrow(), ["saved b.txt"]);
    assert_eq!(vm.resume(menu, Value::Int(1)), Ok(Value::Bool(true)));
    assert_eq!(*said.borrow(), ["saved b.txt", "1"]);
}

#[test]
fn a_menu_that_nobody_answers_gives_null() {
    let (mut vm, said, _) = started();
    let Err(Trap::Suspended(menu)) = call(&mut vm, 1, "b.txt") else { panic!("a menu") };
    assert_eq!(vm.resume(menu, Value::Null), Ok(Value::Bool(true)));
    assert_eq!(*said.borrow(), ["none"]);
}

#[test]
fn tab_is_taken_by_the_one_that_says_so() {
    let (mut vm, said, _) = started();
    assert_eq!(call(&mut vm, 5, ""), Ok(Value::Bool(false)));
    assert_eq!(call(&mut vm, 6, ""), Ok(Value::Bool(true)));
    assert_eq!(*said.borrow(), ["tab"]);
}

#[test]
fn what_runs_once_is_gone_afterwards() {
    let (mut vm, said, _) = started();
    for _ in 0..2 {
        call(&mut vm, 7, "").unwrap();
        call(&mut vm, 8, "").unwrap();
    }
    assert_eq!(*said.borrow(), ["once", "again", "again"]);
}
