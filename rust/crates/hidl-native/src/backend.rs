//! Cranelift `0.138` MIR → CLIF lowering, shared by the JIT ([`mod@crate::jit`])
//! and the `.hni` image compiler (`hidl-aot`).
//!
//! [`crate::plan`] decides which functions compile and what every value holds.
//! Numbers, booleans and vector lanes live in registers, a `quat` in one vector
//! register and a `mat4` in four ([`spatial`]). A buffer is its
//! handle plus address and length, a class instance its handle plus the
//! address of its slots, a typed list its handle plus the address and number
//! of its elements, an enum its tag plus payload words. Fields, elements and
//! globals are read and written in place after one tag or bounds check;
//! whatever fails the check goes through a helper of [`crate::rt`] that
//! applies the interpreter's rules (I1). A value without a type is the number of
//! a register of the interpreter ([`dynamic`]).
//!
//! A compiled function returns a status word before its results. A fault never
//! executes a hardware trap: it returns the number of its site, and every
//! caller returns as soon as a callee reports one (I4).

use crate::NativeError;
use crate::clif::mangle_symbol;
use crate::joins::Join;
use crate::plan::{
    Dynamic, Exit, FnPlan, Intrinsic, Kind, ModulePlan, Operand, Recipe, RecordRecipe, Route, Ty,
    arithmetic, intrinsic, kept_in_words, lanes, math as math_of, moves, product,
    reverse_postorder,
};
use crate::routes::{self, Path, Paths};
use crate::rt::{
    self, BOUND, Bound, FaultSite, GLOBAL, HANDLE, ITEM, NO_REGISTER, SLOT, SLOT_VALUE, Signature,
    Tables, Why, field, inline_layout, object_tag, pack_ty,
};
use cranelift_codegen::ir::{
    self, AbiParam, AliasRegionData, Block as ClifBlock, BlockArg, InstBuilder, MemFlagsData,
    Type as ClifType, Value as V,
    condcodes::{FloatCC, IntCC},
    types,
};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use cranelift_module::{FuncId, Linkage, Module as CraneliftModule};
use hidl_compiler::mir::{
    Binary, Block, BufferElem, Def, Edge, Element, FnId, Function, Inst, InstData, Module, Op,
    SpatialOp, Term, TrapKind, Type as MirType, Unit, Value,
};
use hidl_compiler::{Program, Site};
use hidl_runtime::{
    Known, RECORD_TAG, SharedCase,
    vm::{CLASS_TAG, Stop},
};
use hidl_syntax::Span;
use smallvec::{SmallVec, smallvec};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::mem::offset_of;

mod dynamic;
mod exits;
mod floats;
mod lists;
mod named;
pub(crate) mod math;
mod spatial;

pub use crate::rt::{JitContext, runtime_symbol_table};

/// Settings every tier compiles with, so the same MIR gives the same bits.
pub fn compiler_flags() -> Result<cranelift_codegen::settings::Flags, String> {
    use cranelift_codegen::settings::{self, Configurable};
    let mut flags = settings::builder();
    for (name, value) in [
        ("use_colocated_libcalls", "false"),
        ("is_pic", "false"),
        ("opt_level", "speed"),
        // Scripts see one NaN (H1), which `floats` takes care of.
        ("enable_nan_canonicalization", "false"),
        ("enable_probestack", "true"),
        ("probestack_strategy", "inline"),
    ] {
        flags.set(name, value).map_err(|e| e.to_string())?;
    }
    Ok(settings::Flags::new(flags))
}

/// Which functions were compiled, and why the others were not.
#[derive(Clone, Debug, Default)]
pub struct Eligibility {
    pub compiled: BTreeSet<FnId>,
    /// Functions with at least one loop compiled to SIMD lanes.
    pub simd: BTreeSet<FnId>,
    pub rejected: BTreeMap<FnId, String>,
}

/// Decide which functions the native tiers compile.
pub fn eligibility(program: &Program) -> Eligibility {
    let plan = ModulePlan::new(program);
    Eligibility {
        compiled: plan.functions.keys().copied().collect(),
        simd: BTreeSet::new(),
        rejected: plan.rejected,
    }
}

/// Result of compiling a program: the callable symbols and what a caller needs
/// to know to call them.
pub struct Compiled {
    /// Uniform wrappers with the signature [`crate::rt::Entry`].
    pub entries: BTreeMap<FnId, FuncId>,
    pub tables: Tables,
    pub eligibility: Eligibility,
}

const PTR: ClifType = types::I64;

/// Memory compiled code knows not to overlap. The ids also name the same
/// memory across functions, which the inliner relies on.
#[derive(Clone, Copy)]
enum Region {
    Context,
    Buffer(BufferElem),
    /// Tag bytes of slots; inline stores never change one.
    SlotTag,
    Slot(u32, u16),
    GlobalTag,
    Global(u32),
    /// Tag bytes of list elements; inline stores never change one.
    ItemTag,
    Item,
    /// Records, which nothing writes to.
    Record,
    /// The table of known slots, which only helpers write to.
    Known,
    /// How often each block was entered.
    Counts,
}
impl Region {
    fn id(self) -> u32 {
        match self {
            Self::Context => 1,
            Self::SlotTag => 2,
            Self::GlobalTag => 3,
            Self::Buffer(e) => 4 + e as u32,
            Self::ItemTag => 8,
            Self::Item => 9,
            Self::Record => 10,
            Self::Known => 11,
            Self::Counts => 12,
            Self::Slot(class, slot) => 1 << 31 | class << 8 | u32::from(slot),
            Self::Global(g) => 1 << 30 | g,
        }
    }
}

/// Registers a value occupies in a signature or block parameter list.
fn abi(ty: Ty, nullable: bool, plan: &ModulePlan, out: &mut Vec<ClifType>) {
    if nullable {
        out.push(types::I8);
    }
    match ty {
        Ty::Int | Ty::Any => out.push(types::I64),
        Ty::Bool => out.push(types::I8),
        Ty::F32 => out.push(types::F32),
        Ty::F64 | Ty::Angle => out.push(types::F64),
        Ty::Vec(n) => out.extend(std::iter::repeat_n(types::F32, n.into())),
        Ty::Quat => out.push(types::F32X4),
        Ty::Mat4 => out.extend([types::F32X4; 4]),
        Ty::Buf(_) | Ty::List(_) => out.extend([types::I64, types::I32, PTR, types::I64]),
        Ty::Class(_) | Ty::Record(_) => out.extend([types::I64, types::I32, PTR]),
        Ty::Enum(e) => {
            let words = plan.layouts.enums[e as usize].as_ref().expect("planned");
            out.extend(std::iter::repeat_n(types::I64, 1 + words.words));
        }
    }
}

/// Results that travel in integer registers. ARM64 has six of them for a call,
/// x86-64 eight.
const INT_RESULTS: usize = 6;

/// What a function gives back, status and steps first, as its values are.
fn results(f: &FnPlan, plan: &ModulePlan) -> Vec<ClifType> {
    let mut results = vec![types::I64; 1 + usize::from(plan.steps)];
    if let Some((ty, nullable)) = f.result {
        abi(ty, nullable, plan, &mut results);
    }
    results
}
/// [`results`] as they travel. The last words of a large one use float registers.
fn carried(mut results: Vec<ClifType>) -> Vec<ClifType> {
    let ints = results.iter().filter(|ty| ty.is_int()).count();
    let words = results.iter_mut().rev().filter(|ty| **ty == types::I64);
    words.take(ints.saturating_sub(INT_RESULTS)).for_each(|ty| *ty = types::F64);
    results
}

fn signature<M: CraneliftModule>(module: &M, f: &FnPlan, plan: &ModulePlan) -> ir::Signature {
    let mut sig = module.make_signature();
    // Several results travel in registers.
    sig.call_conv = CallConv::Tail;
    let mut params = vec![PTR, types::I64];
    if plan.steps {
        // Steps so far, which the callee also gives back.
        params.push(types::I64);
    }
    for &ty in f.params.iter().chain(&f.captured) {
        abi(ty, false, plan, &mut params);
    }
    sig.params = params.into_iter().map(AbiParam::new).collect();
    let results = carried(results(f, plan)).into_iter();
    sig.returns = results.map(AbiParam::new).collect();
    sig
}

/// CLIF instructions a callee may have to be copied into its caller.
const INLINE_LIMIT: usize = 220;
/// Size past which a caller takes no more copies.
const CALLER_LIMIT: usize = 6000;

struct Inliner<'a> {
    bodies: &'a BTreeMap<u32, ir::Function>,
    size: usize,
}
impl cranelift_codegen::inline::Inline for Inliner<'_> {
    fn inline(
        &mut self,
        caller: &ir::Function,
        _: ir::Inst,
        _: ir::Opcode,
        callee: ir::FuncRef,
        _: &[V],
    ) -> cranelift_codegen::inline::InlineCommand<'_> {
        use cranelift_codegen::inline::InlineCommand;
        let ir::ExternalName::User(name) = caller.dfg.ext_funcs[callee].name else {
            return InlineCommand::KeepCall;
        };
        let index = caller.params.user_named_funcs()[name].index;
        match self.bodies.get(&index) {
            Some(body) if self.size + body.dfg.num_insts() <= CALLER_LIMIT => {
                self.size += body.dfg.num_insts();
                InlineCommand::Inline {
                    callee: Cow::Borrowed(body),
                    visit_callee: false,
                }
            }
            _ => InlineCommand::KeepCall,
        }
    }
}

/// Callees before callers, except around a cycle.
fn call_order(plan: &ModulePlan) -> Vec<FnId> {
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for &root in plan.functions.keys() {
        let mut stack = vec![(root, false)];
        while let Some((id, done)) = stack.pop() {
            if done {
                order.push(id);
            } else if seen.insert(id) {
                stack.push((id, true));
                let calls = &plan.functions[&id].calls;
                stack.extend(calls.iter().map(|&c| (c, false)));
            }
        }
    }
    order
}

/// Compile every function that can be, plus its entry wrapper, into `module`.
pub fn compile<M: CraneliftModule>(
    module: &mut M,
    program: &Program,
) -> Result<Compiled, NativeError> {
    compile_as(module, program, false, &Stop::default())
}
/// [`compile`], or the same with code that counts how often it enters each
/// block. Gives up with [`NativeError::Stopped`] soon after `stop` is set.
pub fn compile_as<M: CraneliftModule>(
    module: &mut M,
    program: &Program,
    counting: bool,
    stop: &Stop,
) -> Result<Compiled, NativeError> {
    let go_on = || if stop.is_set() { Err(NativeError::Stopped) } else { Ok(()) };
    let emit = |what: &str, name: &str, e: &dyn std::fmt::Display| {
        NativeError::Emit(format!("{what} {name}: {e}"))
    };
    const PLANNING: usize = 0;
    const LOWERING: usize = 1;
    const CRANELIFT: usize = 2;
    let mut turns = hidl_compiler::phases::Turns::new(["planning", "lowering", "cranelift"]);
    let mut plan = ModulePlan::new(program);
    go_on()?;
    plan.blocks = counting.then(|| hidl_runtime::vm::block_offsets(program));
    plan.steps |= counting;
    let order = call_order(&plan);
    go_on()?;
    plan.find_bounds(program, &order);
    go_on()?;
    let mir = program.mir();
    let mut ids = BTreeMap::new();
    for (&id, f) in &plan.functions {
        let sym = mangle_symbol(id, &plan.body(mir, id).name);
        let sig = signature(module, f, &plan);
        let body = module
            .declare_function(&sym, Linkage::Local, &sig)
            .map_err(|e| emit("declare", &sym, &e))?;
        ids.insert(id, body);
    }
    let mut fb = FunctionBuilderContext::new();
    let mut sites = BTreeMap::new();
    let mut simd = BTreeSet::new();
    let mut calls = Vec::new();
    let mut literals = Vec::new();
    let mut makings = Vec::new();
    let mut makes = Vec::new();
    let mut dynamics = Vec::new();
    let mut routes = Vec::new();
    let mut exits = ExitTable::default();
    let mut helpers = BTreeMap::new();
    // Bodies small enough to copy, by module function index.
    let mut bodies: BTreeMap<u32, ir::Function> = BTreeMap::new();
    let mut entries = BTreeMap::new();
    turns.was(PLANNING);
    for id in order {
        go_on()?;
        let f = plan.body(mir, id);
        let mut ctx = module.make_context();
        ctx.func.signature = signature(module, &plan.functions[&id], &plan);
        ctx.func.name = ir::UserFuncName::user(0, ids[&id].as_u32());
        let mut table = Vec::new();
        let lanes = Lower::function(
            module,
            &mut ctx.func,
            &mut fb,
            &plan,
            program,
            id,
            &ids,
            &mut helpers,
            &mut table,
            &mut calls,
            &mut literals,
            &mut makings,
            &mut makes,
            &mut dynamics,
            &mut routes,
            &mut exits,
        )?;
        if lanes {
            simd.insert(id);
        }
        turns.was(LOWERING);
        let size = ctx.func.dfg.num_insts();
        ctx.inline(Inliner {
            bodies: &bodies,
            size,
        })
        .map_err(|e| emit("inline into", &f.name, &e))?;
        let recursive = plan.functions[&id].calls.contains(&id);
        if ctx.func.dfg.num_insts() <= INLINE_LIMIT && !recursive {
            bodies.insert(ids[&id].as_u32(), ctx.func.clone());
        }
        module
            .define_function(ids[&id], &mut ctx)
            .map_err(|e| emit("define", &f.name, &format!("{e:?}")))?;
        module.clear_context(&mut ctx);
        sites.insert(id, table);
        turns.was(CRANELIFT);

        let sym = format!("{}$entry", mangle_symbol(id, &f.name));
        let mut ctx = module.make_context();
        ctx.func.signature.params = vec![AbiParam::new(PTR); 4];
        ctx.func.signature.returns = vec![AbiParam::new(types::I64)];
        let entry = module
            .declare_function(&sym, Linkage::Export, &ctx.func.signature)
            .map_err(|e| emit("declare", &sym, &e))?;
        lower_entry(module, &mut ctx.func, &mut fb, &plan, id, ids[&id]);
        turns.was(LOWERING);
        module
            .define_function(entry, &mut ctx)
            .map_err(|e| emit("define", &sym, &e))?;
        module.clear_context(&mut ctx);
        entries.insert(id, entry);
        turns.was(CRANELIFT);
    }
    // Counting code does not say who made something, so every way into a
    // function has to agree with the others on that.
    let mut made: BTreeMap<(FnId, u32), bool> = BTreeMap::new();
    let mut apart = BTreeSet::new();
    for (id, of) in makes {
        let source = plan.source(id);
        let known = |&(pc, own): &(u32, bool)| made.get(&(source, pc)).is_none_or(|&m| m == own);
        if plan.joins.contains_key(&id) && !of.iter().all(known) {
            apart.insert(id);
            continue;
        }
        made.extend(of.into_iter().map(|(pc, own)| ((source, pc), own)));
    }
    let makes = made.into_iter().filter_map(|(at, own)| own.then_some(at)).collect();
    let joins = plan.joins.iter().filter(|(id, _)| !apart.contains(id));
    let joins = joins.map(|(&id, join)| {
        let entry = program.entry(join.function).expect("a function of the program");
        rt::JoinEntry {
            function: join.function,
            pc: join.pc,
            id,
            takes: join.takes.iter().map(|v| entry.homes[v.0 as usize]).collect(),
            cells: join.body.captures.len(),
        }
    });
    let joins = joins.collect();
    let signatures = plan.functions.iter().map(|(&id, f)| {
        // The interpreter's registers hold the cells as well.
        let (mut params, mut captured) = (f.params.clone(), f.captured.clone());
        if plan.joins.contains_key(&id) {
            params.append(&mut captured);
        }
        let signature = Signature {
            params,
            captured,
            result: f.result,
            steps: plan.bounds.get(&id).copied().unwrap_or(0),
            math: f.math,
        };
        (id, signature)
    });
    Ok(Compiled {
        entries,
        tables: Tables {
            signatures: signatures.collect(),
            sites,
            calls,
            literals,
            makings,
            dynamics,
            routes,
            exits: exits.exits,
            exit_words: exits.words,
            uses_core: plan.uses_core,
            counts: plan.blocks.is_some(),
            makes,
            joins,
        },
        eligibility: Eligibility {
            compiled: plan
                .functions
                .keys()
                .copied()
                .filter(|id| !plan.joins.contains_key(id))
                .collect(),
            simd,
            rejected: plan.rejected,
        },
    })
}

