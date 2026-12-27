use super::*;

pub(super) struct Variant {
    identity: String,
    pub(super) enum_id: Option<u32>,
    tag: u32,
    arity: usize,
    pub(super) parameters: Vec<NodeId>,
    payload_types: Vec<Type>,
    pub(super) file: usize,
}

impl Variant {
    /// The enum it belongs to.
    pub(super) fn of(&self) -> &str {
        self.names().0
    }
    pub(super) fn name(&self) -> &str {
        self.names().1
    }
    fn names(&self) -> (&str, &str) {
        let name = self.identity.rsplit("::").next().unwrap_or_default();
        name.rsplit_once('.').unwrap_or_default()
    }

    /// What makes it, the types of what it is made of, and its own.
    pub(super) fn make(&self) -> (Op, Vec<Type>, Type) {
        let mut types = self.payload_types.clone();
        types.resize(self.arity, Type::Dynamic);
        match self.enum_id {
            Some(enum_id) => (Op::MakeVariantTag { enum_id, tag: self.tag }, types, Type::Enum(enum_id)),
            None => (Op::Variant(self.identity.clone()), types, Type::Dynamic),
        }
    }
}

impl Context<'_, '_> {
    pub(super) fn variant_in(&self, file: usize, owner: NodeId, name: &str) -> Option<Variant> {
        let source = &self.res.files[file];
        let ast = &source.ast;
        let declaration = &ast.nodes[owner];
        if !matches!(declaration.kind, N::Union | N::Enum) {
            return None;
        }
        let ty = declaration.name?.text(source.source)?;
        let mut index = 0usize;
        let mut found_id = None;
        for &child in &declaration.children {
            let node = &ast.nodes[child];
            if node.kind != N::Variant {
                continue;
            }
            if node.name.and_then(|span| span.text(source.source)) == Some(name) {
                found_id = Some(child);
                break;
            }
            index += 1;
        }
        let id = found_id?;
        let parameters: Vec<_> = ast.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|&child| ast.nodes[child].kind == N::Parameter)
            .collect();
        let enum_id = self.enum_ids.get(&(file, owner)).copied();
        let layout = enum_id
            .and_then(|eid| self.module.enums.get(eid as usize))
            .and_then(|e| e.variants.get(index));
        let tag = layout.map_or(0, |v| v.tag);
        let payload_types = layout
            .map(|v| v.payload_types.clone())
            .unwrap_or_default();
        Some(Variant {
            identity: format!("$hidl.case:{}::{ty}.{name}", source.path),
            enum_id,
            tag,
            arity: parameters.len(),
            parameters,
            payload_types,
            file,
        })
    }
}

