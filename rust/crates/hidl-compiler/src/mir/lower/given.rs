//! Default values of parameters. A call that leaves some out runs a function of its own, which works them out in the
//! order of the parameters and calls the one the script wrote.
use super::classes::{default_value, parameter_name, parameters};
use super::*;

/// The parameters whose default values a function has.
pub(super) struct Defaults {
    file: usize,
    parameters: Vec<NodeId>,
    /// Whether they stand at the function that this one replaces.
    replaced: bool,
}

/// A function that a call runs instead of `target`.
#[derive(Clone)]
pub(super) struct Filled {
    pub id: FnId,
    target: FnId,
    /// The places of the parameters it takes.
    given: Vec<usize>,
    /// The method to ask the object for, which it gets behind the others.
    method: Option<(u32, String)>,
}

impl Context<'_, '_> {
    fn declares_defaults(&self, file: usize, parameters: &[NodeId]) -> bool {
        parameters
            .iter()
            .any(|&one| default_value(&self.res.files[file], one).is_some())
    }

    /// Where the default values of a function stand. One that replaces another has those of that one.
    pub(super) fn defaults(&self, target: FnId) -> Option<Defaults> {
        let frame = self.res.frames.get(target.0 as usize)?;
        // A class works its own out.
        if self.res.files[frame.file].ast.nodes[frame.owner].kind != N::Function {
            return None;
        }
        let own = parameters(&self.res.files[frame.file], frame.owner);
        if self.declares_defaults(frame.file, &own) {
            return Some(Defaults {
                file: frame.file,
                parameters: own,
                replaced: false,
            });
        }
        let function = &self.module.functions[target];
        let class = *self.class_fn_to_id.get(&function.parent?)?;
        self.module.line(class).skip(1).find_map(|class| {
            let (file, node) = self.class_place(class)?;
            let source = &self.res.files[file];
            let nodes = &source.ast.nodes;
            let replaced = nodes[node].children.iter().copied().find(|&member| {
                nodes[member].kind == N::Function
                    && nodes[member].name.and_then(|name| name.text(source.source))
                        == Some(&function.name)
            })?;
            let parameters = parameters(source, replaced);
            let has = self.declares_defaults(file, &parameters);
            has.then_some(Defaults {
                file,
                parameters,
                replaced: true,
            })
        })
    }

    /// The first parameter without a value in a call that gives these.
    pub(super) fn lacking(&self, target: FnId, given: &[usize]) -> Option<String> {
        let frame = self.res.frames.get(target.0 as usize)?;
        let own = parameters(&self.res.files[frame.file], frame.owner);
        let defaults = self.defaults(target);
        let lacks = |&at: &usize| {
            let default = defaults.as_ref().and_then(|known| {
                default_value(&self.res.files[known.file], *known.parameters.get(at)?)
            });
            !given.contains(&at) && default.is_none()
        };
        let at = (0..own.len()).find(lacks)?;
        Some(parameter_name(&self.res.files[frame.file], own[at]))
    }

    /// The function that takes only the values for the parameters at `given`.
    pub(super) fn filled(
        &mut self,
        target: FnId,
        given: &[usize],
        method: Option<(u32, String)>,
    ) -> FnId {
        let known =
            |one: &&Filled| one.target == target && one.given == given && one.method == method;
        if let Some(one) = self.filled.iter().find(known) {
            return one.id;
        }
        let f = &self.module.functions[target];
        let places: Vec<String> = given.iter().map(ToString::to_string).collect();
        let word = if method.is_some() { "ask" } else { "given" };
        let name = format!("<{word}:{}:{}>", f.name, places.join(","));
        let mut short = Function::new(name, f.source, f.span);
        short.params = given.iter().map(|&at| f.params[at]).collect();
        if let Some((class, _)) = method {
            short.params.push(Type::Class(class));
            short.result = Type::Dynamic;
        } else {
            short.parent = f.parent;
            short.result = f.result;
            short.captures.clone_from(&f.captures);
            if self.extension_receivers.contains_key(&target) {
                short.params.extend(f.params.last());
            }
        }
        let id = self.module.functions.push(short);
        self.known.insert(id);
        if method.is_none() {
            self.module.twins.insert(id, target);
            if self.thread_functions.contains(&target) {
                self.thread_functions.insert(id);
            }
        }
        self.filled.push(Filled {
            id,
            target,
            given: given.to_vec(),
            method,
        });
        id
    }

    /// Give a function with default values the ones that a call runs which leaves the last values out.
    pub(super) fn shorten(&mut self, target: FnId) {
        let Some(defaults) = self.defaults(target) else {
            return;
        };
        let file = &self.res.files[defaults.file];
        let has = |&&one: &&NodeId| default_value(file, one).is_some();
        let count = defaults.parameters.len();
        let least = count - defaults.parameters.iter().rev().take_while(has).count();
        let all = (least..count).map(|count| {
            let given: Vec<usize> = (0..count).collect();
            self.filled(target, &given, None)
        });
        let all: Vec<FnId> = all.collect();
        if !all.is_empty() {
            self.module.shorter.insert(target, all);
        }
    }

