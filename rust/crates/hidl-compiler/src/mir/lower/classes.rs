use super::*;
use crate::gameplay::Lifecycle;

pub(super) fn is_behaviour(file: &File<'_>, id: NodeId) -> bool {
    file.ast.nodes[id]
        .operator
        .and_then(|s| s.text(file.source))
        == Some("behaviour")
}

/// Slots a behaviour has besides what its declaration lists: the hooks and what
/// the host gives it.
pub(super) const HIDDEN: [&str; 2] = ["$hidl.lifecycle", "$hidl.world"];

/// Whether a behaviour's field keeps its declared type. Lists, maps, records
/// and measures stay `dynamic`, with the checks they make themselves.
pub(super) fn fixed(ty: Type) -> bool {
    ty.number()
        || ty.is_vec()
        || matches!(
            ty,
            Type::Bool | Type::Str | Type::Quat | Type::Mat4 | Type::Class(_) | Type::Enum(_)
        )
}

/// Whether a function is `on tick` or `on fixed_tick`.
pub(super) fn is_tick(file: &File<'_>, id: NodeId) -> bool {
    let node = &file.ast.nodes[id];
    node.operator.and_then(|s| s.text(file.source)) == Some("on")
        && matches!(
            node.name
                .and_then(|s| s.text(file.source))
                .and_then(Lifecycle::from_name),
            Some(Lifecycle::Tick | Lifecycle::FixedTick)
        )
}

/// A parameter of the function a call goes to.
pub(super) struct Taken {
    pub name: String,
    /// Its type, if that is a float.
    pub float: Option<Type>,
}

pub(super) fn parameter_name(file: &File<'_>, parameter: NodeId) -> String {
    let name = file.ast.nodes[parameter].name.and_then(|name| name.text(file.source));
    name.unwrap_or_default().to_owned()
}

pub(super) fn parameters(file: &File<'_>, id: NodeId) -> Vec<NodeId> {
    file.ast.nodes[id]
        .children
        .iter()
        .copied()
        .filter(|&node| file.ast.nodes[node].kind == N::Parameter)
        .collect()
}

pub(super) fn default_value(file: &File<'_>, id: NodeId) -> Option<NodeId> {
    file.ast.nodes[id]
        .children
        .iter()
        .copied()
        .find(|&node| !matches!(file.ast.nodes[node].kind, N::Type | N::Annotation))
}

impl Context<'_, '_> {
    pub(super) fn class_member(&self, slot: Slot) -> Option<(String, N)> {
        let frame = &self.res.frames[slot.frame];
        let file = &self.res.files[frame.file];
        let binding = &frame.slots[slot.index];
        let kind = file.ast.nodes[binding.node].kind;
        (file.ast.nodes[frame.owner].kind == N::Class
            && matches!(
                kind,
                N::Var | N::Let | N::Const | N::Field | N::Function | N::Event
            ))
        .then(|| (binding.name.clone(), kind))
    }

    /// Whether a function reads this without capturing it. Members come from the instance, and there are no type
    /// parameters once the program runs.
    pub(super) fn needs_no_cell(&self, slot: Slot) -> bool {
        let frame = &self.res.frames[slot.frame];
        let node = frame.slots[slot.index].node;
        self.class_member(slot).is_some()
            || self.res.files[frame.file].ast.nodes[node].kind == N::TypeParameter
    }

    pub(super) fn link_class_extensions(&mut self) {
        for (file, source) in self.res.files.iter().enumerate() {
            let nodes = &source.ast.nodes;
            for extension in nodes.iter().filter(|node| node.kind == N::Extend) {
                let Some(&ty) = extension
                    .children
                    .iter()
                    .find(|&&id| nodes[id].kind == N::Type)
                else {
                    continue;
                };
                let Some(&path) = nodes[ty].children.first() else {
                    continue;
                };
                let Some(class) = self
                    .refs
                    .get(&(file, path))
                    .and_then(|slot| self.functions.get(slot))
                    .copied()
                else {
                    continue;
                };
                if !self.class_cells.contains_key(&class) {
                    continue;
                }
                for &method in &extension.children {
                    if let Some(&function) = self.owners.get(&(file, method)) {
                        self.module.functions[function].parent = None;
                        self.module.functions[function].params.push(Type::Dynamic);
                        let cell = self.module.cells.push(Storage {
                            owner: function,
                            ty: Type::Dynamic,
                            mutable: false,
                        });
                        self.extension_receivers.insert(function, cell);
                        self.extensions.entry(class).or_default().push(function);
                    }
                }
            }
        }
    }

