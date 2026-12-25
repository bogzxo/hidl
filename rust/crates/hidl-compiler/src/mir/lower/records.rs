use super::{reading::Wanted, *};
use crate::shapes::{Field, Source as Init};

impl Body<'_, '_, '_> {
    pub(super) fn overlay(
        &mut self,
        id: u32,
        original: Option<Value>,
        body: NodeId,
        s: Span,
    ) -> Result<Value> {
        // Keep the source immutable. Replacement preserves
        // existing key positions, then use the normal conversion boundary.
        let obj = self.emit(Op::Object, &[], Type::Dynamic, s)?;
        if let Some(base) = original {
            let value = self.coerce(base, Type::Dynamic, s)?;
            self.emit(Op::Spread, &[obj, value], Type::Unit, s)?;
        }
        let ast = &self.file.ast;
        let mut explicit = BTreeSet::new();
        for &child in &ast.nodes[body].children {
            let n = &ast.nodes[child];
            let name = n
                .name
                .and_then(|key| key.text(self.file.source))
                .or_else(|| {
                    (n.kind == N::Computed)
                        .then(|| n.children.first())
                        .flatten()
                        .and_then(|&cid| ast.nodes[cid].span.text(self.file.source))
                })
                .ok_or("missing overlay key")?;
            if !explicit.insert(name) {
                return Err("duplicate overlay key");
            }
            let shape = &self.cx.shapes.shapes[id as usize];
            if !shape.open && shape.field(name).is_none() {
                return Err("unknown overlay key");
            }
            let expected_for = |this: &mut Self, expr_id: NodeId| -> Result<Option<Type>> {
                let shape = &this.cx.shapes.shapes[id as usize];
                let Some(f) = shape.field(name) else {
                    return Ok(None);
                };
                if f.ty.starts_with('(') {
                    annotation(
                        &mut this.cx.module,
                        this.cx.shapes,
                        &this.cx.items,
                        f.site.file,
                        &this.cx.res.files[f.site.file],
                        f.node,
                    )
                } else {
                    Ok(Element::parse(f.ty.trim_end_matches('?'))
                        .map(Element::ty)
                        .filter(|t| {
                            matches!(t, Type::Measure(_) | Type::Motion)
                                && (!f.ty.ends_with('?')
                                    || this.file.ast.nodes[expr_id].kind == N::Literal
                                        && this.file.ast.nodes[expr_id].span.text(this.file.source)
                                            != Some("null"))
                        }))
                }
            };
            let value = match n.kind {
                N::Flag => self.emit(Op::Bool(true), &[], Type::Bool, n.span)?,
                N::Property
                    if n.children.len() == 2
                        && ast.tokens_in(ast.nodes[n.children[0]].span).len() == 1 =>
                {
                    let rhs = n.children[1];
                    let expected = expected_for(self, rhs)?;
                    let field = self.cx.shapes.shapes[id as usize].field(name);
                    // `with { mood: calm }` names a case like `Hero { mood: calm }` does.
                    let case =
                        match field.filter(|_| !self.cx.refs.contains_key(&(self.index, rhs))) {
                            Some(field) => self.contextual_case(
                                field.site.file,
                                &field.ty,
                                self.file,
                                rhs,
                                n.span,
                            )?,
                            None => None,
                        };
                    match case {
                        Some(case) => case,
                        None => self.expr(rhs, expected)?,
                    }
                }
                N::Computed if n.children.len() >= 2 => {
                    let rhs = *n.children.last().unwrap();
                    let expected = expected_for(self, rhs)?;
                    self.expr(rhs, expected)?
                }
                N::Computed if n.children.len() == 1 => {
                    let rhs = n.children[0];
                    let expected = expected_for(self, rhs)?;
                    self.expr(rhs, expected)?
                }
                _ => return Err("unsupported overlay property"),
            };
            let value = self.coerce(value, Type::Dynamic, n.span)?;
            let key = self.emit(Op::Str(name.to_owned()), &[], Type::Str, n.span)?;
            let key = self.coerce(key, Type::Dynamic, n.span)?;
            self.emit(Op::Put, &[obj, key, value], Type::Unit, n.span)?;
        }
        self.materialize(obj, id, s)
    }
    pub(super) fn record(&mut self, id: NodeId) -> Result<Value> {
        let plan = &self.cx.shapes.constructions[&(self.index, id)];
        let shape = &self.cx.shapes.shapes[plan.shape];
        if self.receivers.len() >= 16 {
            return Err("struct nesting limit");
        }
        self.cx.expanded_fields += plan.fields.len();
        if self.cx.expanded_fields > 65536 {
            return Err("struct expansion limit");
        }
        self.receivers.push(BTreeMap::new());
        let s = self.file.ast.nodes[id].span;
        for &i in &plan.evaluation {
            let item = &plan.fields[i];
            let field = shape.field(&item.name);
            let span = if item.site.file == self.index
                && item.site.span.start >= s.start
                && item.site.span.end <= s.end
            {
                item.site.span
            } else {
                s
            };
            // What is written in the literal sees the `this` around it. Only default values see the new struct.
            let outside = matches!(item.source, Init::Explicit(_))
                .then(|| self.receivers.pop())
                .flatten();
            let value = match item.source {
                Init::Null => self.emit(Op::Null, &[], Type::Null, span)?,
                Init::Flag => self.emit(Op::Bool(true), &[], Type::Bool, span)?,
                Init::Explicit(expr) if field.is_none() => self.expr(expr, None)?,
                source => {
                    let field = field.ok_or("missing field declaration")?;
                    let declaration = &self.cx.res.files[field.site.file];
                    let expr = match source {
                        Init::Explicit(x) => x,
                        Init::Default => field.default.ok_or("missing default")?,
                        _ => unreachable!(),
                    };
                    let input = if matches!(source, Init::Default) {
                        declaration
                    } else {
                        self.file
                    };
                    let is_default = matches!(source, Init::Default);
                    if is_default
                        && (self.cx.active_defaults.len() >= 8
                            || !self.cx.active_defaults.insert((field.site.file, expr)))
                    {
                        return Err("cyclic or deeply nested struct default");
                    }
                    let ty = if field.ty.ends_with('?') {
                        if input.ast.nodes[expr].span.text(input.source) == Some("null") {
                            Type::Null
                        } else {
                            let name = field.ty.trim_end_matches('?');
                            let name = name.strip_prefix("ref").unwrap_or(name);
                            self.cx.present_type(field.site.file, name)
                        }
                    } else {
                        annotation(
                            &mut self.cx.module,
                            self.cx.shapes,
                            &self.cx.items,
                            field.site.file,
                            declaration,
                            field.node,
                        )?
                        .ok_or("missing field type")?
                    };
                    let source_file = if is_default {
                        field.site.file
                    } else {
                        self.index
                    };
                    let value = if !self.cx.refs.contains_key(&(source_file, expr))
                        && let Some(value) =
                            self.contextual_case(field.site.file, &field.ty, input, expr, span)?
                    {
                        value
                    } else if is_default
                        && (field.site.file != self.index
                            || input.ast.nodes[expr].span.start
                                < self.builder.function().span.start
                            || input.ast.nodes[expr].span.end > self.builder.function().span.end)
                    {
                        self.scoped_default(field, expr, ty, s)?
                    } else if field.ty.ends_with('?')
                        && !matches!(
                            input.ast.nodes[expr].kind,
                            N::List | N::Literal | N::Object | N::Table | N::Tuple
                        )
                    {
                        let v = self.expr(expr, Some(Type::Dynamic))?;
                        self.check_field(v, field, ty, span)?
                    } else {
                        self.expr(expr, Some(ty))?
                    };
                    if is_default {
                        self.cx.active_defaults.remove(&(field.site.file, expr));
                    }
                    value
                }
            };
            self.receivers.extend(outside);
            self.check_range(field, value, span)?;
            self.receivers
                .last_mut()
                .unwrap()
                .insert(item.name.clone(), value);
        }
        let values = self.receivers.pop().unwrap();
        let mut args = Args::new();
        for item in &plan.fields {
            let span = if item.site.file == self.index
                && item.site.span.start >= s.start
                && item.site.span.end <= s.end
            {
                item.site.span
            } else {
                s
            };
            args.push(self.emit(Op::Str(item.name.clone()), &[], Type::Str, span)?);
            args.push(values[&item.name]);
        }
        let explicit = plan
            .fields
            .iter()
            .take_while(|item| matches!(item.source, Init::Flag | Init::Explicit(_)))
            .count();
        let op = if explicit == plan.fields.len() {
            Op::Record(plan.shape as u32)
        } else {
            Op::PartialRecord(plan.shape as u32, explicit as u32)
        };
        self.emit(op, &args, Type::Record(plan.shape as u32), s)
    }

    // A default outside the current function must run against its declaring module's globals
    // and report that module's source sites, even when called from elsewhere.
    fn scoped_default(
        &mut self,
        field: &Field,
        expr: NodeId,
        ty: Type,
        site: Span,
    ) -> Result<Value> {
        let file = &self.cx.res.files[field.site.file];
        let mut f = Function::new(
            format!(
                "<default:{}:{}:{}>",
                field.name,
                field.site.span.start,
                self.cx.module.functions.len()
            ),
            Source(field.site.file as u32),
            file.ast.nodes[expr].span,
        );
        f.result = ty;
        let mut args = Args::new();
        for (key, _) in &field.dependencies {
            let arg = *self
                .receivers
                .last()
                .unwrap()
                .get(key)
                .ok_or("missing default dependency")?;
            f.params.push(self.builder.ty(arg)?);
            args.push(arg);
        }
        let id = self.cx.module.functions.push(f.clone());
        let builder = Builder::new(f)?;
        let receiver = field
            .dependencies
            .iter()
            .map(|(key, _)| key.clone())
            .zip(builder.function().blocks[Block(0)].params.iter().copied())
            .collect();
        let mut helper = Body {
            implicit: None,
            receiver_cell: None,
            cx: self.cx,
            file,
            index: field.site.file,
            id,
            builder,
            current: Some(Block(0)),
            locals: BTreeMap::new(),
            loops: vec![],
            result: Some(ty),
            present: BTreeMap::new(),
            held: BTreeMap::new(),
            tuples: BTreeMap::new(),
            failed: false,
            receivers: vec![receiver],
        };
        let value = helper.expr(expr, Some(ty))?;
        helper.ret(Some(value), file.ast.nodes[expr].span)?;
        self.cx.module.functions[id] = helper.builder.finish()?;
        args.insert(0, self.emit(Op::Function(id), &[], Type::Func(id), site)?);
        self.emit(Op::Call, &args, ty, site)
    }
}

