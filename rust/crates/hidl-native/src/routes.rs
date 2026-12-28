//! Which instructions on values without a type run together.
//!
//! `me.body.velocity` is four instructions, each of which looks something up and
//! puts it into a register for the next one. Nothing else reads those registers,
//! so the whole way is one [`Route`]: a call of one helper, which writes the end
//! of it only. What is done with that end belongs to the route as well: a check
//! of its type, a write to a field, a call.
//!
//! A route starts where its first instruction was. Up to its last one nothing
//! happens that a script could see, so an exit in between or a failure on the way
//! goes back to the start.
use crate::plan::{FnPlan, Kind, Ty};
use hidl_compiler::mir::{Block, Def, Function, Inst, InstData, Op, Term, Type as MirType, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The instructions of one route, by what they do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    /// Where the way starts. A call of a host function has no such value.
    pub start: Option<Value>,
    pub reads: Vec<Inst>,
    pub act: Option<Inst>,
    pub check: Option<Inst>,
    /// Whether nothing reads what it gives.
    pub idle: bool,
    /// Those in between that only pass the value on.
    pub passed: Vec<Inst>,
}
#[derive(Clone, Debug, Default)]
pub struct Paths {
    /// By the last instruction.
    pub paths: BTreeMap<Inst, Path>,
    /// The other instructions of all of them.
    pub within: BTreeSet<Inst>,
    /// Names of host functions that only the call behind them uses.
    pub named: BTreeSet<Inst>,
}

/// Whether running a dynamic instruction again changes nothing.
pub fn reads(op: &Op) -> bool {
    matches!(
        op,
        Op::Member(_)
            | Op::LoadSlot { .. }
            | Op::Load(_)
            | Op::Index
            | Op::Guard
            | Op::GuardType(_)
            | Op::CastNum
            | Op::Widen
            | Op::IsNull
            | Op::IsA(_)
            | Op::IsRecord(_)
            | Op::IsFinished(_)
            | Op::In
            | Op::Same
            | Op::Inside(_)
            | Op::MadeAs
            | Op::Not
            | Op::Neg
            | Op::Binary(_)
            | Op::VariantTagEq { .. }
            | Op::VariantPayload { .. }
    )
}

struct Finder<'a> {
    f: &'a Function,
    plan: &'a FnPlan,
    /// The only reader of a value, if it has just one.
    reader: Vec<Option<Inst>>,
    uses: Vec<u32>,
    /// Place of an instruction in its block.
    place: BTreeMap<Inst, (Block, usize)>,
}

impl Finder<'_> {
    fn any(&self, v: Value) -> bool {
        matches!(self.plan.kinds[v.0 as usize], Kind::Val(Ty::Any, _))
    }
    /// The one instruction that reads what `i` gives, if that is all there is,
    /// and those on the way there.
    fn next(&self, i: Inst) -> Option<(Inst, &InstData, Vec<Inst>)> {
        let mut passed = Vec::new();
        let mut at = i;
        loop {
            let result = self.f.insts[at].result;
            let next = self.reader[result.0 as usize];
            let next = next.filter(|_| self.uses[result.0 as usize] == 1)?;
            let inst = &self.f.insts[next];
            if self.place.get(&next)?.0 != self.place[&i].0 || inst.args[0] != result {
                return None;
            }
            if matches!(inst.op, Op::Box | Op::Literal(..) | Op::Copy) {
                passed.push(next);
                at = next;
                continue;
            }
            let dynamic = self.plan.dynamic.contains(&next);
            return dynamic.then_some((next, inst, passed));
        }
    }
    /// Whether a route may go past everything from `last` to `next`.
    fn quiet(&self, last: Inst, next: Inst, barrier: &[bool]) -> bool {
        let (from, to) = (self.place[&last].1, self.place[&next].1);
        !barrier[from + 1..to].contains(&true)
    }
    /// Whether `i` reads a field of whatever its first operand is.
    fn follows(&self, i: Inst) -> bool {
        let inst = &self.f.insts[i];
        self.plan.dynamic.contains(&i)
            && match &inst.op {
                Op::Member(_) | Op::LoadSlot { .. } => {
                    matches!(
                        self.plan.kinds[inst.args[0].0 as usize],
                        Kind::Val(Ty::Any | Ty::Class(_), false)
                    )
                }
                _ => false,
            }
    }
    /// Whether `i` looks at what its only operand is.
    fn checks(&self, i: Inst) -> bool {
        let inst = &self.f.insts[i];
        let looks = match inst.op {
            Op::GuardType(ty) => ty != MirType::Dynamic,
            Op::CastNum | Op::IsNull => true,
            _ => false,
        };
        looks && self.plan.dynamic.contains(&i) && self.any(inst.args[0])
    }
}