    pub(super) fn inherited_receiver(&self, function: FnId) -> Option<Cell> {
        let mut parent = self.module.functions[function].parent;
        while let Some(id) = parent {
            if let Some(&cell) = self
                .class_cells
                .get(&id)
                .or_else(|| self.extension_receivers.get(&id))
            {
                return Some(cell);
            }
            parent = self.module.functions[id].parent;
        }
        None
    }
}

impl Body<'_, '_, '_> {
    pub(super) fn this_value(&mut self, span: Span) -> Result<Value> {
        let cell = self.receiver_cell.ok_or("missing class receiver")?;
        let Type::Cell(cid) = self.builder.ty(cell)? else {
            return Err("invalid class receiver cell");
        };
        let ty = self.cx.module.cells[cid].ty;
        self.emit(Op::ReadCell, &[cell], ty, span)
    }

    /// Whether this code belongs to a behaviour.
    pub(super) fn behaves(&self) -> bool {
        self.receiver_cell
            .and_then(|cell| self.builder.ty(cell).ok())
            .is_some_and(|ty| {
                matches!(ty, Type::Cell(cell)
                    if matches!(self.cx.module.cells[cell].ty, Type::Class(id)
                        if self.cx.behaviours.contains(&id)))
            })
    }

    /// The declared type of `this.name`, in a behaviour.
    pub(super) fn own_field(&self, name: &str) -> Option<Type> {
        let Type::Cell(cell) = self.builder.ty(self.receiver_cell?).ok()? else {
            return None;
        };
        let Type::Class(id) = self.cx.module.cells[cell].ty else {
            return None;
        };
        self.cx
            .behaviours
            .contains(&id)
            .then(|| self.cx.class_field_slot(id, name))?
            .map(|(_, ty)| ty)
    }

    /// The parameters of a method, and which of them are floats.
    pub(super) fn method_takes(&mut self, class: u32, name: &str) -> Option<Vec<Taken>> {
        let (&(index, node), _) = self.cx.class_ids.iter().find(|(_, id)| **id == class)?;
        let file = &self.cx.res.files[index];
        let nodes = &file.ast.nodes;
        let named = |&id: &NodeId| {
            nodes[id].kind == N::Function && nodes[id].name.and_then(|s| s.text(file.source)) == Some(name)
        };
        let method = nodes[node].children.iter().copied().find(named)?;
        let taken = parameters(file, method).into_iter().map(|parameter| {
            let ty = annotation(&mut self.cx.module, self.cx.shapes, &self.cx.items, index, file, parameter);
            let float = ty.ok().flatten().filter(|ty| matches!(ty, Type::F32 | Type::F64));
            Taken { name: parameter_name(file, parameter), float }
        });
        Some(taken.collect())
    }

    /// The same of a method of this class, if that is what `id` names.
    pub(super) fn own_method(&mut self, id: NodeId) -> Option<Vec<Taken>> {
        let n = &self.file.ast.nodes[id];
        let this = |id: NodeId| self.file.ast.nodes[id].span.text(self.file.source) == Some("this");
        let name = match n.kind {
            N::Name => self.target(id).ok().and_then(|slot| self.cx.class_member(slot)).map(|(name, _)| name),
            N::Member if this(n.children[0]) => n.name.and_then(|s| s.text(self.file.source)).map(str::to_owned),
            _ => None,
        };
        let cell = self.receiver_cell.and_then(|cell| self.builder.ty(cell).ok());
        match (name, cell) {
            (Some(name), Some(Type::Cell(cell))) => match self.cx.module.cells[cell].ty {
                Type::Class(class) => self.method_takes(class, &name),
                _ => None,
            },
            _ => None,
        }
    }

    /// The length of the tick as the host passed it, if that is all `id` names.
    /// A host may count in whole ticks, which an `int` field can add up.
    fn host_ticks(&self, id: NodeId) -> Result<Option<Value>> {
        let Ok(slot) = self.target(id) else {
            return Ok(None);
        };
        let frame = &self.cx.res.frames[slot.frame];
        if slot.frame != self.id.0 as usize || !is_tick(self.file, frame.owner) {
            return Ok(None);
        }
        let node = self.cx.res.binding(slot).node;
        let index = parameters(self.file, frame.owner).iter().position(|&p| p == node);
        Ok(index.and_then(|index| {
            let raw = *self.builder.function().blocks[Block(0)].params.get(index)?;
            (self.builder.ty(raw).ok()? == Type::Dynamic).then_some(raw)
        }))
    }

    /// `value` as a behaviour's field of type `ty` keeps it. Any number fits a
    /// float field, as it does when the host sets one.
    fn keep(&mut self, value: Value, ty: Type, span: Span) -> Result<Value> {
        let from = self.builder.ty(value)?;
        if from != ty
            && matches!(ty, Type::F32 | Type::F64)
            && (from.number() || from == Type::Dynamic)
        {
            return self.emit(Op::CastNum, &[value], ty, span);
        }
        self.coerce(value, ty, span)
    }

    pub(super) fn call_class(
        &mut self,
        class: FnId,
        callee: Value,
        actual: &[NodeId],
        span: Span,
    ) -> Result<Value> {
        let frame = &self.cx.res.frames[class.0 as usize];
        let file = &self.cx.res.files[frame.file];
        let params = parameters(file, frame.owner);
        if actual.len() > params.len() {
            return Err("wrong constructor argument count");
        }
        // `Foe(3)` gives the parameters in order and `Foe(hp: 3)` by name.
        let mut given = vec![None; params.len()];
        for (index, &id) in actual.iter().enumerate() {
            let arg = &self.file.ast.nodes[id];
            if arg.children.len() != 1 {
                return Err("wrong constructor argument count");
            }
            let place = match arg.name.and_then(|name| name.text(self.file.source)) {
                Some(name) => {
                    let named = |&parameter: &NodeId| {
                        file.ast.nodes[parameter].name.and_then(|n| n.text(file.source))
                            == Some(name)
                    };
                    let Some(place) = params.iter().position(named) else {
                        return self.refuse(arg.span, format!("There is no parameter '{name}'."));
                    };
                    place
                }
                None if actual[..index].iter().any(|&a| self.file.ast.nodes[a].name.is_some()) => {
                    return self.refuse(
                        arg.span,
                        "Arguments without a name go before those with one.".into(),
                    );
                }
                None => index,
            };
            if given[place].replace(id).is_some() {
                return self.refuse(arg.span, "This parameter already has a value.".into());
            }
        }
        let mut args = Args::new();
        args.push(callee);
        for (index, &parameter) in params.iter().enumerate() {
            let value = if let Some(id) = given[index] {
                let arg = &self.file.ast.nodes[id];
                let ty = annotation(
                    &mut self.cx.module,
                    self.cx.shapes,
                    &self.cx.items,
                    frame.file,
                    file,
                    parameter,
                )?;
                let value = self.expr(arg.children[0], ty)?;
                self.coerce(value, Type::Dynamic, arg.span)?
            } else if default_value(file, parameter).is_some() {
                let null = self.emit(Op::Null, &[], Type::Null, span)?;
                self.coerce(null, Type::Dynamic, span)?
            } else {
                return Err("missing required constructor argument");
            };
            args.push(value);
        }
        for (index, &parameter) in params.iter().enumerate() {
            if default_value(file, parameter).is_some() {
                args.push(self.emit(Op::Bool(given[index].is_some()), &[], Type::Bool, span)?);
            }
        }
        if is_behaviour(file, frame.owner) {
            let null = self.emit(Op::Null, &[], Type::Null, span)?;
            args.push(self.coerce(null, Type::Dynamic, span)?);
        }
        let result_ty = self.cx.module.functions[class].result;
        self.emit(Op::Call, &args, result_ty, span)
    }

    pub(super) fn class_body(&mut self, id: NodeId, args: &[Value]) -> Result<Value> {
        let ast = &self.file.ast;
        let span = ast.nodes[id].span;
        let cell = self.cx.class_cells[&self.id];
        let cell_ty = self.cx.module.cells[cell].ty;
        // A typed instance starts with every declared slot in layout order.
        let typed_this = self.emit(Op::Object, &[], cell_ty, span)?;
        let object = self.coerce(typed_this, Type::Dynamic, span)?;
        self.receiver_cell = Some(self.emit(
            Op::NewCell(cell),
            &[typed_this],
            Type::Cell(cell),
            span,
        )?);
        self.record_receiver()?;
        let behaviour = is_behaviour(self.file, id);
        if behaviour {
            let empty = self.emit(Op::Null, &[], Type::Null, span)?;
            self.put_case_field(object, "$hidl.lifecycle".into(), empty, span)?;
            self.put_case_field(object, "$hidl.world".into(), args[args.len() - 1], span)?;
        }
        let mut hooks = [None; Lifecycle::COUNT];
        let params = parameters(self.file, id);
        let mut flags = args[params.len()..].iter().copied();
        let mut parts = vec![];
        let mut defaults = params.len()..;
        for (input, (&parameter, &raw)) in params.iter().zip(args).enumerate() {
            let arg = &ast.nodes[parameter];
            let start = self.position()?;
            let ty = annotation(
                &mut self.cx.module,
                self.cx.shapes,
                &self.cx.items,
                self.index,
                self.file,
                parameter,
            )?
            .unwrap_or(Type::Dynamic);
            let value = if let Some(default) = default_value(self.file, parameter) {
                let provided = self.builder.block();
                let omitted = self.builder.block();
                let join = self.builder.block();
                let value = self.builder.param(join, ty)?;
                self.branch(
                    flags.next().ok_or("missing constructor presence flag")?,
                    provided,
                    omitted,
                    arg.span,
                )?;
                self.enter(provided)?;
                let supplied = self.coerce(raw, ty, arg.span)?;
                self.jump(join, &[supplied], arg.span)?;
                self.enter(omitted)?;
                let supplied = self.expr(default, Some(ty))?;
                self.jump(join, &[supplied], arg.span)?;
                self.enter(join)?;
                value
            } else {
                self.coerce(raw, ty, arg.span)?
            };
            let slot = self.cx.slots[&(self.index, parameter)];
            self.bind(slot, value, arg.span)?;
            if behaviour {
                let key = arg
                    .name
                    .and_then(|s| s.text(self.file.source))
                    .ok_or("missing parameter name")?;
                self.put_case_field(object, key.into(), value, arg.span)?;
            }
            let flag = default_value(self.file, parameter).and_then(|_| defaults.next());
            parts.push(self.part(parameter, PartKind::Parameter(input, flag), start)?);
        }
        for &id in &ast.nodes[id].children {
            let member = &ast.nodes[id];
            if !matches!(member.kind, N::Field | N::Let | N::Var | N::Const) {
                continue;
            }
            let name = member
                .name
                .and_then(|s| s.text(self.file.source))
                .ok_or("missing field name")?;
            let start = self.position()?;
            let ty = annotation(
                &mut self.cx.module,
                self.cx.shapes,
                &self.cx.items,
                self.index,
                self.file,
                id,
            )?;
            let value = if let Some(init) = default_value(self.file, id) {
                self.expr(init, ty)?
            } else {
                self.emit(Op::Null, &[], Type::Null, member.span)?
            };
            self.put_case_field(object, name.into(), value, member.span)?;
            parts.push(self.part(id, PartKind::Field, start)?);
        }
        for &id in &ast.nodes[id].children {
            let member = &ast.nodes[id];
            let Some(name) = member.name.and_then(|s| s.text(self.file.source)) else {
                continue;
            };
            let start = self.position()?;
            match member.kind {
                N::Function
                    if member.children.last().is_some_and(|&last| {
                        !matches!(
                            ast.nodes[last].kind,
                            N::Type | N::Annotation | N::Parameter | N::TypeParameter
                        )
                    }) =>
                {
                    let method = self.closure(id, member.span)?;
                    if let Some(&cid) = self.cx.class_fn_to_id.get(&self.id)
                        && let Some(&method_fn) = self.cx.owners.get(&(self.index, id))
                    {
                        let methods = &mut self.cx.module.classes[cid as usize].methods;
                        if !methods.iter().any(|(m, _)| m == name) {
                            methods.push((name.to_owned(), method_fn));
                        }
                    }
                    self.put_case_field(object, name.into(), method, member.span)?;
                    if member.operator.and_then(|op| op.text(self.file.source)) == Some("on")
                        && let Some(hook) = Lifecycle::from_name(name)
                    {
                        hooks[hook as usize] =
                            Some(self.coerce(method, Type::Dynamic, member.span)?);
                    }
                    parts.push(self.part(id, PartKind::Method, start)?);
                }
                N::Event => {
                    self.install_event(object, name, id, member.span)?;
                    parts.push(self.part(id, PartKind::Event, start)?);
                }
                _ => {}
            }
        }
        for method in self
            .cx
            .extensions
            .get(&self.id)
            .cloned()
            .unwrap_or_default()
        {
            let name = self.cx.module.functions[method].name.clone();
            let present = ast.nodes[id].children.iter().any(|&child| {
                ast.nodes[child].name.and_then(|s| s.text(self.file.source)) == Some(&name)
            });
            if !present {
                let start = self.position()?;
                let closure = self.extension_method(method, &name, span)?;
                self.put_case_field(object, name.clone(), closure, span)?;
                let (kind, end) = (PartKind::Method, self.position()?);
                parts.push(Part { name, kind, span, start, end });
            }
        }
        if behaviour {
            let null = self.emit(Op::Null, &[], Type::Null, span)?;
            let null = self.coerce(null, Type::Dynamic, span)?;
            let hooks: Args = hooks.into_iter().map(|h| h.unwrap_or(null)).collect();
            let table = self.emit(Op::List, &hooks, Type::Dynamic, span)?;
            self.put_case_field(object, "$hidl.lifecycle".into(), table, span)?;
        }
        if let Some(&class) = self.cx.class_fn_to_id.get(&self.id) {
            let make = self.id;
            self.cx.constructors.push(Constructor { make, class, behaviour, parts });
        }
        Ok(typed_this)
    }

    /// What was written since `start` for a member of the class.
    fn part(&self, member: NodeId, kind: PartKind, start: (Block, usize)) -> Result<Part> {
        let node = &self.file.ast.nodes[member];
        let name = node.name.and_then(|name| name.text(self.file.source));
        let name = name.ok_or("missing member name")?.to_owned();
        Ok(Part { name, kind, span: node.span, start, end: self.position()? })
    }

    fn extension_method(&mut self, target: FnId, name: &str, span: Span) -> Result<Value> {
        self.cx.compile(target)?;
        let method = &self.cx.module.functions[target];
        let mut wrapper =
            Function::new(format!("extension {name}"), Source(self.index as u32), span);
        wrapper.parent = Some(self.id);
        wrapper.params = method.params[..method.params.len() - 1].to_vec();
        wrapper.result = method.result;
        let receiver_ty = method.params.last().copied().unwrap_or(Type::Dynamic);
        let cell = self.cx.class_cells[&self.id];
        wrapper.captures.push(cell);
        let function = self.cx.module.functions.next_key();
        let result = wrapper.result;
        let builder = Builder::new(wrapper)?;
        let params = builder.function().blocks[Block(0)].params.clone();
        let mut dispatch = Body {
            implicit: None,
            receiver_cell: params.last().copied(),
            receivers: vec![],
            cx: self.cx,
            file: self.file,
            index: self.index,
            id: function,
            builder,
            current: Some(Block(0)),
            locals: BTreeMap::new(),
            loops: vec![],
            result: Some(result),
            present: BTreeMap::new(),
            tuples: BTreeMap::new(),
        };
        let receiver = dispatch.this_value(span)?;
        let receiver = dispatch.coerce(receiver, receiver_ty, span)?;
        let method = dispatch.emit(Op::Function(target), &[], Type::Func(target), span)?;
        let mut args = Args::new();
        args.push(method);
        args.extend(params[..params.len() - 1].iter().copied());
        args.push(receiver);
        let value = dispatch.emit(Op::Call, &args, result, span)?;
        dispatch.ret((result != Type::Unit).then_some(value), span)?;
        let wrapper = dispatch.builder.finish()?;
        self.cx.module.functions.push(wrapper);
        let receiver = self.receiver_cell.ok_or("missing extension receiver")?;
        self.emit(
            Op::Closure(function),
            &[receiver],
            Type::Func(function),
            span,
        )
    }

    /// Takes the newest of the handlers in `list` away that is `value`, and goes on in `after` if none is.
    fn unsubscribe(&mut self, list: Value, value: Value, after: Block, span: Span) -> Result<()> {
        let length = self.emit(Op::Member("len".into()), &[list], Type::Dynamic, span)?;
        let length = self.coerce(length, Type::Int, span)?;
        let [header, body, found, again] = std::array::from_fn(|_| self.builder.block());
        let left = self.builder.param(header, Type::Int)?;
        self.jump(header, &[length], span)?;
        // The way back is not known yet, and nothing in the loop reads a variable.
        self.current = Some(header);
        let zero = self.emit(Op::Int(0), &[], Type::Int, span)?;
        let more = self.binary(">", left, zero, span)?;
        self.branch(more, body, after, span)?;
        self.enter(body)?;
        let one = self.emit(Op::Int(1), &[], Type::Int, span)?;
        let index = self.binary("-", left, one, span)?;
        let place = self.coerce(index, Type::Dynamic, span)?;
        let handler = self.emit(Op::Index, &[list, place], Type::Dynamic, span)?;
        let same = self.binary("==", handler, value, span)?;
        self.branch(same, found, again, span)?;
        self.enter(again)?;
        self.jump(header, &[index], span)?;
        self.builder.seal(header)?;
        self.enter(found)?;
        let remove = self.emit(Op::Member("remove".into()), &[list], Type::Dynamic, span)?;
        self.emit(Op::CallDyn, &[remove, place], Type::Dynamic, span)?;
        Ok(())
    }

    fn install_event(&mut self, object: Value, name: &str, id: NodeId, span: Span) -> Result<()> {
        let mut function = Function::new(format!("event {name}"), Source(self.index as u32), span);
        function.parent = Some(self.id);
        function
            .params
            .resize(parameters(self.file, id).len(), Type::Dynamic);
        let arity = function.params.len();
        let list = self.emit(Op::List, &[], Type::Dynamic, span)?;
        let cell = self.cx.module.cells.push(Storage {
            owner: self.id,
            ty: Type::Dynamic,
            mutable: false,
        });
        let handle = self.emit(Op::NewCell(cell), &[list], Type::Cell(cell), span)?;
        function.captures.push(cell);
        let event = self.cx.module.functions.push(function.clone());
        let builder = Builder::new(function)?;
        let mut dispatch = Body {
            implicit: None,
            receiver_cell: None,
            receivers: vec![],
            cx: self.cx,
            file: self.file,
            index: self.index,
            id: event,
            builder,
            current: Some(Block(0)),
            locals: BTreeMap::new(),
            loops: vec![],
            result: Some(Type::Unit),
            present: BTreeMap::new(),
            tuples: BTreeMap::new(),
        };
        let params = dispatch.builder.function().blocks[Block(0)].params.clone();
        let handlers = dispatch.emit(Op::ReadCell, &[params[arity]], Type::Dynamic, span)?;
        // A handler can add or take away others, which counts from the next time on.
        let whole = Op::Slice { lower_end: false, upper_end: false };
        let open = dispatch.emit(Op::Null, &[], Type::Null, span)?;
        let handlers = dispatch.emit(whole, &[handlers, open, open], Type::Dynamic, span)?;
        let length = dispatch.emit(Op::Member("len".into()), &[handlers], Type::Dynamic, span)?;
        let length = dispatch.coerce(length, Type::Int, span)?;
        let start = dispatch.emit(Op::Int(0), &[], Type::Int, span)?;
        let header = dispatch.builder.block();
        let body = dispatch.builder.block();
        let done = dispatch.builder.block();
        let index = dispatch.builder.param(header, Type::Int)?;
        dispatch.jump(header, &[start], span)?;
        // The loop back edge is not known yet; this block only uses explicit SSA parameters.
        dispatch.current = Some(header);
        let condition = dispatch.binary("<", index, length, span)?;
        dispatch.branch(condition, body, done, span)?;
        dispatch.enter(body)?;
        let offset = dispatch.coerce(index, Type::Dynamic, span)?;
        let callee = dispatch.emit(Op::Index, &[handlers, offset], Type::Dynamic, span)?;
        let mut args = Args::new();
        args.push(callee);
        args.extend(params.iter().take(arity).copied());
        dispatch.emit(Op::CallDyn, &args, Type::Dynamic, span)?;
        let one = dispatch.emit(Op::Int(1), &[], Type::Int, span)?;
        let next = dispatch.binary("+", index, one, span)?;
        dispatch.jump(header, &[next], span)?;
        dispatch.builder.seal(header)?;
        dispatch.enter(done)?;
        dispatch.ret(None, span)?;
        self.cx.module.functions[event] = dispatch.builder.finish()?;

        self.put_case_field(object, format!("$hidl.event.{name}"), list, span)?;
        let callable = self.emit(Op::Closure(event), &[handle], Type::Func(event), span)?;
        self.put_case_field(object, name.into(), callable, span)
    }

    pub(super) fn assign_member(
        &mut self,
        lhs: NodeId,
        rhs: NodeId,
        op: Span,
        span: Span,
    ) -> Result<()> {
        let member = &self.file.ast.nodes[lhs];
        let name = member
            .name
            .and_then(|span| span.text(self.file.source))
            .ok_or("missing member name")?;
        let receiver = self.expr(member.children[0], None)?;
        let ty = self.builder.ty(receiver)?;
        self.known_member(ty, member)?;
        if matches!(ty, Type::Record(_)) {
            let text = |span: Span| span.text(self.file.source).unwrap_or("");
            let (of, value) = (
                text(self.file.ast.nodes[member.children[0]].span),
                text(self.file.ast.nodes[rhs].span),
            );
            let value = match text(op) {
                "=" => value.to_owned(),
                op => format!("{of}.{name} {} {value}", &op[..1]),
            };
            let new = format!("{of} = {of} with {{ {name}: {value} }}");
            let message = format!(
                "The fields of a struct can't be changed. Make a new one with `{new}`."
            );
            self.cx.suggestion = Some(new);
            return self.refuse(span, message);
        }
        if let Some(lanes) = ty.vec_lanes() {
            let text = |id: NodeId| self.file.ast.nodes[id].span.text(self.file.source).unwrap_or("");
            let (of, value) = (text(member.children[0]), text(rhs));
            let sign = op.text(self.file.source).unwrap_or("=").trim_end_matches('=');
            let each = ["x", "y", "z", "w"][..usize::from(lanes)].iter().map(|&lane| match sign {
                _ if lane != name => format!("{of}.{lane}"),
                "" => value.to_owned(),
                _ => format!("{of}.{lane} {sign} {value}"),
            });
            let new = format!("{of} = vec{lanes}({})", each.collect::<Vec<_>>().join(", "));
            let message = format!("A vector is changed as a whole, with `{new}`.");
            self.cx.suggestion = Some(new);
            return self.refuse(span, message);
        }
        self.assign_object_field(receiver, name, rhs, op, span)
    }

    pub(super) fn assign_object_field(
        &mut self,
        receiver: Value,
        name: &str,
        rhs: NodeId,
        op: Span,
        span: Span,
    ) -> Result<()> {
        let op_str = op
            .text(self.file.source)
            .ok_or("missing assignment operator")?;
        if let Type::Class(cid) = self.builder.ty(receiver)?
            && !self.cx.class_has_event(cid, name)
            && let Some((slot_idx, field_ty)) = self.cx.class_field_slot(cid, name)
        {
            let value = if self.cx.behaviours.contains(&cid) {
                let ticks = if field_ty == Type::Int { self.host_ticks(rhs)? } else { None };
                let mut value = if let Some(ticks) = ticks {
                    ticks
                } else if op_str == "=" && field_ty == Type::Dynamic
                    && let Some(node) = self.field_node(cid, name)
                {
                    self.lent(rhs, Some(field_ty), node)?
                } else if op_str == "=" {
                    self.contextual(rhs, Some(field_ty))?
                } else {
                    self.operand(rhs, field_ty)?
                };
                if op_str != "=" {
                    if matches!(field_ty, Type::F32 | Type::F64)
                        && self.builder.ty(value)? == Type::Dynamic
                    {
                        value = self.emit(Op::CastNum, &[value], field_ty, span)?;
                    }
                    let old = self.emit(
                        Op::LoadSlot {
                            class_id: cid,
                            slot: slot_idx,
                        },
                        &[receiver],
                        field_ty,
                        span,
                    )?;
                    value = self.binary(&op_str[..1], old, value, span)?;
                }
                self.keep(value, field_ty, span)?
            } else if op_str == "=" {
                match self.field_node(cid, name) {
                    Some(node) => self.lent(rhs, Some(field_ty), node)?,
                    None => self.expr(rhs, Some(field_ty))?,
                }
            } else {
                let old = self.emit(
                    Op::LoadSlot {
                        class_id: cid,
                        slot: slot_idx,
                    },
                    &[receiver],
                    field_ty,
                    span,
                )?;
                let mut rhs_val = self.operand(rhs, field_ty)?;
                if self.builder.ty(rhs_val)? == Type::Dynamic && field_ty.number() {
                    rhs_val = self.coerce(rhs_val, field_ty, span)?;
                }
                let updated = self.binary(&op_str[..1], old, rhs_val, span)?;
                self.coerce(updated, field_ty, span)?
            };
            self.emit(
                Op::StoreSlot {
                    class_id: cid,
                    slot: slot_idx,
                },
                &[receiver, value],
                Type::Unit,
                span,
            )?;
            return Ok(());
        }
        let receiver = self.coerce(receiver, Type::Dynamic, span)?;
        if op_str == "=" {
            let value = self.handed(rhs)?;
            return self.put_case_field(receiver, name.into(), value, span);
        }
        let value = self.expr(rhs, Some(Type::Dynamic))?;
        let after = if matches!(op_str, "+=" | "-=") {
            let key = format!("$hidl.event.{name}");
            let is_event = self.emit(Op::Has(key.clone()), &[receiver], Type::Bool, span)?;
            let subscribe = self.builder.block();
            let update = self.builder.block();
            let after = self.builder.block();
            self.branch(is_event, subscribe, update, span)?;
            self.enter(subscribe)?;
            let list = self.emit(Op::Member(key), &[receiver], Type::Dynamic, span)?;
            if op_str == "+=" {
                self.emit(Op::Push, &[list, value], Type::Unit, span)?;
            } else {
                self.unsubscribe(list, value, after, span)?;
            }
            self.jump(after, &[], span)?;
            self.enter(update)?;
            Some(after)
        } else {
            None
        };
        let old = self.emit(Op::Member(name.into()), &[receiver], Type::Dynamic, span)?;
        let value = self.binary(&op_str[..1], old, value, span)?;
        self.put_case_field(receiver, name.into(), value, span)?;
        if let Some(after) = after {
            self.jump(after, &[], span)?;
            self.enter(after)?;
        }
        Ok(())
    }
}