impl Body<'_, '_, '_> {
    fn check_range(&mut self, field: Option<&Field>, value: Value, span: Span) -> Result<()> {
        if let Some((field, (lo, hi))) = field.and_then(|field| Some((field, field.range?))) {
            // Between two whole numbers a whole one is outside of `0.5` where it is outside of `1`.
            let whole = |op: &str, bound: f64| if op == ">=" { bound.ceil() } else { bound.floor() } as i64;
            for (op, bound) in [(">=", lo), ("<=", hi)] {
                let (constant, ty) = match self.builder.ty(value)? {
                    ty @ Type::Measure(Unit::Frames) => (Op::Measure(whole(op, bound) as u64), ty),
                    ty @ Type::F32 => (Op::F32((bound as f32).to_bits()), ty),
                    ty @ Type::F64 => (Op::F64(bound.to_bits()), ty),
                    _ => (Op::Int(whole(op, bound)), Type::Int),
                };
                let b = self.emit(constant, &[], ty, span)?;
                let ok = self.binary(op, value, b, span)?;
                let good = self.builder.block();
                let bad = self.builder.block();
                self.branch(ok, good, bad, span)?;
                self.enter(bad)?;
                self.refused(format!("'{}' goes from {lo} to {hi}, and this is outside of that.", field.name), span)?;
                self.enter(good)?;
            }
        }
        Ok(())
    }
    /// Ends the block with a fault that says this.
    pub(super) fn refused(&mut self, sentence: String, s: Span) -> Result<()> {
        let sentences = &mut self.cx.module.sentences;
        let at = sentences.iter().position(|known| *known == sentence).unwrap_or_else(|| {
            sentences.push(sentence);
            sentences.len() - 1
        });
        self.end(Term::Trap(TrapKind::Said(at as u32)), s)
    }

    fn check_field(&mut self, v: Value, f: &Field, ty: Type, s: Span) -> Result<Value> {
        if !f.ty.ends_with('?') {
            return self.coerce(v, ty, s);
        }
        let done = self.builder.block();
        let param = self.builder.param(done, Type::Dynamic)?;
        let present = self.builder.block();
        let null = self.emit(Op::IsNull, &[v], Type::Bool, s)?;
        self.end(
            Term::Branch(null, [Edge::new(done, &[v]), Edge::new(present, &[])]),
            s,
        )?;
        self.enter(present)?;
        let checked = self.coerce(v, ty, s)?;
        let boxed = self.coerce(checked, Type::Dynamic, s)?;
        self.jump(done, &[boxed], s)?;
        self.enter(done)?;
        Ok(param)
    }

    // Use ordinary MIR calls for defaults and recursive nominal checks.
    // A dynamic cycle therefore consumes the normal VM call and step budgets.
    pub(super) fn materialize(&mut self, input: Value, id: u32, s: Span) -> Result<Value> {
        let target = self.cx.converter(id)?;
        let fun = self.emit(Op::Function(target), &[], Type::Func(target), s)?;
        self.emit(Op::Call, &[fun, input], Type::Record(id), s)
    }
}
impl Context<'_, '_> {
    /// The type of a field with a `?` once it isn't null, `name` being without the mark.
    fn present_type(&self, file: usize, name: &str) -> Type {
        let element = |name: &str| {
            Element::parse(name).or_else(|| self.items.parse(file, name))
        };
        let within = |start: &str| name.strip_prefix(start)?.strip_suffix('>');
        let nominal = self
            .shapes
            .nominal(file, name)
            .or_else(|| Element::parse(name).map(Element::ty));
        nominal
            .or_else(|| self.items.named(name).only())
            .or_else(|| within("list<").and_then(element).map(Type::List))
            .or_else(|| within("map<text,").and_then(|name| self.items.entry(file, name)).map(Type::Map))
            .unwrap_or(match name {
                "vec2" | "Vec2" => Type::Vec2,
                "vec3" | "Vec3" => Type::Vec3,
                "vec4" | "Vec4" => Type::Vec4,
                "quat" => Type::Quat,
                "mat4" => Type::Mat4,
                // Checked where it is used, as a field of this type without the mark is.
                _ => Type::Dynamic,
            })
    }

