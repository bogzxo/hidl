//! Verified SSA to flat register code. Only the emitter constructs executable code.
use crate::{
    Module, Site,
    mir::{self, Block, FnId, Function, Op, Term, TrapKind, Type, Value},
    resolve,
};
use crate::phases::timed;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::sync::OnceLock;
mod reload;
pub use reload::{Forgotten, Parted, RelinkError};
use reload::Before;
pub(crate) use reload::{InitRange, Names, Numbers};

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub slot: crate::Slot,
    pub scope: hidl_syntax::Span,
    pub reg: Reg,
}
/// Source assignments at the next instruction boundary. The debugging
/// emitter reserves one register per SSA value to preserve lexical values.
#[derive(Clone, Debug, Default)]
pub struct Symbols {
    pub globals: BTreeMap<mir::Global, (usize, String)>,
    pub changes: BTreeMap<(FnId, u32), Vec<Local>>,
    /// Where every variable is that exists at the start of a block.
    starts: BTreeMap<(FnId, u32), Vec<Local>>,
    pub(crate) pending: BTreeMap<(FnId, Block, usize), Vec<Local>>,
    pub(crate) begins: BTreeMap<(FnId, Block), Vec<Local>>,
}
impl Symbols {
    /// The variables of `from` are those of `to`.
    pub(crate) fn moves(&mut self, from: FnId, to: FnId) {
        for ((_, block, at), locals) in self.pending.extract_if(.., |&(of, ..), _| of == from).collect::<Vec<_>>() {
            self.pending.insert((to, block, at), locals);
        }
        for ((_, block), locals) in self.begins.extract_if(.., |&(of, _), _| of == from).collect::<Vec<_>>() {
            self.begins.insert((to, block), locals);
        }
    }
    /// Every variable of a function, once for each value it gets.
    pub fn of(&self, function: FnId) -> impl Iterator<Item = &Local> {
        let all = (function, 0)..=(function, u32::MAX);
        let starts = self.starts.range(all.clone());
        starts.chain(self.changes.range(all)).flat_map(|(_, locals)| locals)
    }
    /// The variables that exist where `pc` is about to run, in every scope.
    pub fn locals(&self, function: FnId, pc: u32) -> BTreeMap<crate::Slot, &Local> {
        let to = (function, pc);
        let start = self.starts.range((function, 0)..=to).next_back();
        let from = start.map_or(0, |(&(_, at), _)| at);
        let changes = self.changes.range((function, from)..=to);
        let of = start.map(|(_, locals)| locals).into_iter();
        let of = of.chain(changes.map(|(_, locals)| locals)).flatten();
        of.map(|local| (local.slot, local)).collect()
    }
}

/// Behind the name of an `async func` for the function that runs as its task.
pub const RUNS: &str = "$async";

/// The name of a function without what only tells it from others:
/// `Walker.tick` for `Walker::tick@1168`, and `Animal` for what makes the part
/// of an object that a `Dog` has from there.
pub fn readable(name: &str) -> String {
    let name = name.strip_prefix("<begin:").and_then(|name| name.strip_suffix('>')).unwrap_or(name);
    let name = name.strip_suffix(RUNS).unwrap_or(name);
    let parts = name.split("::").map(|part| {
        let name = match part.split_once('@') {
            Some((name, at)) if at.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => part,
        };
        crate::mir::filled(name).unwrap_or(name)
    });
    parts.collect::<Vec<_>>().join(".")
}

/// Where an object of a behaviour keeps what the engine gives it. No other object has one.
pub const WORLD: &str = "$hidl.world";

/// In front of the name of a variable for the function of an object that whoever sets the variable calls with the value from
/// before, if that was another one. An object without a hook for it has none.
pub const CHANGE: &str = "$hidl.change.";

/// In front of the name of a `once func` for the method of an object that lets it run again.
pub const RESET: &str = "$hidl.reset.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Debug,
    Dev,
    Release,
}
#[derive(Clone, Debug)]
pub enum CompileError {
    Type(Vec<crate::Diagnostic>),
    Shape(Vec<crate::Diagnostic>),
    Lower(mir::LowerError),
    Verify(mir::VerifyError),
    TooLarge,
}
impl CompileError {
    /// What is wrong, and where if that is known.
    pub fn problems(&self) -> Vec<(Option<crate::Site>, String)> {
        use mir::LowerError as L;
        match self {
            Self::Type(all) | Self::Shape(all) => {
                let errors = all.iter().filter(|d| d.severity.is_error());
                let said = |d: &crate::Diagnostic| (Some(d.site), format!("{} {}", d.code, d.told()));
                errors.map(said).collect()
            }
            Self::Lower(L::Resolution(site)) => vec![(Some(*site), "nothing has this name".into())],
            Self::Lower(L::Unsupported(site, why)) => vec![(Some(*site), (*why).into())],
            Self::Lower(L::Element(site, why, ..)) => vec![(Some(*site), why.clone())],
            Self::Lower(L::Invalid(e)) | Self::Verify(e) => {
                vec![(None, format!("the compiler made wrong code, which is its fault: {e:?}"))]
            }
            Self::TooLarge => vec![(None, "the program is too large".into())],
        }
    }

