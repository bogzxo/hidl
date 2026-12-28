//! The ranges of what is declared, `current: int in 0 to max`, while the program runs.
//!
//! What is only in a function is looked at where it gets its value. What stays, a field or a variable of a file, may be wrong
//! for a moment, as in `x += 5; x = clamp(x, 0, 10);`. So a write only compares, and what lies outside then is noted with its
//! line. Once the function ends or waits, the function of the type looks at what was noted, and at nothing else. Code without a
//! range does nothing more than before.
mod ranges;
mod writes;

use super::*;
use crate::limits::{self, Amount, Part as Said};
use std::rc::Rc;

/// The code for what stays, a variable or a result that is outside of its range.
pub(super) const OUTSIDE: &str = "V011";
/// The code for a value that a function was given. The runtime shows the line that called it.
pub(super) const GIVEN: &str = "V012";

/// What a write to something can compare with. It is the end of a range.
#[derive(Clone, Debug, PartialEq)]
enum End {
    Open,
    Known(Amount),
    /// Another field of the same thing.
    Field(String),
    /// A variable of a file.
    Variable(Slot),
    /// Only the function of the type works it out.
    Worked,
}

struct Rule {
    name: String,
    /// The declaration.
    node: NodeId,
    /// The range and its file, which is another one for the range of a type alias.
    limits: (usize, NodeId),
    ends: [End; 2],
    takes_last: bool,
    /// The other fields that the ends name, in whatever way.
    names: Vec<String>,
    /// The variables that they name.
    variables: Vec<Slot>,
}

/// An `invariant` of a type.
struct Invariant {
    node: NodeId,
    /// The fields that it names.
    names: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Of {
    Class(u32),
    Struct(u32),
    Component(u32),
    Variable(Slot),
    /// A type alias with a range. Its function gets a value, what the sentence calls it, and what it begins with or null.
    Alias,
}

struct Ruled {
    of: Of,
    /// Looks at all the rules. It gives the sentence for the first value that is wrong, and null if none is.
    function: FnId,
    rules: Vec<Rule>,
    invariants: Vec<Invariant>,
    /// Whether all ranges come with type aliases, so that no code of the script belongs to the function.
    is_bare: bool,
    /// Whether the function can always look, also at an object that isn't through with a change. One that reads an item of a
    /// list could fail in the middle of it.
    is_plain: bool,
}

/// The rules of a program.
#[derive(Default)]
pub(super) struct Rules {
    all: Rc<Vec<Ruled>>,
    /// The fields of classes and components that a write has to look at.
    names: BTreeSet<String>,
    variables: BTreeSet<Slot>,
    /// Finds out what an object is and calls the function for that.
    look: Option<FnId>,
    /// What [`Context::direct`] found for a class.
    direct: BTreeMap<u32, Option<usize>>,
    /// By their number among the rules, the functions that only say whether an object fits, see [`Context::fits`].
    fits: BTreeMap<usize, FnId>,
    /// Where the lines of a file end, by its number, once a write needs one.
    lines: BTreeMap<usize, Vec<usize>>,
}

/// What a function notes for the time when it ends.
#[derive(Default)]
pub(super) struct Checks {
    /// By how the script spells it, what was written to.
    notes: BTreeMap<String, Note>,
    /// By their number among the rules, the line for a variable of a file.
    variables: BTreeMap<usize, Var>,
    /// How the object is spelled that is written to just now.
    path: Option<String>,
    /// The writes, each with the object as it is spelled, behind which it isn't certain that one more to the same follows.
    last: BTreeSet<(NodeId, String)>,
    /// What is written to just now, the left side of an assignment or the list that a call changes.
    writes: Option<NodeId>,
    /// The range of what the function gives.
    result: Option<(usize, NodeId)>,
    /// The functions with rules that this one replaces, the first one first, and then itself, if they ensure something.
    pub(super) ensures: Vec<(usize, NodeId)>,
    /// Whether the rules of a function in another place are read now.
    pub(super) is_elsewhere: bool,
    /// What each `old(…)` gave before the function ran.
    pub(super) before: BTreeMap<(usize, NodeId), Var>,
    /// For each `try` around what is lowered now, what was noted before it.
    pub(super) outside: Vec<Vec<Noted>>,
    /// Whether the function only makes a struct of something else. A mistake is then where that was wanted.
    pub(super) is_for_caller: bool,
}

#[derive(Clone, Copy)]
struct Note {
    object: Var,
    /// The line of the write. It is 0 as long as nothing is wrong.
    line: Var,
    /// Whether every write is noted, as only the function of the type works out what fits, and not just one that is outside.
    is_usual: bool,
}

/// A note as it is at one place. Without an object it is for the variable with this number among the rules.
#[derive(Clone, Copy)]
pub(super) struct Noted {
    object: Option<(Var, Value)>,
    /// Whether it is the object of the function itself.
    is_this: bool,
    variable: usize,
    line: (Var, Value),
    is_usual: bool,
}

/// A range, for the sentence about it.
struct What<'n> {
    file: usize,
    /// The declaration.
    node: NodeId,
    /// The range and its file.
    limits: (usize, NodeId),
    /// What the sentence begins with, `'current'`.
    name: &'n str,
    /// The same and what it begins with, where only the running program knows, for a type alias.
    asked: Option<[Value; 2]>,
}

