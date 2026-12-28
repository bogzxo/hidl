//! `me.health.points = 3`, `me.light.intensity = 2`, `scene.Door.lock.codes = [1, 2]`: a new value for a field of a
//! component. The program doesn't keep the type of such an object, but its field has one, and what goes in there gets it as
//! with a `var`. What isn't known here is seen to when the value is stored, see `Vm::check_field`.
use super::*;

impl<'r> Body<'_, 'r, '_> {
    /// `receiver.name = rhs` where something says what this field holds. `false` if nothing does.
    pub(super) fn assign_declared(
        &mut self,
        receiver: Value,
        lhs: NodeId,
        name: &str,
        rhs: NodeId,
        op: &str,
        s: Span,
    ) -> Result<bool> {
        let answers = crate::fits::answers(self.cx.res);
        let place = (self.index, lhs);
        if let Some(number) = answers.numbers.get(&place) {
            let ty = Element::parse(number).ok_or("unknown number")?.ty();
            let value = match op {
                "=" => self.contextual(rhs, Some(ty))?,
                _ => {
                    // `x += f()` adds to the `x` from before the call.
                    let old = self.emit(Op::Member(name.into()), &[receiver], Type::Dynamic, s)?;
                    let old = self.emit(Op::CastNum, &[old], ty, s)?;
                    let by = self.operand(rhs, ty)?;
                    let by = self.if_dynamic(by, ty, s)?;
                    self.binary(&op[..1], old, by, s)?
                }
            };
            let of = if op == "=" { self.file.ast.nodes[rhs].span } else { s };
            let value = self.keep(value, ty, of)?;
            let value = self.coerce(value, Type::Dynamic, s)?;
            self.put_field(receiver, name, value, s)?;
            return Ok(true);
        }
        if op != "=" {
            return Ok(false);
        }
        if let Some(value) = self.for_engine(lhs, name, rhs)? {
            self.put_field(receiver, name, value, s)?;
            return Ok(true);
        }
        let Some(ways) = answers.perhaps.get(&place).filter(|_| !self.has_function(rhs)) else { return Ok(false) };
        let value = self.for_each_way(receiver, name, rhs, ways, s)?;
        self.put_field(receiver, name, value, s)?;
        Ok(true)
    }

    fn if_dynamic(&mut self, value: Value, ty: Type, s: Span) -> Result<Value> {
        match self.builder.ty(value)? {
            Type::Dynamic => self.emit(Op::CastNum, &[value], ty, s),
            _ => Ok(value),
        }
    }

    /// The value at `rhs` as the engine keeps it in this field of its own. Nothing if that is what it is anyway, or if only
    /// the running program can tell.
    fn for_engine(&mut self, lhs: NodeId, name: &str, rhs: NodeId) -> Result<Option<Value>> {
        let Some(of) = self.host_type(self.file.ast.nodes[lhs].children[0]) else { return Ok(None) };
        let of = of.trim_end_matches('?');
        let members = self.host_members(if of == "Entity" { "me" } else { of });
        let Some(member) = members.and_then(|members| members.iter().find(|member| member.name == name)) else {
            return Ok(None);
        };
        let node = &self.file.ast.nodes[rhs];
        let s = node.span;
        let ty = match member.ty.trim_end_matches('?') {
            "f32" => {
                let value = self.handed(rhs)?;
                let bare = self.without_box(value);
                let value = match self.number(rhs) {
                    Some(_) => self.expr(rhs, Some(Type::F32))?,
                    None if self.builder.ty(bare)?.number() => self.keep(bare, Type::F32, s)?,
                    None => value,
                };
                return self.coerce(value, Type::Dynamic, s).map(Some);
            }
            "vec2" => Type::Vec2,
            "vec3" => Type::Vec3,
            "vec4" => Type::Vec4,
            _ => return Ok(None),
        };
        if node.kind != N::Tuple || Some(node.children.len()) != ty.vec_lanes().map(usize::from) {
            return Ok(None);
        }
        let value = self.expr(rhs, Some(ty))?;
        self.coerce(value, Type::Dynamic, s).map(Some)
    }

    /// The value inside of a box that was made here.
    fn without_box(&self, value: Value) -> Value {
        let mut all = self.builder.function().insts.values();
        all.find(|inst| inst.result == value && matches!(inst.op, Op::Box | Op::Literal(..))).map_or(value, |inst| inst.args[0])
    }

    /// Whether the value at `id` has a function in it, which can't be compiled twice.
    fn has_function(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        node.kind == N::Lambda || node.children.iter().any(|&child| self.has_function(child))
    }

