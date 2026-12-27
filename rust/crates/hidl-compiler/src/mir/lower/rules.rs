//! The ranges of what is declared, `current: int in 0 to max`, while the program runs.
//!
//! What is only in a function is looked at where it gets its value. What stays, a field or a variable of a file, may be wrong
//! for a moment, as in `x += 5; x = clamp(x, 0, 10);`. So a write only compares, and what lies outside then is noted with its
//! line. Once the function ends or waits, the function of the type looks at what was noted, and at nothing else. Code without a
//! range does nothing more than before.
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

/// The functions of a list or a map that change how long it is.
const CHANGES: [&str; 5] = ["push", "insert", "remove", "pop", "clear"];

fn quoted(name: &str) -> String {
    format!("'{name}'")
}

impl Context<'_, '_> {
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
                let own = limits::rules(ast, id).first().map(|&first| self.owners.get(&(index, first)).copied());
                let is_bare = own.is_none();
                let function = match own {
                    Some(Some(function)) => {
                        // It looks at the ranges of all members, and not only at the one that it is written for.
                        self.module.functions[function].span = node.span;
                        function
                    }
                    Some(None) => continue,
                    None => {
                        let mut f = Function::new("<rules>".to_owned(), Source(index as u32), node.span);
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
        let mut f = Function::new("<rules>".to_owned(), says.source, says.span);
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
        let mut f = Function::new("<rules>".to_owned(), Source(0), file.ast.nodes[file.ast.root].span);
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
            && ruled.invariants.is_empty()
            && self.cx.shapes.shapes[record as usize].fields.iter().all(|field| field.limits.is_none() || field.range.is_some())
        {
            // Those were compared as the fields got their values.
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

    /// The number that a declaration takes, if its type is written there.
    fn number_of(&mut self, node: NodeId) -> Result<Option<Type>> {
        let (shapes, items) = (self.cx.shapes, &self.cx.items);
        let ty = annotation(&mut self.cx.module, shapes, items, self.index, self.file, node)?;
        let is_number = |ty: &Type| ty.number() || matches!(ty, Type::Measure(_));
        Ok(ty.filter(is_number).or_else(|| present(self.file, node)).filter(is_number))
    }

    /// Works out the ends of a range of this file and compares a value with them, see [`Self::misses`].
    fn outside(&mut self, what: &What<'_>, value: Value, s: Span) -> Result<(Block, Value)> {
        let of = self.builder.ty(value)?;
        let ty = match self.number_of(what.node)? {
            Some(ty) => Some(ty),
            None => Some(of).filter(|ty| ty.number() || matches!(ty, Type::Measure(_))),
        };
        if !self.is_own(what.node) {
            return self.outside_alias(what, value, ty, s);
        }
        let ends = self.ends_here(what.limits.1, ty, s)?;
        self.misses(what, value, ends, s)
    }

    /// Works out the ends of a range that stands in this file.
    fn ends_here(&mut self, limits: NodeId, ty: Option<Type>, s: Span) -> Result<[Option<Value>; 2]> {
        let (first, last) = self.file.ast.ends(limits);
        let mut ends = [None; 2];
        for (end, id) in ends.iter_mut().zip([first, last]) {
            let Some(id) = id else { continue };
            *end = Some(match limits::amount(&self.file.ast, id) {
                Some(amount) => self.amount(amount, ty, s)?,
                None => self.expr(id, ty)?,
            });
        }
        Ok(ends)
    }

    fn known_ends(&mut self, range: limits::Range, ty: Option<Type>, s: Span) -> Result<[Option<Value>; 2]> {
        let mut ends = [None; 2];
        for (end, amount) in ends.iter_mut().zip([range.first, range.last]) {
            *end = amount.map(|amount| self.amount(amount, ty, s)).transpose()?;
        }
        Ok(ends)
    }

    /// Works out the ends of the range that a declaration of this file has, wherever the range stands.
    pub(super) fn ends(&mut self, declaration: NodeId, limits: (usize, NodeId), s: Span) -> Result<[Option<Value>; 2]> {
        let ty = self.number_of(declaration)?;
        match self.cx.known_range(limits) {
            Some(range) => self.known_ends(range, ty, s),
            None if self.is_own(declaration) => self.ends_here(limits.1, ty, s),
            None => self.at_home(limits, |body| body.ends_here(limits.1, ty, s)),
        }
    }

    /// The same for a range that comes with a type alias. The names in it are those of its own file.
    fn outside_alias(&mut self, what: &What<'_>, value: Value, ty: Option<Type>, s: Span) -> Result<(Block, Value)> {
        if let Some(range) = self.cx.known_range(what.limits) {
            let ends = self.known_ends(range, ty, s)?;
            return self.misses(what, value, ends, s);
        }
        let all = Rc::clone(&self.cx.rules.all);
        let is_it = |ruled: &&Ruled| ruled.of == Of::Alias && ruled.rules.first().is_some_and(|rule| rule.limits == what.limits);
        let function = all.iter().find(is_it).ok_or("missing rules of a type alias")?.function;
        let begins = match self.begins(what).and_then(|(_, amount)| amount) {
            Some(amount) => self.amount(amount, ty, s)?,
            None => self.emit(Op::Null, &[], Type::Null, s)?,
        };
        let name = self.emit(Op::Str(what.name.to_owned()), &[], Type::Str, s)?;
        let mut args = Args::new();
        args.push(self.emit(Op::Function(function), &[], Type::Func(function), s)?);
        for given in [value, name, begins] {
            args.push(self.coerce(given, Type::Dynamic, s)?);
        }
        let said = self.emit(Op::Call, &args, Type::Dynamic, s)?;
        let [fits, miss] = std::array::from_fn(|_| self.builder.block());
        let is_fine = self.emit(Op::IsNull, &[said], Type::Bool, s)?;
        self.branch(is_fine, fits, miss, s)?;
        self.enter(miss)?;
        self.rare(s)?;
        Ok((fits, said))
    }

    /// What a declaration begins with, if that is a number or null: how it is written, and the number.
    fn begins(&self, what: &What<'_>) -> Option<(&str, Option<Amount>)> {
        let ast = &self.cx.res.files[what.file].ast;
        let given = ast.given(what.node).filter(|_| ast.nodes[what.node].kind != N::Parameter || self.is_kept(what))?;
        let (text, amount) = (ast.nodes[given].span.text(ast.source())?, limits::amount(ast, given));
        (text == "null" || amount.is_some()).then_some((text, amount))
    }

    /// A number that stands in a range, as it is compared with something of this type.
    fn amount(&mut self, amount: Amount, ty: Option<Type>, s: Span) -> Result<Value> {
        let number = amount.number;
        let written = match amount.unit {
            "" => None,
            unit => Some(Unit::ALL.into_iter().find(|own| own.suffix() == unit).ok_or("incompatible units")?),
        };
        // Without a unit it has that of the type, as everywhere.
        let of_type = match ty {
            Some(Type::Measure(Unit::Length)) => Some(Unit::Px),
            Some(Type::Measure(unit)) => Some(unit),
            _ => None,
        };
        let (op, ty) = match (written.or(of_type), ty) {
            (Some(Unit::Frames), _) => (Op::Measure(number as i64 as u64), Type::Measure(Unit::Frames)),
            (Some(unit), _) => (Op::Measure(number.to_bits()), Type::Measure(unit)),
            (None, Some(Type::F32)) => (Op::F32((number as f32).to_bits()), Type::F32),
            (None, Some(Type::F64)) => (Op::F64(number.to_bits()), Type::F64),
            (None, _) if number.fract() == 0.0 && number.abs() < 9e15 => (Op::Int(number as i64), Type::Int),
            (None, _) => (Op::F64(number.to_bits()), Type::F64),
        };
        self.emit(op, &[], ty, s)
    }

    /// Goes on in a block for a value that lies outside of its range, with the sentence that says so. The other block is for
    /// everything else, and the caller enters it once that is told.
    fn misses(&mut self, what: &What<'_>, value: Value, ends: [Option<Value>; 2], s: Span) -> Result<(Block, Value)> {
        let (ast, limits) = (&self.cx.res.files[what.limits.0].ast, what.limits.1);
        let takes_last = ast.takes_last(limits);
        let fits = self.builder.block();
        self.compare(value, ends, takes_last, fits, s)?;
        self.rare(s)?;
        if self.is_real(value)? {
            // It may miss an end by next to nothing.
            let miss = self.builder.block();
            let is_inside = self.is_inside(value, ends, takes_last, s)?;
            self.branch(is_inside, fits, miss, s)?;
            self.enter(miss)?;
        }
        // An end that is a number says it itself.
        let (first, last) = ast.ends(limits);
        let said = |id: Option<NodeId>, end: Option<Value>| end.filter(|_| id.is_some_and(|id| limits::amount(ast, id).is_none()));
        let shown = [said(first, ends[0]), said(last, ends[1])];
        let outside = limits::outside(ast, limits, what.name, shown, Said::Value(value));
        let ([Some(first), Some(last)], true) = (ends, shown.iter().any(Option::is_some)) else {
            return Ok((fits, self.sentence(what, outside, s)?));
        };
        // There may be no number in it just now, as in `0..items.length` without an item. Only what it begins with is fine then.
        let begins = self.begins(what).map(|(text, amount)| (text.to_owned(), amount));
        let [empty, other, told] = std::array::from_fn(|_| self.builder.block());
        let text = self.builder.param(told, Type::Str)?;
        let is_empty = self.binary(if takes_last { ">" } else { ">=" }, first, last, s)?;
        self.branch(is_empty, empty, other, s)?;
        self.enter(empty)?;
        let start = match (what.asked, &begins) {
            (Some([_, begins]), _) => Some(begins),
            (None, Some((_, Some(amount)))) => {
                let ty = self.builder.ty(value)?;
                Some(self.amount(*amount, Some(ty), s)?)
            }
            _ => None,
        };
        if let Some(start) = start {
            let is_start = self.binary("==", value, start, s)?;
            let wrong = self.builder.block();
            self.branch(is_start, fits, wrong, s)?;
            self.enter(wrong)?;
        }
        let nothing = limits::nothing_fits(ast, limits, what.name, shown, begins.as_ref().map(|(text, _)| &**text));
        let nothing = self.sentence(what, nothing, s)?;
        self.jump(told, &[nothing], s)?;
        self.enter(other)?;
        let outside = self.sentence(what, outside, s)?;
        self.jump(told, &[outside], s)?;
        self.enter(told)?;
        Ok((fits, text))
    }

    /// Whether a parameter is one of a behaviour, which stays.
    fn is_kept(&self, what: &What<'_>) -> bool {
        self.cx.rules.all.iter().any(|ruled| ruled.function == self.id && ruled.rules.iter().any(|rule| rule.node == what.node))
    }

    fn sentence(&mut self, what: &What<'_>, parts: Vec<Said<Value>>, s: Span) -> Result<Value> {
        let mut all = None;
        let name = what.asked.map(|[name, _]| Said::Value(name));
        for part in name.into_iter().chain(parts) {
            let part = match part {
                Said::Text(text) => self.emit(Op::Str(text), &[], Type::Str, s)?,
                Said::Value(value) => {
                    let value = match self.builder.ty(value)? {
                        ty if ty.number() || matches!(ty, Type::Measure(_)) => value,
                        _ => self.coerce(value, Type::Dynamic, s)?,
                    };
                    self.emit(Op::Format, &[value], Type::Str, s)?
                }
            };
            all = Some(match all {
                Some(before) => self.binary("+", before, part, s)?,
                None => part,
            });
        }
        all.ok_or("missing sentence")
    }

    /// Whether a value is a number that can have digits behind the point.
    fn is_real(&self, value: Value) -> Result<bool> {
        let ty = self.builder.ty(value)?;
        Ok(matches!(ty, Type::F32 | Type::F64 | Type::Measure(_)) && ty != Type::Measure(Unit::Frames))
    }

    /// Leaves for `fits` if a value lies between the ends that are there, one at least, and goes on here if it doesn't. One
    /// with digits behind the point may come here although it misses an end by next to nothing.
    fn compare(&mut self, value: Value, ends: [Option<Value>; 2], takes_last: bool, fits: Block, s: Span) -> Result<()> {
        let ty = self.builder.ty(value)?;
        let mut is_typed = matches!(ty, Type::Int | Type::F32 | Type::F64 | Type::Measure(_));
        for end in ends.into_iter().flatten() {
            is_typed &= self.builder.ty(end)? == ty;
        }
        let miss = self.builder.block();
        if !is_typed {
            let is_inside = self.is_inside(value, ends, takes_last, s)?;
            self.branch(is_inside, fits, miss, s)?;
            return self.enter(miss);
        }
        for (sign, end) in [">=", if takes_last { "<=" } else { "<" }].into_iter().zip(ends) {
            let Some(end) = end else { continue };
            let next = self.builder.block();
            let is_fine = self.binary(sign, value, end, s)?;
            self.branch(is_fine, next, miss, s)?;
            self.enter(next)?;
        }
        self.jump(fits, &[], s)?;
        self.enter(miss)
    }

    fn is_inside(&mut self, value: Value, ends: [Option<Value>; 2], takes_last: bool, s: Span) -> Result<Value> {
        let mut args = Args::new();
        args.push(self.coerce(value, Type::Dynamic, s)?);
        for end in ends {
            let end = match end {
                Some(end) => end,
                None => self.emit(Op::Null, &[], Type::Null, s)?,
            };
            args.push(self.coerce(end, Type::Dynamic, s)?);
        }
        self.emit(Op::Inside(takes_last), &args, Type::Bool, s)
    }

    /// Compares a field of a struct whose range is known with the value that it gets, where one is made.
    pub(super) fn check_range(&mut self, shape: u32, name: &str, value: Value, s: Span) -> Result<()> {
        let shape = &self.cx.shapes.shapes[shape as usize];
        let Some(field) = shape.field(name) else { return Ok(()) };
        let (Some(range), Some(limits)) = (field.range, field.limits) else { return Ok(()) };
        let name = quoted(name);
        self.check_known(&What { file: field.site.file, node: field.node, limits, name: &name, asked: None }, range, value, s)
    }

    /// Compares a value of a case of a union with its range, where the case is made. Nothing can change it later.
    pub(super) fn check_case(&mut self, (file, node): (usize, NodeId), value: Value, s: Span) -> Result<()> {
        let of = &self.cx.res.files[file];
        let Some(limits) = self.cx.res.limits((file, node)).filter(|_| !self.cx.is_published()) else { return Ok(()) };
        let Some(range) = self.cx.known_range(limits) else { return Ok(()) };
        let name = quoted(of.ast.nodes[node].name.and_then(|name| name.text(of.source)).unwrap_or_default());
        self.check_known(&What { file, node, limits, name: &name, asked: None }, range, value, s)
    }

    fn check_known(&mut self, what: &What<'_>, range: limits::Range, value: Value, s: Span) -> Result<()> {
        let ty = self.builder.ty(value)?;
        let ends = self.known_ends(range, Some(ty), s)?;
        let (fits, said) = self.misses(what, value, ends, s)?;
        self.broken(OUTSIDE, said, None, s)?;
        self.enter(fits)
    }

    /// Compares the parameters of a function with their ranges. Whoever called it is wrong if one is outside.
    pub(super) fn check_parameters(&mut self, function: NodeId) -> Result<()> {
        if self.cx.is_published() {
            return Ok(());
        }
        let ast = &self.file.ast;
        for parameter in classes::parameters(self.file, function) {
            let (Some(limits), Some(name)) = (self.cx.res.limits((self.index, parameter)), ast.nodes[parameter].name) else { continue };
            let text = |span: Span| span.text(self.file.source).unwrap_or_default();
            let mut name = quoted(text(name));
            if let Some(of) = ast.nodes[function].name.filter(|_| ast.nodes[function].kind != N::Lambda) {
                name.push_str(&format!(" of {}", text(of)));
            }
            let s = if self.is_own(parameter) { ast.nodes[limits.1].span } else { ast.nodes[parameter].span };
            let value = self.read(self.cx.slots[&(self.index, parameter)], s)?;
            let what = What { file: self.index, node: parameter, limits, name: &name, asked: None };
            let (fits, said) = self.outside(&what, value, s)?;
            self.broken(GIVEN, said, None, s)?;
            self.enter(fits)?;
        }
        Ok(())
    }

    /// Compares a value with the range of the local variable that gets it.
    pub(super) fn check_variable(&mut self, node: NodeId, value: Value, s: Span) -> Result<()> {
        let ast = &self.file.ast;
        let Some(limits) = self.cx.res.limits((self.index, node)).filter(|_| !self.cx.is_published()) else { return Ok(()) };
        let name = quoted(ast.nodes[node].name.and_then(|name| name.text(self.file.source)).unwrap_or_default());
        let what = What { file: self.index, node, limits, name: &name, asked: None };
        let (fits, said) = self.outside(&what, value, s)?;
        self.broken(OUTSIDE, said, None, s)?;
        self.enter(fits)
    }
}

/// What is noted for the end of a function.
impl Body<'_, '_, '_> {
    /// Looks through what a function does for writes to something with a rule, and makes room for a note on each.
    pub(super) fn begin_checks(&mut self, function: Option<NodeId>, nodes: &[NodeId], s: Span) -> Result<()> {
        self.checks.result = function.and_then(|function| self.cx.res.limits((self.index, function))).filter(|_| !self.cx.is_published());
        if self.cx.rules.names.is_empty() && self.cx.rules.variables.is_empty() {
            return Ok(());
        }
        let ast = &self.file.ast;
        let (mut paths, mut variables) = (BTreeSet::new(), BTreeSet::new());
        let mut todo = nodes.to_vec();
        while let Some(id) = todo.pop() {
            let node = &ast.nodes[id];
            let set = match node.kind {
                // Each has its own end.
                N::Function | N::Lambda | N::Class => continue,
                N::Assignment => node.children.first().copied(),
                N::Call => self.changed_list(id),
                _ => None,
            };
            if let Some(set) = set {
                for (path, _, name) in self.fields_in(set) {
                    if self.cx.rules.names.contains(name) {
                        paths.insert(path);
                    }
                }
                variables.extend(self.variable_in(set));
            }
            todo.extend(&node.children);
        }
        let all = Rc::clone(&self.cx.rules.all);
        let named = |rule: &Rule| rule.variables.iter().any(|slot| variables.contains(slot));
        let is_written = |ruled: &Ruled| matches!(ruled.of, Of::Variable(own) if variables.contains(&own) || ruled.rules.iter().any(named));
        let written: Vec<usize> = all.iter().enumerate().filter(|(_, ruled)| is_written(ruled)).map(|(at, _)| at).collect();
        if paths.is_empty() && written.is_empty() {
            return Ok(());
        }
        let mut last = BTreeSet::new();
        nodes.iter().rev().fold(BTreeSet::new(), |later, &id| self.find_last(id, later, &mut last));
        self.checks.last = last;
        let nothing = self.emit(Op::Null, &[], Type::Null, s)?;
        let nothing = self.coerce(nothing, Type::Dynamic, s)?;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let here = self.here()?;
        for path in paths {
            let (object, line) = (self.builder.var(Type::Dynamic), self.builder.var(Type::Int));
            self.builder.write(here, object, nothing)?;
            self.builder.write(here, line, zero)?;
            self.checks.notes.insert(path, Note { object, line, is_usual: false });
        }
        for at in written {
            let line = self.builder.var(Type::Int);
            self.builder.write(here, line, zero)?;
            self.checks.variables.insert(at, line);
        }
        Ok(())
    }

    /// The objects with rules that an assignment or a call changes, as they are spelled, and where it says so.
    fn sets(&self, id: NodeId) -> Option<(NodeId, Vec<String>)> {
        let node = &self.file.ast.nodes[id];
        let set = match node.kind {
            N::Assignment => *node.children.first()?,
            N::Call => self.changed_list(id)?,
            _ => return None,
        };
        let paths = self.fields_in(set).into_iter().filter(|(_, _, name)| self.cx.rules.names.contains(*name));
        Some((set, paths.map(|(path, _, _)| path).collect()))
    }

    /// Finds the writes behind which it isn't certain that one more to the same object follows. `later` are the objects that
    /// something behind this node writes to for certain, before the function ends, waits or begins a `try`, and what this gives
    /// are those from this node on. It only says where an object is looked at first, and never whether.
    fn find_last(&self, id: NodeId, mut later: BTreeSet<String>, last: &mut BTreeSet<(NodeId, String)>) -> BTreeSet<String> {
        let ast = &self.file.ast;
        let node = &ast.nodes[id];
        let operator = node.operator.and_then(|op| op.text(self.file.source));
        match (node.kind, operator) {
            (N::Function | N::Lambda | N::Class, _) => return later,
            // What stands behind it may not run, or not before the function ends or waits.
            (N::Return | N::Throw | N::Break | N::Continue | N::For | N::While | N::Try, _) | (_, Some("await")) => {
                for &child in &node.children {
                    self.find_last(child, BTreeSet::new(), last);
                }
                return BTreeSet::new();
            }
            // Only one of them runs, or some of it.
            (N::If | N::Conditional | N::Switch, _) | (N::Binary, Some("&&" | "||" | "??")) => {
                let from = node.children.iter().map(|&child| self.find_last(child, later.clone(), last)).collect::<Vec<_>>();
                later.retain(|path| from.iter().all(|from| from.contains(path)));
                return later;
            }
            _ => {}
        }
        // In front of this the name means another object.
        let named = match node.kind {
            N::Let | N::Var => node.name.and_then(|name| name.text(self.file.source)).map(str::to_owned),
            N::Assignment => node.children.first().map(|&set| self.path_of(set)),
            _ => None,
        };
        if let Some(named) = named {
            let is_in = |path: &String| path.strip_prefix(&*named).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'));
            later.retain(|path| !is_in(path));
        }
        if let Some((set, paths)) = self.sets(id) {
            for path in paths {
                if later.insert(path.clone()) {
                    last.insert((set, path));
                }
            }
        }
        node.children.iter().rev().fold(later, |later, &child| self.find_last(child, later, last))
    }

    /// The list or the map that a call changes, as in `items.push(rope)`.
    fn changed_list(&self, call: NodeId) -> Option<NodeId> {
        let ast = &self.file.ast;
        let callee = &ast.nodes[*ast.nodes[call].children.first()?];
        let name = callee.name.filter(|_| callee.kind == N::Member)?.text(self.file.source)?;
        CHANGES.contains(&name).then(|| callee.children[0])
    }

    fn path_of(&self, id: NodeId) -> String {
        let text = self.file.ast.nodes[id].span.text(self.file.source).unwrap_or_default();
        text.split_whitespace().collect()
    }

    /// The fields on the way to what stands there, from the last one to the first. In `this.shop.items[2]` that is `items` of
    /// `this.shop` and then `shop` of `this`. A bare name has no node for its object.
    fn fields_in(&self, id: NodeId) -> Vec<(String, Option<NodeId>, &str)> {
        let ast = &self.file.ast;
        let (mut found, mut at) = (vec![], id);
        loop {
            let node = &ast.nodes[at];
            if let Some(&slot) = self.cx.refs.get(&(self.index, at)) {
                let name = node.name.unwrap_or(node.span).text(self.file.source);
                found.extend(name.filter(|_| self.cx.class_member(slot).is_some()).map(|name| ("this".into(), None, name)));
                return found;
            }
            match node.kind {
                N::Member => {
                    let of = node.children[0];
                    let name = node.name.and_then(|name| name.text(self.file.source));
                    found.extend(name.map(|name| (self.path_of(of), Some(of), name)));
                    at = of;
                }
                N::Index | N::Group => at = node.children[0],
                _ => return found,
            }
        }
    }

    /// The variable of a file that stands there, or whose part.
    fn variable_in(&self, id: NodeId) -> Option<Slot> {
        let mut at = id;
        loop {
            if let Some(&slot) = self.cx.refs.get(&(self.index, at)) {
                return Some(slot).filter(|slot| self.cx.is_variable(*slot));
            }
            let node = &self.file.ast.nodes[at];
            at = *node.children.first().filter(|_| matches!(node.kind, N::Member | N::Index | N::Group))?;
        }
    }

    /// Runs `write` for what stands at `lhs`, and afterwards looks at what it is a part of.
    pub(super) fn writing(&mut self, lhs: NodeId, write: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        if self.checks.notes.is_empty() && self.checks.variables.is_empty() {
            return write(self);
        }
        let ast = &self.file.ast;
        let is_named = self.cx.refs.contains_key(&(self.index, lhs));
        let path = match ast.nodes[lhs].kind {
            N::Member if !is_named => self.path_of(ast.nodes[lhs].children[0]),
            _ => "this".into(),
        };
        let around = (self.checks.path.replace(path), self.checks.writes.replace(lhs));
        write(self)?;
        self.checks.path = around.0;
        if matches!(ast.nodes[lhs].kind, N::Member | N::Index) && !is_named {
            self.touched(ast.nodes[lhs].children[0])?;
        }
        self.checks.writes = around.1;
        Ok(())
    }

    /// Looks at what a chain of calls changed, `this.items.push(rope).length`.
    pub(super) fn after_calls(&mut self, id: NodeId) -> Result<()> {
        if self.checks.notes.is_empty() && self.checks.variables.is_empty() {
            return Ok(());
        }
        let ast = &self.file.ast;
        let mut at = id;
        while matches!(ast.nodes[at].kind, N::Call | N::Member | N::Index | N::Slice) {
            if let Some(list) = self.changed_list(at).filter(|_| ast.nodes[at].kind == N::Call) {
                let around = self.checks.writes.replace(list);
                self.touched(list)?;
                self.checks.writes = around;
            }
            at = ast.nodes[at].children[0];
        }
        Ok(())
    }

    /// Something in the value that stands there is another one now.
    fn touched(&mut self, id: NodeId) -> Result<()> {
        if self.current.is_none() {
            return Ok(());
        }
        let s = self.file.ast.nodes[id].span;
        let fields: Vec<_> = self.fields_in(id).into_iter().map(|(path, of, name)| (path, of, name.to_owned())).collect();
        for (path, of, name) in fields {
            if !self.cx.rules.names.contains(&name) {
                continue;
            }
            let object = match of {
                None => self.this_value(s)?,
                Some(of) if self.only_names(of) => self.expr(of, None)?,
                // Whatever gives it isn't called again for this.
                Some(_) => continue,
            };
            let around = self.checks.path.replace(path);
            self.wrote(object, &name, None, s)?;
            self.checks.path = around;
        }
        match self.variable_in(id) {
            Some(slot) => self.wrote_variable(slot, None, s),
            None => Ok(()),
        }
    }

    fn only_names(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        node.kind == N::Name || matches!(node.kind, N::Member | N::Group) && self.only_names(node.children[0])
    }

    /// Whether what is known to be `ty` could have these rules.
    fn may_have(&self, ty: Type, of: Of) -> bool {
        match (ty, of) {
            (Type::Class(class), Of::Class(own)) => self.cx.module.is_a(class, own) || self.cx.module.is_a(own, class),
            (Type::Dynamic, Of::Class(_) | Of::Component(_)) => true,
            _ => false,
        }
    }

    /// A field of `object` has got this value. Without one something in it has changed, such as the length of a list.
    pub(super) fn wrote(&mut self, object: Value, name: &str, value: Option<Value>, s: Span) -> Result<()> {
        if !self.cx.rules.names.contains(name) {
            return Ok(());
        }
        let Some(path) = self.checks.path.clone().filter(|path| self.checks.notes.contains_key(path)) else { return Ok(()) };
        let of = self.builder.ty(object)?;
        // A write by name puts the value into a box, and it is compared without that.
        let value = value.map(|value| self.unboxed(value));
        let all = Rc::clone(&self.cx.rules.all);
        let (mut always, mut quick) = (false, vec![]);
        for ruled in all.iter().filter(|ruled| self.may_have(of, ruled.of)) {
            always |= ruled.invariants.iter().any(|rule| rule.names.iter().any(|own| own == name));
            for rule in &ruled.rules {
                let is_named = rule.names.iter().any(|own| own == name);
                let is_own = rule.name == name && value.is_some();
                if !is_own && !is_named {
                    continue;
                }
                // Every other use of the name is one that only the function of the type works out.
                let is_end = rule.names.iter().filter(|own| *own == name).count()
                    == rule.ends.iter().filter(|end| matches!(end, End::Field(own) if own == name)).count();
                match value {
                    Some(value) if self.at_hand(rule) && is_end => quick.push((rule, is_own, value)),
                    _ => always = true,
                }
            }
        }
        if always {
            let at = self.cx.direct(of).filter(|&at| self.cx.is_always_fine_to_ask(at)).zip(self.checks.writes);
            return match at {
                // The write that follows is looked at.
                Some((_, set)) if !self.checks.last.contains(&(set, path.clone())) => self.note(&path, object, false, s),
                Some((at, _)) => self.look_now(&path, object, at, s),
                None => self.note(&path, object, true, s),
            };
        }
        if quick.is_empty() {
            return Ok(());
        }
        let [miss, after] = std::array::from_fn(|_| self.builder.block());
        for (rule, is_own, value) in quick {
            let next = self.builder.block();
            let mut ends = [None; 2];
            let value = if is_own {
                let ty = self.builder.ty(value)?;
                for (kept, end) in ends.iter_mut().zip(&rule.ends) {
                    *kept = match end {
                        End::Known(amount) => Some(self.amount(*amount, Some(ty), s)?),
                        End::Field(other) => Some(self.field_or(object, other, next, s)?),
                        End::Variable(slot) => Some(self.read(*slot, s)?),
                        End::Open | End::Worked => None,
                    };
                }
                value
            } else {
                for (kept, end) in ends.iter_mut().zip(&rule.ends) {
                    *kept = matches!(end, End::Field(own) if own == name).then_some(value);
                }
                self.field_or(object, &rule.name, next, s)?
            };
            self.compare(value, ends, rule.takes_last, next, s)?;
            self.jump(miss, &[], s)?;
            self.enter(next)?;
        }
        self.jump(after, &[], s)?;
        self.enter(miss)?;
        self.note(&path, object, false, s)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    fn unboxed(&self, mut value: Value) -> Value {
        while let Some((Op::Box, from)) = self.builder.made(value) {
            value = from[0];
        }
        value
    }

    /// Whether a write can compare with both ends itself.
    fn at_hand(&self, rule: &Rule) -> bool {
        rule.ends.iter().all(|end| match end {
            End::Open | End::Known(_) | End::Field(_) => true,
            End::Variable(slot) => self.cx.globals.contains_key(slot),
            End::Worked => false,
        })
    }

    /// A field of something that may be of another type with the same names. Without it there is nothing to compare, and it
    /// goes on in `next`.
    fn field_or(&mut self, object: Value, name: &str, next: Block, s: Span) -> Result<Value> {
        if self.builder.ty(object)? == Type::Dynamic {
            let there = self.builder.block();
            let has = self.emit(Op::Has(name.into()), &[object], Type::Bool, s)?;
            self.branch(has, there, next, s)?;
            self.enter(there)?;
        }
        self.field_of(object, name, s)
    }

    /// Keeps that an object has to be looked at once the function ends. If the script means another one by now, the one from
    /// before is looked at right away.
    fn note(&mut self, path: &str, object: Value, is_usual: bool, s: Span) -> Result<()> {
        let note = self.checks.notes.get_mut(path).ok_or("missing room for a note")?;
        note.is_usual |= is_usual;
        let Note { object: kept, line, is_usual } = *note;
        let object = self.coerce(object, Type::Dynamic, s)?;
        let was = self.builder.read(self.here()?, line)?;
        if path != "this" && self.builder.op(was) != Some(&Op::Int(0)) {
            let [asks, looks, goes] = std::array::from_fn(|_| self.builder.block());
            let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
            let is_first = self.binary("==", was, zero, s)?;
            self.branch(is_first, goes, asks, s)?;
            self.enter(asks)?;
            if !is_usual {
                self.rare(s)?;
            }
            let before = self.builder.read(self.here()?, kept)?;
            let is_same = self.emit(Op::Same, &[before, object], Type::Bool, s)?;
            self.branch(is_same, goes, looks, s)?;
            self.enter(looks)?;
            self.look(before, was, s)?;
            self.jump(goes, &[], s)?;
            self.enter(goes)?;
        }
        let number = self.line_of(s)?;
        let here = self.here()?;
        self.builder.write(here, kept, object)?;
        self.builder.write(here, line, number)
    }

    /// Looks at an object right behind a write to it, where its type says which rules it has. If something is wrong it is noted
    /// like any other write, as something that the function does later may still put it right.
    fn look_now(&mut self, path: &str, object: Value, at: usize, s: Span) -> Result<()> {
        let is_fine = self.asks_if_it_fits(at, object, s)?;
        let [miss, fits, after] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_fine, fits, miss, s)?;
        self.enter(miss)?;
        self.note(path, object, false, s)?;
        self.jump(after, &[], s)?;
        self.enter(fits)?;
        self.forget_note(path, object, s)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    /// An object is fine, so what was noted about it is over. A note about another one stays.
    fn forget_note(&mut self, path: &str, object: Value, s: Span) -> Result<()> {
        let Note { object: kept, line, is_usual } = *self.checks.notes.get(path).ok_or("missing room for a note")?;
        let was = self.builder.read(self.here()?, line)?;
        if self.builder.op(was) == Some(&Op::Int(0)) {
            return Ok(());
        }
        let [noted, over, after] = std::array::from_fn(|_| self.builder.block());
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let is_none = self.binary("==", was, zero, s)?;
        self.branch(is_none, after, noted, s)?;
        self.enter(noted)?;
        if !is_usual {
            self.rare(s)?;
        }
        if path == "this" {
            self.jump(over, &[], s)?;
        } else {
            let before = self.builder.read(self.here()?, kept)?;
            let object = self.coerce(object, Type::Dynamic, s)?;
            let is_same = self.emit(Op::Same, &[before, object], Type::Bool, s)?;
            self.branch(is_same, over, after, s)?;
        }
        self.enter(over)?;
        let here = self.here()?;
        self.builder.write(here, line, zero)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    fn line_of(&mut self, s: Span) -> Result<Value> {
        let source = self.file.source;
        let ends = self.cx.rules.lines.entry(self.index).or_insert_with(|| source.match_indices('\n').map(|(at, _)| at).collect());
        let line = 1 + ends.partition_point(|&end| end < s.start);
        self.emit(Op::Int(line as i64), &[], Type::Int, s)
    }

    /// Looks at an object that was written to in this line.
    fn look(&mut self, object: Value, line: Value, s: Span) -> Result<()> {
        let look = self.cx.looks();
        let look = self.emit(Op::Function(look), &[], Type::Func(look), s)?;
        let said = self.emit(Op::Call, &[look, object], Type::Dynamic, s)?;
        self.insist(said, Some(line), s)
    }

    /// A variable of a file has got this value, or something in it has changed.
    pub(super) fn wrote_variable(&mut self, slot: Slot, value: Option<Value>, s: Span) -> Result<()> {
        let all = Rc::clone(&self.cx.rules.all);
        for (at, line) in self.checks.variables.clone() {
            let (ruled, rule) = (&all[at], &all[at].rules[0]);
            let is_own = ruled.of == Of::Variable(slot);
            if !is_own && !rule.variables.contains(&slot) {
                continue;
            }
            let number = self.line_of(s)?;
            let Some(value) = value.filter(|_| is_own && self.at_hand(rule)) else {
                let here = self.here()?;
                self.builder.write(here, line, number)?;
                continue;
            };
            let ty = self.builder.ty(value)?;
            let mut ends = [None; 2];
            for (kept, end) in ends.iter_mut().zip(&rule.ends) {
                *kept = match end {
                    End::Known(amount) => Some(self.amount(*amount, Some(ty), s)?),
                    End::Variable(slot) => Some(self.read(*slot, s)?),
                    _ => None,
                };
            }
            let after = self.builder.block();
            self.compare(value, ends, rule.takes_last, after, s)?;
            let here = self.here()?;
            self.builder.write(here, line, number)?;
            self.jump(after, &[], s)?;
            self.enter(after)?;
        }
        Ok(())
    }

    /// Looks at everything that was noted, before the function ends or waits.
    pub(super) fn settle_notes(&mut self, s: Span) -> Result<()> {
        for noted in self.noted()? {
            self.settle_note(noted, s)?;
        }
        Ok(())
    }

    /// The same where the function waits. It still has what was noted before a `try` around that.
    pub(super) fn before_waiting(&mut self, s: Span) -> Result<()> {
        self.settle_notes(s)?;
        for noted in self.checks.outside.concat() {
            self.settle_note(noted, s)?;
        }
        Ok(())
    }

    /// What is noted here and may be wrong.
    fn noted(&mut self) -> Result<Vec<Noted>> {
        let notes = self.checks.notes.iter().map(|(path, note)| (Some((note.object, path == "this")), 0, note.line, note.is_usual));
        let is_usual = |at: usize| !self.at_hand(&self.cx.rules.all[at].rules[0]);
        let variables = self.checks.variables.iter().map(|(&at, &line)| (None, at, line, is_usual(at)));
        let all: Vec<_> = notes.chain(variables).collect();
        let here = self.here()?;
        let mut noted = vec![];
        for (object, variable, line, is_usual) in all {
            let was = self.builder.read(here, line)?;
            if self.builder.op(was) == Some(&Op::Int(0)) {
                continue;
            }
            let is_this = object.is_some_and(|(_, is_this)| is_this);
            let object = match object {
                Some((object, _)) => Some((object, self.builder.read(here, object)?)),
                None => None,
            };
            noted.push(Noted { object, is_this, variable, line: (line, was), is_usual });
        }
        Ok(noted)
    }

    /// Looks at one of them, if its line says that something may be wrong. Nothing is noted there afterwards.
    fn settle_note(&mut self, noted: Noted, s: Span) -> Result<()> {
        let (line, was) = noted.line;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let is_fine = self.binary("==", was, zero, s)?;
        let [looks, after] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_fine, after, looks, s)?;
        self.enter(looks)?;
        if !noted.is_usual {
            self.rare(s)?;
        }
        // Of its own object a function knows which rules it has.
        let own = self.this_type().filter(|_| noted.is_this).and_then(|ty| self.cx.direct(ty));
        if let Some(at) = own {
            let this = self.this_value(s)?;
            self.insist_that_it_fits(at, this, Some(was), s)?;
        } else {
            let said = self.asked_about(&noted, s)?;
            self.insist(said, Some(was), s)?;
        }
        self.jump(after, &[], s)?;
        self.enter(after)?;
        let here = self.here()?;
        self.builder.write(here, line, zero)
    }

    /// The sentence about what was noted, or null if nothing is wrong with it.
    fn asked_about(&mut self, noted: &Noted, s: Span) -> Result<Value> {
        match noted.object {
            Some((_, object)) => {
                let look = self.cx.looks();
                let look = self.emit(Op::Function(look), &[], Type::Func(look), s)?;
                self.emit(Op::Call, &[look, object], Type::Dynamic, s)
            }
            None => {
                let all = Rc::clone(&self.cx.rules.all);
                self.ask(&all[noted.variable], None, s)
            }
        }
    }

    /// Forgets what is noted in front of a `try` and is fine by now. A mistake in it that its `catch` took is then no mistake of
    /// an earlier line. The `catch` knows what was noted before it began, so this has to come first.
    pub(super) fn before_try(&mut self, s: Span) -> Result<()> {
        self.noted()?.iter().try_for_each(|noted| self.tidy(noted, s))
    }

    fn tidy(&mut self, noted: &Noted, s: Span) -> Result<()> {
        let (line, was) = noted.line;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let is_none = self.binary("==", was, zero, s)?;
        let [looks, fine, after] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_none, after, looks, s)?;
        self.enter(looks)?;
        if !noted.is_usual {
            self.rare(s)?;
        }
        let said = self.asked_about(noted, s)?;
        let is_fine = self.emit(Op::IsNull, &[said], Type::Bool, s)?;
        self.branch(is_fine, fine, after, s)?;
        self.enter(fine)?;
        self.builder.write(fine, line, zero)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    /// Begins a `try`. What is noted in it is looked at before it ends, so that its `catch` gets the mistake.
    pub(super) fn enter_try(&mut self, s: Span) -> Result<()> {
        let noted = self.noted()?;
        if !noted.is_empty() {
            let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
            let here = self.here()?;
            for noted in &noted {
                self.builder.write(here, noted.line.0, zero)?;
            }
        }
        self.checks.outside.push(noted);
        Ok(())
    }

    /// Ends the `try` with this number, the innermost one that hasn't ended. What was noted before it is noted again.
    pub(super) fn leave_try(&mut self, at: usize, s: Span) -> Result<()> {
        self.settle_notes(s)?;
        let here = self.here()?;
        for noted in self.checks.outside.get(at).ok_or("malformed try")?.clone() {
            for (var, value) in noted.object.into_iter().chain([noted.line]) {
                self.builder.write(here, var, value)?;
            }
        }
        self.emit(Op::TryLeave, &[], Type::Unit, s).map(drop)
    }

    /// Compares what a function gives with the range behind its type.
    pub(super) fn check_result(&mut self, node: NodeId, limits: (usize, NodeId), value: Value, s: Span) -> Result<()> {
        let of = self.file.ast.nodes[node].name.and_then(|name| name.text(self.file.source));
        let name = format!("The result of {}", of.unwrap_or("this function"));
        let what = What { file: self.index, node, limits, name: &name, asked: None };
        let (fits, said) = self.outside(&what, value, s)?;
        self.broken(OUTSIDE, said, None, s)?;
        self.enter(fits)
    }

    /// What a function does with its result and with what it noted before it gives the result back.
    pub(super) fn before_leaving(&mut self, value: Option<Value>, s: Span) -> Result<()> {
        let result = self.checks.result.zip(value);
        if result.is_none() && self.checks.ensures.is_empty() && self.checks.notes.is_empty() && self.checks.variables.is_empty() {
            return Ok(());
        }
        // A `try` around the `return` has done its part, and it doesn't get a mistake in the result.
        for at in (0..self.tries.len()).rev() {
            self.leave_try(at, s)?;
        }
        if let Some((limits, value)) = result {
            self.check_result(self.cx.res.frames[self.id.0 as usize].owner, limits, value, s)?;
        }
        self.keeps_its_word(value, s)?;
        self.settle_notes(s)
    }
}
