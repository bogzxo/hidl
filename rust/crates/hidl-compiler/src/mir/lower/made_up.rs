//! `test "stays inside" (size: int in 1 to 64, at: int in 0..size) { … }`: a test with parameters gets its values itself, before
//! anything else that stands in it. For each number, and for each choice between cases, it asks whoever runs it by way of
//! [`GIVES`], and tells the ends of the range as they are just now. So an end can be another parameter or another field, and
//! `hidl test` can go through all cases, try others or repeat one without knowing the types.
//!
//! The first value of a call says what is asked for: `int`, `f32`, `float`, `bool`, `text`, `vec2` and so on, or a unit such as
//! `ms`, with the ends behind it. `case` with how many there are gives the number of one, and `length` that of a list. `begin`
//! stands behind all values and says whether the test goes on. Then `tell` names each of them.
use super::*;
use crate::{
    limits,
    made_up::{self, GIVES, Kind},
};

type Place = (usize, NodeId);

/// The ends of a range, and whether the last one belongs to it.
#[derive(Clone, Copy)]
struct Ends([Option<Value>; 2], bool);

impl Ends {
    const NONE: Self = Self([None; 2], true);
}

impl Context<'_, '_> {
    /// The function that makes up a struct or a case of an enum. A type can have itself in it, as a list in a tree does. Its
    /// place is the whole type, as it works out the ends of the ranges in there.
    fn maker(&mut self, place: Place, gives: Type) -> FnId {
        if let Some(&maker) = self.makers.get(&place) {
            return maker;
        }
        let file = &self.res.files[place.0];
        let node = &file.ast.nodes[place.1];
        let name = node.name.and_then(|name| name.text(file.source)).unwrap_or_default();
        let mut f = Function::new(format!("<made up:{name}>"), Source(place.0 as u32), node.span);
        f.result = gives;
        let maker = self.module.functions.push(f);
        self.known.insert(maker);
        self.makers.insert(place, maker);
        maker
    }

    /// Writes the functions that [`Self::maker`] gave out.
    pub(super) fn compile_makers(&mut self) -> Result<()> {
        loop {
            let mut open = self.makers.iter().filter(|&(_, &maker)| self.module.functions[maker].blocks.is_empty());
            let Some((&place, &maker)) = open.next() else { return Ok(()) };
            let f = self.module.functions[maker].clone();
            let gives = f.result;
            let node = &self.res.files[place.0].ast.nodes[place.1];
            let s = node.name.unwrap_or(node.span);
            let builder = Builder::new(f)?;
            let mut body = Body::bare(self, place.0, maker, builder, Some(gives));
            match gives {
                Type::Record(record) => body.make_struct(record, s)?,
                _ => body.make_case(place, s)?,
            }
            self.module.functions[maker] = body.builder.finish()?;
        }
    }

    /// In which order the fields of a struct get their values, and whether their ranges count then. A range can name other
    /// fields, which have to be there before. One that asks for more than the fields is only looked at when the struct is made.
    fn order(&self, record: u32) -> Vec<(usize, bool)> {
        fn add(cx: &Context<'_, '_>, record: u32, at: usize, seen: &mut Vec<usize>, order: &mut Vec<(usize, bool)>) {
            if seen.contains(&at) {
                return;
            }
            seen.push(at);
            let shape = &cx.shapes.shapes[record as usize];
            let file = &cx.res.files[shape.site.file];
            let mut counts = true;
            if let Some(limits) = file.ast.limits(shape.fields[at].node) {
                for name in limits::names_in(file, limits) {
                    counts &= cx.struct_function(record, name).is_none();
                    if let Some(other) = shape.offset(name) {
                        add(cx, record, other, seen, order);
                        counts &= order.iter().any(|&(before, _)| before == other);
                    }
                }
            }
            order.push((at, counts));
        }
        let (mut seen, mut order) = (vec![], vec![]);
        for at in 0..self.shapes.shapes[record as usize].fields.len() {
            add(self, record, at, &mut seen, &mut order);
        }
        order
    }
}

