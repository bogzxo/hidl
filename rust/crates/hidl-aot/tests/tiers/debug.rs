//! A program for a debugger, which keeps every variable readable.
use super::exits::Development;
use super::*;
use hidl_compiler::{
    Slot,
    bytecode::{Local, compile_debug_with},
    mir::FnId,
    types::TypingMode,
};
use hidl_runtime::Trap;
use std::collections::{BTreeMap, BTreeSet};

fn debugged(source: &str) -> Program {
    let sources = [Module { path: PATH, source }];
    let resolution = hidl_compiler::resolve(&sources);
    compile_debug_with(&resolution, TypingMode::Checked).unwrap()
}

/// The variables of a frame that its place is in the scope of.
fn visible(vm: &Vm, function: FnId, pc: u32) -> BTreeMap<Slot, &Local> {
    let program = vm.program();
    let at = program.entry(function).unwrap().debug_info[pc as usize]
        .span
        .start;
    let mut locals = program.symbols().unwrap().locals(function, pc);
    locals.retain(|_, local| (local.scope.start..local.scope.end).contains(&at));
    locals
}

/// Compare the variables of the running frame with those `followed`.
fn look(
    vm: &Vm,
    name: &str,
    followed: &mut Vec<BTreeMap<Slot, (Local, String)>>,
    missing: &mut BTreeSet<String>,
) {
    followed.resize_with(vm.frames().len(), BTreeMap::new);
    let symbols = vm.program().symbols().unwrap();
    let depth = vm.frames().len() - 1;
    let frame = &vm.frames()[depth];
    let changes = symbols.changes.get(&(frame.function, frame.pc));
    let registers = vm.registers(depth).unwrap();
    let read = |local: &Local| match &registers[local.reg as usize] {
        Value::Text(text) => text.as_str().into(),
        // What it refers to may have changed since.
        v if v.is_reference() => format!("{v:?}"),
        v => show(vm, v),
    };
    for local in changes.into_iter().flatten() {
        followed[depth].insert(local.slot, (local.clone(), read(local)));
    }
    let known = visible(vm, frame.function, frame.pc);
    for (slot, local) in &known {
        let place = format!("{} in {name} at {}", local.name, frame.pc);
        let before = followed[depth].get(slot);
        let before = before.unwrap_or_else(|| panic!("{place} is new"));
        assert_eq!(read(local), before.1, "{place}");
    }
    let site = vm.program().entry(frame.function).unwrap().debug_info[frame.pc as usize];
    for (slot, (local, _)) in &followed[depth] {
        let within = (local.scope.start..local.scope.end).contains(&site.span.start);
        if within && !known.contains_key(slot) {
            missing.insert(local.name.clone());
        }
    }
}

/// Step through a call and follow the value of every assignment. Where the program is tells
/// the same as how it came there. Returns the names that were missing.
fn follow(vm: &mut Vm, name: &str, args: &[Arg]) -> BTreeSet<String> {
    let args = pass(vm, args);
    let id = vm.program().lookup(PATH, name).unwrap();
    let mut followed: Vec<BTreeMap<Slot, (Local, String)>> = Vec::new();
    let mut missing = BTreeSet::new();
    vm.debug_arm().unwrap();
    let mut result = vm.call(id, &args);
    for _ in 0..20_000 {
        if result != Err(Trap::DebugStop) {
            break;
        }
        look(vm, name, &mut followed, &mut missing);
        result = vm.debug_step();
    }
    vm.abandon();
    let _ = vm.finish_tick();
    missing
}

#[test]
fn a_place_tells_where_the_variables_are() {
    let steps = "
        func ways(n: int): int {
            var a: int = 1;
            var same: int = a;
            var last: int = 0;
            for (i in 0..n) {
                if (i % 2 == 0) { a = i; } else { let inner = i * 2; last = inner; }
                while (last > 2) { last = last - 1; if (last == 5) { break; } }
                same = a;
            }
            let end = n;
            end
        }
        func other(n: int): text {
            var a: text = \"\";
            for (x in [1, 2, 3]) { a = match x { 1 => \"one\", n => \"n\", _ => a }; }
            let keep = () => a;
            a = \"end\";
            keep()
        }";
    let mut vm = Vm::load(debugged(steps)).unwrap();
    // What the turn before declared is gone until this one declares it.
    let missing = follow(&mut vm, "ways", &[int(9)]);
    assert_eq!(missing, ["inner".to_string()].into());
    let missing = follow(&mut vm, "other", &[int(2)]);
    assert_eq!(missing, ["x".to_string()].into());
    for (source, calls) in [
        (
            include_str!("../fixtures/games.hor"),
            vec![
                ("levels", vec![int(4)]),
                ("out_of", vec![int(2)]),
                ("units", vec![int(4)]),
                ("loot", vec![int(5)]),
                ("missing", vec![int(2)]),
                ("literals", vec![int(3)]),
                ("arms", vec![int(8)]),
                ("unknown", vec![int(2)]),
            ],
        ),
        (
            exits::LEAVES,
            vec![
                ("caught", vec![int(5)]),
                ("walk", vec![int(5), int(4)]),
                ("follow", vec![int(3)]),
                ("down", vec![int(5), int(3)]),
                ("nested", vec![int(6)]),
                ("lanes", vec![int(20), f32(0.25)]),
            ],
        ),
    ] {
        let mut vm = Vm::load(debugged(source)).unwrap();
        prepare(&mut vm, true);
        for (name, args) in calls {
            follow(&mut vm, name, &args);
        }
    }
}

#[test]
fn compiled_code_leaves_every_variable() {
    let steps = "
        class Box(of: int) { var size: int = of; func grow(): int { this.size += 1; this.size } }
        func loops(n: int): int {
            var a: int = 1;
            var half: f32 = 0.5;
            let box = Box(n);
            let grow = box.grow;
            for (i in 0..n) {
                let twice = i * 2;
                let old = a;
                if (i % 2 == 0) { a = twice; } else { half = half * 0.5; let gone = old + 1; a = gone; }
                let fun = (x: int) => x + 1;
                a = a + box.grow() + 60 / (n - i);
            }
            let end = a / (n - 4);
            end + 1
        }";
    let t = Development::new(debugged(steps));
    t.sweep("loops", &[int(5)], 1, 1);
    t.sweep("loops", &[int(4)], 1, 1);
    let t = Development::new(debugged(exits::LEAVES));
    for (name, args) in [
        ("divide", vec![int(7), int(0)]),
        ("caught", vec![int(4)]),
        ("walk", vec![int(3), int(2)]),
        ("follow", vec![int(3)]),
        ("down", vec![int(5), int(0)]),
        ("nested", vec![int(6)]),
        ("lanes", vec![int(21), f32(0.25)]),
        ("emptied", vec![int(5)]),
    ] {
        t.sweep(name, &args, 1, 1);
    }
    let mut t = Development::new(debugged(include_str!("../fixtures/games.hor")));
    t.math = true;
    for (name, args) in [
        ("levels", vec![int(3)]),
        ("out_of", vec![int(2)]),
        ("units", vec![int(3)]),
        ("loot", vec![int(4)]),
        ("missing", vec![int(2)]),
        ("literals", vec![int(2)]),
        ("arms", vec![int(5)]),
        ("unknown", vec![int(2)]),
        ("write", vec![int(2)]),
    ] {
        t.sweep(name, &args, 1, 11);
    }
}
