//! Functions of a struct. Each is one of the program that gets the struct behind its other values, so a call costs
//! what every other call does. Only one that is taken without being called needs a closure around the struct.
use super::*;
use crate::shapes::NOT_MADE;

/// What the function `name` of `of` is called in the program.
pub(super) fn member_name(of: &str, name: &str) -> String {
    format!("{of}.{name}")
}

/// The name of such a function without what it belongs to.
pub(super) fn own_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// A function that calls one of a struct, for a value that is only known to be that struct once the program runs.
#[derive(Clone, Copy)]
pub(super) struct Front {
    id: FnId,
    target: FnId,
    /// Whether it has the struct in a cell and not behind the other values.
    bound: bool,
}
impl Front {
    pub(super) fn id(&self) -> FnId {
        self.id
    }
}

impl Context<'_, '_> {
    /// Give the functions of all structs the struct.
    pub(super) fn link_struct_functions(&mut self) {
        for (record, shape) in self.shapes.shapes.iter().enumerate() {
            let file = shape.site.file;
            let source = &self.res.files[file];
            let nodes = &source.ast.nodes;
            let mut top = nodes[source.ast.root].children.iter();
            let Some(&declared) = top
                .find(|&&id| nodes[id].kind == N::Shape && nodes[id].name == Some(shape.site.span))
            else {
                continue;
            };
            for &member in &nodes[declared].children {
                let Some(name) = nodes[member].name.and_then(|name| name.text(source.source))
                else {
                    continue;
                };
                match nodes[member].kind {
                    N::Field => {}
                    N::Function => {
                        let Some(&function) = self.owners.get(&(file, member)) else {
                            continue;
                        };
                        let ty = Type::Record(record as u32);
                        let f = &mut self.module.functions[function];
                        f.parent = None;
                        f.params.push(ty);
                        // Another struct and the file itself can have a function of the same name.
                        f.name = member_name(&shape.name, name);
                        let cell = self.module.cells.push(Storage {
                            owner: function,
                            ty,
                            mutable: false,
                        });
                        self.extension_receivers.insert(function, cell);
                        let same = self.struct_functions.entry(name.to_owned()).or_default();
                        same.push((record as u32, function));
                    }
                    _ => continue,
                }
                self.struct_members.insert((file, member));
            }
        }
    }

    /// Whether a name stands for a field or a function of a struct.
    pub(super) fn of_struct(&self, slot: Slot) -> bool {
        let binding = self.res.binding(slot);
        self.struct_members
            .contains(&(binding.site.file, binding.node))
    }

    /// The function of this name that a struct has.
    pub(super) fn struct_function(&self, record: u32, name: &str) -> Option<FnId> {
        let mut same = self.struct_functions.get(name)?.iter();
        same.find(|(of, _)| *of == record)
            .map(|&(_, function)| function)
    }

    fn front(&mut self, target: FnId, signature: Function, bound: bool) -> FnId {
        let id = self.module.functions.push(signature);
        self.known.insert(id);
        self.fronts.push(Front { id, target, bound });
        id
    }

    /// Write the body of a front, now that everything it can call is known.
    pub(super) fn fill_front(&mut self, front: Front) -> Result<()> {
        let Front { id, target, bound } = front;
        self.compile(target)?;
        let signature = self.module.functions[id].clone();
        let (index, span, result) = (
            signature.source.0 as usize,
            signature.span,
            signature.result,
        );
        let count = signature.params.len() - usize::from(!bound);
        let given: Vec<usize> = (0..count).collect();
        let short = match count + 1 == self.module.functions[target].params.len() {
            true => target,
            false => self.filled(target, &given, None),
        };
        let threaded = self.thread_functions.contains(&target);
        let builder = Builder::new(signature)?;
        let params = builder.function().blocks[Block(0)].params.clone();
        let mut body = Body {
            implicit: None,
            receiver_cell: params.last().copied().filter(|_| bound),
            receivers: vec![],
            file: &self.res.files[index],
            cx: self,
            index,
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
        let object = match bound {
            true => body.this_value(span)?,
            false => params[count],
        };
        let mut args: Args = params[..count].into();
        args.push(object);
        let value = if threaded {
            body.emit(Op::SpawnThread(short), &args, Type::Dynamic, span)?
        } else {
            args.insert(
                0,
                body.emit(Op::Function(short), &[], Type::Func(short), span)?,
            );
            let given = body.cx.module.functions[target].result;
            body.emit(Op::Call, &args, given, span)?
        };
        let value = body.any(value, span)?;
        body.ret(Some(value), span)?;
        self.module.functions[id] = body.finish()?;
        Ok(())
    }
}

impl Body<'_, '_, '_> {
    /// Which struct the value of `id` is if it isn't null, for a name or a call whose declaration says `Item?`.
    pub(super) fn struct_or_null(&self, id: NodeId) -> Option<Type> {
        self.plain_struct_or_null(id).or_else(|| {
            // Of `rows[name] ?? empty` the types know more.
            let &(file, shape) = self.answers().structs.get(&(self.index, id))?;
            self.cx.shapes.nominal(file, crate::bases::name(&self.cx.res.files, (file, shape)))
        })
    }

