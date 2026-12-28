//! Which `async func` may run in the place of the call that waits for it.
//!
//! `await load()` starts a task and waits for it, and nobody but this `await` ever sees that task. If what `load` does starts
//! nothing that could go on without it, it makes no difference whether it is a task or a call like any other, and a call
//! costs a small part of that. This is found out before the optimiser runs, so that a script does everything in the same
//! order in each profile.
use super::*;

/// What a call reaches.
enum Called {
    One(FnId),
    /// A function of the library. None of them makes a task or calls the script. What a script waits for behind one of them comes
    /// from outside, and that goes to whoever has a task of its own.
    Library,
    Unknown,
}

struct Look<'a> {
    mir: &'a Module,
    /// Whether nothing that a function started is left when it is through.
    clean: BTreeMap<FnId, bool>,
}

/// Those of [`Module::starts`] whose task nobody misses.
pub(super) fn find(mir: &Module) -> BTreeSet<FnId> {
    let mut look = Look { mir, clean: BTreeMap::new() };
    let fronts = mir.starts.iter().filter(|&(&front, _)| only_starts(&mir.functions[front]));
    fronts.filter(|&(_, &runs)| look.is_clean(runs)).map(|(&front, _)| front).collect()
}

/// Whether a front does nothing but start what is behind it. That of a `once async func` keeps the task as well.
fn only_starts(front: &Function) -> bool {
    let ops = front.insts.values().map(|inst| &inst.op);
    front.blocks.len() == 1 && ops.filter(|op| !matches!(op, Op::Function(_) | Op::Closure(_))).eq([&Op::Begin])
}

/// The instruction that made a value, behind those that pass it on.
fn origin(f: &Function, mut value: Value) -> Option<&InstData> {
    loop {
        let Def::Inst(at) = f.values[value].def else { return None };
        let inst = &f.insts[at];
        match inst.op {
            Op::Box | Op::Literal(..) | Op::Copy | Op::Guard | Op::GuardType(_) => value = inst.args[0],
            _ => return Some(inst),
        }
    }
}

/// Whether a value might be a function, so that whoever gets it could call it.
fn may_be_called(f: &Function, value: Value) -> bool {
    let made = origin(f, value);
    let ty = made.map_or(f.values[value].ty, |inst| f.values[inst.result].ty);
    matches!(ty, Type::Dynamic | Type::Func(_)) || made.is_some_and(|inst| matches!(inst.op, Op::Function(_) | Op::Closure(_)))
}

/// The class of an object, if the script says which it is.
fn class_of(f: &Function, mut value: Value) -> Option<u32> {
    loop {
        if let Type::Class(class) = f.values[value].ty {
            return Some(class);
        }
        let Def::Inst(at) = f.values[value].def else { return None };
        let inst = &f.insts[at];
        match inst.op {
            Op::Box | Op::Literal(..) | Op::Copy | Op::Guard | Op::GuardType(_) => value = inst.args[0],
            _ => return None,
        }
    }
}

impl Look<'_> {
    fn is_clean(&mut self, id: FnId) -> bool {
        if let Some(&known) = self.clean.get(&id) {
            return known;
        }
        // One that comes back to itself stays a task, because those say it when they never end.
        self.clean.insert(id, false);
        let mir = self.mir;
        let f = &mir.functions[id];
        let is_clean = f.insts.values().all(|inst| match &inst.op {
            Op::Begin
            | Op::TaskAll
            | Op::TaskRace
            | Op::WaitWithin
            | Op::SpawnThread(_)
            | Op::SpawnThreadDyn
            | Op::ParMap(_)
            | Op::Effect(_)
            | Op::CallHost(_) => false,
            Op::Call | Op::CallDyn | Op::CallStatic { .. } => match self.called(f, inst) {
                Called::Library => !f.is_awaited(inst.result),
                Called::Unknown => false,
                Called::One(id) => match mir.starts.get(&id) {
                    Some(&runs) => only_starts(&mir.functions[id]) && f.is_awaited(inst.result) && self.is_clean(runs),
                    None => !mir.thread_functions.contains(&id) && self.is_clean(id),
                },
            },
            _ => true,
        });
        self.clean.insert(id, is_clean);
        is_clean
    }

    fn called(&self, f: &Function, inst: &InstData) -> Called {
        if let Op::CallStatic { target } = inst.op {
            return Called::One(target);
        }
        let found = match origin(f, inst.args[0]) {
            Some(InstData { op: Op::Function(id) | Op::Closure(id), .. }) => Some(*id),
            Some(InstData { op: Op::Member(name), args, .. }) => {
                let mut root = origin(f, args[0]);
                while let Some(InstData { op: Op::Member(_), args, .. }) = root {
                    root = origin(f, args[0]);
                }
                if root.is_some_and(|root| root.op == Op::Core) {
                    return Called::Library;
                }
                // The methods of lists and the like are of the library as well. Those that take a function call it.
                let ty = origin(f, args[0]).map_or(f.values[args[0]].ty, |inst| f.values[inst.result].ty);
                if matches!(ty, Type::List(_) | Type::Map(_) | Type::Str | Type::Buffer(_)) {
                    let takes_one = inst.args[1..].iter().any(|&arg| may_be_called(f, arg));
                    return if takes_one { Called::Unknown } else { Called::Library };
                }
                let class = class_of(f, args[0]).filter(|&class| !self.mir.is_base(class));
                let methods = class.map_or(&[][..], |class| &self.mir.classes[class as usize].methods);
                methods.iter().find(|(own, _)| own == name).map(|&(_, id)| id)
            }
            _ => None,
        };
        found.map_or(Called::Unknown, |id| Called::One(self.mir.called_with(id, inst.args.len() - 1)))
    }
}