/// Bytes a value takes in the word form of [`crate::rt`].
fn word_bytes(ty: Ty, plan: &ModulePlan) -> i32 {
    8 * plan.layouts.words(ty) as i32
}
/// Offsets of the registers of `ty` inside its words.
fn word_offsets(ty: Ty, plan: &ModulePlan) -> Vec<i32> {
    match ty {
        Ty::Vec(n) => (0..i32::from(n)).map(|i| i * 4).collect(),
        Ty::Quat => vec![0],
        Ty::Mat4 => vec![0, 16, 32, 48],
        _ => (0..word_bytes(ty, plan) / 8).map(|i| i * 8).collect(),
    }
}

/// Unpack the argument words, call the body, pack its results.
fn lower_entry<M: CraneliftModule>(
    module: &mut M,
    func: &mut ir::Function,
    fb: &mut FunctionBuilderContext,
    plan: &ModulePlan,
    id: FnId,
    body: FuncId,
) {
    let config = module.target_config();
    let f = &plan.functions[&id];
    let mut b = FunctionBuilder::new(func, fb);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    let [cx, input, output, depth] = b.block_params(block)[..] else {
        unreachable!("declared with four parameters")
    };
    // Words are aligned for a word, not for a vector.
    let flags = MemFlagsData::trusted().with_aligned(false);
    let mut args = vec![cx, depth];
    if plan.steps {
        args.push(b.ins().load(types::I64, flags, cx, field::STEPS));
    }
    let mut at = 0;
    for &ty in f.params.iter().chain(&f.captured) {
        let mut regs = Vec::new();
        abi(ty, false, plan, &mut regs);
        for (reg, offset) in regs.into_iter().zip(word_offsets(ty, plan)) {
            args.push(b.ins().load(reg, flags, input, at + offset));
        }
        at += word_bytes(ty, plan);
    }
    let callee = module.declare_func_in_func(body, b.func);
    let call = b.ins().call(callee, &args);
    let results = b.inst_results(call).to_vec();
    if plan.steps {
        b.ins().store(flags, results[1], cx, field::STEPS);
    }
    if let Some((ty, nullable)) = f.result {
        let mut regs = &results[1 + usize::from(plan.steps)..];
        let mut at = 0;
        if nullable {
            let wide = b.ins().uextend(types::I64, regs[0]);
            b.ins().store(flags, wide, output, 0);
            regs = &regs[1..];
            at = 8;
        }
        for (&v, offset) in regs.iter().zip(word_offsets(ty, plan)) {
            b.ins().store(flags, v, output, at + offset);
        }
    }
    b.ins().return_(&[results[0]]);
    b.seal_all_blocks();
    b.finalize(config);
}

type Lanes = SmallVec<[V; 6]>;

/// The registers of one value. Addresses are variables: they change when the
/// interpreter ran and they had to be looked up again.
#[derive(Clone, Debug)]
enum Regs {
    /// Null, functions and `core` members need no register.
    None,
    One(V),
    /// Vector lanes, the columns of a `mat4`, or an enum's tag and payload words.
    Many(Lanes),
    /// A buffer or a typed list.
    Buf {
        key: V,
        branch: V,
        ptr: Variable,
        len: Variable,
    },
    /// A class instance or a record.
    Class {
        key: V,
        branch: V,
        ptr: Variable,
    },
}
#[derive(Clone, Debug)]
struct Val {
    regs: Regs,
    /// One when the value is null, for kinds that carry the question along.
    null: Option<V>,
}
impl Val {
    const NONE: Self = Self {
        regs: Regs::None,
        null: None,
    };
    fn one(v: V) -> Self {
        Self {
            regs: Regs::One(v),
            null: None,
        }
    }
    fn many(v: Lanes) -> Self {
        Self {
            regs: Regs::Many(v),
            null: None,
        }
    }
    fn reg(&self) -> V {
        match self.regs {
            Regs::One(v) => v,
            _ => unreachable!("planned as one register"),
        }
    }
    fn all(&self) -> &[V] {
        match &self.regs {
            Regs::Many(v) => v,
            _ => unreachable!("planned as lanes"),
        }
    }
}

/// The exits of all functions, and the words of the largest.
#[derive(Default)]
struct ExitTable {
    exits: Vec<Exit>,
    words: usize,
}

struct Lower<'a, 'b, M: CraneliftModule> {
    b: FunctionBuilder<'b>,
    module: &'a mut M,
    plan: &'a ModulePlan,
    me: &'a FnPlan,
    program: &'a Program,
    mir: &'a Module,
    f: &'a Function,
    id: FnId,
    /// The function of the program this is, or a way into the middle of.
    source: FnId,
    join: Option<&'a Join>,
    ids: &'a BTreeMap<FnId, FuncId>,
    helpers: &'a mut BTreeMap<&'static str, FuncId>,
    sites: &'a mut Vec<FaultSite>,
    calls: &'a mut Vec<Recipe>,
    literals: &'a mut Vec<RecordRecipe>,
    makings: &'a mut Vec<crate::making::Recipe>,
    dynamics: &'a mut Vec<Dynamic>,
    routes: &'a mut Vec<Route>,
    paths: Paths,
    exit_table: &'a mut ExitTable,
    /// Outside Release.
    exits: Option<exits::Exits>,
    /// Interpreter registers of this frame, for values without a type.
    window: dynamic::Window,
    cx: V,
    depth: V,
    /// Whether another call would exceed the depth or the stack, in functions
    /// with a call.
    too_deep: Option<V>,
    /// Address of the cancellation flag, in functions with a loop.
    cancel: Option<V>,
    /// Address of the flag a debugger pauses with, in functions with a loop of
    /// a program that has one.
    attention: Option<V>,
    /// Up to how many steps a loop runs before it looks at the flags and at the limit again. In functions with a loop
    /// that [`Lower::is_quiet`].
    look: Option<Variable>,
    blocks: BTreeMap<Block, ClifBlock>,
    /// Position in reverse postorder; an edge to a smaller one goes back.
    order: BTreeMap<Block, usize>,
    vals: Vec<Option<Val>>,
    captured: Vec<Val>,
    /// References used after each call instruction.
    live: BTreeMap<Inst, Vec<Value>>,
    /// Predecessor blocks, for the enum case checks.
    dominator: BTreeMap<Block, Block>,
    preds: BTreeMap<Block, Vec<Block>>,
    /// Values without a type whose type was checked, with the block and the
    /// check.
    checked: Vec<(Value, Block, Inst)>,
    /// What the host gave to the instance, where compiled code found it already.
    given: Vec<named::Given>,
    /// The blocks of each loop.
    loops: Vec<BTreeSet<Block>>,
    /// See [`floats::loose_values`].
    loose: Vec<bool>,
    simd: bool,
}

type Lowered<T> = Result<T, NativeError>;

impl<M: CraneliftModule> Lower<'_, '_, M> {
    #[allow(clippy::too_many_arguments)]
    fn function(
        module: &mut M,
        func: &mut ir::Function,
        fb: &mut FunctionBuilderContext,
        plan: &ModulePlan,
        program: &Program,
        id: FnId,
        ids: &BTreeMap<FnId, FuncId>,
        helpers: &mut BTreeMap<&'static str, FuncId>,
        sites: &mut Vec<FaultSite>,
        calls: &mut Vec<Recipe>,
        literals: &mut Vec<RecordRecipe>,
        makings: &mut Vec<crate::making::Recipe>,
        makes: &mut Vec<(FnId, Vec<(u32, bool)>)>,
        dynamics: &mut Vec<Dynamic>,
        routes: &mut Vec<Route>,
        exit_table: &mut ExitTable,
    ) -> Lowered<bool> {
        let config = module.target_config();
        let mir = program.mir();
        let f = plan.body(mir, id);
        let me = &plan.functions[&id];
        let order = reverse_postorder(f);
        let preds = predecessors(f, &order);
        let mut b = FunctionBuilder::new(func, fb);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let params = b.block_params(entry).to_vec();
        let mut low = Lower {
            b,
            module,
            plan,
            me,
            program,
            mir,
            f,
            id,
            source: plan.source(id),
            join: plan.joins.get(&id),
            ids,
            helpers,
            sites,
            calls,
            literals,
            makings,
            dynamics,
            routes,
            paths: Paths::default(),
            exit_table,
            exits: None,
            window: dynamic::Window::default(),
            cx: params[0],
            depth: params[1],
            too_deep: None,
            cancel: None,
            attention: None,
            look: None,
            blocks: BTreeMap::new(),
            order: order.iter().enumerate().map(|(i, &b)| (b, i)).collect(),
            vals: vec![None; f.values.len()],
            captured: Vec::new(),
            live: live_references(f, me, &order),
            dominator: dominators(f, &order),
            loose: floats::loose_values(program.mir(), f, me, &order, &preds),
            loops: loops(f, &order, &preds),
            preds,
            checked: Vec::new(),
            given: Vec::new(),
            simd: false,
        };
        let mut rest = &params[2..];
        let mut steps = None;
        if plan.steps {
            steps = Some(rest[0]);
            rest = &rest[1..];
        } else if low.join.is_some() {
            // Whoever comes this way wants to know whether it went far.
            steps = Some(low.context(types::I64, field::STEPS));
        }
        low.open_exits(steps);
        low.paths = routes::find(f, me, &order, &me.shown, |i| low.passes(i));
        low.paths.named.retain(|&i| match &f.insts[i].op {
            Op::Effect(name) => mir.host_functions.contains(name),
            _ => false,
        });
        if plan.blocks.is_some() {
            makes.push((id, low.makes().collect()));
        }
        low.prologue(rest, &order);
        for &block in &order {
            low.block(block)?;
        }
        low.close_exits();
        low.size_window();
        let Lower { mut b, simd, .. } = low;
        b.seal_all_blocks();
        b.finalize(config);
        Ok(simd)
    }

    // ---- memory -----------------------------------------------------------

    fn flags(&mut self, region: Region) -> MemFlagsData {
        let id = self.b.func.dfg.alias_regions.insert(AliasRegionData {
            user_id: region.id(),
            description: Default::default(),
        });
        let flags = MemFlagsData::trusted().with_alias_region(Some(id));
        match region {
            // Script buffers are byte vectors with no alignment promise.
            Region::Buffer(_) => flags.with_aligned(false),
            _ => flags,
        }
    }
    fn context(&mut self, ty: ClifType, offset: i32) -> V {
        let flags = self.flags(Region::Context).with_aligned(!ty.is_vector());
        self.b.ins().load(ty, flags, self.cx, offset)
    }
    /// A context field that never changes during a call.
    fn constant(&mut self, ty: ClifType, offset: i32) -> V {
        let flags = MemFlagsData::trusted()
            .with_readonly(true)
            .with_can_move(true);
        self.b.ins().load(ty, flags, self.cx, offset)
    }
    fn set_context(&mut self, v: V, offset: i32) {
        let vector = self.b.func.dfg.value_type(v).is_vector();
        let flags = self.flags(Region::Context).with_aligned(!vector);
        self.b.ins().store(flags, v, self.cx, offset);
    }
    /// Note that a block was entered `times` times more, in code that counts.
    fn count_block(&mut self, block: Block, times: impl FnOnce(&mut Self) -> V) {
        let Some(offsets) = &self.plan.blocks else {
            return;
        };
        // The rest of a block counts as the whole of it.
        let block = match self.join {
            Some(_) if block == Block(0) => return,
            Some(join) if block == join.start => join.rest.0,
            _ => block,
        };
        let at = offsets[self.source.0 as usize] + block.0;
        let times = times(self);
        self.count_at(at, times);
    }
    /// The same for a block of a function whose work is done in this one.
    fn count_entry(&mut self, target: FnId, block: u32) {
        if let Some(offsets) = &self.plan.blocks {
            let at = offsets[target.0 as usize] + block;
            let once = self.iconst(1);
            self.count_at(at, once);
        }
    }
    fn count_at(&mut self, at: u32, times: V) {
        let at = at as i32 * 8;
        let counts = self.constant(PTR, field::COUNTS);
        let flags = self.flags(Region::Counts);
        let n = self.b.ins().load(types::I64, flags, counts, at);
        let n = self.b.ins().iadd(n, times);
        self.b.ins().store(flags, n, counts, at);
    }
    /// A result as the caller or the callee has it, see [`carried`].
    fn carry(&mut self, v: V, ty: ClifType) -> V {
        match self.b.func.dfg.value_type(v) == ty {
            true => v,
            false => self.b.ins().bitcast(ty, MemFlagsData::new(), v),
        }
    }
    fn iconst(&mut self, n: i64) -> V {
        self.b.ins().iconst(types::I64, n)
    }

    // ---- faults -----------------------------------------------------------

    fn leave(&mut self, status: V) {
        let returns = self.b.func.signature.returns.clone();
        let mut out = vec![status];
        for r in &returns[1..] {
            out.push(zero(&mut self.b, r.value_type));
        }
        self.b.ins().return_(&out);
    }
    /// End the current block with a fault.
    fn fault(&mut self, why: Why, span: Span) {
        if let Some(to) = self.exit() {
            self.b.ins().jump(to, &[]);
            return;
        }
        let site = self.sites.len() as u64;
        self.sites.push(FaultSite {
            site: Site {
                file: self.f.source.0 as usize,
                span,
            },
            why,
        });
        let word = 1 | (u64::from(self.id.0) & 0xff_ffff) << 8 | site << 32;
        let word = self.iconst(word as i64);
        self.leave(word);
    }
    /// What is rarely gone through, with every block it needs. One of them left
    /// between the others makes compiled code jump over it each time.
    fn aside<T>(&mut self, rare: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.b.func.dfg.num_blocks();
        let out = rare(self);
        for block in before..self.b.func.dfg.num_blocks() {
            self.b.set_cold_block(ClifBlock::from_u32(block as u32));
        }
        out
    }
    /// Continue in a new block unless `cond` holds.
    fn fault_if(&mut self, cond: V, why: Why, span: Span) {
        if self.exit_if(cond) {
            return;
        }
        let (bad, ok) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(bad);
        self.b.ins().brif(cond, bad, &[], ok, &[]);
        self.b.switch_to_block(bad);
        self.fault(why, span);
        self.b.switch_to_block(ok);
    }
    /// Return at once if a callee did, with its status.
    fn propagate(&mut self, status: V) {
        if self.exit_if(status) {
            return;
        }
        let (bad, ok) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(bad);
        self.b.ins().brif(status, bad, &[], ok, &[]);
        self.b.switch_to_block(bad);
        self.leave(status);
        self.b.switch_to_block(ok);
    }

