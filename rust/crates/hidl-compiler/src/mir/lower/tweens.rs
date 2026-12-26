//! `tween(me.position, to: place, time: 600ms, ease: out_back)`. The first argument is a field and not what it holds, so the
//! engine gets the object that has it and its name.
use super::*;

const EXAMPLE: &str = "tween(me.position, to: place, time: 300ms)";

impl Body<'_, '_, '_> {
    pub(super) fn tween(&mut self, callee: Value, given: &[NodeId], s: Span) -> Result<Value> {
        let Some((&field, given)) = given
            .split_first()
            .filter(|(field, _)| self.said_name(**field).is_none())
        else {
            return self.refuse(
                s,
                format!("Say first which field moves, as in `{EXAMPLE}`."),
            );
        };
        let (object, name, ty) = self.moved(self.value_of(field)?)?;
        let (mut to, mut time, mut ease) = (None, None, None);
        let mut seen = vec![];
        for (at, &argument) in given.iter().enumerate() {
            let span = self.file.ast.nodes[argument].span;
            let example = if at == 0 { "to: place" } else { "time: 300ms" };
            let named = self.new_name(argument, &mut seen, example)?;
            let value = self.value_of(argument)?;
            match named.as_str() {
                "to" => {
                    let value = self.expr(value, Some(ty))?;
                    to = Some(self.coerce(value, ty, span)?);
                }
                "time" => {
                    let value = self.expr(value, None)?;
                    if !matches!(self.builder.ty(value)?, Type::Dynamic | Type::Measure(_)) {
                        return self.refuse(span, "'time' is a time, such as `300ms`.".into());
                    }
                    time = Some(value);
                }
                "ease" => ease = Some(self.expr(value, Some(Type::Dynamic))?),
                other => {
                    let message = format!(
                        "`tween` has no `{other}`. It takes `to`, `time` and `ease`, as in `{EXAMPLE}`."
                    );
                    return self.refuse(span, message);
                }
            }
        }
        let (Some(to), Some(time)) = (to, time) else {
            let missing = if to.is_none() { "to" } else { "time" };
            return self.refuse(s, format!("`tween` needs `{missing}`, as in `{EXAMPLE}`."));
        };
        let ease = match ease {
            Some(ease) => ease,
            None => self.emit(Op::Null, &[], Type::Null, s)?,
        };
        let name = self.emit(Op::Str(name), &[], Type::Str, s)?;
        self.call_engine(callee, &[object, name, to, time, ease], s)
    }

    /// The object whose field `id` names, the name, and the type that is known of it.
    fn moved(&mut self, id: NodeId) -> Result<(Value, String, Type)> {
        let node = &self.file.ast.nodes[id];
        let (span, shown) = (node.span, self.written(id));
        let (object, name) = if let Some((name, _)) = self
            .target(id)
            .ok()
            .and_then(|slot| self.cx.class_member(slot))
        {
            // A class can leave out `this`.
            let this = self.this_value(span)?;
            self.sets_computed(this, &name, span)?;
            (this, name)
        } else {
            let what = match node.kind {
                N::Member if self.target(id).is_err() => None,
                N::Name => Some("a name of its own"),
                N::Call => Some("what a call gives"),
                N::Index => Some("an item"),
                _ => Some("a value"),
            };
            if let Some(what) = what {
                let message = format!(
                    "A tween moves a field of an entity, of one of its components or of `this`, as in `{EXAMPLE}`. \
                     `{shown}` is {what}."
                );
                return self.refuse(span, message);
            }
            let of = node.children[0];
            let name = node
                .name
                .and_then(|name| name.text(self.file.source))
                .ok_or("missing member name")?;
            if node.operator.and_then(|dot| dot.text(self.file.source)) == Some("?.") {
                let of = self.written(of);
                let message = format!(
                    "`?.` only reads. Ask before the tween, as in `if ({of} != null) {{ … }}`."
                );
                return self.refuse(span, message);
            }
            let (object, known) = self.whole(of)?;
            let host = self.host_type(of).map(|ty| ty.trim_end_matches('?'));
            let is_value = known.is_vec()
                || matches!(
                    known,
                    Type::Quat | Type::Mat4 | Type::Tuple | Type::Product(_) | Type::Measure(_)
                )
                || matches!(host, Some("color" | "Pose"));
            if is_value {
                let of = self.written(of);
                let message = format!(
                    "`{shown}` is a part of the value `{of}`, and a tween moves the whole of it. Write `tween({of}, to: …, \
                     time: …)`."
                );
                return self.refuse(span, message);
            }
            if let Type::Record(id) = known {
                self.keeps_component(id, of, span)?;
                let message = format!(
                    "The fields of a struct can't be changed, and `{}` is one. Move a field of `this` instead.",
                    self.written(of)
                );
                return self.refuse(span, message);
            }
            if host.is_none() {
                self.sets_computed(object, name, span)?;
            }
            self.engine_member(node, true)?;
            self.known_member(known, node)?;
            (object, name.to_owned())
        };
        let of = self.builder.ty(object)?;
        let of = self.present.get(&object).copied().unwrap_or(of);
        let ty = match of {
            Type::Class(class) => {
                if let Some((file, field)) = self.field_node(class, &name)
                    && matches!(
                        self.cx.res.files[file].ast.nodes[field].kind,
                        N::Let | N::Const
                    )
                {
                    return self.refuse(
                        span,
                        format!("'{name}' can only be read. A tween moves a `var`."),
                    );
                }
                let ty = self.cx.class_field_slot(class, &name).map_or(Type::Dynamic, |(_, ty)| ty);
                match self.field_node(class, &name) {
                    // `var name = "a";` says as much as `var name: text = "a";`.
                    Some((file, field)) if ty == Type::Dynamic => self.begins_as(file, field).unwrap_or(ty),
                    _ => ty,
                }
            }
            _ => Type::Dynamic,
        };
        if !(ty.number()
            || ty.is_vec()
            || matches!(ty, Type::Quat | Type::Measure(_) | Type::Dynamic))
        {
            let message = format!(
                "`{shown}` holds nothing that has values in between. A tween moves a number, a vector, an angle, a \
                 rotation, a time or a color."
            );
            return self.refuse(span, message);
        }
        Ok((object, name, ty))
    }

    /// The type of a field that says none and begins with a written text or `true` or `false`.
    fn begins_as(&self, file: usize, field: NodeId) -> Option<Type> {
        let file = &self.cx.res.files[file];
        let children = &file.ast.nodes[field].children;
        let &value = children.last().filter(|&&value| file.ast.nodes[value].kind == N::Literal)?;
        if children.iter().any(|&child| file.ast.nodes[child].kind == N::Type) {
            return None;
        }
        match file.ast.nodes[value].span.text(file.source)? {
            "true" | "false" => Some(Type::Bool),
            text => text.starts_with('"').then_some(Type::Str),
        }
    }
}
