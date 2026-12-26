//! Lowering HIDL MIR (`hidl_compiler::mir::Module`) to structured CLIF IR
//! and canonical Cranelift text format.
//!
//! Block parameters match Cranelift's IR one-to-one. Typed operations lower to
//! native instructions; dynamic operations emit an inline tag check fast path
//! followed by a call into `hidl_runtime::aot::RuntimeAbi`.

use crate::NativeError;
use hidl_compiler::mir::{
    Binary, Block, FnId, Function, Inst, Module, Op, Term, TrapKind, Type, Value,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Cranelift scalar/reference value types used by lowered HIDL functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClifType {
    /// 64-bit integer (`int`, `frames`, pointers, offsets, handles).
    I64,
    /// 32-bit integer (tags, ABI status codes, booleans lowered to `i32`).
    I32,
    /// 32-bit IEEE float.
    F32,
    /// 64-bit IEEE float.
    F64,
    /// Four `f32` lanes in one register (`quat`).
    F32X4,
    /// Four such registers, one a column (`mat4`).
    Columns,
    /// 128-bit tagged `hidl_runtime::Value` pair `(tag: i64, payload: i64)`.
    TaggedValue,
}

impl ClifType {
    pub fn from_mir(ty: Type) -> Self {
        match ty {
            Type::Int => Self::I64,
            Type::F32 => Self::F32,
            Type::F64 => Self::F64,
            Type::Bool => Self::I32,
            Type::Quat => Self::F32X4,
            Type::Mat4 => Self::Columns,
            Type::Unit | Type::Null => Self::I32,
            _ => Self::TaggedValue,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::I64 => "i64",
            Self::I32 => "i32",
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::F32X4 => "f32x4",
            Self::Columns => "(f32x4, f32x4, f32x4, f32x4)",
            Self::TaggedValue => "(i64, i64)",
        }
    }
}

/// Lowered CLIF instruction inside a [`ClifBlock`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClifInst {
    pub result: Option<(u32, ClifType)>,
    pub op: String,
    pub args: Vec<u32>,
    pub note: String,
}

/// Lowered CLIF basic block using block parameters (no phi nodes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClifBlock {
    pub id: u32,
    pub params: Vec<(u32, ClifType)>,
    pub insts: Vec<ClifInst>,
    pub terminator: String,
}

/// Lowered CLIF representation of one MIR function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClifFunction {
    pub id: u32,
    pub name: String,
    pub symbol: String,
    pub params: Vec<ClifType>,
    pub result: ClifType,
    pub uses_shadow_stack: bool,
    pub write_barriers: u32,
    pub inline_cache_sites: u32,
    pub guard_checks: u32,
    pub blocks: Vec<ClifBlock>,
}

/// Lowered CLIF representation of an entire HIDL module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClifModule {
    pub functions: Vec<ClifFunction>,
    pub host_imports: Vec<String>,
    pub runtime_imports: Vec<&'static str>,
}

const RUNTIME_IMPORTS: &[&str] = &[
    "rt_enter_frame",
    "rt_leave_frame",
    "rt_push_root",
    "rt_alloc_object",
    "rt_alloc_list",
    "rt_alloc_map",
    "rt_write_barrier",
    "rt_get_field_dyn_empty",
    "rt_set_field_dyn_empty",
    "rt_add_int_wrap",
    "rt_sub_int_wrap",
    "rt_mul_int_wrap",
    "rt_div_int_checked",
    "rt_record_trap_code",
];

/// Sanitize a module/function name into a portable linker symbol name.
pub fn mangle_symbol(id: FnId, name: &str) -> String {
    let mut sym = format!("hidl_fn_{}_", id.0);
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            sym.push(ch);
        } else {
            sym.push('_');
        }
    }
    sym
}

/// Lower a verified MIR [`Module`] into a structured [`ClifModule`].
pub fn lower_module(module: &Module) -> Result<ClifModule, NativeError> {
    let mut functions = Vec::with_capacity(module.functions.len());
    for (id, func) in module.functions.iter() {
        functions.push(lower_function(module, id, func)?);
    }
    Ok(ClifModule {
        functions,
        host_imports: module.host_functions.clone(),
        runtime_imports: RUNTIME_IMPORTS.to_vec(),
    })
}

