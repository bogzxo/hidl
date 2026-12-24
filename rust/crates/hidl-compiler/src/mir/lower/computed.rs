//! Members that are worked out when somebody reads them, `area: float => width * height;`. Each is a function without
//! parameters, and reading the member calls it.
use super::structs::own_name;
use super::*;

impl Context<'_, '_> {
    /// Whether this function is read like a field.
    pub(super) fn is_computed(&self, function: FnId) -> bool {
        let frame = self.res.frames.get(function.0 as usize);
        frame.is_some_and(|frame| {
            let file = &self.res.files[frame.file];
            file.ast.nodes[frame.owner].is_computed(file.source)
        })
    }

    /// Notes under which names a class or a struct has one, for values of which nothing is known.
    pub(super) fn link_computed(&mut self) {
        let mut all: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (name, structs) in &self.struct_functions {
            if structs
                .iter()
                .any(|&(_, function)| self.is_computed(function))
            {
                all.entry(name.clone()).or_default();
            }
        }
        let name = |function: FnId| own_name(&self.module.functions[function].name).to_owned();
        for (&(file, class), &id) in &self.class_ids {
            let make = self.owners.get(&(file, class));
            let added = make
                .and_then(|make| self.extensions.get(make))
                .into_iter()
                .flatten()
                .copied();
            let members = self.res.files[file].ast.nodes[class].children.iter();
            let members = members.filter_map(|&member| self.owners.get(&(file, member)).copied());
            for function in members
                .chain(added)
                .filter(|&function| self.is_computed(function))
            {
                all.entry(name(function)).or_default().push(id);
            }
        }
        // An object of a class above is one of the class below too.
        for classes in all.values_mut() {
            let list = classes.clone();
            classes.retain(|&class| {
                !list
                    .iter()
                    .any(|&below| below != class && self.module.is_a(class, below))
            });
        }
        self.computed = all;
    }
}

