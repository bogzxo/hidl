//! Persistent script identities. Register, global and function numbers in MIR
//! remain dense and local to the compiled image. Closures outlive that image.
use super::*;
use crate::{
    Resolution,
    mir::{Cell, Global},
};
use hidl_syntax::NodeKind as N;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

/// What has which number in a program, also what is gone since the first one. A reload keeps the numbers, because
/// objects, cases and lists only hold those, and a function that waits still has them in its code.
#[derive(Clone, Debug, Default)]
pub(crate) struct Numbers {
    /// By the path of the file and the name.
    pub classes: Vec<(String, String)>,
    pub enums: Vec<(String, String)>,
    /// By [`mir::EnumVariantLayout::identity`].
    pub cases: Vec<String>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Names {
    pub numbers: Numbers,
    pub starts: Vec<InitRange>,
    pub globals: BTreeMap<Global, (usize, String)>,
    pub cells: BTreeMap<Cell, String>,
    pub constructors: Vec<mir::Constructor>,
}
#[derive(Clone, Debug)]
pub(crate) struct InitRange {
    pub id: FnId,
    pub start: (Block, usize),
    pub end: (Block, usize),
    pub globals: std::ops::Range<usize>,
    /// How it stands in the file, if its names can't get another value while the program runs.
    pub written: Option<String>,
}
/// What a program takes the place of.
pub(super) struct Before<'a> {
    pub program: &'a Program,
    pub forgotten: &'a Forgotten,
    /// Older ones in which functions still wait.
    pub older: &'a [Arc<Program>],
}
/// What gives an object what its class has gained.
#[derive(Clone, Debug, Default)]
pub(super) struct Renewals {
    /// Since the program before this one.
    last: Vec<mir::Renewal>,
    /// Since the program with this mark, for objects that a function makes which still waits in that one. The program
    /// before this one is in it too.
    late: Vec<(Arc<()>, Vec<mir::Renewal>)>,
}
impl Before<'_> {
    pub fn renewals(&self, module: &mut mir::Module, names: &Names) -> Renewals {
        let last = renewals(self.program, self.forgotten, module, names);
        let of_classes = last.iter().filter(|renewal| !renewal.behaviour).cloned().collect();
        let mut late = vec![(self.program.links.mark.clone(), of_classes)];
        for older in self.older {
            let begin = module.functions.len();
            let since = renewals(older, &Forgotten::new(), module, names);
            // Each function has a name of its own, by which the next reload finds it.
            for function in module.functions.values_mut().skip(begin) {
                function.name.push_str(&format!("since {}", late.len()));
            }
            late.push((older.links.mark.clone(), since.into_iter().filter(|renewal| !renewal.behaviour).collect()));
        }
        Renewals { last, late }
    }
}
#[derive(Clone, Debug, Default)]
pub(super) struct Links {
    /// Which program this is. Copies of it have the same.
    mark: Arc<()>,
    names: Names,
    qualified: Vec<String>,
    functions: Vec<u32>,
    dispatch: Vec<Option<FnId>>,
    globals: Vec<usize>,
    global_count: usize,
    renewals: Renewals,
    parted: Vec<Parted>,
}

/// A function of the program before that is none of this one's, although its place is still there. Nothing says what
/// somebody who holds it would call now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parted {
    /// By which the ones that hold it know it, see [`Program::function_slot`].
    pub slot: u32,
    pub path: String,
    /// Where it stands now, or where it stood if nobody can say which one it has become.
    pub line: usize,
    /// Whether it uses other variables around it than before.
    pub captures: bool,
}

/// Fields that objects lack although their class had them before, by the name
/// of the class and theirs. What they start with could not be calculated.
pub type Forgotten = BTreeSet<(String, String)>;

