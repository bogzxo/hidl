//! What a function on another thread needs of the files' values. Such a
//! machine starts each task with nothing, and running every initializer of a
//! game for a task that reads none of them would cost more than the task.
use hidl_compiler::mir::{FnId, Global, Module, Op};
use std::collections::BTreeSet;

/// The initializers that set a value `start` may read, in the order they run.
/// A method is reached with its class, as any call of a member may be one.
pub(super) fn initializers(mir: &Module, start: FnId) -> Vec<FnId> {
    let sets = |id: FnId| {
        let ops = mir.functions[id].insts.values().map(|i| &i.op);
        ops.filter_map(|op| match op {
            Op::Init(g) => Some(*g),
            _ => None,
        })
    };
    let mut open = vec![start];
    let mut seen: BTreeSet<FnId> = BTreeSet::new();
    let mut read: BTreeSet<Global> = BTreeSet::new();
    while let Some(id) = open.pop() {
        if !seen.insert(id) {
            continue;
        }
        open.extend(mir.shorter.get(&id).into_iter().flatten());
        let f = &mir.functions[id];
        for inst in f.insts.values() {
            match inst.op {
                Op::Function(to) | Op::Closure(to) | Op::Beside(to) | Op::SpawnThread(to) => {
                    open.push(to)
                }
                Op::CallStatic { target } => open.push(target),
                Op::Load(g) | Op::Store(g) if read.insert(g) => {
                    open.extend(
                        mir.initializers
                            .iter()
                            .filter(|&&i| sets(i).any(|s| s == g)),
                    );
                }
                _ => {}
            }
        }
        for class in &mir.classes {
            if class.name == f.name || class.methods.iter().any(|m| m.1 == id) {
                open.extend(class.methods.iter().map(|m| m.1));
            }
        }
    }
    let needed = mir.initializers.iter().filter(|i| seen.contains(i));
    needed.copied().collect()
}
