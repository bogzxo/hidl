use super::{structs::{member_name, own_name}, *};
use crate::gameplay::Lifecycle;

pub(super) fn is_behaviour(file: &File<'_>, id: NodeId) -> bool {
    file.ast.is_behaviour(id)
}

/// Slots a behaviour has besides what its declaration lists: the hooks and what
/// the host gives it.
pub(super) const HIDDEN: [&str; 2] = ["$hidl.lifecycle", crate::bytecode::WORLD];

/// Whether a behaviour's field keeps its declared type. Lists, maps, records
/// and measures other than an angle stay `dynamic`, with the checks they make themselves.
pub(super) fn fixed(ty: Type) -> bool {
    ty.number()
        || ty.is_vec()
        || matches!(
            ty,
            Type::Bool | Type::Str | Type::Quat | Type::Mat4 | Type::Class(_) | Type::Enum(_) | Type::Measure(Unit::Deg)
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

/// The method a call goes to, or one that replaces it.
pub(super) struct Takes {
    /// The class of the object, as far as it is known.
    pub class: u32,
    pub target: FnId,
    pub parameters: Vec<Taken>,
    /// What it gives back, if that is written down and a number, a text or a `bool`.
    pub gives: Option<Type>,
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
        .find(|&node| !matches!(file.ast.nodes[node].kind, N::Type | N::Limits | N::Annotation))
}

impl Context<'_, '_> {
    pub(super) fn class_member(&self, slot: Slot) -> Option<(String, N)> {
        let frame = &self.res.frames[slot.frame];
        let file = &self.res.files[frame.file];
        let binding = &frame.slots[slot.index];
        let kind = self.res.files[binding.site.file].ast.nodes[binding.node].kind;
        if self.of_struct(slot) {
            return Some((binding.name.clone(), kind));
        }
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
            || self.res.files[frame.slots[slot.index].site.file].ast.nodes[node].kind == N::TypeParameter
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
                let known = self.class_fn_to_id.get(&class).filter(|id| !self.behaviours.contains(id));
                let receiver = known.map_or(Type::Dynamic, |&id| Type::Class(id));
                for &method in &extension.children {
                    if let Some(&function) = self.owners.get(&(file, method)) {
                        let f = &mut self.module.functions[function];
                        f.parent = None;
                        f.params.push(receiver);
                        // The file can have a function of the same name.
                        f.name = member_name(nodes[path].span.text(source.source).unwrap_or(""), &f.name);
                        let cell = self.module.cells.push(Storage {
                            owner: function,
                            ty: receiver,
                            mutable: false,
                        });
                        self.extension_receivers.insert(function, cell);
                        self.extensions.entry(class).or_default().push(function);
                    }
                }
            }
        }
    }

    /// Which functions the classes of the program call with `base.`.
    pub(super) fn find_called(&mut self) {
        let mut called = BTreeSet::new();
        for (&(file, class), &id) in &self.class_ids {
            let Some(base) = self.module.base_of(id) else { continue };
            let f = &self.res.files[file];
            let around = f.ast.nodes[class].span;
            for node in f.ast.nodes.iter().filter(|n| n.kind == N::Member) {
                let of = &f.ast.nodes[node.children[0]];
                let inside = around.start <= node.span.start && node.span.end <= around.end;
                if inside && of.kind == N::Name && of.span.text(f.source) == Some("base")
                    && let Some(name) = node.name.and_then(|s| s.text(f.source))
                    && let Some(has) = self.has_function(base, name)
                {
                    called.insert((has, name.to_owned()));
                }
            }
        }
        self.called = called;
    }

    /// The class at or below `class` that says what this function does.
    pub(super) fn has_function(&self, class: u32, name: &str) -> Option<u32> {
        self.module.line(class).find(|&class| {
            self.class_place(class).is_some_and(|(file, node)| {
                let f = &self.res.files[file];
                let nodes = &f.ast.nodes;
                nodes[node].children.iter().any(|&member| {
                    nodes[member].kind == N::Function
                        && nodes[member].name.and_then(|s| s.text(f.source)) == Some(name)
                        && crate::bases::has_body(&f.ast, member)
                })
            })
        })
    }

    /// Where an object keeps a function that classes above replace and call.
    pub(super) fn base_key(&self, class: u32, name: &str) -> String {
        let depth = self.module.line(class).count();
        format!("$hidl.base.{}{depth}.{name}", self.module.classes[class as usize].name)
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
        let this = self.receiver_cell.ok_or("missing class receiver")?;
        match self.builder.ty(this)? {
            Type::Cell(cell) => self.emit(Op::ReadCell, &[this], self.cx.module.cells[cell].ty, span),
            _ => Ok(this),
        }
    }

    /// The type of `this`.
    pub(super) fn this_type(&self) -> Option<Type> {
        match self.builder.ty(self.receiver_cell?).ok()? {
            Type::Cell(cell) => Some(self.cx.module.cells[cell].ty),
            ty => Some(ty),
        }
    }

    /// Whether this code belongs to a behaviour.
    pub(super) fn behaves(&self) -> bool {
        matches!(self.this_type(), Some(Type::Class(id)) if self.cx.behaviours.contains(&id))
    }

    /// The declared type of `this.name`, in a behaviour.
    pub(super) fn own_field(&self, name: &str) -> Option<Type> {
        let id = match self.this_type()? {
            Type::Class(id) => id,
            of => return self.struct_field(of, name),
        };
        self.cx
            .behaviours
            .contains(&id)
            .then(|| self.cx.class_field_slot(id, name))?
            .map(|(_, ty)| ty)
    }

    /// What a method takes, and what it gives back.
    pub(super) fn method_takes(&mut self, class: u32, name: &str) -> Option<Takes> {
        let target = match self.cx.declared(class, name) {
            Some((index, method)) if self.cx.res.files[index].ast.nodes[method].kind == N::Function => {
                *self.cx.owners.get(&(index, method))?
            }
            Some(_) => return None,
            // What an `extend` adds comes behind what the classes have.
            None => self.cx.module.line(class).find_map(|class| {
                let make = self.cx.owners.get(&self.cx.class_place(class)?)?;
                let mut added = self.cx.extensions.get(make)?.iter().copied();
                added.find(|&one| own_name(&self.cx.module.functions[one].name) == name)
            })?,
        };
        let frame = &self.cx.res.frames[target.0 as usize];
        let (index, method) = (frame.file, frame.owner);
        let file = &self.cx.res.files[index];
        let taken = parameters(file, method).into_iter().map(|parameter| {
            let ty = annotation(&mut self.cx.module, self.cx.shapes, &self.cx.items, index, file, parameter);
            let float = ty.ok().flatten().filter(|ty| matches!(ty, Type::F32 | Type::F64));
            Taken { name: parameter_name(file, parameter), float }
        });
        let parameters = taken.collect();
        // These give a task.
        let gives = match self.cx.thread_functions.contains(&target) || self.cx.async_functions.contains_key(&target) {
            true => None,
            false => self.cx.gives_back((index, method), frame.parent).ok().flatten(),
        };
        let plain = |ty: &Type| ty.number() || matches!(ty, Type::Str | Type::Bool);
        Some(Takes { class, target, parameters, gives: gives.filter(plain) })
    }

    /// What only the types that are written down say.
    pub(super) fn answers(&self) -> &crate::fits::Answers {
        crate::fits::answers(self.cx.res)
    }

    /// The function of a class or an interface that a call with these arguments means, where only the type that is
    /// written down says which one it is.
    pub(super) fn member_called(&self, given: &[NodeId]) -> Option<(usize, NodeId)> {
        let first = (self.index, *given.first()?);
        self.answers().named_calls.get(&first).copied()
    }

    /// What that function takes, if a class has it.
    pub(super) fn taken_by(&mut self, (file, function): (usize, NodeId)) -> Option<Takes> {
        let source = &self.cx.res.files[file];
        let name = source.ast.nodes[function].name?.text(source.source)?;
        let target = *self.cx.owners.get(&(file, function))?;
        let class = *self.cx.class_fn_to_id.get(&self.cx.module.functions[target].parent?)?;
        self.method_takes(class, name).filter(|takes| !self.cx.is_computed(takes.target))
    }

    /// The same of a method of this class, if that is what `id` names.
    pub(super) fn own_method(&mut self, id: NodeId) -> Option<Takes> {
        let n = &self.file.ast.nodes[id];
        let this = |id: NodeId| self.file.ast.nodes[id].span.text(self.file.source) == Some("this");
        let name = match n.kind {
            N::Name => self.target(id).ok().and_then(|slot| self.cx.class_member(slot)).map(|(name, _)| name),
            N::Member if this(n.children[0]) || self.is_base(n.children[0]) => n.name.and_then(|s| s.text(self.file.source)).map(str::to_owned),
            _ => None,
        };
        match (name, self.this_type()) {
            (Some(name), Some(Type::Class(class))) => {
                self.method_takes(class, &name).filter(|takes| !self.cx.is_computed(takes.target))
            }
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
    pub(super) fn keep(&mut self, value: Value, ty: Type, span: Span) -> Result<Value> {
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
        if crate::bases::has_word(&file.ast, &file.ast.nodes[frame.owner], "abstract") {
            let name = self.cx.module.functions[class].name.clone();
            let message = format!("{name} is an `abstract class`. Make an object of a class that builds on it.");
            return self.refuse(span, message);
        }
        let mut args = Args::new();
        args.push(callee);
        self.constructor_values(class, actual, span, &mut args)?;
        if is_behaviour(file, frame.owner) {
            let null = self.emit(Op::Null, &[], Type::Null, span)?;
            args.push(self.coerce(null, Type::Dynamic, span)?);
        }
        let result_ty = self.cx.module.functions[class].result;
        self.emit(Op::Call, &args, result_ty, span)
    }

    /// What the constructor of `class` takes, and which of it was given.
    fn constructor_values(&mut self, class: FnId, actual: &[NodeId], span: Span, args: &mut Args) -> Result<()> {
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
        Ok(())
    }

    /// `value`, which the name `id` gave, as an object of the class that an `is` around it found.
    pub(super) fn narrowed(&mut self, id: NodeId, value: Value) -> Result<Value> {
        let own = match self.builder.ty(value)? {
            Type::Class(own) => Some(own),
            Type::Dynamic => None,
            _ => return Ok(value),
        };
        let (index, file) = (self.index, self.file);
        let known = self.cx.narrowings.entry(index).or_insert_with(|| crate::narrow::narrowings(&file.ast));
        if known.is_empty() {
            return Ok(value);
        }
        let slot = self.target(id)?;
        let span = file.ast.nodes[id].span;
        let around = |one: &&crate::narrow::Narrowing| one.within.start <= span.start && span.end <= one.within.end;
        let known = self.cx.narrowings[&index].iter().filter(around);
        let Some(one) = known.filter(|one| self.target(one.name) == Ok(slot)).last().copied() else {
            return Ok(value);
        };
        let binding = self.cx.res.binding(slot);
        // Something else can be in a variable by now.
        if self.cx.res.files[binding.site.file].ast.nodes[binding.node].kind == N::Var {
            return Ok(value);
        }
        let ty = annotation(&mut self.cx.module, self.cx.shapes, &self.cx.items, index, file, one.question)?;
        let Some(ty @ Type::Class(class)) = ty else { return Ok(value) };
        if own.is_some_and(|own| self.cx.module.is_a(own, class)) {
            return Ok(value);
        }
        let value = self.coerce(value, Type::Dynamic, span)?;
        self.emit(Op::Guard, &[value], ty, span)
    }

    /// Whether `id` is the `base` in `base.name()`.
    pub(super) fn is_base(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        node.kind == N::Name
            && node.span.text(self.file.source) == Some("base")
            && self.target(id).is_err()
            && self.receiver_cell.is_some()
    }

    /// The function in `base.name()`, as it was before the class replaced it.
    pub(super) fn of_base(&mut self, n: &hidl_syntax::Node, span: Span) -> Result<Value> {
        let name = n.name.and_then(|s| s.text(self.file.source)).ok_or("missing member name")?;
        let class = self.own_class().ok_or("missing class receiver")?;
        let base = self.cx.module.base_of(class).ok_or("missing base class")?;
        let below = self.spelled(Type::Class(base));
        let Some(has) = self.cx.has_function(base, name) else {
            let message = match self.cx.declared(base, name) {
                Some((file, node)) if self.cx.res.files[file].ast.nodes[node].kind == N::Function => {
                    format!("{below} doesn't say what '{name}' does, so there is nothing to call.")
                }
                Some(_) => format!("`base.` only calls functions. Write `{name}`."),
                None => format!("{below} has no function '{name}'."),
            };
            return self.refuse(n.name.unwrap_or(span), message);
        };
        let key = self.cx.base_key(has, name);
        let receiver = self.this_value(span)?;
        let receiver = self.coerce(receiver, Type::Dynamic, span)?;
        let function = self.emit(Op::Member(key), &[receiver], Type::Dynamic, span)?;
        let declared = self.cx.declared(has, name).and_then(|place| self.cx.owners.get(&place).copied());
        match declared.filter(|&target| self.cx.is_computed(target)) {
            Some(target) => self.worked_out(function, target, span),
            None => Ok(function),
        }
    }

    /// The class whose code this is.
    fn own_class(&self) -> Option<u32> {
        match self.this_type()? {
            Type::Class(id) => Some(id),
            _ => None,
        }
    }

    /// Let the class that this one builds on give the object what it has.
    fn begin(&mut self, id: NodeId, object: Value) -> Result<Option<Part>> {
        let files = &self.cx.res.files;
        let place = (self.index, id);
        let Some(base) = crate::bases::base(files, place) else { return Ok(None) };
        let below = base.place.ok_or("missing base class")?;
        let span = self.file.ast.nodes[base.ty].span;
        let class = self.cx.class_ids[&below];
        let make = *self.cx.owners.get(&below).ok_or("missing base class")?;
        let start = self.position()?;
        self.cx.compile(make)?;
        self.at(span);
        let begin = match self.cx.begins.get(&make) {
            Some(&begin) => begin,
            None => {
                let layout = &self.cx.module.classes[class as usize];
                let function = super::super::renew::beginning(&self.cx.module.functions[make], layout);
                let begin = self.cx.module.functions.push(function.ok_or("missing base object")?);
                self.cx.module.twins.insert(begin, make);
                self.cx.begins.insert(make, begin);
                begin
            }
        };
        let file = &self.cx.res.files[below.0];
        let needed = parameters(file, below.1).into_iter().filter(|&p| default_value(file, p).is_none());
        let needed: Vec<String> = needed.map(|parameter| parameter_name(file, parameter)).collect();
        if !needed.is_empty() && base.values.is_empty() {
            let name = self.spelled(Type::Class(class));
            let message = format!("{name} takes {}. Give it here, as in `{name}({})`.", needed.join(", "), needed.join(", "));
            return self.refuse(span, message);
        }
        let mut args = Args::new();
        args.push(self.emit(Op::Function(begin), &[], Type::Func(begin), span)?);
        self.constructor_values(make, &base.values, span, &mut args)?;
        args.push(self.coerce(object, Type::Class(class), span)?);
        self.emit(Op::Call, &args, Type::Class(class), span)?;
        let layout = &self.cx.module.classes[class as usize];
        let name = layout.name.clone();
        let methods = layout.methods.clone();
        let own = self.cx.class_fn_to_id[&self.id];
        self.cx.module.classes[own as usize].methods = methods;
        Ok(Some(Part { name, kind: PartKind::Base, span, start, end: self.position()? }))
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
        if !behaviour {
            let start = self.position()?;
            self.check_parameters(id)?;
            parts.extend(self.rules_part(start, span)?);
        }
        parts.extend(self.begin(id, object)?);
        let around = self.around();
        // The functions come first, so that a field can start with what one of them says.
        for &id in &ast.nodes[id].children {
            let member = &ast.nodes[id];
            if let Some(hook) = super::changes::spelled(self.file, id) {
                let start = self.position()?;
                let method = self.closure(id, member.span);
                let Some(method) = self.go_on(method, id, around)? else {
                    continue;
                };
                let class = *self.cx.class_fn_to_id.get(&self.id).ok_or("missing class of a hook")?;
                let name = self.cx.base_key(class, &hook);
                // Compiled code calls both without looking them up, as it does with a function that has a name.
                if let Some(&function) = self.cx.owners.get(&(self.index, id)) {
                    self.cx.module.classes[class as usize].methods.push((name.clone(), function));
                }
                self.put_case_field(object, name.clone(), method, member.span)?;
                parts.push(Part { name, kind: PartKind::Method, span: member.span, start, end: self.position()? });
                let start = self.position()?;
                let name = self.install_change(object, id, member.span)?;
                parts.push(Part { name, kind: PartKind::Method, span: member.span, start, end: self.position()? });
                continue;
            }
            let Some(name) = member.name.and_then(|s| s.text(self.file.source)) else {
                continue;
            };
            let start = self.position()?;
            match member.kind {
                N::Function
                    if member.children.last().is_some_and(|&last| {
                        !matches!(
                            ast.nodes[last].kind,
                            N::Type | N::Limits | N::Rule | N::Annotation | N::Parameter | N::TypeParameter
                        )
                    }) =>
                {
                    let method = self.closure(id, member.span);
                    let Some(method) = self.go_on(method, id, around)? else {
                        continue;
                    };
                    // A class above replaces it and still calls it.
                    let mut kept = None;
                    if let Some(&cid) = self.cx.class_fn_to_id.get(&self.id)
                        && let Some(&method_fn) = self.cx.owners.get(&(self.index, id))
                    {
                        let methods = &mut self.cx.module.classes[cid as usize].methods;
                        match methods.iter_mut().find(|(m, _)| m == name) {
                            Some((_, before)) => *before = method_fn,
                            None => methods.push((name.to_owned(), method_fn)),
                        }
                        if self.cx.called.contains(&(cid, name.to_owned())) {
                            kept = Some(self.cx.base_key(cid, name));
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
                    if ast.is_once(id) {
                        let start = self.position()?;
                        let name = self.install_reset(object, id, member.span)?;
                        let (kind, span, end) = (PartKind::Method, member.span, self.position()?);
                        parts.push(Part { name, kind, span, start, end });
                    }
                    if let Some(name) = kept {
                        let start = self.position()?;
                        self.put_case_field(object, name.clone(), method, member.span)?;
                        let (kind, span, end) = (PartKind::Method, member.span, self.position()?);
                        parts.push(Part { name, kind, span, start, end });
                    }
                }
                N::Event => {
                    self.install_event(object, name, id, member.span)?;
                    parts.push(self.part(id, PartKind::Event, start)?);
                }
                _ => {}
            }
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
                self.expr(init, ty)
            } else {
                self.emit(Op::Null, &[], Type::Null, member.span)
            };
            let value = value.and_then(|value| self.put_case_field(object, name.into(), value, member.span));
            if self.go_on(value, id, around)?.is_none() {
                continue;
            }
            parts.push(self.part(id, PartKind::Field, start)?);
        }
        for method in self
            .cx
            .extensions
            .get(&self.id)
            .cloned()
            .unwrap_or_default()
        {
            let name = own_name(&self.cx.module.functions[method].name).to_owned();
            let present = ast.nodes[id].children.iter().any(|&child| {
                ast.nodes[child].name.and_then(|s| s.text(self.file.source)) == Some(name.as_str())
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
        let start = self.position()?;
        self.made(typed_this, span)?;
        parts.extend(self.rules_part(start, span)?);
        if let Some(&class) = self.cx.class_fn_to_id.get(&self.id) {
            let make = self.id;
            self.cx.constructors.push(Constructor { make, class, behaviour, parts });
        }
        Ok(typed_this)
    }

    /// What was written since `start` to look at the rules of the class, if it has some.
    fn rules_part(&self, start: (Block, usize), span: Span) -> Result<Option<Part>> {
        let end = self.position()?;
        Ok((start != end).then(|| Part { name: "$hidl.rules".into(), kind: PartKind::Rules, span, start, end }))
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
        let function = self.extension_call(target, name, span)?;
        // With default values there is one more for each number of values.
        let mut shorter = vec![];
        for (at, short) in self.cx.module.shorter.get(&target).cloned().into_iter().flatten().enumerate() {
            let name = format!("<given:{name}:{at}>");
            let short = self.extension_call(short, &name, span)?;
            self.cx.module.twins.insert(short, function);
            shorter.push(short);
        }
        if !shorter.is_empty() {
            self.cx.module.shorter.insert(function, shorter);
        }
        let receiver = self.receiver_cell.ok_or("missing extension receiver")?;
        self.emit(Op::Closure(function), &[receiver], Type::Func(function), span)
    }

    /// The method of the class that calls `target` with the object.
    fn extension_call(&mut self, target: FnId, name: &str, span: Span) -> Result<FnId> {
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
        let mut dispatch = Body::bare(self.cx, self.index, function, builder, Some(result));
        dispatch.receiver_cell = params.last().copied();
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
        Ok(self.cx.module.functions.push(wrapper))
    }

    /// Takes the newest of the handlers in `list` away that is `value`, and goes on in `after` if none is.
    fn unsubscribe(&mut self, list: Value, value: Value, after: Block, span: Span) -> Result<()> {
        let length = self.emit(Op::Member("length".into()), &[list], Type::Dynamic, span)?;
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
        let mut dispatch = Body::bare(self.cx, self.index, event, builder, Some(Type::Unit));
        let params = dispatch.builder.function().blocks[Block(0)].params.clone();
        let handlers = dispatch.emit(Op::ReadCell, &[params[arity]], Type::Dynamic, span)?;
        // A handler can add or take away others, which counts from the next time on.
        let whole = Op::Slice { lower_end: false, upper_end: false };
        let open = dispatch.emit(Op::Null, &[], Type::Null, span)?;
        let handlers = dispatch.emit(whole, &[handlers, open, open], Type::Dynamic, span)?;
        let length = dispatch.emit(Op::Member("length".into()), &[handlers], Type::Dynamic, span)?;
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
        op: &str,
        span: Span,
    ) -> Result<()> {
        let member = &self.file.ast.nodes[lhs];
        let name = member
            .name
            .and_then(|span| span.text(self.file.source))
            .ok_or("missing member name")?;
        if member.operator.and_then(|dot| dot.text(self.file.source)) == Some("?.") {
            let text = |id: NodeId| self.file.ast.nodes[id].span.text(self.file.source).unwrap_or("");
            let of = text(member.children[0]);
            let message = format!(
                "`?.` only reads. Ask before you set it, as in `if ({of} != null) {{ {of}.{name} {op} {}; }}`.",
                text(rhs)
            );
            return self.refuse(span, message);
        }
        if parts::may_be_part(name) {
            return self.assign_part(lhs, name, rhs, op, span);
        }
        let receiver = self.expr(member.children[0], None)?;
        self.assign_member_of(receiver, lhs, name, rhs, op, span)
    }

    /// `receiver.name = rhs`, where `lhs` is what stands there.
    pub(super) fn assign_member_of(
        &mut self,
        receiver: Value,
        lhs: NodeId,
        name: &str,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<()> {
        let member = &self.file.ast.nodes[lhs];
        let ty = self.builder.ty(receiver)?;
        if self.host_type(member.children[0]).is_none() {
            self.sets_computed(receiver, name, span)?;
        }
        self.engine_member(member, true)?;
        self.known_member(ty, member)?;
        self.fixed_member(ty, member)?;
        if let Type::Record(id) = ty {
            if self.file.ast.nodes[member.children[0]].span.text(self.file.source) == Some("this") {
                return self.keeps(name, span);
            }
            self.keeps_component(id, member.children[0], span)?;
            let text = |span: Span| span.text(self.file.source).unwrap_or("");
            let (of, value) = (
                text(self.file.ast.nodes[member.children[0]].span),
                text(self.file.ast.nodes[rhs].span),
            );
            let value = match op {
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
        if ty == Type::Dynamic && self.assign_declared(receiver, lhs, name, rhs, op, span)? {
            return Ok(());
        }
        self.assign_object_field(receiver, name, rhs, op, span)
    }

    pub(super) fn assign_object_field(
        &mut self,
        receiver: Value,
        name: &str,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<()> {
        if let Type::Class(cid) = self.builder.ty(receiver)?
            && !self.cx.class_has_event(cid, name)
            && let Some((slot_idx, field_ty)) = self.cx.class_field_slot(cid, name)
        {
            // `x += f()` adds to the `x` from before the call.
            let old = match op {
                "=" => None,
                _ => Some(self.emit(Op::LoadSlot { class_id: cid, slot: slot_idx }, &[receiver], field_ty, span)?),
            };
            let value = if self.cx.behaviours.contains(&cid) {
                let ticks = if field_ty == Type::Int { self.host_ticks(rhs)? } else { None };
                let mut value = if let Some(ticks) = ticks {
                    ticks
                } else if op == "=" && field_ty == Type::Dynamic
                    && let Some(node) = self.field_node(cid, name)
                {
                    self.lent(rhs, Some(field_ty), node)?
                } else if op == "=" {
                    self.contextual(rhs, Some(field_ty))?
                } else {
                    self.operand(rhs, field_ty)?
                };
                if let Some(old) = old {
                    if matches!(field_ty, Type::F32 | Type::F64)
                        && self.builder.ty(value)? == Type::Dynamic
                    {
                        value = self.emit(Op::CastNum, &[value], field_ty, span)?;
                    }
                    value = self.binary(&op[..1], old, value, span)?;
                }
                let of = if op == "=" { self.file.ast.nodes[rhs].span } else { span };
                self.keep(value, field_ty, of)?
            } else if let Some(old) = old {
                let mut rhs_val = self.operand(rhs, field_ty)?;
                if self.builder.ty(rhs_val)? == Type::Dynamic && field_ty.number() {
                    rhs_val = self.coerce(rhs_val, field_ty, span)?;
                }
                let updated = self.binary(&op[..1], old, rhs_val, span)?;
                self.coerce(updated, field_ty, span)?
            } else {
                match self.field_node(cid, name) {
                    Some(node) => self.lent(rhs, Some(field_ty), node)?,
                    None => self.expr(rhs, Some(field_ty))?,
                }
            };
            return self.store_field(receiver, name, (slot_idx, field_ty), value, span);
        }
        let receiver = self.coerce(receiver, Type::Dynamic, span)?;
        if op == "=" {
            let value = self.handed(rhs)?;
            return self.put_field(receiver, name, value, span);
        }
        // An event has no value to read, so that is asked first. What a field has is read before the right side.
        let key = format!("$hidl.event.{name}");
        let member = Op::Member(name.into());
        let (is_event, old) = if matches!(op, "+=" | "-=") {
            let is_event = self.emit(Op::Has(key.clone()), &[receiver], Type::Bool, span)?;
            let (event, field, join) = (self.builder.block(), self.builder.block(), self.builder.block());
            let old = self.builder.param(join, Type::Dynamic)?;
            self.branch(is_event, event, field, span)?;
            self.enter(event)?;
            let nothing = self.emit(Op::Null, &[], Type::Null, span)?;
            let nothing = self.coerce(nothing, Type::Dynamic, span)?;
            self.jump(join, &[nothing], span)?;
            self.enter(field)?;
            let now = self.emit(member, &[receiver], Type::Dynamic, span)?;
            self.jump(join, &[now], span)?;
            self.enter(join)?;
            (Some(is_event), old)
        } else {
            (None, self.emit(member, &[receiver], Type::Dynamic, span)?)
        };
        let value = self.expr(rhs, Some(Type::Dynamic))?;
        let after = if let Some(is_event) = is_event {
            let subscribe = self.builder.block();
            let update = self.builder.block();
            let after = self.builder.block();
            self.branch(is_event, subscribe, update, span)?;
            self.enter(subscribe)?;
            let list = self.emit(Op::Member(key), &[receiver], Type::Dynamic, span)?;
            if op == "+=" {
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
        let value = self.binary(&op[..1], old, value, span)?;
        self.put_field(receiver, name, value, span)?;
        if let Some(after) = after {
            self.jump(after, &[], span)?;
            self.enter(after)?;
        }
        Ok(())
    }
}