    /// The only struct that has all the fields in the `{ … }` at `entries`.
    pub(super) fn struct_with(&self, entries: NodeId) -> Option<&str> {
        let ast = &self.file.ast;
        let names = ast.nodes[entries].children.iter().map(|&entry| ast.nodes[entry].name?.text(self.file.source));
        let names = names.collect::<Option<Vec<_>>>().filter(|names| !names.is_empty())?;
        let has = |shape: &&crate::shapes::Shape| names.iter().all(|name| shape.fields.iter().any(|field| field.name == *name));
        let mut fitting = self.cx.shapes.shapes.iter().filter(has);
        let only = fitting.next()?;
        fitting.next().is_none().then(|| only.name.rsplit('.').next().unwrap_or(&only.name))
    }

    fn plain_struct_or_null(&self, id: NodeId) -> Option<Type> {
        let node = &self.file.ast.nodes[id];
        let of = match node.kind {
            N::Name => id,
            N::Call => *node.children.first()?,
            _ => return None,
        };
        let binding = self.cx.res.binding(self.target(of).ok()?);
        let (index, file) = (binding.site.file, &self.cx.res.files[binding.site.file]);
        let declared = &file.ast.nodes[binding.node];
        if (declared.kind == N::Function) != (node.kind == N::Call) {
            return None;
        }
        let written = declared
            .children
            .iter()
            .find(|&&child| file.ast.nodes[child].kind == N::Type);
        if let Some(&written) = written {
            let name = crate::shapes::spelling(file, file.ast.nodes[written].span);
            let ty = self.cx.shapes.nominal(index, name.strip_suffix('?')?)?;
            return matches!(ty, Type::Record(_)).then_some(ty);
        }
        // `let lamp = find("lamp");`
        let first = matches!(declared.kind, N::Let | N::Var) && index == self.index;
        self.plain_struct_or_null(*declared.children.last().filter(|_| first)?)
    }

    /// A value of any type, or `null` for none.
    pub(super) fn any(&mut self, value: Value, s: Span) -> Result<Value> {
        let value = match self.builder.ty(value)? {
            Type::Unit => self.emit(Op::Null, &[], Type::Null, s)?,
            _ => value,
        };
        self.coerce(value, Type::Dynamic, s)
    }

    /// The struct that `this` is.
    pub(super) fn this_struct(&self) -> Option<u32> {
        match self.this_type()? {
            Type::Record(id) => Some(id),
            _ => None,
        }
    }

    /// A field of a struct, or one of its functions as a value.
    pub(super) fn struct_member(
        &mut self,
        object: Value,
        record: u32,
        name: &str,
        s: Span,
    ) -> Result<Value> {
        if let Some(target) = self.cx.struct_function(record, name) {
            return self.bound(target, object, s);
        }
        let object = self.coerce(object, Type::Dynamic, s)?;
        let value = self.emit(Op::Member(name.to_owned()), &[object], Type::Dynamic, s)?;
        match self.struct_field(Type::Record(record), name) {
            Some(ty) => self.emit(Op::Guard, &[value], ty, s),
            None => Ok(value),
        }
    }

    /// What stands for `name` or `this.name` where fields of a struct get their values, or in a function of one.
    pub(super) fn own_struct_member(&mut self, name: &str, s: Span) -> Result<Option<Value>> {
        if let Some(fields) = self.receivers.last() {
            return match fields.get(name) {
                Some(&value) => Ok(Some(value)),
                None if self.cx.struct_functions.contains_key(name) => {
                    self.refuse(s, NOT_MADE.into())
                }
                None => Err("uninitialized receiver field"),
            };
        }
        let Some(record) = self.this_struct() else {
            return Ok(None);
        };
        let object = self.this_value(s)?;
        self.struct_member(object, record, name, s).map(Some)
    }

    /// The function of this struct that `id` names.
    pub(super) fn own_struct_function(&self, id: NodeId) -> Option<FnId> {
        let n = &self.file.ast.nodes[id];
        let text = |span: Span| span.text(self.file.source);
        let record = self.this_struct().filter(|_| self.receivers.is_empty())?;
        let target = match n.kind {
            N::Name => {
                let (name, _) = self.cx.class_member(self.target(id).ok()?)?;
                self.cx.struct_function(record, &name)
            }
            N::Member if text(self.file.ast.nodes[n.children[0]].span) == Some("this") => {
                self.cx.struct_function(record, text(n.name?)?)
            }
            _ => None,
        };
        // What such a member gives can be called, and not the member.
        target.filter(|&target| !self.cx.is_computed(target))
    }