    /// [`Self::problems`] as `path:line: message`.
    pub fn lines(&self, res: &crate::Resolution<'_>) -> Vec<String> {
        let line = |(site, why): (Option<crate::Site>, String)| match site {
            Some(site) => {
                let file = &res.files[site.file];
                let before = &file.source[..file.source.floor_char_boundary(site.span.start)];
                format!("{}:{}: {why}", file.path, 1 + before.matches('\n').count())
            }
            None => why,
        };
        self.problems().into_iter().map(line).collect()
    }
}
pub type Reg = u32;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub pc: u32,
    /// Source -> destination copies on this arm only, in execution order.
    /// The emitter resolves the block's simultaneous parameter assignment
    /// into this sequence, breaking any cycle through one spare register.
    pub copies: Box<[(Reg, Reg)]>,
}

/// Order a parallel assignment so each destination is written only after
/// every pending read of it. Returns whether `spare` carried a cycle value.
fn sequential_copies(mut pending: Vec<(Reg, Reg)>, spare: Reg) -> (Vec<(Reg, Reg)>, bool) {
    let mut out = Vec::with_capacity(pending.len() + 1);
    let mut used = false;
    while !pending.is_empty() {
        let before = pending.len();
        let mut i = 0;
        while i < pending.len() {
            let dst = pending[i].1;
            if pending.iter().any(|&(src, _)| src == dst) {
                i += 1;
            } else {
                out.push(pending.remove(i));
            }
        }
        if pending.len() == before {
            // Only cycles remain. Park one destination's old value.
            let dst = pending[0].1;
            out.push((dst, spare));
            used = true;
            for (src, _) in &mut pending {
                if *src == dst {
                    *src = spare;
                }
            }
        }
    }
    (out, used)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Code {
    Int(Reg, i64),
    Bool(Reg, bool),
    Text(Reg, String),
    Copy(Reg, Reg),
    CheckBool(Reg, Reg),
    GuardType(Reg, Reg, Type),
    Not(Reg, Reg),
    Global(Reg, mir::Global),
    Function(Reg, FnId),
    /// Dense site number indexes a VM-local field position hint.
    Member(Reg, Reg, String, u32),
    Binary(Reg, Reg, Reg, mir::Binary),
    /// `Binary` on two statically `int` operands, one opcode per operator so
    /// the VM dispatches once. Other values at run time take the generic path.
    AddInt(Reg, Reg, Reg),
    SubInt(Reg, Reg, Reg),
    MulInt(Reg, Reg, Reg),
    EqInt(Reg, Reg, Reg),
    NeInt(Reg, Reg, Reg),
    LtInt(Reg, Reg, Reg),
    LeInt(Reg, Reg, Reg),
    GtInt(Reg, Reg, Reg),
    GeInt(Reg, Reg, Reg),
    /// `Binary` on two statically `f32` operands.
    AddF32(Reg, Reg, Reg),
    SubF32(Reg, Reg, Reg),
    MulF32(Reg, Reg, Reg),
    DivF32(Reg, Reg, Reg),
    /// `Binary` on two statically `f64` operands.
    AddF64(Reg, Reg, Reg),
    SubF64(Reg, Reg, Reg),
    MulF64(Reg, Reg, Reg),
    DivF64(Reg, Reg, Reg),
    /// Fixed-slot class field load: `(dst, obj, class_id, slot)`.
    LoadSlot(Reg, Reg, u32, u16),
    /// Fixed-slot class field store: `(obj, val, class_id, slot)`.
    StoreSlot(Reg, Reg, u32, u16),
    /// Direct static call without closure indirection.
    CallStatic {
        dst: Reg,
        target: FnId,
        args: Box<[Reg]>,
    },
    /// Typed buffer load: `(dst, buf, idx, elem, unchecked)`.
    BufLoad(Reg, Reg, Reg, mir::BufferElem, bool),
    /// Typed buffer store: `(buf, idx, val, elem, unchecked)`.
    BufStore(Reg, Reg, Reg, mir::BufferElem, bool),
    /// Typed buffer length: `(dst, buf)`.
    BufLen(Reg, Reg),
    /// Typed vector constructors and lane extract.
    Vec2(Reg, Reg, Reg),
    Vec3(Reg, Reg, Reg, Reg),
    Vec4(Reg, Reg, Reg, Reg, Reg),
    VecLane(Reg, Reg, u8),
    /// Integer-tagged enum/union construction, tag test, and positional payload read.
    MakeVariantTag {
        dst: Reg,
        enum_id: u32,
        tag: u32,
        args: Box<[Reg]>,
    },
    VariantTagEq(Reg, Reg, u32),
    VariantPayload(Reg, Reg, u16),
    Eval {
        op: Op,
        ty: Type,
        dst: Reg,
        args: Box<[Reg]>,
    },
    Jump(Edge),
    Branch(Reg, [Edge; 2]),
    /// Both targets take the registers as-is.
    BranchDirect(Reg, [u32; 2]),
    Return(Option<Reg>),
    Trap(TrapKind),
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    pub name: String,
    pub version: u32,
    pub registers: usize,
    pub inputs: Box<[Reg]>,
    /// The register of each MIR value while it is needed.
    pub homes: Box<[Reg]>,
    pub params: Vec<Type>,
    pub result: Type,
    pub code: Vec<Code>,
    /// Parallel to code, indexed by the frame's instruction pointer.
    pub debug_info: Vec<Site>,
    /// The numbers written out for calls and writes that find out only when they
    /// run what they reach, in the order of their instructions.
    pub literals: Box<[Literal]>,
}
/// A number that takes the type of what it is given to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Literal {
    pub pc: u32,
    /// Its place behind the callee, or behind the object written to.
    pub argument: u32,
    pub f32: u32,
    pub f64: u64,
}
/// Full compilation output carrying both the compiled program (when no error
/// diagnostics occurred) and all diagnostics (errors, warnings, info, hints).
#[derive(Clone, Debug)]
pub struct CompileOutput {
    pub program: Option<Program>,
    pub diagnostics: Vec<crate::Diagnostic>,
}

