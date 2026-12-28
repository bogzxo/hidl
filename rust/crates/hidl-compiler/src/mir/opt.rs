//! MIR optimisation pipeline and pass profiles (WP-6.2, WP-6.3, WP-6.4).
//!
//! Every pass preserves source spans (I7), instruction effects, and SSA
//! invariants verified by `mir::verify`.

pub(super) mod joins;
mod lists;

use super::*;
use crate::bytecode::Profile;
use crate::shapes::Shape;
use std::collections::{BTreeMap, BTreeSet};

/// Passes in pipeline order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    LiteralFold,
    TypeAndConstInference,
    Joins,
    ShapeLowering,
    Guards,
    Inlining,
    Specialisation,
    EscapeAndScalarReplacement,
    CheckElimination,
    BoundsCheckElimination,
    DirectHostCalls,
    ConstantHoisting,
    DeadCode,
}

/// Per-pass execution record returned by [`optimize`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassReport {
    pub pass: Pass,
    pub changed: bool,
}

/// Read-only module context passed to each optimisation pass.
pub struct ModuleCtx<'a> {
    pub profile: Profile,
    pub shapes: &'a [Shape],
    pub host_index: BTreeMap<String, HostFnId>,
    /// Per-function return summary populated by inference passes.
    pub fn_summaries: BTreeMap<FnId, ConstVal>,
    /// The first values of the files, if the program can be replaced while it runs. A replacement leaves out what has
    /// its value already, so each declaration has to stay where it was written, and none may use what another one
    /// worked out.
    pub unmoved: BTreeSet<FnId>,
}

impl<'a> ModuleCtx<'a> {
    pub fn new(profile: Profile, shapes: &'a [Shape], host_functions: &[String]) -> Self {
        let host_index = host_functions
            .iter()
            .enumerate()
            .map(|(i, name)| (name.clone(), i as HostFnId))
            .collect();
        Self {
            profile,
            shapes,
            host_index,
            fn_summaries: BTreeMap::new(),
            unmoved: BTreeSet::new(),
        }
    }

    fn field_offset(&self, shape: ShapeId, name: &str) -> Option<u32> {
        let s = self.shapes.get(shape as usize)?;
        s.offset(name).and_then(|o| u32::try_from(o).ok())
    }
}

/// Return the canonical pass list for `profile`.
pub fn pipeline(profile: Profile) -> &'static [Pass] {
    match profile {
        // Nothing that moves or removes what the script does, or that relies on
        // a variable keeping its value. The three in the middle write down what
        // the compiler knows about one instruction, which compiled code needs.
        Profile::Debug => &[
            Pass::LiteralFold,
            Pass::ShapeLowering,
            Pass::Guards,
            Pass::DirectHostCalls,
            Pass::DeadCode,
        ],
        Profile::Dev | Profile::Release => &[
            Pass::LiteralFold,
            Pass::TypeAndConstInference,
            Pass::Joins,
            Pass::ShapeLowering,
            Pass::Guards,
            Pass::Inlining,
            Pass::TypeAndConstInference,
            Pass::Specialisation,
            Pass::EscapeAndScalarReplacement,
            Pass::CheckElimination,
            Pass::Joins,
            Pass::BoundsCheckElimination,
            Pass::DirectHostCalls,
            Pass::ConstantHoisting,
            Pass::DeadCode,
        ],
    }
}

/// Run the optimisation pipeline for `profile` on `module`.
pub fn optimize(module: &mut Module, profile: Profile) -> Vec<PassReport> {
    optimize_with_shapes(module, profile, &[])
}

/// Run the optimisation pipeline with resolved shape metadata for offset lowering.
pub fn optimize_with_shapes(
    module: &mut Module,
    profile: Profile,
    shapes: &[Shape],
) -> Vec<PassReport> {
    let mut ctx = ModuleCtx::new(profile, shapes, &module.host_functions);
    if profile != Profile::Release {
        ctx.unmoved.extend(&module.initializers);
    }
    let mut reports = Vec::new();
    for &pass in pipeline(profile) {
        let changed = crate::phases::timed(&format!("{pass:?}"), || match pass {
            Pass::LiteralFold => run_per_fn(module, &ctx, literal_fold),
            Pass::TypeAndConstInference => type_and_const_inference(module, &mut ctx),
            Pass::Joins => rearrange(module, &ctx, joins::simplify_joins),
            Pass::ShapeLowering => run_per_fn(module, &ctx, shape_lowering),
            Pass::Guards => run_per_fn(module, &ctx, lower_guards),
            Pass::Inlining => inline_small_functions(module, &ctx),
            Pass::Specialisation => specialise_hot_functions(module, &ctx),
            Pass::EscapeAndScalarReplacement => rearrange(module, &ctx, |f| scalar_replace(f, &ctx)),
            Pass::CheckElimination => rearrange(module, &ctx, |f| check_elimination(f, &ctx)),
            Pass::BoundsCheckElimination => {
                let facts = lists::Facts::new(module);
                rearrange(module, &ctx, |f| {
                    let copies = facts
                        .as_ref()
                        .is_some_and(|facts| lists::drop_copies(facts, f));
                    bounds_check_elimination(f, facts.as_ref()) | copies
                })
            }
            Pass::DirectHostCalls => direct_host_calls(module, &mut ctx),
            Pass::ConstantHoisting => {
                let facts = lists::Facts::new(module);
                let hoist = |id, f: &mut Function| {
                    !ctx.unmoved.contains(&id)
                        && hoist_constants(f, |el| facts.as_ref().is_some_and(|facts| facts.keeps_lengths(id, el)))
                };
                each_function(module, hoist).contains(&true)
            }
            Pass::DeadCode => {
                let full = profile != Profile::Debug;
                rearrange(module, &ctx, |f| dead_code(f, full))
            }
        });
        reports.push(PassReport { pass, changed });
    }
    reports
}

/// [`run_per_fn`] for a pass that moves instructions, takes them out or has one use what another worked out.
fn rearrange(module: &mut Module, ctx: &ModuleCtx<'_>, pass: impl Fn(&mut Function) -> bool + Sync) -> bool {
    each_function(module, |id, f| !ctx.unmoved.contains(&id) && pass(f)).contains(&true)
}

/// Runs a pass that leaves every instruction in its place.
fn run_per_fn(
    module: &mut Module,
    ctx: &ModuleCtx<'_>,
    pass: impl Fn(&mut Function, &ModuleCtx<'_>) -> bool + Sync,
) -> bool {
    each_function(module, |_, f| pass(f, ctx)).contains(&true)
}

/// Runs `work` on every function and gives what it made, in the order of the functions.
fn each_function<R: Send>(module: &mut Module, work: impl Fn(FnId, &mut Function) -> R + Sync) -> Vec<R> {
    let functions = module.functions.values_mut().into_slice();
    crate::many::in_each(functions, |at, f| work(FnId(at as u32), f))
}

/// Constant lattice element used by literal folding and sparse conditional propagation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstVal {
    Top,
    Int(i64),
    Bool(bool),
    F32(u32),
    F64(u64),
    Str(String),
    Null,
    Bottom,
}

impl ConstVal {
    fn from_op(op: &Op) -> Option<Self> {
        Some(match op {
            Op::Int(n) => Self::Int(*n),
            Op::Bool(b) => Self::Bool(*b),
            Op::F32(b) => Self::F32(*b),
            Op::F64(b) => Self::F64(*b),
            Op::Str(s) => Self::Str(s.clone()),
            Op::Null => Self::Null,
            _ => return None,
        })
    }

    fn to_op(&self) -> Option<(Op, Type)> {
        Some(match self {
            Self::Int(n) => (Op::Int(*n), Type::Int),
            Self::Bool(b) => (Op::Bool(*b), Type::Bool),
            Self::F32(b) => (Op::F32(*b), Type::F32),
            Self::F64(b) => (Op::F64(*b), Type::F64),
            Self::Str(s) => (Op::Str(s.clone()), Type::Str),
            Self::Null => (Op::Null, Type::Null),
            Self::Top | Self::Bottom => return None,
        })
    }

    fn meet(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Top, x) | (x, Self::Top) => x.clone(),
            (a, b) if a == b => a.clone(),
            _ => Self::Bottom,
        }
    }
}