    /// Call a function of a struct.
    pub(super) fn call_struct(
        &mut self,
        target: FnId,
        object: Value,
        given: &[NodeId],
        s: Span,
    ) -> Result<Value> {
        let callee = self.emit(Op::Function(target), &[], Type::Func(target), s)?;
        self.call(callee, given, None, Some(object), s)
    }

    /// A function of a struct as a value, which keeps the struct.
    pub(super) fn bound(&mut self, target: FnId, object: Value, s: Span) -> Result<Value> {
        let ty = self.builder.ty(object)?;
        let cell = self.cx.module.cells.push(Storage {
            owner: self.id,
            ty,
            mutable: false,
        });
        let method = &self.cx.module.functions[target];
        let (name, params) = (
            method.name.clone(),
            method.params[..method.params.len() - 1].to_vec(),
        );
        let front = |body: &mut Self, count: usize| {
            let mut f = Function::new(
                format!("<given:{name}:{count}>"),
                Source(body.index as u32),
                s,
            );
            f.parent = Some(body.id);
            f.params = params[..count].to_vec();
            f.captures.push(cell);
            f.result = Type::Dynamic;
            body.cx.front(target, f, true)
        };
        let full = front(self, params.len());
        let fits = |count: &usize| {
            self.cx
                .lacking(target, &(0..*count).collect::<Vec<_>>())
                .is_none()
        };
        let counts: Vec<usize> = (0..params.len()).filter(fits).collect();
        let shorter: Vec<FnId> = counts.into_iter().map(|count| front(self, count)).collect();
        for &short in &shorter {
            self.cx.module.twins.insert(short, full);
        }
        if !shorter.is_empty() {
            self.cx.module.shorter.insert(full, shorter);
        }
        let cell = self.emit(Op::NewCell(cell), &[object], Type::Cell(cell), s)?;
        let closure = self.emit(Op::Closure(full), &[cell], Type::Func(full), s)?;
        self.coerce(closure, Type::Dynamic, s)
    }

    /// The structs with a function of this name that a value can be of which nothing is known.
    pub(super) fn may_be_struct(
        &self,
        value: Value,
        member: &hidl_syntax::Node,
    ) -> Vec<(u32, FnId)> {
        let name = member.name.and_then(|name| name.text(self.file.source));
        let same = name.and_then(|name| self.cx.struct_functions.get(name));
        let Some(same) = same.filter(|_| self.host_type(member.children[0]).is_none()) else {
            return vec![];
        };
        let known = self.present.get(&value).copied();
        let fits = |(record, _): &&(u32, FnId)| known.is_none_or(|ty| ty == Type::Record(*record));
        same.iter().filter(fits).copied().collect()
    }

    /// The member `name` of a value that can be one of these structs.
    pub(super) fn member_of_any(
        &mut self,
        value: Value,
        name: &str,
        of: &[(u32, FnId)],
        s: Span,
    ) -> Result<Value> {
        let done = self.builder.block();
        let result = self.builder.param(done, Type::Dynamic)?;
        for &(record, target) in of {
            self.if_struct(value, record, s, |body, object| {
                let closure = body.bound(target, object, s)?;
                body.jump(done, &[closure], s)
            })?;
        }
        let member = self.emit(Op::Member(name.to_owned()), &[value], Type::Dynamic, s)?;
        self.jump(done, &[member], s)?;
        self.enter(done)?;
        Ok(result)
    }

    /// Run `then` if the value is this struct, and go on behind it if it isn't.
    pub(super) fn if_struct(
        &mut self,
        value: Value,
        record: u32,
        s: Span,
        then: impl FnOnce(&mut Self, Value) -> Result<()>,
    ) -> Result<()> {
        let test = self.emit(Op::IsRecord(record), &[value], Type::Bool, s)?;
        let (yes, no) = (self.builder.block(), self.builder.block());
        self.branch(test, yes, no, s)?;
        self.enter(yes)?;
        let object = self.emit(Op::Guard, &[value], Type::Record(record), s)?;
        then(self, object)?;
        self.enter(no)
    }