fn quoted(name: &str) -> String {
    format!("'{name}'")
}

impl Context<'_, '_> {
    /// Whether a new struct is looked at once it has all of its fields. Ranges of numbers that are known are compared as the
    /// fields get their values.
    pub(super) fn is_checked_whole(&self, record: u32) -> bool {
        let is_it = |of: Of| matches!(of, Of::Struct(own) | Of::Component(own) if own == record);
        self.rules.all.iter().find(|ruled| is_it(ruled.of)).is_some_and(|ruled| {
            let is_known = |field: &crate::shapes::Field| field.limits.is_none() || field.range.is_some();
            !ruled.invariants.is_empty() || !self.shapes.shapes[record as usize].fields.iter().all(is_known)
        })
    }

    /// Finds the ranges of what stays.
    pub(super) fn find_rules(&mut self) {
        let files = &self.res.files;
        let mut all = vec![];
        for (index, file) in files.iter().enumerate() {
            let ast = &file.ast;
            for id in ast.top() {
                let mut declared = limits::declared(ast, id);
                declared.retain(|&member| self.res.limits((index, member)).is_some());
                let node = &ast.nodes[id];
                let has_invariant = matches!(node.kind, N::Class | N::Shape) && ast.rules(id, "invariant").next().is_some();
                if declared.is_empty() && !has_invariant {
                    continue;
                }
                let of = match node.kind {
                    N::Class => self.class_ids.get(&(index, id)).map(|&class| Of::Class(class)),
                    N::Shape => {
                        let is_it = |shape: &crate::shapes::Shape| shape.site.file == index && Some(shape.site.span) == node.name;
                        let record = self.shapes.shapes.iter().position(is_it);
                        record.map(|record| match self.shapes.shapes[record].is_component {
                            true => Of::Component(record as u32),
                            false => Of::Struct(record as u32),
                        })
                    }
                    N::Alias => Some(Of::Alias),
                    _ => self.slots.get(&(index, id)).map(|&slot| Of::Variable(slot)),
                };
                let Some(of) = of else { continue };
                let name = format!("<rules of {}>", node.name.and_then(|name| name.text(file.source)).unwrap_or_default());
                let own = limits::rules(ast, id).first().map(|&first| self.owners.get(&(index, first)).copied());
                let is_bare = own.is_none();
                let function = match own {
                    Some(Some(function)) => {
                        // It looks at the ranges of all members, and not only at the one that it is written for.
                        self.module.functions[function].span = node.span;
                        self.module.functions[function].name = name;
                        function
                    }
                    Some(None) => continue,
                    None => {
                        let mut f = Function::new(name, Source(index as u32), node.span);
                        f.result = Type::Dynamic;
                        let function = self.module.functions.push(f);
                        self.known.insert(function);
                        function
                    }
                };
                let given = match of {
                    Of::Class(class) => Some(Type::Class(class)),
                    Of::Struct(record) => Some(Type::Record(record)),
                    // The one in the game is no struct any more.
                    Of::Component(_) => Some(Type::Dynamic),
                    Of::Variable(_) => None,
                    Of::Alias => {
                        self.module.functions[function].params.extend([Type::Dynamic; 3]);
                        None
                    }
                };
                if let Some(ty) = given {
                    let f = &mut self.module.functions[function];
                    f.params.push(ty);
                    let cell = self.module.cells.push(Storage { owner: function, ty, mutable: false });
                    self.extension_receivers.insert(function, cell);
                }
                let rules = declared.into_iter().filter_map(|node| self.rule((index, node), self.res.limits((index, node))?, of));
                let rules: Vec<_> = rules.collect();
                let invariants = ast.rules(id, "invariant").filter(|_| has_invariant);
                let invariants: Vec<_> = invariants.map(|(node, _)| Invariant { node, names: self.fields_named((index, node), of) }).collect();
                let limits = rules.iter().map(|rule: &Rule| rule.limits);
                let mut looks = limits.chain(invariants.iter().map(|rule: &Invariant| (index, rule.node)));
                let is_plain = looks.all(|place| self.is_plain(place, of, 0));
                all.push(Ruled { of, function, rules, invariants, is_bare, is_plain });
            }
        }
        // A published game looks at none of its writes, so it has nothing to watch.
        let watched = if self.is_published() { &[][..] } else { &all[..] };
        for ruled in watched {
            if !matches!(ruled.of, Of::Struct(_)) {
                self.rules.names.extend(ruled.invariants.iter().flat_map(|rule| rule.names.iter().cloned()));
            }
            for rule in &ruled.rules {
                match ruled.of {
                    Of::Struct(_) | Of::Alias => {}
                    Of::Variable(slot) => {
                        self.rules.variables.insert(slot);
                        self.rules.variables.extend(&rule.variables);
                    }
                    _ => {
                        self.rules.names.insert(rule.name.clone());
                        self.rules.names.extend(rule.names.iter().cloned());
                    }
                }
            }
        }
        self.rules.all = Rc::new(all);
    }