    /// Write the bodies. A default value can need further functions.
    pub(super) fn fill(&mut self) -> Result<()> {
        let mut at = 0;
        while let Some(one) = self.filled.get(at).cloned() {
            self.fill_one(one)?;
            at += 1;
        }
        Ok(())
    }

    fn fill_one(&mut self, one: Filled) -> Result<()> {
        let Filled {
            id,
            target,
            given,
            method,
        } = one;
        let defaults = self.defaults(target).ok_or("missing default value")?;
        let f = &self.module.functions[target];
        let (types, span, result, source) = (f.params.clone(), f.span, f.result, f.source);
        let captures = f.captures.clone();
        let signature = self.module.functions[id].clone();
        let result = if method.is_some() {
            signature.result
        } else {
            result
        };
        let file = &self.res.files[defaults.file];
        let mut builder = Builder::new(signature)?;
        // An error at run time names the function that is there. The one with the values can be in another file.
        builder.only = (defaults.replaced || defaults.file != source.0 as usize).then_some(span);
        let params = builder.function().blocks[Block(0)].params.clone();
        let inherits = method.is_none() && self.inherited_receiver(id).is_some();
        let own_cell = match &method {
            Some((class, _)) => {
                let ty = Type::Class(*class);
                Some(self.module.cells.push(Storage {
                    owner: id,
                    ty,
                    mutable: false,
                }))
            }
            None => self.extension_receivers.get(&target).copied(),
        };
        let mut body = Body {
            implicit: None,
            receiver_cell: params.last().copied().filter(|_| inherits),
            receivers: vec![],
            cx: self,
            file,
            index: defaults.file,
            id,
            builder,
            current: Some(Block(0)),
            locals: BTreeMap::new(),
            loops: vec![],
            result: Some(result),
            present: BTreeMap::new(),
            tuples: BTreeMap::new(),
        };
        let receiver = own_cell.map(|_| params[given.len()]);
        // A cell is only made for default values that ask the object for something.
        let missing = (0..defaults.parameters.len()).filter(|at| !given.contains(at));
        let asks = missing
            .filter_map(|at| default_value(file, defaults.parameters[at]))
            .any(|value| body.uses_this(value));
        if let (Some(cell), Some(receiver)) = (own_cell.filter(|_| asks), receiver) {
            body.receiver_cell =
                Some(body.emit(Op::NewCell(cell), &[receiver], Type::Cell(cell), span)?);
        }
        body.record_receiver()?;
        let cells = params[params.len() - captures.len().min(params.len())..].to_vec();
        if method.is_none() && !defaults.replaced {
            let frame = &body.cx.res.frames[target.0 as usize];
            let outer = frame
                .captures
                .iter()
                .filter(|c| !body.cx.needs_no_cell(c.origin));
            let outer: Vec<Slot> = outer.map(|c| c.origin).collect();
            for (slot, &cell) in outer.into_iter().zip(&cells) {
                body.locals.insert(slot, Place::Cell(cell));
                body.record_local(slot, cell)?;
            }
        }
        // Values that are there show up in a debugger before the others are worked out.
        for (&at, &value) in given.iter().zip(&params) {
            body.take(&defaults, at, value)?;
        }
        let mut values = Args::new();
        for (at, &parameter) in defaults.parameters.iter().enumerate() {
            if let Some(place) = given.iter().position(|&one| one == at) {
                values.push(params[place]);
                continue;
            }
            let default = default_value(file, parameter).ok_or("missing default value")?;
            body.within_reach(default)?;
            let at_default = file.ast.nodes[default].span;
            let value = body.lent(default, Some(types[at]), (defaults.file, parameter))?;
            let value = body.coerce(value, types[at], at_default)?;
            body.take(&defaults, at, value)?;
            values.push(value);
        }
        let callee = match method {
            Some((_, name)) => {
                let object = body.coerce(
                    receiver.ok_or("missing class receiver")?,
                    Type::Dynamic,
                    span,
                )?;
                for value in &mut values {
                    *value = body.coerce(*value, Type::Dynamic, span)?;
                }
                Some((
                    Op::CallDyn,
                    body.emit(Op::Member(name), &[object], Type::Dynamic, span)?,
                ))
            }
            None if captures.is_empty() => {
                values.extend(receiver);
                Some((
                    Op::Call,
                    body.emit(Op::Function(target), &[], Type::Func(target), span)?,
                ))
            }
            // It has the variables of the other one, so no closure has to be made to call it.
            None => None,
        };
        let value = match callee {
            Some((op, callee)) => {
                values.insert(0, callee);
                body.emit(op, &values, result, span)?
            }
            None => {
                values.extend(cells);
                body.emit(Op::CallStatic { target }, &values, result, span)?
            }
        };
        body.ret((result != Type::Unit).then_some(value), span)?;
        self.module.functions[id] = body.finish()?;
        Ok(())
    }
}