fn eval_unary(op: &Op, arg: &ConstVal) -> Option<ConstVal> {
    match (op, arg) {
        (Op::Not, ConstVal::Bool(b)) => Some(ConstVal::Bool(!b)),
        (Op::Neg, ConstVal::Int(n)) => Some(ConstVal::Int(n.wrapping_neg())),
        (Op::Neg, ConstVal::F64(bits)) => Some(ConstVal::F64((-f64::from_bits(*bits)).to_bits())),
        (Op::Neg, ConstVal::F32(bits)) => Some(ConstVal::F32((-f32::from_bits(*bits)).to_bits())),
        (Op::IsNull, ConstVal::Null) => Some(ConstVal::Bool(true)),
        (Op::IsNull, ConstVal::Int(_) | ConstVal::Bool(_) | ConstVal::F32(_) | ConstVal::F64(_) | ConstVal::Str(_)) => {
            Some(ConstVal::Bool(false))
        }
        (Op::Widen, ConstVal::Int(n)) => Some(ConstVal::F64((*n as f64).to_bits())),
        (Op::Widen, ConstVal::F32(b)) => Some(ConstVal::F64((f32::from_bits(*b) as f64).to_bits())),
        _ => None,
    }
}

/// Bits of `v`, with every NaN folded to the positive quiet NaN the VM
/// produces, so folding gives the same bits on x86 (which makes a negative
/// NaN from `0.0 / 0.0`) as on ARM.
fn canonical_nan(v: f64) -> u64 {
    if v.is_nan() { 0x7ff8_0000_0000_0000 } else { v.to_bits() }
}

/// Canonical positive quiet NaN for `f32`, matching the VM's `0x7fc0_0000`.
fn canonical_nan_f32(v: f32) -> u32 {
    if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() }
}

fn eval_binary(bin: Binary, lhs: &ConstVal, rhs: &ConstVal) -> Option<ConstVal> {
    match (lhs, rhs) {
        (ConstVal::Int(l), ConstVal::Int(r)) => match bin {
            Binary::Add | Binary::Sub | Binary::Mul => {
                bin.integer(*l, *r).ok().map(ConstVal::Int)
            }
            Binary::Div | Binary::Rem => {
                if *r == 0 {
                    None // preserve I8 trap V001
                } else {
                    bin.integer(*l, *r).ok().map(ConstVal::Int)
                }
            }
            Binary::Eq => Some(ConstVal::Bool(l == r)),
            Binary::Ne => Some(ConstVal::Bool(l != r)),
            Binary::Lt => Some(ConstVal::Bool(l < r)),
            Binary::Le => Some(ConstVal::Bool(l <= r)),
            Binary::Gt => Some(ConstVal::Bool(l > r)),
            Binary::Ge => Some(ConstVal::Bool(l >= r)),
        },
        (ConstVal::Bool(l), ConstVal::Bool(r)) => match bin {
            Binary::Eq => Some(ConstVal::Bool(l == r)),
            Binary::Ne => Some(ConstVal::Bool(l != r)),
            _ => None,
        },
        (ConstVal::F32(lb), ConstVal::F32(rb)) => {
            let (l, r) = (f32::from_bits(*lb), f32::from_bits(*rb));
            match bin {
                Binary::Add => Some(ConstVal::F32(canonical_nan_f32(l + r))),
                Binary::Sub => Some(ConstVal::F32(canonical_nan_f32(l - r))),
                Binary::Mul => Some(ConstVal::F32(canonical_nan_f32(l * r))),
                Binary::Div => Some(ConstVal::F32(canonical_nan_f32(l / r))),
                Binary::Rem => Some(ConstVal::F32(canonical_nan_f32(l % r))),
                Binary::Eq => Some(ConstVal::Bool(l == r)),
                Binary::Ne => Some(ConstVal::Bool(l != r)),
                Binary::Lt => Some(ConstVal::Bool(l < r)),
                Binary::Le => Some(ConstVal::Bool(l <= r)),
                Binary::Gt => Some(ConstVal::Bool(l > r)),
                Binary::Ge => Some(ConstVal::Bool(l >= r)),
            }
        }
        (ConstVal::F64(lb), ConstVal::F64(rb)) => {
            let (l, r) = (f64::from_bits(*lb), f64::from_bits(*rb));
            match bin {
                Binary::Add => Some(ConstVal::F64(canonical_nan(l + r))),
                Binary::Sub => Some(ConstVal::F64(canonical_nan(l - r))),
                Binary::Mul => Some(ConstVal::F64(canonical_nan(l * r))),
                Binary::Div => Some(ConstVal::F64(canonical_nan(l / r))),
                Binary::Rem => Some(ConstVal::F64(canonical_nan(l % r))),
                Binary::Eq => Some(ConstVal::Bool(l == r)),
                Binary::Ne => Some(ConstVal::Bool(l != r)),
                Binary::Lt => Some(ConstVal::Bool(l < r)),
                Binary::Le => Some(ConstVal::Bool(l <= r)),
                Binary::Gt => Some(ConstVal::Bool(l > r)),
                Binary::Ge => Some(ConstVal::Bool(l >= r)),
            }
        }
        (ConstVal::Str(l), ConstVal::Str(r)) => match bin {
            Binary::Add => Some(ConstVal::Str(format!("{l}{r}"))),
            Binary::Eq => Some(ConstVal::Bool(l == r)),
            Binary::Ne => Some(ConstVal::Bool(l != r)),
            _ => None,
        },
        (ConstVal::Null, ConstVal::Null) => match bin {
            Binary::Eq => Some(ConstVal::Bool(true)),
            Binary::Ne => Some(ConstVal::Bool(false)),
            _ => None,
        },
        _ => None,
    }
}

fn replace_inst(f: &mut Function, id: Inst, op: Op, args: Args) {
    let ty = f.values[f.insts[id].result].ty;
    let effects = op.effects(ty, args.iter().map(|&v| f.values[v].ty));
    let inst = &mut f.insts[id];
    inst.op = op;
    inst.args = args;
    inst.effects = effects;
}

/// Pass 1: Constant-fold pure operations whose operands are literal constants.
/// Safe in Debug mode because every line retains its instruction span.
fn literal_fold(f: &mut Function, _ctx: &ModuleCtx<'_>) -> bool {
    let mut consts = BTreeMap::<Value, ConstVal>::new();
    let mut changed = false;
    let block_ids: Vec<Block> = f.blocks.keys().collect();
    for b in block_ids {
        let inst_ids = f.blocks[b].insts.clone();
        for id in inst_ids {
            let op = f.insts[id].op.clone();
            let args = f.insts[id].args.clone();
            let res = f.insts[id].result;
            let ty = f.values[res].ty;
            if let Some(c) = ConstVal::from_op(&op) {
                consts.insert(res, c);
                continue;
            }
            let folded = match &op {
                Op::Binary(bin) if args.len() == 2 => {
                    match (consts.get(&args[0]), consts.get(&args[1])) {
                        (Some(l), Some(r)) => eval_binary(*bin, l, r),
                        _ => None,
                    }
                }
                _ if args.len() == 1 => consts.get(&args[0]).and_then(|a| eval_unary(&op, a)),
                _ => None,
            };
            if let Some(val) = folded
                && let Some((new_op, new_ty)) = val.to_op()
                && new_ty == ty
            {
                replace_inst(f, id, new_op, Args::new());
                consts.insert(res, val);
                changed = true;
            }
        }
    }
    changed
}

/// Pass 2: Sparse conditional constant propagation (SCCP) + flow narrowing.
/// Branches on known constants become direct jumps; return summaries propagate
/// into `ctx.fn_summaries`.
fn type_and_const_inference(module: &mut Module, ctx: &mut ModuleCtx<'_>) -> bool {
    let mut changed = false;
    let kept = &ctx.unmoved;
    let inferred = each_function(module, |id, f| if kept.contains(&id) { (false, ConstVal::Bottom) } else { infer(f) });
    for (at, (moved, summary)) in (0..).zip(inferred) {
        changed |= moved;
        ctx.fn_summaries.insert(FnId(at), summary);
    }
    changed
}