fn lower_function(module: &Module, id: FnId, func: &Function) -> Result<ClifFunction, NativeError> {
    let mut blocks = Vec::with_capacity(func.blocks.len());
    let mut write_barriers = 0u32;
    let mut inline_cache_sites = 0u32;
    let mut guard_checks = 0u32;
    let mut uses_shadow_stack = false;
    let mut vmap = BTreeMap::<u32, ClifType>::new();
    for (vid, vdata) in func.values.iter() {
        vmap.insert(vid.0, ClifType::from_mir(vdata.ty));
    }

    for (bid, bdata) in func.blocks.iter() {
        let params: Vec<(u32, ClifType)> = bdata
            .params
            .iter()
            .map(|v| {
                (
                    v.0,
                    vmap.get(&v.0).copied().unwrap_or(ClifType::TaggedValue),
                )
            })
            .collect();
        let mut insts = Vec::with_capacity(bdata.insts.len() + 2);
        if bid == Block(0) {
            uses_shadow_stack = true;
            insts.push(ClifInst {
                result: None,
                op: "call rt_enter_frame(ctx)".into(),
                args: vec![],
                note: "shadow stack frame begin".into(),
            });
        }
        for &inst_id in &bdata.insts {
            let inst = &func.insts[inst_id];
            let lowered = lower_inst(
                module,
                inst_id,
                inst.result,
                &inst.op,
                inst.args.as_slice(),
                vmap.get(&inst.result.0)
                    .copied()
                    .unwrap_or(ClifType::TaggedValue),
                &mut write_barriers,
                &mut inline_cache_sites,
                &mut guard_checks,
            );
            insts.push(lowered);
        }
        let terminator = match &bdata.end {
            Some(t) => match &t.term {
                Term::Jump(edge) => {
                    let args = format_val_list(edge.args.as_slice());
                    format!("jump block{}({})", edge.target.0, args)
                }
                Term::Branch(cond, [t_edge, f_edge]) => {
                    format!(
                        "brif v{}, block{}({}), block{}({})",
                        cond.0,
                        t_edge.target.0,
                        format_val_list(t_edge.args.as_slice()),
                        f_edge.target.0,
                        format_val_list(f_edge.args.as_slice()),
                    )
                }
                Term::Return(Some(val)) => format!("call rt_leave_frame(ctx); return v{}", val.0),
                Term::Return(None) => "call rt_leave_frame(ctx); return".into(),
                Term::Trap(kind) => format!(
                    "call rt_record_trap_code(ctx, {}); trap user{}",
                    trap_code(*kind),
                    trap_code(*kind)
                ),
            },
            None => "trap unreachable".into(),
        };
        blocks.push(ClifBlock {
            id: bid.0,
            params,
            insts,
            terminator,
        });
    }

    Ok(ClifFunction {
        id: id.0,
        name: func.name.clone(),
        symbol: mangle_symbol(id, &func.name),
        params: func
            .params
            .iter()
            .copied()
            .map(ClifType::from_mir)
            .collect(),
        result: ClifType::from_mir(func.result),
        uses_shadow_stack,
        write_barriers,
        inline_cache_sites,
        guard_checks,
        blocks,
    })
}