    /// Whether the rules are left out, apart from those for data from outside.
    pub(super) fn is_published(&self) -> bool {
        self.world.is_some_and(|world| world.is_published)
    }

    fn rule(&self, declared: (usize, NodeId), limits: (usize, NodeId), of: Of) -> Option<Rule> {
        let (file, node) = (&self.res.files[declared.0], declared.1);
        let name = file.ast.nodes[node].name?.text(file.source)?.to_owned();
        let is_own = file.ast.limits(node).is_some();
        let has = |name: &str| is_own && self.has_field(of, name);
        let (index, id) = limits;
        let file = &self.res.files[index];
        let names = if is_own { self.fields_named(limits, of) } else { vec![] };
        let mut variables = vec![];
        let mut todo = file.ast.nodes[id].children.to_vec();
        while let Some(id) = todo.pop() {
            todo.extend(file.ast.nodes[id].children.iter().copied());
            variables.extend(self.refs.get(&(index, id)).copied().filter(|&slot| self.is_variable(slot)));
        }
        let (first, last) = file.ast.ends(id);
        let ends = [first, last].map(|end| end.map_or(End::Open, |end| self.end((index, end), &has)));
        let takes_last = file.ast.takes_last(id);
        Some(Rule { name, node, limits, ends, takes_last, names, variables })
    }

    fn has_field(&self, of: Of, name: &str) -> bool {
        match of {
            Of::Class(class) => self.class_field_slot(class, name).is_some(),
            Of::Struct(record) | Of::Component(record) => self.shapes.shapes[record as usize].field(name).is_some(),
            Of::Variable(_) | Of::Alias => false,
        }
    }

    /// The fields of a type that a range or an `invariant` of it names. If it calls a function of the type, those are all, as
    /// nobody knows which of them that one reads.
    fn fields_named(&self, (index, rule): (usize, NodeId), of: Of) -> Vec<String> {
        let names = limits::names_in(&self.res.files[index], rule);
        let is_function = |name: &str| match of {
            Of::Class(class) => self.has_function(class, name).is_some(),
            Of::Struct(record) | Of::Component(record) => self.struct_function(record, name).is_some(),
            Of::Variable(_) | Of::Alias => false,
        };
        if names.iter().any(|name| is_function(name)) {
            return match of {
                Of::Class(class) => self.module.classes[class as usize].fields.iter().map(|(name, _)| name.clone()).collect(),
                Of::Struct(record) | Of::Component(record) => self.shapes.shapes[record as usize].fields.iter().map(|field| field.name.clone()).collect(),
                Of::Variable(_) | Of::Alias => vec![],
            };
        }
        names.into_iter().filter(|name| self.has_field(of, name)).map(str::to_owned).collect()
    }

