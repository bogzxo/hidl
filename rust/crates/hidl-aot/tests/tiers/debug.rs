//! A program for a debugger, which keeps every variable readable.
use super::exits::Development;
use super::*;
use hidl_compiler::{
    Slot,
    bytecode::{Local, compile_debug_with},
    mir::FnId,
    types::TypingMode,
};
use hidl_runtime::{
    Trap,
    vm::{
        Limits,
        debug::{Observer, Sight},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, atomic::Ordering},
};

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
            for (x in [1, 2, 3]) { a = match x { 1 => \"one\", _ when x == n => \"n\", _ => a }; }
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
        (
            failures::SCRIPT,
            vec![
                ("around", vec![int(9)]),
                ("changed", vec![int(5)]),
                ("nested", vec![int(3)]),
                ("rounds", vec![int(9)]),
                ("block", vec![int(3)]),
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
fn compiled_code_leaves_every_variable_of_a_loop() {
    let steps = "
        class Box(of: int) { public: var size: int = of; func grow(): int { this.size += 1; this.size } }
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
}

#[test]
fn compiled_code_leaves_every_variable_at_an_exit() {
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
}

/// One test for each function of the game, and six for the longest, so that they run beside each other. A part takes every
/// sixth budget.
macro_rules! in_a_game {
    ($($test:ident: $name:literal $n:literal $part:literal of $parts:literal;)+) => {
        mod compiled_code_leaves_every_variable_of_a_game {
            $(#[test]
            fn $test() {
                super::sweep_a_game($name, $n, $part, $parts);
            })+
        }
    };
}
in_a_game! {
    levels_0: "levels" 3 0 of 6;
    levels_1: "levels" 3 1 of 6;
    levels_2: "levels" 3 2 of 6;
    levels_3: "levels" 3 3 of 6;
    levels_4: "levels" 3 4 of 6;
    levels_5: "levels" 3 5 of 6;
    out_of: "out_of" 2 0 of 1;
    units: "units" 3 0 of 1;
    loot: "loot" 4 0 of 1;
    missing: "missing" 2 0 of 1;
    literals: "literals" 2 0 of 1;
    arms: "arms" 5 0 of 1;
    unknown: "unknown" 2 0 of 1;
    write: "write" 2 0 of 1;
}
fn sweep_a_game(name: &str, n: i64, part: u64, parts: usize) {
    let mut t = Development::new(debugged(include_str!("../fixtures/games.hor")));
    t.math = true;
    t.sweep(name, &[int(n)], 1 + 11 * part, 11 * parts);
}

/// Where the instructions were that an observer saw: the function, the place in
/// it, the instructions before and the frames.
type Look = (FnId, u32, u64, usize);
struct Looks {
    seen: Arc<Mutex<Vec<Look>>>,
    /// Pause at every so many of them.
    every: usize,
}
impl Observer for Looks {
    fn before(&mut self, vm: &Vm) -> bool {
        let frame = vm.frames().last().unwrap();
        let look = (frame.function, frame.pc, vm.steps(), vm.depth());
        let mut seen = self.seen.lock().unwrap();
        // It goes on with the instruction it paused at.
        if seen.last() == Some(&look) {
            return false;
        }
        seen.push(look);
        seen.len() % self.every == 0
    }
}
/// The frames of a paused machine and the variables in them.
fn paused(vm: &Vm) -> Vec<(FnId, u32, Vec<(String, String)>)> {
    let frame = |i: usize| {
        let frame = &vm.frames()[i];
        let locals = visible(vm, frame.function, frame.pc);
        let read = |local: &Local| {
            let value = &vm.registers(i).unwrap()[local.reg as usize];
            (local.name.clone(), exits::deep(vm, value, 3))
        };
        let locals = locals.into_values().map(read).collect();
        (frame.function, frame.pc, locals)
    };
    (0..vm.frames().len()).map(frame).collect()
}
/// Everything a debugger sees of one call.
#[derive(Debug, PartialEq)]
struct Session {
    seen: Vec<Look>,
    pauses: Vec<Vec<(FnId, u32, Vec<(String, String)>)>>,
    end: String,
    steps: u64,
}
fn session(vm: &mut Vm, name: &str, args: &[Arg], sight: &Sight, every: usize) -> Session {
    let args = pass(vm, args);
    let id = vm.program().lookup(PATH, name).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let observer = Looks {
        seen: seen.clone(),
        every,
    };
    vm.debug_observe(Box::new(observer), sight.clone());
    let mut result = vm.call(id, &args);
    let mut pauses = Vec::new();
    while result == Err(Trap::DebugStop) {
        pauses.push(paused(vm));
        assert_eq!(vm.depth(), vm.frames().len());
        let observer = vm.debug_release().unwrap();
        let until = match sight.until {
            u64::MAX => u64::MAX,
            until => vm.steps() + until,
        };
        vm.debug_observe(
            observer,
            Sight {
                until,
                ..sight.clone()
            },
        );
        vm.attention().store(false, Ordering::Relaxed);
        result = vm.debug_go();
    }
    let end = match &result {
        Ok(value) => exits::deep(vm, value, 3),
        Err(trap) => format!("{trap:?} {:?} {:?}", vm.fault(), paused(vm)),
    };
    let steps = vm.steps();
    vm.debug_release();
    vm.abandon();
    let _ = vm.finish_tick();
    let seen = std::mem::take(&mut *seen.lock().unwrap());
    Session {
        seen,
        pauses,
        end,
        steps,
    }
}
const CALLS: [(&str, i64); 6] = [
    ("caught", 5),
    ("follow", 3),
    ("nested", 6),
    ("emptied", 5),
    ("chain", 4),
    ("each", 5),
];
fn observed() -> Development {
    let more = "
        func leaf(n: int): int { let twice = n * 2; if (twice > 6) { return twice - 6 / (n - 4); } twice }
        func middle(n: int): int { var sum = 0; for (i in 0..n) { sum += leaf(i); } sum }
        func chain(n: int): int { let first = middle(n); let second = middle(n + 1); first + second }
        class Item(by: int) { public:
            var total: int = by;
            func add(n: int): int { this.total += leaf(n); this.total }
            func twice(n: int): int { this.add(n) + this.add(n + 1) }
        }
        func each(n: int): int {
            let items: list<Item> = [Item(1), Item(2)];
            var sum = 0;
            for (item in items) { for (i in 0..n) { sum += item.twice(i); } }
            sum
        }";
    Development::new(debugged(&format!("{}{more}", exits::LEAVES)))
}
fn sight(t: &Development, names: &[&str]) -> Sight {
    let functions = t.program.mir().functions.values();
    Sight {
        functions: functions
            .map(|f| names.contains(&f.name.as_str()))
            .collect(),
        depth: 0,
        until: u64::MAX,
        before: None,
    }
}

#[test]
fn an_observer_sees_the_same_in_compiled_code() {
    let t = observed();
    let all = [
        "divide", "note", "leaf", "add", "middle", "each", "far", "nested",
    ];
    let mut sets: Vec<Vec<&str>> = all.iter().map(|&name| vec![name]).collect();
    sets.extend([
        vec![],
        vec!["leaf", "chain"],
        vec!["Item", "twice"],
        all.to_vec(),
    ]);
    for names in &sets {
        for (name, n) in CALLS {
            for (depth, every) in [(0, usize::MAX), (0, 7), (0, 1), (1, 5), (2, 3), (3, 1)] {
                let sight = Sight {
                    depth,
                    ..sight(&t, names)
                };
                let vms = &mut t.vms(Limits::default());
                let [vm, jit, _, counting] = vms
                    .each_mut()
                    .map(|vm| session(vm, name, &[int(n)], &sight, every));
                assert_eq!(counting, vm, "{name}, counting, looking at {names:?}");
                t.same_counts(vms.each_ref(), name);
                assert_eq!(
                    jit, vm,
                    "{name}, looking at {names:?}, {depth} deep, every {every}"
                );
                let looks = depth > 0 || names.contains(&name);
                assert!(!looks || !vm.seen.is_empty(), "{name} {names:?}");
            }
        }
    }
}

#[test]
fn a_pause_at_a_count_is_exact() {
    let t = observed();
    for (name, n) in CALLS {
        for until in [1, 2, 7, 40, 41, 97] {
            let sight = Sight {
                until,
                ..sight(&t, &[])
            };
            let vms = &mut t.vms(Limits::default());
            let [vm, jit, ..] = vms
                .each_mut()
                .map(|vm| session(vm, name, &[int(n)], &sight, 1));
            assert_eq!(jit, vm, "{name}, {until} at a time");
        }
    }
}

#[test]
fn attention_pauses_a_loop() {
    let t = Development::new(debugged(
        "func forever(n: int): int { var at = 0; while (at >= 0) { at = (at + n) % 1000; } at }",
    ));
    let id = t.program.lookup(PATH, "forever").unwrap();
    let limits = Limits {
        steps: u64::MAX,
        ..Limits::default()
    };
    for mut vm in t.vms(limits) {
        let looks = Looks {
            seen: Default::default(),
            every: 1,
        };
        vm.debug_observe(Box::new(looks), sight(&t, &[]));
        let flag = vm.attention();
        let other = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            flag.store(true, Ordering::Relaxed);
        });
        assert_eq!(vm.call(id, &[Value::Int(3)]), Err(Trap::DebugStop));
        other.join().unwrap();
        let frames = paused(&vm);
        assert_eq!(frames.len(), 1);
        assert!(
            frames[0].2.iter().any(|(name, _)| name == "at"),
            "{frames:?}"
        );
        assert!(vm.steps() > 1000);
        vm.debug_release();
        assert_eq!(vm.debug_step(), Err(Trap::DebugStop));
    }
}
