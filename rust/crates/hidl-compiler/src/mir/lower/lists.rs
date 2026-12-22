//! `list<T>` in files checked under `typing: checked` or `strict`.
//!
//! A typed list keeps its element type through literals, indexing, `push`,
//! `pop`, `len` and `for`, so a value of another type is an error here instead
//! of a fault at run time, and the native tiers can hold the list and its
//! elements in registers. Loose files never get here.

use super::*;
use hidl_syntax::Node;

impl Body<'_, '_, '_> {
    /// Whether this file asked for static types.
    pub(super) fn typed(&self) -> bool {
        self.cx.items.typed[self.index]
    }

    /// Whether a list may be typed by `el`. A class others can extend is
    /// left dynamic, because an element may have a different layout.
    pub(super) fn items_hold(&self, el: Element) -> bool {
        !matches!(el, Element::Class(id) if !self.cx.items.classes.contains(&id))
    }

    /// Source spelling of a type, for diagnostics.
    pub(super) fn spelled(&self, ty: Type) -> String {
        let module = &self.cx.module;
        match ty {
            Type::Str => "text".into(),
            Type::F64 => "float".into(),
            Type::Bool => "bool".into(),
            Type::Int => "int".into(),
            Type::F32 => "f32".into(),
            Type::Null => "null".into(),
            Type::Vec2 => "vec2".into(),
            Type::Vec3 => "vec3".into(),
            Type::Vec4 => "vec4".into(),
            Type::Quat => "quat".into(),
            Type::Mat4 => "mat4".into(),
            Type::Dynamic => "dynamic".into(),
            Type::Motion => "motion".into(),
            Type::Measure(unit) => unit.suffix().into(),
            Type::Class(id) => module.classes[id as usize].name.clone(),
            Type::Enum(id) => module.enums[id as usize].name.clone(),
            Type::Record(id) => {
                let name = &module.records[id as usize];
                name.rsplit([':', '.', '/']).next().unwrap_or(name).into()
            }
            Type::List(Element::U8) => "list<u8>".into(),
            Type::List(el) => format!("list<{}>", self.spelled(el.ty())),
            Type::Buffer(Element::U8) => "Buffer<u8>".into(),
            Type::Buffer(el) => format!("Buffer<{}>", self.spelled(el.ty())),
            Type::Task => "Task".into(),
            Type::Tuple => "tuple".into(),
            Type::Product(id) => {
                let items = module.products[id as usize].iter();
                let items: Vec<_> = items.map(|&ty| self.spelled(ty)).collect();
                format!("({})", items.join(", "))
            }
            Type::Func(_) => "a function".into(),
            Type::Unit => "nothing".into(),
            _ => "a value of another type".into(),
        }
    }

    /// `v` as an element of a `list<el>`, or a diagnostic that names both types.
    fn fit(&mut self, v: Value, el: Element, s: Span) -> Result<Value> {
        let from = self.builder.ty(v)?;
        self.coerce(v, el.ty(), s).inspect_err(|_| {
            let text = s.text(self.file.source).unwrap_or("");
            self.cx.site = Site {
                file: self.index,
                span: s,
            };
            self.cx.mismatch = Some(format!(
                "A {} cannot hold '{text}', which is {}.",
                self.spelled(Type::List(el)),
                self.spelled(from),
            ));
        })
    }

    /// Lower `id` as an element of a `list<el>`.
    pub(super) fn element(&mut self, id: NodeId, el: Element) -> Result<Value> {
        let value = self.contextual(id, Some(el.ty()))?;
        self.fit(value, el, self.file.ast.nodes[id].span)
    }

    /// The initialiser `[a, b, c]` of a binding without an annotation. It is a
    /// typed list when every item has the same type. An empty or mixed literal
    /// stays dynamic, like any `list` without a parameter.
    pub(super) fn inferred_list(&mut self, id: NodeId) -> Result<Value> {
        let node = &self.file.ast.nodes[id];
        let items = node
            .children
            .iter()
            .map(|&item| self.expr(item, None))
            .collect::<Result<Args>>()?;
        let mut common = None;
        for &item in &items {
            let ty = self.builder.ty(item)?;
            if *common.get_or_insert(ty) != ty {
                return self.emit(Op::List, &items, Type::Dynamic, node.span);
            }
        }
        match common
            .and_then(Element::of)
            .filter(|&el| self.items_hold(el))
        {
            Some(el) => self.emit(Op::ListNew, &items, Type::List(el), node.span),
            None => self.emit(Op::List, &items, Type::Dynamic, node.span),
        }
    }

    /// The integer index an index expression means. `^n` counts from the end.
    fn index_of(&mut self, list: Value, id: NodeId) -> Result<Value> {
        let node = &self.file.ast.nodes[id];
        if node.kind != N::FromEnd {
            return self.expr(id, Some(Type::Int));
        }
        let back = self.expr(node.children[0], Some(Type::Int))?;
        let length = self.emit(Op::ListLen, &[list], Type::Int, node.span)?;
        self.binary("-", length, back, node.span)
    }

    /// `xs[i] = v` and `xs[i] += v`. The index is evaluated once.
    pub(super) fn set_element(
        &mut self,
        list: Value,
        el: Element,
        index: NodeId,
        assignment: NodeId,
    ) -> Result<()> {
        let node = &self.file.ast.nodes[assignment];
        let (rhs, s) = (node.children[1], node.span);
        let op = node
            .operator
            .and_then(|op| op.text(self.file.source))
            .ok_or("missing assignment operator")?;
        let index = self.index_of(list, index)?;
        let value = if op == "=" {
            self.element(rhs, el)?
        } else {
            let get = Op::ListGet { unchecked: false };
            let old = self.emit(get, &[list, index], el.ty(), s)?;
            let mut value = self.operand(rhs, el.ty())?;
            if self.builder.ty(value)? == Type::Dynamic && el.ty().number() {
                value = self.coerce(value, el.ty(), s)?;
            }
            let value = self.binary(&op[..1], old, value, s)?;
            self.fit(value, el, s)?
        };
        let set = Op::ListSet { unchecked: false };
        self.emit(set, &[list, index, value], Type::Unit, s)?;
        Ok(())
    }

    /// One link of a member chain whose receiver is a typed list. Returns the
    /// value and whether it took the call `next` as well, or `None` for a
    /// member every list resolves dynamically.
    pub(super) fn list_step(
        &mut self,
        list: Value,
        el: Element,
        n: &Node,
        next: Option<&Node>,
    ) -> Result<Option<(Value, bool)>> {
        let source = self.file.source;
        if n.kind == N::Index {
            let index = self.index_of(list, n.children[1])?;
            let get = Op::ListGet { unchecked: false };
            let value = self.emit(get, &[list, index], el.ty(), n.span)?;
            return Ok(Some((value, false)));
        }
        if n.kind != N::Member || n.operator.and_then(|s| s.text(source)) != Some(".") {
            return Ok(None);
        }
        let name = n.name.and_then(|s| s.text(source)).unwrap_or("");
        let call = next.filter(|next| next.kind == N::Call);
        let arguments = call.map_or(0, |call| call.children.len() - 1);
        let site = call.map_or(n.span, |call| call.span);
        let value = match (name, call) {
            ("len" | "length", _) if arguments == 0 => {
                self.emit(Op::ListLen, &[list], Type::Int, site)?
            }
            ("pop", Some(_)) if arguments == 0 => self.emit(Op::ListPop, &[list], el.ty(), site)?,
            ("push", Some(call)) if arguments == 1 => {
                let argument = &self.file.ast.nodes[call.children[1]];
                if argument.name.is_some() || argument.children.len() != 1 {
                    return Err("list operation expects one positional argument");
                }
                let item = self.element(argument.children[0], el)?;
                self.emit(Op::ListPush, &[list, item], Type::Unit, site)?
            }
            ("len" | "length" | "pop" | "push", Some(_)) => {
                self.at(site);
                return Err("wrong argument count");
            }
            _ => return Ok(None),
        };
        Ok(Some((value, call.is_some())))
    }

    /// Run `body` for each index of `list`, which must not change meanwhile.
    fn counted(
        &mut self,
        list: Value,
        el: Element,
        s: Span,
        body: impl FnOnce(&mut Self, Value, Value, Block) -> Result<()>,
    ) -> Result<()> {
        let bound = self.emit(Op::ListLen, &[list], Type::Int, s)?;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let cursor = self.builder.var(Type::Int);
        self.builder.write(self.here()?, cursor, zero)?;
        let head = self.builder.block();
        let inside = self.builder.block();
        let exit = self.builder.block();
        self.jump(head, &[], s)?;
        self.current = Some(head);
        let i = self.builder.read(head, cursor)?;
        let test = self.binary("<", i, bound, s)?;
        self.branch(test, inside, exit, s)?;
        self.enter(inside)?;
        let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
        let next = self.binary("+", i, one, s)?;
        self.builder.write(inside, cursor, next)?;
        let get = Op::ListGet { unchecked: false };
        let item = self.emit(get, &[list, i], el.ty(), s)?;
        self.loops.push((head, exit));
        body(self, i, item, head)?;
        self.loops.pop();
        if self.current.is_some() {
            self.jump(head, &[], s)?;
        }
        self.builder.seal(head)?;
        self.enter(exit)
    }

    /// `for (x in xs)` and `for (i, x in xs)`. The loop visits the elements
    /// the list had when it started, whatever the body does to it.
    pub(super) fn iterate_list(
        &mut self,
        list: Value,
        el: Element,
        slots: &[Slot],
        body: NodeId,
        s: Span,
    ) -> Result<()> {
        let items = self.emit(Op::ListCopy, &[list], Type::List(el), s)?;
        self.counted(items, el, s, |this, i, item, _| {
            for (&slot, value) in slots.iter().rev().zip([item, i]) {
                let span = this.cx.res.binding(slot).site.span;
                this.bind(slot, value, span)?;
            }
            this.statement(body)
        })
    }

    /// `xs.filter(test)` keeps the element type.
    pub(super) fn typed_filter(
        &mut self,
        list: Value,
        el: Element,
        expr: NodeId,
        callback: Option<(Value, FnId)>,
        s: Span,
    ) -> Result<Value> {
        let span = self.file.ast.nodes[expr].span;
        let items = self.emit(Op::ListCopy, &[list], Type::List(el), s)?;
        let out = self.emit(Op::ListNew, &[], Type::List(el), s)?;
        self.counted(items, el, s, |this, _, item, head| {
            let test = if let Some((callee, id)) = callback {
                let f = &this.cx.module.functions[id];
                let (param, result) = (f.params[0], f.result);
                let value = this.coerce(item, param, s)?;
                this.emit(Op::Call, &[callee, value], result, span)?
            } else {
                let previous = this.implicit.replace(item);
                let test = this.expr(expr, None)?;
                this.implicit = previous;
                test
            };
            let keep = this.coerce(test, Type::Bool, span)?;
            let push = this.builder.block();
            this.branch(keep, push, head, span)?;
            this.enter(push)?;
            this.emit(Op::ListPush, &[out, item], Type::Unit, s)?;
            Ok(())
        })?;
        Ok(out)
    }
}