#[derive(Clone, Debug)]
#[must_use = "inspect Program::error or load the program into a VM"]
pub struct Program {
    links: reload::Links,
    profile: Profile,
    /// How strictly the source was checked, for a replacement of it.
    typing: crate::types::TypingMode,
    mir: mir::Module,
    table: Vec<Entry>,
    member_sites: u32,
    error: Option<CompileError>,
    shapes: Vec<crate::shapes::Shape>,
    symbols: Option<Symbols>,
    gameplay: crate::gameplay::Gameplay,
    diagnostics: Vec<crate::Diagnostic>,
    thread_fn_bits: Vec<bool>,
    found: OnceLock<Places>,
}

/// Where everything is that is asked for by its name.
#[derive(Clone, Debug, Default)]
struct Places {
    /// The first class of each name, and whether it is the only one.
    classes: HashMap<String, (u32, bool)>,
    /// The number of a case by its identity.
    cases: HashMap<String, u32>,
    shapes: HashMap<String, usize>,
    /// The first function of each name in each file.
    functions: HashMap<String, HashMap<String, FnId>>,
}
impl Places {
    fn of(program: &Program) -> Self {
        let mut places = Self::default();
        for class in program.classes() {
            let known = places.classes.entry(class.name.clone());
            known.and_modify(|(_, only)| *only = false).or_insert((class.id, true));
        }
        for case in program.enums().iter().flat_map(|layout| &layout.variants) {
            places.cases.entry(case.identity.clone()).or_insert(case.tag);
        }
        for (at, shape) in program.shapes.iter().enumerate() {
            places.shapes.entry(shape.identity()).or_insert(at);
        }
        for (at, function) in program.table.iter().enumerate() {
            if !places.functions.contains_key(&function.path) {
                places.functions.insert(function.path.clone(), HashMap::new());
            }
            let of_file = places.functions.get_mut(&function.path);
            of_file.unwrap().entry(function.name.clone()).or_insert(FnId(at as u32));
        }
        places
    }
}
impl Program {
    /// Makes what the questions for a name need. It is made with the first of them otherwise, which may be in the
    /// middle of a game.
    pub fn look_around(&self) {
        self.places();
    }
    fn places(&self) -> &Places {
        self.found.get_or_init(|| Places::of(self))
    }
    /// The first class of this name.
    pub fn class(&self, name: &str) -> Option<&mir::ClassLayout> {
        let &(id, _) = self.places().classes.get(name)?;
        self.classes().get(id as usize)
    }
    /// The class of this name, if there is only one.
    pub fn only_class(&self, name: &str) -> Option<&mir::ClassLayout> {
        let &(id, only) = self.places().classes.get(name)?;
        self.classes().get(id as usize).filter(|_| only)
    }
    /// The number of the case with this identity.
    pub fn case(&self, identity: &str) -> Option<u32> {
        self.places().cases.get(identity).copied()
    }
    pub fn shape(&self, identity: &str) -> Option<&crate::shapes::Shape> {
        self.places().shapes.get(identity).map(|&at| &self.shapes[at])
    }

    pub fn gameplay(&self) -> &crate::gameplay::Gameplay {
        &self.gameplay
    }
    pub fn diagnostics(&self) -> &[crate::Diagnostic] {
        &self.diagnostics
    }
    pub fn symbols(&self) -> Option<&Symbols> {
        self.symbols.as_ref()
    }
    pub fn member_sites(&self) -> usize {
        self.member_sites as usize
    }
    pub fn shapes(&self) -> &[crate::shapes::Shape] {
        &self.shapes
    }
    pub fn classes(&self) -> &[mir::ClassLayout] {
        &self.mir.classes
    }
    pub fn enums(&self) -> &[mir::EnumLayout] {
        &self.mir.enums
    }
    /// A rejected compilation has no executable entries or partial MIR.
    pub fn error(&self) -> Option<&CompileError> {
        self.error.as_ref()
    }
    pub fn debug_info(&self, id: FnId) -> Option<&[Site]> {
        self.entry(id).map(|entry| entry.debug_info.as_slice())
    }
    #[inline]
    pub fn profile(&self) -> Profile {
        self.profile
    }
    #[inline]
    pub fn mir(&self) -> &mir::Module {
        &self.mir
    }
    #[inline]
    pub fn bytecode(&self) -> &[Entry] {
        &self.table
    }
    #[inline]
    pub fn entry(&self, id: FnId) -> Option<&Entry> {
        self.table.get(id.0 as usize)
    }
    /// Whether `id` was declared as a `thread func` or `thread` lambda.
    #[inline]
    pub fn is_thread_function(&self, id: FnId) -> bool {
        self.thread_fn_bits
            .get(id.0 as usize)
            .copied()
            .unwrap_or(false)
    }
    /// What a call of `id` with so many values runs. It gives the parameters without one their default values.
    #[inline]
    pub fn called_with(&self, id: FnId, count: usize) -> FnId {
        match self.entry(id) {
            Some(f) if f.params.len() != count => self.mir.called_with(id, count),
            _ => id,
        }
    }
    pub fn lookup(&self, path: &str, name: &str) -> Option<FnId> {
        self.places().functions.get(path)?.get(name).copied()
    }
}