    fn converter(&mut self, id: u32) -> Result<FnId> {
        if let Some(&target) = self.conversions.get(&id) {
            return Ok(target);
        }
        let shape = &self.shapes.shapes[id as usize];
        let index = shape.site.file;
        let file = &self.res.files[index];
        let mut f = Function::new(
            format!("<check:{}>", shape.name),
            Source(index as u32),
            file.ast.nodes[file.ast.root].span,
        );
        f.params.push(Type::Dynamic);
        f.result = Type::Record(id);
        let target = self.module.functions.push(f);
        self.conversions.insert(id, target);
        Ok(target)
    }
    pub(super) fn reload_conversions(&mut self) -> Result<()> {
        for id in 0..self.shapes.shapes.len() {
            if !self.shapes.shapes[id].complex {
                self.converter(id as u32)?;
            }
        }
        self.compile_conversions()
    }
}

impl Body<'_, '_, '_> {
    /// Make a struct of an object with its fields. Those that data was `read` into may have to be finished before.
    pub(super) fn conversion(&mut self, id: u32, read: Option<&[Wanted]>) -> Result<()> {
        let shape = &self.cx.shapes.shapes[id as usize];
        let span = shape.site.span;
        let input = self.builder.function().blocks[Block(0)].params[0];
        if read.is_none() {
            let existing = self.emit(Op::RecordInput(id), &[input], Type::Bool, span)?;
            let yes = self.builder.block();
            let no = self.builder.block();
            self.branch(existing, yes, no, span)?;
            self.enter(yes)?;
            let original = self.emit(Op::Guard, &[input], Type::Record(id), span)?;
            self.ret(Some(original), span)?;
            self.enter(no)?;
        }
        for i in shape.default_order()? {
            let field = &shape.fields[i];
            let s = field.site.span;
            let nullable = field.ty.ends_with('?');
            let ty = if nullable {
                let name = field.ty.trim_end_matches('?');
                let name = name.strip_prefix("ref").unwrap_or(name);
                self.cx.present_type(self.index, name)
            } else {
                annotation(
                    &mut self.cx.module,
                    self.cx.shapes,
                    &self.cx.items,
                    self.index,
                    self.file,
                    field.node,
                )?
                .ok_or("missing field type")?
            };
            let has = self.emit(Op::Has(field.name.clone()), &[input], Type::Bool, s)?;
            let yes = self.builder.block();
            let no = self.builder.block();
            let join = self.builder.block();
            let result_ty = if nullable { Type::Dynamic } else { ty };
            let result = self.builder.param(join, result_ty)?;
            self.branch(has, yes, no, s)?;
            self.enter(yes)?;
            let mut value =
                self.emit(Op::Member(field.name.clone()), &[input], Type::Dynamic, s)?;
            if let Some(read) = read {
                value = self.finish_read(value, &read[i], s)?;
            }
            let value = self.check_field(value, field, ty, s)?;
            self.jump(join, &[value], s)?;
            self.enter(no)?;
            if let Some(expr) = field.default {
                let value = if nullable {
                    let v = self.expr(expr, Some(Type::Dynamic))?;
                    self.check_field(v, field, ty, s)?
                } else {
                    self.expr(expr, Some(ty))?
                };
                self.jump(join, &[value], s)?;
            } else if nullable {
                let null = self.emit(Op::Null, &[], Type::Null, s)?;
                let null = self.coerce(null, Type::Dynamic, s)?;
                self.jump(join, &[null], s)?;
            } else {
                let of = &shape.name;
                self.refused(format!("'{}' is missing, and {of} has no value for it to start with.", field.name), s)?;
            }
            self.enter(join)?;
            self.check_range(Some(field), result, s)?;
            self.receivers[0].insert(field.name.clone(), result);
        }
        let mut args = Args::new();
        args.push(input);
        for field in &shape.fields {
            args.push(self.receivers[0][&field.name]);
        }
        let record = self.emit(Op::Materialize(id), &args, Type::Record(id), span)?;
        self.ret(Some(record), span)
    }
}

impl Context<'_, '_> {
    // Queue newly discovered converters, including recursive references.
    pub(super) fn compile_conversions(&mut self) -> Result<()> {
        let mut done = self
            .conversions
            .iter()
            .filter_map(|(k, &id)| (!self.module.functions[id].blocks.is_empty()).then_some(*k))
            .collect::<BTreeSet<_>>();
        while let Some((&record, &id)) = self.conversions.iter().find(|(k, _)| !done.contains(*k)) {
            done.insert(record);
            let f = self.module.functions[id].clone();
            let index = f.source.0 as usize;
            let file = &self.res.files[index];
            let mut body = Body {
                implicit: None,
                receiver_cell: None,
                cx: self,
                file,
                index,
                id,
                builder: Builder::new(f)?,
                current: Some(Block(0)),
                locals: BTreeMap::new(),
                loops: vec![],
                result: Some(Type::Record(record)),
                present: BTreeMap::new(),
                held: BTreeMap::new(),
                tuples: BTreeMap::new(),
                failed: false,
                receivers: vec![BTreeMap::new()],
            };
            body.conversion(record, None)?;
            self.module.functions[id] = body.builder.finish()?;
        }
        Ok(())
    }
}