    /// Whether what stands there only reads fields, calculates and compares, so that nothing in it can fail. The functions of a
    /// class that it calls are looked at too.
    fn is_plain(&self, (index, id): (usize, NodeId), of: Of, depth: usize) -> bool {
        let file = &self.res.files[index];
        let ast = &file.ast;
        let node = &ast.nodes[id];
        let operator = node.operator.and_then(|word| word.text(file.source));
        let is_plain = |id: NodeId| self.is_plain((index, id), of, depth);
        // A function of the class, or a value of it that is worked out.
        let is_fine = |name: &str| {
            let Of::Class(class) = of else { return !matches!(of, Of::Struct(_) | Of::Component(_)) || self.has_field(of, name) };
            let mut found = self.module.line(class).filter_map(|class| self.class_place(class)).flat_map(|(file, node)| {
                let ast = &self.res.files[file].ast;
                let members = ast.nodes[node].children.iter().copied();
                members.filter(move |&member| ast.nodes[member].kind == N::Function && crate::bases::text(ast, ast.nodes[member].name) == name).map(move |member| (file, member))
            });
            found.all(|(file, function)| {
                let ast = &self.res.files[file].ast;
                let last = ast.nodes[function].children.last();
                depth < 4 && last.is_some_and(|&body| ast.nodes[body].kind != N::Block && self.is_plain((file, body), of, depth + 1))
            })
        };
        match node.kind {
            N::Literal => true,
            N::Name => is_fine(node.span.text(file.source).unwrap_or_default()),
            N::Member => is_fine(crate::bases::text(ast, node.name)) && is_plain(node.children[0]),
            // Nothing can be divided by 0.
            N::Binary if matches!(operator, Some("/" | "%")) => {
                let by = &ast.nodes[node.children[1]];
                let is_other = by.kind == N::Literal && by.span.text(file.source).is_some_and(|by| by.contains(|c: char| matches!(c, '1'..='9')));
                is_other && is_plain(node.children[0])
            }
            N::Call => {
                let callee = &ast.nodes[node.children[0]];
                let is_known = callee.kind == N::Name && matches!(callee.span.text(file.source), Some("min" | "max" | "abs"));
                let is_method = matches!(callee.kind, N::Name | N::Member) && matches!(of, Of::Class(class) if self.has_function(class, crate::bases::text(ast, callee.name.or(Some(callee.span)))).is_some());
                (is_known || is_method) && node.children.iter().all(|&child| is_plain(child))
            }
            N::Limits | N::Rule | N::Group | N::Unary | N::Binary | N::CompareChain | N::Conditional | N::Argument => node.children.iter().all(|&child| is_plain(child)),
            _ => false,
        }
    }

    /// The rules of everything that is known to be `ty`, if those are the same for all of it. They are found without asking the
    /// object which class it has.
    fn direct(&mut self, ty: Type) -> Option<usize> {
        let Type::Class(class) = ty else { return None };
        if let Some(&found) = self.rules.direct.get(&class) {
            return found;
        }
        let mut others = 0..self.module.classes.len() as u32;
        let found = self.nearest(class).filter(|&at| others.all(|other| !self.module.is_a(other, class) || self.nearest(other) == Some(at)));
        self.rules.direct.insert(class, found);
        found
    }

    /// Whether an object with these rules can be looked at in the middle of a change, see [`Ruled::is_plain`].
    fn is_always_fine_to_ask(&self, at: usize) -> bool {
        let Of::Class(class) = self.rules.all[at].of else { return false };
        let mut line = self.module.line(class).filter_map(|class| self.rules.all.iter().find(|ruled| ruled.of == Of::Class(class)));
        line.all(|ruled| ruled.is_plain)
    }

    /// The function that says whether an object of a class fits its rules. It has no sentence for one that doesn't, so there is
    /// machine code for it, and for what calls it.
    fn fits(&mut self, at: usize) -> Result<FnId> {
        if let Some(&fits) = self.rules.fits.get(&at) {
            return Ok(fits);
        }
        let ruled = &self.rules.all[at];
        let Of::Class(class) = ruled.of else { return Err("rules of no class") };
        let says = &self.module.functions[ruled.function];
        let mut f = Function::new(format!("<{} fits>", self.module.classes[class as usize].name), says.source, says.span);
        f.params.push(Type::Class(class));
        f.result = Type::Bool;
        let fits = self.module.functions.push(f);
        self.known.insert(fits);
        self.rules.fits.insert(at, fits);
        Ok(fits)
    }

    /// Writes the functions of [`Self::fits`] that somebody needs.
    fn compile_fits(&mut self) -> Result<()> {
        let all = Rc::clone(&self.rules.all);
        // One can ask for that of the class it builds on.
        while let Some((&at, &id)) = self.rules.fits.iter().find(|(_, id)| self.module.functions[**id].blocks.is_empty()) {
            let is_plain = self.is_always_fine_to_ask(at);
            let f = self.module.functions[id].clone();
            let (index, s) = (f.source.0 as usize, f.span);
            let builder = Builder::new(f)?;
            let object = builder.function().blocks[Block(0)].params[0];
            let mut body = Body::bare(self, index, id, builder, Some(Type::Bool));
            body.receiver_cell = Some(object);
            // A parameter of the class is a field of the object here as well.
            body.checks.is_elsewhere = true;
            let fits = match is_plain {
                true => body.fits_all(&all[at], object, s)?,
                false => body.has_no_sentence(&all[at], object, s)?,
            };
            body.ret(Some(fits), s)?;
            self.module.functions[id] = body.builder.finish()?;
        }
        Ok(())
    }

    /// The range at a place, if both ends are known before the program runs.
    pub(super) fn known_range(&self, (file, limits): (usize, NodeId)) -> Option<limits::Range> {
        let target = |place| self.refs.get(&place).copied();
        limits::known_by(&self.res.files[file].ast, limits, |end| limits::known_amount(self.res, (file, end), &target))
    }

