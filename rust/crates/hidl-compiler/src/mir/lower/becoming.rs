//! Values for places whose type isn't kept below, such as a `float?` or an item of a `list<list<P>>`. The place holds
//! anything there, so the value has to have the type before it gets in. Otherwise `{ x: 1 }` stays an object that is no
//! `P`, and half of the `1` in a `float?` is 0.
use super::*;
use crate::fits::Written;

impl Context<'_, '_> {
    /// What a `ty` in the file `index` is here. Nothing if it is no more than `dynamic`.
    fn type_of(&mut self, index: usize, ty: &Written) -> Option<Type> {
        Some(match ty {
            Written::One("vec2") => Type::Vec2,
            Written::One("vec3") => Type::Vec3,
            Written::One("vec4") => Type::Vec4,
            Written::One("quat") => Type::Quat,
            Written::One("mat4") => Type::Mat4,
            Written::One(name) => match Unit::parse(name) {
                Some(unit) => Type::Measure(unit),
                None => Element::parse(name)?.ty(),
            },
            Written::Made(place) => {
                let name = crate::bases::name(&self.res.files, *place);
                self.shapes.nominal(place.0, name).or_else(|| self.items.named(name).only())?
            }
            Written::List(item) => Type::List(self.item_of(index, item)?),
            Written::Map(item) => {
                let item = item.as_ref().and_then(|item| self.item_of(index, item));
                // The others are checked where they are used, see `Items::entry`.
                let is_kept = |item: &Element| !matches!(item, Element::Class(_)) && !item.ty().is_vec() && !item.ty().spatial();
                Type::Map(item.filter(is_kept).unwrap_or(Element::Any))
            }
            Written::Tuple(items) => {
                let items = items.iter().map(|item| item.as_ref().and_then(|item| self.type_of(index, item)));
                let items = items.map(|item| item.unwrap_or(Type::Dynamic)).collect();
                product(&mut self.module, items).ok()?
            }
        })
    }

    fn item_of(&self, index: usize, item: &Written) -> Option<Element> {
        match item {
            Written::One(name) => Element::parse(name).or_else(|| self.items.parse(index, name)),
            Written::Made(place) => {
                let name = crate::bases::name(&self.res.files, *place);
                match self.shapes.nominal(place.0, name) {
                    Some(ty) => Element::of(ty),
                    None => self.items.parse(index, name),
                }
            }
            _ => None,
        }
    }
}

impl<'r> Body<'_, 'r, '_> {
    /// The enum that the name `id` is a case of, if that is known from what it is compared with.
    pub(super) fn case_alone(&mut self, id: NodeId) -> Option<Type> {
        let res: &'r Resolution<'_> = self.cx.res;
        let &place = crate::fits::answers(res).cases.get(&(self.index, id))?;
        self.cx.type_of(self.index, &Written::Made(place))
    }

    /// The value at `id` in the type that is written down for it, where whoever asks for it knows of none. Nothing if it
    /// has that type already, or if there is none.
    pub(super) fn becoming(&mut self, id: NodeId) -> Result<Option<Value>> {
        let res: &'r Resolution<'_> = self.cx.res;
        let place = (self.index, id);
        let of_way = self.cx.way.and_then(|way| way.becomes.get(&place));
        let Some(written) = of_way.or_else(|| crate::fits::answers(res).becomes.get(&place)) else { return Ok(None) };
        let ty = match self.cx.type_of(self.index, written) {
            // An instance is what it is.
            None | Some(Type::Dynamic | Type::Class(_)) => return Ok(None),
            Some(ty) => ty,
        };
        let node = &self.file.ast.nodes[id];
        let value = self.contextual(id, Some(ty))?;
        let is_there = matches!(node.kind, N::Object | N::List | N::Table | N::Tuple);
        Ok(Some(match self.builder.ty(value)? {
            Type::Null | Type::Unit => value,
            Type::Dynamic if !is_there => self.unless_null(value, ty, node.span)?,
            _ => self.coerce(value, ty, node.span)?,
        }))
    }

    /// `value` as a `ty`, or `null` if it is that.
    pub(super) fn unless_null(&mut self, value: Value, ty: Type, s: Span) -> Result<Value> {
        let done = self.builder.block();
        let result = self.builder.param(done, Type::Dynamic)?;
        let there = self.builder.block();
        let null = self.emit(Op::IsNull, &[value], Type::Bool, s)?;
        self.end(Term::Branch(null, [Edge::new(done, &[value]), Edge::new(there, &[])]), s)?;
        self.enter(there)?;
        let checked = self.coerce(value, ty, s)?;
        let boxed = self.coerce(checked, Type::Dynamic, s)?;
        self.jump(done, &[boxed], s)?;
        self.enter(done)?;
        Ok(result)
    }
}
