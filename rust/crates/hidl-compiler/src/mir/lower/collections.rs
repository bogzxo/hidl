use super::*;

impl Body<'_, '_, '_> {
    fn bindings(&self, id: NodeId) -> Vec<Slot> {
        let frame = self.id.0 as usize;
        self.cx.res.frames[frame]
            .slots
            .iter()
            .enumerate()
            .filter_map(|(index, b)| (b.node == id).then_some(Slot { frame, index }))
            .collect()
    }
    pub(super) fn destructure(&mut self, id: NodeId) -> Result<()> {
        let ast = &self.file.ast;
        let [pattern, rhs] = ast.nodes[id].children[..] else {
            return Err("unsupported destructuring pattern");
        };
        let slots = self.bindings(id);
        let target = &ast.nodes[pattern];
        if target.kind != N::Pattern
            || target
                .children
                .iter()
                .any(|&c| ast.nodes[c].kind != N::Name)
            || slots.is_empty()
        {
            return Err("nested pattern");
        }
        let mut values = vec![];
        if target.span.text(self.file.source).unwrap().starts_with('(') {
            let tuple = &ast.nodes[rhs];
            if tuple.kind != N::Tuple || tuple.children.len() != slots.len() {
                return Err("tuple arity");
            }
            for &item in &tuple.children {
                values.push(self.expr(item, None)?);
            }
        } else {
            let value = self.expr(rhs, Some(Type::Dynamic))?;
            for &slot in &slots {
                let b = self.cx.res.binding(slot);
                values.push(self.emit(
                    Op::Member(b.name.clone()),
                    &[value],
                    Type::Dynamic,
                    b.site.span,
                )?);
            }
        }
        for (slot, v) in slots.into_iter().zip(values) {
            self.bind(slot, v, self.cx.res.binding(slot).site.span)?;
        }
        Ok(())
    }

    pub(super) fn object(&mut self, id: NodeId, expected: Option<Type>, s: Span) -> Result<Value> {
        let map = if let Some(Type::Map(element)) = expected {
            Some(element.ty())
        } else {
            None
        };
        let obj = self.emit(
            if map.is_some() { Op::Map } else { Op::Object },
            &[],
            Type::Dynamic,
            s,
        )?;
        let ast = &self.file.ast;
        for &child in &ast.nodes[id].children {
            let n = &ast.nodes[child];
            match n.kind {
                N::Property if matches!(n.children.len(), 1 | 2) => {
                    let raw_key = n
                        .name
                        .and_then(|s| s.text(self.file.source))
                        .ok_or("missing key")?;
                    if n.children.len() == 2
                        && ast.tokens_in(ast.nodes[n.children[0]].span).len() != 1
                    {
                        return Err("qualified field");
                    }
                    let key = crate::graph::decode(raw_key).unwrap_or_else(|| raw_key.to_owned());
                    let key = self.emit(Op::Str(key), &[], Type::Str, n.span)?;
                    let key = self.coerce(key, Type::Dynamic, n.span)?;
                    let val_node = n.children[n.children.len() - 1];
                    let v = self.expr(val_node, map)?;
                    let value = self.coerce(v, Type::Dynamic, n.span)?;
                    self.emit(Op::Put, &[obj, key, value], Type::Unit, n.span)?;
                }
                N::Spread => {
                    let value = self.expr(n.children[0], Some(Type::Dynamic))?;
                    self.emit(Op::Spread, &[obj, value], Type::Unit, n.span)?;
                }
                _ => return Err("object property required"),
            }
        }
        Ok(obj)
    }
    pub(super) fn slice(&mut self, c: &[NodeId], s: Span) -> Result<Value> {
        let ast = &self.file.ast;
        let target = self.expr(c[0], Some(Type::Dynamic))?;
        let mut from_end = [false; 2];
        let mut args = Args::new();
        args.push(target);
        let gap = Span {
            start: ast.nodes[c[0]].span.end,
            end: c.get(1).map_or(s.end, |&id| ast.nodes[id].span.start),
        };
        let mut bounds = c[1..].iter();
        let missing_start = ast
            .tokens_in(gap)
            .iter()
            .any(|t| t.span.text(self.file.source) == Some(".."));
        for (i, reverse) in from_end.iter_mut().enumerate() {
            let next = if i == 0 && missing_start {
                None
            } else {
                bounds.next()
            };
            let arg = if let Some(&id) = next {
                let bound = &ast.nodes[id];
                *reverse = bound.kind == N::FromEnd;
                self.expr(
                    if *reverse { bound.children[0] } else { id },
                    Some(Type::Int),
                )?
            } else {
                self.emit(Op::Null, &[], Type::Null, s)?
            };
            args.push(arg);
        }
        self.emit(
            Op::Slice {
                lower_end: from_end[0],
                upper_end: from_end[1],
            },
            &args,
            Type::Dynamic,
            s,
        )
    }

    // Lower list callbacks into ordinary budgeted control flow. Snapshot
    // once so a callback can safely append to an alias of its input.
    pub(super) fn transform(
        &mut self,
        source: Value,
        el: Element,
        expr: NodeId,
        filter: bool,
        s: Span,
    ) -> Result<Value> {
        let node = &self.file.ast.nodes[expr];
        let callback = if node.kind == N::Lambda {
            let id = self.cx.owners[&(self.index, expr)];
            let f = &mut self.cx.module.functions[id];
            if f.params.len() != 1 {
                return Err("list callback expects one parameter");
            }
            if node.name.is_some() {
                f.params[0] = el.ty()
            }
            Some((self.closure(expr, node.span)?, id))
        } else {
            None
        };
        if filter && self.typed() {
            return self.typed_filter(source, el, expr, callback, s);
        }
        let input = self.coerce(source, Type::Dynamic, s)?;
        let null = self.emit(Op::Null, &[], Type::Null, s)?;
        let items = self.emit(
            Op::Slice {
                lower_end: false,
                upper_end: false,
            },
            &[input, null, null],
            Type::Dynamic,
            s,
        )?;
        let out = self.emit(Op::List, &[], Type::Dynamic, s)?;
        let len = self.emit(Op::Member("length".into()), &[items], Type::Dynamic, s)?;
        let bound = self.coerce(len, Type::Int, s)?;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let cursor = self.builder.var(Type::Int);
        self.builder.write(self.here()?, cursor, zero)?;
        let head = self.builder.block();
        let body = self.builder.block();
        let exit = self.builder.block();
        self.jump(head, &[], s)?;
        self.current = Some(head);
        let i = self.builder.read(head, cursor)?;
        let test = self.binary("<", i, bound, s)?;
        self.branch(test, body, exit, s)?;
        self.enter(body)?;
        let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
        let next = self.binary("+", i, one, s)?;
        self.builder.write(body, cursor, next)?;
        let index = self.coerce(i, Type::Dynamic, s)?;
        let item = self.emit(Op::Index, &[items, index], Type::Dynamic, s)?;
        let transformed = if let Some((callee, id)) = callback {
            let f = &self.cx.module.functions[id];
            let (arg, ty) = (f.params[0], f.result);
            let value = self.coerce(item, arg, s)?;
            self.emit(Op::Call, &[callee, value], ty, node.span)?
        } else {
            let value = self.coerce(item, el.ty(), s)?;
            let prev = self.implicit.replace(value);
            let result = self.expr(expr, None)?;
            self.implicit = prev;
            result
        };
        let mut result_type = Type::List(el);
        let value = if filter {
            let keep = self.coerce(transformed, Type::Bool, node.span)?;
            let push = self.builder.block();
            self.branch(keep, push, head, node.span)?;
            self.enter(push)?;
            item
        } else {
            result_type = match self.builder.ty(transformed)? {
                Type::Str => Type::List(Element::Text),
                Type::Int => Type::List(Element::Int),
                Type::Bool => Type::List(Element::Bool),
                Type::F32 => Type::List(Element::F32),
                Type::F64 => Type::List(Element::F64),
                Type::Record(id) => Type::List(Element::Record(id)),
                Type::Measure(u) => Type::List(Element::Measure(u)),
                Type::Motion => Type::List(Element::Motion),
                other if self.typed() => Element::of(other)
                    .filter(|e| self.items_hold(*e))
                    .map_or(Type::Dynamic, Type::List),
                _ => Type::Dynamic,
            };
            self.coerce(transformed, Type::Dynamic, s)?
        };
        self.emit(Op::Push, &[out, value], Type::Unit, s)?;
        self.jump(head, &[], s)?;
        self.builder.seal(head)?;
        self.enter(exit)?;
        self.coerce(out, result_type, s)
    }

    // Freeze entries before executing the body. Flatten [key,value,...] so
    // each visit is two indexed loads and does not allocate a pair object.
    pub(super) fn iterate(&mut self, c: &[NodeId], s: Span) -> Result<()> {
        let slots = self.bindings(c[0]);
        if !(1..=2).contains(&slots.len()) {
            return Err("iteration arity");
        }
        let value = if self.typed() && self.file.ast.nodes[c[1]].kind != N::Conditional {
            let value = self.expr(c[1], None)?;
            if let Type::List(el) = self.builder.ty(value)? {
                return self.iterate_list(value, el, &slots, c[2], s);
            }
            self.coerce(value, Type::Dynamic, self.file.ast.nodes[c[1]].span)?
        } else {
            self.expr(c[1], Some(Type::Dynamic))?
        };
        let entries = self.emit(Op::Entries, &[value], Type::Dynamic, s)?;
        let length = self.emit(Op::Member("length".into()), &[entries], Type::Dynamic, s)?;
        let bound = self.coerce(length, Type::Int, s)?;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let cursor = self.builder.var(Type::Int);
        self.builder.write(self.here()?, cursor, zero)?;
        let head = self.builder.block();
        let body = self.builder.block();
        let exit = self.builder.block();
        self.jump(head, &[], s)?;
        self.current = Some(head);
        let i = self.builder.read(head, cursor)?;
        let test = self.binary("<", i, bound, s)?;
        self.branch(test, body, exit, s)?;
        self.enter(body)?;
        let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
        let index = self.binary("+", i, one, s)?;
        let next = self.binary("+", index, one, s)?;
        self.builder.write(body, cursor, next)?;
        for (&slot, &position) in slots.iter().rev().zip(&[index, i]) {
            let span = self.cx.res.binding(slot).site.span;
            let key = self.coerce(position, Type::Dynamic, span)?;
            let v = self.emit(Op::Index, &[entries, key], Type::Dynamic, span)?;
            self.bind(slot, v, span)?;
        }
        self.loops.push((head, exit));
        self.statement(c[2])?;
        self.loops.pop();
        if self.current.is_some() {
            self.jump(head, &[], s)?;
        }
        self.builder.seal(head)?;
        self.enter(exit)
    }
}
