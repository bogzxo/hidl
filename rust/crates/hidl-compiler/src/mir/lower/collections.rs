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
        let children = &ast.nodes[id].children;
        let (pattern, rhs, is_typed) = match children[..] {
            [pattern, rhs] => (pattern, rhs, false),
            [pattern, ty, rhs] if ast.nodes[ty].kind == N::Type => (pattern, rhs, true),
            _ => return Err("unsupported destructuring pattern"),
        };
        let wanted = match is_typed {
            true => {
                let (shapes, items) = (self.cx.shapes, &self.cx.items);
                super::annotation(&mut self.cx.module, shapes, items, self.index, self.file, id)?
            }
            false => None,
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
        let tuple = &ast.nodes[rhs];
        if !target.span.text(self.file.source).unwrap().starts_with('{') {
            if tuple.kind == N::Tuple && !is_typed {
                if tuple.children.len() != slots.len() {
                    return Err("tuple arity");
                }
                for &item in &tuple.children {
                    values.push(self.expr(item, None)?);
                }
            } else {
                // What a function gives or a list holds, by its place there.
                let mut value = self.expr(rhs, wanted)?;
                if let Some(wanted) = wanted {
                    value = self.coerce(value, wanted, tuple.span)?;
                }
                let parts = match wanted {
                    Some(Type::Product(id)) => self.cx.module.products[id as usize].clone(),
                    _ => vec![],
                };
                let value = self.coerce(value, Type::Dynamic, tuple.span)?;
                for (place, &slot) in slots.iter().enumerate() {
                    let at = self.cx.res.binding(slot).site.span;
                    let index = self.emit(Op::Int(place as i64), &[], Type::Int, at)?;
                    let index = self.coerce(index, Type::Dynamic, at)?;
                    let part = self.emit(Op::Index, &[value, index], Type::Dynamic, at)?;
                    values.push(self.coerce(part, parts.get(place).copied().unwrap_or(Type::Dynamic), at)?);
                }
            }
        } else {
            let mut value = self.expr(rhs, wanted.or(Some(Type::Dynamic)))?;
            if let Some(wanted) = wanted {
                value = self.coerce(value, wanted, tuple.span)?;
            }
            let value = self.coerce(value, Type::Dynamic, tuple.span)?;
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
                _ => return Err("object property required"),
            }
        }
        Ok(obj)
    }
    /// `target[a..b]`, where `c` has the target and what stands in the brackets.
    pub(super) fn slice(&mut self, target: Value, c: &[NodeId], s: Span) -> Result<Value> {
        let ast = &self.file.ast;
        // A part of a list holds what the list holds.
        let gives = match self.builder.ty(target)? {
            Type::List(el) if self.typed() => Type::List(el),
            _ => Type::Dynamic,
        };
        let target = self.coerce(target, Type::Dynamic, ast.nodes[c[0]].span)?;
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
        let part = self.emit(
            Op::Slice {
                lower_end: from_end[0],
                upper_end: from_end[1],
            },
            &args,
            Type::Dynamic,
            s,
        )?;
        self.coerce(part, gives, s)
    }

    /// Whether this is a function by its name, or something that is declared as one, `step: func(int): int`.
    pub(super) fn names_function(&self, expr: NodeId) -> bool {
        if self.file.ast.nodes[expr].kind != N::Name {
            return false;
        }
        let Ok(slot) = self.target(expr) else { return false };
        if matches!(self.slot_type(slot), Some(Type::Func(_))) {
            return true;
        }
        let binding = self.cx.res.binding(slot);
        let file = &self.cx.res.files[binding.site.file];
        let nodes = &file.ast.nodes;
        let written = nodes[binding.node].children.iter().find(|&&child| nodes[child].kind == N::Type);
        written.is_some_and(|&ty| file.ast.tokens_in(nodes[ty].span).first().is_some_and(|t| t.span.text(file.source) == Some("func")))
    }

    /// Whether the test or the change that `filter` or `map` got is written with
    /// `it`, the item. Otherwise it is a function.
    pub(super) fn names_item(&self, expr: NodeId) -> bool {
        let span = self.file.ast.nodes[expr].span;
        let mut tokens = self.file.ast.tokens_in(span).iter();
        tokens.any(|token| token.span.text(self.file.source) == Some("it"))
    }
    /// What `filter` or `map` was given, for one item.
    pub(super) fn applied(
        &mut self,
        expr: NodeId,
        callee: Option<Value>,
        item: Value,
        s: Span,
    ) -> Result<Value> {
        let span = self.file.ast.nodes[expr].span;
        let Some(callee) = callee else {
            let previous = self.implicit.replace(item);
            let result = self.expr(expr, None)?;
            self.implicit = previous;
            return Ok(result);
        };
        if let Type::Func(id) = self.builder.ty(callee)?
            && !self.cx.class_cells.contains_key(&id)
            && !self.cx.thread_functions.contains(&id)
        {
            if !self.cx.known.contains(&id) {
                self.cx.compile(id)?;
                self.at(s);
            }
            let f = &self.cx.module.functions[id];
            let &[param] = f.params.as_slice() else {
                return Err("list callback expects one parameter");
            };
            let result = f.result;
            let value = self.coerce(item, param, s)?;
            return self.emit(Op::Call, &[callee, value], result, span);
        }
        let callee = self.coerce(callee, Type::Dynamic, span)?;
        let value = self.coerce(item, Type::Dynamic, s)?;
        self.emit(Op::CallDyn, &[callee, value], Type::Dynamic, span)
    }

    // Lower list callbacks into ordinary budgeted control flow. Snapshot
    // once so a callback can safely append to an alias of its input.
    pub(super) fn transform(
        &mut self,
        source: Value,
        el: Option<Element>,
        expr: NodeId,
        how: &str,
        s: Span,
    ) -> Result<Value> {
        if how == "sort_by" {
            return self.sort_by(source, el, expr, s);
        }
        let filter = how == "filter";
        let el_ty = el.map_or(Type::Dynamic, Element::ty);
        let node = &self.file.ast.nodes[expr];
        let callback = if node.kind == N::Lambda {
            let id = self.cx.owners[&(self.index, expr)];
            let f = &mut self.cx.module.functions[id];
            if f.params.len() != 1 {
                return Err("list callback expects one parameter");
            }
            if node.name.is_some() {
                f.params[0] = el_ty
            }
            Some(self.closure(expr, node.span)?)
        } else if self.names_item(expr) {
            None
        } else {
            // The name of a function, or whatever else gives one.
            Some(self.expr(expr, None)?)
        };
        if let Some(el) = el
            && filter
            && self.typed()
        {
            return self.typed_filter(source, el, expr, callback, s);
        }
        // `find`, `any` and `all` have an answer from the start, and end with the first item that gives another one.
        let answer = match how {
            "find" => Some(self.emit(Op::Null, &[], Type::Null, s)?),
            "any" | "all" => Some(self.emit(Op::Bool(how == "all"), &[], Type::Bool, s)?),
            _ => None,
        };
        let answer = match answer {
            Some(first) if how == "find" => Some(self.coerce(first, Type::Dynamic, s)?),
            answer => answer,
        };
        let found = match answer {
            Some(first) => {
                let found = self.builder.var(self.builder.ty(first)?);
                self.builder.write(self.here()?, found, first)?;
                Some(found)
            }
            None => None,
        };
        if let (Some(el), Some(found)) = (el, found)
            && self.typed()
        {
            let items = self.emit(Op::ListCopy, &[source], Type::List(el), s)?;
            self.counted(items, el, s, |this, _, item, head| {
                let &(_, exit) = this.loops.last().ok_or("missing loop")?;
                let test = this.applied(expr, callback, item, s)?;
                this.settle(test, how, head, node.span)?;
                let hit = this.here()?;
                let value = this.settled(item, how, s)?;
                this.builder.write(hit, found, value)?;
                this.jump(exit, &[], s)
            })?;
            return self.builder.read(self.here()?, found);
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
        let given = match callback {
            Some(_) => item,
            None => self.coerce(item, el_ty, s)?,
        };
        let transformed = self.applied(expr, callback, given, s)?;
        if let Some(found) = found {
            self.settle(transformed, how, head, node.span)?;
            let hit = self.here()?;
            let value = self.settled(item, how, s)?;
            self.builder.write(hit, found, value)?;
            self.jump(exit, &[], s)?;
            self.builder.seal(head)?;
            self.enter(exit)?;
            return self.builder.read(exit, found);
        }
        let mut result_type = el.map_or(Type::Dynamic, Type::List);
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

    /// Goes on with the next item, or into a block where `find`, `any` or `all` has its answer.
    fn settle(&mut self, test: Value, how: &str, head: Block, s: Span) -> Result<()> {
        let test = self.coerce(test, Type::Bool, s)?;
        let hit = self.builder.block();
        match how {
            "all" => self.branch(test, head, hit, s)?,
            _ => self.branch(test, hit, head, s)?,
        }
        self.enter(hit)
    }
    /// The answer an item gives.
    fn settled(&mut self, item: Value, how: &str, s: Span) -> Result<Value> {
        match how {
            "find" => self.coerce(item, Type::Dynamic, s),
            _ => self.emit(Op::Bool(how == "any"), &[], Type::Bool, s),
        }
    }

    /// `items.sort_by(item => item.price)`: the library sorts by what the function gives for each.
    fn sort_by(
        &mut self,
        source: Value,
        el: Option<Element>,
        expr: NodeId,
        s: Span,
    ) -> Result<Value> {
        let keys = self.transform(source, el, expr, "map", s)?;
        let keys = self.coerce(keys, Type::Dynamic, s)?;
        let list = self.coerce(source, Type::Dynamic, s)?;
        let core = self.emit(Op::Core, &[], Type::Dynamic, s)?;
        let of = self.emit(Op::Member("list".into()), &[core], Type::Dynamic, s)?;
        let sorted = self.emit(Op::Member("$sorted".into()), &[of], Type::Dynamic, s)?;
        let out = self.emit(Op::CallDyn, &[sorted, list, keys], Type::Dynamic, s)?;
        self.coerce(out, el.map_or(Type::Dynamic, Type::List), s)
    }

    // Freeze entries before executing the body. Flatten [key,value,...] so
    // each visit is two indexed loads and does not allocate a pair object.
    pub(super) fn iterate(&mut self, c: &[NodeId], s: Span) -> Result<()> {
        let slots = self.bindings(c[0]);
        let apart = self.file.ast.taken_apart(c[0]);
        if !(1..=2).contains(&(slots.len() - apart + usize::from(apart > 0))) {
            return Err("iteration arity");
        }
        let value = if self.typed() && self.file.ast.nodes[c[1]].kind != N::Conditional {
            let value = self.expr(c[1], None)?;
            if let Type::List(el) = self.builder.ty(value)? {
                return self.iterate_list(value, el, (&slots, apart), c[2], s);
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
        let read = |this: &mut Self, position: Value| {
            let key = this.coerce(position, Type::Dynamic, s)?;
            this.emit(Op::Index, &[entries, key], Type::Dynamic, s)
        };
        let item = read(self, index)?;
        if slots.len() - apart + usize::from(apart > 0) == 2 {
            let first = read(self, i)?;
            self.bind(slots[0], first, self.cx.res.binding(slots[0]).site.span)?;
        }
        self.hand_out(&slots, apart, item)?;
        self.loops.push((head, exit));
        self.statement(c[2])?;
        self.loops.pop();
        if self.current.is_some() {
            self.jump(head, &[], s)?;
        }
        self.builder.seal(head)?;
        self.enter(exit)
    }

    /// Gives the last name of a `for` its item, or the last `apart` of them a part of it each.
    pub(super) fn hand_out(&mut self, slots: &[Slot], apart: usize, item: Value) -> Result<()> {
        let names = &slots[slots.len() - apart.max(1)..];
        if apart == 0 {
            return self.bind(names[0], item, self.cx.res.binding(names[0]).site.span);
        }
        for (place, &slot) in names.iter().enumerate() {
            let at = self.cx.res.binding(slot).site.span;
            let item = self.coerce(item, Type::Dynamic, at)?;
            let place = self.emit(Op::Int(place as i64), &[], Type::Int, at)?;
            let place = self.coerce(place, Type::Dynamic, at)?;
            let part = self.emit(Op::Index, &[item, place], Type::Dynamic, at)?;
            self.bind(slot, part, at)?;
        }
        Ok(())
    }
}
