//! Which calls may suspend. Behind them a function needs a way in for when it
//! goes on.
//!
//! A behaviour calls most things by name on objects the compiler knows nothing
//! about: `me.body.on_floor()`, `enemy.ai.squash()`. This analysis follows the
//! names. A call by name reaches the functions the program stores under that
//! name, and any function at all once something unknown is stored there.
use hidl_compiler::Program;
use hidl_compiler::mir::{Block, Def, FnId, Function, InstData, Op, Term, Type, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The list of hooks on an instance, which only the host calls.
const HOOKS: &str = "$hidl.lifecycle";

#[derive(Default)]
struct Named {
    functions: BTreeSet<FnId>,
    /// Something was stored here that may be any function.
    unknown: bool,
}

pub(crate) struct Awaits {
    names: BTreeMap<String, Named>,
    /// Functions whose value goes somewhere this does not follow.
    loose: BTreeSet<FnId>,
    /// Something unknown was stored under a name made at run time.
    unknown_name: bool,
    may: Vec<bool>,
}

enum Reached {
    Nothing,
    One(FnId),
    Name(String),
    Anything,
}

/// Where a value comes from, behind the operations that pass it on.
pub(crate) fn origin(f: &Function, mut v: Value) -> Option<&InstData> {
    loop {
        let Def::Inst(def) = f.values[v].def else {
            return None;
        };
        let inst = &f.insts[def];
        match inst.op {
            Op::Box | Op::Literal(..) | Op::Copy | Op::Guard | Op::GuardType(_) => v = inst.args[0],
            _ => return Some(inst),
        }
    }
}
fn function(f: &Function, v: Value) -> Option<FnId> {
    match origin(f, v)?.op {
        Op::Function(t) | Op::Closure(t) | Op::Beside(t) => Some(t),
        _ => None,
    }
}
fn text(f: &Function, v: Value) -> Option<&str> {
    match &origin(f, v)?.op {
        Op::Str(name) => Some(name),
        _ => None,
    }
}
/// Whether a value that is not plainly a function might still be one.
fn opaque(f: &Function, v: Value) -> bool {
    let mut seen = BTreeSet::new();
    let mut open = vec![v];
    while let Some(v) = open.pop() {
        if !seen.insert(v) || f.values[v].ty != Type::Dynamic {
            continue;
        }
        match f.values[v].def {
            // The value of a join is one of those its edges bring.
            Def::Param(block, index) => {
                if block == Block(0) {
                    return true;
                }
                let ends = f.blocks.values().filter_map(|b| b.end.as_ref());
                let edges = ends.flat_map(|end| end.term.edges());
                let edges = edges.filter(|edge| edge.target == block);
                open.extend(edges.map(|edge| edge.args[index as usize]));
            }
            Def::Inst(def) => match &f.insts[def].op {
                Op::Box | Op::Literal(..) | Op::Copy | Op::Guard | Op::GuardType(_) => {
                    open.push(f.insts[def].args[0]);
                }
                Op::Object
                | Op::List
                | Op::Map
                | Op::Tuple
                | Op::Vector
                | Op::Str(_)
                | Op::Binary(_)
                | Op::Neg
                | Op::Null => {}
                _ => return true,
            },
        }
    }
    false
}

impl Awaits {
    pub fn new(program: &Program) -> Self {
        let mir = program.mir();
        let mut out = Self {
            names: BTreeMap::new(),
            loose: BTreeSet::new(),
            unknown_name: false,
            may: vec![false; mir.functions.len()],
        };
        for (name, id) in mir.classes.iter().flat_map(|c| &c.methods) {
            out.name(name).functions.insert(*id);
        }
        for f in mir.functions.values() {
            let hooks: BTreeSet<Value> = f
                .insts
                .values()
                .filter(|i| i.op == Op::Put && text(f, i.args[1]) == Some(HOOKS))
                .filter_map(|i| Some(origin(f, i.args[2])?.result))
                .collect();
            for inst in f.insts.values() {
                out.instruction(program, f, inst, &hooks);
            }
            for end in f.blocks.values().filter_map(|b| b.end.as_ref()) {
                let edges = end.term.edges();
                let passed = edges.iter().flat_map(|e| e.args.iter().copied());
                let returned = match &end.term {
                    Term::Return(v) => *v,
                    _ => None,
                };
                out.loose
                    .extend(passed.chain(returned).filter_map(|v| function(f, v)));
            }
        }
        loop {
            let mut changed = false;
            for (id, f) in mir.functions.iter() {
                if out.may[id.0 as usize] {
                    continue;
                }
                let may = f.insts.values().any(|inst| match inst.op {
                    Op::Yield => true,
                    Op::CallStatic { target } => out.one(program, target),
                    Op::Call | Op::CallDyn => out.call(program, f, inst),
                    _ => false,
                });
                // A call can leave values out, and working them out can await.
                let shorter = mir.shorter.get(&id).into_iter().flatten();
                let may = may || shorter.into_iter().any(|one| out.may[one.0 as usize]);
                if may {
                    out.may[id.0 as usize] = true;
                    changed = true;
                }
            }
            if !changed {
                return out;
            }
        }
    }

    fn name(&mut self, name: &str) -> &mut Named {
        self.names.entry(name.to_owned()).or_default()
    }

    fn instruction(
        &mut self,
        program: &Program,
        f: &Function,
        inst: &InstData,
        hooks: &BTreeSet<Value>,
    ) {
        // The value stored, and the name it is stored under.
        let stored = match &inst.op {
            Op::Put => Some((2, text(f, inst.args[1]).map(str::to_owned))),
            Op::StoreSlot { class_id, slot } => {
                let class = &program.mir().classes[*class_id as usize];
                Some((1, Some(class.fields[usize::from(*slot)].0.clone())))
            }
            _ => None,
        };
        for (i, &v) in inst.args.iter().enumerate() {
            let own = function(f, v);
            match (&inst.op, &stored) {
                (Op::Box | Op::Literal(..) | Op::Copy | Op::Guard | Op::GuardType(_), _) => {}
                (Op::Call | Op::CallDyn, _) if i == 0 => {}
                (Op::List, _) if hooks.contains(&inst.result) => {}
                (_, Some((value, Some(name)))) if i == *value => match own {
                    Some(id) => {
                        self.name(name).functions.insert(id);
                    }
                    None if name != HOOKS && opaque(f, v) => self.name(name).unknown = true,
                    None => {}
                },
                (_, Some((value, None))) if i == *value => {
                    self.loose.extend(own);
                    self.unknown_name |= own.is_some() || opaque(f, v);
                }
                _ => self.loose.extend(own),
            }
        }
    }

    /// Whether calling a known function may await. A thread function starts a
    /// task and returns at once.
    fn one(&self, program: &Program, id: FnId) -> bool {
        self.may[id.0 as usize] && !program.is_thread_function(id)
    }

    /// Whether the call `inst` makes may await.
    pub fn call(&self, program: &Program, f: &Function, inst: &InstData) -> bool {
        // An `async func` waits in a task of its own, except where `await` stands in front of its call.
        let waits = |id: &FnId| self.one(program, *id) || program.mir().starts.contains_key(id) && f.is_awaited(inst.result);
        let anything = || {
            let named = self.names.values().flat_map(|n| &n.functions);
            named.chain(&self.loose).any(waits)
        };
        match reached(program, f, inst.args[0]) {
            Reached::Nothing => false,
            Reached::One(id) => waits(&id),
            Reached::Anything => anything(),
            Reached::Name(name) => match self.names.get(&name) {
                Some(named) => {
                    named.functions.iter().any(waits)
                        || (named.unknown || self.unknown_name) && anything()
                }
                None => self.unknown_name && anything(),
            },
        }
    }
}

fn reached(program: &Program, f: &Function, callee: Value) -> Reached {
    let Some(inst) = origin(f, callee) else {
        return Reached::Anything;
    };
    let classes = &program.mir().classes;
    match &inst.op {
        Op::Function(t) | Op::Closure(t) | Op::Beside(t) => Reached::One(*t),
        Op::Core | Op::Effect(_) => Reached::Nothing,
        Op::LoadSlot { class_id, slot } => Reached::Name(
            classes[*class_id as usize].fields[usize::from(*slot)]
                .0
                .clone(),
        ),
        Op::Member(name) => {
            let mut root = origin(f, inst.args[0]);
            while let Some(InstData {
                op: Op::Member(_),
                args,
                ..
            }) = root
            {
                root = origin(f, args[0]);
            }
            if root.is_some_and(|i| i.op == Op::Core) {
                return Reached::Nothing;
            }
            let receiver = origin(f, inst.args[0]).map_or(inst.args[0], |i| i.result);
            if let Type::Class(class) = f.values[receiver].ty
                && let Some((_, t)) = classes[class as usize]
                    .methods
                    .iter()
                    .find(|(n, _)| n == name)
                && !program.mir().is_base(class)
            {
                return Reached::One(*t);
            }
            Reached::Name(name.clone())
        }
        _ => Reached::Anything,
    }
}
