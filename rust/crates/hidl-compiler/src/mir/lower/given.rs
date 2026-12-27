//! Default values of parameters. A call that leaves some out runs a function of its own, which works them out in the
//! order of the parameters and calls the one the script wrote.
use super::classes::{default_value, parameter_name, parameters};
use super::{structs::own_name, *};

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
        let ast = &self.res.files[frame.file].ast;
        // A class works its own out, and a test makes all of its values up.
        if ast.nodes[frame.owner].kind != N::Function || ast.test_name(frame.owner).is_some() {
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
        let empty = |cx: &Self, id: FnId| cx.module.functions[id].blocks.is_empty();
        let (mut at, mut front) = (0, 0);
        loop {
            if let Some(&one) = self.fronts.get(front) {
                if empty(self, one.id()) {
                    self.fill_front(one)?;
                }
                front += 1;
            } else if let Some(one) = self.filled.get(at).cloned() {
                if empty(self, one.id) {
                    self.fill_one(one)?;
                }
                at += 1;
            } else {
                break;
            }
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
        let of_object = method.is_some() || self.extension_receivers.contains_key(&target);
        let this = of_object
            .then_some(given.len())
            .or(inherits.then_some(params.len().wrapping_sub(1)));
        let mut body = Body {
            implicit: None,
            receiver_cell: this.and_then(|at| params.get(at)).copied(),
            receivers: vec![],
            cx: self,
            file,
            index: defaults.file,
            id,
            builder,
            current: Some(Block(0)),
            locals: BTreeMap::new(),
            loops: vec![],
            tries: vec![],
            homes: vec![],
            result: Some(result),
            present: BTreeMap::new(),
            held: BTreeMap::new(),
            tuples: BTreeMap::new(),
            failed: false,
            checks: Default::default(),
            sides: None,
        };
        let receiver = of_object.then(|| params[given.len()]);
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
        // One of a struct gets that behind the others.
        let object = usize::from(self.cx.extension_receivers.contains_key(&target));
        if places.len() + object == self.cx.module.functions[target].params.len() {
            return Ok(target);
        }
        places.sort_unstable();
        self.lacks_nothing(target, &places, s)?;
        Ok(self.cx.filled(target, &places, None))
    }

    /// `callee`, or the function `short` that takes fewer values in its place.
    pub(super) fn beside(&mut self, callee: Value, target: FnId, short: FnId, s: Span) -> Result<Value> {
        if short == target {
            return Ok(callee);
        }
        let ty = Type::Func(short);
        match self.cx.module.functions[short].captures.is_empty() {
            true => self.emit(Op::Function(short), &[], ty, s),
            false => self.emit(Op::Beside(short), &[callee], ty, s),
        }
    }

    /// What `map` and the like call for each item: `callee`, or the function that takes only its first value if the
    /// others have default values.
    pub(super) fn with_first(&mut self, callee: Value, target: FnId, s: Span) -> Result<(Value, FnId)> {
        let is_written = self.cx.res.frames.get(target.0 as usize).is_some();
        let count = self.cx.module.functions[target].params.len();
        if !is_written || count < 2 || self.cx.defaults(target).is_none() || self.cx.lacking(target, &[0]).is_some() {
            return Ok((callee, target));
        }
        let short = self.with_defaults(target, vec![0], s)?;
        Ok((self.beside(callee, target, short, s)?, short))
    }

    fn lacks_nothing(&mut self, target: FnId, places: &[usize], s: Span) -> Result<()> {
        let Some(name) = self.cx.lacking(target, places) else {
            return Ok(());
        };
        let function = own_name(&self.cx.module.functions[target].name).to_owned();
        let of = if function.starts_with('<') {
            "The function".to_owned()
        } else {
            format!("'{function}'")
        };
        self.refuse(s, format!("{of} needs a value for '{name}'."))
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