impl Body<'_, '_, '_> {
    fn variant_in(&self, file: usize, owner: NodeId, name: &str) -> Option<Variant> {
        self.cx.variant_in(file, owner, name)
    }

    pub(super) fn variant_member(&self, member: NodeId) -> Option<Variant> {
        let node = &self.file.ast.nodes[member];
        if node.kind != N::Member {
            return None;
        }
        let name = node.name?.text(self.file.source)?;
        if let Ok(slot) = self.target(member) {
            let b = self.cx.res.binding(slot);
            let nodes = &self.cx.res.files[b.site.file].ast.nodes;
            if nodes[b.node].kind == N::Variant {
                let (owner, _) = nodes.iter().enumerate().find(|(_, n)| {
                    matches!(n.kind, N::Enum | N::Union) && n.children.contains(&b.node)
                })?;
                return self.variant_in(b.site.file, owner, name);
            }
        }
        let slot = self.target(*node.children.first()?).ok()?;
        let b = self.cx.res.binding(slot);
        self.variant_in(b.site.file, b.node, name)
    }

    pub(super) fn lower_variant(
        &mut self,
        member: NodeId,
        args: &[NodeId],
        span: Span,
    ) -> Result<Option<Value>> {
        let Some(case) = self.variant_member(member) else {
            return Ok(None);
        };
        if case.arity != args.len() {
            return Err("wrong variant payload arity");
        }
        let mut values = Args::new();
        let file = &self.cx.res.files[case.file];
        for (&arg, &param) in args.iter().zip(&case.parameters) {
            let n = &self.file.ast.nodes[arg];
            if n.name.is_some() || n.children.len() != 1 {
                return Err("variant payload arguments must be positional");
            }
            let ty = annotation(&mut self.cx.module, self.cx.shapes, &self.cx.items, case.file, file, param)?;
            let value = self.expr(n.children[0], ty)?;
            self.check_case((case.file, param), value, span)?;
            values.push(value);
        }
        if let Some(enum_id) = case.enum_id {
            self.emit(
                Op::MakeVariantTag {
                    enum_id,
                    tag: case.tag,
                },
                &values,
                Type::Enum(enum_id),
                span,
            )
            .map(Some)
        } else {
            self.emit(Op::Variant(case.identity), &values, Type::Dynamic, span)
                .map(Some)
        }
    }

    pub(super) fn put_case_field(
        &mut self,
        object: Value,
        key: String,
        value: Value,
        span: Span,
    ) -> Result<()> {
        let key = self.emit(Op::Str(key), &[], Type::Str, span)?;
        let key = self.coerce(key, Type::Dynamic, span)?;
        let value = self.coerce(value, Type::Dynamic, span)?;
        self.emit(Op::Put, &[object, key, value], Type::Unit, span)?;
        Ok(())
    }

    fn named_variant(&self, file: usize, ty: &str, name: &str) -> Option<Variant> {
        let binding = self.cx.res.binding(self.cx.res.file_scopes[file].get(ty)?);
        self.variant_in(binding.site.file, binding.node, name)
    }

    pub(super) fn contextual_case(
        &mut self,
        type_file: usize,
        ty: &str,
        input: &File<'_>,
        expression: NodeId,
        span: Span,
    ) -> Result<Option<Value>> {
        let node = &input.ast.nodes[expression];
        if node.kind != N::Name {
            return Ok(None);
        }
        let Some(name) = node.span.text(input.source) else {
            return Ok(None);
        };
        let Some(case) = self.named_variant(type_file, ty.trim_end_matches('?'), name) else {
            return Ok(None);
        };
        if case.arity != 0 {
            return Err("missing variant payload");
        }
        if let Some(enum_id) = case.enum_id {
            self.emit(
                Op::MakeVariantTag {
                    enum_id,
                    tag: case.tag,
                },
                &[],
                Type::Enum(enum_id),
                span,
            )
            .map(Some)
        } else {
            self.emit(Op::Variant(case.identity), &[], Type::Dynamic, span)
                .map(Some)
        }
    }

    /// An enum this file can name that has the case `name`.
    pub(super) fn enum_with_case(&self, name: &str) -> Option<&str> {
        let has = |slot| {
            let binding = self.cx.res.binding(slot);
            self.variant_in(binding.site.file, binding.node, name).is_some()
        };
        self.cx.res.file_scopes[self.index].iter().find(|&(_, slot)| has(slot)).map(|(of, _)| of)
    }

    fn pattern_variant(&self, path: &str, nominal: Option<(usize, &str)>) -> Option<Variant> {
        if let Some((ty, case)) = path.rsplit_once('.') {
            return self.named_variant(self.index, ty, case);
        }
        if let Some((file, ty)) = nominal
            && let Some(case) = self.named_variant(file, ty, path)
        {
            return Some(case);
        }
        let mut found = self.cx.res.file_scopes[self.index]
            .iter()
            .filter_map(|(_, slot)| {
                let b = self.cx.res.binding(slot);
                self.variant_in(b.site.file, b.node, path)
            });
        let first = found.next()?;
        found
            .all(|other| other.identity == first.identity)
            .then_some(first)
    }

    /// `leaves` if no arm gets to the end of the switch.
    pub(super) fn lower_switch(
        &mut self,
        nodes: &[NodeId],
        leaves: bool,
        wanted: Type,
        span: Span,
    ) -> Result<Value> {
        let ast = &self.file.ast;
        let nominal = self.target(nodes[0]).ok().and_then(|slot| {
            let binding = self.cx.res.binding(slot);
            let file = &self.cx.res.files[binding.site.file];
            let ty = file.ast.nodes[binding.node]
                .children
                .iter()
                .find_map(|&id| {
                    let node = &file.ast.nodes[id];
                    (node.kind == N::Type).then(|| file.type_text(node.span))
                })?;
            Some((binding.site.file, ty))
        });
        let scrutinee = self.expr(nodes[0], None)?;
        let scrutinee_ty = self.builder.ty(scrutinee)?;
        let scrutinee_for_tag = if matches!(scrutinee_ty, Type::Enum(_) | Type::Dynamic) {
            scrutinee
        } else {
            self.coerce(scrutinee, Type::Dynamic, span)?
        };
        let join = if leaves {
            None
        } else {
            let join = self.builder.block();
            Some((join, self.builder.param(join, Type::Dynamic)?))
        };
        for &arm in &nodes[1..] {
            let parts = ast.arm(arm).ok_or("malformed switch arm")?;
            let arm = &ast.nodes[arm];
            let all = |&pattern: &NodeId| ast.nodes[pattern].span.text(self.file.source) == Some("_");
            if parts.guard.is_none() && parts.patterns.iter().any(all) {
                self.lower_arm(parts.result, wanted, join, arm.span)?;
                let (join, result) = join.ok_or(LEFT)?;
                self.enter(join)?;
                return Ok(result);
            }
            let matched = self.builder.block();
            let mut next = self.builder.block();
            let mut found = None;
            for (at, &pattern) in parts.patterns.iter().enumerate() {
                if at > 0 {
                    self.enter(next)?;
                    next = self.builder.block();
                }
                let (condition, case) = self.pattern_test(pattern, nominal, scrutinee_for_tag)?;
                self.branch(condition, matched, next, ast.nodes[pattern].span)?;
                found = case;
            }
            self.enter(matched)?;
            // Several cases name nothing of what they hold.
            let (case, payload) = match parts.patterns {
                &[only] => (found, ast.nodes[only].children.get(1..).unwrap_or_default()),
                _ => (None, &[][..]),
            };
            for (index, &arg) in payload.iter().enumerate() {
                let n = &ast.nodes[arg];
                if n.name.and_then(|span| span.text(self.file.source)) == Some("_") {
                    continue;
                }
                let slot = *self
                    .cx
                    .slots
                    .get(&(self.index, arg))
                    .ok_or("missing payload binding")?;
                let value = if let Some(case) = &case
                    && case.enum_id.is_some()
                {
                    let pty = case
                        .payload_types
                        .get(index)
                        .copied()
                        .unwrap_or(Type::Dynamic);
                    self.emit(
                        Op::VariantPayload {
                            index: index as u16,
                        },
                        &[scrutinee_for_tag],
                        pty,
                        n.span,
                    )?
                } else {
                    let s_dyn = self.coerce(scrutinee_for_tag, Type::Dynamic, n.span)?;
                    self.emit(
                        Op::Member(format!("$hidl.{index}")),
                        &[s_dyn],
                        Type::Dynamic,
                        n.span,
                    )?
                };
                self.bind(slot, value, n.span)?;
            }
            if let Some(guard) = parts.guard {
                let condition = self.expr(guard, Some(Type::Bool))?;
                let run = self.builder.block();
                self.branch(condition, run, next, arm.span)?;
                self.enter(run)?;
            }
            self.lower_arm(parts.result, wanted, join, arm.span)?;
            self.enter(next)?;
        }
        let (join, result) = join.ok_or("malformed switch arm")?;
        let fallback = self.emit(Op::Null, &[], Type::Null, span)?;
        let fallback = self.coerce(fallback, Type::Dynamic, span)?;
        self.jump(join, &[fallback], span)?;
        self.enter(join)?;
        Ok(result)
    }
    /// Whether a value is what stands in front of the arrow of an arm, and which case that is.
    fn pattern_test(
        &mut self,
        pattern: NodeId,
        nominal: Option<(usize, &str)>,
        of: Value,
    ) -> Result<(Value, Option<Variant>)> {
        let pat = &self.file.ast.nodes[pattern];
        let [head, payload @ ..] = pat.children.as_slice() else {
            return Err("missing switch pattern");
        };
        let head_node = &self.file.ast.nodes[*head];
        let path = (head_node.kind == N::Path).then(|| crate::shapes::spelling(self.file, head_node.span));
        let case = path.as_deref().and_then(|path| self.pattern_variant(path, nominal));
        let condition = if let Some(case) = &case {
            if case.arity != payload.len() {
                return Err("wrong variant pattern arity");
            }
            if case.enum_id.is_some() {
                self.emit(Op::VariantTagEq { tag: case.tag }, &[of], Type::Bool, pat.span)?
            } else {
                let of = self.coerce(of, Type::Dynamic, pat.span)?;
                self.emit(Op::VariantIs(case.identity.clone()), &[of], Type::Bool, pat.span)?
            }
        } else if path.as_deref() == Some("_") {
            self.emit(Op::Bool(true), &[], Type::Bool, pat.span)?
        } else if let Some(name) = path {
            if !payload.is_empty() {
                self.at(head_node.span);
                return Err("unknown variant in pattern");
            }
            let value = match name.as_str() {
                "true" | "false" | "null" => self.literal(head_node.span, None, false)?,
                _ if name.contains('.') => {
                    self.at(head_node.span);
                    return Err("unknown variant in pattern");
                }
                _ => self.emit(Op::Str(name), &[], Type::Str, head_node.span)?,
            };
            let of = self.coerce(of, Type::Dynamic, pat.span)?;
            self.binary("==", of, value, pat.span)?
        } else {
            let value = self.expr(*head, Some(Type::Dynamic))?;
            let of = self.coerce(of, Type::Dynamic, pat.span)?;
            self.binary("==", of, value, pat.span)?
        };
        Ok((condition, case))
    }
    /// `try a else b` and `try a catch (error) b`. A recoverable fault in `a`, or in what that calls, unwinds to the branch
    /// behind the `TryEnter`, with false for what this gave.
    pub(super) fn lower_try(&mut self, id: NodeId, wanted: Type) -> Result<Value> {
        let node = &self.file.ast.nodes[id];
        let (operand, other, s) = (node.children[0], node.children[1], node.span);
        let moved = self.move_to_cells(id, s)?;
        self.before_try(s)?;
        let entered = self.emit(Op::TryEnter, &[], Type::Bool, s)?;
        let protected = self.builder.block();
        let handler = self.builder.block();
        self.branch(entered, protected, handler, s)?;
        self.enter(protected)?;
        self.tries.push(moved);
        self.enter_try(s)?;
        let value = self.way(operand, wanted, s)?;
        if value.is_some() {
            self.leave_try(self.tries.len() - 1, s)?;
        }
        self.checks.outside.pop();
        let moved = self.tries.pop().ok_or("malformed try")?;
        for one in &moved {
            self.locals.insert(one.slot, Place::Ssa(one.var));
        }
        // The handler only goes on to what stands for the operand, which is laid out after the operand's blocks. So the
        // registers it reads stay live across every instruction that can unwind to it.
        let fallback = self.builder.block();
        let join = if leaves(&self.file.ast, id) {
            None
        } else {
            let join = self.builder.block();
            Some((join, self.builder.param(join, Type::Dynamic)?))
        };
        if let Some(value) = value {
            let (join, _) = join.ok_or("malformed try")?;
            self.read_back(&moved, s)?;
            self.jump(join, &[value], s)?;
        }
        self.enter(handler)?;
        let caught = match node.name {
            Some(name) => Some((self.emit(Op::Caught, &[], Type::Dynamic, name)?, name)),
            None => None,
        };
        self.jump(fallback, &[], s)?;
        self.enter(fallback)?;
        self.read_back(&moved, s)?;
        if let Some((caught, name)) = caught {
            self.bind(self.cx.slots[&(self.index, id)], caught, name)?;
        }
        self.lower_arm(other, wanted, join, s)?;
        let (join, result) = join.ok_or(LEFT)?;
        self.enter(join)?;
        Ok(result)
    }
    /// Puts each variable that the `try` at `id` changes in a cell, unless it is in one already.
    fn move_to_cells(&mut self, id: NodeId, s: Span) -> Result<Vec<Moved>> {
        let mut moved = vec![];
        for slot in self.kept_by(id) {
            let Some(&Place::Ssa(var)) = self.locals.get(&slot) else { continue };
            let cell = match self.homes.iter().find(|(of, _)| *of == slot) {
                Some(&(_, cell)) => {
                    let value = self.builder.read(self.here()?, var)?;
                    self.emit(Op::WriteCell, &[cell, value], Type::Unit, s)?;
                    cell
                }
                None => self.new_home(slot, var, s)?,
            };
            self.locals.insert(slot, Place::Cell(cell));
            self.record_local(slot, cell)?;
            moved.push(Moved { slot, var, cell });
        }
        Ok(moved)
    }
    /// A `try` is over here, so what it changed is an ordinary variable again.
    pub(super) fn read_back(&mut self, moved: &[Moved], s: Span) -> Result<()> {
        for &Moved { slot, var, cell } in moved {
            let ty = self.builder.var_type(var).ok_or("missing slot type")?;
            let value = self.emit(Op::ReadCell, &[cell], ty, s)?;
            self.builder.write(self.here()?, var, value)?;
            self.record_local(slot, value)?;
        }
        Ok(())
    }
    /// Makes the cells for the `try` in the loop at `id` in front of it. Gives how many there were before.
    pub(super) fn make_homes(&mut self, id: NodeId, s: Span) -> Result<usize> {
        let before = self.homes.len();
        for slot in self.kept_by(id) {
            if let Some(&Place::Ssa(var)) = self.locals.get(&slot)
                && self.homes.iter().all(|(of, _)| *of != slot)
            {
                let cell = self.new_home(slot, var, s)?;
                self.homes.push((slot, cell));
            }
        }
        Ok(before)
    }
    fn kept_by(&self, id: NodeId) -> Vec<Slot> {
        self.cx.kept.get(&(self.index, id)).cloned().unwrap_or_default()
    }
    fn new_home(&mut self, slot: Slot, var: Var, s: Span) -> Result<Value> {
        let value = self.builder.read(self.here()?, var)?;
        let ty = self.builder.ty(value)?;
        let module = &mut self.cx.module;
        let storage = Storage { owner: self.id, ty, mutable: true };
        // A second `try` that changes it uses the same kind of cell.
        let made = self.cx.cells.get(&slot).copied().filter(|&cell| module.cells[cell] == storage);
        let cell = made.unwrap_or_else(|| module.cells.push(storage));
        self.cx.cells.insert(slot, cell);
        self.emit(Op::NewCell(cell), &[value], Type::Cell(cell), s)
    }
    /// The value of one of several ways, or nothing if none gets to its end.
    fn way(&mut self, body: NodeId, wanted: Type, span: Span) -> Result<Option<Value>> {
        let unasked = self.cx.unasked.contains(&(self.index, body));
        let mut value = self.expr(body, Some(wanted).filter(|_| !unasked));
        if unasked && matches!(value, Ok(value) if self.builder.ty(value)? == Type::Unit) {
            value = self.emit(Op::Null, &[], Type::Null, span);
        }
        let value = self.arrived(value)?;
        value.map(|value| self.coerce(value, Type::Dynamic, span)).transpose()
    }
    /// Hand the value of an arm to the end of its switch, if it gets there.
    fn lower_arm(&mut self, body: NodeId, wanted: Type, join: Option<(Block, Value)>, span: Span) -> Result<()> {
        match (self.way(body, wanted, span)?, join) {
            (Some(value), Some((join, _))) => self.jump(join, &[value], span),
            (None, _) => Ok(()),
            (Some(_), None) => Err("malformed switch arm"),
        }
    }
}

/// What a value that goes through a `match` or a `try` is read as. A bare name has to be known there as the case of an
/// enum, and everything else takes its type at the end.
pub(super) fn arrives_as(expected: Option<Type>) -> Type {
    expected.filter(|ty| matches!(ty, Type::Enum(_) | Type::List(Element::Enum(_)) | Type::Map(Element::Enum(_)))).unwrap_or(Type::Dynamic)
}
