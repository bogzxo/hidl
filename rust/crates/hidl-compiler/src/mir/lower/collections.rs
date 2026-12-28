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
            [pattern, ty, .., rhs] if ast.nodes[ty].kind == N::Type => (pattern, rhs, true),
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
    /// `target[a..b]` and `target[a to b]`.
    pub(super) fn slice(&mut self, target: Value, id: NodeId) -> Result<Value> {
        let ast = &self.file.ast;
        let (c, s) = (&ast.nodes[id].children, ast.nodes[id].span);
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
        let takes_last = ast.takes_last(id);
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
                let at = self.expr(
                    if *reverse { bound.children[0] } else { id },
                    Some(Type::Int),
                )?;
                // The operation wants to know what comes behind the last item.
                if i == 1 && takes_last {
                    let one = self.emit(Op::Int(1), &[], Type::Int, bound.span)?;
                    self.binary(if *reverse { "-" } else { "+" }, at, one, bound.span)?
                } else {
                    at
                }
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
        let declared = &nodes[binding.node];
        let written = declared.children.iter().find(|&&child| nodes[child].kind == N::Type);
        match (written, declared.children.last()) {
            (Some(&ty), _) => file.type_text(nodes[ty].span).starts_with("func"),
            // `var change = n => n + 1`, which can be another function by now.
            (None, Some(&first)) if declared.kind == N::Var => match nodes[first].kind {
                N::Lambda => true,
                N::Name if binding.site.file == self.index => self.target(first).is_ok_and(|of| {
                    // Of the variables only what stands in front of it, so that two of them can't lead to each other.
                    matches!(self.slot_type(of), Some(Type::Func(_)))
                        || self.cx.res.binding(of).node < binding.node && self.names_function(first)
                }),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether the test or the change that `filter` or `map` got is written with
    /// `it`, the item. Otherwise it is a function.
    pub(super) fn names_item(&self, expr: NodeId) -> bool {
        let span = self.file.ast.nodes[expr].span;
        let mut tokens = self.file.ast.tokens_in(span).iter();
        tokens.any(|token| token.span.text(self.file.source) == Some("it"))
    }
    /// The function that `filter` or `map` calls for each item. All but the first of its values may have a default. It is
    /// made once in front of the loop, as it can be a new closure.
    fn for_items(&mut self, callee: Value, s: Span) -> Result<Value> {
        let Type::Func(id) = self.builder.ty(callee)? else { return Ok(callee) };
        if self.cx.class_cells.contains_key(&id) || self.cx.thread_functions.contains(&id) {
            return Ok(callee);
        }
        if !self.cx.known.contains(&id) {
            self.cx.compile(id)?;
            self.at(s);
        }
        Ok(self.with_first(callee, id, s)?.0)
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
        if matches!(how, "sort_by" | "min_by" | "max_by") {
            return self.by_key(source, el, expr, how, s);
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
            let callee = self.expr(expr, None)?;
            Some(self.for_items(callee, node.span)?)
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
                let &(_, exit, _) = this.loops.last().ok_or("missing loop")?;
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

    /// `items.sort_by(item => item.price)`: the library goes by what the function gives for each. `min_by` and `max_by`
    /// give one item, or `null` if there is none.
    fn by_key(
        &mut self,
        source: Value,
        el: Option<Element>,
        expr: NodeId,
        how: &str,
        s: Span,
    ) -> Result<Value> {
        let keys = self.transform(source, el, expr, "map", s)?;
        let keys = self.coerce(keys, Type::Dynamic, s)?;
        let list = self.coerce(source, Type::Dynamic, s)?;
        if how == "sort_by" {
            let out = self.of_library("list", "$sorted", &[list, keys], s)?;
            return self.coerce(out, el.map_or(Type::Dynamic, Type::List), s);
        }
        self.of_library("list", if how == "min_by" { "$least" } else { "$most" }, &[list, keys], s)
    }

    /// A call of the function `name` in this module of the library.
    fn of_library(&mut self, module: &str, name: &str, given: &[Value], s: Span) -> Result<Value> {
        let core = self.emit(Op::Core, &[], Type::Dynamic, s)?;
        let of = self.emit(Op::Member(module.into()), &[core], Type::Dynamic, s)?;
        let function = self.emit(Op::Member(name.into()), &[of], Type::Dynamic, s)?;
        let args: Args = std::iter::once(function).chain(given.iter().copied()).collect();
        self.emit(Op::CallDyn, &args, Type::Dynamic, s)
    }

    /// `items.clear()`, `items.insert(at, item)`, `items.remove(at)`, `items.sum()`, and `length`, `remove(key)` and `clear()` of a map. Gives the value and
    /// whether it took the call `next` as well.
    ///
    /// What changes a list stands under `list` in the library and not under `value`: the optimiser takes the functions of
    /// `list` for ones that may change any list, and looks at lengths again after them.
    pub(super) fn own_member(&mut self, of: Value, n: &hidl_syntax::Node, next: Option<&hidl_syntax::Node>) -> Result<Option<(Value, bool)>> {
        let ty = self.builder.ty(of)?;
        let source = self.file.source;
        let is_plain = n.kind == N::Member && n.operator.and_then(|s| s.text(source)) == Some(".");
        let call = next.filter(|next| next.kind == N::Call);
        let name = n.name.and_then(|s| s.text(source)).unwrap_or("");
        let count = match (ty, name, call) {
            (Type::Map(_), "length", None) => 0,
            (Type::List(_) | Type::Map(_), "clear", Some(_)) | (Type::List(_), "sum", Some(_)) => 0,
            (Type::List(_) | Type::Map(_), "remove", Some(_)) => 1,
            (Type::List(_), "insert", Some(_)) => 2,
            _ => return Ok(None),
        };
        if !is_plain {
            return Ok(None);
        }
        let s = call.map_or(n.span, |call| call.span);
        let nodes = &self.file.ast.nodes;
        let mut given = Vec::new();
        for &argument in call.map_or(&[][..], |call| &call.children[1..]) {
            let &[value] = &nodes[argument].children[..] else {
                return Err("list operation expects one positional argument");
            };
            if nodes[argument].name.is_some() {
                return Err("list operation expects one positional argument");
            }
            given.push(value);
        }
        if given.len() != count {
            self.at(s);
            return Err("wrong argument count");
        }
        let all = self.coerce(of, Type::Dynamic, n.span)?;
        let value = match (name, ty) {
            ("length", _) => {
                let length = self.of_library("map", "$length", &[all], s)?;
                self.coerce(length, Type::Int, s)?
            }
            ("clear", _) => self.of_library("list", "$clear", &[all], s)?,
            ("sum", Type::List(el)) => {
                // An empty list has a sum of the same type as one with items.
                let is_number = matches!(el.ty(), Type::Int | Type::F32 | Type::F64);
                let zero = match is_number {
                    true => {
                        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
                        self.as_float(zero, el.ty(), s)?
                    }
                    false => self.emit(Op::Null, &[], Type::Null, s)?,
                };
                let zero = self.coerce(zero, Type::Dynamic, s)?;
                let sum = self.of_library("list", "$sum", &[all, zero], s)?;
                match is_number {
                    true => self.coerce(sum, el.ty(), s)?,
                    false => sum,
                }
            }
            ("remove", Type::Map(el)) => {
                let key = self.expr(given[0], Some(Type::Str))?;
                let key = self.coerce(key, Type::Str, nodes[given[0]].span)?;
                let key = self.coerce(key, Type::Dynamic, s)?;
                let value = self.of_library("map", "$remove", &[all, key], s)?;
                if el != Element::Any {
                    self.present.insert(value, el.ty());
                }
                value
            }
            (_, Type::List(el)) => {
                let at = self.expr(given[0], Some(Type::Int))?;
                let at = self.coerce(at, Type::Int, nodes[given[0]].span)?;
                let at = self.coerce(at, Type::Dynamic, s)?;
                if name == "remove" {
                    return Ok(Some((self.of_library("list", "$remove", &[all, at], s)?, true)));
                }
                // The list looks itself whether it can hold the item, as with `push`.
                let item = self.collection_item(given[1], el.ty())?;
                let insert = self.emit(Op::Member("insert".into()), &[all], Type::Dynamic, n.span)?;
                self.emit(Op::CallDyn, &[insert, at, item], Type::Dynamic, s)?
            }
            _ => return Ok(None),
        };
        Ok(Some((value, call.is_some())))
    }

    /// Refuses `items == [1, 2]`. A list and a map are only equal to themselves, and one that is written out is new.
    pub(super) fn never_the_same(&mut self, op: &str, new: (NodeId, Value), other: (NodeId, Value)) -> Result<()> {
        let nodes = &self.file.ast.nodes;
        let mut written = new.0;
        while nodes[written].kind == N::Group {
            written = nodes[written].children[0];
        }
        let is_new = match self.builder.ty(new.1)? {
            Type::List(_) | Type::Map(_) => true,
            // A vector, a tuple or a struct can be written so too, and they are equal by what they hold.
            Type::Dynamic => self.builder.ty(other.1)? != Type::Null,
            _ => false,
        };
        let what = match nodes[written].kind {
            N::List if is_new => "list",
            N::Object if is_new => "map",
            _ => return Ok(()),
        };
        let source = self.file.source;
        let shown = nodes[other.0].span.text(source);
        let shown = shown.filter(|shown| shown.len() <= 30 && !shown.contains([' ', '[', '{'])).unwrap_or("items");
        let always = if op == "==" { "false" } else { "true" };
        let span = nodes[written].span;
        let new = span.text(source).filter(|new| new.len() <= 40 && !new.contains('\n')).unwrap_or("…");
        let how = match (nodes[written].children.is_empty(), op) {
            (true, "==") => format!("Write `{shown}.length == 0`."),
            (true, _) => format!("Write `{shown}.length > 0`."),
            (false, "==") => format!("Write `core.{what}.equal({shown}, {new})`."),
            (false, _) => format!("Write `!core.{what}.equal({shown}, {new})`."),
        };
        self.refuse(span, format!("A {what} is only equal to itself, and this one is new, so `{op}` is always {always}. {how}"))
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
        self.loops.push((head, exit, self.tries.len()));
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