/// Find the routes of a function whose plan is complete otherwise. `passes`
/// says of an instruction whether a route may go past it. A debugger reads the
/// values `shown`.
pub fn find(
    f: &Function,
    plan: &FnPlan,
    order: &[Block],
    shown: &BTreeSet<Value>,
    passes: impl Fn(Inst) -> bool,
) -> Paths {
    let mut out = Paths::default();
    if plan.dynamic.is_empty() {
        return out;
    }
    let mut finder = Finder {
        f,
        plan,
        reader: vec![None; f.values.len()],
        uses: vec![0; f.values.len()],
        place: BTreeMap::new(),
    };
    for &b in order {
        let block = &f.blocks[b];
        for (at, &i) in block.insts.iter().enumerate() {
            finder.place.insert(i, (b, at));
            for v in &f.insts[i].args {
                finder.reader[v.0 as usize] = Some(i);
                finder.uses[v.0 as usize] += 1;
            }
        }
        let term = &block.end.as_ref().expect("planned").term;
        let mut used = |v: Value| finder.uses[v.0 as usize] += 1;
        if let Term::Return(Some(v)) | Term::Branch(v, _) = term {
            used(*v);
        }
        term.edges()
            .iter()
            .flat_map(|e| &e.args)
            .for_each(|&v| used(v));
    }
    shown.iter().for_each(|v| finder.uses[v.0 as usize] += 1);
    for &b in order {
        let insts = &f.blocks[b].insts;
        let barrier: Vec<bool> = insts.iter().map(|&i| !passes(i)).collect();
        for &first in insts {
            if out.within.contains(&first) || out.paths.contains_key(&first) {
                continue;
            }
            let inst = &f.insts[first];
            let mut path = Path::default();
            let mut last = first;
            let host = matches!(inst.op, Op::CallHost(_)) && plan.dynamic.contains(&first);
            if host {
                path.act = Some(first);
            } else if finder.follows(first) {
                path.start = Some(inst.args[0]);
                path.reads.push(first);
            } else if finder.checks(first) {
                path.start = Some(inst.args[0]);
                path.check = Some(first);
            } else if matches!(inst.op, Op::Index)
                && plan.dynamic.contains(&first)
                && indexed(plan, inst)
            {
                path.start = Some(inst.args[0]);
                path.act = Some(first);
            } else {
                continue;
            }
            while path.check.is_none()
                && let Some((next, inst, passed)) = finder.next(last)
            {
                // Behind a call only what follows at once: whatever is in
                // between must see what the call did.
                let ready = match path.act.map(|i| reads(&f.insts[i].op)) {
                    Some(false) => finder.place[&next].1 == finder.place[&last].1 + 1,
                    _ => finder.quiet(last, next, &barrier),
                };
                if !ready {
                    break;
                }
                if path.act.is_none() && finder.follows(next) {
                    path.reads.push(next);
                } else if finder.checks(next) {
                    path.check = Some(next);
                } else if path.act.is_none() && acts(plan, inst) {
                    path.act = Some(next);
                } else {
                    break;
                }
                last = next;
                path.passed.extend(passed);
            }
            let all = path.reads.iter().chain(&path.passed);
            let all = all.chain(&path.act).chain(&path.check);
            out.within.extend(all.copied().filter(|&i| i != last));
            path.idle = finder.uses[f.insts[last].result.0 as usize] == 0;
            out.paths.insert(last, path);
        }
    }
    // Compiled code asks for the closure of an effect only when something other
    // than the call of it needs one.
    for (i, inst) in f.insts.iter() {
        if matches!(inst.op, Op::Effect(_))
            && plan.dynamic.contains(&i)
            && finder.uses[inst.result.0 as usize] == 0
        {
            out.named.insert(i);
        }
    }
    out
}

/// `map[text]`, with a text the script spells out or one without a type, and
/// `list[number]`.
fn indexed(plan: &FnPlan, inst: &InstData) -> bool {
    let kind = |i: usize| &plan.kinds[inst.args[i].0 as usize];
    matches!(kind(0), Kind::Val(Ty::Any, _))
        && matches!(kind(1), Kind::Text(_) | Kind::Val(Ty::Any, _) | Kind::Val(Ty::Int, false))
}
fn acts(plan: &FnPlan, inst: &InstData) -> bool {
    match inst.op {
        Op::Call | Op::CallDyn => true,
        Op::Put => matches!(plan.kinds[inst.args[1].0 as usize], Kind::Text(_)),
        Op::Index => indexed(plan, inst),
        _ => false,
    }
}

/// Whether a value is only there on the way of a route.
pub fn passing(paths: &Paths, f: &Function, v: Value) -> bool {
    matches!(f.values[v].def, Def::Inst(i) if paths.within.contains(&i))
}