/// Writes down what is constant in a function. Says whether something changed, and what it gives back.
fn infer(f: &mut Function) -> (bool, ConstVal) {
    let mut changed = false;
    let mut lattice = vec![ConstVal::Top; f.values.len()];
    for &p in &f.blocks[Block(0)].params {
        lattice[p.0 as usize] = ConstVal::Bottom;
    }
    let mut reachable = vec![false; f.blocks.len()];
    reachable[0] = true;
    // Sweep every reachable block until nothing changes. A value may be
    // read in any block it dominates, not only in a direct successor, so a
    // successor worklist can leave a stale constant behind (a loop header
    // value lowered to Bottom on a later visit while a block two edges
    // away keeps the first-iteration constant). The lattice only moves
    // down (Top, constant, Bottom) and reachability only grows, so each
    // round lowers a value or reaches a block: the round count is bounded.
    let rounds = f
        .values
        .len()
        .saturating_mul(2)
        .saturating_add(f.blocks.len())
        .saturating_add(2);
    let mut converged = false;
    for _ in 0..rounds {
        let mut changed_any = false;
        for (b, data) in f.blocks.iter() {
            if !reachable[b.0 as usize] {
                continue;
            }
            if sccp_block(f, data, &mut lattice, &mut reachable) {
                changed_any = true;
            }
        }
        if !changed_any {
            converged = true;
            break;
        }
    }
    if !converged {
        // Never materialize from a lattice that has not reached its fixpoint.
        return (false, ConstVal::Bottom);
    }

    // Materialize constant instructions and fold constant branches.
    let mut ret_summary = ConstVal::Top;
    for b in f.blocks.keys().collect::<Vec<_>>() {
        if !reachable[b.0 as usize] {
            continue;
        }
        for id in f.blocks[b].insts.clone() {
            let inst = &f.insts[id];
            let res = inst.result;
            if ConstVal::from_op(&inst.op).is_none()
                && !inst.effects.contains(Effects::WRITE)
                && !inst.effects.contains(Effects::CALL)
                && let Some((op, ty)) = lattice[res.0 as usize].to_op()
                && ty == f.values[res].ty
            {
                replace_inst(f, id, op, Args::new());
                changed = true;
            }
        }
        let fold_edge = if let Some(end) = &f.blocks[b].end {
            match &end.term {
                Term::Branch(cond, pair) => match lattice[cond.0 as usize] {
                    ConstVal::Bool(true) => Some(pair[0].clone()),
                    ConstVal::Bool(false) => Some(pair[1].clone()),
                    _ => None,
                },
                Term::Return(Some(v)) => {
                    ret_summary = ret_summary.meet(&lattice[v.0 as usize]);
                    None
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(edge) = fold_edge
            && let Some(end) = &mut f.blocks[b].end
        {
            end.term = Term::Jump(edge);
            end.effects = end.term.effects();
            changed = true;
        }
    }
    (changed, ret_summary)
}

/// One SCCP visit of a reachable block. Returns whether any lattice cell or
/// reachability bit moved.
fn sccp_block(
    f: &Function,
    data: &BlockData,
    lattice: &mut [ConstVal],
    reachable: &mut [bool],
) -> bool {
    let mut changed = false;
    {
        {
            for &id in &data.insts {
                let inst = &f.insts[id];
                let out_idx = inst.result.0 as usize;
                let next = if let Some(c) = ConstVal::from_op(&inst.op) {
                    c
                } else if let Op::Binary(bin) = inst.op
                    && inst.args.len() == 2
                {
                    let l = &lattice[inst.args[0].0 as usize];
                    let r = &lattice[inst.args[1].0 as usize];
                    if matches!(l, ConstVal::Bottom) || matches!(r, ConstVal::Bottom) {
                        ConstVal::Bottom
                    } else if matches!(l, ConstVal::Top) || matches!(r, ConstVal::Top) {
                        ConstVal::Top
                    } else {
                        eval_binary(bin, l, r).unwrap_or(ConstVal::Bottom)
                    }
                } else if inst.args.len() == 1 {
                    let a = &lattice[inst.args[0].0 as usize];
                    if matches!(a, ConstVal::Bottom) {
                        ConstVal::Bottom
                    } else if matches!(a, ConstVal::Top) {
                        ConstVal::Top
                    } else {
                        eval_unary(&inst.op, a).unwrap_or(ConstVal::Bottom)
                    }
                } else {
                    ConstVal::Bottom
                };
                let merged = lattice[out_idx].meet(&next);
                if merged != lattice[out_idx] {
                    lattice[out_idx] = merged;
                    changed = true;
                }
            }
            let Some(end) = &data.end else {
                return changed;
            };
            let edges_to_visit: &[Edge] = match &end.term {
                Term::Jump(e) => std::slice::from_ref(e),
                Term::Branch(cond, pair) => match lattice[cond.0 as usize] {
                    ConstVal::Bool(true) => std::slice::from_ref(&pair[0]),
                    ConstVal::Bool(false) => std::slice::from_ref(&pair[1]),
                    _ => pair.as_slice(),
                },
                _ => &[],
            };
            for e in edges_to_visit {
                let target_idx = e.target.0 as usize;
                if !reachable[target_idx] {
                    reachable[target_idx] = true;
                    changed = true;
                }
                for (&arg, &param) in e.args.iter().zip(&f.blocks[e.target].params) {
                    let merged = lattice[param.0 as usize].meet(&lattice[arg.0 as usize]);
                    if merged != lattice[param.0 as usize] {
                        lattice[param.0 as usize] = merged;
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

/// Pass 3: Lower `Op::GetFieldDyn` / `Op::Member` on a known shape to `Op::LoadField`.
fn shape_lowering(f: &mut Function, ctx: &ModuleCtx<'_>) -> bool {
    // Track boxed record values back to their concrete shape id.
    let mut boxed_shape = BTreeMap::<Value, (ShapeId, Value)>::new();
    let mut changed = false;
    for b in f.blocks.keys().collect::<Vec<_>>() {
        for id in f.blocks[b].insts.clone() {
            let op = f.insts[id].op.clone();
            let args = f.insts[id].args.clone();
            let res = f.insts[id].result;
            match op {
                Op::Box if args.len() == 1 => {
                    if let Type::Record(shape) = f.values[args[0]].ty {
                        boxed_shape.insert(res, (shape, args[0]));
                    }
                }
                Op::GetFieldDyn { ref name, .. } | Op::Member(ref name) if args.len() == 1 => {
                    let target = boxed_shape.get(&args[0]).copied().or_else(|| {
                        if let Type::Record(shape) = f.values[args[0]].ty {
                            Some((shape, args[0]))
                        } else {
                            None
                        }
                    });
                    if let Some((shape, unboxed)) = target
                        && let Some(offset) = ctx.field_offset(shape, name)
                    {
                        let new_op = Op::LoadField { shape, offset };
                        let mut new_args = Args::new();
                        new_args.push(unboxed);
                        replace_inst(f, id, new_op, new_args);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
    }
    changed
}

/// Pass 4: Normalize boundary `Op::Guard` on dynamic values into explicit
/// `Op::GuardType(ty)` instructions (I9).
fn lower_guards(f: &mut Function, _ctx: &ModuleCtx<'_>) -> bool {
    let mut changed = false;
    for b in f.blocks.keys().collect::<Vec<_>>() {
        for id in f.blocks[b].insts.clone() {
            let res = f.insts[id].result;
            let ty = f.values[res].ty;
            if f.insts[id].op == Op::Guard && ty.public() && ty != Type::Dynamic {
                let args = f.insts[id].args.clone();
                replace_inst(f, id, Op::GuardType(ty), args);
                changed = true;
            }
        }
    }
    changed
}

/// Pass 5: Bottom-up inlining for small single-block leaf functions.
/// Clones the callee's instructions into the caller block with fresh Value/Inst IDs
/// and preserves valid caller spans (I7).
fn inline_small_functions(module: &mut Module, ctx: &ModuleCtx<'_>) -> bool {
    const MAX_INLINE_INSTS: usize = 12;

    // Dev and Debug keep every call: a hot reload (D8/I11) replaces the
    // callee's code, and an inlined copy in the caller would keep running
    // the old body after Fix & Resume.
    if ctx.profile != Profile::Release {
        return false;
    }
    let mut candidates = BTreeMap::<FnId, Function>::new();
    for (fid, f) in module.functions.iter() {
        if f.parent.is_some()
            || !f.captures.is_empty()
            || f.blocks.len() != 1
            || f.insts.is_empty()
            || f.insts.len() > MAX_INLINE_INSTS
            || module.initializers.contains(&fid)
            || module.thread_functions.contains(&fid)
        {
            continue;
        }
        let has_disallowed = f.insts.values().any(|i| {
            matches!(
                i.op,
                Op::Call
                    | Op::CallDyn
                    | Op::Yield
                    | Op::SpawnThread(_)
                    | Op::SpawnThreadDyn
                    | Op::Begin
                    | Op::ParMap(_)
                    | Op::WaitWithin
                    | Op::NewCell(_)
                    | Op::Init(_)
                    | Op::TryEnter
                    | Op::TryLeave
                    | Op::Throw
            )
        });
        if !has_disallowed {
            candidates.insert(fid, f.clone());
        }
    }
    if candidates.is_empty() {
        return false;
    }

    let mut changed = false;
    let fn_ids: Vec<FnId> = module.functions.keys().collect();
    for caller_id in fn_ids {
        let mut fn_vals = BTreeMap::<Value, FnId>::new();
        for inst in module.functions[caller_id].insts.values() {
            if let Op::Function(t) = inst.op {
                fn_vals.insert(inst.result, t);
            }
        }
        let blocks: Vec<Block> = module.functions[caller_id].blocks.keys().collect();
        for b in blocks {
            let inst_ids = module.functions[caller_id].blocks[b].insts.clone();
            let mut new_list = Vec::with_capacity(inst_ids.len());
            let mut block_changed = false;
            for id in inst_ids {
                let caller = &mut module.functions[caller_id];
                let inst = caller.insts[id].clone();
                if inst.op == Op::Call
                    && let Some(&callee_id) = inst.args.first().and_then(|v| fn_vals.get(v))
                    && callee_id != caller_id
                    && let Some(callee) = candidates.get(&callee_id)
                    && callee.insts.len() <= MAX_INLINE_INSTS
                    && let Some(Terminator {
                        term: Term::Return(Some(ret_val)),
                        ..
                    }) = &callee.blocks[Block(0)].end
                    && let Def::Inst(ret_inst_def) = callee.values[*ret_val].def
                    && callee.blocks[Block(0)].insts.contains(&ret_inst_def)
                {
                    // A call guards each argument against its parameter type
                    // (I9). Inline only where that guard is already implied.
                    let params = &callee.blocks[Block(0)].params;
                    let typed = params.len() + 1 == inst.args.len()
                        && params
                            .iter()
                            .zip(&inst.args[1..])
                            .all(|(&p, &a)| callee.values[p].ty == caller.values[a].ty);
                    let callee_inside_caller = callee.source == caller.source
                        && callee.span.start >= caller.span.start
                        && callee.span.end <= caller.span.end;
                    let callee_can_trap = callee
                        .insts
                        .values()
                        .any(|i| i.effects.contains(Effects::TRAP));
                    if typed
                        && caller.source == callee.source
                        && (callee_inside_caller || !callee_can_trap)
                        && caller.values[inst.result].ty == callee.values[*ret_val].ty
                    {
                        let call_span = inst.span;
                        let mut val_map: BTreeMap<Value, Value> = params
                            .iter()
                            .copied()
                            .zip(inst.args.iter().skip(1).copied())
                            .collect();
                        let mut ok = true;
                        for &c_inst_id in &callee.blocks[Block(0)].insts {
                            let c_inst = &callee.insts[c_inst_id];
                            if !c_inst.args.iter().all(|v| val_map.contains_key(v)) {
                                ok = false;
                                break;
                            }
                            if c_inst_id != ret_inst_def {
                                // Pre-check before mutating caller.
                                val_map.insert(c_inst.result, inst.result);
                            }
                        }
                        if ok {
                            val_map.clear();
                            for (&p, &a) in params.iter().zip(inst.args.iter().skip(1)) {
                                val_map.insert(p, a);
                            }
                            for &c_inst_id in &callee.blocks[Block(0)].insts {
                                let c_inst = &callee.insts[c_inst_id];
                                let mapped_args: Args =
                                    c_inst.args.iter().map(|v| val_map[v]).collect();
                                let inlined_span = if callee_inside_caller {
                                    c_inst.span
                                } else {
                                    call_span
                                };
                                if c_inst_id == ret_inst_def {
                                    replace_inst(caller, id, c_inst.op.clone(), mapped_args);
                                    caller.insts[id].span = inlined_span;
                                    val_map.insert(c_inst.result, inst.result);
                                    new_list.push(id);
                                } else {
                                    let new_inst_id = caller.insts.next_key();
                                    let new_val_ty = callee.values[c_inst.result].ty;
                                    let new_val_id = caller.values.push(ValueData {
                                        ty: new_val_ty,
                                        def: Def::Inst(new_inst_id),
                                    });
                                    let effects = c_inst.op.effects(
                                        new_val_ty,
                                        mapped_args.iter().map(|&v| caller.values[v].ty),
                                    );
                                    let pushed = caller.insts.push(InstData {
                                        op: c_inst.op.clone(),
                                        args: mapped_args,
                                        result: new_val_id,
                                        effects,
                                        span: inlined_span,
                                    });
                                    debug_assert_eq!(pushed, new_inst_id);
                                    val_map.insert(c_inst.result, new_val_id);
                                    new_list.push(new_inst_id);
                                }
                            }
                            block_changed = true;
                            changed = true;
                            continue;
                        }
                    }
                }
                new_list.push(id);
            }
            if block_changed {
                module.functions[caller_id].blocks[b].insts = new_list;
            }
        }
    }
    changed
}

/// Pass 6: Whole-program type-flow & call-site specialisation.
/// Clones hot functions called with uniform concrete argument types (up to 4
/// specialisations per callee) and rewrites matching call sites to `Op::CallStatic`.
fn specialise_hot_functions(module: &mut Module, ctx: &ModuleCtx<'_>) -> bool {
    const MAX_SPECS_PER_FN: usize = 4;

    if ctx.profile != Profile::Release {
        return false;
    }

    // Gather concrete argument type tuples for direct `Op::Call` sites to
    // top-level, capture-free functions that have at least one `Dynamic` parameter.
    let mut site_groups: BTreeMap<(FnId, Vec<u64>), (Vec<Type>, Vec<(FnId, Block, Inst)>)> =
        BTreeMap::new();
    let fn_ids: Vec<FnId> = module.functions.keys().collect();
    for &caller_id in &fn_ids {
        let caller = &module.functions[caller_id];
        let mut fn_vals: BTreeMap<Value, FnId> = BTreeMap::new();
        let mut unboxed: BTreeMap<Value, Value> = BTreeMap::new();
        for inst in caller.insts.values() {
            match inst.op {
                Op::Function(target) => {
                    fn_vals.insert(inst.result, target);
                }
                Op::Box if inst.args.len() == 1 => {
                    let inner = inst.args[0];
                    if caller.values[inner].ty != Type::Dynamic {
                        unboxed.insert(inst.result, inner);
                    }
                }
                _ => {}
            }
        }
        for (b, data) in caller.blocks.iter() {
            for &id in &data.insts {
                let inst = &caller.insts[id];
                if inst.op != Op::Call || inst.args.is_empty() {
                    continue;
                }
                let Some(&callee_id) = fn_vals.get(&inst.args[0]) else {
                    continue;
                };
                if callee_id == caller_id || module.initializers.contains(&callee_id) {
                    continue;
                }
                let callee = &module.functions[callee_id];
                if callee.parent.is_some()
                    || !callee.captures.is_empty()
                    || module.thread_functions.contains(&callee_id)
                    || callee.params.len() + 1 != inst.args.len()
                    || !callee.params.contains(&Type::Dynamic)
                    // A cell, and every closure over it, belongs to one function.
                    || callee
                        .insts
                        .values()
                        .any(|i| matches!(i.op, Op::NewCell(_) | Op::Closure(_) | Op::Beside(_)))
                {
                    continue;
                }
                let mut spec_params = Vec::with_capacity(callee.params.len());
                let mut improved = false;
                for (p_ty, &arg) in callee.params.iter().zip(&inst.args[1..]) {
                    if *p_ty == Type::Dynamic
                        && let Some(&inner) = unboxed.get(&arg)
                    {
                        let inner_ty = caller.values[inner].ty;
                        if inner_ty.public() && inner_ty != Type::Dynamic {
                            spec_params.push(inner_ty);
                            improved = true;
                            continue;
                        }
                    }
                    spec_params.push(*p_ty);
                }
                if !improved {
                    continue;
                }
                let key_tags: Vec<u64> = spec_params.iter().map(|&t| type_tag(t)).collect();
                site_groups
                    .entry((callee_id, key_tags))
                    .or_insert_with(|| (spec_params, Vec::new()))
                    .1
                    .push((caller_id, b, id));
            }
        }
    }

    if site_groups.is_empty() {
        return false;
    }

    let mut specs_per_fn: BTreeMap<FnId, usize> = BTreeMap::new();
    let mut changed = false;

    for ((callee_id, _), (spec_params, sites)) in site_groups {
        let count = specs_per_fn.entry(callee_id).or_insert(0);
        if *count >= MAX_SPECS_PER_FN {
            continue;
        }
        let spec_idx = *count;
        let orig = module.functions[callee_id].clone();
        if orig.blocks.is_empty() {
            continue;
        }

        // Build specialised clone with concrete parameter types.
        let mut spec = orig.clone();
        spec.name = format!("{}$spec{spec_idx}", orig.name);
        spec.params = spec_params.clone();

        let entry = Block(0);
        let entry_params = spec.blocks[entry].params.clone();
        let mut boxed_fallback: BTreeMap<Value, Value> = BTreeMap::new();
        let mut prepend_insts: Vec<Inst> = Vec::new();
        let mut changed_params: BTreeMap<Value, Type> = BTreeMap::new();

        for (idx, (&old_ty, &new_ty)) in orig.params.iter().zip(&spec_params).enumerate() {
            if old_ty == Type::Dynamic && new_ty != Type::Dynamic {
                let p_val = entry_params[idx];
                spec.values[p_val].ty = new_ty;
                changed_params.insert(p_val, new_ty);
            }
        }

        // Replace matching `Guard` / `GuardType(new_ty)` on specialised params with
        // `Op::Copy`, and route any remaining dynamic uses through a single `Op::Box`.
        let block_ids: Vec<Block> = spec.blocks.keys().collect();
        for b in block_ids {
            let inst_ids = spec.blocks[b].insts.clone();
            for id in inst_ids {
                let op = spec.insts[id].op.clone();
                let res = spec.insts[id].result;
                let res_ty = spec.values[res].ty;
                if matches!(op, Op::Guard | Op::GuardType(_))
                    && spec.insts[id].args.len() == 1
                    && let Some(&new_ty) = changed_params.get(&spec.insts[id].args[0])
                    && res_ty == new_ty
                {
                    let p_val = spec.insts[id].args[0];
                    let mut args = Args::new();
                    args.push(p_val);
                    replace_inst(&mut spec, id, Op::Copy, args);
                    continue;
                }
                // A number that is known now needs no look at what it is.
                if op == Op::CastNum
                    && let Some(&new_ty) = changed_params.get(&spec.insts[id].args[0])
                    && new_ty.number()
                {
                    if new_ty == res_ty {
                        let args = spec.insts[id].args.clone();
                        replace_inst(&mut spec, id, Op::Copy, args);
                    }
                    continue;
                }
                let args_snapshot = spec.insts[id].args.clone();
                for (arg_pos, &arg_v) in args_snapshot.iter().enumerate() {
                    if changed_params.contains_key(&arg_v) {
                        let boxed = *boxed_fallback.entry(arg_v).or_insert_with(|| {
                            let new_inst_id = spec.insts.next_key();
                            let new_val_id = spec.values.push(ValueData {
                                ty: Type::Dynamic,
                                def: Def::Inst(new_inst_id),
                            });
                            let mut box_args = Args::new();
                            box_args.push(arg_v);
                            let pushed = spec.insts.push(InstData {
                                op: Op::Box,
                                args: box_args,
                                result: new_val_id,
                                effects: Effects::PURE,
                                span: spec.span,
                            });
                            debug_assert_eq!(pushed, new_inst_id);
                            prepend_insts.push(new_inst_id);
                            new_val_id
                        });
                        spec.insts[id].args[arg_pos] = boxed;
                    }
                }
            }
            if let Some(end) = &mut spec.blocks[b].end {
                if let Term::Return(Some(v)) | Term::Branch(v, _) = &mut end.term
                    && changed_params.contains_key(v)
                {
                    let orig_v = *v;
                    let boxed = *boxed_fallback.entry(orig_v).or_insert_with(|| {
                        let new_inst_id = spec.insts.next_key();
                        let new_val_id = spec.values.push(ValueData {
                            ty: Type::Dynamic,
                            def: Def::Inst(new_inst_id),
                        });
                        let mut box_args = Args::new();
                        box_args.push(orig_v);
                        let pushed = spec.insts.push(InstData {
                            op: Op::Box,
                            args: box_args,
                            result: new_val_id,
                            effects: Effects::PURE,
                            span: spec.span,
                        });
                        debug_assert_eq!(pushed, new_inst_id);
                        prepend_insts.push(new_inst_id);
                        new_val_id
                    });
                    *v = boxed;
                }
                for e in end.term.edges_mut() {
                    for a in &mut e.args {
                        if changed_params.contains_key(a) {
                            let orig_v = *a;
                            let boxed = *boxed_fallback.entry(orig_v).or_insert_with(|| {
                                let new_inst_id = spec.insts.next_key();
                                let new_val_id = spec.values.push(ValueData {
                                    ty: Type::Dynamic,
                                    def: Def::Inst(new_inst_id),
                                });
                                let mut box_args = Args::new();
                                box_args.push(orig_v);
                                let pushed = spec.insts.push(InstData {
                                    op: Op::Box,
                                    args: box_args,
                                    result: new_val_id,
                                    effects: Effects::PURE,
                                    span: spec.span,
                                });
                                debug_assert_eq!(pushed, new_inst_id);
                                prepend_insts.push(new_inst_id);
                                new_val_id
                            });
                            *a = boxed;
                        }
                    }
                }
            }
        }

        if !prepend_insts.is_empty() {
            let entry_insts = &mut spec.blocks[entry].insts;
            prepend_insts.append(entry_insts);
            *entry_insts = prepend_insts;
        }

        let spec_fn_id = module.functions.push(spec);
        *count += 1;

        // Rewrite matching call sites to `Op::CallStatic { target: spec_fn_id }`.
        for (caller_id, _b, call_inst_id) in sites {
            let caller = &mut module.functions[caller_id];
            if caller.insts[call_inst_id].op != Op::Call {
                continue;
            }
            let call_args = caller.insts[call_inst_id].args.clone();
            let mut new_args = Args::new();
            let mut all_ok = true;
            for (&spec_ty, &arg) in spec_params.iter().zip(&call_args[1..]) {
                if caller.values[arg].ty == spec_ty {
                    new_args.push(arg);
                } else if let Def::Inst(box_id) = caller.values[arg].def
                    && caller.insts[box_id].op == Op::Box
                    && caller.insts[box_id].args.len() == 1
                    && caller.values[caller.insts[box_id].args[0]].ty == spec_ty
                {
                    new_args.push(caller.insts[box_id].args[0]);
                } else {
                    all_ok = false;
                    break;
                }
            }
            if all_ok {
                replace_inst(
                    caller,
                    call_inst_id,
                    Op::CallStatic { target: spec_fn_id },
                    new_args,
                );
                changed = true;
            }
        }
    }

    changed
}

/// Pass 7: Scalar Replacement of Aggregates (SROA) for `Vec2`/`Vec3`/`Vec4`,
/// `Record` (`shape`), and `MakeVariantTag` values, plus copy propagation.
fn scalar_replace(f: &mut Function, ctx: &ModuleCtx<'_>) -> bool {
    let mut vec_lanes: BTreeMap<Value, Vec<Value>> = BTreeMap::new();
    let mut record_fields: BTreeMap<Value, BTreeMap<u32, Value>> = BTreeMap::new();
    let mut variant_info: BTreeMap<Value, (u32, Vec<Value>)> = BTreeMap::new();
    let mut copies: BTreeMap<Value, Value> = BTreeMap::new();
    let mut changed = false;

    let resolve = |copies: &BTreeMap<Value, Value>, mut v: Value| -> Value {
        let mut steps = 0;
        while let Some(&next) = copies.get(&v) {
            if next == v || steps >= 32 {
                break;
            }
            v = next;
            steps += 1;
        }
        v
    };

    for b in f.blocks.keys().collect::<Vec<_>>() {
        for id in f.blocks[b].insts.clone() {
            // Propagate copies into operands first.
            let mut updated_args = false;
            for arg in &mut f.insts[id].args {
                let r = resolve(&copies, *arg);
                if r != *arg {
                    *arg = r;
                    updated_args = true;
                }
            }
            if updated_args {
                changed = true;
            }

            let op = f.insts[id].op.clone();
            let args = f.insts[id].args.clone();
            let res = f.insts[id].result;
            let res_ty = f.values[res].ty;

            match op {
                Op::Copy if args.len() == 1 => {
                    copies.insert(res, args[0]);
                }
                Op::Vec2 | Op::Vec3 | Op::Vec4 | Op::Quat => {
                    vec_lanes.insert(res, args.iter().copied().collect());
                }
                Op::VecLane(lane) if args.len() == 1 => {
                    if let Some(lanes) = vec_lanes.get(&args[0])
                        && let Some(&src) = lanes.get(lane as usize)
                        && f.values[src].ty == res_ty
                    {
                        let mut new_args = Args::new();
                        new_args.push(src);
                        replace_inst(f, id, Op::Copy, new_args);
                        copies.insert(res, src);
                        changed = true;
                    }
                }
                Op::Record(shape_id) => {
                    let mut fields = BTreeMap::new();
                    for pair in args.chunks_exact(2) {
                        if let Def::Inst(ki) = f.values[pair[0]].def
                            && let Op::Str(ref key) = f.insts[ki].op
                            && let Some(offset) = ctx.field_offset(shape_id, key)
                        {
                            fields.insert(offset, pair[1]);
                        }
                    }
                    if !fields.is_empty() {
                        record_fields.insert(res, fields);
                    }
                }
                Op::LoadField { offset, .. } if args.len() == 1 => {
                    if let Some(fields) = record_fields.get(&args[0])
                        && let Some(&src) = fields.get(&offset)
                    {
                        let from = f.values[src].ty;
                        let boxes = res_ty == Type::Dynamic
                            && matches!(
                                from,
                                Type::Int
                                    | Type::Bool
                                    | Type::F32
                                    | Type::F64
                                    | Type::Str
                                    | Type::Vec2
                                    | Type::Vec3
                                    | Type::Vec4
                                    | Type::Quat
                                    | Type::Mat4
                            );
                        let mut new_args = Args::new();
                        new_args.push(src);
                        if from == res_ty {
                            replace_inst(f, id, Op::Copy, new_args);
                            copies.insert(res, src);
                            changed = true;
                        } else if boxes {
                            replace_inst(f, id, Op::Box, new_args);
                            changed = true;
                        }
                    }
                }
                Op::MakeVariantTag { tag, .. } => {
                    variant_info.insert(res, (tag, args.iter().copied().collect()));
                }
                Op::VariantTagEq { tag } if args.len() == 1 => {
                    if let Some((made_tag, _)) = variant_info.get(&args[0]) {
                        replace_inst(f, id, Op::Bool(*made_tag == tag), Args::new());
                        changed = true;
                    }
                }
                Op::VariantPayload { index } if args.len() == 1 => {
                    if let Some((_, payloads)) = variant_info.get(&args[0])
                        && let Some(&src) = payloads.get(index as usize)
                        && f.values[src].ty == res_ty
                    {
                        let mut new_args = Args::new();
                        new_args.push(src);
                        replace_inst(f, id, Op::Copy, new_args);
                        copies.insert(res, src);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if let Some(end) = &mut f.blocks[b].end {
            if let Term::Branch(v, _) | Term::Return(Some(v)) = &mut end.term {
                let r = resolve(&copies, *v);
                if r != *v {
                    *v = r;
                    changed = true;
                }
            }
            for e in end.term.edges_mut() {
                for a in &mut e.args {
                    let r = resolve(&copies, *a);
                    if r != *a {
                        *a = r;
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

/// Pass 8: Block-scoped GVN, `StoreSlot` -> `LoadSlot` forwarding, and
/// redundant check elimination (`Guard`, `GuardType`, `IsNull`).
fn check_elimination(f: &mut Function, _ctx: &ModuleCtx<'_>) -> bool {
    let mut changed = false;
    let mut replacements = BTreeMap::<Value, Value>::new();
    let mut entry_gvn = BTreeMap::<(u8, u64, Vec<Value>, u64), Value>::new();

    for b in f.blocks.keys().collect::<Vec<_>>() {
        let mut seen_guards = BTreeMap::<(Value, u64), Value>::new();
        let mut seen_isnull = BTreeMap::<Value, Value>::new();
        let mut block_gvn = entry_gvn.clone();
        let mut slot_vals = BTreeMap::<(Value, u32, u16), Value>::new();

        for id in f.blocks[b].insts.clone() {
            for arg in &mut f.insts[id].args {
                if let Some(&prev) = replacements.get(arg) {
                    *arg = prev;
                    changed = true;
                }
            }
            let op = f.insts[id].op.clone();
            let args = f.insts[id].args.clone();
            let res = f.insts[id].result;
            let res_ty = f.values[res].ty;
            let effects = f.insts[id].effects;

            match &op {
                Op::IsNull if args.len() == 1 => {
                    if let Some(&prev) = seen_isnull.get(&args[0]) {
                        replacements.insert(res, prev);
                    } else {
                        seen_isnull.insert(args[0], res);
                    }
                }
                Op::GuardType(ty) if args.len() == 1 => {
                    let key = (args[0], type_tag(*ty));
                    if let Some(&prev) = seen_guards.get(&key)
                        && f.values[prev].ty == res_ty
                    {
                        replacements.insert(res, prev);
                    } else {
                        seen_guards.insert(key, res);
                    }
                }
                Op::StoreSlot { class_id, slot } if args.len() == 2 => {
                    // Two references may name one instance, and an object can
                    // pass for a second class that has the same field names.
                    slot_vals.retain(|&(_, c, s), _| c == *class_id && s != *slot);
                    slot_vals.insert((args[0], *class_id, *slot), args[1]);
                }
                Op::LoadSlot { class_id, slot } if args.len() == 1 => {
                    let key = (args[0], *class_id, *slot);
                    if let Some(&prev) = slot_vals.get(&key)
                        && f.values[prev].ty == res_ty
                    {
                        let mut copy_args = Args::new();
                        copy_args.push(prev);
                        replace_inst(f, id, Op::Copy, copy_args);
                        replacements.insert(res, prev);
                        changed = true;
                    } else {
                        slot_vals.insert(key, res);
                    }
                }
                _ => {
                    if effects.contains(Effects::CALL) || effects.contains(Effects::WRITE) {
                        slot_vals.clear();
                    }
                    if let Some((op_kind, op_sub)) = gvn_op_key(&op, effects) {
                        let key = (op_kind, op_sub, args.iter().copied().collect(), type_tag(res_ty));
                        if let Some(&prev) = block_gvn.get(&key)
                            && f.values[prev].ty == res_ty
                        {
                            let mut copy_args = Args::new();
                            copy_args.push(prev);
                            replace_inst(f, id, Op::Copy, copy_args);
                            replacements.insert(res, prev);
                            changed = true;
                        } else {
                            block_gvn.insert(key.clone(), res);
                            if b == Block(0) {
                                entry_gvn.insert(key, res);
                            }
                        }
                    }
                }
            }
        }
        if let Some(end) = &mut f.blocks[b].end {
            match &mut end.term {
                Term::Branch(v, _) | Term::Return(Some(v)) => {
                    if let Some(&prev) = replacements.get(v) {
                        *v = prev;
                        changed = true;
                    }
                }
                _ => {}
            }
            for e in end.term.edges_mut() {
                for v in &mut e.args {
                    if let Some(&prev) = replacements.get(v) {
                        *v = prev;
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

fn gvn_op_key(op: &Op, effects: Effects) -> Option<(u8, u64)> {
    if matches!(op, Op::BufLen) {
        return Some((10, 0));
    }
    if effects != Effects::PURE {
        return None;
    }
    match op {
        Op::Binary(b) => Some((1, *b as u64)),
        Op::Neg => Some((2, 0)),
        Op::Not => Some((3, 0)),
        Op::Widen => Some((4, 0)),
        Op::CastNum => Some((5, 0)),
        Op::Vec2 => Some((6, 2)),
        Op::Vec3 => Some((6, 3)),
        Op::Vec4 => Some((6, 4)),
        Op::VecLane(lane) => Some((7, *lane as u64)),
        Op::Quat => Some((8, 4)),
        Op::Mat4 => Some((8, 16)),
        Op::Spatial(op) => Some((9, *op as u64)),
        _ => None,
    }
}

/// Pass 8b: Counted-loop bounds-check elimination (BCE) for `Buffer<T>` and
/// `list<T>` loops. Marks an element access as `unchecked: true` when the index is a
/// `0..n` loop induction variable proven to stay strictly below the length. A
/// list can get shorter, so that also needs `facts` about the code in between.
fn bounds_check_elimination(f: &mut Function, facts: Option<&lists::Facts>) -> bool {
    let mut buf_const_cap: BTreeMap<Value, i64> = BTreeMap::new();
    let mut buf_len_of: BTreeMap<Value, Value> = BTreeMap::new();
    for inst in f.insts.values() {
        match inst.op {
            Op::BufferNew(_) if inst.args.len() == 1 => {
                if let Def::Inst(len_id) = f.values[inst.args[0]].def
                    && let Op::Int(cap) = f.insts[len_id].op
                    && cap >= 0
                {
                    buf_const_cap.insert(inst.result, cap);
                }
            }
            Op::BufLen | Op::ListLen if inst.args.len() == 1 => {
                buf_len_of.insert(inst.result, inst.args[0]);
            }
            _ => {}
        }
    }

    // Collect incoming edges per block.
    let mut incoming: Vec<Vec<(Block, Edge)>> = vec![Vec::new(); f.blocks.len()];
    for (b, data) in f.blocks.iter() {
        if let Some(end) = &data.end {
            for e in end.term.edges() {
                incoming[e.target.0 as usize].push((b, e.clone()));
            }
        }
    }

    let mut proven: BTreeSet<(Block, Value, Value, Option<Inst>)> = BTreeSet::new();
    for (head, data) in f.blocks.iter() {
        let Some(end) = &data.end else {
            continue;
        };
        let Term::Branch(cond, [body_edge, _exit_edge]) = &end.term else {
            continue;
        };
        let Def::Inst(cond_id) = f.values[*cond].def else {
            continue;
        };
        if f.insts[cond_id].op != Op::Binary(Binary::Lt) || f.insts[cond_id].args.len() != 2 {
            continue;
        }
        let iv = f.insts[cond_id].args[0];
        let bound = f.insts[cond_id].args[1];
        let Def::Param(param_block, param_idx) = f.values[iv].def else {
            continue;
        };
        if param_block != head || f.values[iv].ty != Type::Int {
            continue;
        }
        let preds = &incoming[head.0 as usize];
        // Check one preheader edge initializes `iv >= 0` and every back-edge
        // (each `continue` adds one) steps `iv + 1`.
        let entries = preds.iter().filter(|(b, _)| b.0 < head.0).count();
        if entries != 1 || preds.len() < 2 {
            continue;
        }
        let mut init_ok = false;
        let mut steps = 0;
        for &(pred_b, ref edge) in preds {
            let Some(&arg) = edge.args.get(param_idx as usize) else {
                continue;
            };
            if pred_b.0 < head.0 {
                if let Def::Inst(init_id) = f.values[arg].def
                    && let Op::Int(start) = f.insts[init_id].op
                    && start >= 0
                {
                    init_ok = true;
                }
            } else if let Def::Inst(step_id) = f.values[arg].def
                && f.insts[step_id].op == Op::Binary(Binary::Add)
                && f.insts[step_id].args.len() == 2
                && f.insts[step_id].args[0] == iv
                && let Def::Inst(one_id) = f.values[f.insts[step_id].args[1]].def
                && f.insts[one_id].op == Op::Int(1)
            {
                steps += 1;
            }
        }
        // Only the taken branch may lead into the body.
        if !init_ok || steps + 1 != preds.len() || incoming[body_edge.target.0 as usize].len() != 1 {
            continue;
        }

        // Case 1: `bound == BufLen(buf)`, or the length of a list
        if let Some(&buf) = buf_len_of.get(&bound)
            && let Def::Inst(len) = f.values[bound].def
        {
            proven.insert((body_edge.target, buf, iv, Some(len)));
        }
        // Case 2: `bound == const n` and `buf` has const capacity `>= n`
        if let Def::Inst(bound_id) = f.values[bound].def
            && let Op::Int(n) = f.insts[bound_id].op
            && n >= 0
        {
            for (&buf, &cap) in &buf_const_cap {
                if n <= cap {
                    proven.insert((body_edge.target, buf, iv, None));
                }
            }
        }
    }

    if proven.is_empty() {
        return false;
    }

    let mut changed = false;
    let mut below = BTreeMap::<Block, Vec<Block>>::new();
    for (body_block, buf, iv, len) in proven {
        let dominated = below
            .entry(body_block)
            .or_insert_with(|| dominated_by(f, body_block))
            .clone();
        for id in dominated.into_iter().flat_map(|b| f.blocks[b].insts.clone()) {
            if matches!(
                f.insts[id].op,
                Op::ListGet { unchecked: false } | Op::ListSet { unchecked: false }
            ) {
                if f.insts[id].args[..2] == [buf, iv]
                    && let (Some(facts), Some(len)) = (facts, len)
                    && lists::stays_in_bounds(facts, f, len, id)
                {
                    // The type of the element is still checked, so it may trap.
                    f.insts[id].op = match f.insts[id].op {
                        Op::ListGet { .. } => Op::ListGet { unchecked: true },
                        _ => Op::ListSet { unchecked: true },
                    };
                    changed = true;
                }
                continue;
            }
            let inst = &mut f.insts[id];
            match inst.op {
                Op::BufLoad {
                    elem,
                    unchecked: false,
                } if inst.args.len() == 2 && inst.args[0] == buf && inst.args[1] == iv => {
                    inst.op = Op::BufLoad {
                        elem,
                        unchecked: true,
                    };
                    inst.effects = Effects::READ;
                    changed = true;
                }
                Op::BufStore {
                    elem,
                    unchecked: false,
                } if inst.args.len() == 3 && inst.args[0] == buf && inst.args[1] == iv => {
                    inst.op = Op::BufStore {
                        elem,
                        unchecked: true,
                    };
                    inst.effects = Effects::WRITE;
                    changed = true;
                }
                _ => {}
            }
        }
    }
    changed
}

/// Whether control reaches each block, without going through `avoid`.
pub(super) fn reached(f: &Function, avoid: Option<Block>) -> Vec<bool> {
    let mut seen = vec![false; f.blocks.len()];
    let mut todo = vec![Block(0)];
    while let Some(b) = todo.pop() {
        if Some(b) == avoid || std::mem::replace(&mut seen[b.0 as usize], true) {
            continue;
        }
        if let Some(end) = &f.blocks[b].end {
            todo.extend(end.term.edges().iter().map(|e| e.target));
        }
    }
    seen
}

/// Blocks that control reaches only through `gate`, `gate` included.
fn dominated_by(f: &Function, gate: Block) -> Vec<Block> {
    let (all, without) = (reached(f, None), reached(f, Some(gate)));
    f.blocks
        .keys()
        .filter(|b| all[b.0 as usize] && !without[b.0 as usize])
        .collect()
}

/// A number that no two different types share.
fn type_tag(ty: Type) -> u64 {
    let id = match ty {
        Type::Record(n) | Type::Product(n) | Type::Class(n) | Type::Enum(n) => u64::from(n),
        Type::Func(f) => u64::from(f.0),
        Type::Cell(c) => u64::from(c.0),
        Type::Measure(u) => u as u64,
        Type::List(e) | Type::Map(e) | Type::Buffer(e) => match e {
            Element::Record(n) => 1 << 16 | u64::from(n) << 17,
            Element::Measure(u) => 1 << 8 | u as u64,
            Element::Motion => 0,
            Element::U8 => 1,
            Element::Int => 2,
            Element::Text => 3,
            Element::Bool => 4,
            Element::F32 => 5,
            Element::F64 => 6,
            Element::Vec2 => 7,
            Element::Vec3 => 8,
            Element::Vec4 => 9,
            Element::Quat => 10,
            Element::Mat4 => 11,
            Element::Any => 12,
            Element::Class(n) => 2 << 16 | u64::from(n) << 18,
            Element::Enum(n) => 4 << 16 | u64::from(n) << 19,
        },
        _ => 0,
    };
    let kind = match ty {
        Type::Dynamic => 0,
        Type::Null => 1,
        Type::Bool => 2,
        Type::Int => 3,
        Type::F32 => 4,
        Type::F64 => 5,
        Type::Str => 6,
        Type::Version => 7,
        Type::Motion => 8,
        Type::Tuple => 9,
        Type::Unit => 10,
        Type::Measure(_) => 11,
        Type::Record(_) => 12,
        Type::Product(_) => 13,
        Type::List(_) => 14,
        Type::Map(_) => 15,
        Type::Func(_) => 16,
        Type::Cell(_) => 17,
        Type::Vec2 => 18,
        Type::Vec3 => 19,
        Type::Vec4 => 20,
        Type::Class(_) => 21,
        Type::Enum(_) => 22,
        Type::Buffer(_) => 23,
        Type::Task => 24,
        Type::Frozen => 25,
        Type::Quat => 26,
        Type::Mat4 => 27,
    };
    id << 8 | kind
}

/// Pass 9: Rewrite calls to known host effects into `Op::CallHost(host_id)` so
/// native tiers can emit direct ABI calls without boxing.
fn direct_host_calls(module: &mut Module, ctx: &mut ModuleCtx<'_>) -> bool {
    let mut changed = false;
    for f in module.functions.values_mut() {
        let mut effects = BTreeMap::<Value, HostFnId>::new();
        for b in f.blocks.keys().collect::<Vec<_>>() {
            for id in f.blocks[b].insts.clone() {
                let op = f.insts[id].op.clone();
                let res = f.insts[id].result;
                match op {
                    Op::Effect(ref name) => {
                        if let Some(&host_id) = ctx.host_index.get(name) {
                            effects.insert(res, host_id);
                        }
                    }
                    Op::CallDyn if !f.insts[id].args.is_empty() => {
                        let callee = f.insts[id].args[0];
                        if let Some(&host_id) = effects.get(&callee) {
                            let new_args: Args = f.insts[id].args.iter().skip(1).copied().collect();
                            replace_inst(f, id, Op::CallHost(host_id), new_args);
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    changed
}

/// Pass 10: Loop-Invariant Code Motion (LICM).
/// Moves loop-invariant constants, `BufLen`, and pure arithmetic whose operands
/// are defined in `Block(0)` out of loops into `Block(0)`. A `LoadSlot` stays:
/// it can fault, and the loop may run zero times. `steady` says whether the
/// function leaves the length of every list with that element alone.
fn hoist_constants(f: &mut Function, steady: impl Fn(Element) -> bool) -> bool {
    const MAX_BLOCKS: usize = 4096;
    let n = f.blocks.len();
    if n < 2 || n > MAX_BLOCKS {
        return false;
    }
    let succs: Vec<Vec<usize>> = f
        .blocks
        .values()
        .map(|data| {
            data.end
                .as_ref()
                .map(|end| end.term.edges().iter().map(|e| e.target.0 as usize).collect())
                .unwrap_or_default()
        })
        .collect();
    // A block is in a loop when it can reach itself.
    let mut cyclic = vec![false; n];
    let mut seen = vec![usize::MAX; n];
    let mut stack = Vec::new();
    for b in 0..n {
        stack.clear();
        stack.extend(succs[b].iter().copied());
        while let Some(x) = stack.pop() {
            if x == b {
                cyclic[b] = true;
                break;
            }
            if seen[x] == b {
                continue;
            }
            seen[x] = b;
            stack.extend(succs[x].iter().copied());
        }
    }
    if cyclic[0] || !cyclic.iter().any(|&c| c) {
        return false;
    }

    // Track values defined in Block(0) (which strictly dominates every block).
    let mut entry_vals: BTreeSet<Value> = f.blocks[Block(0)].params.iter().copied().collect();
    for &id in &f.blocks[Block(0)].insts {
        entry_vals.insert(f.insts[id].result);
    }

    let hoistable_const = |inst: &InstData| {
        inst.args.is_empty()
            && inst.effects == Effects::PURE
            && matches!(
                inst.op,
                Op::Int(_)
                    | Op::Bool(_)
                    | Op::F32(_)
                    | Op::F64(_)
                    | Op::Null
                    | Op::Measure(_)
                    | Op::Version(_)
            )
    };
    let hoistable_licm = |inst: &InstData, entry_vals: &BTreeSet<Value>| {
        !inst.args.is_empty()
            && inst.args.iter().all(|v| entry_vals.contains(v))
            && match inst.op {
                Op::BufLen => true,
                Op::ListLen => {
                    matches!(f.values[inst.args[0]].ty, Type::List(el) if steady(el))
                }
                Op::Binary(_) | Op::Neg | Op::Not | Op::Widen | Op::Vec2 | Op::Vec3 | Op::Vec4
                | Op::VecLane(_) | Op::Quat | Op::Mat4 | Op::Spatial(_) => {
                    inst.effects == Effects::PURE
                }
                _ => false,
            }
    };

    // Constants already in the entry block can absorb hoisted duplicates.
    let mut canonical = Vec::<(Op, Type, Value)>::new();
    let find = |canonical: &[(Op, Type, Value)], op: &Op, ty: Type| {
        canonical
            .iter()
            .find(|(o, t, _)| o == op && *t == ty)
            .map(|&(_, _, v)| v)
    };
    for &id in &f.blocks[Block(0)].insts {
        let inst = &f.insts[id];
        let ty = f.values[inst.result].ty;
        if hoistable_const(inst) && find(&canonical, &inst.op, ty).is_none() {
            canonical.push((inst.op.clone(), ty, inst.result));
        }
    }
    let mut moved_consts = Vec::new();
    let mut moved_licm = Vec::new();
    let mut replace = BTreeMap::<Value, Value>::new();
    for (b, data) in f.blocks.iter_mut() {
        if !cyclic[b.0 as usize] {
            continue;
        }
        data.insts.retain(|&id| {
            let inst = &f.insts[id];
            if hoistable_const(inst) {
                let ty = f.values[inst.result].ty;
                match find(&canonical, &inst.op, ty) {
                    Some(first) => {
                        replace.insert(inst.result, first);
                    }
                    None => {
                        canonical.push((inst.op.clone(), ty, inst.result));
                        entry_vals.insert(inst.result);
                        moved_consts.push(id);
                    }
                }
                return false;
            }
            if hoistable_licm(inst, &entry_vals) {
                entry_vals.insert(inst.result);
                moved_licm.push(id);
                return false;
            }
            true
        });
    }
    if moved_consts.is_empty() && moved_licm.is_empty() && replace.is_empty() {
        return false;
    }
    let entry = &mut f.blocks[Block(0)].insts;
    let mut insts = moved_consts;
    insts.append(entry);
    insts.extend(moved_licm);
    *entry = insts;
    if !replace.is_empty() {
        for data in f.blocks.values_mut() {
            for &id in &data.insts {
                for arg in &mut f.insts[id].args {
                    if let Some(&v) = replace.get(arg) {
                        *arg = v;
                    }
                }
            }
            if let Some(end) = &mut data.end {
                if let Term::Branch(v, _) | Term::Return(Some(v)) = &mut end.term
                    && let Some(&r) = replace.get(v)
                {
                    *v = r;
                }
                for e in end.term.edges_mut() {
                    for a in &mut e.args {
                        if let Some(&r) = replace.get(a) {
                            *a = r;
                        }
                    }
                }
            }
        }
    }
    // The merged duplicates are unreferenced instructions in no block; the
    // dead-code pass compacts them away.
    true
}

/// Pass 11: Remove unreachable blocks, and (when `sweep_insts` is true) remove
/// pure unused instructions. Compacts block/inst/value arenas so `mir::verify`
/// sees dense IDs with no orphans.
pub(super) fn dead_code(f: &mut Function, sweep_insts: bool) -> bool {
    // 1. Find reachable blocks from entry Block(0).
    let reachable = reached(f, None);
    let had_unreachable = reachable.iter().any(|&r| !r);

    // 2. Mark live instructions from effectful ops + terminators.
    let mut live_inst = BTreeSet::<Inst>::new();
    let mut work = Vec::<Value>::new();
    if sweep_insts {
        for (b, data) in f.blocks.iter() {
            if !reachable[b.0 as usize] {
                continue;
            }
            for &id in &data.insts {
                let inst = &f.insts[id];
                let dead_if_unused = inst.effects == Effects::PURE
                    || matches!(
                        inst.op,
                        Op::Str(_) | Op::Record(_) | Op::MakeVariantTag { .. }
                    );
                if !dead_if_unused {
                    if live_inst.insert(id) {
                        work.extend(inst.args.iter().copied());
                    }
                }
            }
            if let Some(end) = &data.end {
                match &end.term {
                    Term::Branch(v, _) | Term::Return(Some(v)) => work.push(*v),
                    _ => {}
                }
                for e in end.term.edges() {
                    work.extend(e.args.iter().copied());
                }
            }
        }
        while let Some(v) = work.pop() {
            if let Def::Inst(id) = f.values[v].def
                && live_inst.insert(id)
            {
                work.extend(f.insts[id].args.iter().copied());
            }
        }
    } else {
        for (b, data) in f.blocks.iter() {
            if reachable[b.0 as usize] {
                live_inst.extend(data.insts.iter().copied());
            }
        }
    }

    let had_dead_inst = live_inst.len() < f.insts.len();
    // A parameter that was dropped is still in the arena.
    let params: usize = f.blocks.values().map(|b| b.params.len()).sum();
    let had_orphan = f.values.len() > params + f.insts.len();
    if !had_unreachable && !had_dead_inst && !had_orphan {
        return false;
    }

    // 3. Rebuild dense arenas for blocks, insts, and values.
    let mut block_map = BTreeMap::<Block, Block>::new();
    let mut new_blocks = PrimaryMap::<Block, BlockData>::new();
    let mut new_insts = PrimaryMap::<Inst, InstData>::new();
    let mut new_values = PrimaryMap::<Value, ValueData>::new();
    let mut val_map = BTreeMap::<Value, Value>::new();

    for (old_b, data) in f.blocks.iter() {
        if !reachable[old_b.0 as usize] {
            continue;
        }
        let nb = new_blocks.push(BlockData::default());
        block_map.insert(old_b, nb);
        for (n, &old_p) in data.params.iter().enumerate() {
            let np = new_values.push(ValueData {
                ty: f.values[old_p].ty,
                def: Def::Param(nb, n as u32),
            });
            val_map.insert(old_p, np);
            new_blocks[nb].params.push(np);
        }
        for &old_i in &data.insts {
            if !live_inst.contains(&old_i) {
                continue;
            }
            let old = &f.insts[old_i];
            let ni = Inst(new_insts.len() as u32);
            let nr = new_values.push(ValueData {
                ty: f.values[old.result].ty,
                def: Def::Inst(ni),
            });
            val_map.insert(old.result, nr);
            let pushed = new_insts.push(InstData {
                op: old.op.clone(),
                args: old.args.clone(), // remapped below
                result: nr,
                span: old.span,
                effects: old.effects,
            });
            debug_assert_eq!(pushed, ni);
            new_blocks[nb].insts.push(ni);
        }
        new_blocks[nb].end = data.end.clone();
    }

    // 4. Remap operand values and block targets across all instructions and terminators.
    for inst in new_insts.values_mut() {
        for arg in &mut inst.args {
            *arg = val_map[arg];
        }
    }
    for data in new_blocks.values_mut() {
        if let Some(end) = &mut data.end {
            match &mut end.term {
                Term::Jump(e) => {
                    e.target = block_map[&e.target];
                    for a in &mut e.args {
                        *a = val_map[a];
                    }
                }
                Term::Branch(v, pair) => {
                    *v = val_map[v];
                    for e in pair {
                        e.target = block_map[&e.target];
                        for a in &mut e.args {
                            *a = val_map[a];
                        }
                    }
                }
                Term::Return(Some(v)) => {
                    *v = val_map[v];
                }
                Term::Return(None) | Term::Trap(_) => {}
            }
        }
    }

    f.blocks = new_blocks;
    f.insts = new_insts;
    f.values = new_values;
    true
}
