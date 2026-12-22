//! Optimizer-fact performance diagnostics (`P`-series) and lint controls.
//!
//! Every diagnostic emitted here is derived directly from verified MIR facts
//! (post-optimization types, CFG loop membership, and call-site argument types).

use crate::{
    Applicability, Diagnostic, Fix, Resolution, Severity, Site,
    mir::{self, Block, Def, FnId, Function, Op, Type, Value},
    packages::LintLevel,
    types::{TypingMode, has_loose_header},
};
use hidl_syntax::{NodeId, NodeKind as N, Span};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_DIAGNOSTICS_PER_FN: usize = 5;

/// Analyze post-optimization MIR and emit fact-based `P`-series performance diagnostics.
pub fn analyze(res: &Resolution<'_>, module: &mir::Module, mode: TypingMode) -> Vec<Diagnostic> {
    let hot = hot_functions(module);
    let mut out = Vec::new();

    // Precompute call-site argument types across the whole module for P002.
    let call_arg_types = collect_call_arg_types(module);

    for (fid, f) in module.functions.iter() {
        if module.initializers.contains(&fid) {
            continue;
        }
        let file_idx = f.source.0 as usize;
        let Some(file) = res.files.get(file_idx) else {
            continue;
        };
        let file_mode = if has_loose_header(file.source) {
            TypingMode::Loose
        } else {
            mode
        };
        let is_hot = hot.contains(&fid);
        let mut fn_diags = Vec::new();

        // P002: Unannotated or `dynamic`-annotated parameter where every call site passes
        // the exact same concrete static type T.
        if let Some(arg_sets) = call_arg_types.get(&fid) {
            emit_p002(
                file,
                file_idx,
                f,
                arg_sets,
                is_hot,
                file_mode,
                &mut fn_diags,
            );
        }

        if is_hot {
            let loop_blocks = find_loop_blocks(f);
            let explicit_dyn_params = explicit_dynamic_param_indices(file, f);
            emit_hot_fn_diags(
                file,
                file_idx,
                f,
                &loop_blocks,
                &explicit_dyn_params,
                file_mode,
                &mut fn_diags,
            );
        }

        fn_diags.truncate(MAX_DIAGNOSTICS_PER_FN);
        out.extend(fn_diags);
    }

    out
}

/// Apply manifest `lints:` overrides and inline `// hidl: allow(...)` suppressions.
pub fn apply_lint_controls(res: &Resolution<'_>, diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut out = Vec::with_capacity(diagnostics.len());
    for mut diag in diagnostics {
        if let Some(file) = res.files.get(diag.site.file)
            && is_inline_allowed(file.source, diag.site.span.start, diag.code)
        {
            continue;
        }
        if let Some(level) = manifest_lint_level(res, diag.site.file, diag.code) {
            match level {
                LintLevel::Allow => continue,
                LintLevel::Warn => diag.severity = Severity::Warning,
                LintLevel::Deny => diag.severity = Severity::Error,
            }
        }
        out.push(diag);
    }
    out
}

fn manifest_lint_level(res: &Resolution<'_>, file_idx: usize, code: &str) -> Option<LintLevel> {
    let project = res.project.as_ref()?;
    let pkg = project.packages.get(file_idx)?;
    let manifest = project.manifests.get(pkg)?;
    manifest.lints.get(code).copied()
}