    // ---- helpers ----------------------------------------------------------

    fn helper(
        &mut self,
        name: &'static str,
        params: &[ClifType],
        result: ClifType,
        args: &[V],
    ) -> V {
        let id = match self.helpers.get(name) {
            Some(&id) => id,
            None => {
                let mut sig = self.module.make_signature();
                sig.params = params.iter().copied().map(AbiParam::new).collect();
                sig.returns = vec![AbiParam::new(result)];
                let id = self
                    .module
                    .declare_function(name, Linkage::Import, &sig)
                    .expect("one signature per helper");
                self.helpers.insert(name, id);
                id
            }
        };
        let callee = self.module.declare_func_in_func(id, self.b.func);
        let call = self.b.ins().call(callee, args);
        // What has the context may run a script, fill the heap or raise a flag.
        if args.first() == Some(&self.cx) {
            self.look_soon();
        }
        self.b.inst_results(call)[0]
    }
    /// A helper that reports success; a fault it raised is this site's.
    fn checked(&mut self, name: &'static str, params: &[ClifType], args: &[V], span: Span) {
        let status = self.helper(name, params, types::I64, args);
        self.fault_if(status, Why::Raised, span);
    }

    // ---- values -----------------------------------------------------------

    fn kind(&self, v: Value) -> &Kind {
        &self.me.kinds[v.0 as usize]
    }
    /// The registers of `v` with the bits the interpreter would have.
    fn val(&mut self, v: Value) -> Val {
        let mut val = self.raw(v);
        if self.loose[v.0 as usize] {
            match &mut val.regs {
                Regs::One(x) => *x = self.canonical(*x),
                Regs::Many(lanes) => {
                    if let Some(whole) = self.whole(lanes) {
                        let whole = self.canonical(whole);
                        *lanes = self.unpack(whole, lanes.len());
                        return val;
                    }
                    for x in lanes {
                        *x = self.canonical(*x);
                    }
                }
                _ => {}
            }
        }
        val
    }
    /// The registers of `v` for a reader that treats all NaNs alike.
    fn raw(&self, v: Value) -> Val {
        self.vals[v.0 as usize].clone().unwrap_or(Val::NONE)
    }
    fn var(&mut self, ty: ClifType, v: V) -> Variable {
        let var = self.b.declare_var(ty);
        self.b.def_var(var, v);
        var
    }
    /// Give the registers `abi` listed for a type their roles.
    fn build(&mut self, ty: Ty, nullable: bool, regs: &[V]) -> Val {
        let (null, regs) = if nullable {
            (Some(regs[0]), &regs[1..])
        } else {
            (None, regs)
        };
        let regs = match ty {
            Ty::Int | Ty::Bool | Ty::F32 | Ty::F64 | Ty::Angle | Ty::Quat | Ty::Any => Regs::One(regs[0]),
            Ty::Vec(_) | Ty::Mat4 | Ty::Enum(_) => Regs::Many(regs.into()),
            Ty::Buf(_) | Ty::List(_) => Regs::Buf {
                key: regs[0],
                branch: regs[1],
                ptr: self.var(PTR, regs[2]),
                len: self.var(types::I64, regs[3]),
            },
            Ty::Class(_) | Ty::Record(_) => Regs::Class {
                key: regs[0],
                branch: regs[1],
                ptr: self.var(PTR, regs[2]),
            },
        };
        Val { regs, null }
    }
    /// The reverse of [`Self::build`].
    fn flat(&mut self, v: &Val, out: &mut Vec<V>) {
        out.extend(v.null);
        match &v.regs {
            Regs::None => {}
            Regs::One(v) => out.push(*v),
            Regs::Many(v) => out.extend(v),
            Regs::Buf {
                key,
                branch,
                ptr,
                len,
            } => {
                let (ptr, len) = (self.b.use_var(*ptr), self.b.use_var(*len));
                out.extend([*key, *branch, ptr, len]);
            }
            Regs::Class { key, branch, ptr } => {
                let ptr = self.b.use_var(*ptr);
                out.extend([*key, *branch, ptr]);
            }
        }
    }
    /// The null of a type, whose other registers nobody reads.
    fn null_of(&mut self, ty: Ty, nullable: bool) -> Val {
        let mut regs = Vec::new();
        abi(ty, nullable, self.plan, &mut regs);
        let mut regs: Vec<V> = regs.into_iter().map(|t| zero(&mut self.b, t)).collect();
        match ty {
            Ty::Class(_) => regs[2] = self.constant(PTR, field::ABSENT),
            Ty::Enum(_) => regs[0] = self.iconst(-1),
            Ty::Any => regs[0] = self.iconst(NO_REGISTER),
            _ if nullable => regs[0] = self.b.ins().iconst(types::I8, 1),
            _ => {}
        }
        self.build(ty, nullable, &regs)
    }
    /// Change how a value of kind `from` carries null, as a join, parameter or
    /// result of `(ty, nullable)` wants it. Null where none may be faults.
    fn coerce(&mut self, v: Value, ty: Ty, nullable: bool, span: Span) -> Val {
        if ty == Ty::Any {
            return self.any(v, span);
        }
        let val = self.val(v);
        match *self.kind(v) {
            Kind::Null => self.null_of(ty, nullable),
            Kind::Val(_, from) => match (from, nullable) {
                (false, true) => Val {
                    null: Some(self.b.ins().iconst(types::I8, 0)),
                    ..val
                },
                (true, false) => {
                    let why = Why::Boundary {
                        expected: ty.mir(),
                        actual: MirType::Null,
                    };
                    self.present(&val, why, span)
                }
                _ => val,
            },
            _ => val,
        }
    }
    /// The value once it is known not to be null.
    fn present(&mut self, val: &Val, why: Why, span: Span) -> Val {
        if let Some(null) = val.null {
            self.fault_if(null, why, span);
        }
        Val {
            regs: val.regs.clone(),
            null: None,
        }
    }
    fn number(&mut self, v: Value, span: Span) -> (Ty, V) {
        let Kind::Val(ty, _) = *self.kind(v) else {
            unreachable!("planned as a number")
        };
        let val = self.val(v);
        (ty, self.present(&val, Why::Invalid, span).reg())
    }
    /// [`Self::number`] for what treats all NaNs alike.
    fn any_number(&mut self, v: Value, span: Span) -> (Ty, V) {
        let Kind::Val(ty, _) = *self.kind(v) else {
            unreachable!("planned as a number")
        };
        let val = self.raw(v);
        (ty, self.present(&val, Why::Invalid, span).reg())
    }
    /// Rust's `as` between number types, which the VM uses.
    fn convert(&mut self, v: V, from: Ty, to: Ty) -> V {
        let wide = matches!((from, to), (Ty::F32, Ty::F64) | (Ty::F64, Ty::F32));
        let v = self.convert_raw(v, from, to);
        if wide { self.canonical(v) } else { v }
    }
    fn convert_raw(&mut self, v: V, from: Ty, to: Ty) -> V {
        let b = &mut self.b;
        match (from, to) {
            (Ty::Int, Ty::F32) => b.ins().fcvt_from_sint(types::F32, v),
            (Ty::Int, Ty::F64) => b.ins().fcvt_from_sint(types::F64, v),
            (Ty::F32, Ty::F64) => b.ins().fpromote(types::F64, v),
            (Ty::F64, Ty::F32) => b.ins().fdemote(types::F32, v),
            (Ty::F32 | Ty::F64, Ty::Int) => b.ins().fcvt_to_sint_sat(types::I64, v),
            _ => v,
        }
    }

    // ---- word buffer ------------------------------------------------------

