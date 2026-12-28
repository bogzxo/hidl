//! `me.position.x += 1`, `velocity.y = 0`, `points[next()].x = 3`: one part of a
//! vector or of a tuple. Both are values, so the whole of it is read, one with
//! the new part is made, and that is written where the old one stood. What
//! stands in front of it is worked out once.
use super::*;

/// Whether a vector or a tuple can have parts of this name.
pub(super) fn may_be_part(name: &str) -> bool {
    matches!(name, "r" | "g" | "b" | "a")
        || (1..=4).contains(&name.len()) && name.bytes().all(|c| b"xyzw".contains(&c))
}

/// Which part it is.
fn place(name: &str) -> Option<usize> {
    match name {
        "x" | "r" => Some(0),
        "y" | "g" => Some(1),
        "z" | "b" => Some(2),
        "w" | "a" => Some(3),
        _ => None,
    }
}

impl<'r> Body<'_, 'r, '_> {
    pub(super) fn written(&self, id: NodeId) -> &'r str {
        self.file.ast.nodes[id]
            .span
            .text(self.file.source)
            .unwrap_or("")
    }

    /// `lhs = rhs` where `lhs` ends in `.x` or another name a part can have.
    pub(super) fn assign_part(
        &mut self,
        lhs: NodeId,
        name: &str,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<()> {
        let outer = self.held.clone();
        let done = self.set_part(lhs, name, rhs, op, span);
        self.held = outer;
        done
    }

    fn set_part(
        &mut self,
        lhs: NodeId,
        name: &str,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<()> {
        let of = self.file.ast.nodes[lhs].children[0];
        let kept = self.keeps_value(of);
        if kept {
            self.hold(of)?;
        }
        let (whole, mut known) = self.whole(of)?;
        let in_struct = self.field_of_struct(of)?;
        if known == Type::Dynamic {
            known = in_struct.unwrap_or(known);
        }
        let member = &self.file.ast.nodes[lhs];
        if known.is_vec() || matches!(known, Type::Tuple | Type::Product(_)) {
            self.known_member(known, member)?;
            let Some(at) = place(name) else {
                let of = self.written(of);
                let message = format!("Only one component can be set at a time: `{of}.x = …;`.");
                return self.refuse(span, message);
            };
            self.can_store((of, in_struct.is_some()), known, name, rhs, op, span)?;
            let made = match known.is_vec() {
                true => self.vector_with((of, whole), known, at, rhs, op, span)?,
                false => self.tuple_with((of, whole), known, at, rhs, op, span)?,
            };
            self.held.insert(lhs, made);
            return self.store(of, lhs, "=", span);
        }
        if known.spatial() {
            let message = match known {
                Type::Quat => format!(
                    "A rotation can only be replaced as a whole: `{} = quat.from_euler(pitch, yaw, roll);`.",
                    self.written(of)
                ),
                _ => "A matrix can only be replaced as a whole.".into(),
            };
            return self.refuse(span, message);
        }
        let event = self
            .cx
            .class_events
            .values()
            .any(|events| events.contains(name));
        // An object in a struct changes as any other, and a value there never does.
        let is_number = self.answers().numbers.contains_key(&(self.index, lhs));
        if known != Type::Dynamic || !kept || event || in_struct.is_some() || is_number {
            return self.assign_member_of(whole, lhs, name, rhs, op, span);
        }
        self.set_part_of_any(whole, lhs, name, rhs, op, span)
    }

    /// The vector or whatever else stands at `of`, and what it is known to be.
    pub(super) fn whole(&mut self, of: NodeId) -> Result<(Value, Type)> {
        let whole = self.expr(of, None)?;
        let ty = self.builder.ty(whole)?;
        let host = self.host_type(of).map(|ty| ty.trim_end_matches('?'));
        let known = match (ty, self.present.get(&whole), host) {
            (Type::Dynamic, Some(&ty), _) if ty.is_vec() => {
                let whole = self.coerce(whole, ty, self.file.ast.nodes[of].span)?;
                return Ok((whole, ty));
            }
            // In 2D a pair of numbers can stand there too.
            (Type::Dynamic, _, Some("vec2")) => Type::Vec2,
            (Type::Dynamic, _, Some("vec3")) => Type::Vec3,
            (Type::Dynamic, _, Some("vec4")) => Type::Vec4,
            (Type::Dynamic, _, Some("quat")) => Type::Quat,
            _ => ty,
        };
        Ok((whole, known))
    }

    /// Whether working out the value at `id` can change something else, as
    /// `jump()` may do in `velocity.y = jump();`.
    fn may_change(&self, id: NodeId) -> bool {
        let ast = &self.file.ast;
        let mut todo = vec![id];
        while let Some(id) = todo.pop() {
            let node = &ast.nodes[id];
            let text = |span: Option<Span>| span.and_then(|span| span.text(self.file.source));
            let changes = match node.kind {
                N::Call | N::Assignment => true,
                N::Unary => text(node.operator) == Some("await"),
                N::Name | N::Member => {
                    let name = text(node.name).unwrap_or_else(|| self.written(id));
                    self.cx.computed.contains_key(name)
                }
                _ => false,
            };
            if changes {
                return true;
            }
            todo.extend(&node.children);
        }
        false
    }

    /// Works out what stands in front of the last name or index of `id`, which
    /// is read now and written later.
    fn hold(&mut self, id: NodeId) -> Result<()> {
        let ast = &self.file.ast;
        let node = &ast.nodes[id];
        match node.kind {
            N::Member if !self.cx.refs.contains_key(&(self.index, id)) => {
                let of = node.children[0];
                if self.written(of) != "this" && !self.is_base(of) {
                    self.hold(of)?;
                    let object = self.expr(of, None)?;
                    let ty = self.builder.ty(object)?;
                    let is_value = ty.is_vec() || matches!(ty, Type::Tuple | Type::Product(_)) || self.is_item_with_tuple(of);
                    // `pair.x.y = 1`: a place with a value in it is looked at again when that is written.
                    if !(is_value && (self.target(of).is_ok() || self.keeps_value(of))) {
                        self.held.insert(of, object);
                    }
                }
            }
            N::Index => {
                let (list, index) = (node.children[0], node.children[1]);
                let object = self.expr(list, None)?;
                self.held.insert(list, object);
                let at = if self.typed() && matches!(self.builder.ty(object)?, Type::List(_)) {
                    self.index_of(object, index)?
                } else {
                    let object = self.coerce(object, Type::Dynamic, node.span)?;
                    self.key_of(object, index)?
                };
                self.held.insert(index, at);
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether `id` is an item of a list or a map whose declaration says that it holds tuples. The item itself has no
    /// type here.
    fn is_item_with_tuple(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        if node.kind != N::Index {
            return false;
        }
        let Ok(slot) = self.target(node.children[0]) else { return false };
        let binding = self.cx.res.binding(slot);
        let file = &self.cx.res.files[binding.site.file];
        let mut children = file.ast.nodes[binding.node].children.iter();
        let Some(&written) = children.find(|&&child| file.ast.nodes[child].kind == N::Type) else { return false };
        let written = crate::shapes::spelling(file, file.ast.nodes[written].span);
        let written: String = written.split_whitespace().collect();
        written.starts_with("list<(") || written.starts_with("map<text,(")
    }

    /// Whether `id` is a place that can get another value: a `var`, a field or an item.
    fn keeps_value(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        if let Ok(slot) = self.target(id) {
            if let Some((_, kind)) = self.cx.class_member(slot) {
                return kind == N::Var && !self.cx.of_struct(slot);
            }
            let binding = self.cx.res.binding(slot);
            return self.cx.res.files[binding.site.file].ast.nodes[binding.node].kind == N::Var;
        }
        match node.kind {
            N::Index => true,
            N::Member => node.operator.and_then(|dot| dot.text(self.file.source)) == Some("."),
            _ => false,
        }
    }

    /// What the field of a struct at `of` is declared to hold, and nothing for any other place.
    fn field_of_struct(&mut self, of: NodeId) -> Result<Option<Type>> {
        let node = &self.file.ast.nodes[of];
        if node.kind != N::Member {
            return Ok(None);
        }
        let (file, field) = if let Ok(slot) = self.target(of) {
            if !self.cx.of_struct(slot) {
                return Ok(None);
            }
            let binding = self.cx.res.binding(slot);
            (binding.site.file, binding.node)
        } else {
            let Some(&object) = self.held.get(&node.children[0]) else { return Ok(None) };
            let Type::Record(id) = self.builder.ty(object)? else { return Ok(None) };
            let shape = &self.cx.shapes.shapes[id as usize];
            let name = node.name.and_then(|name| name.text(self.file.source)).unwrap_or("");
            let Some(field) = shape.field(name) else { return Ok(None) };
            (shape.site.file, field.node)
        };
        let (shapes, items, res) = (self.cx.shapes, &self.cx.items, self.cx.res);
        let ty = super::annotation(&mut self.cx.module, shapes, items, file, &res.files[file], field)?;
        // `at: vec2?` is a vector as well when it is there.
        let ty = ty.filter(|ty| *ty != Type::Dynamic).or_else(|| super::present(&res.files[file], field));
        Ok(Some(ty.unwrap_or(Type::Dynamic)))
    }

    /// Says what to write instead where the vector `of` can't get another value.
    fn can_store(
        &mut self,
        (of, is_field): (NodeId, bool),
        ty: Type,
        name: &str,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<()> {
        let node = &self.file.ast.nodes[of];
        if is_field {
            if self.written(node.children[0]) == "this" {
                return self.keeps(node.name.and_then(|name| name.text(self.file.source)).unwrap_or(""), span);
            }
            if let Some(&object) = self.held.get(&node.children[0])
                && let Type::Record(id) = self.builder.ty(object)?
            {
                self.keeps_component(id, node.children[0], span)?;
            }
            let (whole, value) = (self.written(of), self.written(rhs));
            let count = match ty {
                Type::Product(id) => self.cx.module.products[id as usize].len(),
                _ => ty.vec_lanes().map_or(0, usize::from),
            };
            let each = ["x", "y", "z", "w"]
                .iter()
                .take(count)
                .map(|&part| match op {
                    _ if place(part) != place(name) => format!("{whole}.{part}"),
                    "=" => value.to_owned(),
                    op => format!("{whole}.{part} {} {value}", &op[..1]),
                });
            let each = each.collect::<Vec<_>>().join(", ");
            let ctor = ty
                .vec_lanes()
                .map_or(String::new(), |lanes| format!("vec{lanes}"));
            let object = self.written(node.children[0]);
            let field = node
                .name
                .and_then(|name| name.text(self.file.source))
                .unwrap_or("");
            let new = format!("{object} = {object} with {{ {field}: {ctor}({each}) }}");
            let message =
                format!("Fields of a struct can't be changed. Create a new one with `{new}`.");
            if count > 0 {
                self.cx.suggestion = Some(new);
            }
            return self.refuse(span, message);
        }
        if self.keeps_value(of) || self.target(of).is_ok() {
            // `store` says that only a `var` can be changed.
            return Ok(());
        }
        let of = self.written(of);
        let message = format!(
            "`{of}` returns a copy, so this change would be lost. Store it in a `var` first."
        );
        self.refuse(span, message)
    }

    /// What the part `old` becomes.
    fn new_part(
        &mut self,
        old: Value,
        ty: Type,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<Value> {
        if op == "=" {
            return self.contextual(rhs, Some(ty));
        }
        let mut by = self.operand(rhs, ty)?;
        if self.builder.ty(by)? == Type::Dynamic && ty.number() {
            // A part of a vector takes any number, as with `=`.
            by = match ty {
                Type::F32 => self.emit(Op::CastNum, &[by], ty, span)?,
                _ => self.coerce(by, ty, span)?,
            };
        }
        self.binary(&op[..1], old, by, span)
    }

    /// What `velocity.y = jump();` changes: the other parts are those from after
    /// the call. With `+=` only the part itself is from before.
    fn after(&mut self, (of, whole): (NodeId, Value), rhs: NodeId) -> Result<Value> {
        match self.may_change(rhs) {
            true => Ok(self.whole(of)?.0),
            false => Ok(whole),
        }
    }

    /// One number of `whole`, which is a vector of the type `ty` or a value that has its names.
    fn lane(&mut self, whole: Value, ty: Type, at: usize, span: Span) -> Result<Value> {
        if self.builder.ty(whole)? == ty {
            return self.emit(Op::VecLane(at as u8), &[whole], Type::F32, span);
        }
        let name = ["x", "y", "z", "w"][at];
        let part = self.emit(Op::Member(name.into()), &[whole], Type::Dynamic, span)?;
        self.emit(Op::CastNum, &[part], Type::F32, span)
    }

    fn vector_with(
        &mut self,
        (of, mut whole): (NodeId, Value),
        ty: Type,
        at: usize,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<Value> {
        let old = match op {
            "=" => whole,
            _ => self.lane(whole, ty, at, span)?,
        };
        let new = self.new_part(old, Type::F32, rhs, op, span)?;
        let of_new = self.builder.ty(new)?;
        if of_new != Type::Dynamic && !of_new.number() {
            return self.not_a(Type::F32, of_new, self.file.ast.nodes[rhs].span);
        }
        whole = self.after((of, whole), rhs)?;
        let mut parts = Args::new();
        for index in 0..ty.vec_lanes().map_or(0, usize::from) {
            // What is set isn't read.
            parts.push(match index == at {
                true => new,
                false => self.lane(whole, ty, index, span)?,
            });
        }
        self.vector(parts, ty, span)
    }

    fn tuple_with(
        &mut self,
        (of, whole): (NodeId, Value),
        ty: Type,
        at: usize,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<Value> {
        let part = match ty {
            Type::Product(id) => self.cx.module.products[id as usize].get(at).copied(),
            _ => None,
        };
        let part = part.unwrap_or(Type::Dynamic);
        let mut whole = self.coerce(whole, Type::Dynamic, span)?;
        let name = ["x", "y", "z", "w"][at];
        let old = self.emit(Op::Member(name.into()), &[whole], Type::Dynamic, span)?;
        let old = self.coerce(old, part, span)?;
        let value = self.new_part(old, part, rhs, op, span)?;
        let value = self.coerce(value, part, self.file.ast.nodes[rhs].span)?;
        let value = self.coerce(value, Type::Dynamic, span)?;
        whole = self.after((of, whole), rhs)?;
        whole = self.coerce(whole, Type::Dynamic, span)?;
        let made = self.with_part(whole, name, value, span)?;
        self.coerce(made, ty, span)
    }

    /// The library makes a vector or a tuple with another part, and gives `null` for everything else.
    fn with_part(&mut self, whole: Value, name: &str, value: Value, span: Span) -> Result<Value> {
        let core = self.emit(Op::Core, &[], Type::Dynamic, span)?;
        let of = self.emit(Op::Member("value".into()), &[core], Type::Dynamic, span)?;
        let make = self.emit(Op::Member("$part".into()), &[of], Type::Dynamic, span)?;
        let name = self.emit(Op::Str(name.into()), &[], Type::Str, span)?;
        let name = self.coerce(name, Type::Dynamic, span)?;
        self.emit(
            Op::CallDyn,
            &[make, whole, name, value],
            Type::Dynamic,
            span,
        )
    }

    /// The same where only the running program knows whether `whole` is a vector or an object that has such a field.
    fn set_part_of_any(
        &mut self,
        whole: Value,
        lhs: NodeId,
        name: &str,
        rhs: NodeId,
        op: &str,
        span: Span,
    ) -> Result<()> {
        let member = &self.file.ast.nodes[lhs];
        let of = member.children[0];
        if self.host_type(of).is_none() {
            self.sets_computed(whole, name, span)?;
        }
        self.engine_member(member, true)?;
        let value = if op == "=" {
            self.handed(rhs)?
        } else {
            let old = self.emit(Op::Member(name.into()), &[whole], Type::Dynamic, span)?;
            let by = self.expr(rhs, Some(Type::Dynamic))?;
            let value = self.binary(&op[..1], old, by, span)?;
            self.coerce(value, Type::Dynamic, span)?
        };
        let (object, other) = (self.builder.block(), self.builder.block());
        let (vector, done) = (self.builder.block(), self.builder.block());
        let has = self.emit(Op::Has(name.into()), &[whole], Type::Bool, span)?;
        self.branch(has, object, other, span)?;
        self.enter(other)?;
        let now = self.after((of, whole), rhs)?;
        let now = self.coerce(now, Type::Dynamic, span)?;
        let made = self.with_part(now, name, value, span)?;
        let none = self.emit(Op::IsNull, &[made], Type::Bool, span)?;
        self.branch(none, object, vector, span)?;
        self.enter(object)?;
        self.put_field(whole, name, value, span)?;
        self.jump(done, &[], span)?;
        self.enter(vector)?;
        self.held.insert(lhs, made);
        self.store(of, lhs, "=", span)?;
        self.jump(done, &[], span)?;
        self.enter(done)
    }
}