#[allow(clippy::too_many_arguments)]
fn lower_inst(
    module: &Module,
    _inst_id: Inst,
    result: Value,
    op: &Op,
    args: &[Value],
    ty: ClifType,
    write_barriers: &mut u32,
    inline_cache_sites: &mut u32,
    guard_checks: &mut u32,
) -> ClifInst {
    let arg_ids: Vec<u32> = args.iter().map(|v| v.0).collect();
    let (clif_op, note) = match op {
        Op::Int(n) => (format!("iconst.i64 {n}"), String::new()),
        Op::F32(bits) => (format!("f32const 0x{bits:08x}"), String::new()),
        Op::F64(bits) => (format!("f64const 0x{bits:016x}"), String::new()),
        Op::Bool(b) => (format!("iconst.i32 {}", u8::from(*b)), String::new()),
        Op::Null => ("iconst.i32 0".into(), "null".into()),
        Op::Str(s) => ("iconst.i64 @str_lit".into(), format!("{s:?}")),
        Op::Binary(bin) => (binary_op(*bin, ty), "I8 arithmetic".into()),
        Op::Neg => (
            match ty {
                ClifType::F32 => "fneg.f32".into(),
                ClifType::F64 => "fneg.f64".into(),
                _ => "ineg.i64".into(),
            },
            String::new(),
        ),
        Op::Not => ("bxor.i32 1".into(), String::new()),
        Op::Widen => ("fpromote.f64".into(), String::new()),
        Op::CastNum => (
            "call rt_cast_num(ctx)".into(),
            "numeric cast (VM fallback)".into(),
        ),
        Op::Box | Op::Literal(..) => ("call rt_push_root(ctx)".into(), "box dynamic value".into()),
        Op::Guard => {
            *guard_checks += 1;
            ("guard_tag".into(), "I9 annotation check".into())
        }
        Op::GuardType(expected) => {
            *guard_checks += 1;
            (
                format!("guard_type {expected:?}"),
                "I9 checked boundary".into(),
            )
        }
        Op::IsNull => ("icmp eq 0".into(), String::new()),
        Op::GetFieldDyn { name, ic } => {
            *inline_cache_sites += 1;
            (
                format!("call rt_get_field_dyn(ctx, ic={ic}, {name:?})"),
                "inline-cache fast path".into(),
            )
        }
        Op::LoadField { shape, offset } => (
            format!("load.slot shape={shape} offset={offset}"),
            "fixed-offset shape load".into(),
        ),
        Op::Member(name) => (
            format!("call rt_get_field_dyn(ctx, {name:?})"),
            "dynamic member".into(),
        ),
        Op::CallHost(host_id) => {
            let name = module
                .host_functions
                .get(*host_id as usize)
                .map(String::as_str)
                .unwrap_or("<unknown_host>");
            (format!("call @{name}"), "direct host ABI".into())
        }
        Op::Call => ("call.direct".into(), String::new()),
        Op::CallDyn => ("call_indirect".into(), "dynamic closure call".into()),
        Op::Object => ("call rt_alloc_object(ctx)".into(), "new object".into()),
        Op::List => ("call rt_alloc_list(ctx)".into(), "new object".into()),
        Op::Map => ("call rt_alloc_map(ctx)".into(), "new object".into()),
        Op::Put | Op::Push | Op::WriteCell | Op::Store(_) | Op::Init(_) => {
            *write_barriers += 1;
            (
                format!("store_with_barrier {op:?}"),
                "GC write barrier".into(),
            )
        }
        Op::Effect(name) => (format!("call @effect_{name}"), "I3 effect boundary".into()),
        Op::SpawnThread(target) => (
            format!("call rt_spawn_thread(ctx, f{})", target.0),
            "worker isolate dispatch (VM fallback)".into(),
        ),
        Op::SpawnThreadDyn => (
            "call rt_spawn_thread_dyn(ctx)".into(),
            "dynamic worker dispatch (VM fallback)".into(),
        ),
        Op::Freeze => (
            "call rt_freeze(ctx)".into(),
            "FrozenSegment single-Arc snapshot (VM fallback)".into(),
        ),
        Op::BufferNew(elem) => (
            format!("call rt_buffer_new(ctx, {})", elem.as_str()),
            "O(1) movable Buffer allocation (VM fallback)".into(),
        ),
        Op::Begin => (
            "call rt_begin(ctx)".into(),
            "a call as a task of its own (VM fallback)".into(),
        ),
        Op::TaskAll => (
            "call rt_task_all(ctx)".into(),
            "structured all() combinator (VM fallback)".into(),
        ),
        Op::TaskRace => (
            "call rt_task_race(ctx)".into(),
            "structured race() combinator (VM fallback)".into(),
        ),
        Op::WaitWithin => (
            "call rt_wait_within(ctx)".into(),
            "await deadline attachment (VM fallback)".into(),
        ),
        Op::ParMap(loop_id) => (
            format!("call rt_par_map(ctx, {loop_id})"),
            "deterministic 256-chunk par map (VM fallback)".into(),
        ),
        Op::Spatial(op) => (
            format!("spatial.{}", op.name()),
            "four lanes at a time".into(),
        ),
        other => (format!("lower.{other:?}"), String::new()),
    };
    ClifInst {
        result: Some((result.0, ty)),
        op: clif_op,
        args: arg_ids,
        note,
    }
}