    fn words(&mut self, ty: Ty, nullable: bool, at: &mut i32) -> Val {
        let mut regs = Vec::new();
        let start = *at + field::WORDS;
        let mut out = Vec::new();
        abi(ty, false, self.plan, &mut regs);
        if nullable {
            out.push(self.context(types::I8, start));
            *at += 8;
        }
        let start = *at + field::WORDS;
        for (reg, offset) in regs.into_iter().zip(word_offsets(ty, self.plan)) {
            out.push(self.context(reg, start + offset));
        }
        *at += word_bytes(ty, self.plan);
        self.build(ty, nullable, &out)
    }
    fn set_words(&mut self, val: &Val, ty: Ty, at: &mut i32) {
        let mut regs = Vec::new();
        if let Some(null) = val.null {
            let wide = self.b.ins().uextend(types::I64, null);
            self.set_context(wide, *at + field::WORDS);
            *at += 8;
        }
        let plain = Val {
            regs: val.regs.clone(),
            null: None,
        };
        self.flat(&plain, &mut regs);
        let start = *at + field::WORDS;
        for (v, offset) in regs.into_iter().zip(word_offsets(ty, self.plan)) {
            self.set_context(v, start + offset);
        }
        *at += word_bytes(ty, self.plan);
    }
    /// Pack one enum payload into its words.
    fn payload_words(&mut self, val: &Val, ty: Ty) -> Lanes {
        let bits = |b: &mut FunctionBuilder<'_>, v: V| {
            let low = b.ins().bitcast(types::I32, MemFlagsData::new(), v);
            b.ins().uextend(types::I64, low)
        };
        let b = &mut self.b;
        match ty {
            Ty::Bool => smallvec![b.ins().uextend(types::I64, val.reg())],
            Ty::F32 => smallvec![bits(b, val.reg())],
            Ty::F64 | Ty::Angle => {
                smallvec![b.ins().bitcast(types::I64, MemFlagsData::new(), val.reg())]
            }
            Ty::Quat => {
                let flags = MemFlagsData::new().with_endianness(ir::Endianness::Little);
                let pairs = b.ins().bitcast(types::I64X2, flags, val.reg());
                smallvec![b.ins().extractlane(pairs, 0), b.ins().extractlane(pairs, 1)]
            }
            Ty::Vec(_) => val
                .all()
                .chunks(2)
                .map(|pair| {
                    let low = bits(b, pair[0]);
                    match pair.get(1) {
                        Some(&v) => {
                            let high = bits(b, v);
                            let high = b.ins().ishl_imm_u(high, 32);
                            b.ins().bor(low, high)
                        }
                        None => low,
                    }
                })
                .collect(),
            _ => smallvec![val.reg()],
        }
    }
    fn payload_value(&mut self, words: &[V], ty: Ty) -> Val {
        let float = |b: &mut FunctionBuilder<'_>, v: V| {
            let low = b.ins().ireduce(types::I32, v);
            b.ins().bitcast(types::F32, MemFlagsData::new(), low)
        };
        let b = &mut self.b;
        Val::one(match ty {
            Ty::Bool => b.ins().ireduce(types::I8, words[0]),
            Ty::F32 => float(b, words[0]),
            Ty::F64 | Ty::Angle => b.ins().bitcast(types::F64, MemFlagsData::new(), words[0]),
            Ty::Quat => {
                let low = b.ins().scalar_to_vector(types::I64X2, words[0]);
                let pairs = b.ins().insertlane(low, words[1], 1);
                let flags = MemFlagsData::new().with_endianness(ir::Endianness::Little);
                b.ins().bitcast(types::F32X4, flags, pairs)
            }
            Ty::Vec(n) => {
                let lanes = (0..usize::from(n)).map(|i| {
                    let word = words[i / 2];
                    let word = if i % 2 == 1 {
                        b.ins().ushr_imm_u(word, 32)
                    } else {
                        word
                    };
                    float(b, word)
                });
                return Val::many(lanes.collect());
            }
            _ => words[0],
        })
    }

    // ---- control flow -----------------------------------------------------

    fn prologue(&mut self, params: &[V], order: &[Block]) {
        for &block in order {
            let clif = self.b.create_block();
            self.blocks.insert(block, clif);
        }
        let calls = order.iter().any(|&b| {
            self.f.blocks[b].insts.iter().any(|&i| {
                matches!(
                    self.f.insts[i].op,
                    Op::Call | Op::CallDyn | Op::CallStatic { .. }
                )
            })
        });
        // Tested before every call, where the interpreter reports it too.
        if calls {
            let max = self.constant(types::I64, field::MAX_DEPTH);
            let next = self.b.ins().iadd_imm_s(self.depth, 1);
            let over = self
                .b
                .ins()
                .icmp(IntCC::UnsignedGreaterThanOrEqual, next, max);
            let sp = self.b.ins().get_stack_pointer(PTR);
            let limit = self.constant(types::I64, field::STACK_LIMIT);
            let short = self.b.ins().icmp(IntCC::UnsignedLessThan, sp, limit);
            self.too_deep = Some(self.b.ins().bor(over, short));
        }
        let back = order.iter().any(|b| {
            let end = self.f.blocks[*b].end.as_ref();
            end.is_some_and(|e| {
                e.term
                    .edges()
                    .iter()
                    .any(|e| self.order[&e.target] <= self.order[b])
            })
        });
        if back {
            self.cancel = Some(self.constant(PTR, field::CANCEL));
            if self.program.symbols().is_some() {
                self.attention = Some(self.constant(PTR, field::ATTENTION));
            }
            if self.plan.steps && self.loops.iter().any(|blocks| self.is_quiet(blocks)) {
                let now = self.iconst(0);
                self.look = Some(self.var(types::I64, now));
            }
        }
        self.open_window();
        let mut at = 0;
        let mut take = |low: &mut Self, ty: Ty| {
            let mut regs = Vec::new();
            abi(ty, false, low.plan, &mut regs);
            let val = low.build(ty, false, &params[at..at + regs.len()]);
            at += regs.len();
            val
        };
        let mut args = Vec::new();
        for &ty in &self.me.params {
            args.push(take(self, ty));
        }
        for &ty in &self.me.captured {
            let val = take(self, ty);
            self.captured.push(val);
        }
        let entry = &self.f.blocks[Block(0)];
        if self.preds.get(&Block(0)).is_some_and(|p| !p.is_empty()) {
            // A loop back to the entry block needs its parameters as joins.
            for &p in &entry.params {
                self.declare_param(Block(0), p);
            }
            let mut regs = Vec::new();
            for (&p, val) in entry.params.iter().zip(&args) {
                if let Kind::Val(Ty::Any, _) = self.kind(p) {
                    let home = self.home(p);
                    self.move_register(home, val.reg());
                } else {
                    self.flat(val, &mut regs);
                }
            }
            let regs: Vec<BlockArg> = regs.into_iter().map(BlockArg::Value).collect();
            self.b.ins().jump(self.blocks[&Block(0)], &regs);
        } else {
            for (&p, val) in entry.params.iter().zip(args) {
                self.vals[p.0 as usize] = Some(val);
            }
            self.b.ins().jump(self.blocks[&Block(0)], &[]);
        }
    }

    fn declare_param(&mut self, block: Block, p: Value) {
        if let Kind::Val(ty, nullable) = *self.kind(p)
            && ty != Ty::Any
        {
            let mut regs = Vec::new();
            abi(ty, nullable, self.plan, &mut regs);
            for ty in regs {
                self.b.append_block_param(self.blocks[&block], ty);
            }
        }
    }

    fn block(&mut self, block: Block) -> Lowered<()> {
        let clif = self.blocks[&block];
        let data = &self.f.blocks[block];
        let bound = block == Block(0)
            && data
                .params
                .first()
                .is_none_or(|p| self.vals[p.0 as usize].is_some());
        if block != Block(0) {
            for &p in &data.params {
                self.declare_param(block, p);
            }
        }
        self.b.switch_to_block(clif);
        if !bound {
            let regs = self.b.block_params(clif).to_vec();
            let mut at = 0;
            for &p in &data.params {
                if let Kind::Val(Ty::Any, _) = self.kind(p) {
                    self.vals[p.0 as usize] = Some(Val::one(self.home(p)));
                } else if let Kind::Val(ty, nullable) = *self.kind(p) {
                    let mut types = Vec::new();
                    abi(ty, nullable, self.plan, &mut types);
                    let val = self.build(ty, nullable, &regs[at..at + types.len()]);
                    at += types.len();
                    self.vals[p.0 as usize] = Some(val);
                }
            }
        }
        self.exits_at_block(block);
        for (at, &i) in data.insts.iter().enumerate() {
            let inst = &self.f.insts[i];
            self.exits_before(at, i);
            if inst.op == crate::leaves::END {
                let to = self.exit().expect("bodies that end like this have exits");
                self.b.ins().jump(to, &[]);
                return Ok(());
            }
            if self.paths.within.contains(&i) {
                self.exits_after(i);
                continue;
            }
            let making = self.me.making.as_ref();
            if let Some(&v) = making.and_then(|m| m.reads.get(&i)) {
                self.vals[inst.result.0 as usize] = Some(self.raw(v));
                self.exits_after(i);
                continue;
            }
            if let Some(making) = making.filter(|m| m.covers(i)) {
                self.vals[inst.result.0 as usize] = Some(Val::NONE);
                if i == making.last {
                    let made = self.make(making, inst.span);
                    self.vals[making.instance.0 as usize] = Some(made);
                }
                self.exits_after(i);
                continue;
            }
            let path = self.paths.paths.get(&i).cloned();
            let named = match &inst.op {
                Op::Effect(name) if self.paths.named.contains(&i) => self.name_host(inst, name),
                _ => false,
            };
            let mut val = match path {
                Some(path) => match self.known_type(block, i, &path) {
                    Some(val) => val,
                    None => self.route(block, i, &path),
                },
                None if named => Val::NONE,
                None if self.me.dynamic.contains(&i) => self.dynamic_inst(i, inst),
                None => self.inst(block, i, inst)?,
            };
            if let (Regs::None, Kind::Val(ty, nullable)) = (&val.regs, self.kind(inst.result)) {
                // Null where a class or enum is declared.
                val = self.null_of(*ty, *nullable);
            }
            self.vals[inst.result.0 as usize] = Some(val);
            self.exits_after(i);
        }
        let end = data.end.as_ref().expect("planned");
        let edges = end.term.edges();
        if edges
            .iter()
            .any(|e| self.order[&e.target] <= self.order[&block])
        {
            let target = edges
                .iter()
                .map(|e| e.target)
                .find(|t| self.order[t] <= self.order[&block])
                .expect("just found");
            self.look_around(block, target);
        }
        self.exits_at_end();
        match &end.term {
            Term::Jump(edge) => {
                let args = self.edge(edge, end.span);
                let enters = self.order[&edge.target] > self.order[&block];
                if !(enters && self.lane_loop(edge, &args)) {
                    let args: Vec<_> = args.into_iter().map(BlockArg::Value).collect();
                    self.b.ins().jump(self.blocks[&edge.target], &args);
                }
            }
            Term::Branch(c, [yes, no]) => {
                let cond = self.val(*c);
                let cond = self.present(&cond, Why::Invalid, end.span).reg();
                // An edge that writes registers does it in a block of its own.
                let mut between = Vec::new();
                let [(yes, yes_args), (no, no_args)] = [yes, no].map(|edge| {
                    if self.writes_registers(edge) {
                        let block = self.b.create_block();
                        between.push((block, edge));
                        return (block, Vec::new());
                    }
                    let args = self.edge(edge, end.span).into_iter();
                    (
                        self.blocks[&edge.target],
                        args.map(BlockArg::Value).collect(),
                    )
                });
                self.b.ins().brif(cond, yes, &yes_args, no, &no_args);
                for (block, edge) in between {
                    self.b.switch_to_block(block);
                    let args = self.edge(edge, end.span).into_iter();
                    let args: Vec<_> = args.map(BlockArg::Value).collect();
                    self.b.ins().jump(self.blocks[&edge.target], &args);
                }
            }
            Term::Return(v) => {
                let mut out = vec![self.iconst(0)];
                if self.plan.steps {
                    out.extend(self.steps_so_far());
                }
                if let Some((ty, nullable)) = self.me.result {
                    let val = match v {
                        Some(v) => self.coerce(*v, ty, nullable, end.span),
                        None => self.null_of(ty, nullable),
                    };
                    self.flat(&val, &mut out);
                }
                for (at, v) in out.iter_mut().enumerate() {
                    let ty = self.b.func.signature.returns[at].value_type;
                    *v = self.carry(*v, ty);
                }
                self.close_window();
                self.b.ins().return_(&out);
            }
            Term::Trap(TrapKind::Said(at)) => self.fault(Why::Said(self.mir.sentences[*at as usize].clone()), end.span),
            Term::Trap(kind) => self.fault(Why::Explicit(*kind), end.span),
        }
        Ok(())
    }

    /// Whether nothing in a loop can raise a flag, so that it needn't look at them in each turn.
    fn is_quiet(&self, blocks: &BTreeSet<Block>) -> bool {
        let loud = |&i: &Inst| {
            let op = &self.f.insts[i].op;
            self.runs_script(i)
                || self.me.dynamic.contains(&i)
                || matches!(op, Op::ListPush | Op::ListPop | Op::ListNew | Op::ListCopy | Op::BufferNew(_))
                || matches!(op, Op::Record(_) | Op::PartialRecord(..) | Op::Yield)
        };
        !blocks.iter().any(|&block| self.f.blocks[block].insts.iter().any(loud))
    }

    /// Before another turn of the loop at `header`, whose last block is `block`.
    fn look_around(&mut self, block: Block, header: Block) {
        let this = |blocks: &&BTreeSet<Block>| blocks.contains(&block) && blocks.contains(&header);
        // The innermost of those that have both.
        let within = self.loops.iter().filter(this).min_by_key(|blocks| blocks.len());
        let quiet = within.is_some_and(|blocks| self.is_quiet(blocks));
        match self.look.filter(|_| quiet) {
            Some(look) => self.look_at_times(look, |low| low.stop_if_cancelled(header)),
            None => {
                self.check_steps();
                self.stop_if_cancelled(header);
            }
        }
    }

    /// A cancelled script stops before it runs another iteration of the loop at
    /// `header`.
    fn stop_if_cancelled(&mut self, header: Block) {
        let next = &self.f.blocks[header];
        let span = match next.insts.first() {
            Some(&i) => self.f.insts[i].span,
            None => next.end.as_ref().expect("planned").span,
        };
        let mut stop = self.cancelled();
        if let Some(attention) = self.attention {
            let flags = MemFlagsData::trusted().with_volatile(true);
            let attention = self.b.ins().load(types::I8, flags, attention, 0);
            stop = self.b.ins().bor(stop, attention);
        }
        self.fault_if(stop, Why::Cancelled, span);
    }

    fn cancelled(&mut self) -> V {
        let flag = self.cancel.expect("functions with loops load it");
        let flags = MemFlagsData::trusted().with_volatile(true);
        self.b.ins().load(types::I8, flags, flag, 0)
    }

    /// The registers an edge passes to its target.
    fn edge(&mut self, edge: &Edge, span: Span) -> Vec<V> {
        let params = &self.f.blocks[edge.target].params;
        let mut regs = Vec::new();
        for (&arg, &p) in edge.args.iter().zip(params) {
            if let Kind::Val(ty, nullable) = *self.kind(p)
                && ty != Ty::Any
            {
                let val = if self.loose[p.0 as usize] {
                    self.raw(arg)
                } else {
                    self.coerce(arg, ty, nullable, span)
                };
                self.flat(&val, &mut regs);
            }
        }
        // Last, because an exit still needs what this overwrites.
        self.edge_registers(edge, span);
        regs
    }

    // ---- instructions -----------------------------------------------------

    fn inst(&mut self, block: Block, id: Inst, inst: &InstData) -> Lowered<Val> {
        let span = inst.span;
        let arg = |i: usize| inst.args[i];
        Ok(match &inst.op {
            Op::Int(n) => Val::one(self.iconst(*n)),
            Op::Bool(v) => Val::one(self.b.ins().iconst(types::I8, i64::from(*v))),
            Op::F32(bits) => Val::one(self.b.ins().f32const(f32::from_bits(*bits))),
            // Only an angle is planned.
            Op::F64(bits) | Op::Measure(bits) => Val::one(self.b.ins().f64const(f64::from_bits(*bits))),
            Op::Null | Op::Function(_) | Op::Core | Op::Effect(_) | Op::Str(_) => Val::NONE,
            Op::Box | Op::Literal(..) | Op::Copy => self.raw(arg(0)),
            Op::Yield => {
                let val = self.val(arg(0));
                if let Kind::Val(Ty::Any, _) = self.kind(arg(0)) {
                    let params = [PTR, types::I64];
                    let waits = self.helper("hidl_rt_waits", &params, types::I64, &[self.cx, val.reg()]);
                    self.exit_if(waits);
                }
                val
            }
            Op::Guard | Op::GuardType(_) => match *self.kind(inst.result) {
                Kind::Val(ty, nullable) => self.coerce(arg(0), ty, nullable, span),
                _ => self.val(arg(0)),
            },
            Op::ReadCell => match *self.kind(arg(0)) {
                Kind::Captured(i) => self.captured[i].clone(),
                _ => unreachable!("planned as a capture"),
            },
            Op::Widen => {
                let (ty, v) = self.number(arg(0), span);
                Val::one(self.convert(v, ty, Ty::F64))
            }
            Op::CastNum => {
                let Kind::Val(to, _) = *self.kind(inst.result) else {
                    unreachable!("planned as a number")
                };
                let Kind::Val(from, _) = *self.kind(arg(0)) else {
                    unreachable!("planned as a number")
                };
                let val = self.val(arg(0));
                let why = Why::Boundary {
                    expected: to.mir(),
                    actual: MirType::Null,
                };
                let v = self.present(&val, why, span).reg();
                Val::one(self.convert(v, from, to))
            }
            Op::IsNull => Val::one(self.is_null(arg(0))),
            Op::Neg => {
                let (ty, v) = self.number(arg(0), span);
                Val::one(if ty == Ty::Int {
                    self.b.ins().ineg(v)
                } else {
                    self.b.ins().fneg(v)
                })
            }
            Op::Not => {
                let val = self.val(arg(0));
                let v = self.present(&val, Why::Invalid, span).reg();
                Val::one(self.b.ins().bxor_imm_u(v, 1))
            }
            Op::Binary(op) => self.binary(*op, arg(0), arg(1), span),
            Op::Vec2 | Op::Vec3 | Op::Vec4 | Op::Vector => {
                let mut out = Lanes::new();
                for &a in &inst.args {
                    if self.loose[inst.result.0 as usize] {
                        out.push(self.raw(a).reg());
                        continue;
                    }
                    let (ty, v) = self.number(a, span);
                    out.push(self.convert(v, ty, Ty::F32));
                }
                Val::many(out)
            }
            Op::VecLane(lane) => {
                let val = self.raw(arg(0));
                let val = self.present(&val, Why::Invalid, span);
                Val::one(match val.regs {
                    Regs::One(quat) => self.b.ins().extractlane(quat, *lane),
                    _ => val.all()[usize::from(*lane)],
                })
            }
            Op::Quat => self.quat(inst),
            Op::Mat4 => self.mat4(inst),
            Op::Spatial(op) => self.spatial(*op, &inst.args, span),
            Op::Member(name) => self.member(inst, name),
            Op::LoadSlot { class_id, slot } => self.load_slot(arg(0), *class_id, *slot, span),
            Op::StoreSlot { class_id, slot } => {
                self.store_slot(arg(0), arg(1), *class_id, *slot, span);
                Val::NONE
            }
            Op::BufLoad { elem, unchecked } => self.buf_load(inst, *elem, *unchecked),
            Op::Index => {
                let Kind::Val(Ty::Buf(elem), _) = *self.kind(arg(0)) else {
                    unreachable!("planned as a buffer")
                };
                self.buf_load(inst, elem, false)
            }
            Op::BufStore { elem, unchecked } => {
                self.buf_store(inst, *elem, *unchecked);
                Val::NONE
            }
            Op::BufLen => Val::one(self.buf_len(arg(0), span)),
            Op::BufferNew(elem) => {
                let (_, len) = self.number(arg(0), span);
                let code = self.b.ins().iconst(types::I32, *elem as i64);
                self.checked(
                    "hidl_rt_buffer_new",
                    &[PTR, types::I32, types::I64],
                    &[self.cx, code, len],
                    span,
                );
                self.words(Ty::Buf(*elem), false, &mut 0)
            }
            Op::ListNew => self.list_new(inst),
            Op::ListCopy => self.list_copy(inst),
            Op::ListLen => Val::one(self.buf_regs(arg(0)).3),
            Op::ListGet { unchecked } => self.list_get(inst, *unchecked),
            Op::ListSet { unchecked } => {
                self.list_set(inst, *unchecked);
                Val::NONE
            }
            Op::ListPush => {
                self.around(id, true, |low| low.list_push(inst));
                Val::NONE
            }
            Op::ListPop => self.around(id, true, |low| low.list_pop(inst)),
            Op::LoadField { shape, offset } => self.load_field(inst, *shape, *offset),
            Op::Record(shape) => self.record(inst, *shape, None),
            Op::PartialRecord(shape, supplied) => self.record(inst, *shape, Some(*supplied)),
            Op::MakeVariantTag { enum_id, tag } => self.make_variant(inst, *enum_id, *tag),
            Op::VariantTagEq { tag } => match *self.kind(arg(0)) {
                Kind::Null => Val::one(self.b.ins().iconst(types::I8, 0)),
                _ => {
                    let own = self.val(arg(0)).all()[0];
                    Val::one(self.b.ins().icmp_imm_s(IntCC::Equal, own, i64::from(*tag)))
                }
            },
            Op::VariantPayload { index } => self.payload(block, inst, *index),
            Op::Load(g) => self.load_global(g.0, span),
            Op::Store(g) => {
                self.store_global(g.0, arg(0), span);
                Val::NONE
            }
            Op::CallStatic { target } => {
                match inst.args.split_at(self.mir.functions[*target].params.len()) {
                    (args, []) => self.call(id, inst, *target, args),
                    (args, cells) => self.call_with(id, inst, *target, args, cells),
                }
            }
            Op::Call | Op::CallDyn => match self.kind(arg(0)).clone() {
                Kind::Func(t) => self.call(id, inst, t, &inst.args[1..]),
                Kind::Method { class, index, recv } => {
                    self.method_call(id, inst, class, index, recv)
                }
                Kind::Core(path) => self.core(&path, inst),
                k => unreachable!("planned call of {k:?}"),
            },
            Op::CallHost(host) => {
                let which = math_of(self.mir, *host).expect("planned");
                self.math(which, inst)
            }
            op => return Err(NativeError::Unsupported(format!("{op:?}"))),
        })
    }

    fn is_null(&mut self, v: Value) -> V {
        let val = self.val(v);
        match (self.kind(v), &val.regs) {
            (Kind::Null, _) => self.b.ins().iconst(types::I8, 1),
            (Kind::Val(Ty::Class(_), _), Regs::Class { key, .. }) => {
                self.b.ins().icmp_imm_s(IntCC::Equal, *key, 0)
            }
            (Kind::Val(Ty::Enum(_), _), Regs::Many(v)) => {
                self.b.ins().icmp_imm_s(IntCC::Equal, v[0], -1)
            }
            _ => match val.null {
                Some(null) => null,
                None => self.b.ins().iconst(types::I8, 0),
            },
        }
    }

    fn binary(&mut self, op: Binary, l: Value, r: Value, span: Span) -> Val {
        let equality = matches!(op, Binary::Eq | Binary::Ne);
        let (lk, rk) = (self.kind(l).clone(), self.kind(r).clone());
        if equality && (lk == Kind::Null || rk == Kind::Null) {
            let null = if lk == Kind::Null {
                self.is_null(r)
            } else {
                self.is_null(l)
            };
            return Val::one(if op == Binary::Eq {
                null
            } else {
                self.b.ins().bxor_imm_u(null, 1)
            });
        }
        let (Kind::Val(lt, ln), Kind::Val(rt, rn)) = (lk, rk) else {
            unreachable!("planned operands")
        };
        if let (Ty::Enum(_), Ty::Enum(_)) = (lt, rt) {
            let (a, b) = (self.val(l).all()[0], self.val(r).all()[0]);
            let cc = if op == Binary::Eq {
                IntCC::Equal
            } else {
                IntCC::NotEqual
            };
            return Val::one(self.b.ins().icmp(cc, a, b));
        }
        if equality && (ln || rn) {
            // Null equals only null, whatever the number registers hold.
            let (a, b) = (self.is_null(l), self.is_null(r));
            let (x, y) = (self.raw(l).reg(), self.raw(r).reg());
            let same = self.compare(Binary::Eq, lt, rt, x, y);
            let either = self.b.ins().bor(a, b);
            let both = self.b.ins().band(a, b);
            let equal = self.b.ins().select(either, both, same);
            return Val::one(if op == Binary::Eq {
                equal
            } else {
                self.b.ins().bxor_imm_u(equal, 1)
            });
        }
        if let Some((op, _)) = product(lt, rt).filter(|_| op == Binary::Mul) {
            return self.spatial(op, &[l, r], span);
        }
        let (a, b) = (self.raw(l), self.raw(r));
        let a = self.present(&a, Why::Invalid, span);
        let b = self.present(&b, Why::Invalid, span);
        if let Ty::Quat | Ty::Mat4 = lt {
            return self.same(op, &a, &b);
        }
        if let (Ty::Vec(_), true) = (lt, equality) {
            let pairs: Vec<_> = a.all().iter().copied().zip(b.all().to_vec()).collect();
            let equal = pairs
                .into_iter()
                .map(|(x, y)| self.b.ins().fcmp(FloatCC::Equal, x, y))
                .collect::<Lanes>();
            let equal = equal
                .into_iter()
                .reduce(|x, y| self.b.ins().band(x, y))
                .expect("a vector has lanes");
            return Val::one(if op == Binary::Eq {
                equal
            } else {
                self.b.ins().bxor_imm_u(equal, 1)
            });
        }
        if let Ty::Vec(_) = lt {
            let lanes = a.all().to_vec();
            let mut out = Lanes::new();
            let scalar = match rt {
                Ty::Vec(_) => None,
                _ => Some(self.convert_raw(b.reg(), rt, Ty::F32)),
            };
            for (i, x) in lanes.into_iter().enumerate() {
                let y = scalar.unwrap_or_else(|| b.all()[i]);
                out.push(self.float_op(op, Ty::F32, x, y));
            }
            return Val::many(out);
        }
        if let Ty::Vec(_) = rt {
            let x = self.convert_raw(a.reg(), lt, Ty::F32);
            let lanes = b.all().to_vec();
            let out = (lanes.into_iter())
                .map(|y| self.float_op(op, Ty::F32, x, y))
                .collect();
            return Val::many(out);
        }
        let (mut x, mut y) = (a.reg(), b.reg());
        let (mut lt, mut rt) = (lt, rt);
        if lt == Ty::Angle || rt == Ty::Angle {
            (x, y) = (self.convert_raw(x, lt, Ty::F64), self.convert_raw(y, rt, Ty::F64));
            (lt, rt) = (Ty::F64, Ty::F64);
        }
        if op.comparison() {
            return Val::one(self.compare(op, lt, rt, x, y));
        }
        let ty = arithmetic(lt, rt).expect("planned numbers");
        if ty == Ty::Int {
            return Val::one(self.int_op(op, x, y, span));
        }
        let (x, y) = (self.convert_raw(x, lt, ty), self.convert_raw(y, rt, ty));
        Val::one(self.float_op(op, ty, x, y))
    }

    fn compare(&mut self, op: Binary, lt: Ty, rt: Ty, l: V, r: V) -> V {
        let int = |op| match op {
            Binary::Eq => IntCC::Equal,
            Binary::Ne => IntCC::NotEqual,
            Binary::Lt => IntCC::SignedLessThan,
            Binary::Le => IntCC::SignedLessThanOrEqual,
            Binary::Gt => IntCC::SignedGreaterThan,
            _ => IntCC::SignedGreaterThanOrEqual,
        };
        match (lt, rt) {
            (Ty::Int, Ty::Int) | (Ty::Bool, Ty::Bool) => self.b.ins().icmp(int(op), l, r),
            (Ty::Int, _) => {
                let r = self.convert_raw(r, rt, Ty::F64);
                let order = self.helper(
                    "hidl_rt_cmp_int",
                    &[types::I64, types::F64],
                    types::I32,
                    &[l, r],
                );
                match op {
                    // 2 means unordered: greater than nothing.
                    Binary::Gt => self.b.ins().icmp_imm_s(IntCC::Equal, order, 1),
                    Binary::Ge => self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, order, 2),
                    op => self.b.ins().icmp_imm_s(int(op), order, 0),
                }
            }
            (_, Ty::Int) => {
                let flipped = match op {
                    Binary::Lt => Binary::Gt,
                    Binary::Le => Binary::Ge,
                    Binary::Gt => Binary::Lt,
                    Binary::Ge => Binary::Le,
                    op => op,
                };
                self.compare(flipped, rt, lt, r, l)
            }
            _ => {
                let wide = if lt == rt { lt } else { Ty::F64 };
                let (l, r) = (self.convert_raw(l, lt, wide), self.convert_raw(r, rt, wide));
                let cc = match op {
                    Binary::Eq => FloatCC::Equal,
                    Binary::Ne => FloatCC::NotEqual,
                    Binary::Lt => FloatCC::LessThan,
                    Binary::Le => FloatCC::LessThanOrEqual,
                    Binary::Gt => FloatCC::GreaterThan,
                    _ => FloatCC::GreaterThanOrEqual,
                };
                self.b.ins().fcmp(cc, l, r)
            }
        }
    }

    fn float_op(&mut self, op: Binary, ty: Ty, l: V, r: V) -> V {
        match op {
            Binary::Add => self.b.ins().fadd(l, r),
            Binary::Sub => self.b.ins().fsub(l, r),
            Binary::Mul => self.b.ins().fmul(l, r),
            Binary::Div => self.b.ins().fdiv(l, r),
            _ => {
                let (name, t) = if ty == Ty::F32 {
                    ("hidl_rt_remf", types::F32)
                } else {
                    ("hidl_rt_rem", types::F64)
                };
                self.helper(name, &[t, t], t, &[l, r])
            }
        }
    }

    fn int_op(&mut self, op: Binary, l: V, r: V, span: Span) -> V {
        match op {
            Binary::Add => self.b.ins().iadd(l, r),
            Binary::Sub => self.b.ins().isub(l, r),
            Binary::Mul => self.b.ins().imul(l, r),
            _ => {
                let constant = self.literal(r);
                // I8: a zero divisor faults with the VM's reason.
                if constant.is_none_or(|n| n == 0) {
                    let zero = self.b.ins().icmp_imm_s(IntCC::Equal, r, 0);
                    if !self.exit_if(zero) {
                        let (bad, ok) = (self.b.create_block(), self.b.create_block());
                        self.b.set_cold_block(bad);
                        self.b.ins().brif(zero, bad, &[], ok, &[]);
                        self.b.switch_to_block(bad);
                        self.set_context(l, field::OPERANDS);
                        self.set_context(r, field::OPERANDS + 8);
                        self.fault(Why::Zero, span);
                        self.b.switch_to_block(ok);
                    }
                }
                let div = op == Binary::Div;
                if constant.is_some_and(|n| n != 0 && n != -1) {
                    return if div {
                        self.b.ins().sdiv(l, r)
                    } else {
                        self.b.ins().srem(l, r)
                    };
                }
                // MIN / -1 wraps; `idiv` would raise a hardware fault.
                let b = &mut self.b;
                let minus_one = b.ins().icmp_imm_s(IntCC::Equal, r, -1);
                let one = b.ins().iconst(types::I64, 1);
                let safe = b.ins().select(minus_one, one, r);
                if div {
                    let q = b.ins().sdiv(l, safe);
                    let neg = b.ins().ineg(l);
                    b.ins().select(minus_one, neg, q)
                } else {
                    let rem = b.ins().srem(l, safe);
                    let zero = b.ins().iconst(types::I64, 0);
                    b.ins().select(minus_one, zero, rem)
                }
            }
        }
    }
    fn literal(&self, v: V) -> Option<i64> {
        let ir::ValueDef::Result(inst, _) = self.b.func.dfg.value_def(v) else {
            return None;
        };
        match self.b.func.dfg.insts[inst] {
            ir::InstructionData::UnaryImm {
                opcode: ir::Opcode::Iconst,
                imm,
            } => Some(imm.bits()),
            _ => None,
        }
    }

    fn member(&mut self, inst: &InstData, name: &str) -> Val {
        let recv = inst.args[0];
        match self.kind(inst.result) {
            Kind::Core(_) => return Val::NONE,
            Kind::Method { .. } => {
                let null = self.is_null(recv);
                self.fault_if(null, Why::Member(name.to_owned()), inst.span);
                return Val::NONE;
            }
            _ => {}
        }
        match *self.kind(recv) {
            Kind::Val(Ty::Buf(_), _) => Val::one(self.buf_len(recv, inst.span)),
            Kind::Val(Ty::Vec(n), _) => {
                let from = self.raw(recv);
                let picked = lanes(name, n).expect("planned swizzle");
                if let [one] = picked[..] {
                    Val::one(from.all()[one])
                } else {
                    Val::many(picked.into_iter().map(|i| from.all()[i]).collect())
                }
            }
            Kind::Val(Ty::Quat, _) => match b"xyzw".iter().position(|&l| name.as_bytes() == [l]) {
                Some(lane) => {
                    let quat = self.raw(recv).reg();
                    Val::one(self.b.ins().extractlane(quat, lane as u8))
                }
                None => self.spatial(SpatialOp::ToEuler, &[recv], inst.span),
            },
            _ => unreachable!("planned member"),
        }
    }

    // ---- fields and globals -----------------------------------------------

    fn class_regs(&mut self, v: Value) -> (V, V, V) {
        match self.val(v).regs {
            Regs::Class { key, branch, ptr } => (key, branch, self.b.use_var(ptr)),
            _ => unreachable!("planned as an instance"),
        }
    }
    /// Load the registers of `ty` from a `Value` at `base + offset`.
    fn payload_at(&mut self, ty: Ty, region: Region, base: V, offset: i32) -> Vec<V> {
        let flags = self.flags(region);
        let mut regs = Vec::new();
        abi(ty, false, self.plan, &mut regs);
        regs.into_iter()
            .zip((0..).step_by(4))
            .map(|(t, i)| self.b.ins().load(t, flags, base, offset + i))
            .collect()
    }
    /// Read a typed `Value` in place when its tag matches, else by `slow`,
    /// which leaves the words of the value.
    fn load_value(
        &mut self,
        ty: Ty,
        [tag_region, region]: [Region; 2],
        base: V,
        offset: i32,
        slow: impl FnOnce(&mut Self),
    ) -> Val {
        let sealed = match ty {
            Ty::Class(class) => Some(CLASS_TAG | class),
            Ty::Record(shape) => Some(RECORD_TAG | shape),
            _ => None,
        };
        if let Some(tag) = sealed {
            return self.load_instance(ty, tag, [tag_region, region], base, offset, slow);
        }
        if let Ty::Enum(id) = ty
            && let Some(cases) = self.cases_in_place(id)
        {
            return self.load_case(ty, &cases, [tag_region, region], base, offset, slow);
        }
        let Some((tag, payload)) = inline_layout(ty) else {
            slow(self);
            return self.words(ty, false, &mut 0);
        };
        let flags = self.flags(tag_region);
        let own = self.b.ins().load(types::I8, flags, base, offset);
        let hit = self.b.ins().icmp_imm_s(IntCC::Equal, own, i64::from(tag));
        let (fast, miss, join) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(miss);
        self.b.ins().brif(hit, fast, &[], miss, &[]);
        self.b.switch_to_block(miss);
        self.aside(slow);
        let val = self.words(ty, false, &mut 0);
        let mut out = Vec::new();
        self.flat(&val, &mut out);
        let args: Vec<BlockArg> = out.iter().copied().map(BlockArg::Value).collect();
        self.b.ins().jump(join, &args);
        self.b.switch_to_block(fast);
        let out = self.payload_at(ty, region, base, offset + payload);
        let args: Vec<BlockArg> = out.iter().copied().map(BlockArg::Value).collect();
        self.b.ins().jump(join, &args);
        let mut regs = Vec::new();
        abi(ty, false, self.plan, &mut regs);
        for t in regs {
            self.b.append_block_param(join, t);
        }
        self.b.switch_to_block(join);
        let regs = self.b.block_params(join).to_vec();
        self.build(ty, false, &regs)
    }
    /// Read an instance and find its slots in the table of known ones. One
    /// comparison covers the handle and the class: a released instance, a
    /// handle slot used again, another class and changed members all differ,
    /// and go to `slow` like null does.
    fn load_instance(
        &mut self,
        ty: Ty,
        tag: u32,
        [tag_region, region]: [Region; 2],
        base: V,
        offset: i32,
        slow: impl FnOnce(&mut Self),
    ) -> Val {
        let (look, miss, join) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(miss);
        for ty in [types::I64, types::I32, PTR] {
            self.b.append_block_param(join, ty);
        }
        let (key, branch, known) = self.look_up([tag_region, region], base, offset, look, miss);
        let [known, kind, slots] = known;
        let wide = self.b.ins().uextend(types::I64, branch);
        let tag = self.iconst(i64::from(tag) << 32);
        let want = self.b.ins().bor(wide, tag);
        let other = self.b.ins().bxor(known, key);
        let kind = self.b.ins().bxor(kind, want);
        let other = self.b.ins().bor(other, kind);
        let found = [key, branch, slots].map(BlockArg::Value);
        self.b.ins().brif(other, miss, &[], join, &found);

        self.b.switch_to_block(miss);
        self.aside(slow);
        let regs = [
            self.context(types::I64, field::WORDS),
            self.context(types::I32, field::WORDS + 8),
            self.context(PTR, field::WORDS + 16),
        ];
        self.b.ins().jump(join, &regs.map(BlockArg::Value));
        self.b.switch_to_block(join);
        let regs = self.b.block_params(join).to_vec();
        self.build(ty, false, &regs)
    }
    /// Read the handle at `base + offset` and what the table of known slots has
    /// in its place: the handle it is about, the kind and the slots. Goes to
    /// `miss` if there is no handle.
    fn look_up(
        &mut self,
        [tag_region, region]: [Region; 2],
        base: V,
        offset: i32,
        look: ClifBlock,
        miss: ClifBlock,
    ) -> (V, V, [V; 3]) {
        let flags = self.flags(tag_region);
        let own = self.b.ins().load(types::I8, flags, base, offset);
        let hit = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, own, i64::from(object_tag()));
        self.b.ins().brif(hit, look, &[], miss, &[]);

        self.b.switch_to_block(look);
        let flags = self.flags(region).with_aligned(false);
        let at = offset + HANDLE as i32;
        let key = self.b.ins().load(types::I64, flags, base, at);
        let branch = self.b.ins().load(types::I32, flags, base, at + 8);
        let flags = self.flags(Region::Known);
        let table = self.b.ins().load(PTR, flags, self.cx, field::KNOWN);
        let mask = self
            .b
            .ins()
            .load(types::I64, flags, self.cx, field::KNOWN_MASK);
        let size = std::mem::size_of::<Known>();
        let entry = self
            .b
            .ins()
            .ishl_imm_u(key, i64::from(size.trailing_zeros()));
        let entry = self.b.ins().band(entry, mask);
        let entry = self.b.ins().iadd(table, entry);
        let [known, kind, slots] = [
            std::mem::offset_of!(Known, key),
            std::mem::offset_of!(Known, kind),
            std::mem::offset_of!(Known, slots),
        ]
        .map(|field| self.b.ins().load(types::I64, flags, entry, field as i32));
        (key, branch, [known, kind, slots])
    }
    /// The first tag of an enum whose tags follow each other, and what each case
    /// holds if compiled code can read all of that itself. None without such a
    /// case.
    fn cases_in_place(&self, id: u32) -> Option<(u32, Vec<Option<Vec<Ty>>>)> {
        let cases = &self.plan.layouts.enums[id as usize].as_ref()?.variants;
        let first = cases.first()?.tag;
        let follow = cases.iter().zip(first..).all(|(case, tag)| case.tag == tag);
        let plain = |ty: &Ty| inline_layout(*ty).is_some();
        let held = cases
            .iter()
            .map(|c| c.payload.iter().all(plain).then(|| c.payload.clone()));
        let held: Vec<_> = held.collect();
        (follow && held.iter().any(Option::is_some)).then_some((first, held))
    }
    /// Read a case of an enum that is in the table of known slots, together
    /// with what it holds. Any other is up to `slow`.
    fn load_case(
        &mut self,
        ty: Ty,
        (first, cases): &(u32, Vec<Option<Vec<Ty>>>),
        regions: [Region; 2],
        base: V,
        offset: i32,
        slow: impl FnOnce(&mut Self),
    ) -> Val {
        let Ty::Enum(id) = ty else {
            unreachable!("a case of an enum")
        };
        let offsets = &self.plan.layouts.enums[id as usize]
            .as_ref()
            .expect("planned enum")
            .offsets;
        let [look, near, bare, miss, join] = std::array::from_fn(|_| self.b.create_block());
        self.b.set_cold_block(miss);
        let mut regs = Vec::new();
        abi(ty, false, self.plan, &mut regs);
        for &reg in &regs {
            self.b.append_block_param(join, reg);
        }
        let (key, branch, [known, kind, slots]) = self.look_up(regions, base, offset, look, miss);
        let b = &mut self.b;
        let branch = b.ins().uextend(types::I64, branch);
        let of = b.ins().ireduce(types::I32, kind);
        let of = b.ins().uextend(types::I64, of);
        let other = b.ins().bxor(known, key);
        let foreign = b.ins().bxor(of, branch);
        let other = b.ins().bor(other, foreign);
        let tag = b.ins().ushr_imm_u(kind, 32);
        b.ins().brif(other, miss, &[], near, &[]);

        b.switch_to_block(near);
        let place = b.ins().iadd_imm_s(tag, -i64::from(*first));
        let none = b.ins().iconst(types::I64, 0);
        let mut found = Lanes::from_elem(none, regs.len());
        found[0] = tag;
        let mut filled = Vec::new();
        if cases.iter().all(|held| held.as_ref().is_some_and(Vec::is_empty)) {
            let inside = b.ins().icmp_imm_u(IntCC::UnsignedLessThan, place, cases.len() as i64);
            b.ins().brif(inside, bare, &[], miss, &[]);
        } else {
            let mut switch = Switch::new();
            for (at, held) in cases.iter().enumerate() {
                match held.as_deref() {
                    Some([]) => switch.set_entry(at as u128, bare),
                    Some(held) => {
                        let block = b.create_block();
                        switch.set_entry(at as u128, block);
                        filled.push((block, held));
                    }
                    None => {}
                }
            }
            switch.emit(b, place, miss);
        }
        b.switch_to_block(bare);
        let words: Vec<BlockArg> = found.iter().copied().map(BlockArg::Value).collect();
        b.ins().jump(join, &words);
        for (block, held) in filled {
            self.b.switch_to_block(block);
            let mut found = found.clone();
            for ((at, &ty), offset) in held.iter().enumerate().zip(offsets) {
                let (_, payload) = inline_layout(ty).expect("read in place");
                let from = (at * SLOT + SLOT_VALUE) as i32 + payload;
                let regs = self.payload_at(ty, Region::Record, slots, from);
                let held = self.build(ty, false, &regs);
                for (i, word) in self.payload_words(&held, ty).into_iter().enumerate() {
                    found[1 + offset + i] = word;
                }
            }
            let words: Vec<BlockArg> = found.iter().copied().map(BlockArg::Value).collect();
            self.b.ins().jump(join, &words);
        }

        self.b.switch_to_block(miss);
        self.aside(slow);
        let val = self.words(ty, false, &mut 0);
        self.join(&val, join);
        self.b.switch_to_block(join);
        let regs = self.b.block_params(join).to_vec();
        self.build(ty, false, &regs)
    }
    /// Put a case without payload where an object is. All of its uses share one
    /// object that the machine keeps, so there is nothing to make or to tell
    /// the collector. Before its first use, and for any other case, `slow` does
    /// it.
    fn store_case(
        &mut self,
        (first, count): (u32, usize),
        tag: V,
        [tag_region, region]: [Region; 2],
        base: V,
        offset: i32,
        slow: impl FnOnce(&mut Self),
    ) {
        let [near, there, fast, miss, join] = std::array::from_fn(|_| self.b.create_block());
        self.b.set_cold_block(miss);
        let flags = self.flags(tag_region);
        let own = self.b.ins().load(types::I8, flags, base, offset);
        let object = i64::from(object_tag());
        let hit = self.b.ins().icmp_imm_s(IntCC::Equal, own, object);
        self.b.ins().brif(hit, near, &[], miss, &[]);

        self.b.switch_to_block(near);
        let place = self.b.ins().iadd_imm_s(tag, -i64::from(first));
        let inside = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, place, count as i64);
        self.b.ins().brif(inside, there, &[], miss, &[]);

        self.b.switch_to_block(there);
        let flags = self.flags(Region::Known);
        let table = self.b.ins().load(PTR, flags, self.cx, field::CASES);
        let size = std::mem::size_of::<SharedCase>();
        let at = self.b.ins().ishl_imm_u(tag, i64::from(size.trailing_zeros()));
        let entry = self.b.ins().iadd(table, at);
        let of = std::mem::offset_of!(SharedCase, key) as i32;
        let key = self.b.ins().load(types::I64, flags, entry, of);
        let of = std::mem::offset_of!(SharedCase, branch) as i32;
        let branch = self.b.ins().load(types::I32, flags, entry, of);
        self.b.ins().brif(key, fast, &[], miss, &[]);

        self.b.switch_to_block(fast);
        let flags = self.flags(region).with_aligned(false);
        let at = offset + HANDLE as i32;
        self.b.ins().store(flags, key, base, at);
        self.b.ins().store(flags, branch, base, at + 8);
        self.b.ins().jump(join, &[]);

        self.b.switch_to_block(miss);
        self.aside(slow);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }
    /// Overwrite a `Value` in place when it already has the type.
    fn store_value(
        &mut self,
        ty: Ty,
        val: &Val,
        [tag_region, region]: [Region; 2],
        base: V,
        offset: i32,
        slow: impl FnOnce(&mut Self),
    ) {
        if let Ty::Enum(id) = ty
            && let Some((first, cases)) = self.cases_in_place(id)
            && cases.iter().flatten().any(Vec::is_empty)
        {
            let place = (first, cases.len());
            let tag = val.all()[0];
            return self.store_case(place, tag, [tag_region, region], base, offset, slow);
        }
        let Some((tag, payload)) = inline_layout(ty) else {
            slow(self);
            return;
        };
        let flags = self.flags(tag_region);
        let own = self.b.ins().load(types::I8, flags, base, offset);
        let hit = self.b.ins().icmp_imm_s(IntCC::Equal, own, i64::from(tag));
        let (fast, miss, join) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(miss);
        self.b.ins().brif(hit, fast, &[], miss, &[]);
        self.b.switch_to_block(miss);
        self.aside(slow);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(fast);
        let mut regs = Vec::new();
        self.flat(val, &mut regs);
        let flags = self.flags(region);
        for (v, i) in regs.into_iter().zip((0..).step_by(4)) {
            self.b.ins().store(flags, v, base, offset + payload + i);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    fn slot_type(&self, class: u32, slot: u16) -> Ty {
        self.plan.layouts.classes[class as usize].fields[usize::from(slot)].expect("planned field")
    }
    /// Classes that build on another one share its slots.
    fn slot_region(&self, class: u32, slot: u16) -> Region {
        let has = |&class: &u32| usize::from(slot) < self.mir.classes[class as usize].fields.len();
        let first = self.mir.line(class).take_while(has).last();
        Region::Slot(first.unwrap_or(class), slot)
    }
    fn load_slot(&mut self, obj: Value, class: u32, slot: u16, span: Span) -> Val {
        let ty = self.slot_type(class, slot);
        let (key, branch, ptr) = self.class_regs(obj);
        let offset = (usize::from(slot) * SLOT + SLOT_VALUE) as i32;
        let regions = [Region::SlotTag, self.slot_region(class, slot)];
        self.load_value(ty, regions, ptr, offset, |low| {
            low.slot_helper("hidl_rt_load_slot", key, branch, class, slot, span)
        })
    }
    fn store_slot(&mut self, obj: Value, v: Value, class: u32, slot: u16, span: Span) {
        let ty = self.slot_type(class, slot);
        let (key, branch, ptr) = self.class_regs(obj);
        let val = self.coerce(v, ty, false, span);
        let offset = (usize::from(slot) * SLOT + SLOT_VALUE) as i32;
        let regions = [Region::SlotTag, self.slot_region(class, slot)];
        self.store_value(ty, &val, regions, ptr, offset, |low| {
            low.set_words(&val, ty, &mut 0);
            low.slot_helper("hidl_rt_store_slot", key, branch, class, slot, span)
        });
    }
    fn slot_helper(
        &mut self,
        name: &'static str,
        key: V,
        branch: V,
        class: u32,
        slot: u16,
        span: Span,
    ) {
        let class = self.b.ins().iconst(types::I32, i64::from(class));
        let slot = self.b.ins().iconst(types::I32, i64::from(slot));
        self.checked(
            name,
            &[PTR, types::I64, types::I32, types::I32, types::I32],
            &[self.cx, key, branch, class, slot],
            span,
        );
    }

    fn load_global(&mut self, g: u32, span: Span) -> Val {
        match &self.plan.constants[g as usize] {
            Some(Op::Int(n)) => return Val::one(self.iconst(*n)),
            Some(Op::Bool(v)) => {
                return Val::one(self.b.ins().iconst(types::I8, i64::from(*v)));
            }
            Some(Op::F32(bits)) => return Val::one(self.b.ins().f32const(f32::from_bits(*bits))),
            Some(Op::F64(bits)) => return Val::one(self.b.ins().f64const(f64::from_bits(*bits))),
            _ => {}
        }
        let ty = self.plan.layouts.globals[g as usize].expect("planned global");
        let base = self.constant(PTR, field::GLOBALS);
        let offset = self.global_offset(g);
        let regions = [Region::GlobalTag, Region::Global(g)];
        self.load_value(ty, regions, base, offset, |low| {
            let g = low.b.ins().iconst(types::I32, i64::from(g));
            low.checked(
                "hidl_rt_load_global",
                &[PTR, types::I32],
                &[low.cx, g],
                span,
            );
        })
    }
    fn store_global(&mut self, g: u32, v: Value, span: Span) {
        let ty = self.plan.layouts.globals[g as usize].expect("planned global");
        let val = self.coerce(v, ty, false, span);
        let base = self.constant(PTR, field::GLOBALS);
        let offset = self.global_offset(g);
        let regions = [Region::GlobalTag, Region::Global(g)];
        self.store_value(ty, &val, regions, base, offset, |low| {
            low.set_words(&val, ty, &mut 0);
            let g = low.b.ins().iconst(types::I32, i64::from(g));
            low.checked(
                "hidl_rt_store_global",
                &[PTR, types::I32],
                &[low.cx, g],
                span,
            );
        });
    }
    /// `Option<Value>` keeps `None` in the tag byte, so a set global looks
    /// like a plain `Value` and an unset one matches no tag.
    fn global_offset(&self, g: u32) -> i32 {
        let slot = self.program.global_slot(hidl_compiler::mir::Global(g));
        (slot * GLOBAL) as i32
    }

    // ---- buffers ----------------------------------------------------------

    fn buf_regs(&mut self, v: Value) -> (V, V, V, V) {
        match self.val(v).regs {
            Regs::Buf {
                key,
                branch,
                ptr,
                len,
            } => (key, branch, self.b.use_var(ptr), self.b.use_var(len)),
            _ => unreachable!("planned as a buffer"),
        }
    }
    fn buf_fault(&mut self, key: V, branch: V, index: V, span: Span) {
        if self.exits.is_some() {
            return self.fault(Why::Raised, span);
        }
        self.helper(
            "hidl_rt_buffer_fault",
            &[PTR, types::I64, types::I32, types::I64],
            types::I64,
            &[self.cx, key, branch, index],
        );
        self.fault(Why::Raised, span);
    }
    fn buf_len(&mut self, buf: Value, span: Span) -> V {
        let (key, branch, ptr, len) = self.buf_regs(buf);
        // Address 0 marks a buffer that was moved away during a VM call.
        if self.me.enters_vm {
            let (bad, ok) = (self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(bad);
            self.b.ins().brif(ptr, ok, &[], bad, &[]);
            self.b.switch_to_block(bad);
            let index = self.iconst(0);
            self.buf_fault(key, branch, index, span);
            self.b.switch_to_block(ok);
        }
        len
    }
    /// Address of an element after its bounds check.
    fn element(&mut self, inst: &InstData, elem: BufferElem, unchecked: bool) -> V {
        let (key, branch, ptr, len) = self.buf_regs(inst.args[0]);
        let index = self.val(inst.args[1]).reg();
        if !unchecked {
            // Unsigned, so a negative index fails the same comparison.
            let out = self
                .b
                .ins()
                .icmp(IntCC::UnsignedGreaterThanOrEqual, index, len);
            let (bad, ok) = (self.b.create_block(), self.b.create_block());
            self.b.set_cold_block(bad);
            self.b.ins().brif(out, bad, &[], ok, &[]);
            self.b.switch_to_block(bad);
            self.buf_fault(key, branch, index, inst.span);
            self.b.switch_to_block(ok);
        }
        let shift = elem.stride().trailing_zeros();
        let offset = self.b.ins().ishl_imm_u(index, i64::from(shift));
        self.b.ins().iadd(ptr, offset)
    }
    fn buf_load(&mut self, inst: &InstData, elem: BufferElem, unchecked: bool) -> Val {
        let at = self.element(inst, elem, unchecked);
        let flags = self.flags(Region::Buffer(elem));
        Val::one(match elem {
            BufferElem::U8 => self.b.ins().uload8(types::I64, flags, at, 0),
            BufferElem::Int => self.b.ins().load(types::I64, flags, at, 0),
            BufferElem::F32 => self.b.ins().load(types::F32, flags, at, 0),
            BufferElem::F64 => self.b.ins().load(types::F64, flags, at, 0),
        })
    }
    fn buf_store(&mut self, inst: &InstData, elem: BufferElem, unchecked: bool) {
        let at = self.element(inst, elem, unchecked);
        let (from, v) = self.number(inst.args[2], inst.span);
        let flags = self.flags(Region::Buffer(elem));
        match elem {
            BufferElem::U8 => {
                self.b.ins().istore8(flags, v, at, 0);
            }
            _ => {
                let to = match elem {
                    BufferElem::F32 => Ty::F32,
                    BufferElem::F64 => Ty::F64,
                    _ => Ty::Int,
                };
                let v = self.convert(v, from, to);
                self.b.ins().store(flags, v, at, 0);
            }
        }
    }

    // ---- enums ------------------------------------------------------------

    fn make_variant(&mut self, inst: &InstData, id: u32, tag: u32) -> Val {
        let plan = self.plan.layouts.enums[id as usize]
            .as_ref()
            .expect("planned enum");
        let variant = plan
            .variants
            .iter()
            .find(|v| v.tag == tag)
            .expect("planned");
        let zero = self.iconst(0);
        let mut out: Lanes = smallvec![zero; 1 + plan.words];
        out[0] = self.iconst(i64::from(tag));
        for ((&a, &ty), &offset) in inst.args.iter().zip(&variant.payload).zip(&plan.offsets) {
            let val = self.val(a);
            let val = self.present(&val, Why::Invalid, inst.span);
            for (i, w) in self.payload_words(&val, ty).into_iter().enumerate() {
                out[1 + offset + i] = w;
            }
        }
        Val::many(out)
    }

    fn payload(&mut self, block: Block, inst: &InstData, index: u16) -> Val {
        let v = inst.args[0];
        let (Kind::Val(Ty::Enum(id), _), Kind::Val(ty, _)) =
            (self.kind(v).clone(), self.kind(inst.result).clone())
        else {
            unreachable!("planned payload")
        };
        let plan = self.plan.layouts.enums[id as usize]
            .as_ref()
            .expect("planned enum");
        let regs = self.val(v).all().to_vec();
        let index = usize::from(index);
        let holds = |tag: u32| {
            let case = plan.variants.iter().find(|v| v.tag == tag);
            case.is_some_and(|c| c.payload.get(index) == Some(&ty))
        };
        // The pattern tested the case on the way here, nearly always.
        if !self.known_case(block, v).is_some_and(holds) {
            let mut any = self.b.ins().iconst(types::I8, 0);
            for case in plan.variants.iter().filter(|c| holds(c.tag)) {
                let is = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, regs[0], i64::from(case.tag));
                any = self.b.ins().bor(any, is);
            }
            let missing = self.b.ins().bxor_imm_u(any, 1);
            self.fault_if(missing, Why::Member(format!("$hidl.{index}")), inst.span);
        }
        self.payload_value(&regs[1 + plan.offsets[index]..], ty)
    }
    /// What a check gave that is the same as `i` and always ran before it.
    fn known_type(&mut self, block: Block, i: Inst, path: &Path) -> Option<Val> {
        let start = path.start?;
        if path.check != Some(i) || path.act.is_some() || !path.reads.is_empty() {
            return None;
        }
        let (op, kind) = (&self.f.insts[i].op, self.kind(self.f.insts[i].result));
        if !matches!(kind, Kind::Val(ty, _) if ty.plain()) {
            return None;
        }
        let known = self.checked.iter().find(|&&(v, at, before)| {
            let before = &self.f.insts[before];
            v == start && before.op == *op && self.kind(before.result) == kind && self.always_after(at, block)
        });
        let Some(&(_, _, before)) = known else {
            self.checked.push((start, block, i));
            return None;
        };
        self.vals[self.f.insts[before].result.0 as usize].clone()
    }
    /// Whether every way to `block` leads through `at`.
    fn always_after(&self, at: Block, block: Block) -> bool {
        let mut below = block;
        loop {
            let above = self.dominator.get(&below).copied();
            match above {
                _ if below == at => return true,
                Some(above) if above != below => below = above,
                _ => return false,
            }
        }
    }
    /// The case a dominating branch proved for `v`.
    fn known_case(&self, block: Block, v: Value) -> Option<u32> {
        let mut at = block;
        loop {
            let above = *self.dominator.get(&at)?;
            if self.preds[&at] == [above]
                && let Some(end) = &self.f.blocks[above].end
                && let Term::Branch(c, [yes, no]) = &end.term
                && yes.target == at
                && no.target != at
                && let Def::Inst(def) = self.f.values[*c].def
                && let Op::VariantTagEq { tag } = self.f.insts[def].op
                && self.f.insts[def].args[0] == v
            {
                return Some(tag);
            }
            if above == at {
                return None;
            }
            at = above;
        }
    }

    // ---- calls ------------------------------------------------------------

    /// Look addresses up again if a call entered the interpreter.
    fn refresh(&mut self, before: V, live: &[Value]) {
        let mut stale: Vec<Variable> = Vec::new();
        let after = self.context(types::I64, field::EPOCH);
        let ran = self.b.ins().icmp(IntCC::NotEqual, before, after);
        let (again, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(again);
        self.b.ins().brif(ran, again, &[], join, &[]);
        self.b.switch_to_block(again);
        for &v in live {
            let val = match self.kind(v) {
                Kind::Captured(i) => self.captured[*i].clone(),
                _ => self.val(v),
            };
            let ty = match self.kind(v) {
                Kind::Captured(i) => self.me.captured[*i],
                Kind::Val(t, _) => *t,
                _ => continue,
            };
            match (val.regs, ty) {
                (Regs::Class { key, branch, ptr }, Ty::Class(class)) if !stale.contains(&ptr) => {
                    stale.push(ptr);
                    let class = self.b.ins().iconst(types::I32, i64::from(class));
                    let now = self.helper(
                        "hidl_rt_slots",
                        &[PTR, types::I64, types::I32, types::I32],
                        PTR,
                        &[self.cx, key, branch, class],
                    );
                    self.b.def_var(ptr, now);
                }
                (
                    Regs::Buf {
                        key,
                        branch,
                        ptr,
                        len,
                    },
                    ty,
                ) if !stale.contains(&ptr) => {
                    stale.push(ptr);
                    let name = match ty {
                        Ty::List(_) => "hidl_rt_list",
                        _ => "hidl_rt_buffer",
                    };
                    let now = self.helper(
                        name,
                        &[PTR, types::I64, types::I32],
                        PTR,
                        &[self.cx, key, branch],
                    );
                    self.b.def_var(ptr, now);
                    let now = self.context(types::I64, field::WORDS);
                    self.b.def_var(len, now);
                }
                _ => {}
            }
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }
    /// Run a call that may enter the interpreter, keeping `live` usable.
    fn around(&mut self, id: Inst, enters: bool, call: impl FnOnce(&mut Self) -> Val) -> Val {
        let live = self.live.remove(&id).unwrap_or_default();
        if !enters || live.is_empty() {
            return call(self);
        }
        let before = self.context(types::I64, field::EPOCH);
        let val = call(self);
        self.refresh(before, &live);
        val
    }

    fn guard_depth(&mut self, span: Span) {
        let bad = self.too_deep.expect("computed for functions with a call");
        self.fault_if(bad, Why::Depth, span);
    }

    fn direct(&mut self, target: FnId, args: &[(Value, Ty)], extra: &[V], span: Span) -> Val {
        let next = self.b.ins().iadd_imm_s(self.depth, 1);
        let mut regs = vec![self.cx, next];
        if self.plan.steps {
            regs.extend(self.steps(1));
        }
        for (i, &(a, ty)) in args.iter().enumerate() {
            let val = self.coerce(a, ty, false, span);
            self.flat(&val, &mut regs);
            // A register takes any value, the function may not.
            let want = self.mir.functions[target].params[i];
            let known = want == MirType::Dynamic
                || want == self.f.values[a].ty
                || want == MirType::Str && matches!(self.kind(a), Kind::Text(_));
            if ty == Ty::Any && !known {
                let [target, i] =
                    [target.0, i as u32].map(|n| self.b.ins().iconst(types::I32, i64::from(n)));
                let register = *regs.last().expect("one word");
                let params = [PTR, types::I32, types::I32, types::I64];
                self.checked(
                    "hidl_rt_admit",
                    &params,
                    &[self.cx, target, i, register],
                    span,
                );
            }
        }
        self.guard_depth(span);
        regs.extend(extra);
        let callee = self
            .module
            .declare_func_in_func(self.ids[&target], self.b.func);
        let call = self.b.ins().call(callee, &regs);
        let mut results = self.b.inst_results(call).to_vec();
        self.propagate(results[0]);
        let types = self::results(&self.plan.functions[&target], self.plan);
        for (v, ty) in results.iter_mut().zip(types) {
            *v = self.carry(*v, ty);
        }
        let mut values = &results[1..];
        if self.plan.steps {
            self.set_steps(values[0]);
            values = &values[1..];
        } else {
            self.guess_steps();
        }
        match self.plan.functions[&target].result {
            Some((ty, nullable)) => self.build(ty, nullable, values),
            None => Val::NONE,
        }
    }

    /// Call through the interpreter: an uncompiled function, or a method that
    /// has to be looked up on its instance.
    fn indirect(
        &mut self,
        inst: &InstData,
        target: FnId,
        args: &[Value],
        method: Option<(String, V, V)>,
    ) -> Val {
        let g = &self.mir.functions[target];
        let mut at = 0;
        let mut shapes = Vec::new();
        for (&a, &want) in args.iter().zip(&g.params) {
            let shape = match (self.plan.layouts.ty(want), self.kind(a)) {
                (Some(ty), _) => Some((ty, false)),
                (None, Kind::Val(ty, nullable)) => Some((*ty, *nullable)),
                (None, Kind::Text(_) | Kind::Func(_) | Kind::Core(_)) => Some((Ty::Any, false)),
                _ => None,
            };
            if let Some((ty, nullable)) = shape {
                let val = self.coerce(a, ty, nullable, inst.span);
                self.set_words(&val, ty, &mut at);
            }
            shapes.push(shape);
        }
        let result = match *self.kind(inst.result) {
            Kind::Val(ty, nullable) => Some((ty, nullable)),
            _ => None,
        };
        let (name, key, branch) = match method {
            Some((name, key, branch)) => (Some(name), key, branch),
            None => (None, self.iconst(0), self.b.ins().iconst(types::I32, 0)),
        };
        let recipe = Recipe {
            target,
            method: name,
            args: shapes,
            result,
            is_awaited: !self.mir.in_place.is_empty() && self.f.is_awaited(inst.result),
        };
        let index = self.calls.iter().position(|c| *c == recipe);
        let index = index.unwrap_or_else(|| {
            self.calls.push(recipe);
            self.calls.len() - 1
        });
        let index = self.b.ins().iconst(types::I32, index as i64);
        self.guard_depth(inst.span);
        self.lend_steps();
        self.checked(
            "hidl_rt_call",
            &[PTR, types::I32, types::I64, types::I32],
            &[self.cx, index, key, branch],
            inst.span,
        );
        self.resume_steps();
        match result {
            Some((ty, nullable)) => {
                let val = self.words(ty, nullable, &mut 0);
                self.settle(val, inst)
            }
            None => Val::NONE,
        }
    }

    fn call(&mut self, id: Inst, inst: &InstData, target: FnId, args: &[Value]) -> Val {
        let callee = self.plan.functions.get(&target);
        let Some(callee) = callee.filter(|_| self.plan.suits(self.me, target, args)) else {
            return self.around(id, true, |low| low.indirect(inst, target, args, None));
        };
        let typed: Vec<_> = args.iter().copied().zip(callee.params.clone()).collect();
        let watched = self.watched(target);
        let enters = callee.enters_vm || watched.is_some();
        self.around(id, enters, |low| {
            let direct = |low: &mut Self| {
                let val = low.direct(target, &typed, &[], inst.span);
                low.settle(val, inst)
            };
            let Some(watched) = watched else {
                return direct(low);
            };
            let [slow, fast, join] = [(); 3].map(|()| low.b.create_block());
            low.b.set_cold_block(slow);
            low.b.ins().brif(watched, slow, &[], fast, &[]);
            low.b.switch_to_block(slow);
            let val = low.indirect(inst, target, args, None);
            low.join(&val, join);
            low.b.switch_to_block(fast);
            let val = direct(low);
            low.join(&val, join);
            low.joined(inst, join)
        })
    }
    /// Call a function that has the same variables around it, which are in `cells`.
    fn call_with(&mut self, id: Inst, inst: &InstData, target: FnId, args: &[Value], cells: &[Value]) -> Val {
        let callee = &self.plan.functions[&target];
        let enters = callee.enters_vm;
        let typed: Vec<_> = args.iter().copied().zip(callee.params.clone()).collect();
        self.around(id, enters, |low| {
            let mut extra = vec![];
            for &cell in cells {
                let Kind::Captured(i) = *low.kind(cell) else {
                    unreachable!("planned as a captured cell")
                };
                let val = low.captured[i].clone();
                low.flat(&val, &mut extra);
            }
            let val = low.direct(target, &typed, &extra, inst.span);
            low.settle(val, inst)
        })
    }
    /// Whether a debugger looks at a function, which leaves it to the
    /// interpreter. `None` in a program without one.
    fn watched(&mut self, target: FnId) -> Option<V> {
        self.program.symbols()?;
        let flags = MemFlagsData::trusted().with_readonly(true);
        let ready = self.constant(PTR, field::READY);
        let ready = self.b.ins().load(types::I8, flags, ready, target.0 as i32);
        Some(self.b.ins().icmp_imm_s(IntCC::Equal, ready, 0))
    }

    fn method_call(
        &mut self,
        id: Inst,
        inst: &InstData,
        class: u32,
        index: usize,
        recv: Value,
    ) -> Val {
        let (name, target) = self.mir.classes[class as usize].methods[index].clone();
        let args = &inst.args[1..];
        let target = self.mir.called_with(target, args.len());
        self.around(id, true, |low| {
            let (key, branch, ptr) = low.class_regs(recv);
            let slow = |low: &mut Self| {
                low.indirect(inst, target, args, Some((name.clone(), key, branch)))
            };
            let Some(callee) = low.plan.functions.get(&target) else {
                return slow(low);
            };
            let own = low.plan.receivers.contains(&target);
            if !own && !kept_in_words(callee) {
                return slow(low);
            }
            // Which function it is depends on the instance, or where it keeps it.
            if low.mir.replacements(class, index).next().is_some() || !own && low.mir.is_base(class) {
                let found = low.overriding(class, &name, inst);
                if found.is_empty() {
                    return slow(low);
                }
                let wanted = matches!(low.kind(inst.result), Kind::Val(..));
                let (miss, join) = (low.b.create_block(), low.b.create_block());
                low.call_by_class(id, &found, (key, branch), None, wanted, miss, join);
                low.b.switch_to_block(miss);
                low.b.set_cold_block(miss);
                let val = low.aside(slow);
                low.join(&val, join);
                return low.joined(inst, join);
            }
            // The slots are only addressable on an instance that still has
            // exactly the members its class declares.
            let absent = low.constant(PTR, field::ABSENT);
            let mut odd = low.b.ins().icmp(IntCC::Equal, ptr, absent);
            if let Some(watched) = low.watched(target) {
                odd = low.b.ins().bor(odd, watched);
            }
            let (fast, miss, join) = (
                low.b.create_block(),
                low.b.create_block(),
                low.b.create_block(),
            );
            low.b.set_cold_block(miss);
            low.b.ins().brif(odd, miss, &[], fast, &[]);

            low.b.switch_to_block(miss);
            let val = low.aside(slow);
            low.join(&val, join);

            low.b.switch_to_block(fast);
            let typed: Vec<_> = args.iter().copied().zip(callee.params.clone()).collect();
            let extra = match own {
                true if callee.captured.is_empty() => vec![],
                true => vec![key, branch, ptr],
                false => {
                    low.captured_words(callee, target, (class, index), (key, branch, ptr), miss)
                }
            };
            let val = low.direct(target, &typed, &extra, inst.span);
            let val = low.settle(val, inst);
            low.join(&val, join);
            low.joined(inst, join)
        })
    }
    /// Go on in `join` with the result two ways brought there.
    fn joined(&mut self, inst: &InstData, join: ClifBlock) -> Val {
        self.b.switch_to_block(join);
        let Kind::Val(ty, nullable) = *self.kind(inst.result) else {
            return Val::NONE;
        };
        let mut regs = Vec::new();
        abi(ty, nullable, self.plan, &mut regs);
        for t in regs {
            self.b.append_block_param(join, t);
        }
        let regs = self.b.block_params(join).to_vec();
        self.build(ty, nullable, &regs)
    }
    /// What a method captures besides its instance, most often parameters of the
    /// constructor. Goes to `miss` if there is something else in its place.
    fn captured_words(
        &mut self,
        callee: &FnPlan,
        target: FnId,
        (class, index): (u32, usize),
        (key, branch, slots): (V, V, V),
        miss: ClifBlock,
    ) -> Vec<V> {
        let flags = MemFlagsData::trusted();
        let (ask, found) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(ask);
        let entry = self.b.append_block_param(found, PTR);
        // Calls of several methods on one instance do not share an entry.
        let table = self.constant(PTR, field::BOUND);
        let b = &mut self.b;
        let place = b.ins().iadd_imm_s(key, i64::from(target.0));
        let place = b.ins().band_imm_u(place, BOUND as i64 - 1);
        let place = b.ins().imul_imm_s(place, size_of::<Bound>() as i64);
        let at = b.ins().iadd(table, place);
        let [epoch, known, kind] = [
            offset_of!(Bound, epoch),
            offset_of!(Bound, key),
            offset_of!(Bound, kind),
        ]
        .map(|field| b.ins().load(types::I64, flags, at, field as i32));
        let high = b.ins().iconst(types::I64, i64::from(target.0) << 32);
        let branch = b.ins().uextend(types::I64, branch);
        let want = b.ins().bor(branch, high);
        let now = self.context(types::I64, field::EPOCH);
        let b = &mut self.b;
        let other = b.ins().bxor(epoch, now);
        let key_other = b.ins().bxor(known, key);
        let kind_other = b.ins().bxor(kind, want);
        let other = b.ins().bor(other, key_other);
        let other = b.ins().bor(other, kind_other);
        b.ins().brif(other, ask, &[], found, &[BlockArg::Value(at)]);

        self.b.switch_to_block(ask);
        let slot = self.mir.classes[class as usize].fields.len() + index;
        let slot = self.b.ins().iconst(types::I32, slot as i64);
        let noted = self.helper(
            "hidl_rt_captured",
            &[PTR, PTR, types::I32, PTR, types::I64, types::I64],
            PTR,
            &[self.cx, slots, slot, at, key, want],
        );
        let noted_at = BlockArg::Value(noted);
        self.b.ins().brif(noted, found, &[noted_at], miss, &[]);

        self.b.switch_to_block(found);
        let mut out = Vec::new();
        let mut at = offset_of!(Bound, words) as i32;
        // Words are aligned for a word, not for a vector.
        let flags = flags.with_aligned(false);
        for &ty in &callee.captured {
            let mut regs = Vec::new();
            abi(ty, false, self.plan, &mut regs);
            for (reg, offset) in regs.into_iter().zip(word_offsets(ty, self.plan)) {
                out.push(self.b.ins().load(reg, flags, entry, at + offset));
            }
            at += word_bytes(ty, self.plan);
        }
        out
    }
    fn join(&mut self, val: &Val, to: ClifBlock) {
        let mut regs = Vec::new();
        self.flat(val, &mut regs);
        let regs: Vec<BlockArg> = regs.into_iter().map(BlockArg::Value).collect();
        self.b.ins().jump(to, &regs);
    }

    fn core(&mut self, path: &str, inst: &InstData) -> Val {
        let which = intrinsic(path).expect("planned intrinsic");
        if math::any_nan(self.mir, self.me, inst) {
            let (ty, x) = self.any_number(inst.args[1], inst.span);
            let x = self.convert_raw(x, ty, Ty::F64);
            return Val::one(self.b.ins().trunc(x));
        }
        let (ty, x) = self.number(inst.args[1], inst.span);
        Val::one(match which {
            Intrinsic::Unary(stem) => {
                let x = self.convert(x, ty, Ty::F64);
                self.helper(symbol(stem, false), &[types::F64], types::F64, &[x])
            }
            Intrinsic::Binary(stem) => {
                let (other, y) = self.number(inst.args[2], inst.span);
                let x = self.convert(x, ty, Ty::F64);
                let y = self.convert(y, other, Ty::F64);
                self.helper(symbol(stem, false), &[types::F64; 2], types::F64, &[x, y])
            }
            Intrinsic::Trunc => unreachable!("lowered above"),
            Intrinsic::RandomBits | Intrinsic::RandomUnit => {
                let (_, y) = self.number(inst.args[2], inst.span);
                let bits = self.sample(x, y);
                if which == Intrinsic::RandomBits {
                    bits
                } else {
                    let b = &mut self.b;
                    let high = b.ins().ushr_imm_u(bits, 11);
                    let unit = b.ins().fcvt_from_uint(types::F64, high);
                    let scale = b.ins().f64const(9007199254740992.0);
                    b.ins().fdiv(unit, scale)
                }
            }
        })
    }
    /// SplitMix64 at a stream index, as `hidl_std::math::sample`.
    fn sample(&mut self, seed: V, index: V) -> V {
        let b = &mut self.b;
        let next = b.ins().iadd_imm_s(index, 1);
        let gamma = b.ins().iconst(types::I64, 0x9e3779b97f4a7c15_u64 as i64);
        let step = b.ins().imul(next, gamma);
        let mut x = b.ins().iadd(seed, step);
        for (shift, factor) in [(30, 0xbf58476d1ce4e5b9_u64), (27, 0x94d049bb133111eb_u64)] {
            let high = b.ins().ushr_imm_u(x, shift);
            let mixed = b.ins().bxor(x, high);
            let factor = b.ins().iconst(types::I64, factor as i64);
            x = b.ins().imul(mixed, factor);
        }
        let high = b.ins().ushr_imm_u(x, 31);
        b.ins().bxor(x, high)
    }
}

fn zero(b: &mut FunctionBuilder<'_>, ty: ClifType) -> V {
    match ty {
        types::F64 => b.ins().f64const(0.0),
        types::F32 => b.ins().f32const(0.0),
        types::F32X4 => {
            let zero = b.ins().f32const(0.0);
            b.ins().splat(types::F32X4, zero)
        }
        ty => b.ins().iconst(ty, 0),
    }
}

fn symbol(stem: &str, narrow: bool) -> &'static str {
    macro_rules! names {
        ($($stem:literal $wide:literal $narrow:literal;)*) => {
            match (stem, narrow) {
                $(($stem, false) => $wide, ($stem, true) => $narrow,)*
                _ => unreachable!("no helper for {stem}"),
            }
        };
    }
    // They give degrees.
    match stem {
        "asin" => return "hidl_rt_asin",
        "acos" => return "hidl_rt_acos",
        "atan" => return "hidl_rt_atan",
        "atan2" => return "hidl_rt_atan2",
        _ => {}
    }
    names! {
        "sin" "hidl_rt_sin" "hidl_rt_sinf";
        "cos" "hidl_rt_cos" "hidl_rt_cosf";
        "tan" "hidl_rt_tan" "hidl_rt_tanf";
        "exp" "hidl_rt_exp" "hidl_rt_expf";
        "exp2" "hidl_rt_exp2" "hidl_rt_exp2f";
        "log" "hidl_rt_log" "hidl_rt_logf";
        "log2" "hidl_rt_log2" "hidl_rt_log2f";
        "log10" "hidl_rt_log10" "hidl_rt_log10f";
        "cbrt" "hidl_rt_cbrt" "hidl_rt_cbrtf";
        "round" "hidl_rt_round" "hidl_rt_roundf";
        "pow" "hidl_rt_pow" "hidl_rt_powf";
        "hypot" "hidl_rt_hypot" "hidl_rt_hypotf";
    }
}

fn predecessors(f: &Function, order: &[Block]) -> BTreeMap<Block, Vec<Block>> {
    let mut out: BTreeMap<Block, Vec<Block>> = order.iter().map(|&b| (b, Vec::new())).collect();
    for &b in order {
        for e in f.blocks[b].end.as_ref().expect("planned").term.edges() {
            out.get_mut(&e.target).expect("reachable").push(b);
        }
    }
    out
}

/// The blocks of each loop, by its edge back to the start.
fn loops(f: &Function, order: &[Block], preds: &BTreeMap<Block, Vec<Block>>) -> Vec<BTreeSet<Block>> {
    let position: BTreeMap<Block, usize> = order.iter().enumerate().map(|(i, &b)| (b, i)).collect();
    let mut out = Vec::new();
    for (i, &from) in order.iter().enumerate() {
        for edge in f.blocks[from].end.as_ref().expect("planned").term.edges() {
            let head = edge.target;
            if position[&head] > i {
                continue;
            }
            let (mut within, mut left) = (BTreeSet::from([head]), vec![from]);
            while let Some(block) = left.pop() {
                if within.insert(block) {
                    left.extend(&preds[&block]);
                }
            }
            out.push(within);
        }
    }
    out
}
/// Immediate dominators by the usual iteration over reverse postorder.
fn dominators(f: &Function, order: &[Block]) -> BTreeMap<Block, Block> {
    let position: BTreeMap<Block, usize> = order.iter().enumerate().map(|(i, &b)| (b, i)).collect();
    let preds = predecessors(f, order);
    let mut idom: Vec<Option<usize>> = vec![None; order.len()];
    idom[0] = Some(0);
    loop {
        let mut changed = false;
        for (i, b) in order.iter().enumerate().skip(1) {
            let mut new: Option<usize> = None;
            for p in &preds[b] {
                let p = position[p];
                if idom[p].is_none() {
                    continue;
                }
                new = Some(match new {
                    None => p,
                    Some(mut a) => {
                        let mut c = p;
                        while a != c {
                            while a > c {
                                a = idom[a].expect("processed");
                            }
                            while c > a {
                                c = idom[c].expect("processed");
                            }
                        }
                        a
                    }
                });
            }
            if idom[i] != new {
                idom[i] = new;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    order
        .iter()
        .enumerate()
        .filter_map(|(i, &b)| Some((b, order[idom[i]?])))
        .collect()
}

/// For each call and each change of a list's length, the instances, buffers and
/// lists still used after it.
fn live_references(f: &Function, plan: &FnPlan, order: &[Block]) -> BTreeMap<Inst, Vec<Value>> {
    let addressed = |t| matches!(t, Ty::Class(_) | Ty::Buf(_) | Ty::List(_));
    let tracked = |v: &Value| match &plan.kinds[v.0 as usize] {
        Kind::Val(t, _) => addressed(*t),
        Kind::Captured(i) => addressed(plan.captured[*i]),
        _ => false,
    };
    // A bound method uses its receiver at the call.
    let uses = |v: Value, live: &mut BTreeSet<Value>| {
        let v = match &plan.kinds[v.0 as usize] {
            Kind::Method { recv, .. } => *recv,
            _ => v,
        };
        if tracked(&v) {
            live.insert(v);
        }
    };
    let mut entry: BTreeMap<Block, BTreeSet<Value>> = BTreeMap::new();
    let mut out = BTreeMap::new();
    loop {
        let mut changed = false;
        for &b in order.iter().rev() {
            let block = &f.blocks[b];
            let mut live = BTreeSet::new();
            let end = block.end.as_ref().expect("planned");
            for e in end.term.edges() {
                live.extend(entry.get(&e.target).into_iter().flatten().copied());
                for &a in &e.args {
                    uses(a, &mut live);
                }
            }
            match &end.term {
                Term::Return(Some(v)) | Term::Branch(v, _) => uses(*v, &mut live),
                _ => {}
            }
            for &i in block.insts.iter().rev() {
                let inst = &f.insts[i];
                live.remove(&inst.result);
                if matches!(
                    inst.op,
                    Op::Call | Op::CallDyn | Op::CallStatic { .. } | Op::ListPush | Op::ListPop
                ) || plan.dynamic.contains(&i)
                {
                    out.insert(i, live.iter().copied().collect());
                }
                // An exit does not follow the references it hands over.
                if inst.op == crate::leaves::END {
                    continue;
                }
                for &a in &inst.args {
                    uses(a, &mut live);
                }
            }
            for p in &block.params {
                live.remove(p);
            }
            if entry.get(&b) != Some(&live) {
                entry.insert(b, live);
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}