/// Check if `// hidl: allow(CODE1, CODE2)` appears on the offending line or the
/// immediately preceding line.
pub fn is_inline_allowed(source: &str, byte_offset: usize, code: &str) -> bool {
    let offset = byte_offset.min(source.len());
    let offset = floor_char_boundary(source, offset);
    let line_start = source[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line_end = source[offset..]
        .find('\n')
        .map_or(source.len(), |i| offset + i);
    if line_allows(&source[line_start..line_end], code) {
        return true;
    }
    if line_start > 0 {
        let prev_end = line_start.saturating_sub(1);
        let prev_start = source[..prev_end].rfind('\n').map_or(0, |i| i + 1);
        if line_allows(&source[prev_start..prev_end], code) {
            return true;
        }
    }
    false
}

fn floor_char_boundary(s: &str, mut index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn line_allows(line: &str, code: &str) -> bool {
    let Some(comment_idx) = line.find("//") else {
        return false;
    };
    let comment = line[comment_idx + 2..].trim_start();
    let Some(rest) = comment.strip_prefix("hidl:") else {
        return false;
    };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix("allow(") else {
        return false;
    };
    let Some(close) = rest.find(')') else {
        return false;
    };
    rest[..close]
        .split(',')
        .map(str::trim)
        .any(|item| item == code)
}

/// Identify hot functions on MIR: `on fixed_tick`, `on frame_tick`, `thread func`,
/// `par` bodies, and all functions transitively called by them.
pub fn hot_functions(module: &mir::Module) -> BTreeSet<FnId> {
    let mut seeds = BTreeSet::new();
    for &fid in &module.thread_functions {
        seeds.insert(fid);
    }
    for (fid, f) in module.functions.iter() {
        if matches!(f.name.as_str(), "fixed_tick" | "frame_tick" | "<par_for>") {
            seeds.insert(fid);
        }
    }

    // Build direct call graph across MIR functions.
    let mut callees: BTreeMap<FnId, Vec<FnId>> = BTreeMap::new();
    for (fid, f) in module.functions.iter() {
        let mut fn_vals: BTreeMap<Value, FnId> = BTreeMap::new();
        for inst in f.insts.values() {
            match inst.op {
                Op::Function(target) | Op::Closure(target) => {
                    fn_vals.insert(inst.result, target);
                }
                Op::SpawnThread(target) => {
                    callees.entry(fid).or_default().push(target);
                }
                Op::Call | Op::CallDyn | Op::ParMap(_) => {
                    for &arg in &inst.args {
                        if let Some(&target) = fn_vals.get(&arg) {
                            callees.entry(fid).or_default().push(target);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut hot = seeds.clone();
    let mut queue: VecDeque<FnId> = seeds.into_iter().collect();
    while let Some(fid) = queue.pop_front() {
        if let Some(targets) = callees.get(&fid) {
            for &target in targets {
                if hot.insert(target) {
                    queue.push_back(target);
                }
            }
        }
    }
    hot
}

/// Return all blocks in `f` that can reach themselves (loop body/header blocks).
fn find_loop_blocks(f: &Function) -> BTreeSet<Block> {
    let n = f.blocks.len();
    if n < 2 || n > 4096 {
        return BTreeSet::new();
    }
    let succs: Vec<Vec<usize>> = f
        .blocks
        .values()
        .map(|data| {
            data.end
                .as_ref()
                .map(|end| {
                    end.term
                        .edges()
                        .iter()
                        .map(|e| e.target.0 as usize)
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    let mut loops = BTreeSet::new();
    let mut seen = vec![usize::MAX; n];
    let mut stack = Vec::new();
    for b in 0..n {
        stack.clear();
        stack.extend(succs[b].iter().copied());
        while let Some(x) = stack.pop() {
            if x == b {
                loops.insert(Block(b as u32));
                break;
            }
            if seen[x] == b {
                continue;
            }
            seen[x] = b;
            stack.extend(succs[x].iter().copied());
        }
    }
    loops
}

/// For each callee `FnId`, collect the set of concrete argument types seen at every
/// direct `Op::Call` site for each parameter index.
fn collect_call_arg_types(module: &mir::Module) -> BTreeMap<FnId, Vec<Vec<Type>>> {
    let mut result: BTreeMap<FnId, Vec<Vec<Type>>> = BTreeMap::new();
    for caller in module.functions.values() {
        let mut fn_vals: BTreeMap<Value, FnId> = BTreeMap::new();
        let mut unboxed_from: BTreeMap<Value, Type> = BTreeMap::new();
        for inst in caller.insts.values() {
            match inst.op {
                Op::Function(target) => {
                    fn_vals.insert(inst.result, target);
                }
                Op::Box if inst.args.len() == 1 => {
                    let inner_ty = caller.values[inst.args[0]].ty;
                    if inner_ty != Type::Dynamic {
                        unboxed_from.insert(inst.result, inner_ty);
                    }
                }
                Op::Call if !inst.args.is_empty() => {
                    if let Some(&callee_id) = fn_vals.get(&inst.args[0]) {
                        let callee = &module.functions[callee_id];
                        let arity = callee.params.len();
                        if inst.args.len() == arity + 1 {
                            let entry = result
                                .entry(callee_id)
                                .or_insert_with(|| vec![Vec::new(); arity]);
                            for (p_idx, &arg) in inst.args[1..].iter().enumerate() {
                                let ty = unboxed_from
                                    .get(&arg)
                                    .copied()
                                    .unwrap_or_else(|| caller.values[arg].ty);
                                entry[p_idx].push(ty);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    result
}

fn concrete_type_name(ty: Type) -> Option<&'static str> {
    match ty {
        Type::Int => Some("int"),
        Type::F32 => Some("f32"),
        Type::F64 => Some("f64"),
        Type::Bool => Some("bool"),
        Type::Str => Some("text"),
        _ => None,
    }
}

fn find_fn_param_nodes(file: &crate::File<'_>, f: &Function) -> Vec<NodeId> {
    let nodes = &file.ast.nodes;
    let Some((_fn_id, fn_node)) = nodes
        .iter()
        .enumerate()
        .find(|(_, n)| matches!(n.kind, N::Function | N::Lambda) && n.span == f.span)
    else {
        return Vec::new();
    };
    fn_node
        .children
        .iter()
        .copied()
        .filter(|&c| nodes[c].kind == N::Parameter)
        .collect()
}

fn explicit_dynamic_param_indices(file: &crate::File<'_>, f: &Function) -> BTreeSet<usize> {
    let nodes = &file.ast.nodes;
    let params = find_fn_param_nodes(file, f);
    let mut out = BTreeSet::new();
    for (idx, pid) in params.into_iter().enumerate() {
        let p = &nodes[pid];
        let is_explicit_dyn = p
            .children
            .iter()
            .find(|&&c| nodes[c].kind == N::Type)
            .and_then(|&c| nodes[c].span.text(file.source))
            .is_some_and(|t| t.trim() == "dynamic");
        if is_explicit_dyn {
            out.insert(idx);
        }
    }
    out
}

fn emit_p002(
    file: &crate::File<'_>,
    file_idx: usize,
    f: &Function,
    arg_sets: &[Vec<Type>],
    is_hot: bool,
    mode: TypingMode,
    out: &mut Vec<Diagnostic>,
) {
    let nodes = &file.ast.nodes;
    let param_nodes = find_fn_param_nodes(file, f);
    if param_nodes.len() != f.params.len() {
        return;
    }
    for (p_idx, (&param_ty, observed)) in f.params.iter().zip(arg_sets).enumerate() {
        if out.len() >= MAX_DIAGNOSTICS_PER_FN {
            break;
        }
        if param_ty != Type::Dynamic || observed.is_empty() {
            continue;
        }
        let first = observed[0];
        let Some(ty_name) = concrete_type_name(first) else {
            continue;
        };
        if !observed.iter().all(|&t| t == first) {
            continue;
        }
        let p_node = &nodes[param_nodes[p_idx]];
        let p_name = p_node.name.and_then(|s| s.text(file.source)).unwrap_or("_");
        let ty_child = p_node
            .children
            .iter()
            .copied()
            .find(|&c| nodes[c].kind == N::Type);
        let is_explicit_dyn = ty_child
            .and_then(|c| nodes[c].span.text(file.source))
            .is_some_and(|t| t.trim() == "dynamic");

        let severity = match mode {
            TypingMode::Strict if !is_explicit_dyn => Severity::Error,
            TypingMode::Checked | TypingMode::Strict => Severity::Warning,
            TypingMode::Loose if is_hot => Severity::Warning,
            TypingMode::Loose => Severity::Info,
        };
        let site = Site {
            file: file_idx,
            span: p_node.span,
        };
        let mut diag = Diagnostic::with_severity(
            site.warning(
                "P002",
                format!("Parameter `{p_name}` is dynamic, but every call site passes `{ty_name}`"),
            ),
            severity,
        )
        .with_cost("unnecessary boxing at call boundary")
        .with_help(format!(
            "Annotate `{p_name}: {ty_name}` so the compiler can specialize and unbox it."
        ));
        if is_hot {
            diag = diag.mark_hot();
        }

        if let Some(ty_id) = ty_child {
            let edit_site = Site {
                file: file_idx,
                span: nodes[ty_id].span,
            };
            diag = diag.with_fix(Fix {
                title: format!("Change parameter type to `{ty_name}`"),
                edits: vec![(edit_site, ty_name.to_owned())],
                applicability: Applicability::MachineApplicable,
            });
        } else if let Some(name_span) = p_node.name {
            let insert_site = Site {
                file: file_idx,
                span: Span {
                    start: name_span.end,
                    end: name_span.end,
                },
            };
            diag = diag.with_fix(Fix {
                title: format!("Annotate `{p_name}` as `{ty_name}`"),
                edits: vec![(insert_site, format!(": {ty_name}"))],
                applicability: Applicability::MachineApplicable,
            });
        }
        out.push(diag);
    }
}

fn emit_hot_fn_diags(
    file: &crate::File<'_>,
    file_idx: usize,
    f: &Function,
    loop_blocks: &BTreeSet<Block>,
    explicit_dyn_params: &BTreeSet<usize>,
    mode: TypingMode,
    out: &mut Vec<Diagnostic>,
) {
    let mut emitted_spans: BTreeSet<(usize, usize, &'static str)> = BTreeSet::new();

    for (block_id, data) in f.blocks.iter() {
        let in_loop = loop_blocks.contains(&block_id);
        for &inst_id in &data.insts {
            if out.len() >= MAX_DIAGNOSTICS_PER_FN {
                return;
            }
            let inst = &f.insts[inst_id];
            let site = Site {
                file: file_idx,
                span: inst.span,
            };
            let res_ty = f.values[inst.result].ty;

            // P012: Unproven buffer bounds check inside a hot loop.
            if in_loop
                && matches!(
                    inst.op,
                    Op::BufLoad {
                        unchecked: false,
                        ..
                    } | Op::BufStore {
                        unchecked: false,
                        ..
                    }
                )
            {
                if emitted_spans.insert((inst.span.start, inst.span.end, "P012")) {
                    out.push(
                        site.warning(
                            "P012",
                            "Buffer bounds check inside hot loop could not be eliminated",
                        )
                        .mark_hot()
                        .with_cost("per-iteration bounds check on hot buffer loop")
                        .with_help(
                            "Rewrite the loop as `for i in 0..buf.len` so bounds-check elimination can prove index safety.",
                        ),
                    );
                }
                continue;
            }

            // P006: Freeze inside a loop in a hot function.
            if in_loop && matches!(inst.op, Op::Freeze) {
                if emitted_spans.insert((inst.span.start, inst.span.end, "P006")) {
                    out.push(
                        site.warning(
                            "P006",
                            "Implicit or explicit `freeze` inside a hot loop runs every iteration",
                        )
                        .mark_hot()
                        .with_cost("deep-copies and freezes graph every loop iteration")
                        .with_help(
                            "Hoist `freeze(...)` above the loop so the snapshot is created once.",
                        ),
                    );
                }
                continue;
            }

            // P007: Heap collection/record/closure allocation inside a loop in a hot function.
            if in_loop
                && matches!(
                    inst.op,
                    Op::List | Op::Map | Op::Record(_) | Op::PartialRecord(_, _) | Op::Closure(_)
                )
            {
                if emitted_spans.insert((inst.span.start, inst.span.end, "P007")) {
                    let kind = match inst.op {
                        Op::List => "list",
                        Op::Map => "map",
                        Op::Record(_) | Op::PartialRecord(_, _) => "record",
                        Op::Closure(_) => "closure",
                        _ => "heap object",
                    };
                    out.push(
                        site.warning("P007", format!("Heap {kind} allocation inside a hot loop"))
                            .mark_hot()
                            .with_cost("heap allocation every loop iteration")
                            .with_help("Hoist or reuse this allocation outside the loop."),
                    );
                }
                continue;
            }

            // P011: Mixed F32 and F64 arithmetic widening inside a hot function.
            if let Op::Binary(_) = inst.op
                && inst.args.len() == 2
                && res_ty == Type::F64
            {
                let lhs_widen_f32 = is_widen_from_f32(f, inst.args[0]);
                let rhs_widen_f32 = is_widen_from_f32(f, inst.args[1]);
                if (lhs_widen_f32 ^ rhs_widen_f32)
                    && emitted_spans.insert((inst.span.start, inst.span.end, "P011"))
                {
                    let other_arg = if lhs_widen_f32 {
                        inst.args[1]
                    } else {
                        inst.args[0]
                    };
                    let mut diag = site
                        .warning(
                            "P011",
                            "Mixed `f32` and `f64` arithmetic widens on a hot path",
                        )
                        .mark_hot()
                        .with_cost("implicit f32-to-f64 conversion every operation")
                        .with_help(
                            "Use consistent `f32` or `f64` operands to avoid widening conversions.",
                        );
                    if let Def::Inst(other_inst_id) = f.values[other_arg].def
                        && matches!(f.insts[other_inst_id].op, Op::F64(_))
                    {
                        let lit_span = f.insts[other_inst_id].span;
                        if let Some(lit_text) = lit_span.text(file.source) {
                            diag = diag.with_fix(Fix {
                                title: format!("Narrow literal `{lit_text}` to `f32`"),
                                edits: vec![(
                                    Site {
                                        file: file_idx,
                                        span: lit_span,
                                    },
                                    format!("({lit_text} as f32)"),
                                )],
                                applicability: Applicability::MachineApplicable,
                            });
                        }
                    }
                    out.push(diag);
                }
                continue;
            }

            // P001: Dynamic arithmetic/negation operation surviving on a hot path.
            if matches!(inst.op, Op::Binary(_) | Op::Neg) && res_ty == Type::Dynamic {
                let uses_explicit_dyn_param = inst.args.iter().any(|&v| {
                    matches!(f.values[v].def, Def::Param(Block(0), idx) if explicit_dyn_params.contains(&(idx as usize)))
                });
                if mode == TypingMode::Strict && uses_explicit_dyn_param {
                    continue;
                }
                let severity = match mode {
                    TypingMode::Loose => Severity::Info,
                    TypingMode::Checked => Severity::Warning,
                    TypingMode::Strict => Severity::Error,
                };
                if emitted_spans.insert((inst.span.start, inst.span.end, "P001")) {
                    out.push(
                        site.warning(
                            "P001",
                            "Operation on hot path remains `dynamic` after type inference",
                        )
                        .with_severity(severity)
                        .mark_hot()
                        .with_cost("boxed dynamic dispatch instead of unboxed arithmetic")
                        .with_help("Add concrete type annotations to operands so this operation stays unboxed."),
                    );
                }
            }
        }
    }
}

fn is_widen_from_f32(f: &Function, val: Value) -> bool {
    let Def::Inst(id) = f.values[val].def else {
        return false;
    };
    let inst = &f.insts[id];
    inst.op == Op::Widen && inst.args.len() == 1 && f.values[inst.args[0]].ty == Type::F32
}
