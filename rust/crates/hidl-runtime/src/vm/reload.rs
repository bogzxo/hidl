//! Checked VM transaction for the debugger's prepared module replacement.
use super::*;
use crate::{Object, arena::Entry as Row, heap::OwnTag, value::Kind};
use hidl_compiler::{
    Resolution,
    bytecode::RelinkError,
    mir::{Element, Module as Mir},
    phases::Step,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub enum Error {
    Busy,
    Stale,
    Module,
    Compile(RelinkError),
    Trap(Trap),
    Global(String),
    Field(String),
    Shape(String),
    Hook(Option<Fault>),
    Initializer(Option<Fault>),
}
impl From<Trap> for Error {
    fn from(e: Trap) -> Self {
        Self::Trap(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "reload failed: {self:?}")
    }
}
impl std::error::Error for Error {}
type Checked<T> = std::result::Result<T, Error>;

#[derive(Clone)]
pub struct Prepared {
    base: Arc<Program>,
    next: Arc<Program>,
    /// The type names of `next`.
    names: Arc<crate::TypeNames>,
    /// The files that changed, by their numbers in `base`.
    files: Vec<usize>,
}
impl Prepared {
    /// Does here what only depends on the two programs, so that little is left for the machine that takes the next one.
    fn new(base: Arc<Program>, next: Program, files: Vec<usize>) -> Self {
        let _step = Step::new("look around");
        base.look_around();
        next.look_around();
        let names = Arc::new(crate::TypeNames::of(&next));
        Self { base, next: Arc::new(next), names, files }
    }

    /// The program that is to run.
    pub fn program(&self) -> &Program {
        &self.next
    }

    /// Whether `vm` still runs the program that this was made to follow. If not, [`Vm::apply_reload`] refuses it.
    pub fn follows(&self, vm: &Vm) -> bool {
        Arc::ptr_eq(&self.base, &vm.program)
    }
}
/// What compiling the next program has to know of a machine. It is a copy, so that can happen on another thread while
/// the machine goes on. If its program is another one by then, [`Vm::apply_reload`] says [`Error::Stale`].
#[derive(Clone)]
pub struct Replacing {
    base: Arc<Program>,
    forgotten: hidl_compiler::bytecode::Forgotten,
    older: Vec<Arc<Program>>,
}
const _: () = {
    const fn goes_to_another_thread<T: Send>() {}
    goes_to_another_thread::<Replacing>();
    goes_to_another_thread::<Prepared>();
};
impl Replacing {
    /// As [`Vm::prepare_changes`].
    pub fn changes(&self, res: &Resolution<'_>) -> Checked<Prepared> {
        self.changed(res, None)
    }

    fn changed(&self, res: &Resolution<'_>, only: Option<&str>) -> Checked<Prepared> {
        let base = &self.base;
        let files = &base.mir().files;
        let mut changed = vec![];
        for (file, old) in files.values().enumerate() {
            let now = res.files.iter().find(|f| f.path == old.path);
            if now.ok_or(Error::Module)?.source != old.text {
                changed.push(file);
            }
        }
        let path = |file: usize| &files[Source(file as u32)].path;
        if only.is_some_and(|only| {
            files.len() != res.files.len()
                || !files.values().any(|f| f.path == only)
                || changed.iter().any(|&file| path(file) != only)
        }) {
            return Err(Error::Module);
        }
        let symbols = base.symbols().is_some();
        let next = base
            .replacement_with(res, symbols, &self.forgotten, &self.older)
            .map_err(Error::Compile)?;
        Ok(Prepared::new(base.clone(), next, changed))
    }
}
/// An object that a function made which waited over a reload.
pub(super) struct Late {
    object: Handle<Object>,
    /// The program of the function.
    maker: Arc<Program>,
    /// Whose task it was.
    owner: Option<u64>,
}
impl Late {
    pub fn root(&self) -> Value {
        Value::Object(self.object)
    }
}
/// What the objects of a class didn't get from a reload.
#[derive(Debug)]
pub struct Missed {
    pub class: String,
    /// The new member that needs a parameter of the class, and where it is.
    pub field: Option<(String, Site)>,
    /// Why the new fields have no value.
    pub fault: Option<Fault>,
    /// What `field` has now in those objects, if there is such a value.
    pub instead: Option<&'static str>,
}
#[derive(Debug, Default)]
pub struct Report {
    pub migrated: usize,
    pub retained: usize,
    pub hook: bool,
    /// For what [`Vm::catch_up_all`] says.
    pub missed: Vec<Missed>,
}
/// The type of a collection with the numbers of the next program. `None` if that
/// has no such type.
fn renumbered(before: &Mir, after: &Mir, ty: Type) -> Option<Type> {
    let at = |n: Option<usize>| n.and_then(|n| u32::try_from(n).ok());
    let element = |el| {
        Some(match el {
            Element::Class(id) => {
                let name = &before.classes.get(id as usize)?.name;
                Element::Class(at(after.classes.iter().position(|c| c.name == *name))?)
            }
            Element::Enum(id) => {
                let name = &before.enums.get(id as usize)?.name;
                Element::Enum(at(after.enums.iter().position(|e| e.name == *name))?)
            }
            Element::Record(id) => {
                let name = before.records.get(id as usize)?;
                Element::Record(at(after.records.iter().position(|r| r == name))?)
            }
            el => el,
        })
    };
    Some(match ty {
        Type::List(el) => Type::List(element(el)?),
        Type::Map(el) => Type::Map(element(el)?),
        ty => ty,
    })
}

impl Vm {
    /// The caller may compile while execution is paused, but publication is a
    /// separate operation. File order is also the debugger's source index.
    pub fn prepare_reload(&self, path: &str, res: &Resolution<'_>) -> Checked<Prepared> {
        let mut prepared = self.replacing().changed(res, Some(path))?;
        if prepared.files.is_empty() {
            let mut files = prepared.base.mir().files.values();
            prepared.files.extend(files.position(|f| f.path == path));
        }
        Ok(prepared)
    }

    /// Like [`Self::prepare_reload`] for any number of changed files, and `res`
    /// may have new ones.
    pub fn prepare_changes(&self, res: &Resolution<'_>) -> Checked<Prepared> {
        self.replacing().changes(res)
    }

    /// What [`Replacing::changes`] needs to compile the next program without this machine.
    pub fn replacing(&self) -> Replacing {
        Replacing {
            base: self.current.as_ref().unwrap_or(&self.program).clone(),
            forgotten: self.forgotten.clone(),
            older: self.older(),
        }
    }
    /// The programs from before the last reload in which functions still wait.
    fn older(&self) -> Vec<Arc<Program>> {
        let base = self.current.as_ref().unwrap_or(&self.program);
        let mut older: Vec<Arc<Program>> = vec![];
        for one in self.suspended.iter().map(|waits| &waits.program).chain([&self.program]) {
            if !Arc::ptr_eq(one, base) && !older.iter().any(|known| Arc::ptr_eq(known, one)) {
                older.push(one.clone());
            }
        }
        older
    }

    /// The same program with or without what a debugger needs, for
    /// [`Self::apply_reload`]. `res` is of the sources it was made from. Nothing
    /// moves and no `on_reload` runs. A coroutine that waits goes on in the old
    /// one until it returns.
    pub fn prepare_symbols(&self, res: &Resolution<'_>, symbols: bool) -> Checked<Prepared> {
        let base = &self.program;
        let files = &base.mir().files;
        let same = |(a, b): (&hidl_compiler::mir::SourceData, &hidl_compiler::File<'_>)| {
            a.path == b.path && a.text == b.source
        };
        if files.len() != res.files.len() || !files.values().zip(&res.files).all(same) {
            return Err(Error::Module);
        }
        let next = base
            .replacement_with(res, symbols, &Default::default(), &self.older())
            .map_err(Error::Compile)?;
        Ok(Prepared::new(base.clone(), next, vec![]))
    }

    /// This program with something more at the end of `path`, for
    /// [`Self::apply_reload`] on a machine set [aside](Self::aside). Nothing
    /// moves and no `on_reload` runs.
    #[cfg(feature = "debugger")]
    pub fn prepare_question(&self, path: &str, res: &Resolution<'_>) -> Checked<Prepared> {
        let mut prepared = self.prepare_reload(path, res)?;
        prepared.files.clear();
        Ok(prepared)
    }

    pub fn apply_reload(&mut self, change: Prepared) -> Checked<Report> {
        if self.status != Status::Ready
            || self.steps != 0
            || self.current.is_some()
            || !self.late.is_empty()
            || !self.frames.is_empty()
            || self.initialized != self.program.mir().initializers.len()
        {
            return Err(Error::Busy);
        }
        #[cfg(feature = "debugger")]
        if self.debug_fuel.is_some_and(|n| n != 0) {
            return Err(Error::Busy);
        }
        if !Arc::ptr_eq(&self.program, &change.base) {
            return Err(Error::Stale);
        }
        let mut step = Step::new("a machine");
        let mut vm = Vm::with_names(change.next.clone(), change.names.clone(), self.limits)?;
        // The candidate has no host callbacks or debugger fuel. Existing
        // registrations stay with the live heap, including across rollback.
        // The two share every page from here on.
        self.heap.known.forget_all();
        vm.heap.known.forget_all();
        vm.heap.state = self.heap.state.clone();
        // What follows writes to objects directly.
        vm.heap.mark_again();
        vm.heap.branch = self.heap.branch;
        vm.use_flag(self.cancel.clone());
        vm.core = self.core.clone();
        vm.unit_context = self.unit_context;
        vm.contracts = self.contracts.clone();
        Rc::make_mut(&mut vm.functions)[..self.functions.len()].clone_from_slice(&self.functions);
        vm.globals[..self.globals.len()].clone_from_slice(&self.globals);
        step.next("retag");
        // First of all, because what follows checks types and makes objects,
        // both with the numbers of the new program.
        vm.retag(&self.program)?;
        let (before, after) = (self.program.mir(), vm.program.mir());
        vm.contracts.get_mut().retain(|_, (_, ty)| {
            let now = renumbered(before, after, *ty);
            *ty = now.unwrap_or(*ty);
            now.is_some()
        });
        vm.heap.state.cases.clear();
        step.next("globals");
        let mut hooks = vec![];
        for &file in &change.files {
            let path = &self.program.mir().files[Source(file as u32)].path;
            if let Some(hook) = vm.program.lookup(path, "on_reload") {
                hooks.push((hook, self.old_globals(&mut vm.heap, file)?));
            }
        }
        let mut report = Report::default();
        let mut keep = BTreeSet::new();
        for (&id, (_, name)) in vm.program.global_names() {
            let slot = vm.program.global_slot(id);
            keep.insert(slot);
            if let Some(v) = &vm.globals[slot] {
                vm.guard(v, vm.program.mir().globals[id].ty)
                    .map_err(|_| Error::Global(name.clone()))?;
                report.retained += 1;
            }
        }
        for s in &self.suspended {
            keep.extend(
                s.program
                    .global_names()
                    .keys()
                    .map(|&id| s.program.global_slot(id)),
            );
        }
        for (i, slot) in vm.globals.iter_mut().enumerate() {
            if !keep.contains(&i) {
                *slot = None;
            }
        }
        vm.migrating = true;
        if report.retained != vm.program.global_names().len() {
            if vm.initialize().is_err() || vm.fault.is_some() {
                return Err(Error::Initializer(vm.fault));
            }
        } else {
            vm.initialized = vm.program.mir().initializers.len();
        }
        vm.migrating = false;
        step.next("structs");
        let roots = self.globals.iter().flatten().cloned().chain(
            self.suspended
                .iter()
                .flat_map(|s| [Value::Coroutine(s.handle), Value::Coroutine(s.waiting)]),
        );
        let live = self.heap.reload_marks(roots)?;
        vm.heap.known.forget_all();
        let parted = change.next.parted();
        if !parted.is_empty() {
            let slab = &self.heap.state.slabs.closures;
            for index in 0..slab.len {
                if let Row::Live(row) = slab.entry(index)
                    && live[row.slot as usize]
                    && let Some(one) = parted.iter().find(|one| one.slot == row.data.function)
                {
                    return Err(Error::Compile(RelinkError::Held(one.clone())));
                }
            }
        }
        let slab = &self.heap.state.slabs.objects;
        for index in 0..slab.len {
            let Row::Live(row) = slab.entry(index) else {
                continue;
            };
            if !live[row.slot as usize] {
                continue;
            }
            let Some(name) = row.data.shape() else {
                continue;
            };
            let Some(before) = self.program.shape(name) else {
                continue;
            };
            if !change.files.contains(&before.site.file) {
                continue;
            }
            let after = change.next.shape(name).ok_or_else(|| Error::Shape(name.to_owned()))?;
            vm.migrate_row(index, &row.data, before, after)?;
            report.migrated += 1;
        }
        step.next("exchange");
        for (id, old) in hooks {
            if vm.call(id, &[old]).is_err() || vm.fault.is_some() {
                return Err(Error::Hook(vm.fault));
            }
            report.hook = true;
        }
        self.program = vm.program;
        self.numbered = None;
        self.told.clear();
        if !change.files.is_empty() {
            self.forgotten.clear();
        }
        #[cfg(feature = "bindings")]
        self.hosts.renumber();
        // Compiled code belongs to the replaced program.
        self.recompile();
        self.variant_names.clear();
        // Counts of the replaced code no longer index the new code.
        if self.counters.is_some() {
            self.counters = None;
            self.enable_counters();
        }
        self.globals = vm.globals;
        self.functions = vm.functions;
        self.initializer_bits = vm.initializer_bits;
        self.literals = vm.literals;
        self.field_positions = vm.field_positions;
        self.field_ic = vm.field_ic;
        self.contracts = vm.contracts;
        self.signed = Default::default();
        self.initialized = vm.initialized;
        self.heap.known.forget_all();
        self.heap.state = vm.heap.state;
        self.heap.set_type_names(change.names);
        self.fault = None;
        #[cfg(feature = "debugger")]
        {
            self.debug_fuel = None;
        }
        Ok(report)
    }

    /// Class and variant numbers index the layouts of one program. Move every
    /// tagged row to the replacement's numbers, and give a kept class its new
    /// slot order: fields the class gained start null, dropped ones go last.
    fn retag(&mut self, before: &Program) -> Checked<()> {
        let program = self.program.clone();
        let next_of: Vec<_> = before.classes().iter().map(|old| program.only_class(&old.name)).collect();
        for index in 0..self.heap.state.slabs.objects.len {
            let Row::Live(row) = self.heap.state.slabs.objects.entry(index) else {
                continue;
            };
            let Some(tag) = row.data.3.get() else { continue };
            if tag & CLASS_TAG == 0 {
                let next = row.data.shape().and_then(|shape| program.case(shape));
                if next != Some(tag) {
                    self.heap.state.slabs.objects[index].data.3 = next.map_or(OwnTag::NONE, OwnTag::from);
                }
                continue;
            }
            let id = (tag & !CLASS_TAG) as usize;
            let Some(next) = next_of.get(id).copied().flatten() else {
                self.heap.state.slabs.objects[index].data.3 = OwnTag::NONE;
                continue;
            };
            let in_order = row.data.0.len() >= next.fields.len()
                && row
                    .data
                    .0
                    .iter()
                    .zip(&next.fields)
                    .all(|((key, _), (name, _))| key.as_str() == name);
            if !in_order {
                let mut rest = row.data.0.clone();
                let mut slots = Vec::with_capacity(rest.len() + next.fields.len());
                for (name, _) in &next.fields {
                    slots.push(match rest.iter().position(|(k, _)| k.as_str() == name) {
                        Some(at) => rest.remove(at),
                        None => (self.heap.intern(name)?, Value::Null),
                    });
                }
                slots.append(&mut rest);
                let old = self.heap.state.slabs.objects[index].data.0.len();
                let grown = (slots.len() - old) * size_of::<(Text, Value)>();
                if self.heap.state.used + grown > self.heap.state.limit {
                    return Err(Trap::HeapLimit.into());
                }
                self.heap.state.used += grown;
                self.heap.state.slabs.objects[index].data.0 = slots;
            }
            // Writing copies the page, which the history has too.
            if tag != CLASS_TAG | next.id {
                self.heap.state.slabs.objects[index].data.3 = (CLASS_TAG | next.id).into();
            }
        }
        Ok(())
    }

    /// Whether an object that `make` of the program `before` made lacks
    /// something that the one of today gives it, as `type_name` has a new field,
    /// method or hook, or a field of another type.
    pub fn outgrown(&self, before: &Program, type_name: &str, make: FnId) -> bool {
        let (Some(old), Some(new)) = (before.class(type_name), self.program.class(type_name)) else {
            return true;
        };
        let known = |(name, ty): &(String, Type)| {
            let was = old.fields.iter().find(|(old, _)| old == name);
            was.is_some_and(|(_, was)| {
                before.mir().spelled(*was) == self.program.mir().spelled(*ty)
            })
        };
        let slots = before.function_count() as u32;
        let mut functions = self.program.mir().functions.iter();
        let renewal = self.program.renewals().iter().find(|r| r.make == make);
        renewal.is_some_and(|renewal| !renewal.gained.is_empty())
            || !new.fields.iter().all(known)
            || functions
                .any(|(id, f)| f.parent == Some(make) && self.program.function_slot(id) >= slots)
    }

    /// The call that gives `object`, made by the program `before`, what its
    /// class has gained, instead of a call of the constructor `make` with
    /// `args`. It returns a copy for [`Self::catch_up`], and calculates nothing
    /// that the object has already. `None` if only the constructor can help.
    pub fn renewal(
        &mut self,
        before: &Program,
        object: Handle<Object>,
        make: FnId,
        args: &[Value],
    ) -> std::result::Result<Option<(FnId, Vec<Value>)>, Trap> {
        let program = self.program.clone();
        match program.renewals().iter().find(|r| r.make == make) {
            Some(renewal) => self.renewal_by(renewal, before, object, args),
            None => Ok(None),
        }
    }
    fn renewal_by(
        &mut self,
        renewal: &hidl_compiler::mir::Renewal,
        before: &Program,
        object: Handle<Object>,
        args: &[Value],
    ) -> std::result::Result<Option<(FnId, Vec<Value>)>, Trap> {
        let program = self.program.clone();
        let tag = self.heap.object(object)?.variant_tag().filter(|tag| tag & CLASS_TAG != 0);
        // It may be an object of a class that builds on this one.
        let Some(own) = tag.map(|tag| tag & !CLASS_TAG).filter(|&own| program.mir().is_a(own, renewal.class)) else {
            return Ok(None);
        };
        if args.len() != renewal.arguments {
            return Ok(None);
        }
        let new = &program.classes()[renewal.class as usize];
        let old = before.class(&new.name);
        let ty = |program: &Program, class: &hidl_compiler::mir::ClassLayout, name: &str| {
            let field = class.fields.iter().find(|(field, _)| field == name);
            field.map(|(_, ty)| program.mir().spelled(*ty))
        };
        let mut args = args.to_vec();
        for (at, (name, given)) in renewal.parameters.iter().enumerate() {
            let was = old.and_then(|old| ty(before, old, name));
            if was.is_none() || was != ty(&program, new, name) || renewal.gained.contains(name) {
                continue;
            }
            if let Some(held) = self.heap.object(object)?.get(name) {
                args[at] = held.clone();
                if let Some(given) = *given {
                    args[given] = Value::Bool(true);
                }
            }
        }
        let declared = program.classes()[own as usize].fields.len();
        args.push(Value::Object(self.heap.copy_object(object, declared)?));
        Ok(Some((renewal.renew, args)))
    }

    /// Give the objects of plain classes what a reload added to these. Returns
    /// what went wrong, by the class: a fault, or what an object can't know.
    /// Behaviours are up to the host, which made them.
    pub fn catch_up_all(&mut self, before: &Program) -> std::result::Result<Vec<Missed>, Trap> {
        let program = self.program.clone();
        let renewals: Vec<_> = program.renewals().iter().filter(|r| !r.behaviour).collect();
        let mut missed = vec![];
        if renewals.is_empty() {
            return Ok(missed);
        }
        let roots = self.globals.iter().flatten().cloned().chain(
            (self.suspended.iter())
                .flat_map(|s| [Value::Coroutine(s.handle), Value::Coroutine(s.waiting)]),
        );
        let live = self.heap.reload_marks(roots)?;
        let mut objects = vec![];
        let slab = &self.heap.state.slabs.objects;
        for index in 0..slab.len {
            let Row::Live(row) = slab.entry(index) else {
                continue;
            };
            let Some(tag) = row.data.3.get().filter(|tag| live[row.slot as usize] && tag & CLASS_TAG != 0) else {
                continue;
            };
            // What a class builds on comes first, as when an object is made.
            let mut line: Vec<u32> = program.mir().line(tag & !CLASS_TAG).collect();
            line.reverse();
            for class in line {
                if let Some(renewal) = renewals.iter().find(|r| r.class == class) {
                    objects.push((self.heap.state.table.handle::<Object>(row.slot), *renewal));
                }
            }
        }
        // It is no part of a tick.
        let steps = self.steps;
        for (object, renewal) in objects {
            self.renew(before, object, renewal, false, &mut missed)?;
            self.steps = steps;
        }
        Ok(missed)
    }

    /// Gives an object of a class what `renewal` has for it. One that is `late` was made after the reload, by a function
    /// of the older program `before`.
    fn renew(
        &mut self,
        before: &Program,
        object: Handle<Object>,
        renewal: &hidl_compiler::mir::Renewal,
        late: bool,
        missed: &mut Vec<Missed>,
    ) -> std::result::Result<(), Trap> {
        let class = self.program.classes()[renewal.class as usize].name.clone();
        let mut miss = |field: Option<&(String, Site)>, fault, instead| {
            let same = |miss: &Missed| miss.class == class && miss.field.as_ref() == field;
            if !missed.iter().any(same) {
                missed.push(Missed { class: class.clone(), field: field.cloned(), fault, instead });
            }
        };
        if !renewal.lacking.is_empty() {
            let given = self.fill_in(object)?;
            for field in &renewal.lacking {
                let instead = given.iter().find(|(name, _)| *name == field.0);
                miss(Some(field), None, instead.map(|&(_, text)| text));
            }
        }
        let mut args = vec![Value::Null; renewal.arguments];
        for given in renewal.parameters.iter().filter_map(|(_, given)| *given) {
            args[given] = Value::Bool(false);
        }
        let Some((renew, args)) = self.renewal_by(renewal, before, object, &args)? else {
            return Ok(());
        };
        match self.call(renew, &args) {
            Ok(Value::Object(fresh)) if self.fault.is_none() => self.join_fresh(before, object, fresh, !late)?,
            _ => {
                miss(None, self.fault.take(), None);
                self.forget_fault();
                // The other objects of the class have the fields.
                if !late {
                    self.forget_fields(renewal.make);
                }
                self.fill_in(object)?;
            }
        }
        Ok(())
    }

    /// Notes an object that a function from before a reload makes, for [`Self::renew_late`].
    #[cold]
    pub(super) fn note_late(&mut self, object: Handle<Object>) {
        self.late.push(Late { object, maker: self.program.clone(), owner: self.concurrency.current_owner });
    }

    /// Gives the objects that functions from before a reload made since the last call what their classes and structs have
    /// gained. Those functions only know the fields of their own time, and everybody else counts on the ones of today.
    /// It is an entry of its own and no part of the tick, so it neither counts its steps nor stops for a debugger.
    #[cold]
    pub(super) fn renew_late(&mut self) -> std::result::Result<(), Trap> {
        let late = std::mem::take(&mut self.late);
        let (steps, owner, fault) = (self.steps, self.concurrency.current_owner, self.fault.take());
        #[cfg(feature = "debugger")]
        let watched = (self.debug_fuel.take(), self.debug.put_away());
        let mut missed = vec![];
        let mut done = Ok(());
        for one in late {
            self.steps = 0;
            self.concurrency.current_owner = one.owner;
            done = done.and(self.renew_one(&one, &mut missed));
        }
        #[cfg(feature = "debugger")]
        {
            self.debug_fuel = watched.0;
            self.debug.take_back(watched.1);
        }
        (self.steps, self.concurrency.current_owner, self.fault) = (steps, owner, fault);
        // A function that makes one each second says it once.
        for one in missed {
            if self.told.insert((one.class.clone(), one.field.as_ref().map(|(name, _)| name.clone()))) {
                self.missed.push(one);
            }
        }
        done
    }

    fn renew_one(&mut self, one: &Late, missed: &mut Vec<Missed>) -> std::result::Result<(), Trap> {
        let Ok(fields) = self.heap.object(one.object) else { return Ok(()) };
        if let Some(name) = fields.shape() {
            let name = name.to_owned();
            return self.renew_struct(one, &name, missed);
        }
        let Some(tag) = fields.variant_tag().filter(|tag| tag & CLASS_TAG != 0) else { return Ok(()) };
        let program = self.program.clone();
        if let Some(renewals) = program.late_renewals(&one.maker) {
            // What a class builds on comes first, as when an object is made.
            let mut line: Vec<u32> = program.mir().line(tag & !CLASS_TAG).collect();
            line.reverse();
            for class in line {
                if let Some(renewal) = renewals.iter().find(|renewal| renewal.class == class) {
                    self.renew(&one.maker, one.object, renewal, true, missed)?;
                }
            }
        } else if !self.fill_in(one.object)?.is_empty() {
            let class = program.classes()[(tag & !CLASS_TAG) as usize].name.clone();
            missed.push(Missed { class, field: None, fault: None, instead: None });
        }
        Ok(())
    }

    /// The same for a struct, as a reload does it for those that are there.
    fn renew_struct(&mut self, one: &Late, name: &str, missed: &mut Vec<Missed>) -> std::result::Result<(), Trap> {
        let program = self.program.clone();
        let (Some(before), Some(after)) = (one.maker.shape(name), program.shape(name)) else { return Ok(()) };
        let fields = |shape: &hidl_compiler::shapes::Shape| -> Vec<(String, String)> {
            shape.fields.iter().map(|field| (field.name.clone(), field.ty.clone())).collect()
        };
        if fields(before) == fields(after) {
            return Ok(());
        }
        let index = self.heap.state.table.lookup(Kind::Object, one.object.key)?;
        let had = self.heap.object(one.object)?.clone();
        if self.migrate_row(index, &had, before, after).is_err() {
            let fault = self.fault.take();
            self.forget_fault();
            missed.push(Missed { class: after.name.clone(), field: None, fault, instead: None });
            return Ok(());
        }
        // The fields went in all at once, past what tells the collection about them.
        let has: Vec<Value> = self.heap.object(one.object)?.iter().map(|(_, value)| value.clone()).collect();
        has.iter().for_each(|value| self.heap.write_barrier(value));
        Ok(())
    }

    /// What objects that a function from before a reload made didn't get, once for each reload.
    pub fn take_missed(&mut self) -> Vec<Missed> {
        std::mem::take(&mut self.missed)
    }

    /// Give the fields of `object` that have no value of their type yet an empty
    /// one, so that the script can go on with it. Returns their names with what
    /// they have now. There is none for an object of a class.
    pub fn fill_in(&mut self, object: Handle<Object>) -> std::result::Result<Vec<(String, &'static str)>, Trap> {
        use hidl_compiler::mir::Unit as U;
        let tag = self.heap.object(object)?.variant_tag();
        let class = tag.filter(|tag| tag & CLASS_TAG != 0).map(|tag| (tag & !CLASS_TAG) as usize);
        let Some(class) = class.and_then(|class| self.program.classes().get(class)) else {
            return Ok(vec![]);
        };
        let mut filled = vec![];
        for (name, ty) in class.fields.clone() {
            let held = self.heap.object(object)?.get(&name).cloned().unwrap_or(Value::Null);
            if held != Value::Null || self.guard(&held, ty).is_ok() {
                continue;
            }
            let (value, text) = match ty {
                Type::Int => (Value::Int(0), "0"),
                Type::F32 => (Value::F32(0.0), "0"),
                Type::F64 => (Value::F64(0.0), "0"),
                Type::Bool => (Value::Bool(false), "false"),
                Type::Str => (Value::Text("".into()), "an empty text"),
                Type::Vec2 => (Value::Vec2([0.0; 2]), "zeros"),
                Type::Vec3 => (Value::Vec3([0.0; 3]), "zeros"),
                Type::Vec4 => (Value::Vec4([0.0; 4].into()), "zeros"),
                Type::Quat => (Value::Quat([0.0, 0.0, 0.0, 1.0].into()), "no rotation"),
                Type::Measure(U::Frames) => (Value::Frames(0), "0"),
                Type::Measure(U::Length | U::Px) => (Value::Px(0.0), "0"),
                Type::Measure(U::Deg) => (Value::Degrees(0.0), "0"),
                Type::Measure(U::Seconds) => (Value::Seconds(0.0), "0"),
                Type::Measure(U::Ms) => (Value::Milliseconds(0.0), "0"),
                Type::List(_) => (Value::List(self.heap.alloc_list()?), "an empty list"),
                Type::Map(_) => (Value::Map(self.heap.alloc_map()?), "an empty map"),
                _ => continue,
            };
            if self.guard(&value, ty).is_ok() {
                self.heap.set_field(object, &name, value)?;
                filled.push((name, text));
            }
        }
        Ok(filled)
    }

    /// The new fields of a class could not be given to an object, so the next
    /// reload tries it again.
    pub fn forget_fields(&mut self, make: FnId) {
        let program = self.program.clone();
        if let Some(renewal) = program.renewals().iter().find(|r| r.make == make) {
            let class = &program.classes()[renewal.class as usize].name;
            let fields = renewal.gained.iter().map(|field| (class.clone(), field.clone()));
            self.forgotten.extend(fields);
        }
    }

    /// Take from `object`, made by the program `before`, the fields its class has
    /// no longer.
    pub fn drop_fields(
        &mut self,
        before: &Program,
        type_name: &str,
        object: Handle<Object>,
    ) -> std::result::Result<(), Trap> {
        let program = self.program.clone();
        let now = program.class(type_name).map_or(&[][..], |class| &class.fields);
        let had = before.class(type_name).map_or(&[][..], |class| &class.fields);
        let mut gone = had.iter().filter(|(name, _)| !now.iter().any(|(kept, _)| kept == name)).peekable();
        if gone.peek().is_none() {
            return Ok(());
        }
        let tag = self.heap.object(object)?.variant_tag();
        for (name, _) in gone {
            self.heap.remove_field(object, name)?;
        }
        // They came after all that the class has now, whose places are the same.
        if let Some(tag) = tag {
            self.heap.set_variant_tag(object, tag)?;
        }
        Ok(())
    }

    /// Give `object`, made by an older program, what `fresh` of the same class
    /// has and it lacks: new fields and those whose value no longer fits,
    /// methods and hooks. What `fresh` takes along sees `object` as `this`.
    /// `fresh` is of no use afterwards.
    pub fn catch_up(
        &mut self,
        before: &Program,
        object: Handle<Object>,
        fresh: Handle<Object>,
    ) -> std::result::Result<(), Trap> {
        self.join_fresh(before, object, fresh, true)
    }

    /// `all_lack` says that no object of the class has yet what it gained in the last reload, whatever stands there.
    fn join_fresh(
        &mut self,
        before: &Program,
        object: Handle<Object>,
        fresh: Handle<Object>,
        all_lack: bool,
    ) -> std::result::Result<(), Trap> {
        const HOOKS: &str = "$hidl.lifecycle";
        let class = |program: &Program, h| {
            let tag = self.heap.object(h).ok()?.variant_tag()?;
            let class = program.classes().get((tag & !CLASS_TAG) as usize);
            class.filter(|_| tag & CLASS_TAG != 0).cloned()
        };
        let fields = class(&self.program, fresh).map_or(vec![], |class| {
            let had = before.class(&class.name);
            let had = had.map_or(vec![], |c| c.fields.clone());
            let renewals = self.program.renewals().iter().filter(|_| all_lack);
            let gained: Vec<&String> =
                renewals.filter(|r| self.program.mir().is_a(class.id, r.class)).flat_map(|r| &r.gained).collect();
            let new = |name: &str| {
                !had.iter().any(|(old, _)| old == name) || gained.iter().any(|new| *new == name)
            };
            class.fields.iter().map(|(name, ty)| (name.clone(), *ty, new(name))).collect()
        });
        // Which function an object has under a name, where one class replaces that of another.
        let methods = class(&self.program, fresh).filter(|class| class.base.is_some()).map_or(vec![], |c| c.methods);
        let given: Vec<(Text, Value)> = self.heap.object(fresh)?.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let tag = self.heap.object(object)?.variant_tag();
        let mut cells = vec![];
        for (key, value) in given {
            let name = key.as_str();
            if let Value::Closure(method) = &value {
                cells.extend_from_slice(&self.heap.closure(*method)?.captures);
            }
            let held = self.heap.object(object)?.get(name).cloned();
            if name == HOOKS {
                let (Some(Value::List(old)), Value::List(new)) = (held, value) else {
                    return Err(Trap::ExpectedReference);
                };
                for hook in 0..self.heap.list(new)?.len() {
                    let new = self.heap.list(new)?[hook].clone();
                    let has = self.heap.list(old)?.get(hook).cloned();
                    if !self.goes_on(has.as_ref(), &new)? {
                        self.heap.list_set(old, hook, new)?;
                    }
                }
                continue;
            }
            if let Some((_, right)) = methods.iter().find(|(method, _)| method == name)
                && let (Some(Value::Closure(old)), Value::Closure(new)) = (&held, &value)
            {
                let right = self.program.function_slot(*right);
                let [old, new] = [self.heap.closure(*old)?.function, self.heap.closure(*new)?.function];
                if old != right && new == right {
                    self.heap.set_field(object, name, value)?;
                    continue;
                }
            }
            let declared = fields.iter().find(|(field, ..)| field == name);
            let kept = match (held, declared) {
                (None, _) | (_, Some((_, _, true))) => None,
                (Some(held), Some(&(_, ty, _))) => match self.guard(&held, ty) {
                    Ok(()) => continue,
                    Err(why) => super::collections::written(&held).and_then(|bits| super::collections::fitting(why, bits).ok()),
                },
                (Some(held), None) if self.goes_on(Some(&held), &value)? => continue,
                (Some(_), None) => None,
            };
            self.heap.set_field(object, name, kept.unwrap_or(value))?;
        }
        // All of it is what its class has, so it is still one of that.
        if let Some(tag) = tag {
            self.heap.set_variant_tag(object, tag)?;
        }
        // One cell holds `this` for all methods of an object.
        for cell in cells {
            if *self.heap.cell(cell)? == Value::Object(fresh) {
                self.heap.set_cell(cell, Value::Object(object))?;
            }
        }
        Ok(())
    }

    /// Whether an object can keep the function `held`. One the program has no
    /// longer becomes `now`, wherever it was handed to in the meantime.
    fn goes_on(&mut self, held: Option<&Value>, now: &Value) -> std::result::Result<bool, Trap> {
        let (Some(&Value::Closure(held)), &Value::Closure(now)) = (held, now) else {
            return Ok(held == Some(now));
        };
        let slot = self.heap.closure(held)?.function;
        let program = &self.program;
        if slot as usize >= program.function_count() || program.dispatch(slot).is_some() {
            return Ok(true);
        }
        let now = self.heap.closure(now)?.clone();
        self.heap.set_closure(held, now)?;
        Ok(true)
    }

    fn migrate_row(
        &mut self,
        index: usize,
        fields: &crate::Fields,
        before: &hidl_compiler::shapes::Shape,
        after: &hidl_compiler::shapes::Shape,
    ) -> Checked<()> {
        let input = self.heap.alloc_object()?;
        let mut supplied = 0;
        for (i, (key, v)) in fields.iter().enumerate() {
            let key = key.as_str();
            let mut value = v.clone();
            if let Some(f) = after.field(key) {
                match (f.ty.trim_end_matches('?'), v) {
                    ("f64" | "float", Value::Int(n)) => value = Value::F64(*n as f64),
                    ("f64" | "float", Value::F32(n)) => value = Value::F64(*n as f64),
                    ("f32", Value::Int(n)) => value = Value::F32(*n as f32),
                    _ => {}
                }
            } else if !after.open || before.field(key).is_some() {
                continue;
            }
            self.heap.set_field(input, key, value)?;
            supplied += usize::from(i < fields.supplied());
        }
        let converter = self
            .program
            .lookup(&after.module, &format!("<check:{}>", after.name))
            .ok_or_else(|| Error::Shape(after.identity()))?;
        let result = self.call(converter, &[Value::Object(input)]);
        let output = match result {
            Ok(Value::Object(h)) if self.fault.is_none() => h,
            _ => {
                let field = self
                    .fault
                    .as_ref()
                    .and_then(|fault| after.fields.iter().find(|field| field.site == fault.site))
                    .ok_or_else(|| Error::Shape(after.identity()))?;
                return Err(Error::Field(format!("{}.{}", after.identity(), field.name)));
            }
        };
        self.heap.mark_supplied(output, supplied)?;
        let fresh = self.heap.state.table.lookup(Kind::Object, output.key)?;
        // Exchange payloads only. Existing handles, aliases, cycles and
        // aggregate heap accounting all remain valid.
        let slab = &mut self.heap.state.slabs.objects;
        let new = std::mem::take(&mut slab[fresh].data);
        slab[fresh].data = std::mem::replace(&mut slab[index].data, new);
        self.heap.known.forget_all();
        Ok(())
    }

    fn old_globals(&self, heap: &mut Heap, file: usize) -> Checked<Value> {
        let root = heap.alloc_object()?;
        let mut copies = BTreeMap::new();
        let mut pending = vec![];
        let mut copy =
            |heap: &mut Heap, pending: &mut Vec<(Value, Value)>, v: &Value| -> Host<Value> {
                self.heap.validate(v)?;
                let Some((_, key)) = v.reference() else {
                    return Ok(v.clone());
                };
                if let Some(value) = copies.get(&key.slot) {
                    return Ok(Value::clone(value));
                }
                let clone = match v {
                    Value::Object(_) => Value::Object(heap.alloc_object()?),
                    Value::List(_) => Value::List(heap.alloc_list()?),
                    Value::Tuple(_) => Value::Tuple(heap.alloc_list()?),
                    Value::Map(_) => Value::Map(heap.alloc_map()?),
                    _ => return Ok(v.clone()),
                };
                copies.insert(key.slot, clone.clone());
                pending.push((v.clone(), clone.clone()));
                Ok(clone)
            };
        for (&id, (f, name)) in self.program.global_names() {
            if *f == file {
                let value = copy(heap, &mut pending, self.global(id)?)?;
                heap.set_field(root, name, value)?;
            }
        }
        while let Some((src, dst)) = pending.pop() {
            match (src, dst) {
                (Value::Object(a), Value::Object(b)) => {
                    for (k, v) in self.heap.object(a)?.iter() {
                        let value = copy(heap, &mut pending, v)?;
                        heap.set_field(b, k.as_str(), value)?;
                    }
                }
                (Value::Map(a), Value::Map(b)) => {
                    for (k, v) in self.heap.map(a)?.iter() {
                        let value = copy(heap, &mut pending, v)?;
                        heap.map_insert(b, k.as_str(), value)?;
                    }
                }
                (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => {
                    for v in self.heap.list(a)? {
                        let value = copy(heap, &mut pending, v)?;
                        heap.push(b, value)?;
                    }
                }
                _ => unreachable!(),
            }
        }
        Ok(Value::Object(root))
    }
}
