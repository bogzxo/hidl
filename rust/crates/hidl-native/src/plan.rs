//! What compiled code may assume about each MIR value.
//!
//! MIR keeps `dynamic` wherever the source has no annotation: a method looked
//! up on an instance, the result of `core.math.pow`, the join of a `switch`.
//! Most of those have one possible type. This pass finds it, so the backend
//! can keep the value in registers, and names the first construct that has
//! none. A function either compiles whole or stays with the interpreter; no
//! compiled function ever computes a placeholder (I1).
//!
//! Functions of behaviours are the exception to "no type, no code". They read
//! host objects in nearly every line, so what has no type there is a
//! [`Ty::Any`]: the interpreter keeps the value and runs the operations on it,
//! and the arithmetic around it still happens in registers. Other functions get
//! that as a second try, if reading, writing and calling is all they do with
//! such values.

use crate::awaits::Awaits;
use crate::joins::{self, Join, Source};
use crate::backend::math::width;
use crate::making::{Making, Recipe as MakingRecipe};
use crate::routes::reads;
use crate::rt::{BOUND_WORDS, MAX_SLOT, WORDS};
use hidl_compiler::mir::{
    Binary, Block, BufferElem, Def, Element, FnId, Function, Global, Inst, InstData, Module, Op,
    SpatialOp, Term, Type as MirType, Unit, Value,
};
use hidl_compiler::{Profile, Program};
use hidl_runtime::prelude::{Math, Width};
use hidl_runtime::vm::routes::Hint;
use std::collections::{BTreeMap, BTreeSet};

/// A type compiled code holds in registers. Class and enum values may be null.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Bool,
    F32,
    F64,
    /// An angle, as the `f64` that counts its degrees.
    Angle,
    /// Two to four `f32` lanes.
    Vec(u8),
    /// One vector register: `x, y, z, w`.
    Quat,
    /// Four vector registers, one a column.
    Mat4,
    Buf(BufferElem),
    Class(u32),
    Enum(u32),
    /// An instance of a shape, which never changes once made.
    Record(u32),
    /// A `list<T>` whose elements [`Layouts::element`] accepts.
    List(Element),
    /// Any value, in a register of the interpreter. Null is one of them.
    Any,
}

impl Ty {
    pub fn number(self) -> bool {
        matches!(self, Ty::Int | Ty::F32 | Ty::F64)
    }
    /// Whether its words are the value itself, wherever that is.
    pub fn plain(self) -> bool {
        self.number() || matches!(self, Ty::Bool | Ty::Angle | Ty::Vec(_) | Ty::Quat | Ty::Mat4)
    }
    pub fn mir(self) -> MirType {
        match self {
            Ty::Int => MirType::Int,
            Ty::Bool => MirType::Bool,
            Ty::F32 => MirType::F32,
            Ty::F64 => MirType::F64,
            Ty::Angle => MirType::Measure(Unit::Deg),
            Ty::Vec(2) => MirType::Vec2,
            Ty::Vec(3) => MirType::Vec3,
            Ty::Vec(_) => MirType::Vec4,
            Ty::Quat => MirType::Quat,
            Ty::Mat4 => MirType::Mat4,
            Ty::Buf(e) => MirType::Buffer(e.to_element()),
            Ty::Class(c) => MirType::Class(c),
            Ty::Enum(e) => MirType::Enum(e),
            Ty::Record(r) => MirType::Record(r),
            Ty::List(e) => MirType::List(e),
            Ty::Any => MirType::Dynamic,
        }
    }
}

/// What the analysis knows about a value.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// No definition reaches it (yet).
    Never,
    Null,
    /// A `Ty`; the flag says it may be null as well.
    Val(Ty, bool),
    Func(FnId),
    /// A member of the sealed `core` tree, by path.
    Core(String),
    /// Method `index` of the class of `recv`, not called yet.
    Method {
        class: u32,
        index: usize,
        recv: Value,
    },
    /// The cell of capture `n`, which is never written.
    Captured(usize),
    /// A text literal, which only names a field of a new record.
    Text(String),
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariantPlan {
    pub tag: u32,
    pub identity: String,
    pub payload: Vec<Ty>,
}
/// Registers of an enum: its tag, then `words` payload words. Payload `i`
/// starts at the same word in every case.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumPlan {
    pub words: usize,
    pub offsets: Vec<usize>,
    pub variants: Vec<VariantPlan>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ClassPlan {
    /// `None` for a slot whose values compiled code cannot hold.
    pub fields: Vec<Option<Ty>>,
    /// Slots of a finished instance: its fields, then its methods.
    pub slots: usize,
    /// The class and those it builds on, the nearest first.
    pub line: Vec<u32>,
}
/// A shape: the names of its fields in declared order, and their types where
/// compiled code can hold them.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordPlan {
    pub fields: Vec<(String, Option<Ty>)>,
}
/// How to make a record: its fields in order, `None` standing for null.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordRecipe {
    pub shape: u32,
    /// Fields the source spelled out, when defaults filled in the others.
    pub supplied: Option<u32>,
    pub fields: Vec<(String, Option<(Ty, bool)>)>,
}
/// How to make a call through the interpreter. `None` stands for null.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub target: FnId,
    pub method: Option<String>,
    pub args: Vec<Option<(Ty, bool)>>,
    pub result: Option<(Ty, bool)>,
}
/// An operand of a [`Dynamic`]. All but the first are the same every time.
#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Value(Ty, bool),
    Null,
    Text(String),
    Func(FnId),
    Core(String),
}
/// How to run an instruction by the interpreter's rules.
#[derive(Clone, Debug, PartialEq)]
pub struct Dynamic {
    pub function: FnId,
    /// The instruction, or nothing to pass on the only operand.
    pub inst: Option<u32>,
    pub args: Vec<Operand>,
    pub result: Option<(Ty, bool)>,
    /// Whether it can move the fields, elements or buffers compiled code has
    /// the addresses of.
    pub moves: bool,
}
/// One name on a [`Route`], or a field of a class that the compiler knows no
/// type for.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub inst: u32,
    pub name: String,
    /// The class and its slot, if it is such a field.
    pub slot: Option<(u32, u16)>,
}
/// What is done with the value at the end of a [`Route`].
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Write a field of it.
    Put {
        name: String,
        value: Operand,
        /// Whether the name is one that some objects of the engine only show.
        shown: bool,
    },
    /// Read an entry of the map it is.
    Index { key: Operand },
    /// Call it.
    Call { args: Vec<Operand> },
    /// Call a host function. There is no value then.
    Host { host: u32, args: Vec<Operand> },
}
/// What the result of a [`Route`] has to be, or is turned into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    /// With the type where that is a plain value.
    Guard(Option<Ty>),
    Cast(Ty),
    Null,
}
/// Instructions on values without a type that run as one, see
/// [`crate::routes`]. Each goes with the instruction it stands for, which the
/// interpreter's rules decide about when it is not the plain case.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub function: FnId,
    pub start: Option<Operand>,
    pub reads: Vec<Read>,
    /// The number of the first of its [`Hint`]s among [`Layouts::hints`]. Each
    /// read has one, and what it does the one behind them.
    pub hints: u32,
    pub act: Option<(u32, Act)>,
    pub check: Option<(u32, Check)>,
    pub result: Option<(Ty, bool)>,
}
impl Route {
    /// How many hints it has.
    pub fn hinted(&self) -> usize {
        self.reads.len() + usize::from(self.act.is_some())
    }
}
/// Where an [`Exit`] finds the value of a register.
#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    Plain(Operand),
    /// A captured cell, of which compiled code has the content.
    Cell(Ty),
    /// The method of this name, bound to the instance.
    Method(Ty, bool, String),
    /// A number in the source, by its bits.
    Literal(Ty, u64),
    /// What the act of a [`Route`] gave, which the route could not check.
    Passed,
}
/// A place where compiled code can stop: before the instruction `pc`, or
/// during the call it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Exit {
    pub function: FnId,
    pub pc: u32,
    /// The registers still needed there. The flag marks floats whose NaN is
    /// not the interpreter's yet.
    pub values: Vec<(u32, Kept, bool)>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layouts {
    pub classes: Vec<ClassPlan>,
    pub enums: Vec<Option<EnumPlan>>,
    pub globals: Vec<Option<Ty>>,
    pub calls: Vec<Recipe>,
    pub records: Vec<RecordPlan>,
    pub literals: Vec<RecordRecipe>,
    pub dynamics: Vec<Dynamic>,
    pub routes: Vec<Route>,
    /// Where the routes found their names last. Compiled code looks there too.
    pub hints: Box<[Hint]>,
    pub makings: Vec<MakingRecipe>,
    pub exits: Vec<Exit>,
    /// Words of the largest exit.
    pub exit_words: usize,
}

/// Words of an enum payload that still fit the return registers.
const ENUM_WORDS: usize = 5;