/// Compile a set of source modules. Inspect [Program::error] before execution.
pub fn compile(modules: &[Module<'_>], profile: Profile) -> Program {
    try_compile(modules, profile).unwrap_or_else(|error| Program {
        links: Default::default(),
        profile,
        typing: Default::default(),
        mir: mir::Module::default(),
        table: Vec::new(),
        member_sites: 0,
        error: Some(error),
        shapes: vec![],
        symbols: None,
        gameplay: Default::default(),
        diagnostics: Vec::new(),
        thread_fn_bits: Vec::new(),
        found: OnceLock::new(),
    })
}

/// Fallible variant for callers that want to propagate errors directly.
pub fn try_compile(modules: &[Module<'_>], profile: Profile) -> Result<Program, CompileError> {
    compile_resolved(&resolve(modules), profile)
}

/// Compile source modules under an explicit [`crate::types::TypingMode`],
/// returning both the compiled program (when no error diagnostics occurred)
/// and all diagnostics (including warnings, info, and hints).
pub fn compile_report(
    sources: &[crate::packages::SourceView<'_>],
    profile: crate::mir::Profile,
    mode: crate::types::TypingMode,
) -> CompileOutput {
    let res = resolve(sources);
    compile_report_resolved(&res, profile, mode)
}

/// Compile an already-resolved module graph under an explicit [`crate::types::TypingMode`].
pub fn compile_report_resolved(
    res: &crate::Resolution<'_>,
    profile: Profile,
    mode: crate::types::TypingMode,
) -> CompileOutput {
    if res.errors.iter().any(|d| d.severity.is_error()) {
        return CompileOutput {
            program: None,
            diagnostics: res.errors.clone(),
        };
    }
    match compile_inner(res, profile, false, None, None, Some(mode)) {
        Ok(program) => {
            let diagnostics = program.diagnostics().to_vec();
            CompileOutput {
                program: Some(program),
                diagnostics,
            }
        }
        Err(CompileError::Type(diagnostics) | CompileError::Shape(diagnostics)) => CompileOutput {
            program: None,
            diagnostics,
        },
        Err(CompileError::Lower(err)) => {
            let mut suggestion = None;
            let mut code = "T010";
            let (site, msg) = match err {
                mir::LowerError::Resolution(s) => (s, "Resolution error blocked lowering".into()),
                mir::LowerError::Unsupported(s, reason) => {
                    let diagnostics = vec![crate::types::explained(res, s, reason, &[])];
                    return CompileOutput { program: None, diagnostics };
                }
                mir::LowerError::Element(s, message, instead, of) => {
                    code = of;
                    suggestion = instead;
                    (s, message)
                }
                mir::LowerError::Invalid(v) => (
                    Site {
                        file: 0,
                        span: hidl_syntax::Span::default(),
                    },
                    format!("MIR verification failed: {}", v.message),
                ),
            };
            let mut diagnostic = site.error(code, msg);
            match suggestion {
                Some(new) if new.contains(' ') => diagnostic = diagnostic.instead(new),
                suggestion => diagnostic.suggestion = suggestion,
            }
            CompileOutput {
                program: None,
                diagnostics: vec![diagnostic],
            }
        }
        Err(CompileError::Verify(v)) => CompileOutput {
            program: None,
            diagnostics: vec![
                Site {
                    file: 0,
                    span: hidl_syntax::Span::default(),
                }
                .error("T010", format!("MIR verification failed: {}", v.message)),
            ],
        },
        Err(CompileError::TooLarge) => CompileOutput {
            program: None,
            diagnostics: vec![
                Site {
                    file: 0,
                    span: hidl_syntax::Span::default(),
                }
                .error("T010", "Compiled bytecode exceeds maximum size"),
            ],
        },
    }
}

/// Compile a linked project or standalone resolution without relinking file paths.
pub fn compile_resolved(
    res: &crate::Resolution<'_>,
    profile: Profile,
) -> Result<Program, CompileError> {
    compile_inner(res, profile, false, None, None, None)
}
/// [`compile_resolved`] with a typing mode instead of the project's own.
pub fn compile_resolved_with(
    res: &crate::Resolution<'_>,
    profile: Profile,
    mode: crate::types::TypingMode,
) -> Result<Program, CompileError> {
    compile_inner(res, profile, false, None, None, Some(mode))
}
/// Compile against the ambient world and prefab contracts supplied by the host.
pub fn compile_gameplay(
    res: &crate::Resolution<'_>,
    profile: Profile,
    schema: &crate::gameplay::WorldSchema,
) -> Result<Program, CompileError> {
    compile_inner(res, profile, false, None, Some(schema), None)
}
/// [`compile_gameplay`] with the typing mode of the project the scripts are from.
pub fn compile_gameplay_with(
    res: &crate::Resolution<'_>,
    profile: Profile,
    schema: &crate::gameplay::WorldSchema,
    mode: crate::types::TypingMode,
) -> Result<Program, CompileError> {
    compile_inner(res, profile, false, None, Some(schema), Some(mode))
}
/// Opt in to debugger-only live source bindings and stable registers.
pub fn compile_debug(res: &crate::Resolution<'_>) -> Result<Program, CompileError> {
    compile_inner(res, Profile::Debug, true, None, None, None)
}
/// [`compile_debug`] with a typing mode instead of the package's own.
pub fn compile_debug_with(
    res: &crate::Resolution<'_>,
    mode: crate::types::TypingMode,
) -> Result<Program, CompileError> {
    compile_inner(res, Profile::Debug, true, None, None, Some(mode))
}
pub(crate) fn effective_typing_mode(
    res: &crate::Resolution<'_>,
    override_mode: Option<crate::types::TypingMode>,
) -> crate::types::TypingMode {
    if let Some(mode) = override_mode {
        return mode;
    }
    res.project.as_ref().map(|project| crate::packages::typing_of(project.manifests.values())).unwrap_or_default()
}
fn compile_inner(
    res: &crate::Resolution<'_>,
    profile: Profile,
    debug: bool,
    before: Option<Before<'_>>,
    world: Option<&crate::gameplay::WorldSchema>,
    typing_override: Option<crate::types::TypingMode>,
) -> Result<Program, CompileError> {
    let mut diagnostics = Vec::new();
    let gameplay = timed("gameplay", || crate::gameplay::collect(res));
    if let Some(schema) = world {
        let errors = schema.validate(res, &gameplay);
        if errors.iter().any(|d| d.severity.is_error()) {
            return Err(CompileError::Type(errors));
        }
        diagnostics.extend(errors);
    }
    let mut shapes = timed("shapes", || crate::shapes::analyze(res));
    if let Some(before) = &before {
        shapes.keep_numbers(&before.program.mir.records);
    }
    let res_has_errors = res.errors.iter().any(|d| d.severity.is_error());
    if !res_has_errors && shapes.errors.iter().any(|d| d.severity.is_error()) {
        return Err(CompileError::Shape(shapes.errors));
    }
    diagnostics.extend(
        shapes
            .errors
            .iter()
            .filter(|d| !d.severity.is_error())
            .cloned(),
    );
    let iso_errors = timed("isolation", || crate::isolation::check(res));
    if iso_errors.iter().any(|d| d.severity.is_error()) {
        return Err(CompileError::Type(iso_errors));
    }
    diagnostics.extend(iso_errors);
    let mode = effective_typing_mode(res, typing_override);
    let type_reports = timed("typing", || crate::types::check_with_mode(res, mode, &[]));
    diagnostics.extend(type_reports.into_iter().map(|r| r.diagnostic));
    let (mut module, mut symbols, names) =
        timed("lower", || mir::lower_symbols(res, &shapes, &[], mode, debug, before.as_ref().map(|before| before.program.numbers()), world)).map_err(|e| {
            match crate::types::classify(res, e, &[]) {
                crate::types::CheckError::Lower(e) => CompileError::Lower(e),
                crate::types::CheckError::Diagnostics(errors) => CompileError::Type(crate::types::with_unfit(res, errors)),
            }
        })?;
    let unfit = timed("fits", || crate::fits::check(res));
    if unfit.iter().any(|d| d.severity.is_error()) {
        return Err(CompileError::Type(unfit));
    }
    diagnostics.extend(unfit);
    if let Some(names) = &mut symbols {
        for (id, f) in module.functions.iter() {
            let mut pc = 0;
            for (block, data) in f.blocks.iter() {
                let start = names.begins.remove(&(id, block)).unwrap_or_default();
                names.starts.insert((id, pc), start);
                for index in 0..=data.insts.len() {
                    if let Some(changes) = names.pending.remove(&(id, block, index)) {
                        names.changes.insert((id, pc), changes);
                    }
                    pc += 1;
                }
            }
        }
    }
    let renewals = before.as_ref().map(|before| timed("renewals", || before.renewals(&mut module, &names)));
    // Lowering has looked at its module already, and a reload adds to it.
    if before.is_some() {
        mir::verify(&module).map_err(CompileError::Verify)?;
    }
    let mut program = timed("emit", || emit_verified(module, profile, shapes.shapes, symbols))?;
    diagnostics.extend(timed("lints", || crate::perf::analyze(res, program.mir(), mode)));
    let diagnostics = crate::perf::apply_lint_controls(res, diagnostics);
    if diagnostics.iter().any(|d| d.severity.is_error()) {
        return Err(CompileError::Type(diagnostics));
    }
    program.diagnostics = diagnostics;
    program.gameplay = gameplay;
    program.typing = mode;
    if profile != Profile::Release {
        program.links = timed("links", || reload::Links::new(&program, res, names, renewals.unwrap_or_default()));
    }
    Ok(program)
}
pub fn emit(module: mir::Module, profile: Profile) -> Result<Program, CompileError> {
    emit_parsed(module, profile, true)
}
/// [`emit`] for a module that already went through the optimiser, such as the
/// one stored next to its machine code. Function numbers stay as they are.
pub fn emit_optimized(module: mir::Module, profile: Profile) -> Result<Program, CompileError> {
    emit_parsed(module, profile, false)
}
fn emit_parsed(
    module: mir::Module,
    profile: Profile,
    optimize: bool,
) -> Result<Program, CompileError> {
    let mut shapes = Vec::new();
    if !module.records.is_empty() {
        let input = module
            .files
            .values()
            .map(|f| Module {
                path: &f.path,
                source: &f.text,
            })
            .collect::<Vec<_>>();
        let mut resolution = resolve(&input);
        // The source compiled once, with names of a host that the module doesn't list. No shape needs them.
        resolution.errors.retain(|error| error.code != "R001");
        let mut found = crate::shapes::analyze(&resolution);
        // After a reload they are in another order than in the files.
        found.keep_numbers(&module.records);
        shapes = found.shapes;
    }
    if !optimize {
        return emit_table(module, profile, shapes, None);
    }
    mir::verify(&module).map_err(CompileError::Verify)?;
    emit_verified(module, profile, shapes, None)
}
/// Optimises and translates a module that [`mir::verify`] has nothing against.
fn emit_verified(
    mut module: mir::Module,
    profile: Profile,
    shapes: Vec<crate::shapes::Shape>,
    symbols: Option<Symbols>,
) -> Result<Program, CompileError> {
    if symbols.is_none() {
        let _reports = mir::opt::optimize_with_shapes(&mut module, profile, &shapes);
    }
    emit_table(module, profile, shapes, symbols)
}
/// Translate a finished module.
fn emit_table(
    module: mir::Module,
    profile: Profile,
    shapes: Vec<crate::shapes::Shape>,
    symbols: Option<Symbols>,
) -> Result<Program, CompileError> {
    timed("verify", || mir::verify(&module)).map_err(CompileError::Verify)?;
    if !shapes
        .iter()
        .map(crate::shapes::Shape::identity)
        .eq(module.records.iter().cloned())
    {
        return Err(CompileError::Verify(mir::VerifyError {
            function: None,
            block: None,
            inst: None,
            message: "struct identity does not match source",
        }));
    }
    let functions = module.functions.values().as_slice();
    let mut member_sites = 0;
    // Where the members that each function reads begin to be counted.
    let mut starts = Vec::with_capacity(functions.len());
    for f in functions {
        starts.push(member_sites);
        member_sites = sites_after(f, member_sites).ok_or(CompileError::TooLarge)?;
    }
    let debug = symbols.is_some();
    let entries = timed("translate", || crate::many::of_each(functions, |at, f| lower(f, starts[at], debug)));
    let mut table: Vec<Entry> = Vec::with_capacity(functions.len());
    for (f, entry) in functions.iter().zip(entries) {
        let mut entry = entry?;
        entry.path = module.files[f.source].path.clone();
        let id = FnId(table.len() as u32);
        if let Some(of) = module.twins.get(&id).filter(|_| f.name.ends_with(RUNS)) {
            entry.name = format!("{}{RUNS}", table[of.0 as usize].name);
        } else if let Some(parent) = f.parent {
            entry.name = format!(
                "{}::{}@{}",
                table[parent.0 as usize].name, f.name, f.span.start
            );
        }
        table.push(entry);
    }
    let mut thread_fn_bits = vec![false; module.functions.len()];
    for &tid in &module.thread_functions {
        if let Some(slot) = thread_fn_bits.get_mut(tid.0 as usize) {
            *slot = true;
        }
    }
    Ok(Program {
        links: Default::default(),
        symbols,
        profile,
        typing: Default::default(),
        mir: module,
        table,
        member_sites,
        error: None,
        shapes,
        gameplay: Default::default(),
        diagnostics: Vec::new(),
        thread_fn_bits,
        found: OnceLock::new(),
    })
}

/// The number behind the last member that `f` reads, if its first one is `start`. [`lower`] gives them in this order.
fn sites_after(f: &Function, start: u32) -> Option<u32> {
    let insts = f.blocks.values().flat_map(|data| &data.insts);
    insts.map(|&id| &f.insts[id].op).try_fold(start, |next, op| match op {
        Op::Member(_) => next.checked_add(1),
        Op::GetFieldDyn { ic, .. } => Some(next.max(ic.checked_add(1)?)),
        _ => Some(next),
    })
}

fn lower(f: &Function, mut member_sites: u32, debug: bool) -> Result<Entry, CompileError> {
    let count = f
        .insts
        .len()
        .checked_add(f.blocks.len())
        .ok_or(CompileError::TooLarge)?;
    if count >= u32::MAX as usize {
        return Err(CompileError::TooLarge);
    }
    let mut offsets = Vec::with_capacity(f.blocks.len() + 1);
    let mut pc = 0;
    for data in f.blocks.values() {
        offsets.push(pc);
        pc += data.insts.len() as u32 + 1;
    }
    offsets.push(pc);
    let (regs, registers) = if debug {
        ((0..f.values.len() as u32).collect(), f.values.len())
    } else {
        allocate(f, &offsets)
    };
    let reg = |v: Value| regs[v.0 as usize];
    let spare = registers as Reg;
    let spare_used = std::cell::Cell::new(false);
    let edge = |e: &mir::Edge| {
        let parallel = e
            .args
            .iter()
            .zip(&f.blocks[e.target].params)
            .map(|(&a, &b)| (reg(a), reg(b)))
            .filter(|(a, b)| a != b)
            .collect();
        let (copies, used) = sequential_copies(parallel, spare);
        if used {
            spare_used.set(true);
        }
        Edge {
            pc: offsets[e.target.0 as usize],
            copies: copies.into_boxed_slice(),
        }
    };
    let mut code = Vec::with_capacity(count);
    let mut debug_info = Vec::with_capacity(count);
    let site = |span| Site {
        file: f.source.0 as usize,
        span,
    };
    let mut literals = Vec::new();
    for data in f.blocks.values() {
        for &id in &data.insts {
            let i = &f.insts[id];
            if matches!(i.op, Op::CallDyn | Op::Begin | Op::Put) {
                for (argument, &v) in (0..).zip(&i.args[1..]) {
                    if let mir::Def::Inst(def) = f.values[v].def
                        && let Op::Literal(f32, f64) = f.insts[def].op
                    {
                        let pc = code.len() as u32;
                        literals.push(Literal {
                            pc,
                            argument,
                            f32,
                            f64,
                        });
                    }
                }
            }
            let dst = reg(i.result);
            let ty = f.values[i.result].ty;
            let arg = |index: usize| reg(i.args[index]);
            code.push(match &i.op {
                Op::Int(x) => Code::Int(dst, *x),
                Op::Bool(x) => Code::Bool(dst, *x),
                Op::Str(s) => Code::Text(dst, s.clone()),
                Op::Copy | Op::Box | Op::Literal(..) => Code::Copy(dst, arg(0)),
                Op::LoadSlot { class_id, slot } => Code::LoadSlot(dst, arg(0), *class_id, *slot),
                Op::StoreSlot { class_id, slot } => {
                    Code::StoreSlot(arg(0), arg(1), *class_id, *slot)
                }
                Op::CallStatic { target } => Code::CallStatic {
                    dst,
                    target: *target,
                    args: i.args.iter().copied().map(reg).collect(),
                },
                Op::BufLoad { elem, unchecked } => {
                    Code::BufLoad(dst, arg(0), arg(1), *elem, *unchecked)
                }
                Op::BufStore { elem, unchecked } => {
                    Code::BufStore(arg(0), arg(1), arg(2), *elem, *unchecked)
                }
                Op::BufLen => Code::BufLen(dst, arg(0)),
                Op::Vec2 => Code::Vec2(dst, arg(0), arg(1)),
                Op::Vec3 => Code::Vec3(dst, arg(0), arg(1), arg(2)),
                Op::Vec4 => Code::Vec4(dst, arg(0), arg(1), arg(2), arg(3)),
                Op::VecLane(lane) => Code::VecLane(dst, arg(0), *lane),
                Op::MakeVariantTag { enum_id, tag } => Code::MakeVariantTag {
                    dst,
                    enum_id: *enum_id,
                    tag: *tag,
                    args: i.args.iter().copied().map(reg).collect(),
                },
                Op::VariantTagEq { tag } => Code::VariantTagEq(dst, arg(0), *tag),
                Op::VariantPayload { index } => Code::VariantPayload(dst, arg(0), *index),
                Op::Guard if ty == Type::Bool => Code::CheckBool(dst, arg(0)),
                Op::Guard => Code::GuardType(dst, arg(0), ty),
                Op::GuardType(expected) if *expected == Type::Bool => Code::CheckBool(dst, arg(0)),
                Op::GuardType(expected) => Code::GuardType(dst, arg(0), *expected),
                Op::Not => Code::Not(dst, arg(0)),
                Op::Function(id) => Code::Function(dst, *id),
                Op::Load(g) => Code::Global(dst, *g),
                Op::Member(name) => {
                    let index = member_sites;
                    member_sites = index.checked_add(1).ok_or(CompileError::TooLarge)?;
                    Code::Member(dst, arg(0), name.clone(), index)
                }
                Op::GetFieldDyn { name, ic } => {
                    let needed = ic.checked_add(1).ok_or(CompileError::TooLarge)?;
                    member_sites = member_sites.max(needed);
                    Code::Member(dst, arg(0), name.clone(), *ic)
                }
                Op::Binary(op)
                    if i.args.len() == 2 && i.args.iter().all(|&v| f.values[v].ty == Type::Int) =>
                {
                    let (l, r) = (arg(0), arg(1));
                    use mir::Binary as B;
                    match op {
                        B::Add => Code::AddInt(dst, l, r),
                        B::Sub => Code::SubInt(dst, l, r),
                        B::Mul => Code::MulInt(dst, l, r),
                        B::Eq => Code::EqInt(dst, l, r),
                        B::Ne => Code::NeInt(dst, l, r),
                        B::Lt => Code::LtInt(dst, l, r),
                        B::Le => Code::LeInt(dst, l, r),
                        B::Gt => Code::GtInt(dst, l, r),
                        B::Ge => Code::GeInt(dst, l, r),
                        B::Div | B::Rem => Code::Binary(dst, l, r, *op),
                    }
                }
                Op::Binary(op)
                    if i.args.len() == 2 && i.args.iter().all(|&v| f.values[v].ty == Type::F32) =>
                {
                    let (l, r) = (arg(0), arg(1));
                    use mir::Binary as B;
                    match op {
                        B::Add => Code::AddF32(dst, l, r),
                        B::Sub => Code::SubF32(dst, l, r),
                        B::Mul => Code::MulF32(dst, l, r),
                        B::Div => Code::DivF32(dst, l, r),
                        _ => Code::Binary(dst, l, r, *op),
                    }
                }
                Op::Binary(op)
                    if i.args.len() == 2 && i.args.iter().all(|&v| f.values[v].ty == Type::F64) =>
                {
                    let (l, r) = (arg(0), arg(1));
                    use mir::Binary as B;
                    match op {
                        B::Add => Code::AddF64(dst, l, r),
                        B::Sub => Code::SubF64(dst, l, r),
                        B::Mul => Code::MulF64(dst, l, r),
                        B::Div => Code::DivF64(dst, l, r),
                        _ => Code::Binary(dst, l, r, *op),
                    }
                }
                Op::Binary(op) => Code::Binary(dst, arg(0), arg(1), *op),
                _ => Code::Eval {
                    op: i.op.clone(),
                    ty,
                    dst,
                    args: i.args.iter().copied().map(reg).collect(),
                },
            });
            debug_info.push(site(i.span));
        }
        let end = data.end.as_ref().unwrap();
        code.push(match &end.term {
            Term::Jump(e) => Code::Jump(edge(e)),
            Term::Branch(v, [a, b]) => {
                let arms = [edge(a), edge(b)];
                if arms.iter().all(|arm| arm.copies.is_empty()) {
                    Code::BranchDirect(reg(*v), arms.map(|arm| arm.pc))
                } else {
                    Code::Branch(reg(*v), arms)
                }
            }
            Term::Return(v) => Code::Return(v.map(reg)),
            Term::Trap(kind) => Code::Trap(*kind),
        });
        debug_info.push(site(end.span));
    }
    Ok(Entry {
        path: String::new(),
        name: f.name.clone(),
        version: 1,
        registers: registers + usize::from(spare_used.get()),
        inputs: f.blocks[Block(0)].params.iter().copied().map(reg).collect(),
        homes: regs.into_boxed_slice(),
        params: f.params.clone(),
        result: f.result,
        code,
        debug_info,
        literals: literals.into(),
    })
}

// Build inclusive live intervals, including paths back to a use through
// arbitrary block layouts. A numeric last-use scan alone misses back edges.
fn allocate(f: &Function, offsets: &[u32]) -> (Vec<Reg>, usize) {
    let mut preds = vec![vec![]; f.blocks.len()];
    let mut defs = vec![0; f.values.len()];
    let mut uses = vec![vec![]; f.values.len()];
    let mut ranges = vec![(0, 0); f.values.len()];
    for (b, data) in f.blocks.iter() {
        let block = b.0 as usize;
        let mut pc = offsets[block];
        let mut define = |v: Value, pos| {
            defs[v.0 as usize] = block;
            ranges[v.0 as usize] = (pos, pos);
        };
        for &v in &data.params {
            define(v, pc);
        }
        let mut read = |v: Value, pos| uses[v.0 as usize].push((block, pos));
        for &id in &data.insts {
            let i = &f.insts[id];
            define(i.result, pc);
            for &v in &i.args {
                read(v, pc);
            }
            pc += 1;
        }
        let term = &data.end.as_ref().unwrap().term;
        if let Term::Branch(v, _) | Term::Return(Some(v)) = term {
            read(*v, pc);
        }
        for e in term.edges() {
            preds[e.target.0 as usize].push(block);
            for &v in &e.args {
                read(v, pc);
            }
        }
    }
    let mut seen = vec![usize::MAX; preds.len()];
    for (id, mut work) in uses.into_iter().enumerate() {
        let (start, end) = &mut ranges[id];
        while let Some((block, pos)) = work.pop() {
            *end = (*end).max(pos);
            if block == defs[id] || seen[block] == id {
                continue;
            }
            seen[block] = id;
            *start = (*start).min(offsets[block]);
            for &prev in &preds[block] {
                work.push((prev, offsets[prev + 1] - 1));
            }
        }
    }
    let mut order: Vec<_> = (0..ranges.len()).collect();
    order.sort_unstable_by_key(|&i| (ranges[i].0, i));
    let mut active = BinaryHeap::new();
    let mut free = vec![];
    let mut regs = vec![0; order.len()];
    let mut count = 0;
    for id in order {
        let (start, end) = ranges[id];
        while let Some(&Reverse((until, r))) = active.peek() {
            if until >= start {
                break;
            }
            active.pop();
            free.push(r);
        }
        let reg = free.pop().unwrap_or_else(|| {
            count += 1;
            count - 1
        });
        regs[id] = reg;
        active.push(Reverse((end, reg)));
    }
    (regs, count as usize)
}