    /// The value at `rhs` for the field `name` of an object that only the running program knows. It is worked out in the types
    /// that this field has in the kind of object it is.
    fn for_each_way(
        &mut self,
        receiver: Value,
        name: &str,
        rhs: NodeId,
        ways: &'r [crate::fits::Way],
        s: Span,
    ) -> Result<Value> {
        let done = self.builder.block();
        let result = self.builder.param(done, Type::Dynamic)?;
        let kind = self.emit(Op::MadeAs, &[receiver], Type::Int, s)?;
        let mut blocks = vec![];
        for way in ways {
            let block = self.builder.block();
            let kinds = self.cx.kinds_with(name, &way.fields);
            for &own in &kinds {
                let next = self.builder.block();
                let own = self.emit(Op::Int(own), &[], Type::Int, s)?;
                let is_it = self.binary("==", kind, own, s)?;
                self.branch(is_it, block, next, s)?;
                self.enter(next)?;
            }
            if !kinds.is_empty() {
                blocks.push((block, way));
            }
        }
        let value = self.handed(rhs)?;
        self.jump(done, &[value], s)?;
        for (block, way) in blocks {
            self.enter(block)?;
            let before = self.cx.way.replace(way);
            let value = self.handed(rhs);
            self.cx.way = before;
            self.jump(done, &[value?], s)?;
        }
        self.enter(done)?;
        Ok(result)
    }
}

impl Context<'_, '_> {
    /// Writes down what the fields are declared to hold, for the values that nobody has given the right type before they come
    /// to an object.
    pub(super) fn declare_fields(&mut self) -> Result<()> {
        let mut all = vec![];
        for class in 0..self.module.classes.len() as u32 {
            let fields = &self.module.classes[class as usize].fields;
            let open = fields.iter().filter(|(_, ty)| *ty == Type::Dynamic);
            let places: Vec<_> = open.filter_map(|(name, _)| self.declared(class, name)).collect();
            all.push((i64::from(class), places));
        }
        for (id, shape) in self.shapes.shapes.iter().enumerate().filter(|(_, shape)| shape.is_component) {
            let places = shape.fields.iter().map(|field| (field.site.file, field.node));
            all.push((COMPONENT_KIND + id as i64, places.collect()));
        }
        for (kind, places) in all {
            let mut fields = vec![];
            for place in places {
                fields.extend(self.declared_field(place)?);
            }
            if !fields.is_empty() {
                self.module.declared.push(Declared { kind, fields });
            }
        }
        Ok(())
    }

    fn declared_field(&mut self, (index, node): (usize, NodeId)) -> Result<Option<DeclaredField>> {
        let res = self.res;
        let file = &res.files[index];
        let nodes = &file.ast.nodes;
        let Some(&written) = nodes[node].children.iter().find(|&&child| nodes[child].kind == N::Type) else { return Ok(None) };
        let written = crate::shapes::spelling(file, nodes[written].span);
        let ty = match written.strip_suffix('?') {
            Some(bare) => self.present_type(index, bare),
            None => annotation(&mut self.module, self.shapes, &self.items, index, file, node)?.unwrap_or(Type::Dynamic),
        };
        if matches!(ty, Type::Dynamic | Type::Frozen | Type::Null | Type::Unit) {
            return Ok(None);
        }
        let name = nodes[node].name.and_then(|name| name.text(file.source)).ok_or("missing name of a field")?;
        // It has no value before it gets its first one.
        let starts_null = nodes[node].kind == N::Var && classes::default_value(file, node).is_none();
        let or_null = written.ends_with('?') || starts_null || matches!(ty, Type::Class(_) | Type::Enum(_));
        Ok(Some(DeclaredField { name: name.to_owned(), ty, or_null }))
    }

    /// What [`Op::MadeAs`] gives for the objects that have one of these fields.
    fn kinds_with(&self, name: &str, fields: &[(usize, NodeId)]) -> Vec<i64> {
        let classes = (0..self.module.classes.len() as u32).filter(|&class| {
            self.declared(class, name).is_some_and(|field| fields.contains(&field))
        });
        let components = self.shapes.shapes.iter().enumerate().filter(|(_, shape)| {
            let is_it = |field: &crate::shapes::Field| fields.contains(&(field.site.file, field.node));
            shape.is_component && shape.fields.iter().any(is_it)
        });
        classes.map(i64::from).chain(components.map(|(id, _)| COMPONENT_KIND + id as i64)).collect()
    }
}
