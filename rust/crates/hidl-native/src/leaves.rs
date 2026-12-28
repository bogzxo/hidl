//! Where compiled code ends although the function goes on.
//!
//! Waiting for time to pass puts the whole call aside, which only the
//! interpreter can do. A few more instructions have no machine code either.
//! A function compiles up to such an instruction and hands its
//! frame over there. For that it gets a body of its own, in which the
//! instruction is the last one of its block and reads everything the
//! interpreter still needs. [`END`] stands for it.
//!
//! An `await` of anything else is an instruction like others. It hands the
//! frame over only if there is something to wait for. Most often there is not:
//! `await attack()` waits within `attack`, and then has its result.
use crate::awaits::origin;
use hidl_compiler::mir::{Binary, Block, Edge, FnId, Function, Inst, InstData, Module, Op, Term, TrapKind, Type, Value};
use std::collections::{BTreeMap, BTreeSet};

/// A set of values as bits.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Set(Vec<u64>);
impl Set {
    fn new(values: usize) -> Self {
        Self(vec![0; values.div_ceil(64)])
    }
    pub fn insert(&mut self, v: Value) {
        self.0[v.0 as usize / 64] |= 1 << (v.0 % 64);
    }
    fn remove(&mut self, v: Value) {
        self.0[v.0 as usize / 64] &= !(1 << (v.0 % 64));
    }
    pub fn iter(&self) -> impl Iterator<Item = Value> {
        self.0.iter().enumerate().flat_map(|(i, &word)| {
            let mut word = word;
            std::iter::from_fn(move || {
                let bit = (word != 0).then(|| word.trailing_zeros())?;
                word &= word - 1;
                Some(Value(i as u32 * 64 + bit))
            })
        })
    }
}

/// Take a set over an instruction or a terminator, from behind it to before it.
pub(crate) fn before_end(f: &Function, block: Block, set: &mut Set) {
    let term = &f.blocks[block].end.as_ref().expect("planned").term;
    if let Term::Return(Some(v)) | Term::Branch(v, _) = term {
        set.insert(*v);
    }
    for e in term.edges() {
        e.args.iter().for_each(|&a| set.insert(a));
    }
}
pub(crate) fn before(inst: &InstData, set: &mut Set) {
    set.remove(inst.result);
    inst.args.iter().for_each(|&a| set.insert(a));
}

/// The values each block leaves to the ones behind it.
pub(crate) fn live_out(f: &Function, order: &[Block]) -> BTreeMap<Block, Set> {
    live_and(f, order, |_, _, _| {}).0
}
/// The same, and the values each block is given. `looks` adds those something
/// else reads at a place of a block.
pub(crate) fn live_and(
    f: &Function,
    order: &[Block],
    looks: impl Fn(Block, usize, &mut Set),
) -> (BTreeMap<Block, Set>, BTreeMap<Block, Set>) {
    let empty = Set::new(f.values.len());
    let mut out: BTreeMap<Block, Set> = order.iter().map(|&b| (b, empty.clone())).collect();
    let mut into = out.clone();
    loop {
        let mut changed = false;
        for &b in order.iter().rev() {
            let data = &f.blocks[b];
            let mut set = empty.clone();
            for e in data.end.as_ref().expect("planned").term.edges() {
                for (word, more) in set.0.iter_mut().zip(&into[&e.target].0) {
                    *word |= more;
                }
            }
            if out[&b] != set {
                out.insert(b, set.clone());
            }
            before_end(f, b, &mut set);
            looks(b, data.insts.len(), &mut set);
            for (at, &i) in data.insts.iter().enumerate().rev() {
                before(&f.insts[i], &mut set);
                looks(b, at, &mut set);
            }
            data.params.iter().for_each(|&p| set.remove(p));
            if into[&b] != set {
                into.insert(b, set);
                changed = true;
            }
        }
        if !changed {
            return (out, into);
        }
    }
}

/// The blocks and the instructions a `try` of the function is around. While one
/// is, the interpreter runs it all.
pub(crate) fn guarded(f: &Function) -> (BTreeSet<Block>, BTreeSet<Inst>) {
    let mut found = (BTreeSet::new(), BTreeSet::new());
    if !f.insts.values().any(|inst| inst.op == Op::TryEnter) {
        return found;
    }
    let mut seen = BTreeSet::new();
    let mut open = vec![(Block(0), 0usize)];
    while let Some((b, mut around)) = open.pop() {
        if !seen.insert((b, around)) {
            continue;
        }
        let data = &f.blocks[b];
        if around > 0 {
            found.0.insert(b);
        }
        for &i in &data.insts {
            if f.insts[i].op == Op::TryLeave {
                around = around.saturating_sub(1);
            } else if around > 0 {
                found.1.insert(i);
            }
        }
        let enters = data.insts.last().is_some_and(|&i| f.insts[i].op == Op::TryEnter);
        for (n, e) in edges(f, b).iter().enumerate() {
            open.push((e.target, around + usize::from(enters && n == 0)));
        }
    }
    found
}

/// The last instruction of a body that goes on in the interpreter. Nothing
/// compiled gets to one of its own, which is behind a [`Op::TryEnter`].
pub(crate) const END: Op = Op::TryLeave;