    /// Call the member `name` of a value that can be one of these structs. The values are worked out once.
    pub(super) fn call_of_any(
        &mut self,
        value: Value,
        name: &str,
        of: &[(u32, FnId)],
        given: &[NodeId],
        s: Span,
    ) -> Result<Value> {
        let apart = self.takes_apart();
        self.places(given, None)?;
        // What isn't there is a fault before the values are worked out.
        let found = self.builder.block();
        let callee = self.builder.param(found, Type::Dynamic)?;
        for &(record, _) in of {
            self.if_struct(value, record, s, |body, _| {
                let null = body.emit(Op::Null, &[], Type::Null, s)?;
                let null = body.coerce(null, Type::Dynamic, s)?;
                body.jump(found, &[null], s)
            })?;
        }
        let member = self.emit(Op::Member(name.to_owned()), &[value], Type::Dynamic, s)?;
        self.jump(found, &[member], s)?;
        self.enter(found)?;
        let mut nodes = vec![];
        for &argument in given {
            let argument = &self.file.ast.nodes[argument];
            let &[one] = argument.children.as_slice() else {
                return Err("named or positioned argument");
            };
            nodes.push(one);
        }
        let values = nodes
            .iter()
            .map(|&one| self.handed(one))
            .collect::<Result<Vec<_>>>()?;
        let done = self.builder.block();
        let result = self.builder.param(done, Type::Dynamic)?;
        let places: Vec<usize> = (0..given.len()).collect();
        for &(record, target) in of {
            self.if_struct(value, record, s, |body, object| {
                let types = body.cx.module.functions[target].params.clone();
                let back =
                    if given.len() < types.len() && body.cx.lacking(target, &places).is_none() {
                        let mut args = Args::new();
                        for ((&one, &value), &ty) in nodes.iter().zip(&values).zip(&types) {
                            args.push(match body.number(one).is_some() && ty != Type::Dynamic {
                                true => body
                                    .expr(one, Some(ty))
                                    .and_then(|value| body.coerce(value, ty, s))?,
                                false => body.coerce(value, ty, s)?,
                            });
                        }
                        args.push(object);
                        body.call_known(target, &places, args, apart, s)?
                    } else {
                        let closure = body.bound(target, object, s)?;
                        let args: Args = std::iter::once(closure)
                            .chain(values.iter().copied())
                            .collect();
                        match apart {
                            true => body.begin_task(&args, Type::Dynamic, s)?,
                            false => body.emit(Op::CallDyn, &args, Type::Dynamic, s)?,
                        }
                    };
                let back = body.any(back, s)?;
                body.jump(done, &[back], s)
            })?;
        }
        let args: Args = std::iter::once(callee)
            .chain(values.iter().copied())
            .collect();
        let back = match apart {
            true => self.begin_task(&args, Type::Dynamic, s)?,
            false => self.emit(Op::CallDyn, &args, Type::Dynamic, s)?,
        };
        self.jump(done, &[back], s)?;
        self.enter(done)?;
        Ok(result)
    }

    /// Call `target` with values that have the right types, the struct last.
    fn call_known(
        &mut self,
        target: FnId,
        places: &[usize],
        mut args: Args,
        apart: bool,
        s: Span,
    ) -> Result<Value> {
        let full = places.len() + 1 == self.cx.module.functions[target].params.len();
        if self.cx.known.contains(&target) {
            let short = if full {
                target
            } else {
                self.cx.filled(target, places, None)
            };
            if self.cx.thread_functions.contains(&target) {
                return self.emit(Op::SpawnThread(short), &args, Type::Dynamic, s);
            }
            args.insert(
                0,
                self.emit(Op::Function(short), &[], Type::Func(short), s)?,
            );
            if apart {
                return self.begin_task(&args, Type::Dynamic, s);
            }
            let result = self.cx.module.functions[target].result;
            return self.emit(Op::Call, &args, result, s);
        }
        // What it gives back is only known once it is compiled, which can need this function.
        let method = &self.cx.module.functions[target];
        let name = format!("<given:{}:{}>", method.name, places.len());
        let mut f = Function::new(name, method.source, method.span);
        f.params = method.params[..places.len()].to_vec();
        f.params.extend(method.params.last());
        f.result = Type::Dynamic;
        let front = self.cx.front(target, f, false);
        args.insert(
            0,
            self.emit(Op::Function(front), &[], Type::Func(front), s)?,
        );
        match apart {
            true => self.begin_task(&args, Type::Dynamic, s),
            false => self.emit(Op::Call, &args, Type::Dynamic, s),
        }
    }

    /// Refuse to change `of` if it is a component with its type written there. That makes a copy of it, and nobody would see
    /// what is changed in one.
    pub(super) fn keeps_component(&mut self, record: u32, of: NodeId, s: Span) -> Result<()> {
        let shape = &self.cx.shapes.shapes[record as usize];
        if !shape.is_component {
            return Ok(());
        }
        let message = format!(
            "`{}` is a copy of the component, because its type `{}` is written there, and a copy can't be changed. Without the \
             type it is the component itself.",
            self.written(of),
            shape.name
        );
        self.refuse(s, message)
    }

    /// Refuse to give a field of this struct a new value.
    pub(super) fn keeps(&mut self, name: &str, s: Span) -> Result<()> {
        let message = format!(
            "The fields of a struct can't be changed, and not in its functions either. Give a new one back with \
             `this with {{ {name}: … }}`."
        );
        self.refuse(s, message)
    }
}