/// The functions that give the objects of the classes in the changed files
/// what these have gained.
pub(super) fn renewals(
    before: &Program,
    forgotten: &Forgotten,
    module: &mut mir::Module,
    names: &Names,
) -> Vec<mir::Renewal> {
    let only = |classes: &[mir::ClassLayout], name: &str| {
        let mut same = classes.iter().filter(|c| c.name == name).map(|c| c.id);
        same.next().filter(|_| same.next().is_none())
    };
    let old = &before.links.names.constructors;
    // A class that has no longer a function of its own goes back to the one below it.
    let mut again = BTreeSet::new();
    for new in names.constructors.iter().filter(|new| new.parts.iter().any(|p| p.kind == mir::PartKind::Base)) {
        let name = &module.classes[new.class as usize].name;
        let was = only(&before.mir.classes, name).and_then(|was| old.iter().find(|old| old.class == was));
        let method = |part: &&mir::Part| part.kind == mir::PartKind::Method;
        let mut lost = was.into_iter().flat_map(|was| was.parts.iter().filter(method));
        if lost.any(|part| !new.parts.iter().any(|new| new.kind == part.kind && new.name == part.name)) {
            again.extend(module.line(new.class).skip(1));
        }
    }
    let mut out = vec![];
    for new in &names.constructors {
        let layout = &module.classes[new.class as usize];
        let Some(was) = only(&before.mir.classes, &layout.name)
            .filter(|_| only(&module.classes, &layout.name).is_some())
        else {
            continue;
        };
        let Some(old) = old.iter().find(|old| old.class == was) else {
            continue;
        };
        let file = |module: &mir::Module, make: FnId| {
            let file = &module.files[module.functions[make].source];
            (file.path.clone(), file.text.clone())
        };
        let lost = |name: &str| forgotten.contains(&(layout.name.clone(), name.to_owned()));
        let same_file = file(&before.mir, old.make) == file(module, new.make);
        // What it builds on and which of its functions others call can stand in another file.
        // An object that is there keeps what it has, whatever the new rules say about it.
        let kept = |parts: &[mir::Part]| {
            let parts = parts.iter().filter(|part| part.kind != mir::PartKind::Rules);
            parts.map(|part| (part.name.clone(), part.kind)).collect::<Vec<_>>()
        };
        let same_parts = kept(&new.parts) == kept(&old.parts);
        let again = again.contains(&new.class);
        if same_file && same_parts && !again && !new.parts.iter().any(|part| lost(&part.name)) {
            continue;
        }
        let was = &before.mir.classes[was as usize];
        let has = |part: &mir::Part| {
            // A behaviour keeps its parameters like fields.
            let kind = |part: &mir::Part| match part.kind {
                mir::PartKind::Parameter(..) if !new.behaviour => 0,
                mir::PartKind::Parameter(..) | mir::PartKind::Field => 1,
                mir::PartKind::Event => 2,
                mir::PartKind::Method => 3,
                mir::PartKind::Base => 4,
                mir::PartKind::Rules => 5,
            };
            let alike = |old: &mir::Part| old.name == part.name && kind(old) == kind(part);
            if lost(&part.name) || !old.parts.iter().any(alike) {
                return mir::Had::No;
            }
            let ty = |class: &mir::ClassLayout| {
                class.fields.iter().find(|(name, _)| *name == part.name).map(|(_, ty)| *ty)
            };
            let same = match (ty(was), ty(layout)) {
                (Some(a), Some(b)) => before.mir.spelled(a) == module.spelled(b),
                (a, b) => a.is_none() && b.is_none(),
            };
            if same { mir::Had::Same } else { mir::Had::Other }
        };
        if let Some((renewal, function)) = new.renewal(module, has, again) {
            module.twins.insert(renewal.renew, renewal.make);
            module.functions.push(function);
            out.push(renewal);
        }
    }
    out
}

#[derive(Debug)]
pub enum RelinkError {
    Compile(CompileError),
    Unsupported,
    /// The running program holds a function that is another one now.
    Held(Parted),
    Exhausted,
}

impl RelinkError {
    /// What is wrong, as `path:line: message` where a line is known.
    pub fn lines(&self, res: &Resolution<'_>) -> Vec<String> {
        match self {
            Self::Compile(e) => e.lines(res),
            other => vec![other.to_string()],
        }
    }
}
impl std::fmt::Display for RelinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Compile(e) => {
                let all: Vec<String> = e.problems().into_iter().map(|(_, why)| why).collect();
                f.write_str(&all.join("; "))
            }
            Self::Unsupported => f.write_str("a program built for release can't change while it runs"),
            Self::Held(Parted { path, line, captures: true, .. }) => write!(
                f,
                "{path}:{line}: This function uses other variables around it than before, and the running program still holds the one from before. It works after a restart"
            ),
            Self::Held(Parted { path, line, .. }) => write!(
                f,
                "{path}:{line}: The running program still holds this function, and several like it changed at once, so nothing says which one it is now. It works after a restart"
            ),
            Self::Exhausted => f.write_str("too many changes, restart"),
        }
    }
}

/// Whether a type of one program is what `b` is in another one.
fn same_type(before: &mir::Module, a: mir::Type, after: &mir::Module, b: mir::Type) -> bool {
    std::mem::discriminant(&a) == std::mem::discriminant(&b) && before.spelled(a) == after.spelled(b)
}