impl Layouts {
    pub fn new(program: &Program) -> Self {
        let mir = program.mir();
        let mut out = Self::default();
        for shape in program.shapes() {
            let fields = shape.fields.iter().enumerate().map(|(i, f)| {
                let ty = Some(&f.ty).filter(|_| i <= usize::from(MAX_SLOT));
                (f.name.clone(), ty.and_then(|t| builtin(t)))
            });
            out.records.push(RecordPlan {
                fields: fields.collect(),
            });
        }
        for e in &mir.enums {
            let plan = (|| {
                let variants = e
                    .variants
                    .iter()
                    .map(|v| {
                        let payload = v.payload_types.iter().map(|&t| scalar(t));
                        Some(VariantPlan {
                            tag: v.tag,
                            identity: v.identity.clone(),
                            payload: payload.collect::<Option<_>>()?,
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                let most = variants.iter().map(|v| v.payload.len()).max().unwrap_or(0);
                let mut offsets = Vec::with_capacity(most);
                let mut words = 0;
                for i in 0..most {
                    offsets.push(words);
                    words += variants
                        .iter()
                        .filter_map(|v| v.payload.get(i))
                        .map(|t| match t {
                            Ty::Vec(3 | 4) | Ty::Quat => 2,
                            Ty::Mat4 => 8,
                            _ => 1,
                        })
                        .max()
                        .unwrap_or(0);
                }
                (words <= ENUM_WORDS).then_some(EnumPlan {
                    words,
                    offsets,
                    variants,
                })
            })();
            out.enums.push(plan);
        }
        for c in &mir.classes {
            let small = c.fields.len() <= usize::from(MAX_SLOT);
            let fields = c.fields.iter().map(|&(_, t)| out.ty(t).filter(|_| small));
            out.classes.push(ClassPlan {
                fields: fields.collect(),
                slots: c.fields.len() + c.methods.len(),
                line: mir.line(c.id).collect(),
            });
        }
        out.globals = mir.globals.values().map(|g| out.ty(g.ty)).collect();
        out
    }

    /// The register type of a declared type.
    pub fn ty(&self, ty: MirType) -> Option<Ty> {
        Some(match ty {
            MirType::Buffer(e) => Ty::Buf(e.to_buffer_elem()?),
            MirType::Class(c) => Ty::Class(c),
            MirType::Enum(e) if self.enums.get(e as usize)?.is_some() => Ty::Enum(e),
            MirType::Record(r) if self.records.get(r as usize).is_some() => Ty::Record(r),
            MirType::List(e) => self.element(e).map(|_| Ty::List(e))?,
            ty => return scalar(ty),
        })
    }

    /// The register type of the elements of a `list<el>`. Bytes, texts and
    /// measures stay with the interpreter.
    pub fn element(&self, el: Element) -> Option<Ty> {
        match el {
            Element::U8 | Element::Measure(_) => None,
            el => self.ty(el.ty()),
        }
    }

    /// Words a value takes in the word form of [`crate::rt`].
    pub fn words(&self, ty: Ty) -> usize {
        match ty {
            Ty::Enum(e) => 1 + self.enums[e as usize].as_ref().map_or(0, |e| e.words),
            ty => words(ty),
        }
    }

    fn kind(&self, ty: MirType) -> Kind {
        match ty {
            MirType::Null | MirType::Unit => Kind::Null,
            ty => match self.ty(ty) {
                Some(t) => Kind::Val(t, false),
                None => Kind::Unknown(format!("a value of type {ty:?}")),
            },
        }
    }
}

/// The type a shape field spells, when it is a built-in one. Other names
/// depend on the imports of the file that declares the shape.
fn builtin(name: &str) -> Option<Ty> {
    match name {
        "vec2" => Some(Ty::Vec(2)),
        "vec3" => Some(Ty::Vec(3)),
        "vec4" => Some(Ty::Vec(4)),
        "quat" => Some(Ty::Quat),
        "mat4" => Some(Ty::Mat4),
        name => scalar(Element::parse(name)?.ty()),
    }
}

fn scalar(ty: MirType) -> Option<Ty> {
    Some(match ty {
        MirType::Int => Ty::Int,
        MirType::Bool => Ty::Bool,
        MirType::F32 => Ty::F32,
        MirType::F64 => Ty::F64,
        MirType::Measure(Unit::Deg) => Ty::Angle,
        MirType::Vec2 => Ty::Vec(2),
        MirType::Vec3 => Ty::Vec(3),
        MirType::Vec4 => Ty::Vec(4),
        MirType::Quat => Ty::Quat,
        MirType::Mat4 => Ty::Mat4,
        _ => return None,
    })
}

/// A compiled function: its registers in and out, and what each value holds.
#[derive(Clone, Debug, Default)]
pub struct FnPlan {
    pub params: Vec<Ty>,
    /// Contents of the captured cells, passed by value after the parameters.
    pub captured: Vec<Ty>,
    pub result: Option<(Ty, bool)>,
    pub kinds: Vec<Kind>,
    /// Compiled functions it calls directly.
    pub calls: BTreeSet<FnId>,
    /// It or something it calls may enter the interpreter, or grow or shrink
    /// a list, so its callers look addresses up again.
    pub enters_vm: bool,
    /// It or something it calls may run code this plan has not seen, such as
    /// a method the host replaced.
    pub foreign: bool,
    /// It or something it calls has math functions of the prelude in its code.
    pub math: bool,
    /// Whether it may hold values without a type.
    pub wild: bool,
    /// Instructions the interpreter's rules run.
    pub dynamic: BTreeSet<Inst>,
    /// Of a constructor, how it makes the instance.
    pub making: Option<Making>,
    /// The values a debugger reads as variables.
    pub shown: BTreeSet<Value>,
}
/// Words of a value in a signature.
pub fn words(ty: Ty) -> usize {
    match ty {
        Ty::Buf(_) | Ty::List(_) => 4,
        Ty::Class(_) | Ty::Record(_) => 3,
        Ty::Vec(3..) | Ty::Quat => 2,
        Ty::Mat4 => 8,
        Ty::Enum(_) => 1 + ENUM_WORDS,
        _ => 1,
    }
}

pub struct ModulePlan {
    pub layouts: Layouts,
    pub functions: BTreeMap<FnId, FnPlan>,
    pub rejected: BTreeMap<FnId, String>,
    pub uses_core: bool,
    /// Whether compiled code counts the instructions it runs and looks at the
    /// budget, which every profile but Release does.
    pub steps: bool,
    /// What compiles of the functions that end in the interpreter, see
    /// [`crate::leaves`].
    pub bodies: BTreeMap<FnId, Function>,
    /// Ways into the middle of functions. Their numbers follow those of the
    /// program's own functions, and they are among [`Self::functions`].
    pub joins: BTreeMap<FnId, Join>,
    /// The number of the first block of each function, if compiled code counts
    /// how often it enters a block, see [`hidl_runtime::vm::block_offsets`].
    pub blocks: Option<Vec<u32>>,
    /// Steps of the functions that run a bounded number of them. They leave
    /// looking at the budget to their callers.
    pub bounds: BTreeMap<FnId, u32>,
    /// Methods that capture nothing but their own instance.
    pub receivers: BTreeSet<FnId>,
    /// Values of immutable globals initialised with a literal.
    pub constants: Vec<Option<Op>>,
}

/// Facts about the whole module the per-function analysis needs.
struct Shared<'a> {
    mir: &'a Module,
    program: &'a Program,
    layouts: Layouts,
    constants: Vec<Option<Op>>,
    /// Cells written after creation, by cell.
    written: Vec<bool>,
    /// The cell holding `this`, for each constructor.
    receiver: BTreeMap<FnId, hidl_compiler::mir::Cell>,
    awaits: Awaits,
    enclosed: BTreeSet<FnId>,
    makings: BTreeMap<FnId, Making>,
}

impl ModulePlan {
    pub fn new(program: &Program) -> Self {
        let mir = program.mir();
        let mut written = vec![false; mir.cells.len()];
        let mut receiver = BTreeMap::new();
        for (id, f) in mir.functions.iter() {
            for inst in f.insts.values() {
                match &inst.op {
                    Op::WriteCell => {
                        if let MirType::Cell(c) = f.values[inst.args[0]].ty {
                            written[c.0 as usize] = true;
                        }
                    }
                    Op::NewCell(c) => {
                        if let Def::Inst(def) = f.values[inst.args[0]].def
                            && f.insts[def].op == Op::Object
                        {
                            receiver.insert(id, *c);
                        }
                    }
                    _ => {}
                }
            }
        }
        let layouts = Layouts::new(program);
        let makings = mir.functions.iter();
        let makings = makings.filter_map(|(id, f)| Some((id, Making::of(mir, &layouts, f)?)));
        let bodies = crate::leaves::bodies(mir);
        let shared = Shared {
            mir,
            program,
            makings: makings.collect(),
            layouts,
            constants: constants(mir),
            written,
            receiver,
            awaits: Awaits::new(program),
            enclosed: enclosed(mir),
        };
        // Untyped results depend on the callees, and a callee found to need
        // the interpreter may take its callers with it, so start with every
        // candidate and repeat until the rejected set stops growing.
        let mut rejected: BTreeMap<FnId, String> = BTreeMap::new();
        let mut functions: BTreeMap<FnId, FnPlan> = BTreeMap::new();
        // Why a function that gets a second try did not compile with types.
        let mut first: BTreeMap<FnId, String> = BTreeMap::new();
        for (id, f) in mir.functions.iter() {
            let plan = shared.signature(id, f, shared.host_facing(f));
            let plan = plan.or_else(|why| {
                first.insert(id, why);
                shared.signature(id, f, true)
            });
            match plan {
                Ok(plan) => {
                    functions.insert(id, plan);
                }
                Err(why) => {
                    rejected.insert(id, first.remove(&id).unwrap_or(why));
                }
            }
        }
        loop {
            for plan in functions.values_mut() {
                plan.kinds.clear();
            }
            let mut results: BTreeMap<FnId, Kind> = functions
                .iter()
                .map(|(&id, plan)| (id, shared.declared_result(id, plan)))
                .collect();
            let mut pending: BTreeSet<FnId> = functions.keys().copied().collect();
            let mut failed = BTreeMap::new();
            while let Some(id) = pending.pop_first() {
                let f = bodies.get(&id).unwrap_or(&mir.functions[id]);
                let plan = functions.get_mut(&id).expect("pending");
                match shared.infer(id, f, plan, &results) {
                    Ok(result) => {
                        if results[&id] != result {
                            results.insert(id, result);
                            pending.extend(callers(mir, id).filter(|c| results.contains_key(c)));
                        }
                    }
                    Err(why) => {
                        failed.insert(id, why);
                    }
                }
            }
            for (&id, plan) in &mut functions {
                match &results[&id] {
                    Kind::Null => plan.result = None,
                    Kind::Val(t, n) => plan.result = Some((*t, *n)),
                    // It may wait for a function that just failed.
                    Kind::Never if plan.wild && !failed.is_empty() => {}
                    Kind::Never => {
                        failed
                            .entry(id)
                            .or_insert_with(|| "it never returns".into());
                    }
                    other => {
                        failed
                            .entry(id)
                            .or_insert_with(|| format!("returns {}", describe(other)));
                    }
                }
            }
            if failed.is_empty() {
                for (&id, plan) in &functions {
                    let f = bodies.get(&id).unwrap_or(&mir.functions[id]);
                    if first.contains_key(&id) && !shared.worth_it(f, plan) {
                        failed.insert(id, String::new());
                    }
                }
            }
            if failed.is_empty() {
                break;
            }
            for (id, why) in failed {
                let plan = functions.remove(&id).expect("it just failed");
                if !plan.wild
                    && let Ok(plan) = shared.signature(id, &mir.functions[id], true)
                {
                    first.insert(id, why);
                    functions.insert(id, plan);
                    continue;
                }
                rejected.insert(id, first.remove(&id).unwrap_or(why));
            }
        }
        let marks: [fn(&mut FnPlan) -> &mut bool; 3] =
            [|p| &mut p.enters_vm, |p| &mut p.foreign, |p| &mut p.math];
        for mark in marks {
            let mut marked: BTreeSet<FnId> = functions
                .iter_mut()
                .filter_map(|(&id, p)| (*mark(p)).then_some(id))
                .collect();
            while let Some(id) = marked.pop_first() {
                for (&caller, plan) in &mut functions {
                    if plan.calls.contains(&id) && !std::mem::replace(mark(plan), true) {
                        marked.insert(caller);
                    }
                }
            }
        }
        let receivers = functions
            .keys()
            .copied()
            .filter(|&id| shared.captures_receiver(id))
            .collect();
        let mut joins = BTreeMap::new();
        for (join, plan) in shared.joins(&functions) {
            let id = FnId((mir.functions.len() + joins.len()) as u32);
            functions.insert(id, plan);
            joins.insert(id, join);
        }
        let uses_core = functions
            .values()
            .flat_map(|p| &p.kinds)
            .any(|k| matches!(k, Kind::Core(_)));
        Self {
            receivers,
            layouts: shared.layouts,
            functions,
            rejected,
            uses_core,
            steps: program.profile() != Profile::Release,
            bodies,
            joins,
            blocks: None,
            bounds: BTreeMap::new(),
            constants: shared.constants,
        }
    }
}

fn callers(mir: &Module, target: FnId) -> impl Iterator<Item = FnId> {
    // Methods are reached through their class, so ask every instruction.
    mir.functions.iter().filter_map(move |(id, f)| {
        let method = mir
            .classes
            .iter()
            .flat_map(|c| &c.methods)
            .find(|(_, m)| *m == target)
            .map(|(name, _)| name);
        f.insts
            .values()
            .any(|i| match &i.op {
                Op::Function(t) | Op::CallStatic { target: t } => *t == target,
                Op::Member(name) => method == Some(name),
                _ => false,
            })
            .then_some(id)
    })
}

/// Functions that are only entered through their closures, as the hooks of
/// behaviours are.
fn enclosed(mir: &Module) -> BTreeSet<FnId> {
    let insts = || mir.functions.values().flat_map(|f| f.insts.values());
    let mut out: BTreeSet<FnId> = insts()
        .filter_map(|inst| match inst.op {
            Op::Closure(id) => Some(id),
            _ => None,
        })
        .collect();
    for inst in insts() {
        if let Op::Function(id) | Op::CallStatic { target: id } = inst.op {
            out.remove(&id);
        }
    }
    let asked: BTreeSet<&str> = insts()
        .filter_map(|inst| match &inst.op {
            Op::Member(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    for (name, id) in mir.classes.iter().flat_map(|c| &c.methods) {
        if asked.contains(name.as_str()) {
            out.remove(id);
        }
    }
    out
}

/// Immutable globals whose only initialiser is a scalar literal.
fn constants(mir: &Module) -> Vec<Option<Op>> {
    let mut found: Vec<(usize, Option<Op>)> = vec![(0, None); mir.globals.len()];
    for f in mir.functions.values() {
        for inst in f.insts.values() {
            let (Op::Init(g) | Op::Store(g)) = inst.op else {
                continue;
            };
            let entry = &mut found[g.0 as usize];
            entry.0 += 1;
            entry.1 = match f.values[inst.args[0]].def {
                Def::Inst(def) => Some(f.insts[def].op.clone()),
                Def::Param(..) => None,
            };
        }
    }
    found
        .into_iter()
        .zip(mir.globals.values())
        .map(|((writes, op), g)| {
            op.filter(|op| {
                writes == 1
                    && !g.mutable
                    && matches!(
                        (op, g.ty),
                        (Op::Int(_), MirType::Int)
                            | (Op::Bool(_), MirType::Bool)
                            | (Op::F32(_), MirType::F32)
                            | (Op::F64(_), MirType::F64)
                    )
            })
        })
        .collect()
}

fn describe(kind: &Kind) -> String {
    match kind {
        Kind::Never => "an unreachable value".into(),
        Kind::Null => "null".into(),
        Kind::Val(t, _) => format!("a {:?}", t.mir()),
        Kind::Func(_) => "a function".into(),
        Kind::Core(p) => format!("core.{p}"),
        Kind::Method { .. } => "a bound method".into(),
        Kind::Captured(_) => "a captured cell".into(),
        Kind::Text(_) => "a text".into(),
        Kind::Unknown(why) => why.clone(),
    }
}

fn join(a: &Kind, b: &Kind) -> Kind {
    use Kind::*;
    match (a, b) {
        (Never, k) | (k, Never) => k.clone(),
        (Null, Val(Ty::Any, _)) | (Val(Ty::Any, _), Null) => Val(Ty::Any, false),
        // A bound method names a register that need not dominate the join.
        (Method { .. }, _) | (_, Method { .. }) => Unknown("a method kept in a variable".into()),
        (a, b) if a == b => a.clone(),
        (Null, Val(t, _)) | (Val(t, _), Null) => Val(*t, !matches!(t, Ty::Class(_) | Ty::Enum(_))),
        (Val(a, n), Val(b, m)) if a == b => Val(*a, *n || *m),
        (Unknown(why), _) | (_, Unknown(why)) => Unknown(why.clone()),
        (a, b) => Unknown(format!("{} or {}", describe(a), describe(b))),
    }
}

/// `core` members compiled code computes itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intrinsic {
    /// A machine instruction.
    Trunc,
    /// The software implementation `core` uses, by symbol stem.
    Unary(&'static str),
    Binary(&'static str),
    RandomBits,
    RandomUnit,
}
pub fn intrinsic(path: &str) -> Option<Intrinsic> {
    use Intrinsic::*;
    Some(match path {
        "math.trunc" => Trunc,
        "math.exp" => Unary("exp"),
        "math.exp2" => Unary("exp2"),
        "math.log" => Unary("log"),
        "math.log2" => Unary("log2"),
        "math.log10" => Unary("log10"),
        "math.cbrt" => Unary("cbrt"),
        "math.pow" => Binary("pow"),
        "math.hypot" => Binary("hypot"),
        "random.bits" => RandomBits,
        "random.unit" => RandomUnit,
        _ => return None,
    })
}

/// Width both operands convert to for `+ - * / %`, by the VM's rules.
pub fn arithmetic(a: Ty, b: Ty) -> Option<Ty> {
    Some(match (a, b) {
        (Ty::Int, Ty::Int) => Ty::Int,
        (Ty::F64, Ty::F64 | Ty::Int) | (Ty::Int, Ty::F64) => Ty::F64,
        (a, b) if a.number() && b.number() => Ty::F32,
        _ => return None,
    })
}

pub fn reverse_postorder(f: &Function) -> Vec<Block> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::with_capacity(f.blocks.len());
    let mut stack = vec![(Block(0), false)];
    while let Some((b, done)) = stack.pop() {
        if done {
            order.push(b);
            continue;
        }
        if !seen.insert(b) {
            continue;
        }
        stack.push((b, true));
        if let Some(end) = &f.blocks[b].end {
            for e in end.term.edges().iter().rev() {
                if !seen.contains(&e.target) {
                    stack.push((e.target, false));
                }
            }
        }
    }
    order.reverse();
    order
}

/// Most steps a function may leave to its callers.
const BOUND_LIMIT: u32 = 2000;

impl ModulePlan {
    /// What compiles of a function.
    pub fn body<'a>(&'a self, mir: &'a Module, id: FnId) -> &'a Function {
        if let Some(join) = self.joins.get(&id) {
            return &join.body;
        }
        self.bodies.get(&id).unwrap_or(&mir.functions[id])
    }
    /// The function of the program that `id` is a part of.
    pub fn source(&self, id: FnId) -> FnId {
        self.joins.get(&id).map_or(id, |join| join.function)
    }
    /// Steps of all instructions of `f` and of the calls that do not look at
    /// the budget themselves.
    pub fn length(&self, mir: &Module, me: &FnPlan, f: &Function) -> u32 {
        let calls = f.insts.values().filter_map(|inst| match inst.op {
            // A method that is called directly does not look either.
            Op::Call | Op::CallDyn => match me.kinds[inst.args[0].0 as usize] {
                Kind::Method { class, index, .. } => {
                    let (_, target) = mir.classes[class as usize].methods[index];
                    let target = mir.called_with(target, inst.args.len() - 1);
                    self.bounds.get(&target).copied()
                }
                _ => self.bounded(me, inst),
            },
            _ => self.bounded(me, inst),
        });
        let own = f.insts.len() + f.blocks.len();
        calls.fold(own as u32, u32::saturating_add)
    }
    /// The steps of the bounded function an instruction of `me` calls.
    pub fn bounded(&self, me: &FnPlan, inst: &InstData) -> Option<u32> {
        let target = match &inst.op {
            Op::CallStatic { target } => target,
            Op::Call | Op::CallDyn => match &me.kinds[inst.args[0].0 as usize] {
                Kind::Func(target) => target,
                _ => return None,
            },
            _ => return None,
        };
        self.bounds.get(target).copied()
    }
    /// Whether `me` can call a compiled function with these arguments. Only a
    /// constructor takes types that its declaration does not name.
    pub fn suits(&self, me: &FnPlan, target: FnId, args: &[Value]) -> bool {
        let Some(callee) = self.functions.get(&target) else {
            return false;
        };
        callee.making.is_none() || suits(me, args, &callee.params)
    }
    /// Find the bounded functions, given callees before their callers.
    pub fn find_bounds(&mut self, program: &Program, order: &[FnId]) {
        for &id in order {
            let (me, f) = (&self.functions[&id], self.body(program.mir(), id));
            let order = reverse_postorder(f);
            let place = |b: Block| order.iter().position(|&o| o == b);
            let loops = order.iter().enumerate().any(|(i, &b)| {
                let end = f.blocks[b].end.as_ref().expect("planned");
                end.term.edges().iter().any(|e| place(e.target) <= Some(i))
            });
            let known = me.calls.iter().all(|c| self.bounds.contains_key(c));
            let steps = self.length(program.mir(), me, f);
            if self.steps
                && !self.joins.contains_key(&id)
                && !loops
                && !me.foreign && known && steps <= BOUND_LIMIT {
                self.bounds.insert(id, steps);
            }
        }
    }
}

type Checked<T> = Result<T, String>;

/// Whether these values of a function are what `params` hold.
fn suits(plan: &FnPlan, args: &[Value], params: &[Ty]) -> bool {
    args.iter().zip(params).all(|(&a, &want)| {
        let kind = &plan.kinds[a.0 as usize];
        match (kind, want) {
            (kind, Ty::Any) => plan.wild && boxable(kind),
            (Kind::Null, Ty::Class(_) | Ty::Enum(_)) => true,
            (Kind::Val(ty, _), Ty::Class(_)) => *ty == want,
            (Kind::Val(ty, nullable), _) => *ty == want && !nullable,
            _ => false,
        }
    })
}

fn kind_of(plan: &FnPlan, v: Value) -> &Kind {
    &plan.kinds[v.0 as usize]
}

/// Whether the interpreter can be given a value of this kind.
fn boxable(kind: &Kind) -> bool {
    use Kind::*;
    matches!(kind, Null | Val(..) | Text(_) | Func(_) | Core(_))
}
/// The kind of a value once the interpreter has it.
fn boxed(kind: Kind) -> Kind {
    match kind {
        Kind::Text(_) | Kind::Func(_) | Kind::Core(_) => Kind::Val(Ty::Any, false),
        kind => kind,
    }
}
/// Whether an instruction may give an instance new fields, change the length of
/// a list or run code that does.
pub(crate) fn moves(op: &Op) -> bool {
    !matches!(
        op,
        Op::Box
            | Op::Literal(..)
            | Op::Copy
            | Op::Str(_)
            | Op::Function(_)
            | Op::Effect(_)
            | Op::Core
            | Op::Load(_)
            | Op::Member(_)
            | Op::Has(_)
            | Op::Index
            | Op::IndexFromEnd
            | Op::LoadSlot { .. }
            | Op::StoreSlot { .. }
            | Op::VariantTagEq { .. }
            | Op::VariantPayload { .. }
            | Op::MakeVariantTag { .. }
            | Op::IsNull
            | Op::IsA(_)
            | Op::IsRecord(_)
            | Op::In
            | Op::Guard
            | Op::GuardType(_)
            | Op::CastNum
            | Op::Widen
            | Op::Not
            | Op::Neg
            | Op::Binary(_)
            | Op::Format
            | Op::Vector
            | Op::Quat
            | Op::Mat4
            | Op::Spatial(_)
            | Op::Tuple
            | Op::Object
            | Op::List
            | Op::Map
    )
}

impl Shared<'_> {
    /// Whether a function belongs to a behaviour, which reads host objects in
    /// nearly every line.
    fn host_facing(&self, f: &Function) -> bool {
        let mut cells = f.captures.iter();
        cells.any(|&c| self.behaves(self.mir.cells[c].ty))
    }
    /// Whether another function with values without a type gains by being
    /// compiled. To read, write and call with them goes by [`crate::routes`].
    /// The interpreter is faster at everything else, so there has to be more to
    /// gain from the instructions with types. One in a loop counts for as many
    /// as a short loop runs.
    fn worth_it(&self, f: &Function, plan: &FnPlan) -> bool {
        const TURNS: usize = 8;
        const LOSS: usize = 4;
        let order = reverse_postorder(f);
        let place = |b: Block| order.iter().position(|&o| o == b);
        let leads = |b: Block| {
            let end = f.blocks[b].end.as_ref().expect("planned");
            end.term.edges().iter().filter_map(|e| place(e.target))
        };
        let mut before = vec![Vec::new(); order.len()];
        for (from, &b) in order.iter().enumerate() {
            leads(b).for_each(|to: usize| before[to].push(from));
        }
        let mut weights = vec![1usize; order.len()];
        for (from, &b) in order.iter().enumerate() {
            for head in leads(b).filter(|&to| to <= from) {
                // The loop is what gets back to its head.
                let mut inside = BTreeSet::from([head]);
                let mut todo = vec![from];
                while let Some(at) = todo.pop() {
                    if inside.insert(at) {
                        todo.extend(&before[at]);
                    }
                }
                for at in inside {
                    weights[at] = weights[at].saturating_mul(TURNS);
                }
            }
        }
        let (mut gain, mut loss) = (0usize, 0usize);
        for (&b, &weight) in order.iter().zip(&weights) {
            for &i in &f.blocks[b].insts {
                let op = &f.insts[i].op;
                let slow = match op {
                    Op::Binary(_) | Op::Not | Op::Neg => true,
                    Op::Put | Op::Call | Op::CallDyn | Op::CallHost(_) | Op::Effect(_) => false,
                    op => !reads(op),
                };
                if plan.dynamic.contains(&i) {
                    loss = loss.saturating_add(if slow { weight * LOSS } else { 0 });
                } else if !matches!(*op, Op::Box | Op::Literal(..) | Op::Copy | Op::Null | Op::Str(_) | crate::leaves::END) {
                    gain = gain.saturating_add(weight);
                }
            }
        }
        loss == 0 || gain >= loss
    }

    /// Registers in, from the declaration alone. `wild` allows values without
    /// a type.
    fn signature(&self, id: FnId, f: &Function, wild: bool) -> Checked<FnPlan> {
        if self.mir.initializers.contains(&id) {
            return Err("module initialiser".into());
        }
        let known = |ty: MirType, what: &str| match self.layouts.kind(ty) {
            Kind::Val(t, _) => Ok(t),
            _ if ty == MirType::Dynamic => Err(format!("{what} has no type")),
            _ => Err(format!("{what} of type {ty:?}")),
        };
        let mut plan = FnPlan {
            wild,
            making: self.makings.get(&id).cloned(),
            shown: shown(self.program, id),
            ..FnPlan::default()
        };
        let known = |ty: MirType, what: &str| match known(ty, what) {
            Err(_) if plan.wild && !matches!(ty, MirType::Cell(_)) => Ok(Ty::Any),
            known => known,
        };
        for (i, &ty) in f.params.iter().enumerate() {
            let expected = match ty {
                MirType::Dynamic => self.expected(id, f, i),
                _ => None,
            };
            plan.params.push(match expected {
                Some(ty) => ty,
                None => known(ty, &format!("parameter {}", i + 1))?,
            });
        }
        for &c in &f.captures {
            if self.written[c.0 as usize] {
                return Err("captures a variable that changes".into());
            }
            plan.captured
                .push(known(self.mir.cells[c].ty, "a captured variable")?);
        }
        let words: usize = plan
            .params
            .iter()
            .chain(&plan.captured)
            .map(|&t| words(t))
            .sum();
        if words > WORDS {
            return Err("too many arguments".into());
        }
        Ok(plan)
    }

    /// The ways back into functions that leave the rest to the interpreter.
    fn joins(&self, functions: &BTreeMap<FnId, FnPlan>) -> Vec<(Join, FnPlan)> {
        let mut out = Vec::new();
        for (id, f) in self.mir.functions.iter() {
            if self.mir.initializers.contains(&id) || self.program.is_thread_function(id) {
                continue;
            }
            let waits = |i: Inst| self.awaits.call(self.program, f, &f.insts[i]);
            let places = joins::places(f, waits);
            if places.is_empty() {
                continue;
            }
            let cut = crate::leaves::cut(f);
            let mut read = BTreeMap::new();
            if let Some(entry) = self.program.entry(id) {
                let shown = shown(self.program, id).into_iter();
                read = shown.map(|v| (entry.homes[v.0 as usize], v)).collect();
            }
            let shown = |pc: u32| {
                let locals = self.program.symbols().map(|s| s.locals(id, pc));
                let locals = locals.iter().flat_map(|locals| locals.values());
                locals.filter_map(|local| read.get(&local.reg).copied()).collect()
            };
            for (block, at) in places {
                let source = Source {
                    id,
                    f,
                    cut: cut.as_ref().unwrap_or(f),
                    kinds: functions.get(&id).map(|plan| &plan.kinds[..]),
                    shown: &shown,
                };
                let Some(join) = joins::join(source, block, at) else {
                    continue;
                };
                let known = functions.get(&id);
                let wild = known.map_or(self.host_facing(f), |plan| plan.wild);
                let plan = self.join_plan(&join, known, wild, functions);
                let plan = match plan {
                    Err(_) if !wild => self.join_plan(&join, known, true, functions),
                    plan => plan,
                };
                if let Ok(plan) = plan {
                    out.push((join, plan));
                }
            }
        }
        out
    }
    /// `known` is the plan of the whole function.
    fn join_plan(
        &self,
        join: &Join,
        known: Option<&FnPlan>,
        wild: bool,
        functions: &BTreeMap<FnId, FnPlan>,
    ) -> Checked<FnPlan> {
        let f = &join.body;
        let shown = shown(self.program, join.function);
        let ours = join.values.iter().zip(0..);
        let ours = ours.filter(|(of, _)| shown.contains(of));
        let mut plan = FnPlan {
            wild,
            shown: ours.map(|(_, v)| Value(v)).collect(),
            ..FnPlan::default()
        };
        for (&ty, v) in f.params.iter().zip(&join.takes) {
            let found = known.map(|plan| &plan.kinds[v.0 as usize]);
            plan.params.push(match (self.layouts.ty(ty), found) {
                (Some(ty), _) | (None, Some(&Kind::Val(ty, false))) => ty,
                _ if wild && !matches!(ty, MirType::Cell(_)) => Ty::Any,
                _ => return Err(format!("a value of type {ty:?}")),
            });
        }
        for &c in &f.captures {
            let ty = self.mir.cells[c].ty;
            plan.captured.push(match self.layouts.ty(ty) {
                _ if self.written[c.0 as usize] => {
                    return Err("captures a variable that changes".into());
                }
                Some(ty) => ty,
                None if wild => Ty::Any,
                None => return Err(format!("a captured variable of type {ty:?}")),
            });
        }
        let taken = plan.params.iter().chain(&plan.captured);
        if taken.map(|&t| words(t)).sum::<usize>() > WORDS {
            return Err("too many values".into());
        }
        // Nothing calls it, so it has no number yet.
        let id = FnId(u32::MAX);
        let results = functions.iter().map(|(&id, plan)| {
            let kind = plan.result.map_or(Kind::Null, |(ty, null)| Kind::Val(ty, null));
            (id, kind)
        });
        let mut results: BTreeMap<FnId, Kind> = results.collect();
        results.insert(id, self.declared_result(join.function, &plan));
        plan.result = match self.infer(id, f, &mut plan, &results)? {
            Kind::Null | Kind::Never => None,
            Kind::Val(ty, nullable) => Some((ty, nullable)),
            kind => return Err(format!("returns {}", describe(&kind))),
        };
        if wild && !known.is_some_and(|plan| plan.wild) && !self.worth_it(f, &plan) {
            return Err("too little with types".into());
        }
        for called in plan.calls.iter().filter_map(|id| functions.get(id)) {
            plan.enters_vm |= called.enters_vm;
            plan.foreign |= called.foreign;
            plan.math |= called.math;
        }
        Ok(plan)
    }

    /// The type a function checks its parameter to have, `dt` most often. Its
    /// callers pass nothing else as long as nothing is wrong. An entry refuses
    /// any other value, and then the interpreter runs the function. So does a
    /// call that may pass one, see [`ModulePlan::suits`].
    fn expected(&self, id: FnId, f: &Function, param: usize) -> Option<Ty> {
        let makes = self.makings.contains_key(&id);
        if !makes && !self.enclosed.contains(&id) {
            return None;
        }
        let v = f.blocks[Block(0)].params[param];
        let mut found = f.insts.values().filter_map(|inst| match inst.op {
            Op::CastNum | Op::GuardType(_) if inst.args[0] == v => {
                self.layouts.ty(f.values[inst.result].ty)
            }
            _ => None,
        });
        let first = found.next().filter(|ty| ty.plain() || makes)?;
        found.all(|ty| ty == first).then_some(first)
    }

    /// Whether a type is that of a behaviour's instance.
    fn behaves(&self, ty: MirType) -> bool {
        matches!(ty, MirType::Class(c) if self.mir.classes[c as usize]
            .fields
            .iter()
            .any(|(name, _)| name == "$hidl.world"))
    }

    fn declared_result(&self, id: FnId, plan: &FnPlan) -> Kind {
        match self.mir.functions[id].result {
            MirType::Dynamic => Kind::Never,
            ty => self.declared(plan, ty),
        }
    }

    /// What a declaration promises, in the function `plan` is for.
    fn declared(&self, plan: &FnPlan, ty: MirType) -> Kind {
        match self.layouts.kind(ty) {
            Kind::Unknown(_) if plan.wild => Kind::Val(Ty::Any, false),
            kind => kind,
        }
    }

    fn merge(&self, plan: &FnPlan, a: &Kind, b: &Kind) -> Kind {
        match join(a, b) {
            Kind::Unknown(_) if plan.wild && boxable(a) && boxable(b) => Kind::Val(Ty::Any, false),
            kind => kind,
        }
    }

    /// Run one function to a fixpoint, then check every reachable instruction.
    fn infer(
        &self,
        id: FnId,
        f: &Function,
        plan: &mut FnPlan,
        results: &BTreeMap<FnId, Kind>,
    ) -> Checked<Kind> {
        let order = reverse_postorder(f);
        if plan.kinds.is_empty() {
            plan.kinds = vec![Kind::Never; f.values.len()];
            for (i, &v) in f.blocks[Block(0)].params.iter().enumerate() {
                plan.kinds[v.0 as usize] = match f.params.get(i) {
                    Some(_) => Kind::Val(plan.params[i], false),
                    None => Kind::Captured(i - f.params.len()),
                };
            }
        }
        let mut result = results[&id].clone();
        loop {
            let mut changed = false;
            for &b in &order {
                let block = &f.blocks[b];
                for &i in &block.insts {
                    let inst = &f.insts[i];
                    let kind = self
                        .step(f, plan, inst, results)
                        .map_or_else(Kind::Unknown, |(kind, _)| kind);
                    let slot = &mut plan.kinds[inst.result.0 as usize];
                    if *slot != kind {
                        *slot = kind;
                        changed = true;
                    }
                }
                let Some(end) = &block.end else {
                    return Err("unterminated block".into());
                };
                for e in end.term.edges() {
                    for (&arg, &param) in e.args.iter().zip(&f.blocks[e.target].params) {
                        let from = &plan.kinds[arg.0 as usize];
                        let to = &plan.kinds[param.0 as usize];
                        let kind = match f.values[param].ty {
                            MirType::Dynamic => self.merge(plan, to, from),
                            ty if *from != Kind::Never => self.declared(plan, ty),
                            _ => continue,
                        };
                        if *to != kind {
                            plan.kinds[param.0 as usize] = kind;
                            changed = true;
                        }
                    }
                }
                if let Term::Return(v) = &end.term
                    && f.result == MirType::Dynamic
                {
                    let from = v.map_or(Kind::Null, |v| plan.kinds[v.0 as usize].clone());
                    let from = if plan.wild { boxed(from) } else { from };
                    result = self.merge(plan, &result, &from);
                }
            }
            if !changed {
                break;
            }
        }
        plan.calls.clear();
        plan.dynamic.clear();
        plan.enters_vm = false;
        plan.foreign = false;
        plan.math = false;
        for &b in &order {
            let block = &f.blocks[b];
            for &i in &block.insts {
                let inst = &f.insts[i];
                if self.step(f, plan, inst, results)?.1 {
                    // The instance has to be made last.
                    if plan.making.is_some() && !reads(&inst.op) {
                        return Err("a constructor that calculates without types".into());
                    }
                    plan.dynamic.insert(i);
                    let calls = matches!(inst.op, Op::Call | Op::CallDyn);
                    plan.enters_vm |= moves(&inst.op);
                    plan.foreign |= calls;
                } else {
                    plan.math |= matches!(inst.op, Op::CallHost(_));
                    self.record_call(plan, inst, results);
                }
            }
            match &block.end.as_ref().expect("checked above").term {
                Term::Branch(c, _) => match &plan.kinds[c.0 as usize] {
                    Kind::Val(Ty::Bool, _) => {}
                    k => return Err(format!("branch on {}", describe(k))),
                },
                Term::Return(Some(v)) => {
                    let k = &plan.kinds[v.0 as usize];
                    // What a call returns may still be unknown in a recursion.
                    let loose = plan.wild && (boxable(k) || *k == Kind::Never);
                    if !matches!(k, Kind::Val(..) | Kind::Null) && !loose {
                        return Err(format!("returns {}", describe(k)));
                    }
                }
                _ => {}
            }
        }
        for v in &plan.shown {
            if let Kind::Unknown(why) = &plan.kinds[v.0 as usize] {
                return Err(why.clone());
            }
        }
        Ok(result)
    }

    /// Whether `kind` may be passed where `ty` is declared, checking for null
    /// at run time if it has to.
    fn accepts(&self, kind: &Kind, ty: MirType) -> bool {
        match (kind, self.layouts.ty(ty)) {
            (Kind::Val(t, _), Some(want)) => *t == want,
            (Kind::Null, Some(Ty::Class(_) | Ty::Enum(_))) => true,
            (Kind::Val(..) | Kind::Null, None) => ty == MirType::Dynamic,
            _ => false,
        }
    }

    fn call(
        &self,
        plan: &FnPlan,
        target: FnId,
        args: &[Value],
        results: &BTreeMap<FnId, Kind>,
    ) -> Checked<Kind> {
        let g = &self.mir.functions[target];
        if self.mir.initializers.contains(&target) || self.program.is_thread_function(target) {
            return Err(format!("call to {}, which runs elsewhere", g.name));
        }
        if g.params.len() != args.len() || args.len() > hidl_runtime::vm::native::NATIVE_ARGS {
            return Err(format!("call to {} with other parameters", g.name));
        }
        for (i, (&a, &ty)) in args.iter().zip(&g.params).enumerate() {
            let k = &plan.kinds[a.0 as usize];
            let loose = plan.wild && boxable(k) && self.layouts.ty(ty).is_none();
            if *k != Kind::Never && !self.accepts(k, ty) && !loose {
                return Err(format!(
                    "argument {} of {} is {}",
                    i + 1,
                    g.name,
                    describe(k)
                ));
            }
        }
        if let Some(kind) = results.get(&target) {
            let makes = self.makings.contains_key(&target);
            if !plan.wild
                && !makes
                && (*kind == Kind::Val(Ty::Any, false) || self.takes_any(target))
            {
                return Err(format!("call to {}, which has no types", g.name));
            }
            return Ok(kind.clone());
        }
        match self.declared(plan, g.result) {
            Kind::Unknown(_) => Err(format!("untyped result of interpreted {}", g.name)),
            kind => Ok(kind),
        }
    }

    /// Whether a compiled function has parameters without a type.
    fn takes_any(&self, id: FnId) -> bool {
        let params = &self.mir.functions[id].params;
        params.iter().any(|&ty| self.layouts.ty(ty).is_none())
    }

    /// What an instruction gives, and whether the interpreter's rules run it.
    fn step(
        &self,
        f: &Function,
        plan: &FnPlan,
        inst: &InstData,
        results: &BTreeMap<FnId, Kind>,
    ) -> Checked<(Kind, bool)> {
        let i = match f.values[inst.result].def {
            Def::Inst(i) => i,
            Def::Param(..) => unreachable!("the result of an instruction"),
        };
        // The end of a body of [`crate::leaves`].
        if inst.op == crate::leaves::END {
            let kinds = inst.args.iter().map(|v| &plan.kinds[v.0 as usize]);
            for kind in kinds {
                if let Kind::Unknown(why) = kind {
                    return Err(why.clone());
                }
            }
            return Ok((Kind::Never, false));
        }
        if inst.op == Op::Yield {
            return Ok((plan.kinds[inst.args[0].0 as usize].clone(), false));
        }
        let making = plan.making.as_ref();
        if let Some(v) = making.and_then(|m| m.reads.get(&i)) {
            return Ok((plan.kinds[v.0 as usize].clone(), false));
        }
        if let Some(making) = making.filter(|m| m.covers(i)) {
            let kinds = making.values().map(|v| &plan.kinds[v.0 as usize]);
            let mut total = 0;
            for kind in kinds.filter(|_| i == making.last) {
                total += match kind {
                    Kind::Val(ty, nullable) => words(*ty) + usize::from(*nullable),
                    kind if boxable(kind) || *kind == Kind::Never => 0,
                    kind => return Err(format!("a field given {}", describe(kind))),
                };
            }
            if total > WORDS {
                return Err("a class with too many fields".into());
            }
            return Ok(match inst.result == making.instance {
                true => (Kind::Val(Ty::Class(making.class), false), false),
                false => (Kind::Null, false),
            });
        }
        if !plan.wild {
            return self
                .transfer(f, plan, inst, results)
                .map(|kind| (kind, false));
        }
        let kind = |v: &Value| &plan.kinds[v.0 as usize];
        // Operations that only pass a value on, and calls that may be direct.
        let passes = match &inst.op {
            Op::Box | Op::Literal(..) | Op::Copy | Op::Call | Op::CallDyn | Op::CallStatic { .. } => true,
            Op::Guard => f.values[inst.result].ty == MirType::Dynamic,
            Op::GuardType(ty) => *ty == MirType::Dynamic,
            _ => false,
        };
        let any = inst
            .args
            .iter()
            .any(|v| matches!(kind(v), Kind::Val(Ty::Any, _)));
        let why = if any && !passes {
            String::new()
        } else {
            match self.transfer(f, plan, inst, results) {
                Ok(Kind::Unknown(why)) | Err(why) => why,
                Ok(kind) => return Ok((kind, false)),
            }
        };
        let calls = matches!(inst.op, Op::Call | Op::CallDyn);
        match self.dynamic(f, plan, inst) {
            Ok(kind) => Ok((kind, true)),
            Err(also) if calls || why.is_empty() => Err(also),
            Err(_) => Err(why),
        }
    }

    /// What an instruction gives when the interpreter's rules run it.
    fn dynamic(&self, f: &Function, plan: &FnPlan, inst: &InstData) -> Checked<Kind> {
        let kind = |v: &Value| &plan.kinds[v.0 as usize];
        if inst.args.iter().any(|v| *kind(v) == Kind::Never) {
            return Ok(Kind::Never);
        }
        match &inst.op {
            Op::Yield
            | Op::TryYield
            | Op::TryEnter
            | Op::TryLeave
            | Op::SpawnThread(_)
            | Op::SpawnThreadDyn
            | Op::Init(_)
            | Op::CallStatic { .. } => {
                return Err("an instruction only the interpreter runs".into());
            }
            // The interpreter runs these together with the call behind them.
            Op::Member(name) if matches!(name.as_str(), "cancel" | "detach" | "deliver_after") => {
                return Err(format!("member `{name}`, which may be a task's"));
            }
            Op::Call | Op::CallDyn => {
                if inst.args.len() > hidl_runtime::vm::native::NATIVE_ARGS {
                    return Err("a call with too many arguments".into());
                }
            }
            _ => {}
        }
        let mut total = 0;
        for v in &inst.args {
            match kind(v) {
                Kind::Val(ty, nullable) => total += words(*ty) + usize::from(*nullable),
                k if boxable(k) => {}
                k => return Err(describe(k)),
            }
        }
        if total > WORDS {
            return Err("an instruction with too many operands".into());
        }
        let declared = match &inst.op {
            Op::GuardType(ty) => *ty,
            _ => f.values[inst.result].ty,
        };
        if matches!(inst.op, Op::Index)
            && let Some(ty) = self.entry(f, inst.args[0])
        {
            return Ok(Kind::Val(ty, true));
        }
        Ok(match declared {
            MirType::Unit | MirType::Null => Kind::Null,
            ty => Kind::Val(self.layouts.ty(ty).unwrap_or(Ty::Any), false),
        })
    }

    /// What the entries of a map are, if it is declared to have plain values.
    /// What is not there reads as null.
    fn entry(&self, f: &Function, map: Value) -> Option<Ty> {
        let mut v = map;
        loop {
            if let MirType::Map(el) = f.values[v].ty {
                return self.layouts.ty(el.ty()).filter(|ty| ty.plain());
            }
            match f.values[v].def {
                Def::Inst(i) if matches!(f.insts[i].op, Op::Box | Op::Literal(..) | Op::Copy) => {
                    v = f.insts[i].args[0];
                }
                _ => return None,
            }
        }
    }

    /// The function a method call reaches, when its class still has it.
    fn method(&self, class: u32, index: usize) -> FnId {
        self.mir.classes[class as usize].methods[index].1
    }

    /// Whether the captures of a method are just its own receiver, which the
    /// caller has in registers already.
    fn captures_receiver(&self, target: FnId) -> bool {
        let f = &self.mir.functions[target];
        f.captures.is_empty()
            || f.captures.len() == 1
                && f.parent
                    .is_some_and(|p| self.receiver.get(&p) == Some(&f.captures[0]))
    }

    fn record_call(&self, plan: &mut FnPlan, inst: &InstData, results: &BTreeMap<FnId, Kind>) {
        let target = match &inst.op {
            Op::CallStatic { target } => *target,
            Op::Call | Op::CallDyn => match &plan.kinds[inst.args[0].0 as usize] {
                Kind::Func(t) => *t,
                Kind::Method { class, index, .. } => {
                    // The slow path looks the method up by name.
                    plan.enters_vm = true;
                    plan.foreign = true;
                    self.mir.called_with(self.method(*class, *index), inst.args.len() - 1)
                }
                _ => return,
            },
            Op::ListPush | Op::ListPop => {
                plan.enters_vm = true;
                return;
            }
            _ => return,
        };
        let direct = match self.makings.contains_key(&target) {
            true => {
                let args = match &inst.op {
                    Op::CallStatic { .. } => &inst.args[..],
                    _ => &inst.args[1..],
                };
                let taken = |i, &ty| {
                    let f = &self.mir.functions[target];
                    let expected = self
                        .expected(target, f, i)
                        .filter(|_| ty == MirType::Dynamic);
                    expected.or_else(|| self.layouts.ty(ty)).unwrap_or(Ty::Any)
                };
                let params = self.mir.functions[target].params.iter().enumerate();
                let params: Vec<_> = params.map(|(i, ty)| taken(i, ty)).collect();
                suits(plan, args, &params)
            }
            false => true,
        };
        if direct && results.contains_key(&target) {
            plan.calls.insert(target);
            // A debugger may have it interpreted.
            plan.enters_vm |= self.program.symbols().is_some();
        } else {
            plan.enters_vm = true;
            plan.foreign = true;
        }
    }

    fn transfer(
        &self,
        f: &Function,
        plan: &FnPlan,
        inst: &InstData,
        results: &BTreeMap<FnId, Kind>,
    ) -> Checked<Kind> {
        use Kind::*;
        let kind = |i: usize| &plan.kinds[inst.args[i].0 as usize];
        let declared = f.values[inst.result].ty;
        if inst.args.iter().any(|a| plan.kinds[a.0 as usize] == Never) {
            return Ok(Never);
        }
        // A number, or null checked for at run time.
        let number = |i: usize, what: &str| match kind(i) {
            Val(t, _) if t.number() => Ok(*t),
            k => Err(format!("{what} of {}", describe(k))),
        };
        let exactly = |i: usize, want: Ty, what: &str| match kind(i) {
            Val(t, _) if *t == want => Ok(()),
            k => Err(format!("{what} of {}", describe(k))),
        };
        let of = |t: Ty| Ok(Val(t, false));
        let class = |i: usize, what: &str| match kind(i) {
            Val(Ty::Class(c), _) => Ok(*c),
            k => Err(format!("{what} of {}", describe(k))),
        };
        // The element type of a typed list.
        let list = |i: usize| match kind(i) {
            Val(Ty::List(el), false) => Ok(*el),
            k => Err(format!("list operation on {}", describe(k))),
        };
        // Whether a list that holds `el` takes the value.
        let item = |i: usize, el: Element| match self.accepts(kind(i), el.ty()) {
            true => Ok(()),
            false => Err(format!("a list<{el:?}> given {}", describe(kind(i)))),
        };
        let result = match &inst.op {
            Op::Int(_) => of(Ty::Int),
            Op::Bool(_) => of(Ty::Bool),
            Op::F32(_) => of(Ty::F32),
            Op::F64(_) => of(Ty::F64),
            Op::Measure(_) if declared == MirType::Measure(Unit::Deg) => of(Ty::Angle),
            Op::Null => Ok(Null),
            Op::Str(s) => Ok(Text(s.clone())),
            Op::Function(t) => Ok(Func(*t)),
            Op::Core => Ok(Core(String::new())),
            Op::Box | Op::Literal(..) | Op::Copy => Ok(kind(0).clone()),
            Op::Guard => self.guard(kind(0), declared),
            Op::GuardType(t) => self.guard(kind(0), *t),
            Op::Widen => number(0, "widening").and(of(Ty::F64)),
            Op::CastNum => {
                number(0, "numeric cast")?;
                match self.layouts.ty(declared) {
                    Some(t) if t.number() => of(t),
                    _ => Err(format!("cast to {declared:?}")),
                }
            }
            Op::IsNull => match kind(0) {
                Val(..) | Null => of(Ty::Bool),
                k => Err(format!("null test of {}", describe(k))),
            },
            Op::Neg => match kind(0) {
                Val(Ty::Angle, false) => of(Ty::Angle),
                _ => number(0, "negation").and_then(of),
            },
            Op::Not => exactly(0, Ty::Bool, "`!`").and(of(Ty::Bool)),
            Op::Binary(op) => self.binary(*op, kind(0), kind(1)),
            Op::Vec2 | Op::Vec3 | Op::Vec4 => {
                for i in 0..inst.args.len() {
                    exactly(i, Ty::F32, "a vector lane")?;
                }
                of(Ty::Vec(inst.args.len() as u8))
            }
            Op::Vector if (2..=4).contains(&inst.args.len()) => {
                for i in 0..inst.args.len() {
                    number(i, "a vector lane")?;
                }
                of(Ty::Vec(inst.args.len() as u8))
            }
            Op::Quat | Op::Mat4 => {
                let (part, whole) = match inst.op {
                    Op::Quat => (Ty::F32, Ty::Quat),
                    _ => (Ty::Vec(4), Ty::Mat4),
                };
                for i in 0..4 {
                    exactly(i, part, "a part of a rotation or a matrix")?;
                }
                of(whole)
            }
            Op::Spatial(op) => {
                let kinds: Vec<&Kind> = (0..inst.args.len()).map(kind).collect();
                self.spatial(*op, &kinds)
            }
            Op::VecLane(lane) => match kind(0) {
                Val(Ty::Vec(n), _) if lane < n => of(Ty::F32),
                Val(Ty::Quat, _) if *lane < 4 => of(Ty::F32),
                k => Err(format!("lane of {}", describe(k))),
            },
            Op::Member(name) => match kind(0) {
                Core(path) => {
                    let path = if path.is_empty() {
                        name.clone()
                    } else {
                        format!("{path}.{name}")
                    };
                    if matches!(path.as_str(), "math" | "random") || intrinsic(&path).is_some() {
                        Ok(Core(path))
                    } else {
                        Err(format!("core.{path}"))
                    }
                }
                Val(Ty::Class(c), _) => {
                    let methods = &self.mir.classes[*c as usize].methods;
                    match methods.iter().position(|(n, _)| n == name) {
                        Some(index) => Ok(Method {
                            class: *c,
                            index,
                            recv: inst.args[0],
                        }),
                        None => Err(format!("dynamic field `{name}`")),
                    }
                }
                Val(Ty::Buf(_), false) if matches!(name.as_str(), "len" | "length") => of(Ty::Int),
                Val(Ty::Vec(n), false) => match lanes(name, *n) {
                    Some(l) if l.len() == 1 => of(Ty::F32),
                    Some(l) => of(Ty::Vec(l.len() as u8)),
                    None => Err(format!("member `{name}` of a vector")),
                },
                Val(Ty::Quat, false) => match name.as_str() {
                    "x" | "y" | "z" | "w" => of(Ty::F32),
                    "euler" => of(Ty::Vec(3)),
                    _ => Err(format!("member `{name}` of a quat")),
                },
                k => Err(format!("member `{name}` of {}", describe(k))),
            },
            Op::LoadSlot { class_id, slot } => {
                let c = class(0, "field")?;
                match self.field(c, *class_id, *slot) {
                    Some(t) => of(t),
                    None => Err(self.untyped_field(*class_id, *slot)),
                }
            }
            Op::StoreSlot { class_id, slot } => {
                let c = class(0, "field")?;
                let Some(t) = self.field(c, *class_id, *slot) else {
                    return Err(self.untyped_field(*class_id, *slot));
                };
                if !self.accepts(kind(1), t.mir()) {
                    return Err(format!("field assigned {}", describe(kind(1))));
                }
                Ok(Null)
            }
            Op::BufLoad { elem, .. } => {
                exactly(0, Ty::Buf(*elem), "element")?;
                exactly(1, Ty::Int, "index")?;
                Ok(self.layouts.kind(elem.value_ty()))
            }
            Op::Index if matches!(kind(0), Val(Ty::Buf(_), false)) => {
                exactly(1, Ty::Int, "index")?;
                let Val(Ty::Buf(elem), _) = kind(0) else {
                    unreachable!()
                };
                Ok(self.layouts.kind(elem.value_ty()))
            }
            Op::BufStore { elem, .. } => {
                exactly(0, Ty::Buf(*elem), "element")?;
                exactly(1, Ty::Int, "index")?;
                let t = number(2, "a buffer element")?;
                if *elem == BufferElem::U8 && t != Ty::Int {
                    return Err("a float stored as a byte".into());
                }
                Ok(Null)
            }
            Op::BufLen => match kind(0) {
                Val(Ty::Buf(_), _) => of(Ty::Int),
                k => Err(format!("length of {}", describe(k))),
            },
            Op::BufferNew(elem) => exactly(0, Ty::Int, "buffer length").and(of(Ty::Buf(*elem))),
            Op::ListNew | Op::ListCopy => {
                let Some(t @ Ty::List(el)) = self.layouts.ty(declared) else {
                    return Err(format!("a new {declared:?}"));
                };
                if inst.op == Op::ListCopy {
                    list(0)?;
                } else {
                    (0..inst.args.len()).try_for_each(|i| item(i, el))?;
                }
                of(t)
            }
            Op::ListLen => list(0).and(of(Ty::Int)),
            Op::ListGet { .. } => {
                exactly(1, Ty::Int, "index")?;
                Ok(self.layouts.kind(list(0)?.ty()))
            }
            Op::ListPop => Ok(self.layouts.kind(list(0)?.ty())),
            Op::ListSet { .. } => {
                exactly(1, Ty::Int, "index")?;
                item(2, list(0)?).map(|()| Null)
            }
            Op::ListPush => item(1, list(0)?).map(|()| Null),
            Op::LoadField { shape, offset } => match kind(0) {
                Val(Ty::Record(r), _) if r == shape => {
                    match &self.layouts.records[*r as usize].fields[*offset as usize] {
                        (_, Some(t)) => of(*t),
                        (name, None) => Err(format!("field `{name}` of a struct")),
                    }
                }
                k => Err(format!("struct field of {}", describe(k))),
            },
            Op::Record(shape) | Op::PartialRecord(shape, _) => {
                let mut total = 0;
                for i in (0..inst.args.len()).step_by(2) {
                    total += match (kind(i), kind(i + 1)) {
                        (Text(_), Val(t, nullable)) => words(*t) + usize::from(*nullable),
                        (Text(_), Null) => 0,
                        (_, k) => return Err(format!("a struct holding {}", describe(k))),
                    };
                }
                if total > WORDS {
                    return Err("a struct with too many fields".into());
                }
                of(Ty::Record(*shape))
            }
            Op::MakeVariantTag { enum_id, tag } => {
                let payload = self
                    .layouts
                    .enums
                    .get(*enum_id as usize)
                    .and_then(Option::as_ref)
                    .and_then(|e| e.variants.iter().find(|v| v.tag == *tag))
                    .map(|v| v.payload.clone())
                    .ok_or("an enum with a reference payload")?;
                if payload.len() != inst.args.len() {
                    return Err("an incomplete enum case".into());
                }
                for (i, t) in payload.iter().enumerate() {
                    exactly(i, *t, "an enum payload")?;
                }
                of(Ty::Enum(*enum_id))
            }
            Op::VariantTagEq { .. } => match kind(0) {
                Val(Ty::Enum(_), _) | Null => of(Ty::Bool),
                k => Err(format!("case test of {}", describe(k))),
            },
            Op::VariantPayload { index } => match kind(0) {
                Val(Ty::Enum(e), _) => {
                    let want = self.layouts.ty(declared);
                    let plan = self.layouts.enums[*e as usize].as_ref().expect("planned");
                    match want {
                        Some(t)
                            if plan
                                .variants
                                .iter()
                                .any(|v| v.payload.get(usize::from(*index)) == Some(&t)) =>
                        {
                            of(t)
                        }
                        _ => Err("an enum payload without a type".into()),
                    }
                }
                k => Err(format!("payload of {}", describe(k))),
            },
            Op::Load(g) => self.global(*g).and_then(of),
            Op::Store(g) => {
                let t = self.global(*g)?;
                if !self.accepts(kind(0), t.mir()) {
                    return Err(format!("global assigned {}", describe(kind(0))));
                }
                Ok(Null)
            }
            Op::ReadCell => match kind(0) {
                Captured(i) => of(plan.captured[*i]),
                _ => Err("a variable shared with a closure".into()),
            },
            Op::CallStatic { target } => {
                let g = &self.mir.functions[*target];
                let (args, cells) = inst.args.split_at(g.params.len().min(inst.args.len()));
                if !cells.is_empty() {
                    let own = |(&v, cell): (&Value, &hidl_compiler::mir::Cell)| {
                        matches!(kind_of(plan, v), Kind::Captured(i) if f.captures[*i] == *cell && plan.captured[*i] != Ty::Any)
                    };
                    // The interpreter has no way to call it from here.
                    if self.program.symbols().is_some()
                        || !results.contains_key(target)
                        || !cells.iter().zip(&g.captures).all(own)
                    {
                        return Err("an instruction only the interpreter runs".into());
                    }
                }
                self.call(plan, *target, args, results)
            }
            Op::Call | Op::CallDyn => match kind(0) {
                Func(t) => self.call(plan, *t, &inst.args[1..], results),
                Method { class, index, .. } => {
                    let given = inst.args.len() - 1;
                    let t = self.mir.called_with(self.method(*class, *index), given);
                    let kind = self.call(plan, t, &inst.args[1..], results)?;
                    // It may be the function of a class that builds on this one.
                    for t in self.mir.replacements(*class, *index) {
                        let t = self.mir.called_with(t, given);
                        if self.call(plan, t, &inst.args[1..], results)? != kind {
                            return Err("a function that another class replaces with a different result".into());
                        }
                    }
                    Ok(kind)
                }
                Core(path) => self.core(path, &inst.args[1..], plan),
                k => Err(format!("call of {}", describe(k))),
            },
            // The call has the name as well.
            Op::Effect(name) if Math::of(name).is_some() && !read(f, inst.result) && !plan.shown.contains(&inst.result) => Ok(Null),
            Op::CallHost(host) => {
                let ty = |i: usize| match kind(i) {
                    Val(ty, false) => Some(*ty),
                    _ => None,
                };
                let types: Option<Vec<Ty>> = (0..inst.args.len()).map(ty).collect();
                match math(self.mir, *host).zip(types).and_then(|(which, types)| math_result(which, &types)) {
                    Some(ty) => of(ty),
                    None => Err("a call of the host".into()),
                }
            }
            op => {
                let name = format!("{op:?}");
                let name = name.split(['(', ' ', '{']).next().unwrap_or(&name);
                Err(format!("`{name}` needs the interpreter"))
            }
        }?;
        // A typed register promises its type to every use.
        match (&result, declared) {
            (_, MirType::Dynamic | MirType::Unit | MirType::Null) => {}
            (Val(t, _), ty) if self.layouts.ty(ty) == Some(*t) => {}
            (Null, ty) if matches!(ty, MirType::Class(_) | MirType::Enum(_)) => {
                return Ok(self.layouts.kind(ty));
            }
            (Val(Ty::Any, _), ty) if self.layouts.ty(ty).is_none() => {}
            (Func(_) | Captured(_) | Text(_), _) => {}
            (k, ty) => return Err(format!("{} used as {ty:?}", describe(k))),
        }
        Ok(result)
    }

    fn field(&self, receiver: u32, class: u32, slot: u16) -> Option<Ty> {
        if receiver != class {
            return None;
        }
        *self
            .layouts
            .classes
            .get(class as usize)?
            .fields
            .get(usize::from(slot))?
    }
    fn untyped_field(&self, class: u32, slot: u16) -> String {
        let field = self
            .mir
            .classes
            .get(class as usize)
            .and_then(|c| c.fields.get(usize::from(slot)));
        match field {
            Some((name, ty)) => format!("field `{name}` of type {ty:?}"),
            None => "an unknown field".into(),
        }
    }
    fn global(&self, g: Global) -> Checked<Ty> {
        self.layouts.globals[g.0 as usize]
            .ok_or_else(|| format!("a global of type {:?}", self.mir.globals[g].ty))
    }

    fn guard(&self, kind: &Kind, want: MirType) -> Checked<Kind> {
        if want == MirType::Dynamic {
            return Ok(kind.clone());
        }
        match (kind, self.layouts.ty(want)) {
            (Kind::Val(t, _), Some(w)) if *t == w => Ok(Kind::Val(w, false)),
            (Kind::Null, Some(w @ (Ty::Class(_) | Ty::Enum(_)))) => Ok(Kind::Val(w, false)),
            (Kind::Null, None) if matches!(want, MirType::Null | MirType::Unit) => Ok(Kind::Null),
            (Kind::Func(f), _) if want == MirType::Func(*f) => Ok(kind.clone()),
            (Kind::Unknown(why), _) => Err(why.clone()),
            _ => Err(format!("{} checked as {want:?}", describe(kind))),
        }
    }

    fn binary(&self, op: Binary, a: &Kind, b: &Kind) -> Checked<Kind> {
        use Kind::*;
        let none = || Err(format!("{op:?} of {} and {}", describe(a), describe(b)));
        let equality = matches!(op, Binary::Eq | Binary::Ne);
        let t = match (a, b) {
            (Val(Ty::Vec(n), _), Val(Ty::Vec(m), _))
                if n == m
                    && matches!(op, Binary::Add | Binary::Sub | Binary::Mul | Binary::Div) =>
            {
                Ty::Vec(*n)
            }
            (Val(Ty::Vec(n), false), Val(Ty::Vec(m), false)) if n == m && equality => Ty::Bool,
            (Val(Ty::Vec(n), _), Val(t, _)) | (Val(t, _), Val(Ty::Vec(n), _))
                if t.number() && matches!(op, Binary::Mul | Binary::Div) =>
            {
                Ty::Vec(*n)
            }
            (Val(Ty::Quat, false), Val(Ty::Quat, false))
            | (Val(Ty::Mat4, false), Val(Ty::Mat4, false))
                if equality =>
            {
                Ty::Bool
            }
            (Val(l, _), Val(r, _)) if op == Binary::Mul && product(*l, *r).is_some() => {
                product(*l, *r).expect("just found").1
            }
            (Val(a, _), Val(b, _)) if a.number() && b.number() => {
                if op.comparison() {
                    Ty::Bool
                } else {
                    arithmetic(*a, *b).expect("numbers")
                }
            }
            (Val(Ty::Angle, false), Val(Ty::Angle, false)) => match op {
                Binary::Add | Binary::Sub | Binary::Rem => Ty::Angle,
                // How many times the one goes into the other.
                Binary::Div => Ty::F64,
                op if op.comparison() => Ty::Bool,
                _ => return none(),
            },
            (Val(Ty::Angle, false), Val(n, false)) if n.number() && matches!(op, Binary::Mul | Binary::Div) => Ty::Angle,
            (Val(n, false), Val(Ty::Angle, false)) if n.number() && op == Binary::Mul => Ty::Angle,
            (Val(Ty::Bool, false), Val(Ty::Bool, false)) if equality => Ty::Bool,
            // Cases compare by content; without payloads that is the tag.
            (Val(Ty::Enum(a), _), Val(Ty::Enum(b), _))
                if equality
                    && a == b
                    && self.layouts.enums[*a as usize]
                        .as_ref()
                        .is_some_and(|e| e.words == 0) =>
            {
                Ty::Bool
            }
            (Val(..), Null) | (Null, Val(..)) | (Null, Null) if equality => Ty::Bool,
            _ => return none(),
        };
        Ok(Val(t, false))
    }

    /// An operation on rotations, matrices or vectors. What the program left
    /// `dynamic` has the form of the operands found here.
    fn spatial(&self, op: SpatialOp, args: &[&Kind]) -> Checked<Kind> {
        let types: Option<Vec<MirType>> = args
            .iter()
            .map(|k| match k {
                Kind::Val(t, _) => Some(t.mir()),
                _ => None,
            })
            .collect();
        types
            .and_then(|types| self.layouts.ty(op.result(&types)?))
            .map(|t| Kind::Val(t, false))
            .ok_or_else(|| {
                let args: Vec<_> = args.iter().map(|k| describe(k)).collect();
                format!("{} of {}", op.name(), args.join(" and "))
            })
    }

    fn core(&self, path: &str, args: &[Value], plan: &FnPlan) -> Checked<Kind> {
        let arg = |i: usize| match args.get(i).map(|a| &plan.kinds[a.0 as usize]) {
            Some(Kind::Val(t, false)) => Some(*t),
            _ => None,
        };
        // They calculate in 64 bits and take every number, as the library does.
        let float = |t: Option<Ty>| t.filter(|t| t.number()).map(|_| Ty::F64);
        let result = match (intrinsic(path), args.len()) {
            (Some(Intrinsic::Binary(_)), 2) => float(arg(0)).and(float(arg(1))),
            (Some(Intrinsic::RandomBits), 2) if [arg(0), arg(1)] == [Some(Ty::Int); 2] => {
                Some(Ty::Int)
            }
            (Some(Intrinsic::RandomUnit), 2) if [arg(0), arg(1)] == [Some(Ty::Int); 2] => {
                Some(Ty::F64)
            }
            (Some(Intrinsic::RandomBits | Intrinsic::RandomUnit), _) => None,
            (Some(_), 1) => float(arg(0)),
            _ => None,
        };
        result
            .map(|t| Kind::Val(t, false))
            .ok_or_else(|| format!("core.{path} with these arguments"))
    }
}

/// Whether what a function captures can be handed to it from outside.
pub fn kept_in_words(f: &FnPlan) -> bool {
    let count: usize = f.captured.iter().map(|&ty| words(ty)).sum();
    count <= BOUND_WORDS && !f.captured.contains(&Ty::Any)
}

/// What a function of the prelude gives for operands of these types.
pub(crate) fn math_result(which: Math, types: &[Ty]) -> Option<Ty> {
    use Math::*;
    let widths: Option<Vec<Width>> = types.iter().map(|&ty| width(ty)).collect();
    let angle = |ty: &Ty| *ty == Ty::Angle;
    match which {
        Asin | Acos | Atan | Atan2 => {
            let count = if which == Atan2 { 2 } else { 1 };
            (widths?.len() == count).then_some(Ty::Angle)
        }
        Sin | Cos | Tan if types == [Ty::Angle] => Some(Ty::F64),
        Lerp => match types {
            [Ty::Angle, Ty::Angle, t] if t.number() => Some(Ty::Angle),
            _ => which.result(&widths?).map(number),
        },
        Abs | Floor | Ceil | Round if types == [Ty::Angle] => Some(Ty::Angle),
        Min | Max if types.len() == 2 && types.iter().all(angle) => Some(Ty::Angle),
        Clamp | MoveToward if types.len() == 3 && types.iter().all(angle) => Some(Ty::Angle),
        _ => which.result(&widths?).map(number),
    }
}
fn number(width: Width) -> Ty {
    match width {
        Width::Int => Ty::Int,
        Width::F32 => Ty::F32,
        Width::F64 => Ty::F64,
    }
}

/// The function of the prelude a host call reaches.
pub fn math(mir: &Module, host: u32) -> Option<Math> {
    Math::of(mir.host_functions.get(host as usize)?)
}
/// The values a debugger reads as variables, by their registers.
fn shown(program: &Program, id: FnId) -> BTreeSet<Value> {
    let (Some(symbols), Some(entry)) = (program.symbols(), program.entry(id)) else {
        return BTreeSet::new();
    };
    let named: BTreeSet<u32> = symbols.of(id).map(|local| local.reg).collect();
    let homes = entry.homes.iter().zip(0..);
    let homes = homes.filter(|(reg, _)| named.contains(reg));
    homes.map(|(_, v)| Value(v)).collect()
}
/// Whether anything reads a value.
fn read(f: &Function, v: Value) -> bool {
    let ends = f.blocks.values().filter_map(|b| b.end.as_ref());
    let reads = |term: &Term| match term {
        Term::Return(Some(r)) | Term::Branch(r, _) if *r == v => true,
        term => term.edges().iter().any(|e| e.args.contains(&v)),
    };
    f.insts.values().any(|i| i.args.contains(&v)) || ends.map(|end| &end.term).any(reads)
}

/// `a * b` of a rotation or a matrix, and the type it has.
pub fn product(a: Ty, b: Ty) -> Option<(SpatialOp, Ty)> {
    Some(match (a, b) {
        (Ty::Quat, Ty::Quat) => (SpatialOp::QuatMul, Ty::Quat),
        (Ty::Quat, Ty::Vec(3)) => (SpatialOp::QuatRotate, Ty::Vec(3)),
        (Ty::Mat4, Ty::Mat4) => (SpatialOp::Mat4Mul, Ty::Mat4),
        (Ty::Mat4, Ty::Vec(4)) => (SpatialOp::Mat4MulVec4, Ty::Vec(4)),
        _ => return None,
    })
}

/// Lane indices of a swizzle such as `xy` on a vector of `n` lanes.
pub fn lanes(name: &str, n: u8) -> Option<Vec<usize>> {
    if !(1..=4).contains(&name.len()) {
        return None;
    }
    name.bytes()
        .map(|c| {
            b"xyzw"
                .iter()
                .position(|&l| l == c)
                .filter(|&i| i < usize::from(n))
        })
        .collect()
}