fn binary_op(bin: Binary, ty: ClifType) -> String {
    let float = matches!(ty, ClifType::F32 | ClifType::F64);
    match (bin, float) {
        (Binary::Add, true) => "fadd".into(),
        (Binary::Add, false) => "iadd".into(),
        (Binary::Sub, true) => "fsub".into(),
        (Binary::Sub, false) => "isub".into(),
        (Binary::Mul, true) => "fmul".into(),
        (Binary::Mul, false) => "imul".into(),
        (Binary::Div, true) => "fdiv".into(),
        (Binary::Div, false) => "call rt_div_int_checked".into(),
        (Binary::Rem, false) => "srem".into(),
        (Binary::Rem, true) => "frem".into(),
        (Binary::Eq, true) => "fcmp eq".into(),
        (Binary::Eq, false) => "icmp eq".into(),
        (Binary::Ne, true) => "fcmp ne".into(),
        (Binary::Ne, false) => "icmp ne".into(),
        (Binary::Lt, true) => "fcmp lt".into(),
        (Binary::Lt, false) => "icmp slt".into(),
        (Binary::Le, true) => "fcmp le".into(),
        (Binary::Le, false) => "icmp sle".into(),
        (Binary::Gt, true) => "fcmp gt".into(),
        (Binary::Gt, false) => "icmp sgt".into(),
        (Binary::Ge, true) => "fcmp ge".into(),
        (Binary::Ge, false) => "icmp sge".into(),
    }
}

fn trap_code(kind: TrapKind) -> u32 {
    match kind {
        TrapKind::ZeroDivisor => 1,
        TrapKind::TypeCheck => 2,
        TrapKind::Index => 3,
        TrapKind::Member => 4,
        TrapKind::Said(_) => 5,
    }
}

fn format_val_list(vals: &[Value]) -> String {
    let mut out = String::new();
    for (i, v) in vals.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = write!(&mut out, "v{}", v.0);
    }
    out
}

/// Print a [`ClifModule`] in canonical Cranelift text format.
pub fn print_clif(module: &ClifModule) -> String {
    let mut out = String::new();
    for sym in &module.runtime_imports {
        let _ = writeln!(&mut out, "import {sym}");
    }
    for host in &module.host_imports {
        let _ = writeln!(&mut out, "import host.{host}");
    }
    if !module.runtime_imports.is_empty() || !module.host_imports.is_empty() {
        out.push('\n');
    }
    for func in &module.functions {
        let params = func
            .params
            .iter()
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            &mut out,
            "function %{}({}) -> {} system_v {{",
            func.symbol,
            params,
            func.result.text()
        );
        for block in &func.blocks {
            let bparams = block
                .params
                .iter()
                .map(|(v, ty)| format!("v{v}: {}", ty.text()))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(&mut out, "block{}({bparams}):", block.id);
            for inst in &block.insts {
                let args = inst
                    .args
                    .iter()
                    .map(|a| format!("v{a}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                if let Some((v, ty)) = inst.result {
                    let _ = write!(&mut out, "    v{v}: {} = {}", ty.text(), inst.op);
                } else {
                    let _ = write!(&mut out, "    {}", inst.op);
                }
                if !args.is_empty() {
                    let _ = write!(&mut out, " {args}");
                }
                if !inst.note.is_empty() {
                    let _ = write!(&mut out, " ; {}", inst.note);
                }
                out.push('\n');
            }
            let _ = writeln!(&mut out, "    {}", block.terminator);
        }
        out.push_str("}\n\n");
    }
    out
}