impl Body<'_, '_, '_> {
    /// Calls `function`, which an object of a class has for the computed member `of`.
    pub(super) fn worked_out(&mut self, function: Value, of: FnId, s: Span) -> Result<Value> {
        let value = self.emit(Op::CallDyn, &[function], Type::Dynamic, s)?;
        let frame = &self.cx.res.frames[of.0 as usize];
        let (index, node) = (frame.file, frame.owner);
        let file = &self.cx.res.files[index];
        match annotation(
            &mut self.cx.module,
            self.cx.shapes,
            &self.cx.items,
            index,
            file,
            node,
        )? {
            Some(ty) if ty != Type::Dynamic && ty.public() => self.emit(Op::Guard, &[value], ty, s),
            _ => {
                self.declared_present(value, index, node);
                Ok(value)
            }
        }
    }

    /// Reads `name` of an object of this class, if that is a computed member.
    pub(super) fn computed_of_class(
        &mut self,
        object: Value,
        class: u32,
        name: &str,
        s: Span,
    ) -> Result<Option<Value>> {
        if !self.cx.computed.contains_key(name) {
            return Ok(None);
        }
        let Some(of) = self
            .method_takes(class, name)
            .filter(|takes| self.cx.is_computed(takes.target))
        else {
            return Ok(None);
        };
        let object = self.coerce(object, Type::Dynamic, s)?;
        let function = self.emit(Op::Member(name.to_owned()), &[object], Type::Dynamic, s)?;
        self.worked_out(function, of.target, s).map(Some)
    }

    /// Reads `name` or `this.name`, if that is a computed member.
    pub(super) fn own_computed(&mut self, name: &str, s: Span) -> Result<Option<Value>> {
        if !self.cx.computed.contains_key(name) {
            return Ok(None);
        }
        match self.this_type() {
            Some(Type::Record(record)) if self.receivers.is_empty() => {
                let Some(target) = self
                    .cx
                    .struct_function(record, name)
                    .filter(|&target| self.cx.is_computed(target))
                else {
                    return Ok(None);
                };
                let object = self.this_value(s)?;
                self.call_struct(target, object, &[], s).map(Some)
            }
            Some(Type::Class(class)) => {
                let object = self.this_value(s)?;
                self.computed_of_class(object, class, name, s)
            }
            Some(Type::Dynamic) => {
                let object = self.this_value(s)?;
                self.computed_of_any(object, name, &[], s).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Reads `name` of a value of which nothing is known, where some class or struct has a computed member of that
    /// name. `structs` are those the value can be that have a function of it.
    pub(super) fn computed_of_any(
        &mut self,
        value: Value,
        name: &str,
        structs: &[(u32, FnId)],
        s: Span,
    ) -> Result<Value> {
        let known = self.present.get(&value).copied();
        if let Some(Type::Class(class)) = known
            && let Some(read) = self.computed_of_class(value, class, name, s)?
        {
            return Ok(read);
        }
        let classes = self
            .cx
            .computed
            .get(name)
            .filter(|_| known.is_none())
            .cloned()
            .unwrap_or_default();
        let done = self.builder.block();
        let result = self.builder.param(done, Type::Dynamic)?;
        for &(record, target) in structs {
            self.if_struct(value, record, s, |body, object| {
                let read = match body.cx.is_computed(target) {
                    true => body.call_struct(target, object, &[], s)?,
                    false => body.bound(target, object, s)?,
                };
                let read = body.any(read, s)?;
                body.jump(done, &[read], s)
            })?;
        }
        for class in classes {
            self.if_object(value, class, s, |body| {
                let function =
                    body.emit(Op::Member(name.to_owned()), &[value], Type::Dynamic, s)?;
                let read = body.emit(Op::CallDyn, &[function], Type::Dynamic, s)?;
                body.jump(done, &[read], s)
            })?;
        }
        let member = self.emit(Op::Member(name.to_owned()), &[value], Type::Dynamic, s)?;
        self.jump(done, &[member], s)?;
        self.enter(done)?;
        Ok(result)
    }

    /// Run `then` if the value is an object of this class, and go on behind it if it isn't.
    fn if_object(
        &mut self,
        value: Value,
        class: u32,
        s: Span,
        then: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let test = self.emit(Op::IsA(class), &[value], Type::Bool, s)?;
        let (yes, no) = (self.builder.block(), self.builder.block());
        self.branch(test, yes, no, s)?;
        self.enter(yes)?;
        then(self)?;
        self.enter(no)
    }

    /// Refuses the call of something that is no function.
    pub(super) fn no_function(&mut self, call: &hidl_syntax::Node) -> Result<Value> {
        let callee = &self.file.ast.nodes[call.children[0]];
        let name = callee
            .name
            .unwrap_or(callee.span)
            .text(self.file.source)
            .unwrap_or_default();
        if !self.cx.computed.contains_key(name) {
            return Err("non-callable value");
        }
        self.refuse(
            call.span,
            format!("'{name}' is worked out when somebody reads it. Leave out the brackets."),
        )
    }

    /// Refuses to set the member `name` of a value of this type if it is a computed one.
    pub(super) fn sets_computed(&mut self, value: Value, name: &str, s: Span) -> Result<()> {
        if !self.cx.computed.contains_key(name) {
            return Ok(());
        }
        let ty = self.builder.ty(value)?;
        let target = match self.present.get(&value).copied().unwrap_or(ty) {
            Type::Class(class) => self.method_takes(class, name).map(|takes| takes.target),
            Type::Record(record) => self.cx.struct_function(record, name),
            Type::Dynamic => {
                for class in self.cx.computed[name].clone() {
                    self.if_object(value, class, s, |body| {
                        body.end(Term::Trap(TrapKind::Member), s)
                    })?;
                }
                None
            }
            _ => None,
        };
        if target.is_some_and(|target| self.cx.is_computed(target)) {
            let message = format!(
                "'{name}' is worked out each time somebody reads it, so it can't be set. Change what it is made of."
            );
            return self.refuse(s, message);
        }
        Ok(())
    }
}