impl Body<'_, '_, '_> {
    /// Gives the parameters of a test their values, and leaves it if nobody wants more than those.
    pub(super) fn make_up(&mut self, test: NodeId) -> Result<()> {
        let parameters = classes::parameters(self.file, test);
        let ast = &self.file.ast;
        let whole = ast.nodes[test].name.unwrap_or(ast.nodes[test].span);
        let mut given = vec![];
        for &parameter in &parameters {
            let name = ast.nodes[parameter].name.ok_or("missing parameter")?;
            let value = self.make_declared(parameter, true, name)?;
            self.bind(self.cx.slots[&(self.index, parameter)], value, name)?;
            given.push((name, value));
        }
        if given.is_empty() {
            return Ok(());
        }
        let goes_on = self.given("begin", Ends::NONE, Type::Bool, whole)?;
        let [runs, leaves] = std::array::from_fn(|_| self.builder.block());
        self.branch(goes_on, runs, leaves, whole)?;
        self.enter(leaves)?;
        self.ret(None, whole)?;
        self.enter(runs)?;
        for (name, value) in given {
            let value = self.coerce(value, Type::Dynamic, name)?;
            let value = self.emit(Op::Written, &[value], Type::Str, name)?;
            let text = name.text(self.file.source).unwrap_or_default().to_owned();
            let text = self.emit(Op::Str(text), &[], Type::Str, name)?;
            self.given("tell", Ends([Some(text), Some(value)], true), Type::Dynamic, name)?;
        }
        Ok(())
    }

    /// Asks for one value.
    fn given(&mut self, what: &str, Ends(ends, takes_last): Ends, ty: Type, s: Span) -> Result<Value> {
        self.cx.register_host_function(GIVES);
        let mut args = Args::new();
        args.push(self.emit(Op::Effect(GIVES.to_owned()), &[], Type::Dynamic, s)?);
        let what = self.emit(Op::Str(what.to_owned()), &[], Type::Str, s)?;
        args.push(self.coerce(what, Type::Dynamic, s)?);
        for end in ends {
            let end = match end {
                Some(end) => end,
                None => self.emit(Op::Null, &[], Type::Null, s)?,
            };
            args.push(self.coerce(end, Type::Dynamic, s)?);
        }
        let takes_last = self.emit(Op::Bool(takes_last), &[], Type::Bool, s)?;
        args.push(self.coerce(takes_last, Type::Dynamic, s)?);
        let value = self.emit(Op::CallDyn, &args, Type::Dynamic, s)?;
        self.coerce(value, ty, s)
    }

    /// Which one it is of so many.
    fn one_of(&mut self, count: usize, s: Span) -> Result<Value> {
        let count = self.emit(Op::Int(count as i64), &[], Type::Int, s)?;
        self.given("case", Ends([None, Some(count)], false), Type::Int, s)
    }

    /// Makes up the value of a parameter or a field of this file.
    fn make_declared(&mut self, declaration: NodeId, counts: bool, s: Span) -> Result<Value> {
        let file = self.file;
        let ends = match self.cx.res.limits((self.index, declaration)).filter(|_| counts) {
            Some(limits) => Ends(self.ends(declaration, limits, s)?, self.cx.res.files[limits.0].ast.takes_last(limits.1)),
            None => Ends::NONE,
        };
        let spelled = made_up::spelled(file, declaration).ok_or("missing type")?;
        let value = self.make(&spelled, ends, s)?;
        if spelled.ends_with('?') {
            return Ok(value);
        }
        match annotation(&mut self.cx.module, self.cx.shapes, &self.cx.items, self.index, file, declaration)? {
            Some(ty) => self.coerce(value, ty, s),
            None => Ok(value),
        }
    }

    /// Makes up a value of the type that this file spells so.
    fn make(&mut self, spelled: &str, ends: Ends, s: Span) -> Result<Value> {
        match made_up::kind(self.cx.res, self.index, spelled).ok_or("nobody can make up a value of this type")? {
            Kind::Plain(ty) => {
                let what = match ty {
                    Type::Bool => "bool",
                    Type::Int => "int",
                    Type::F32 => "f32",
                    Type::F64 => "float",
                    Type::Vec2 => "vec2",
                    Type::Vec3 => "vec3",
                    Type::Vec4 => "vec4",
                    Type::Measure(Unit::Length) => Unit::Px.suffix(),
                    Type::Measure(unit) => unit.suffix(),
                    _ => "text",
                };
                self.given(what, ends, ty, s)
            }
            Kind::Struct(place) => {
                let is_it = |shape: &crate::shapes::Shape| shape.site.file == place.0 && Some(shape.site.span) == self.cx.res.files[place.0].ast.nodes[place.1].name;
                let record = self.cx.shapes.shapes.iter().position(is_it).ok_or("missing struct")?;
                self.call_maker(place, Type::Record(record as u32), s)
            }
            Kind::Cases(place) => {
                let gives = self.cx.enum_ids.get(&place).map_or(Type::Dynamic, |&id| Type::Enum(id));
                self.call_maker(place, gives, s)
            }
            Kind::Maybe(rest) => {
                let is_there = self.one_of(2, s)?;
                let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
                let is_there = self.binary("==", is_there, one, s)?;
                let [some, none, join] = std::array::from_fn(|_| self.builder.block());
                let made = self.builder.param(join, Type::Dynamic)?;
                self.branch(is_there, some, none, s)?;
                self.enter(some)?;
                let value = self.make(rest, ends, s)?;
                let value = self.coerce(value, Type::Dynamic, s)?;
                self.jump(join, &[value], s)?;
                self.enter(none)?;
                let null = self.emit(Op::Null, &[], Type::Null, s)?;
                let null = self.coerce(null, Type::Dynamic, s)?;
                self.jump(join, &[null], s)?;
                self.enter(join)?;
                Ok(made)
            }
            Kind::List(item) => {
                let list = self.emit(Op::List, &[], Type::Dynamic, s)?;
                let count = self.given("length", Ends::NONE, Type::Int, s)?;
                let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
                let made = self.builder.var(Type::Int);
                self.builder.write(self.here()?, made, zero)?;
                let [head, body, exit] = std::array::from_fn(|_| self.builder.block());
                self.jump(head, &[], s)?;
                self.current = Some(head);
                let at = self.builder.read(head, made)?;
                let goes_on = self.binary("<", at, count, s)?;
                self.branch(goes_on, body, exit, s)?;
                self.enter(body)?;
                let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
                let next = self.binary("+", at, one, s)?;
                self.builder.write(body, made, next)?;
                let value = self.make(item, Ends::NONE, s)?;
                let value = self.coerce(value, Type::Dynamic, s)?;
                self.emit(Op::Push, &[list, value], Type::Unit, s)?;
                self.jump(head, &[], s)?;
                self.builder.seal(head)?;
                self.enter(exit)?;
                Ok(list)
            }
        }
    }

    fn call_maker(&mut self, place: Place, gives: Type, s: Span) -> Result<Value> {
        let maker = self.cx.maker(place, gives);
        let callee = self.emit(Op::Function(maker), &[], Type::Func(maker), s)?;
        self.emit(Op::Call, &[callee], gives, s)
    }

    /// The body of the function that makes up a struct.
    fn make_struct(&mut self, record: u32, s: Span) -> Result<()> {
        let shape = &self.cx.shapes.shapes[record as usize];
        self.receivers.push(BTreeMap::new());
        for (at, counts) in self.cx.order(record) {
            let field = &shape.fields[at];
            let value = self.make_declared(field.node, counts, field.site.span)?;
            self.receivers[0].insert(field.name.clone(), value);
        }
        let values = self.receivers.pop().ok_or("missing fields")?;
        let mut args = Args::new();
        for field in &shape.fields {
            args.push(self.emit(Op::Str(field.name.clone()), &[], Type::Str, s)?);
            args.push(values[&field.name]);
        }
        let made = self.emit(Op::Record(record), &args, Type::Record(record), s)?;
        self.made(made, s)?;
        self.ret(Some(made), s)
    }

    /// The body of the function that makes up a case of an enum or a union.
    fn make_case(&mut self, place: Place, s: Span) -> Result<()> {
        let cases = made_up::cases(self.cx.res, place);
        let chosen = self.one_of(cases.len(), s)?;
        for (at, &case) in cases.iter().enumerate() {
            let next = if at + 1 < cases.len() {
                let own = self.emit(Op::Int(at as i64), &[], Type::Int, s)?;
                let is_it = self.binary("==", chosen, own, s)?;
                let [this, next] = std::array::from_fn(|_| self.builder.block());
                self.branch(is_it, this, next, s)?;
                self.enter(this)?;
                Some(next)
            } else {
                None
            };
            let name = self.file.ast.nodes[case].name.and_then(|name| name.text(self.file.source)).unwrap_or_default();
            let case = self.cx.variant_in(place.0, place.1, name).ok_or("missing case")?;
            let mut values = Args::new();
            for &parameter in &case.parameters {
                values.push(self.make_declared(parameter, true, s)?);
            }
            let (op, _, ty) = case.make();
            let made = self.emit(op, &values, ty, s)?;
            self.ret(Some(made), s)?;
            if let Some(next) = next {
                self.enter(next)?;
            }
        }
        Ok(())
    }
}