/// The first instruction of a block that only the interpreter runs, from `from`
/// on.
pub(crate) fn leaves(f: &Function, block: Block, from: usize) -> Option<usize> {
    let insts = &f.blocks[block].insts;
    let awaited = |i: Inst| {
        insts.iter().any(|&y| {
            let inst = &f.insts[y];
            matches!(inst.op, Op::Yield)
                && origin(f, inst.args[0]).is_some_and(|of| of.result == f.insts[i].result)
        })
    };
    let at = insts[from..].iter().position(|&i| match f.insts[i].op {
        Op::TryEnter | Op::SpawnThread(_) | Op::SpawnThreadDyn | Op::Begin | Op::Rare | Op::Throw => true,
        Op::Wait | Op::WaitWithin => awaited(i),
        _ => false,
    });
    let at = from + at?;
    // The constants in front of it as well, how long to wait most often, and the text that is thrown. In front of a `try`
    // are the cells of what it changes.
    let op = &f.insts[insts[at]].op;
    let (throws, tries) = (*op == Op::Throw, *op == Op::TryEnter);
    let constant = |i: &&Inst| match f.insts[**i].op {
        Op::Measure(..) | Op::Int(_) | Op::Box | Op::Literal(..) | Op::Copy => true,
        Op::NewCell(_) | Op::WriteCell => tries,
        Op::Str(_) | Op::Format | Op::Written | Op::Sides(_) => throws,
        // `$"no {n}"` is put together out of its parts.
        Op::Binary(Binary::Add) => throws && f.values[f.insts[**i].result].ty == Type::Str,
        _ => false,
    };
    Some(at - insts[from..at].iter().rev().take_while(constant).count())
}

/// The blocks that lead to one of `from` without passing `head`.
pub(crate) fn within(
    f: &Function,
    order: &[Block],
    head: Block,
    from: &[Block],
) -> BTreeSet<Block> {
    let mut inside = BTreeSet::from([head]);
    let mut open = from.to_vec();
    while let Some(b) = open.pop() {
        if inside.insert(b) {
            let leads = |p: &Block| edges(f, *p).iter().any(|e| e.target == b);
            open.extend(order.iter().copied().filter(leads));
        }
    }
    inside
}
pub(crate) fn edges(f: &Function, block: Block) -> &[Edge] {
    f.blocks[block].end.as_ref().expect("planned").term.edges()
}

/// Whether the body `out` of `f` gets to its end or around a loop. One that
/// hands its frame over every time has little to gain, and that costs more than
/// a call. So does a loop of which no round is ever finished.
fn worth(f: &Function, out: &Function) -> bool {
    let order = crate::plan::reverse_postorder(f);
    let place: BTreeMap<Block, usize> = order.iter().copied().zip(0..).collect();
    let back = |f: &Function, head: Block| -> Vec<Block> {
        let leads =
            |b: &Block| place[b] >= place[&head] && edges(f, *b).iter().any(|e| e.target == head);
        order.iter().copied().filter(leads).collect()
    };
    let mut seen = BTreeSet::new();
    let mut open = vec![Block(0)];
    while let Some(b) = open.pop() {
        if !seen.insert(b) {
            continue;
        }
        if matches!(
            out.blocks[b].end.as_ref().expect("planned").term,
            Term::Return(_)
        ) {
            return true;
        }
        let rounds = back(f, b);
        let broken = !rounds.is_empty() && !back(out, b).iter().any(|t| reaches(out, b, *t));
        let inside = broken.then(|| within(f, &order, b, &rounds));
        for e in edges(out, b) {
            if place[&e.target] <= place[&b] {
                return true;
            }
            if inside
                .as_ref()
                .is_none_or(|inside| inside.contains(&e.target))
            {
                open.push(e.target);
            }
        }
    }
    false
}
fn reaches(f: &Function, from: Block, to: Block) -> bool {
    let mut seen = BTreeSet::new();
    let mut open = vec![from];
    while let Some(b) = open.pop() {
        if seen.insert(b) {
            open.extend(edges(f, b).iter().map(|e| e.target));
        }
    }
    seen.contains(&to)
}

/// The bodies of the functions that compile up to such an instruction.
pub(crate) fn bodies(mir: &Module) -> BTreeMap<FnId, Function> {
    let functions = mir.functions.iter();
    functions
        .filter_map(|(id, f)| Some((id, body(f)?)))
        .collect()
}

/// `None` for a function that has no such instruction, and for one that is not
/// worth it.
fn body(f: &Function) -> Option<Function> {
    let mut out = cut(f)?;
    forget(&mut out);
    worth(f, &out).then_some(out)
}
/// The body of a function that has such an instruction, worth it or not. What
/// comes behind the instruction is still there, for the ways back to it.
pub(crate) fn cut(f: &Function) -> Option<Function> {
    let order = crate::plan::reverse_postorder(f);
    if !order.iter().any(|&b| leaves(f, b, 0).is_some()) {
        return None;
    }
    let mut out = f.clone();
    let live = live_out(f, &order);
    for &b in &order {
        let data = &f.blocks[b];
        let Some(at) = leaves(f, b, 0) else {
            continue;
        };
        let mut needs = live[&b].clone();
        before_end(f, b, &mut needs);
        for &i in data.insts[at..].iter().rev() {
            before(&f.insts[i], &mut needs);
        }
        let last = &mut out.insts[data.insts[at]];
        last.op = END;
        last.args = needs.iter().collect();
        let block = &mut out.blocks[b];
        block.insts.truncate(at + 1);
        // Nothing gets there.
        block.end.as_mut()?.term = Term::Trap(TrapKind::TypeCheck);
    }
    Some(out)
}
/// Drop the instructions nothing gets to, which some look at without their
/// place.
pub(crate) fn forget(f: &mut Function) {
    let order = crate::plan::reverse_postorder(f);
    let kept: BTreeSet<Inst> = order
        .iter()
        .flat_map(|&b| f.blocks[b].insts.iter().copied())
        .collect();
    for (i, inst) in f.insts.iter_mut() {
        if !kept.contains(&i) {
            inst.op = Op::Null;
            inst.args.clear();
        }
    }
}