impl Body<'_, '_, '_> {
    fn uses_this(&self, value: NodeId) -> bool {
        let nodes = &self.file.ast.nodes;
        let mut open = vec![value];
        while let Some(id) = open.pop() {
            let member = self
                .cx
                .refs
                .get(&(self.index, id))
                .is_some_and(|&slot| self.cx.class_member(slot).is_some());
            if member || nodes[id].span.text(self.file.source) == Some("this") {
                return true;
            }
            open.extend(&nodes[id].children);
        }
        false
    }

    /// Let the parameter at `at` have a value, for the default values behind it.
    fn take(&mut self, defaults: &Defaults, at: usize, value: Value) -> Result<()> {
        let slot = self.cx.slots[&(defaults.file, defaults.parameters[at])];
        let var = self.builder.var(self.builder.ty(value)?);
        self.builder.write(self.here()?, var, value)?;
        self.locals.insert(slot, Place::Ssa(var));
        self.record_local(slot, value)
    }

    /// What a call runs that gives `target` the values at `places`.
    pub(super) fn with_defaults(
        &mut self,
        target: FnId,
        mut places: Vec<usize>,
        s: Span,
    ) -> Result<FnId> {
        if places.len() == self.cx.module.functions[target].params.len() {
            return Ok(target);
        }
        places.sort_unstable();
        self.lacks_nothing(target, &places, s)?;
        Ok(self.cx.filled(target, &places, None))
    }

    fn lacks_nothing(&mut self, target: FnId, places: &[usize], s: Span) -> Result<()> {
        let Some(name) = self.cx.lacking(target, places) else {
            return Ok(());
        };
        let function = self.cx.module.functions[target].name.clone();
        let of = if function.starts_with('<') {
            "The function".to_owned()
        } else {
            format!("'{function}'")
        };
        self.refuse(s, format!("{of} needs a value for '{name}'."))
    }

    /// A call of a function inside of another one. It has the variables around it, and finds what works the default
    /// values out by the number of values.
    pub(super) fn call_short(
        &mut self,
        callee: Value,
        short: FnId,
        values: Vec<Option<Value>>,
        s: Span,
    ) -> Result<Value> {
        if let Some(at) = values.iter().position(Option::is_none) {
            let Type::Func(target) = self.builder.ty(callee)? else {
                return Err("non-callable value");
            };
            let name = self.parameter_names(target).swap_remove(at);
            let message = format!(
                "Write a value for '{name}' too. Only a function outside of others can do without one in the middle."
            );
            return self.refuse(s, message);
        }
        let mut args = Args::new();
        args.push(self.coerce(callee, Type::Dynamic, s)?);
        for value in values.into_iter().flatten() {
            args.push(self.coerce(value, Type::Dynamic, s)?);
        }
        let result = self.cx.module.functions[short].result;
        let value = self.emit(Op::CallDyn, &args, Type::Dynamic, s)?;
        match result {
            Type::Unit => Ok(value),
            result => self.coerce(value, result, s),
        }
    }

    /// The same for a method, whose object knows which function it is. The last values can be missing in any call. If
    /// one before them is, a function of its own works it out and asks the object after that.
    pub(super) fn asked(
        &mut self,
        callee: Value,
        method: &classes::Takes,
        mut places: Vec<usize>,
        values: &mut Vec<Option<Value>>,
        s: Span,
    ) -> Result<Option<Value>> {
        places.sort_unstable();
        self.lacks_nothing(method.target, &places, s)?;
        if values.iter().all(Option::is_some) {
            return Ok(None);
        }
        let Some((Op::Member(name), args)) = self.builder.made(callee) else {
            return Err("missing class receiver");
        };
        let (name, object) = (name.clone(), args[0]);
        let short = self
            .cx
            .filled(method.target, &places, Some((method.class, name)));
        let types = self.cx.module.functions[short].params.clone();
        values.retain(Option::is_some);
        for (value, &ty) in values.iter_mut().zip(&types) {
            *value = value.map(|value| self.coerce(value, ty, s)).transpose()?;
        }
        values.push(Some(self.coerce(object, Type::Class(method.class), s)?));
        self.emit(Op::Function(short), &[], Type::Func(short), s)
            .map(Some)
    }

    /// A function that replaces another one doesn't have the variables around that one, and one that asks an object
    /// for its function has none at all.
    fn within_reach(&mut self, default: NodeId) -> Result<()> {
        let nodes = &self.file.ast.nodes;
        let mut open = vec![default];
        while let Some(id) = open.pop() {
            open.extend(&nodes[id].children);
            let Some(&slot) = self.cx.refs.get(&(self.index, id)) else {
                continue;
            };
            let known = self.locals.contains_key(&slot)
                || self.cx.functions.contains_key(&slot)
                || self.cx.globals.contains_key(&slot)
                || self.cx.needs_no_cell(slot);
            if !known {
                let name = nodes[id].span.text(self.file.source).unwrap_or_default();
                let message = format!(
                    "Classes that build on this one don't know '{name}', so a default value can't use it. \
                     Keep it in a field of the class."
                );
                return self.refuse(nodes[id].span, message);
            }
        }
        Ok(())
    }
}