    /// Whether this is a variable of a file, or one that belongs to a class itself.
    fn is_variable(&self, slot: Slot) -> bool {
        let binding = self.res.binding(slot);
        let ast = &self.res.files[binding.site.file].ast;
        matches!(ast.nodes[binding.node].kind, N::Let | N::Var | N::Const) && ast.is_top(binding.node)
    }

    fn end(&self, (index, id): (usize, NodeId), has: &impl Fn(&str) -> bool) -> End {
        let file = &self.res.files[index];
        let node = &file.ast.nodes[id];
        if let Some(amount) = limits::known_amount(self.res, (index, id), &|place| self.refs.get(&place).copied()) {
            return End::Known(amount);
        }
        let name = node.name.or(Some(node.span)).and_then(|name| name.text(file.source)).unwrap_or_default();
        let is_field = || has(name).then(|| End::Field(name.to_owned())).unwrap_or(End::Worked);
        match node.kind {
            N::Group => self.end((index, node.children[0]), has),
            N::Member if file.ast.nodes[node.children[0]].span.text(file.source) == Some("this") => is_field(),
            N::Name => match self.refs.get(&(index, id)) {
                Some(&slot) if self.is_variable(slot) => End::Variable(slot),
                Some(_) => is_field(),
                None => End::Worked,
            },
            _ => End::Worked,
        }
    }

    /// Whether a rule reads this parameter of a behaviour, which its objects keep like a field.
    pub(super) fn is_kept_parameter(&self, reader: FnId, slot: Slot) -> bool {
        let is = |frame: usize, kind: N| {
            // What the compiler adds by itself has no frame.
            let frame = self.res.frames.get(frame);
            frame.is_some_and(|frame| self.res.files[frame.file].ast.nodes[frame.owner].kind == kind)
        };
        let is_rule = is(reader.0 as usize, N::Limits) || is(reader.0 as usize, N::Rule);
        is_rule && is(slot.frame, N::Class)
    }

    /// Writes the functions that look at the rules.
    pub(super) fn compile_rules(&mut self) -> Result<()> {
        let all = Rc::clone(&self.rules.all);
        for ruled in all.iter() {
            match ruled.is_bare {
                true => self.compile_bare(ruled)?,
                false => self.compile_one(ruled.function)?,
            }
        }
        Ok(())
    }

    fn compile_bare(&mut self, ruled: &Ruled) -> Result<()> {
        let f = self.module.functions[ruled.function].clone();
        let (index, s) = (f.source.0 as usize, f.span);
        let builder = Builder::new(f)?;
        let object = builder.function().blocks[Block(0)].params.last().copied();
        let mut body = Body::bare(self, index, ruled.function, builder, Some(Type::Dynamic));
        body.receiver_cell = object;
        let said = body.rules_body()?;
        body.ret(said, s)?;
        self.module.functions[ruled.function] = body.builder.finish()?;
        Ok(())
    }

    /// The function that finds out whose rules an object has.
    fn looks(&mut self) -> FnId {
        if let Some(look) = self.rules.look {
            return look;
        }
        let file = &self.res.files[0];
        let mut f = Function::new("<whose rules>".to_owned(), Source(0), file.ast.nodes[file.ast.root].span);
        f.params.push(Type::Dynamic);
        f.result = Type::Dynamic;
        let look = self.module.functions.push(f);
        self.known.insert(look);
        *self.rules.look.insert(look)
    }

    /// Writes [`Self::looks`], if somebody needs it.
    pub(super) fn compile_look(&mut self) -> Result<()> {
        self.compile_fits()?;
        let Some(id) = self.rules.look else { return Ok(()) };
        let f = self.module.functions[id].clone();
        let (index, s) = (f.source.0 as usize, f.span);
        let all = Rc::clone(&self.rules.all);
        let classes = self.module.classes.len() as u32;
        let builder = Builder::new(f)?;
        let object = builder.function().blocks[Block(0)].params[0];
        let mut body = Body::bare(self, index, id, builder, Some(Type::Dynamic));
        let kind = body.emit(Op::MadeAs, &[object], Type::Int, s)?;
        let mut kinds = vec![];
        for class in 0..classes {
            let of = body.cx.nearest(class).map(|at| (i64::from(class), at));
            kinds.extend(of);
        }
        for (at, ruled) in all.iter().enumerate() {
            if let Of::Component(record) = ruled.of {
                kinds.push((COMPONENT_KIND + i64::from(record), at));
            }
        }
        for (own, at) in kinds {
            let [is_it, next] = std::array::from_fn(|_| body.builder.block());
            let own = body.emit(Op::Int(own), &[], Type::Int, s)?;
            let test = body.binary("==", kind, own, s)?;
            body.branch(test, is_it, next, s)?;
            body.enter(is_it)?;
            let text = body.ask(&all[at], Some(object), s)?;
            body.ret(Some(text), s)?;
            body.enter(next)?;
        }
        let nothing = body.emit(Op::Null, &[], Type::Null, s)?;
        body.ret(Some(nothing), s)?;
        self.module.functions[id] = body.builder.finish()?;
        Ok(())
    }