impl Links {
    pub(super) fn new(p: &Program, res: &Resolution<'_>, names: Names, renewals: Renewals) -> Self {
        let mut parents = vec![];
        for file in &res.files {
            let mut links = vec![None; file.ast.nodes.len()];
            for (parent, node) in file.ast.nodes.iter().enumerate() {
                for &child in &node.children {
                    links[child] = Some(parent);
                }
            }
            parents.push(links);
        }
        let mut qualified: Vec<String> = vec![];
        for (id, f) in p.mir.functions.iter() {
            let mut key = f.name.clone();
            if let Some(parent) = f.parent {
                if let Some(frame) = res.frames.get(id.0 as usize) {
                    let file = &res.files[frame.file];
                    let mut node = frame.owner;
                    let mut parts = vec![];
                    while let Some(up) = parents[frame.file][node] {
                        if up == res.frames[parent.0 as usize].owner {
                            break;
                        }
                        let n = &file.ast.nodes[up];
                        if matches!(n.kind, N::Property | N::Let | N::Var)
                            && let Some(name) = n.name.and_then(|s| s.text(file.source))
                        {
                            parts.push(name);
                        }
                        node = up;
                    }
                    parts.reverse();
                    key = format!("{}::{parts:?}::{key}", qualified[parent.0 as usize]);
                } else {
                    key = format!("{}::{key}", qualified[parent.0 as usize]);
                }
            }
            qualified.push(key);
        }
        let n = p.table.len() as u32;
        Self {
            mark: Arc::default(),
            names,
            qualified,
            functions: (0..n).collect(),
            dispatch: (0..n).map(|n| Some(FnId(n))).collect(),
            globals: (0..p.mir.globals.len()).collect(),
            global_count: p.mir.globals.len(),
            renewals,
            parted: vec![],
        }
    }
}
impl Program {
    pub(super) fn numbers(&self) -> &Numbers {
        &self.links.names.numbers
    }
    /// What gives the objects of the program before this one what is new.
    pub fn renewals(&self) -> &[mir::Renewal] {
        &self.links.renewals.last
    }
    /// What gives an object that a function of the older program `made` made what its class has gained since. Nothing if
    /// nobody waited in that one when this was compiled.
    pub fn late_renewals(&self, made: &Self) -> Option<&[mir::Renewal]> {
        let mut late = self.links.renewals.late.iter();
        late.find(|(mark, _)| Arc::ptr_eq(mark, &made.links.mark)).map(|(_, renewals)| &renewals[..])
    }
    pub fn global_names(&self) -> &BTreeMap<Global, (usize, String)> {
        &self.links.names.globals
    }
    #[inline]
    pub fn global_slot(&self, id: Global) -> usize {
        self.links
            .globals
            .get(id.0 as usize)
            .copied()
            .unwrap_or(id.0 as usize)
    }
    #[inline]
    pub fn global_count(&self) -> usize {
        self.links.global_count.max(self.mir.globals.len())
    }
    #[inline]
    pub fn function_count(&self) -> usize {
        self.links.dispatch.len().max(self.table.len())
    }
    #[inline]
    pub fn function_slot(&self, id: FnId) -> u32 {
        self.links
            .functions
            .get(id.0 as usize)
            .copied()
            .unwrap_or(id.0)
    }
    #[inline]
    pub fn dispatch(&self, slot: u32) -> Option<FnId> {
        if self.links.dispatch.is_empty() {
            return self.table.get(slot as usize).map(|_| FnId(slot));
        }
        self.links.dispatch.get(slot as usize).copied().flatten()
    }
    /// Whether each class, enum and struct of this program has the number in `next` that it has here, and each case what
    /// it holds here. Objects and lists only have the number of what they are. What was gone here already has nothing that
    /// could be taken for something else. With the same number and the same name it stands in the same file, see [`Numbers`].
    pub fn is_numbered_as(&self, next: &Self) -> bool {
        let same = |a: &str, b: &str| a == b || a.starts_with(crate::shapes::GONE);
        let (classes, enums, records) = (self.classes(), self.enums(), &self.mir.records);
        classes.len() <= next.classes().len()
            && enums.len() <= next.enums().len()
            && records.len() <= next.mir.records.len()
            && classes.iter().zip(next.classes()).all(|(a, b)| same(&a.name, &b.name))
            && enums.iter().zip(next.enums()).all(|(a, b)| same(&a.name, &b.name) && a.variants.iter().all(|one| b.variants.contains(one)))
            && records.iter().zip(&next.mir.records).all(|(a, b)| same(a, b))
    }
    /// What became of functions that the program before this one had. Nobody may hold any of these when this one takes
    /// its place.
    pub fn parted(&self) -> &[Parted] {
        &self.links.parted
    }
    /// The functions by their file and name. Several have the same name if nobody gave them one, as in
    /// `foes.filter(foe => …).map(foe => …)`.
    fn identities(&self) -> BTreeMap<(&str, &str), Vec<FnId>> {
        let mut out: BTreeMap<_, Vec<FnId>> = BTreeMap::new();
        for (i, key) in self.links.qualified.iter().enumerate() {
            out.entry((self.table[i].path.as_str(), key.as_str())).or_default().push(FnId(i as u32));
        }
        out
    }
    /// Which function of this program each one of `next` has been, and those of this one of which nobody can say what
    /// they are now.
    fn paired(&self, next: &Self) -> (Vec<Option<FnId>>, Vec<FnId>) {
        let old = self.identities();
        let (mut was, mut unknown) = (vec![None; next.table.len()], vec![]);
        for (key, now) in next.identities() {
            let Some(before) = old.get(&key) else { continue };
            let (mut before, mut now) = (before.clone(), now);
            if before.len() > 1 || now.len() > 1 {
                // What the script says about one tells which it is.
                let mut said = BTreeMap::<_, VecDeque<FnId>>::new();
                for id in before {
                    said.entry(self.written(id)).or_default().push_back(id);
                }
                now.retain(|&id| {
                    let same = said.get_mut(&next.written(id)).and_then(VecDeque::pop_front);
                    was[id.0 as usize] = same;
                    same.is_none()
                });
                before = said.into_values().flatten().collect();
                before.sort_unstable();
            }
            // Those that changed stand in the same order as before, unless one came or went as well.
            if before.len() == now.len() {
                for (before, now) in before.into_iter().zip(now) {
                    was[now.0 as usize] = Some(before);
                }
            } else if !now.is_empty() {
                unknown.extend(before);
            }
        }
        (was, unknown)
    }
    /// What the script says about a function.
    fn written(&self, id: FnId) -> Option<&str> {
        let f = &self.mir.functions[id];
        self.mir.files[f.source].text.get(f.span.start as usize..f.span.end as usize)
    }
    /// The line on which a function begins.
    fn line_of(&self, id: FnId) -> usize {
        let f = &self.mir.functions[id];
        let before = self.mir.files[f.source].text.as_bytes().iter().take(f.span.start as usize);
        before.filter(|&&byte| byte == b'\n').count() + 1
    }
    /// Compile against the previous image, leaving it executable on any failure.
    pub fn replacement(&self, res: &Resolution<'_>) -> Result<Self, RelinkError> {
        self.replacement_with(res, self.symbols.is_some(), &Forgotten::new(), &[])
    }
    /// The same with or without what a debugger needs. A program that never had
    /// it gets it this way while it runs. The fields that are `forgotten` count
    /// as new ones. In the `older` programs functions still wait.
    pub fn replacement_with(
        &self,
        res: &Resolution<'_>,
        symbols: bool,
        forgotten: &Forgotten,
        older: &[Arc<Program>],
    ) -> Result<Self, RelinkError> {
        if self.profile == Profile::Release || self.links.qualified.is_empty() {
            return Err(RelinkError::Unsupported);
        }
        let profile = match (symbols, self.symbols.is_some()) {
            (true, false) => Profile::Debug,
            (false, true) => Profile::Dev,
            _ => self.profile,
        };
        let mut next = compile_inner(res, profile, symbols, Some(Before { program: self, forgotten, older }), None, Some(self.typing))
            .map_err(RelinkError::Compile)?;
        let _step = crate::phases::Step::new("relink");
        let (was, unknown) = self.paired(&next);
        let mut parted: Vec<Parted> = unknown
            .into_iter()
            .map(|id| Parted {
                slot: self.function_slot(id),
                path: self.table[id.0 as usize].path.clone(),
                line: self.line_of(id),
                captures: false,
            })
            .collect();
        // The host gives an instance of a behaviour what it lacks, so its
        // methods and hooks may come to use more than they did.
        let of_a_behaviour = |f: &mir::Function| {
            let frame = f.parent.and_then(|parent| res.frames.get(parent.0 as usize));
            frame.is_some_and(|frame| res.files[frame.file].ast.is_behaviour(frame.owner))
        };
        let mut dispatch = vec![None; self.function_count()];
        for (i, was) in was.into_iter().enumerate() {
            let id = FnId(i as u32);
            let mut kept = None;
            if let Some(was) = was {
                let a = &self.mir.functions[was];
                let b = &next.mir.functions[id];
                // By name, because a new class changes the numbers of the others.
                let same = a.captures.len() == b.captures.len()
                    && a.captures.iter().zip(&b.captures).all(|(a, b)| {
                        self.links.names.cells.get(a) == next.links.names.cells.get(b)
                            && same_type(&self.mir, self.mir.cells[*a].ty, &next.mir, next.mir.cells[*b].ty)
                    });
                if !same && !of_a_behaviour(b) {
                    let (slot, path, line) = (self.function_slot(was), next.table[i].path.clone(), next.line_of(id));
                    parted.push(Parted { slot, path, line, captures: true });
                }
                kept = same.then_some(was);
            }
            let entry = &mut next.table[i];
            let slot = if let Some(was) = kept {
                let before = &self.table[was.0 as usize];
                let changed = before.code != entry.code
                    || before.params != entry.params
                    || before.result != entry.result
                    || before.inputs != entry.inputs
                    || before.registers != entry.registers;
                entry.version = before
                    .version
                    .checked_add(u32::from(changed))
                    .ok_or(RelinkError::Exhausted)?;
                self.function_slot(was)
            } else {
                let slot = u32::try_from(dispatch.len()).map_err(|_| RelinkError::Exhausted)?;
                if slot == u32::MAX {
                    return Err(RelinkError::Exhausted);
                }
                dispatch.push(None);
                slot
            };
            next.links.functions[i] = slot;
            dispatch[slot as usize] = Some(id);
        }
        next.links.dispatch = dispatch;
        next.links.parted = parted;
        let old = self
            .global_names()
            .iter()
            .map(|(&id, (file, name))| {
                (
                    (&self.mir.files[mir::Source(*file as u32)].path, name),
                    self.global_slot(id),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let anew = self.worked_out_anew(&next);
        let mut n = self.global_count();
        for (&id, (file, name)) in &next.links.names.globals {
            let path = &next.mir.files[mir::Source(*file as u32)].path;
            next.links.globals[id.0 as usize] =
                old.get(&(path, name)).copied().filter(|_| !anew.contains(&id)).unwrap_or_else(|| {
                    n += 1;
                    n - 1
                });
        }
        next.links.global_count = n;
        // Top-level statements can have observable effects. Only run the
        // declarations that supply new globals. Top-level bindings are stored
        // in global slots, so later declarations never read skipped registers.
        for range in &next.links.names.starts {
            if next.links.globals[range.globals.clone()]
                .iter()
                .any(|&slot| slot >= self.global_count())
            {
                continue;
            }
            let f = &next.mir.functions[range.id];
            let pc = |(b, i): (Block, usize)| {
                f.blocks
                    .values()
                    .take(b.0 as usize)
                    .map(|block| block.insts.len() + 1)
                    .sum::<usize>()
                    + i
            };
            next.table[range.id.0 as usize].code[pc(range.start)] = Code::Jump(Edge {
                pc: pc(range.end) as u32,
                copies: Box::new([]),
            });
        }
        Ok(next)
    }

    /// The names of `next` that have a value here already and get another one, as what a script says about a `let`
    /// or a `const` has changed, or something of this kind that it is made from.
    fn worked_out_anew(&self, next: &Self) -> BTreeSet<Global> {
        let mut before = BTreeMap::new();
        for range in &self.links.names.starts {
            for id in range.globals.clone() {
                if let Some((file, name)) = self.links.names.globals.get(&Global(id as u32)) {
                    before.insert((&self.mir.files[mir::Source(*file as u32)].path, name), range.written.as_ref());
                }
            }
        }
        let mut anew = BTreeSet::new();
        loop {
            let found = anew.len();
            for range in next.links.names.starts.iter().filter(|range| range.written.is_some()) {
                let ids = || range.globals.clone().map(|id| Global(id as u32));
                let changed = |id| {
                    let Some((file, name)) = next.links.names.globals.get(&id) else {
                        return false;
                    };
                    let path = &next.mir.files[mir::Source(*file as u32)].path;
                    before.get(&(path, name)).is_some_and(|was| *was != range.written.as_ref())
                };
                let f = &next.mir.functions[range.id];
                let insts = f.blocks.iter().flat_map(|(id, block)| {
                    block.insts.iter().enumerate().map(move |(at, inst)| ((id, at), *inst))
                });
                let own = insts.filter(|(at, _)| (range.start..range.end).contains(at));
                let mut reads = own.filter_map(|(_, inst)| match f.insts[inst].op {
                    mir::Op::Load(id) => Some(id),
                    _ => None,
                });
                if ids().any(changed) || reads.any(|id| anew.contains(&id) && !ids().any(|own| own == id)) {
                    anew.extend(ids());
                }
            }
            if anew.len() == found {
                return anew;
            }
        }
    }
}