    /// The rules that hold for the objects of a class. Those of one that it builds on are part of them.
    fn nearest(&self, class: u32) -> Option<usize> {
        self.module.line(class).find_map(|class| self.rules.all.iter().position(|ruled| ruled.of == Of::Class(class)))
    }
}

impl Body<'_, '_, '_> {
    /// Calls the function of a type or a variable that looks at its rules.
    fn ask(&mut self, ruled: &Ruled, object: Option<Value>, s: Span) -> Result<Value> {
        let mut args = Args::new();
        args.push(self.emit(Op::Function(ruled.function), &[], Type::Func(ruled.function), s)?);
        if let Some(object) = object {
            args.push(match ruled.of {
                Of::Class(class) => self.coerce(object, Type::Class(class), s)?,
                Of::Component(_) => self.coerce(object, Type::Dynamic, s)?,
                _ => object,
            });
        }
        self.emit(Op::Call, &args, Type::Dynamic, s)
    }

    /// Whether the function that looks at the rules has nothing to say about this object.
    fn has_no_sentence(&mut self, ruled: &Ruled, object: Value, s: Span) -> Result<Value> {
        let said = self.ask(ruled, Some(object), s)?;
        self.emit(Op::IsNull, &[said], Type::Bool, s)
    }

    /// Calls the function that only says whether an object fits, see [`Context::fits`].
    fn asks_if_it_fits(&mut self, at: usize, object: Value, s: Span) -> Result<Value> {
        let id = self.cx.fits(at)?;
        // It may be one of a class below.
        let object = self.coerce(object, self.cx.module.functions[id].params[0], s)?;
        let fits = self.emit(Op::Function(id), &[], Type::Func(id), s)?;
        self.emit(Op::Call, &[fits, object], Type::Bool, s)
    }

    /// Compares an object with all its rules, which are plain. The function with the sentences decides about a number that may
    /// miss an end by next to nothing, and about a range that may have nothing in it.
    fn fits_all(&mut self, ruled: &Ruled, this: Value, s: Span) -> Result<Value> {
        let (mut miss, mut unsure) = (None, None);
        if let Of::Class(class) = ruled.of
            && let Some(below) = self.cx.module.base_of(class).and_then(|base| self.cx.nearest(base))
        {
            let is_fine = self.asks_if_it_fits(below, this, s)?;
            let miss = *miss.get_or_insert_with(|| self.builder.block());
            self.goes_on_if(is_fine, miss, s)?;
        }
        for rule in &ruled.rules {
            let value = self.field_of(this, &rule.name, s)?;
            let ends = self.ends(rule.node, rule.limits, s)?;
            let fits = self.builder.block();
            self.compare(value, ends, rule.takes_last, fits, s)?;
            let may_be_empty = !rule.ends.contains(&End::Open) && self.cx.known_range(rule.limits).is_none();
            let other = if may_be_empty || self.is_real(value)? { &mut unsure } else { &mut miss };
            let other = *other.get_or_insert_with(|| self.builder.block());
            self.jump(other, &[], s)?;
            self.enter(fits)?;
        }
        for rule in &ruled.invariants {
            let rule = self.file.ast.rule(rule.node).ok_or("missing rule")?;
            let kept = self.builder.block();
            if let Some(guard) = rule.guard {
                let counts = self.expr(guard, Some(Type::Bool))?;
                let counts = self.coerce(counts, Type::Bool, s)?;
                self.goes_on_if(counts, kept, s)?;
            }
            let is_so = self.expr(rule.condition, Some(Type::Bool))?;
            let is_so = self.coerce(is_so, Type::Bool, s)?;
            let miss = *miss.get_or_insert_with(|| self.builder.block());
            self.branch(is_so, kept, miss, s)?;
            self.enter(kept)?;
        }
        let mut fits = self.emit(Op::Bool(true), &[], Type::Bool, s)?;
        if let Some(miss) = miss {
            self.ret(Some(fits), s)?;
            self.enter(miss)?;
            fits = self.emit(Op::Bool(false), &[], Type::Bool, s)?;
        }
        let Some(unsure) = unsure else { return Ok(fits) };
        self.ret(Some(fits), s)?;
        self.enter(unsure)?;
        self.rare(s)?;
        self.has_no_sentence(ruled, this, s)
    }

    /// Goes on here if `is_so`, and in `other` if not.
    fn goes_on_if(&mut self, is_so: Value, other: Block, s: Span) -> Result<()> {
        let next = self.builder.block();
        self.branch(is_so, next, other, s)?;
        self.enter(next)
    }

    /// Fails with what [`Self::ask`] gave, if that is a sentence. `line` says where the mistake is if it isn't here.
    fn insist(&mut self, said: Value, line: Option<Value>, s: Span) -> Result<()> {
        let [bad, good] = std::array::from_fn(|_| self.builder.block());
        let is_fine = self.emit(Op::IsNull, &[said], Type::Bool, s)?;
        self.branch(is_fine, good, bad, s)?;
        self.enter(bad)?;
        self.rare(s)?;
        self.broken(OUTSIDE, said, line, s)?;
        self.enter(good)
    }

    /// Fails if an object of a class doesn't fit its rules. `line` says where the mistake is if it isn't here.
    fn insist_that_it_fits(&mut self, at: usize, object: Value, line: Option<Value>, s: Span) -> Result<()> {
        let all = Rc::clone(&self.cx.rules.all);
        let is_fine = self.asks_if_it_fits(at, object, s)?;
        let [fine, wrong] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_fine, fine, wrong, s)?;
        self.enter(wrong)?;
        self.rare(s)?;
        let said = self.ask(&all[at], Some(object), s)?;
        self.insist(said, line, s)?;
        self.jump(fine, &[], s)?;
        self.enter(fine)
    }

    /// Says that what follows happens next to never, see [`Op::Rare`].
    pub(super) fn rare(&mut self, s: Span) -> Result<()> {
        self.emit(Op::Rare, &[], Type::Unit, s).map(drop)
    }

    /// Ends the block with a fault that has this code. Without a line it is where it is thrown.
    pub(super) fn broken(&mut self, code: &str, text: Value, line: Option<Value>, s: Span) -> Result<()> {
        let error = self.emit(Op::Object, &[], Type::Dynamic, s)?;
        let file = line.map_or(String::new(), |_| self.file.path.to_owned());
        let code = self.emit(Op::Str(code.into()), &[], Type::Str, s)?;
        let file = self.emit(Op::Str(file), &[], Type::Str, s)?;
        let line = match line {
            Some(line) => line,
            // A line without a file says that it is where the function was called.
            None => self.emit(Op::Int(self.checks.is_for_caller.into()), &[], Type::Int, s)?,
        };
        for (name, value) in [("code", code), ("message", text), ("file", file), ("line", line)] {
            self.put_case_field(error, name.into(), value, s)?;
        }
        self.throw(error, s)
    }

    /// Looks at an object of a type that has rules as soon as a script has made it.
    pub(super) fn made(&mut self, object: Value, s: Span) -> Result<()> {
        if self.cx.is_published() { Ok(()) } else { self.check_rules(object, s) }
    }

    /// Looks at an object that is new, if its type has rules.
    pub(super) fn check_rules(&mut self, object: Value, s: Span) -> Result<()> {
        let all = Rc::clone(&self.cx.rules.all);
        let of = self.builder.ty(object)?;
        let is_it = |ruled: &&Ruled| match (ruled.of, of) {
            (Of::Class(own), Type::Class(class)) => own == class,
            (Of::Struct(own) | Of::Component(own), Type::Record(record)) => own == record,
            _ => false,
        };
        let Some(at) = all.iter().position(|ruled| is_it(&ruled)) else { return Ok(()) };
        let ruled = &all[at];
        if let Type::Class(_) = of {
            return self.insist_that_it_fits(at, object, None, s);
        }
        if let Type::Record(record) = of
            && !self.cx.is_checked_whole(record)
        {
            return Ok(());
        }
        let said = self.ask(ruled, Some(object), s)?;
        self.insist(said, None, s)
    }

    /// Looks at a variable of the file right after it is declared.
    pub(super) fn declared_variable(&mut self, slot: Slot, s: Span) -> Result<()> {
        let all = Rc::clone(&self.cx.rules.all);
        let is_it = |ruled: &&Ruled| ruled.of == Of::Variable(slot) && !self.cx.is_published();
        let Some(ruled) = all.iter().find(is_it) else { return Ok(()) };
        let said = self.ask(ruled, None, s)?;
        self.insist(said, None, s)
    }

    /// What the function of a type or a variable with rules does.
    pub(super) fn rules_body(&mut self) -> Result<Option<Value>> {
        let all = Rc::clone(&self.cx.rules.all);
        let ruled = all.iter().find(|ruled| ruled.function == self.id).ok_or("missing rules")?;
        let s = self.builder.function().span;
        if let Of::Class(class) = ruled.of
            && let Some(below) = self.cx.module.base_of(class).and_then(|base| self.cx.nearest(base))
        {
            let this = self.this_value(s)?;
            let said = self.ask(&all[below], Some(this), s)?;
            let [bad, good] = std::array::from_fn(|_| self.builder.block());
            let is_fine = self.emit(Op::IsNull, &[said], Type::Bool, s)?;
            self.branch(is_fine, good, bad, s)?;
            self.enter(bad)?;
            self.rare(s)?;
            self.ret(Some(said), s)?;
            self.enter(good)?;
        }
        if let Of::Component(record) = ruled.of
            && (ruled.rules.iter().any(|rule| self.is_own(rule.node) && self.calls_own(rule.limits.1, record))
                || ruled.invariants.iter().any(|rule| self.calls_own(rule.node, record)))
        {
            let this = self.this_value(s)?;
            self.receiver_cell = Some(self.copied(this, record, s)?);
        }
        let asked = self.builder.function().blocks[Block(0)].params.clone();
        for rule in &ruled.rules {
            let node = &self.file.ast.nodes[rule.node];
            let span = if self.is_own(rule.node) { self.file.ast.nodes[rule.limits.1].span } else { node.name.unwrap_or(node.span) };
            let value = match ruled.of {
                Of::Alias => asked[0],
                Of::Struct(record) if self.is_known_already(record, &rule.name) => continue,
                Of::Variable(slot) => self.read(slot, span)?,
                _ => {
                    let this = self.this_value(span)?;
                    self.field_of(this, &rule.name, span)?
                }
            };
            let name = if ruled.of == Of::Alias { String::new() } else { quoted(&rule.name) };
            let asked = (ruled.of == Of::Alias).then(|| [asked[1], asked[2]]);
            let what = What { file: self.index, node: rule.node, limits: rule.limits, name: &name, asked };
            let (fits, said) = self.outside(&what, value, span)?;
            self.ret(Some(said), span)?;
            self.enter(fits)?;
        }
        for rule in &ruled.invariants {
            let begins = format!("{} has the invariant", self.name_around(rule.node));
            self.rule(rule.node, &begins, None)?;
        }
        self.emit(Op::Null, &[], Type::Null, s).map(Some)
    }

    /// The name of the type that a rule stands in.
    fn name_around(&self, rule: NodeId) -> &str {
        let ast = &self.file.ast;
        let owner = ast.nodes.iter().find(|owner| matches!(owner.kind, N::Class | N::Shape) && owner.children.contains(&rule));
        owner.and_then(|owner| owner.name?.text(self.file.source)).unwrap_or_default()
    }

    /// A parameter of the class around, in one of its rules. The objects of a behaviour keep it like a field. Those of any other
    /// class don't, and the check has said so.
    pub(super) fn parameter_of_class(&mut self, slot: Slot, s: Span) -> Result<Value> {
        let binding = self.cx.res.binding(slot);
        let file = &self.cx.res.files[binding.site.file];
        let name = file.ast.nodes[binding.node].name.and_then(|name| name.text(file.source)).ok_or("missing parameter")?;
        let this = self.this_value(s)?;
        self.field_of(this, name, s)
    }

    fn is_known_already(&self, record: u32, name: &str) -> bool {
        self.cx.shapes.shapes[record as usize].field(name).is_some_and(|field| field.range.is_some())
    }

    /// Whether the range of a declaration stands behind its type, and doesn't come with an alias.
    fn is_own(&self, node: NodeId) -> bool {
        self.file.ast.limits(node).is_some()
    }

    /// Whether an end calls a function of the component, which only a struct has.
    fn calls_own(&self, limits: NodeId, record: u32) -> bool {
        limits::names_in(self.file, limits).iter().any(|name| self.cx.struct_function(record, name).is_some())
    }

    /// The component in the game as a struct with the same values, whatever its rules say about them.
    fn copied(&mut self, object: Value, record: u32, s: Span) -> Result<Value> {
        let mut args = Args::new();
        let shape = &self.cx.shapes.shapes[record as usize];
        for field in &shape.fields {
            args.push(self.emit(Op::Str(field.name.clone()), &[], Type::Str, s)?);
            args.push(self.emit(Op::Member(field.name.clone()), &[object], Type::Dynamic, s)?);
        }
        self.emit(Op::Record(record), &args, Type::Record(record), s)
    }

    /// A field of an object, with its type if that is known.
    fn field_of(&mut self, object: Value, name: &str, s: Span) -> Result<Value> {
        match self.builder.ty(object)? {
            Type::Record(record) => self.struct_member(object, record, name, s),
            Type::Class(class_id) if let Some((slot, ty)) = self.cx.class_field_slot(class_id, name) => {
                self.emit(Op::LoadSlot { class_id, slot }, &[object], ty, s)
            }
            _ => {
                let object = self.coerce(object, Type::Dynamic, s)?;
                self.emit(Op::Member(name.into()), &[object], Type::Dynamic, s)
            }
        }
    }
}
