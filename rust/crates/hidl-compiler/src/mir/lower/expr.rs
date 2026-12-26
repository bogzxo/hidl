use super::*;

const IN_BRACKETS: &str =
    "'await' takes only what stands right behind it. Put the time in brackets, 'await (n * 1s)'.";

impl Body<'_, '_, '_> {
    pub(super) fn slot_type(&self, slot: Slot) -> Option<Type> {
        if let Some(&f) = self.cx.functions.get(&slot) {
            Some(Type::Func(f))
        } else if let Some(&g) = self.cx.globals.get(&slot) {
            Some(self.cx.module.globals[g].ty)
        } else {
            match self.locals.get(&slot)? {
                Place::Ssa(var) => self.builder.var_type(*var),
                Place::Cell(_) => Some(self.cx.module.cells[self.cx.cells[&slot]].ty),
            }
        }
    }
    pub(super) fn coerce(&mut self, v: Value, ty: Type, s: Span) -> Result<Value> {
        let from = self.builder.ty(v)?;
        if from == ty {
            return Ok(v);
        }
        self.at(s);
        let op = match (from, ty) {
            (Type::Measure(a), Type::Measure(b)) if a.compatible(b) => Op::ConvertUnit,
            (Type::Measure(_), Type::Measure(_)) => return Err("incompatible units"),
            (Type::Tuple, _) if ty.is_vec() && self.tuples.contains_key(&v) => {
                let lanes = self.tuples[&v].clone();
                return self.vector(lanes, ty, s);
            }
            (Type::Tuple, Type::Product(_)) => {
                let boxed = self.emit(Op::Box, &[v], Type::Dynamic, s)?;
                return self.emit(Op::Guard, &[boxed], ty, s);
            }
            // A class or enum reference may be null, like any other object.
            (Type::Null, Type::Class(_) | Type::Enum(_)) => {
                let boxed = self.emit(Op::Box, &[v], Type::Dynamic, s)?;
                return self.emit(Op::Guard, &[boxed], ty, s);
            }
            (Type::Str, Type::Motion) => return Err("motion requires constant text"),
            (Type::Int | Type::F32, Type::F64) => Op::Widen,
            (Type::Dynamic, Type::Record(id)) => return self.materialize(v, id, s),
            // A number that is dynamic becomes a `float` as one whose type is known.
            (Type::Dynamic, Type::F64) => Op::CastNum,
            // `frozen` asks for a frozen value, so a mutable one is frozen here.
            (t, Type::Frozen) if t.public() => Op::Freeze,
            // A `duration` that is dynamic holds milliseconds, see below.
            (Type::Dynamic, Type::Measure(Unit::Seconds)) => {
                let v = self.emit(Op::Guard, &[v], Type::Measure(Unit::Ms), s)?;
                return self.emit(Op::ConvertUnit, &[v], ty, s);
            }
            (Type::Dynamic, t) if t.public() => Op::Guard,
            // A `duration` holds milliseconds, and nobody who gets the value later can tell what it was written in.
            (Type::Measure(Unit::Seconds), Type::Dynamic) => {
                let v = self.emit(Op::ConvertUnit, &[v], Type::Measure(Unit::Ms), s)?;
                return self.emit(Op::Box, &[v], ty, s);
            }
            (t, Type::Dynamic) if t.public() => Op::Box,
            (Type::Class(id), Type::Class(base)) if self.cx.module.is_a(id, base) => {
                let boxed = self.emit(Op::Box, &[v], Type::Dynamic, s)?;
                return self.emit(Op::Guard, &[boxed], ty, s);
            }
            (from, want) => return self.not_a(want, from, s),
        };
        self.emit(op, &[v], ty, s)
    }
    /// A vector of these numbers.
    pub(super) fn vector(&mut self, mut lanes: Args, ty: Type, s: Span) -> Result<Value> {
        let (op, count, wrong) = match ty {
            Type::Vec2 => (Op::Vec2, 2, "a vec2 has two numbers"),
            Type::Vec3 => (Op::Vec3, 3, "a vec3 has three numbers"),
            _ => (Op::Vec4, 4, "a vec4 has four numbers"),
        };
        if lanes.len() != count {
            return Err(wrong);
        }
        for lane in &mut lanes {
            let of = self.builder.ty(*lane)?;
            if of != Type::F32 {
                if !of.number() && of != Type::Dynamic {
                    return self.not_a(Type::F32, of, s);
                }
                *lane = self.emit(Op::CastNum, &[*lane], Type::F32, s)?;
            }
        }
        self.emit(op, &lanes, ty, s)
    }
    /// `(1, 2)` beside a vector is a vector.
    fn beside_vector(&mut self, v: Value, other: Value, s: Span) -> Result<Value> {
        let ty = match self.builder.ty(other)? {
            // What a rotation turns.
            Type::Quat => Type::Vec3,
            ty => ty,
        };
        if ty.is_vec() && self.builder.ty(v)? == Type::Tuple {
            return self.coerce(v, ty, s);
        }
        Ok(v)
    }
    pub(super) fn literal(
        &mut self,
        s: Span,
        expected: Option<Type>,
        negative: bool,
    ) -> Result<Value> {
        let src = s.text(self.file.source).unwrap();
        let kind = self.file.ast.tokens_in(s)[0].kind;
        let (op, ty) = match src {
            "null" => (Op::Null, Type::Null),
            "true" | "false" => (Op::Bool(src == "true"), Type::Bool),
            _ if kind == K::Version => {
                let parts = src
                    .replace('_', "")
                    .split('.')
                    .map(str::parse)
                    .collect::<std::result::Result<Vec<u32>, _>>()
                    .map_err(|_| "version component")?;
                (
                    Op::Version(parts.try_into().map_err(|_| "version width")?),
                    Type::Version,
                )
            }
            _ if kind == K::String && expected == Some(Type::Motion) => {
                let text = crate::graph::decode(src).ok_or("bad string")?;
                if self.cx.module.invalid_motion(&text).is_some() {
                    return Err("invalid motion");
                }
                (Op::Motion(text), Type::Motion)
            }
            _ if kind == K::Measure
                // An angle says that it counts degrees.
                || matches!(expected, Some(Type::Measure(unit)) if unit != Unit::Deg)
                    && matches!(kind, K::Decimal | K::Real) =>
            {
                let (raw, unit) = if kind == K::Measure {
                    Unit::ALL
                        .into_iter()
                        .find_map(|u| src.strip_suffix(u.suffix()).map(|s| (s, u)))
                        .ok_or("incompatible units")?
                } else if let Some(Type::Measure(u)) = expected {
                    (src, if u == Unit::Length { Unit::Px } else { u })
                } else {
                    return Err("incompatible units");
                };
                let digits = raw.replace('_', "");
                let bits = if unit == Unit::Frames {
                    let n = digits
                        .parse::<u64>()
                        .map_err(|_| "frames require integer")?;
                    if n > i64::MAX as u64 + u64::from(negative) {
                        return Err("integer out of range");
                    }
                    n
                } else {
                    let n = digits.parse::<f64>().map_err(|_| "float out of range")?;
                    if !n.is_finite() {
                        return Err("float out of range");
                    }
                    n.to_bits()
                };
                (Op::Measure(bits), Type::Measure(unit))
            }
            _ if kind == K::Real && expected == Some(Type::Int) => {
                return Err("fraction cannot initialize int");
            }
            _ if kind == K::String => (
                Op::Str(crate::graph::decode(src).ok_or("bad string")?),
                Type::Str,
            ),
            _ if matches!(kind, K::Decimal | K::Real | K::Hex) => {
                let digits = src.replace('_', "");
                if kind != K::Hex && expected == Some(Type::F32) {
                    let x = digits.parse::<f32>().map_err(|_| "bad f32")?;
                    if !x.is_finite() {
                        return Err("f32 out of range");
                    }
                    (Op::F32(x.to_bits()), Type::F32)
                } else if kind == K::Real || (kind == K::Decimal && expected == Some(Type::F64)) {
                    let x = digits.parse::<f64>().map_err(|_| "bad float")?;
                    if !x.is_finite() {
                        return Err("float out of range");
                    }
                    (Op::F64(x.to_bits()), Type::F64)
                } else {
                    let magnitude = if let Some(hex) = digits.strip_prefix("0x") {
                        u64::from_str_radix(hex, 16)
                    } else {
                        digits.parse::<u64>()
                    }
                    .map_err(|_| "integer out of range")?;
                    if magnitude > i64::MAX as u64 + u64::from(negative) {
                        return Err("integer out of range");
                    }
                    (Op::Int(magnitude as i64), Type::Int)
                }
            }
            _ if kind == K::Size => {
                let (lw, lh) = src.split_once(['x', 'X']).ok_or("bad size literal")?;
                let w = lw.parse::<f64>().map_err(|_| "bad size width")?;
                let h = lh.parse::<f64>().map_err(|_| "bad size height")?;
                let vw = self.emit(Op::F64(w.to_bits()), &[], Type::F64, s)?;
                let vh = self.emit(Op::F64(h.to_bits()), &[], Type::F64, s)?;
                return self.emit(Op::Vector, &[vw, vh], Type::Dynamic, s);
            }
            _ => return Err("unsupported literal"),
        };
        self.emit(op, &[], ty, s)
    }
    fn real(&self, id: NodeId) -> bool {
        let n = &self.file.ast.nodes[id];
        match n.kind {
            N::Name => self.is_pi(id),
            N::Literal => matches!(self.file.ast.tokens_in(n.span)[0].kind, K::Real | K::Decimal),
            N::Group | N::Unary => self.real(n.children[0]),
            _ => false,
        }
    }
    /// Whether it is the name of the number, which is as good as written out.
    fn is_pi(&self, id: NodeId) -> bool {
        self.cx.builtins.get(&(self.index, id)) == Some(&"pi")
    }
    // Only peek at established types. Never run a right-hand expression
    // early to discover its type.
    fn hint(&self, id: NodeId) -> Option<Type> {
        let n = &self.file.ast.nodes[id];
        match n.kind {
            N::Name | N::Member if self.target(id).is_ok() => {
                let slot = self.target(id).ok()?;
                match self.cx.class_member(slot) {
                    Some((name, _)) => self.own_field(&name),
                    None => self.slot_type(slot),
                }
            }
            N::Member
                if self.file.ast.nodes[n.children[0]].span.text(self.file.source)
                    == Some("this") =>
            {
                self.own_field(n.name?.text(self.file.source)?)
            }
            N::Name if self.is_pi(id) => Some(Type::F64),
            N::Literal => match self.file.ast.tokens_in(n.span)[0].kind {
                K::Real => Some(Type::F64),
                K::Decimal | K::Hex => Some(Type::Int),
                _ => None,
            },
            N::Binary
                if matches!(
                    n.operator.and_then(|s| s.text(self.file.source)),
                    Some("+" | "-" | "*" | "/" | "%")
                ) =>
            {
                let (left, right) = (n.children[0], n.children[1]);
                let (a, b) = (self.hint(left)?, self.hint(right)?);
                if a == b {
                    Some(a)
                } else if (a == Type::F32 && self.real(right))
                    || (b == Type::F32 && self.real(left))
                {
                    Some(Type::F32)
                } else if a.number() && b.number() {
                    let narrow = self.behaves() && (a == Type::F32 || b == Type::F32);
                    Some(if narrow { Type::F32 } else { Type::F64 })
                } else {
                    None
                }
            }
            N::Group | N::Unary => self.hint(n.children[0]),
            N::Call => {
                if let Type::Func(f) = self.hint(n.children[0])? {
                    Some(self.cx.module.functions[f].result)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    /// What stands beside `value` is read as this. What a map has at a key may be missing and is any value then, but as
    /// the case of an enum it is known, so that `ways["door"] == Up` needs no more.
    fn peer_of(&self, value: Value) -> Result<Type> {
        let known = self.present.get(&value).copied().filter(|ty| matches!(ty, Type::Enum(_)));
        known.map_or_else(|| self.builder.ty(value), Ok)
    }

    pub(super) fn operand(&mut self, id: NodeId, peer: Type) -> Result<Value> {
        let expected = match peer {
            Type::F32 if self.real(id) => Some(Type::F32),
            // `mood == calm`.
            Type::Enum(_) if self.file.ast.nodes[id].kind == N::Name && self.target(id).is_err() => Some(peer),
            _ => None,
        };
        self.expr(id, expected)
    }

    /// Whether this is a list for certain. One without a type of its own is known where its brackets stand.
    fn is_list(&self, value: Value) -> bool {
        matches!(self.builder.ty(value), Ok(Type::List(_))) || matches!(self.builder.op(value), Some(Op::List | Op::ListNew))
    }

    pub(super) fn binary(
        &mut self,
        op: &str,
        mut a: Value,
        mut b: Value,
        s: Span,
    ) -> Result<Value> {
        self.at(s);
        let bin = match op {
            "+" => Binary::Add,
            "-" => Binary::Sub,
            "*" => Binary::Mul,
            "/" => Binary::Div,
            "%" => Binary::Rem,
            "==" => Binary::Eq,
            "!=" => Binary::Ne,
            "<" => Binary::Lt,
            "<=" => Binary::Le,
            ">" => Binary::Gt,
            ">=" => Binary::Ge,
            _ => return Err("unsupported binary operator"),
        };
        a = self.beside_vector(a, b, s)?;
        b = self.beside_vector(b, a, s)?;
        let (l, r) = (self.builder.ty(a)?, self.builder.ty(b)?);
        if (matches!(l, Type::Measure(_)) || matches!(r, Type::Measure(_)))
            && !matches!(l, Type::Dynamic | Type::Null)
            && !matches!(r, Type::Dynamic | Type::Null)
        {
            let ty = Unit::result(bin, l, r).ok_or("incompatible units")?;
            return self.emit(Op::Binary(bin), &[a, b], ty, s);
        }
        if matches!(bin, Binary::Eq | Binary::Ne)
            && l != r
            && matches!((l, r), (Type::Record(_), Type::Record(_)))
        {
            a = self.coerce(a, Type::Dynamic, s)?;
            b = self.coerce(b, Type::Dynamic, s)?;
            return self.emit(Op::Binary(bin), &[a, b], Type::Bool, s);
        }
        if (l.spatial() || r.spatial()) && l != Type::Dynamic && r != Type::Dynamic {
            return self.spatial_binary(op, bin, a, b, s);
        }
        let ty = if bin.comparison() {
            if !(l.number() && r.number()
                || l.public() && r.public() && (l == Type::Dynamic || r == Type::Dynamic)
                || l == Type::Str && r == Type::Str
                || matches!(bin, Binary::Eq | Binary::Ne)
                    && l.public()
                    && r.public()
                    && (l == r || l == Type::Null || r == Type::Null))
            {
                return Err("incompatible comparison");
            }
            Type::Bool
        } else if [a, b].into_iter().any(|side| self.is_list(side)) {
            // Whatever is on the other side, this would only fail once it runs.
            return Err("arithmetic with a list");
        } else if l == Type::Dynamic || r == Type::Dynamic {
            a = self.coerce(a, Type::Dynamic, s)?;
            b = self.coerce(b, Type::Dynamic, s)?;
            Type::Dynamic
        } else if l.is_vec() && r == l && matches!(bin, Binary::Add | Binary::Sub | Binary::Mul | Binary::Div) {
            l
        } else if l.is_vec() && r.number() && matches!(bin, Binary::Mul | Binary::Div) {
            if r != Type::F32 {
                b = self.emit(Op::CastNum, &[b], Type::F32, s)?;
            }
            l
        } else if l.number() && r.is_vec() && matches!(bin, Binary::Mul | Binary::Div) {
            if l != Type::F32 {
                a = self.emit(Op::CastNum, &[a], Type::F32, s)?;
            }
            r
        } else if l == Type::Str && r == l && bin == Binary::Add {
            Type::Str
        } else if l.number() && r.number() {
            if l == r {
                l
            } else {
                let ty = self.joined(&[l, r]);
                a = self.as_float(a, ty, s)?;
                b = self.as_float(b, ty, s)?;
                ty
            }
        } else {
            return Err("unsupported arithmetic types");
        };
        self.emit(Op::Binary(bin), &[a, b], ty, s)
    }
    /// The kind of float in which numbers of these types come together.
    pub(super) fn joined(&self, types: &[Type]) -> Type {
        // The rule of dynamic arithmetic. A behaviour counts in `f32` like the
        // engine, so its fields keep giving the same numbers now that they are typed.
        let narrow = types.iter().all(|&ty| ty == Type::F32) || types.contains(&Type::F32) && self.behaves();
        if narrow { Type::F32 } else { Type::F64 }
    }
    pub(super) fn as_float(&mut self, v: Value, ty: Type, s: Span) -> Result<Value> {
        if ty == Type::F32 && self.builder.ty(v)? != ty {
            return self.emit(Op::CastNum, &[v], ty, s);
        }
        self.coerce(v, ty, s)
    }
    /// Note what a value read from the declaration at `node` is unless null.
    pub(super) fn declared_present(&mut self, value: Value, file: usize, node: NodeId) {
        let files = &self.cx.res.files;
        let noted = self.cx.present.entry((file, node));
        if let Some(ty) = *noted.or_insert_with(|| present(&files[file], node)) {
            self.present.insert(value, ty);
        }
    }
    /// The value of `id` for the declaration at `node`, which has type `ty`. A
    /// written number takes the type an `f32?` has when it is there.
    pub(super) fn lent(
        &mut self,
        id: NodeId,
        ty: Option<Type>,
        (file, node): (usize, NodeId),
    ) -> Result<Value> {
        if ty == Some(Type::Dynamic)
            && (self.typed() || self.behaves())
            && self.number(id).is_some()
            && let Some(float) = present(&self.cx.res.files[file], node)
            && matches!(float, Type::F32 | Type::F64)
        {
            let value = self.expr(id, Some(float))?;
            return self.coerce(value, Type::Dynamic, self.file.ast.nodes[id].span);
        }
        self.expr(id, ty)
    }
    /// What one of several ways gives: null after a call that gives nothing,
    /// where the others may give anything.
    fn or_null(&mut self, value: Value, ty: Type, s: Span) -> Result<Value> {
        match (self.builder.ty(value)?, ty) {
            (Type::Unit, Type::Dynamic) => self.emit(Op::Null, &[], Type::Null, s),
            _ => Ok(value),
        }
    }
    /// The same for what the function gives back.
    pub(super) fn given_back(&mut self, id: NodeId) -> Result<Value> {
        let frame = &self.cx.res.frames[self.id.0 as usize];
        self.lent(id, self.result, (frame.file, frame.owner))
    }
    /// Where a class declares a field.
    pub(super) fn field_node(&self, class: u32, name: &str) -> Option<(usize, NodeId)> {
        self.cx.declared(class, name)
    }
    fn field_present(&mut self, value: Value, class: u32, name: &str) {
        if self.builder.ty(value) == Ok(Type::Dynamic)
            && let Some((file, node)) = self.field_node(class, name)
        {
            self.declared_present(value, file, node);
        }
    }
    /// The type of a value that is not null, if it is known.
    fn if_present(&self, value: Value) -> Result<Option<Type>> {
        Ok(match self.builder.ty(value)? {
            Type::Dynamic => self.present.get(&value).copied(),
            Type::Null => None,
            ty => Some(ty),
        })
    }
    /// What stands in for a value of type `ty` that is null. A written number
    /// takes that type, and everything else keeps its own.
    fn stand_in(&mut self, id: NodeId, ty: Option<Type>) -> Result<Value> {
        let n = &self.file.ast.nodes[id];
        let number = self.number(id).is_some();
        let expected = match n.kind {
            N::Group if n.children.len() == 1 => return self.stand_in(n.children[0], ty),
            _ if number && ty.is_some_and(Type::number) => ty,
            N::Name if matches!(ty, Some(Type::Enum(_))) && self.target(id).is_err() => ty,
            N::Literal | N::Name | N::Member | N::Call | N::Index => None,
            N::Binary if n.operator.and_then(|op| op.text(self.file.source)) == Some("??") => None,
            _ => Some(Type::Dynamic),
        };
        self.expr(id, expected)
    }
    /// `left ?? right`. Where the type of what may be null is known and the
    /// other side has it too, so has the result.
    fn coalesce(&mut self, left: NodeId, right: NodeId, s: Span) -> Result<Value> {
        let lhs = self.expr(left, None)?;
        let known = self.typed() || self.behaves();
        let own = self.builder.ty(lhs)?;
        // An object or a case of an enum may be null whatever its type says.
        if !known && !matches!(own, Type::Dynamic | Type::Null | Type::Class(_) | Type::Enum(_)) {
            return Err("coalescing needs dynamic or null");
        }
        // Checking a list or a record would look at everything in it.
        let checks = |ty: &Type| {
            *ty == own
                || Element::of(*ty).is_some_and(|el| !matches!(el, Element::Record(_) | Element::Motion))
        };
        let ty = self.if_present(lhs)?.filter(|ty| known && checks(ty));
        let value = self.coerce(lhs, Type::Dynamic, s)?;
        let test = self.emit(Op::IsNull, &[value], Type::Bool, s)?;
        let [absent, there, join] = [(); 3].map(|()| self.builder.block());
        let result = self.builder.param(join, Type::Dynamic)?;
        self.branch(test, absent, there, s)?;
        self.enter(absent)?;
        let other = self.stand_in(right, ty.or(Some(own).filter(|own| matches!(own, Type::Enum(_)))));
        let other = self.arrived(other)?;
        let mut same = ty;
        if let Some(other) = other {
            same = ty.filter(|&ty| self.builder.ty(other).is_ok_and(|other| other == ty));
            if let Some(ty) = same {
                self.builder.retype(result, ty)?;
            } else if ty.is_some() && self.if_present(other)? == ty {
                self.present.extend(ty.map(|ty| (result, ty)));
            }
            let other = self.coerce(other, same.unwrap_or(Type::Dynamic), s)?;
            self.jump(join, &[other], s)?;
        } else if let Some(ty) = ty {
            self.builder.retype(result, ty)?;
        }
        self.enter(there)?;
        let value = match same {
            Some(ty) if ty == own => lhs,
            // A number that got in without a check may have another size.
            Some(ty @ (Type::F32 | Type::F64)) => self.emit(Op::CastNum, &[value], ty, s)?,
            Some(ty) => self.coerce(value, ty, s)?,
            None => value,
        };
        self.jump(join, &[value], s)?;
        self.enter(join)?;
        Ok(result)
    }
    fn short(&mut self, op: &str, left: NodeId, right: NodeId, s: Span) -> Result<Value> {
        if op == "??" {
            return self.coalesce(left, right, s);
        }
        let test = self.expr(left, Some(Type::Bool))?;
        let rhs = self.builder.block();
        let join = self.builder.block();
        let value = self.builder.param(join, Type::Bool)?;
        let mut edges = [Edge::new(rhs, &[]), Edge::new(join, &[test])];
        if op == "||" {
            edges.swap(0, 1);
        }
        self.end(Term::Branch(test, edges), s)?;
        self.enter(rhs)?;
        let v = self.expr(right, Some(Type::Bool));
        if let Some(v) = self.arrived(v)? {
            self.jump(join, &[v], s)?;
        }
        self.enter(join)?;
        Ok(value)
    }
    fn choose(&mut self, c: &[NodeId], s: Span, expected: Option<Type>) -> Result<Value> {
        let cond = self.expr(c[0], Some(Type::Bool))?;
        let yes = self.builder.block();
        let no = self.builder.block();
        self.branch(cond, yes, no, s)?;
        self.enter(yes)?;
        let a = self.expr(c[1], expected);
        let Some(a) = self.arrived(a)? else {
            self.enter(no)?;
            return self.expr(c[2], expected);
        };
        let ty = self.builder.ty(a)?;
        if !ty.public() {
            return Err("conditional requires values");
        }
        let join = self.builder.block();
        let v = self.builder.param(join, ty)?;
        let chosen = self.current.take();
        self.enter(no)?;
        let b = self.expr(c[2], expected);
        let Some(mut b) = self.arrived(b)? else {
            self.current = chosen;
            self.jump(join, &[a], s)?;
            self.enter(join)?;
            return Ok(v);
        };
        let other = self.builder.ty(b)?;
        if other != ty
            && self.behaves()
            && (ty == Type::F32 && other.number() || other == Type::F32 && ty.number())
        {
            b = self.as_float(b, Type::F32, s)?;
            let refused = self.current.take();
            self.current = chosen;
            let a = self.as_float(a, Type::F32, s)?;
            self.builder.retype(v, Type::F32)?;
            self.jump(join, &[a], s)?;
            self.current = refused;
            self.jump(join, &[b], s)?;
            self.enter(join)?;
            return Ok(v);
        }
        let mixed = other != ty;
        if mixed && !(other.public() && (ty == Type::Dynamic || other == Type::Dynamic)) {
            return Err("conditional requires compatible branch types");
        }
        // One dynamic branch makes the whole expression dynamic.
        if mixed {
            b = self.coerce(b, Type::Dynamic, s)?;
        }
        let refused = self.current.take();
        self.current = chosen;
        let a = if mixed { self.coerce(a, Type::Dynamic, s)? } else { a };
        if mixed {
            self.builder.retype(v, Type::Dynamic)?;
        }
        self.jump(join, &[a], s)?;
        self.current = refused;
        self.jump(join, &[b], s)?;
        self.enter(join)?;
        Ok(v)
    }
    fn comparisons(&mut self, id: NodeId) -> Result<Value> {
        let node = &self.file.ast.nodes[id];
        let c = &node.children;
        let mut lhs = self.operand(c[0], self.hint(c[1]).unwrap_or(Type::Dynamic))?;
        let mut join = None;
        for (i, op) in self.file.ast.operators(id).enumerate() {
            let rhs = self.operand(c[i + 1], self.peer_of(lhs)?)?;
            if self.real(c[i])
                && self.builder.ty(rhs)? == Type::F32
                && self.builder.ty(lhs)? != Type::F32
            {
                lhs = self.operand(c[i], Type::F32)?;
            }
            let part = Span {
                start: self.file.ast.nodes[c[i]].span.start,
                end: self.file.ast.nodes[c[i + 1]].span.end,
            };
            let test = self.binary(op.text(self.file.source).unwrap(), lhs, rhs, part)?;
            if i + 2 == c.len() {
                if let Some((b, v)) = join {
                    self.jump(b, &[test], part)?;
                    self.enter(b)?;
                    return Ok(v);
                }
                return Ok(test);
            }
            let (done, _) = match join {
                Some(j) => j,
                None => {
                    let b = self.builder.block();
                    let j = (b, self.builder.param(b, Type::Bool)?);
                    join = Some(j);
                    j
                }
            };
            let next = self.builder.block();
            self.end(
                Term::Branch(test, [Edge::new(next, &[]), Edge::new(done, &[test])]),
                part,
            )?;
            self.enter(next)?;
            lhs = rhs;
        }
        Err("missing comparison operator")
    }
    fn template(&mut self, id: NodeId) -> Result<Value> {
        let n = &self.file.ast.nodes[id];
        let mut out = self.emit(Op::Str(String::new()), &[], Type::Str, n.span)?;
        let mut holes = n.children.iter();
        let mut skip = 0;
        for t in self.file.ast.tokens_in(n.span) {
            if t.span.start < skip {
                continue;
            }
            let (v, span) = match t.kind {
                K::Text => {
                    let raw = t
                        .span
                        .text(self.file.source)
                        .unwrap()
                        .replace("{{", "{")
                        .replace("}}", "}");
                    let text =
                        crate::graph::decode(&format!("\"{raw}\"")).ok_or("invalid template")?;
                    (self.emit(Op::Str(text), &[], Type::Str, t.span)?, t.span)
                }
                K::HoleStart => {
                    let h = &self.file.ast.nodes[*holes.next().ok_or("missing hole")?];
                    skip = h.span.end;
                    let mut value = self.expr(h.children[0], None)?;
                    if !matches!(
                        self.builder.ty(value)?,
                        Type::Bool
                            | Type::Int
                            | Type::F32
                            | Type::F64
                            | Type::Null
                            | Type::Str
                            | Type::Measure(_)
                            | Type::Motion
                            | Type::Dynamic
                    ) {
                        value = self.coerce(value, Type::Dynamic, h.span)?;
                    }
                    (self.emit(Op::Format, &[value], Type::Str, h.span)?, h.span)
                }
                _ => continue,
            };
            out = self.binary("+", out, v, span)?;
        }
        Ok(out)
    }
    /// A value for something only the running program knows: a parameter, a
    /// field or an entry. A written number takes the type that has.
    pub(super) fn handed(&mut self, id: NodeId) -> Result<Value> {
        let Some((short, long)) = self.number(id) else {
            return self.expr(id, Some(Type::Dynamic));
        };
        let value = self.expr(id, None)?;
        let op = Op::Literal(short.to_bits(), long.to_bits());
        let span = self.file.ast.nodes[id].span;
        self.emit(op, &[value], Type::Dynamic, span)
    }
    /// The number an argument is written out as, in both sizes. Nothing if it is
    /// no number, or too large for an `f32`.
    pub(super) fn number(&self, id: NodeId) -> Option<(f32, f64)> {
        let n = &self.file.ast.nodes[id];
        match n.kind {
            N::Name if self.is_pi(id) => Some((std::f32::consts::PI, std::f64::consts::PI)),
            N::Literal if self.number_literal(id) => {
                let digits = n.span.text(self.file.source)?.trim().replace('_', "");
                let short = digits.parse::<f32>().ok().filter(|x| x.is_finite())?;
                Some((short, digits.parse().ok()?))
            }
            N::Group if n.children.len() == 1 => self.number(n.children[0]),
            N::Unary if n.operator?.text(self.file.source) == Some("-") => {
                let (short, long) = self.number(n.children[0])?;
                Some((-short, -long))
            }
            _ => None,
        }
    }
    /// Whether an argument is written out as a number.
    pub(super) fn number_literal(&self, id: NodeId) -> bool {
        let n = &self.file.ast.nodes[id];
        match n.kind {
            N::Name => self.is_pi(id),
            N::Literal => matches!(self.file.ast.tokens_in(n.span)[0].kind, K::Real | K::Decimal),
            N::Group | N::Unary => n.children.iter().all(|&c| self.number_literal(c)),
            _ => false,
        }
    }
    pub(super) fn names_some(&self, given: &[NodeId]) -> bool {
        given.iter().any(|&argument| self.file.ast.nodes[argument].name.is_some())
    }
    /// For each argument the place of its parameter. `names` are those of the parameters, if it is known here which
    /// function is called.
    pub(super) fn places(&mut self, given: &[NodeId], names: Option<&[String]>) -> Result<Vec<usize>> {
        if !self.names_some(given) {
            return match names {
                Some(names) if given.len() > names.len() => Err("wrong argument count"),
                _ => Ok((0..given.len()).collect()),
            };
        }
        let mut places = vec![];
        for &argument in given {
            let node = &self.file.ast.nodes[argument];
            let named = node.name.and_then(|name| name.text(self.file.source));
            let place = match (named, names) {
                (Some(name), Some(names)) => match names.iter().position(|known| known == name) {
                    Some(place) => place,
                    None => return self.refuse(node.span, format!("There is no parameter '{name}'.")),
                },
                (Some(name), None) => {
                    let message = format!("Which function this is, is known only when it runs. Leave out `{name}:` and keep the order.");
                    return self.refuse(node.span, message);
                }
                (None, _) if self.names_some(&given[..places.len()]) => {
                    return self.refuse(node.span, "Arguments without a name go before those with one.".into());
                }
                (None, _) => places.len(),
            };
            if places.contains(&place) {
                return self.refuse(node.span, "This parameter already has a value.".into());
            }
            places.push(place);
        }
        match names {
            Some(names) if places.iter().any(|&place| place >= names.len()) => Err("wrong argument count"),
            _ => Ok(places),
        }
    }
    /// `method` is what the function takes, if it is a method and known which one.
    /// `object` is the struct whose function is called, which it gets behind its other values.
    pub(super) fn call(
        &mut self,
        callee: Value,
        c: &[NodeId],
        method: Option<&classes::Takes>,
        object: Option<Value>,
        s: Span,
    ) -> Result<Value> {
        let of_engine = self.engine_name(callee)?;
        match of_engine {
            Some("change_scene") => return self.change_scene(callee, c, s),
            Some("spawn") => return self.spawn(callee, c, s),
            Some("tween") => return self.tween(callee, c, s),
            Some(name) if let Some(function) = self.engine().function(name) => {
                return self.host_call(callee, c, function, s);
            }
            _ => {}
        }
        if let Some(Op::Effect(name)) = self.builder.op(callee)
            && let Some(&(name, count)) = crate::library::MATH.iter().find(|(known, _)| known == name)
        {
            return self.call_math(callee, name, count, c, s);
        }
        let (op, result, params) = match self.builder.ty(callee)? {
            Type::Func(target) => {
                if self.cx.class_cells.contains_key(&target) {
                    return self.call_class(target, callee, c, s);
                }
                if !self.cx.known.contains(&target) {
                    self.cx.compile(target)?;
                    self.at(s);
                }
                let f = &self.cx.module.functions[target];
                if c.len() + usize::from(object.is_some()) > f.params.len() {
                    return Err("wrong argument count");
                }
                if self.cx.thread_functions.contains(&target) {
                    let types = f.params.clone();
                    let names = self.parameter_names(target);
                    let places = self.places(c, Some(&names))?;
                    let mut values = vec![None; types.len()];
                    for (&arg, &place) in c.iter().zip(&places) {
                        let ty = types[place];
                        let a = &self.file.ast.nodes[arg];
                        if a.children.len() != 1 {
                            return Err("named or positioned argument");
                        }
                        values[place] = Some(self.expr(a.children[0], Some(ty))?);
                    }
                    let args: Args = values.into_iter().flatten().chain(object).collect();
                    let target = self.with_defaults(target, places, s)?;
                    return self.emit(Op::SpawnThread(target), &args, Type::Dynamic, s);
                }
                (Op::Call, f.result, f.params.clone())
            }
            Type::Dynamic => {
                if let Some((path, of)) = self.library_function(callee) {
                    return self.call_library(callee, &path, c, &of, s);
                }
                (Op::CallDyn, Type::Dynamic, vec![Type::Dynamic; c.len()])
            }
            _ => return Err("non-callable value"),
        };
        // A host function takes the numbers it can.
        let effect = matches!(self.builder.op(callee), Some(Op::Effect(_)));
        let late = op == Op::CallDyn && !effect;
        let member = late && method.is_none() && self.names_some(c) && matches!(self.builder.op(callee), Some(Op::Member(_)));
        let member = if member { self.member_called(c) } else { None };
        let of_class = member.and_then(|member| self.taken_by(member));
        let method = method.or(of_class.as_ref());
        let declared = match self.builder.ty(callee)? {
            Type::Func(target) => {
                let frame = &self.cx.res.frames[target.0 as usize];
                let nodes = classes::parameters(&self.cx.res.files[frame.file], frame.owner);
                nodes.into_iter().map(|node| (frame.file, node)).collect()
            }
            _ => vec![],
        };
        let names = match (self.builder.ty(callee)?, method) {
            _ if !self.names_some(c) => None,
            (Type::Func(target), _) => Some(self.parameter_names(target)),
            (_, Some(method)) => Some(method.parameters.iter().map(|taken| taken.name.clone()).collect::<Vec<_>>()),
            _ if let Some((file, function)) = member => {
                let file = &self.cx.res.files[file];
                let parameters = classes::parameters(file, function).into_iter();
                Some(parameters.map(|parameter| classes::parameter_name(file, parameter)).collect())
            }
            // The functions of the engine that need nobody in front of them.
            _ => match self.builder.op(callee) {
                Some(Op::Effect(name)) if name == "destroy" => Some(vec!["target".into()]),
                Some(Op::Effect(name)) if name == "quit" => Some(vec![]),
                Some(Op::Effect(name)) if name == "save" => Some(vec!["name".into(), "value".into()]),
                Some(Op::Effect(name)) if name == "load" => Some(vec!["name".into()]),
                _ => None,
            },
        };
        if method.is_some_and(|method| c.len() > method.parameters.len()) {
            return Err("wrong argument count");
        }
        let places = self.places(c, names.as_deref())?;
        // An interface has no values for what is left out.
        if method.is_none()
            && member.is_some()
            && names.as_ref().is_some_and(|names| places.len() < names.len())
        {
            return Err("wrong argument count");
        }
        // They are worked out in the order they are written, and handed on in that of the parameters.
        let mut values = vec![None; places.iter().map(|at| at + 1).max().unwrap_or(0)];
        for (&arg, &i) in c.iter().zip(&places) {
            let ty = params.get(i).copied().unwrap_or(Type::Dynamic);
            let a = &self.file.ast.nodes[arg];
            if a.children.len() != 1 {
                return Err("named or positioned argument");
            }
            let float = method.and_then(|method| method.parameters.get(i)?.float);
            let float = float.filter(|_| op == Op::CallDyn && self.number_literal(a.children[0]));
            values[i] = Some(match float {
                // A number takes the type of the parameter, as in a call of a function.
                Some(float) => {
                    let value = self.expr(a.children[0], Some(float))?;
                    self.coerce(value, ty, a.span)?
                }
                None if late => self.handed(a.children[0])?,
                None => match declared.get(i) {
                    Some(&node) => self.lent(a.children[0], Some(ty), node)?,
                    None => self.expr(a.children[0], Some(ty))?,
                },
            });
        }
        if of_engine == Some("save")
            && let Some(value) = values.get(1).copied().flatten()
        {
            self.check_saved(value, s)?;
        }
        let written = self.builder.ty(callee)?;
        let (callee, op) = match (written, method) {
            (Type::Func(target), _) => {
                let short = self.with_defaults(target, places, s)?;
                (self.beside(callee, target, short, s)?, op)
            }
            (_, Some(method)) => match self.asked(callee, method, places, &mut values, s)? {
                Some(short) => (short, Op::Call),
                None => (callee, op),
            },
            _ => (callee, op),
        };
        let mut args = Args::new();
        args.push(callee);
        args.extend(values.into_iter().flatten().chain(object));
        let given = self.emit(op, &args, result, s)?;
        if let Type::Func(target) = written
            && result == Type::Dynamic
        {
            let frame = &self.cx.res.frames[target.0 as usize];
            self.declared_present(given, frame.file, frame.owner);
        }
        // One that replaces the method gives back the same, but may leave out what that is.
        let known = self.builder.ty(given)? != Type::Dynamic;
        match method.and_then(|method| method.gives).filter(|_| !known) {
            Some(ty @ (Type::F32 | Type::F64)) => self.emit(Op::CastNum, &[given], ty, s),
            Some(ty) => self.coerce(given, ty, s),
            None => Ok(given),
        }
    }
    pub(super) fn parameter_names(&self, target: FnId) -> Vec<String> {
        let frame = &self.cx.res.frames[target.0 as usize];
        let file = &self.cx.res.files[frame.file];
        let parameters = classes::parameters(file, frame.owner).into_iter();
        parameters.map(|parameter| classes::parameter_name(file, parameter)).collect()
    }
    // A group is a hard boundary. All optional tests in a contiguous
    // chain jump to one join, skipping subsequent calls and index operands.
    fn chain(&mut self, mut id: NodeId) -> Result<Value> {
        let ast = &self.file.ast;
        let span = ast.nodes[id].span;
        let mut chain = vec![];
        while matches!(ast.nodes[id].kind, N::Member | N::Index | N::Slice | N::Call) && !self.held.contains_key(&id) {
            if (ast.nodes[id].kind == N::Call
                && self.variant_member(ast.nodes[id].children[0]).is_some())
                || self.variant_member(id).is_some()
            {
                break;
            }

            if self.cx.refs.contains_key(&(self.index, id))
                || self.cx.builtins.contains_key(&(self.index, id))
            {
                break;
            }
            if ast.nodes[id].kind == N::Member
                && (ast.nodes[ast.nodes[id].children[0]]
                    .span
                    .text(self.file.source)
                    == Some("this")
                    || self.is_base(ast.nodes[id].children[0]))
            {
                break;
            }
            chain.push(id);
            id = ast.nodes[id].children[0];
        }
        let mut join: Option<(Block, Value)> = None;
        let mut method = self.own_method(id);
        let mut chain = chain.into_iter().rev().peekable();
        let mut v = if let Some(&held) = self.held.get(&id) {
            held
        } else if ast.nodes.get(*chain.peek().unwrap_or(&id)).is_some_and(|n| {
            n.kind == N::Call && n.operator.and_then(|s| s.text(self.file.source)) == Some("par")
        }) {
            let call = &ast.nodes[chain.next().unwrap()];
            if call.children.len() != 3 {
                return Err("par map requires (list, func)");
            }
            let list_arg = &ast.nodes[call.children[1]];
            let fn_arg = &ast.nodes[call.children[2]];
            let list_val = self.expr(*list_arg.children.last().ok_or("missing list")?, Some(Type::Dynamic))?;
            let fn_val = self.expr(*fn_arg.children.last().ok_or("missing callback")?, Some(Type::Dynamic))?;
            let loop_id = self.cx.par_loop_id;
            self.cx.par_loop_id = self.cx.par_loop_id.wrapping_add(1);
            self.emit(Op::ParMap(loop_id), &[list_val, fn_val], Type::Dynamic, call.span)?
        } else if ast.nodes.get(*chain.peek().unwrap_or(&id)).is_some_and(|n| {
            n.kind == N::Call
                && ast.nodes[n.children[0]].span.text(self.file.source) == Some("Buffer")
                && n.children.get(1).is_some_and(|&c| ast.nodes[c].kind == N::Type)
        }) {
            let call = &ast.nodes[chain.next().unwrap()];
            let ty_node = &ast.nodes[call.children[1]];
            let elem_name = ty_node.span.text(self.file.source).unwrap_or("u8").trim();
            let elem = BufferElem::parse(elem_name).ok_or("unsupported Buffer element type")?;
            let arg_id = *call.children.get(2).ok_or("Buffer<T>(len) requires a length")?;
            let arg = &ast.nodes[arg_id];
            let len_val = self.expr(*arg.children.last().ok_or("missing buffer length")?, Some(Type::Int))?;
            self.emit(
                Op::BufferNew(elem),
                &[len_val],
                Type::Buffer(elem.to_element()),
                call.span,
            )?
        } else if self.cx.builtins.get(&(self.index, id)) == Some(&"freeze") {
            let call = &ast.nodes[*chain.peek().ok_or("expected freeze call")?];
            let [_, argument] = call.children.as_slice() else {
                return Err("freeze requires one argument");
            };
            let arg = &ast.nodes[*argument];
            chain.next();
            let val = self.expr(*arg.children.last().ok_or("missing freeze arg")?, Some(Type::Dynamic))?;
            self.emit(Op::Freeze, &[val], Type::Dynamic, call.span)?
        } else if self.cx.builtins.get(&(self.index, id)) == Some(&"all") {
            let call = &ast.nodes[*chain.peek().ok_or("expected all call")?];
            chain.next();
            let mut args = Args::new();
            for &a in &call.children[1..] {
                let arg = &ast.nodes[a];
                args.push(self.task(*arg.children.last().ok_or("missing task arg")?, "all")?);
            }
            self.emit(Op::TaskAll, &args, Type::Dynamic, call.span)?
        } else if self.cx.builtins.get(&(self.index, id)) == Some(&"race") {
            let call = &ast.nodes[*chain.peek().ok_or("expected race call")?];
            chain.next();
            let mut args = Args::new();
            for &a in &call.children[1..] {
                let arg = &ast.nodes[a];
                args.push(self.task(*arg.children.last().ok_or("missing task arg")?, "race")?);
            }
            self.emit(Op::TaskRace, &args, Type::Dynamic, call.span)?
        } else if self.cx.builtins.get(&(self.index, id)) == Some(&"wait") {
            let call = &ast.nodes[*chain.peek().ok_or("expected wait call")?];
            let [_, argument] = call.children.as_slice() else {
                return Err("wait requires one frame count or duration");
            };
            let arg = &ast.nodes[*argument];
            if call.kind != N::Call || arg.name.is_some() || arg.children.len() != 1 {
                return Err("wait requires one positional argument");
            }
            chain.next();
            let delay = self.expr(arg.children[0], None)?;
            if !matches!(
                self.builder.ty(delay)?,
                Type::Dynamic | Type::Int | Type::Measure(Unit::Frames | Unit::Ms | Unit::Seconds)
            ) {
                return Err("wait requires a frame count or duration");
            }
            let delay = self.coerce(delay, Type::Dynamic, call.span)?;
            self.emit(Op::Wait, &[delay], Type::Dynamic, call.span)?
        } else if ast.nodes[id].span.text(self.file.source) == Some("ivec2")
            && self.target(id).is_err()
        {
            // `ivec2` is a pair of whole numbers, read as `.x` and `.y`. It is
            // built in, so `thread func` workers can make one.
            let call = &ast.nodes[*chain.peek().ok_or("expected ivec2 call")?];
            if call.kind != N::Call || call.children.len() != 3 {
                return Err("ivec2 requires two lanes");
            }
            chain.next();
            let mut lanes = Args::new();
            for &a in &call.children[1..] {
                let arg = &ast.nodes[a];
                if arg.name.is_some() || arg.children.len() != 1 {
                    return Err("expected a numeric lane");
                }
                let lane = self.contextual(arg.children[0], Some(Type::Int))?;
                let ty = self.builder.ty(lane)?;
                let lane = if ty == Type::Int {
                    lane
                } else if ty.number() || ty == Type::Dynamic {
                    self.emit(Op::CastNum, &[lane], Type::Int, arg.span)?
                } else {
                    return self.not_a(Type::Int, ty, arg.span);
                };
                lanes.push(lane);
            }
            self.emit(Op::Tuple, &lanes, Type::Tuple, call.span)?
        } else if matches!(
            ast.nodes[id].span.text(self.file.source),
            Some("vec2" | "vec3" | "vec4")
        ) && self.target(id).is_err()
        {
            let ctor = ast.nodes[id].span.text(self.file.source).unwrap();
            let call = &ast.nodes[*chain.peek().ok_or("expected vector call")?];
            let arity = call.children.len().saturating_sub(1);
            let (lanes, wrong) = match ctor {
                "vec2" => (2, "vec2 takes two numbers"),
                "vec3" => (3, "vec3 takes three numbers"),
                _ => (4, "vec4 takes four numbers"),
            };
            if call.kind != N::Call || arity != lanes {
                return Err(wrong);
            }
            chain.next();
            let mut lanes = Args::new();
            for &a in &call.children[1..] {
                let arg = &ast.nodes[a];
                if arg.name.is_some() || arg.children.len() != 1 {
                    return Err("expected a numeric lane");
                }
                let lane = self.contextual(arg.children[0], Some(Type::F32))?;
                let ty = self.builder.ty(lane)?;
                let lane = if ty == Type::F32 {
                    lane
                } else if ty.number() || ty == Type::Dynamic {
                    self.emit(Op::CastNum, &[lane], Type::F32, arg.span)?
                } else {
                    return self.not_a(Type::F32, ty, arg.span);
                };
                lanes.push(lane);
            }
            let (op, ty) = match lanes.len() {
                2 => (Op::Vec2, Type::Vec2),
                3 => (Op::Vec3, Type::Vec3),
                _ => (Op::Vec4, Type::Vec4),
            };
            self.emit(op, &lanes, ty, call.span)?
        } else if let Some(name) = self.spatial_name(id) {
            self.spatial(name, id, &mut chain)?
        } else if ast.nodes[id].span.text(self.file.source) == Some("layer")
            && self.target(id).is_err()
        {
            let call = &ast.nodes[*chain.peek().ok_or("expected a layer call")?];
            if call.kind != N::Call || call.children.len() < 3 {
                return Err("layer requires at least two records");
            }
            chain.next();
            let mut args = Args::new();
            for &a in &call.children[1..] {
                let arg = &ast.nodes[a];
                if arg.name.is_some() || arg.children.len() != 1 {
                    return Err("expected a record argument");
                }
                args.push(self.expr(arg.children[0], None)?);
            }
            let Type::Record(shape) = self.builder.ty(args[0])? else {
                // Anonymous `new { ... }` layer: return the final layer value directly.
                return Ok(*args.last().unwrap_or(&args[0]));
            };
            for &arg in &args[1..] {
                if self.builder.ty(arg)? != Type::Record(shape) {
                    return Err("layer requires compatible records");
                }
            }
            let input = self.emit(Op::Layer(shape), &args, Type::Dynamic, call.span)?;
            self.materialize(input, shape, call.span)?
        } else if ast.nodes[id].span.text(self.file.source) == Some("plural")
            && self.target(id).is_err()
        {
            let call = &ast.nodes[*chain.peek().ok_or("expected a plural call")?];
            if call.kind != N::Call || call.children.len() < 2 {
                return Err("plural requires a count and at least one form");
            }
            chain.next();
            let count_arg = &ast.nodes[call.children[1]];
            let count_expr = *count_arg.children.last().ok_or("missing plural count")?;
            let count = self.expr(count_expr, Some(Type::Dynamic))?;
            let mut one_val: Option<Value> = None;
            let mut other_val: Option<Value> = None;
            let mut last_val: Option<Value> = None;
            for &a in &call.children[2..] {
                let arg = &ast.nodes[a];
                let Some(&val_node) = arg.children.last() else {
                    continue;
                };
                let form_name = arg.name.and_then(|s| s.text(self.file.source)).or_else(|| {
                    (arg.children.len() >= 2)
                        .then(|| arg.children.first())
                        .flatten()
                        .and_then(|&nid| ast.nodes[nid].span.text(self.file.source))
                });
                let val = self.expr(val_node, Some(Type::Dynamic))?;
                match form_name {
                    Some("one") => one_val = Some(val),
                    Some("other") => other_val = Some(val),
                    _ => {}
                }
                last_val = Some(val);
            }
            let selected = if let (Some(one), Some(other)) = (one_val, other_val) {
                let one_lit = self.emit(Op::Int(1), &[], Type::Int, call.span)?;
                let one_dyn = self.coerce(one_lit, Type::Dynamic, call.span)?;
                let is_one = self.binary("==", count, one_dyn, call.span)?;
                let then_b = self.builder.block();
                let else_b = self.builder.block();
                let done_b = self.builder.block();
                let res = self.builder.param(done_b, Type::Dynamic)?;
                self.branch(is_one, then_b, else_b, call.span)?;
                self.enter(then_b)?;
                self.jump(done_b, &[one], call.span)?;
                self.enter(else_b)?;
                self.jump(done_b, &[other], call.span)?;
                self.enter(done_b)?;
                res
            } else {
                other_val.or(one_val).or(last_val).unwrap_or(count)
            };
            selected
        } else if let Some(target) = self.own_struct_function(id)
            && let Some(&next) = chain.peek()
            && ast.nodes[next].kind == N::Call
        {
            chain.next();
            let object = self.this_value(ast.nodes[id].span)?;
            self.call_struct(target, object, &ast.nodes[next].children[1..], ast.nodes[next].span)?
        } else {
            self.expr(id, None)?
        };
        while let Some(step) = chain.next() {
            let n = &ast.nodes[step];
            if n.kind == N::Slice {
                v = self.slice(v, &n.children, n.span)?;
                continue;
            }
            self.at(n.span);
            let takes = std::mem::take(&mut method);
            if n.kind == N::Call {
                v = match self.host_arguments(n) {
                    None => match self.call(v, &n.children[1..], takes.as_ref(), None, n.span) {
                        Err("non-callable value") => return self.no_function(n),
                        called => called?,
                    },
                    Some(method) => self.host_call(v, &n.children[1..], method, n.span)?,
                };
                if join.is_none() {
                    v = self.host_value(step, v)?;
                }
                continue;
            }
            if let Type::List(el) = self.builder.ty(v)?
                && self.typed()
            {
                let next = chain.peek().map(|&next| &ast.nodes[next]);
                if let Some((value, called)) = self.list_step(v, el, n, next)? {
                    v = value;
                    if called {
                        chain.next();
                    }
                    continue;
                }
            }
            if matches!(self.builder.ty(v)?, Type::List(_))
                && n.kind == N::Member
                && let Some(method @ ("push" | "map" | "filter" | "find" | "any" | "all" | "sort_by" | "min_by" | "max_by")) =
                    n.name.and_then(|s| s.text(self.file.source))
                && n.operator.and_then(|s| s.text(self.file.source)) == Some(".")
                && let Some(&next) = chain.peek()
                && ast.nodes[next].kind == N::Call
            {
                let call = &ast.nodes[next];
                if call.children.len() != 2 {
                    self.at(call.span);
                    return Err("wrong argument count");
                }
                let arg = &ast.nodes[call.children[1]];
                if arg.name.is_some() || arg.children.len() != 1 {
                    return Err("list operation expects one positional argument");
                }
                let Type::List(el) = self.builder.ty(v)? else {
                    return Err("expected list");
                };
                if method != "push" {
                    v = self.transform(v, Some(el), arg.children[0], method, call.span)?;
                    chain.next();
                    continue;
                }
                let target = self.coerce(v, Type::Dynamic, n.span)?;
                let item = self.collection_item(arg.children[0], el.ty())?;
                v = self.emit(Op::Push, &[target, item], Type::Unit, call.span)?;
                chain.next();
                continue;
            }
            let receiver = self.builder.ty(v)?;
            if n.kind == N::Member
                && n.name.and_then(|s| s.text(self.file.source)) == Some("length")
                && let Some(&next) = chain.peek()
                && ast.nodes[next].kind == N::Call
                && ast.nodes[next].children.len() == 1
                && (matches!(receiver, Type::List(_) | Type::Map(_) | Type::Str | Type::Buffer(_))
                    || receiver == Type::Dynamic && !self.cx.named_function("length"))
            {
                let shown = n.span.text(self.file.source).unwrap_or("length");
                return self.refuse(ast.nodes[next].span, format!("`length` is a number and no function. Write `{shown}`."));
            }
            if let Some((value, called)) = self.own_member(v, n, chain.peek().map(|&next| &ast.nodes[next]))? {
                v = value;
                if called {
                    chain.next();
                }
                continue;
            }
            // A list whose type is not written down. An object of a class of
            // this program may have a function of that name.
            if self.builder.ty(v)? == Type::Dynamic
                && n.kind == N::Member
                && let Some(method @ ("map" | "filter" | "find" | "any" | "all" | "sort_by" | "min_by" | "max_by")) =
                    n.name.and_then(|s| s.text(self.file.source))
                && n.operator.and_then(|s| s.text(self.file.source)) == Some(".")
                && let Some(&next) = chain.peek()
                && let &[_, argument] = ast.nodes[next].children.as_slice()
                && ast.nodes[next].kind == N::Call
                && ast.nodes[argument].name.is_none()
                && let &[given] = ast.nodes[argument].children.as_slice()
                && (ast.nodes[given].kind == N::Lambda || self.names_item(given) || self.names_function(given))
                && !self.cx.named_function(method)
            {
                v = self.transform(v, None, given, method, ast.nodes[next].span)?;
                chain.next();
                continue;
            }
            let recv_ty = self.builder.ty(v)?;
            if let Some(lanes) = recv_ty.vec_lanes()
                && n.kind == N::Member
                && n.operator.and_then(|s| s.text(self.file.source)) == Some(".")
                && let Some(name) = n.name.and_then(|s| s.text(self.file.source))
            {
                let lane = match name {
                    "x" | "r" => Some(0),
                    "y" | "g" => Some(1),
                    "z" | "b" if lanes >= 3 => Some(2),
                    "w" | "a" if lanes >= 4 => Some(3),
                    _ => None,
                };
                if let Some(idx) = lane {
                    v = self.emit(Op::VecLane(idx), &[v], Type::F32, n.span)?;
                    continue;
                }
            }
            if recv_ty.spatial()
                && n.kind == N::Member
                && n.operator.and_then(|s| s.text(self.file.source)) == Some(".")
                && let Some(name) = n.name.and_then(|s| s.text(self.file.source))
            {
                v = self.spatial_member(v, name, n.span)?;
                continue;
            }
            if let Type::Buffer(el) = recv_ty {
                if n.kind == N::Member
                    && n.operator.and_then(|s| s.text(self.file.source)) == Some(".")
                    && matches!(
                        n.name.and_then(|s| s.text(self.file.source)),
                        Some("length")
                    )
                {
                    v = self.emit(Op::BufLen, &[v], Type::Int, n.span)?;
                    continue;
                }
                if n.kind == N::Index
                    && ast.nodes[n.children[1]].kind != N::FromEnd
                    && let Some(elem) = el.to_buffer_elem()
                {
                    let index = self.expr(n.children[1], Some(Type::Int))?;
                    v = self.emit(
                        Op::BufLoad {
                            elem,
                            unchecked: false,
                        },
                        &[v, index],
                        elem.value_ty(),
                        n.span,
                    )?;
                    continue;
                }
            }
            if let Type::Class(cid) = recv_ty
                && n.kind == N::Member
                && let Some(dot @ ("." | "?.")) = n.operator.and_then(|s| s.text(self.file.source))
                && let Some(name) = n.name.and_then(|s| s.text(self.file.source))
                && let Some((slot_idx, field_ty)) = self.cx.class_field_slot(cid, name)
            {
                if dot == "?." {
                    let given = self.coerce(v, Type::Dynamic, n.span)?;
                    self.skip_null(given, &mut join, n.span)?;
                }
                v = self.emit(
                    Op::LoadSlot {
                        class_id: cid,
                        slot: slot_idx,
                    },
                    &[v],
                    field_ty,
                    n.span,
                )?;
                self.field_present(v, cid, name);
                continue;
            }
            if let Type::Class(class) = recv_ty
                && n.kind == N::Member
                && let Some(name) = n.name.and_then(|s| s.text(self.file.source))
                && self.cx.computed.contains_key(name)
                && self.method_takes(class, name).is_some_and(|takes| self.cx.is_computed(takes.target))
            {
                if n.operator.and_then(|s| s.text(self.file.source)) == Some("?.") {
                    let given = self.coerce(v, Type::Dynamic, n.span)?;
                    self.skip_null(given, &mut join, n.span)?;
                }
                v = self.computed_of_class(v, class, name, n.span)?.ok_or("missing member")?;
                continue;
            }
            if let Type::Record(record) = recv_ty
                && n.kind == N::Member
                && let Some(name) = n.name.and_then(|s| s.text(self.file.source))
                && let Some(target) = self.cx.struct_function(record, name)
            {
                if self.cx.is_computed(target) {
                    v = self.call_struct(target, v, &[], n.span)?;
                    continue;
                }
                v = match chain.next_if(|&next| ast.nodes[next].kind == N::Call) {
                    Some(next) => self.call_struct(target, v, &ast.nodes[next].children[1..], ast.nodes[next].span)?,
                    None => self.bound(target, v, n.span)?,
                };
                continue;
            }
            if recv_ty == Type::Dynamic
                && n.kind == N::Member
                && let Some(name) = n.name.and_then(|s| s.text(self.file.source))
                && self.cx.computed.contains_key(name)
                && self.host_type(n.children[0]).is_none()
            {
                if n.operator.and_then(|s| s.text(self.file.source)) == Some("?.") {
                    self.skip_null(v, &mut join, n.span)?;
                }
                let structs = self.may_be_struct(v, n);
                v = self.computed_of_any(v, name, &structs, n.span)?;
                continue;
            }
            if recv_ty == Type::Dynamic
                && n.kind == N::Member
                && let Some(name) = n.name.and_then(|s| s.text(self.file.source))
                && let of = self.may_be_struct(v, n)
                && !of.is_empty()
            {
                if n.operator.and_then(|s| s.text(self.file.source)) == Some("?.") {
                    self.skip_null(v, &mut join, n.span)?;
                }
                v = match chain.next_if(|&next| ast.nodes[next].kind == N::Call) {
                    Some(next) => {
                        self.call_of_any(v, name, &of, &ast.nodes[next].children[1..], ast.nodes[next].span)?
                    }
                    None => self.member_of_any(v, name, &of, n.span)?,
                };
                continue;
            }
            if n.kind == N::Member {
                self.engine_member(n, false)?;
                self.known_member(recv_ty, n)?;
                if let (Type::Class(class), Some(name)) = (recv_ty, n.name.and_then(|s| s.text(self.file.source))) {
                    method = self.method_takes(class, name);
                }
            }
            if matches!(
                recv_ty,
                Type::Str
                    | Type::List(_)
                    | Type::Map(_)
                    | Type::Record(_)
                    | Type::Tuple
                    | Type::Product(_)
                    | Type::Vec2
                    | Type::Vec3
                    | Type::Vec4
                    | Type::Quat
                    | Type::Mat4
                    | Type::Class(_)
                    | Type::Enum(_)
                    | Type::Buffer(_)
                    | Type::Task
                    | Type::Frozen
            ) {
                v = self.coerce(v, Type::Dynamic, n.span)?;
            }
            if self.builder.ty(v)? != Type::Dynamic {
                return Err("member and index access require dynamic receiver");
            }
            if n.kind == N::Index {
                let bound = &ast.nodes[n.children[1]];
                if bound.kind == N::FromEnd && !self.held.contains_key(&n.children[1]) {
                    let index = self.expr(bound.children[0], Some(Type::Int))?;
                    v = self.emit(Op::IndexFromEnd, &[v, index], Type::Dynamic, n.span)?;
                    continue;
                }
                let index = self.expr(n.children[1], Some(Type::Dynamic))?;
                // No list has a place and no map a key like that.
                if let Some((Op::Box, of)) = self.builder.made(index)
                    && let of @ (Type::F32 | Type::F64) = self.builder.ty(of[0])?
                {
                    return self.not_a(Type::Int, of, ast.nodes[n.children[1]].span);
                }
                v = self.emit(Op::Index, &[v, index], Type::Dynamic, n.span)?;
                if let Type::Map(el) | Type::List(el) = recv_ty
                    && el != Element::Any
                {
                    self.present.insert(v, el.ty());
                }
                continue;
            }
            if n.operator.and_then(|s| s.text(self.file.source)) == Some("?.") {
                self.skip_null(v, &mut join, n.span)?;
            }
            let name = n
                .name
                .and_then(|s| s.text(self.file.source))
                .ok_or("missing member")?;
            v = self.emit(Op::Member(name.into()), &[v], Type::Dynamic, n.span)?;
            if let Some(ty) = self.struct_field(recv_ty, name) {
                v = self.emit(Op::Guard, &[v], ty, n.span)?;
                continue;
            }
            if join.is_none() {
                v = self.host_value(step, v)?;
            }
            let root = n.children[0];
            if join.is_none()
                && ast.nodes[root].kind == N::Name
                && self.target(root).is_err()
                && let Some(root) = ast.nodes[root].span.text(self.file.source)
                && crate::gameplay::WORLD_BINDINGS.contains(&root)
                && let Some(ty) = self
                    .cx
                    .world
                    .and_then(|schema| schema.bindings.get(root)?.get(name))
                    .and_then(|name| {
                        Element::parse(name)
                            .map(Element::ty)
                            .or_else(|| Unit::parse(name).map(Type::Measure))
                            .or_else(|| self.cx.shapes.nominal(self.index, name))
                    })
            {
                v = self.coerce(v, ty, n.span)?;
            }
        }
        if let Some((done, param)) = join {
            let ty = self.if_present(v)?;
            self.present.extend(ty.map(|ty| (param, ty)));
            let end = self.coerce(v, Type::Dynamic, span)?;
            self.jump(done, &[end], span)?;
            self.enter(done)?;
            v = param;
        }
        Ok(v)
    }
    /// The type of what a field of a struct holds, if its declaration says so.
    /// It was checked when the struct was made, and a struct doesn't change.
    pub(super) fn struct_field(&self, receiver: Type, name: &str) -> Option<Type> {
        let Type::Record(id) = receiver else {
            return None;
        };
        let shape = &self.cx.shapes.shapes[id as usize];
        let field = shape.field(name)?;
        let ty = self
            .cx
            .shapes
            .nominal(shape.site.file, &field.ty)
            .or_else(|| Element::parse(&field.ty).map(Element::ty))?;
        let plain = ty.number() || ty.is_vec() || ty.spatial();
        (plain || matches!(ty, Type::Bool | Type::Str | Type::Record(_))).then_some(ty)
    }
    /// Go on with a chain only if what it has got to is there. All the tests
    /// of a chain leave it for the same block.
    fn skip_null(&mut self, v: Value, join: &mut Option<(Block, Value)>, span: Span) -> Result<()> {
        let (done, _) = match *join {
            Some(pair) => pair,
            None => {
                let block = self.builder.block();
                *join.insert((block, self.builder.param(block, Type::Dynamic)?))
            }
        };
        let next = self.builder.block();
        let test = self.emit(Op::IsNull, &[v], Type::Bool, span)?;
        let edges = [Edge::new(done, &[v]), Edge::new(next, &[])];
        self.end(Term::Branch(test, edges), span)?;
        self.enter(next)
    }
    pub(super) fn expr(&mut self, id: NodeId, expected: Option<Type>) -> Result<Value> {
        let value = self.contextual(id, expected)?;
        if let Some(t) = expected {
            self.coerce(value, t, self.file.ast.nodes[id].span)
        } else {
            Ok(value)
        }
    }
    /// The task that `word` needs. A function that waits gives no task, its caller waits with it.
    fn task(&mut self, id: NodeId, word: &str) -> Result<Value> {
        let value = self.contextual(id, Some(Type::Dynamic))?;
        self.is_task(value, id, word)?;
        self.coerce(value, Type::Dynamic, self.file.ast.nodes[id].span)
    }
    /// The operand of `await`. A frame count or duration is waited for, as if
    /// it was written `wait(…)`. What a call or a host value gives back is that
    /// expression's result, which `await` passes on, also when it is a duration.
    fn awaitable(&mut self, id: NodeId, limited: bool) -> Result<Value> {
        let ast = &self.file.ast;
        let span = ast.nodes[id].span;
        let value = self.contextual(id, Some(Type::Dynamic))?;
        if limited {
            self.is_task(value, id, "within")?;
        }
        let ty = self.builder.ty(value)?;
        // A function that waits has done so in the call, and one that gives nothing is waited for like any other.
        if ty == Type::Unit {
            let nothing = self.emit(Op::Null, &[], Type::Null, span)?;
            return self.coerce(nothing, Type::Dynamic, span);
        }
        let value = self.coerce(value, Type::Dynamic, span)?;
        let mut inner = id;
        while ast.nodes[inner].kind == N::Group {
            inner = ast.nodes[inner].children[0];
        }
        if ast.nodes[inner].kind == N::Call
            || self.cx.builtins.contains_key(&(self.index, inner))
        {
            return Ok(value);
        }
        let op = match ty {
            Type::Measure(Unit::Frames | Unit::Ms | Unit::Seconds) => Op::Wait,
            Type::Dynamic => Op::Awaitable,
            // Nothing would wait, and a loop around it would never end.
            _ if ty.number() => {
                let text = span.text(self.file.source).unwrap_or("time");
                if self.file.source[span.end..].trim_start().starts_with('*') {
                    return self.refuse(span, IN_BRACKETS.into());
                }
                let new = match ast.nodes[inner].kind {
                    N::Literal => format!("{text}s"),
                    _ => format!("({text} * 1s)"),
                };
                return self.refuse(span, format!("A time has its unit. Write `await {new}`."));
            }
            _ => return Ok(value),
        };
        self.emit(op, &[value], Type::Dynamic, span)
    }
    // Put and Push guard the live handle's element contract before mutation,
    // including through aliases. Keep dynamic inputs boxed for that check.
    // A shape boundary must still construct the record before the write.
    pub(super) fn collection_item(&mut self, id: NodeId, expected: Type) -> Result<Value> {
        let s = self.file.ast.nodes[id].span;
        if expected == Type::Dynamic && self.number(id).is_some() {
            return self.handed(id);
        }
        let value = self.contextual(id, Some(expected))?;
        if self.builder.ty(value)? == Type::Dynamic && !matches!(expected, Type::Record(_)) {
            return Ok(value);
        }
        let item = self.coerce(value, expected, s)?;
        self.coerce(item, Type::Dynamic, s)
    }
    pub(super) fn contextual(&mut self, id: NodeId, expected: Option<Type>) -> Result<Value> {
        let ast = &self.file.ast;
        let n = &ast.nodes[id];
        if let Some(&held) = self.held.get(&id) {
            return Ok(held);
        }
        let c = &n.children;
        let s = n.span;
        self.at(s);
        let op = n
            .operator
            .and_then(|s| s.text(self.file.source))
            .unwrap_or("");
        let value = match n.kind {
            N::With => {
                let mut original = self.expr(c[0], None)?;
                // One that may be null has no type of its own, but which struct it is stands there.
                if self.builder.ty(original)? == Type::Dynamic
                    && let Some(shape) = self.struct_or_null(c[0])
                {
                    original = self.coerce(original, shape, ast.nodes[c[0]].span)?;
                }
                let shape = match self.builder.ty(original)? {
                    Type::Record(shape) => shape,
                    Type::Dynamic => {
                        let text = ast.nodes[c[0]].span.text(self.file.source).unwrap_or_default();
                        let message = format!("Before `with` it has to be known which struct this is, as in `({text} as Item) with {{ … }}`.");
                        return self.refuse(ast.nodes[c[0]].span, message);
                    }
                    _ => return Err("with requires a record"),
                };
                self.overlay(shape, Some(original), c[1], s)?
            }
            N::Construction | N::Object | N::Row
                if self.cx.shapes.constructions.contains_key(&(self.index, id)) =>
            {
                self.record(id)?
            }
            N::Member if ast.nodes[c[0]].span.text(self.file.source) == Some("this") => {
                let name = n
                    .name
                    .and_then(|s| s.text(self.file.source))
                    .ok_or("missing receiver key")?;
                if self.receivers.is_empty()
                    && let Some(record) = self.this_struct()
                {
                    self.known_member(Type::Record(record), n)?;
                }
                if let Some(value) = self.own_computed(name, s)? {
                    value
                } else if let Some(value) = self.own_struct_member(name, s)? {
                    value
                } else {
                    let receiver = self.this_value(s)?;
                    if let Type::Class(cid) = self.builder.ty(receiver)?
                        && let Some((slot_idx, field_ty)) = self.cx.class_field_slot(cid, name)
                    {
                        let value = self.emit(
                            Op::LoadSlot {
                                class_id: cid,
                                slot: slot_idx,
                            },
                            &[receiver],
                            field_ty,
                            s,
                        )?;
                        self.field_present(value, cid, name);
                        value
                    } else {
                        self.engine_member(n, false)?;
                        self.known_member(self.builder.ty(receiver)?, n)?;
                        let receiver = self.coerce(receiver, Type::Dynamic, s)?;
                        self.emit(Op::Member(name.to_owned()), &[receiver], Type::Dynamic, s)?
                    }
                }
            }
            N::List | N::Table
                if self.typed()
                    && let Some(Type::List(el)) = expected
                    && (n.kind == N::List || matches!(el, Element::Record(_))) =>
            {
                let skip = usize::from(n.kind == N::Table);
                let items = c[skip..]
                    .iter()
                    .map(|&item| self.element(item, el))
                    .collect::<Result<Args>>()?;
                self.emit(Op::ListNew, &items, Type::List(el), s)?
            }
            N::Table if matches!(expected, Some(Type::List(Element::Record(_)))) => {
                let Some(Type::List(el)) = expected else {
                    unreachable!()
                };
                self.list(&c[1..], Some(el.ty()), s)?
            }
            N::Literal => self.literal(s, expected, false)?,
            N::Tuple if expected.is_some_and(Type::is_vec) => {
                let lanes = (c.iter())
                    .map(|&lane| self.expr(lane, Some(Type::F32)))
                    .collect::<Result<Args>>()?;
                self.vector(lanes, expected.unwrap_or(Type::Dynamic), s)?
            }
            N::Tuple => {
                let mut values = Args::new();
                let target = if let Some(Type::Product(p)) = expected {
                    let fields = &self.cx.module.products[p as usize];
                    if fields.len() != c.len() {
                        return Err("wrong tuple length");
                    }
                    Some(fields.clone())
                } else {
                    None
                };
                for (i, &item) in c.iter().enumerate() {
                    let wanted = target.as_ref().map(|fields| fields[i]);
                    let value = self.expr(item, wanted)?;
                    values.push(match wanted {
                        Some(ty) => self.coerce(value, ty, self.file.ast.nodes[item].span)?,
                        None => value,
                    });
                }
                let tuple = self.emit(
                    Op::Tuple,
                    &values,
                    expected
                        .filter(|t| matches!(t, Type::Product(_)))
                        .unwrap_or(Type::Tuple),
                    s,
                )?;
                self.tuples.insert(tuple, values);
                tuple
            }
            N::Group => self.expr(c[0], expected)?,
            N::Call if let Some(value) = self.lower_variant(c[0], &c[1..], s)? => value,
            N::Member if let Some(value) = self.lower_variant(id, &[], s)? => value,
            N::Member if self.cx.refs.contains_key(&(self.index, id)) => {
                self.read(self.target(id)?, s)?
            }
            N::Name if expected == Some(Type::Motion) => {
                let slot = self.target(id)?;
                let binding = self.cx.res.binding(slot);
                let file = &self.cx.res.files[binding.site.file];
                let declaration = &file.ast.nodes[binding.node];
                if declaration.kind == N::Const
                    && let Some(&value) = declaration.children.last()
                    && file.ast.nodes[value].kind == N::Literal
                {
                    let text =
                        crate::graph::decode(file.ast.nodes[value].span.text(file.source).unwrap())
                            .ok_or("motion requires constant text")?;
                    if self.cx.module.invalid_motion(&text).is_some() {
                        self.cx.site = Site {
                            file: binding.site.file,
                            span: file.ast.nodes[value].span,
                        };
                        return Err("invalid motion");
                    }
                    self.emit(Op::Motion(text), &[], Type::Motion, s)?
                } else {
                    self.read(slot, s)?
                }
            }
            // Beside a field of the script's own, `enemy.kind == angry`, it is a case of its enum.
            N::Name if self.cx.words.contains(&(self.index, id)) && !matches!(expected, Some(Type::Enum(_))) => {
                let word = s.text(self.file.source).ok_or("missing name")?;
                self.emit(Op::Str(word.into()), &[], Type::Str, s)?
            }
            N::Name if s.text(self.file.source) == Some("this") => self.this_value(s)?,
            N::Member if self.is_base(c[0]) => self.of_base(n, s)?,
            N::Name if self.is_base(id) => {
                return self.refuse(s, "`base` stands in front of a function, as in `base.name()`.".into());
            }
            N::Name
                if self.target(id).is_err()
                    && self.receiver_cell.is_some()
                    && matches!(
                        s.text(self.file.source),
                        Some(
                            "me" | "nodes"
                                | "scene"
                                | "world"
                                | "prefabs"
                                | "layers"
                                | "tags"
                                | "actions"
                                | "input"
                        )
                    ) =>
            {
                let receiver = self.this_value(s)?;
                let receiver = self.coerce(receiver, Type::Dynamic, s)?;
                let world = self.emit(
                    Op::Member("$hidl.world".into()),
                    &[receiver],
                    Type::Dynamic,
                    s,
                )?;
                self.emit(
                    Op::Member(s.text(self.file.source).unwrap().into()),
                    &[world],
                    Type::Dynamic,
                    s,
                )?
            }
            N::Name if s.text(self.file.source) == Some("core") && self.target(id).is_err() => {
                self.emit(Op::Core, &[], Type::Dynamic, s)?
            }
            N::Name
                if matches!(s.text(self.file.source), Some("math" | "typeof"))
                    && self.target(id).is_err() =>
            {
                let name = s.text(self.file.source).unwrap();
                let root = self.emit(Op::Core, &[], Type::Dynamic, s)?;
                let module = self.emit(
                    Op::Member(if name == "math" { "math" } else { "value" }.into()),
                    &[root],
                    Type::Dynamic,
                    s,
                )?;
                if name == "math" {
                    module
                } else {
                    self.emit(Op::Member(name.into()), &[module], Type::Dynamic, s)?
                }
            }
            // The other standard-library aliases: `std` is the `core` root, a
            // module name is `core.<module>`, `print` is `core.print`. A host
            // effect declared with the same name keeps its meaning.
            N::Name
                if s.text(self.file.source).is_some_and(|name| {
                    (matches!(name, "std" | "print" | "println" | "read_line")
                        || crate::STD_MODULES.contains(&name))
                        && !self.cx.res.effects.iter().any(|&effect| effect == name)
                }) && self.target(id).is_err() =>
            {
                let name = s.text(self.file.source).unwrap();
                let root = self.emit(Op::Core, &[], Type::Dynamic, s)?;
                if name == "std" {
                    root
                } else {
                    self.emit(Op::Member(name.into()), &[root], Type::Dynamic, s)?
                }
            }
            N::Name if s.text(self.file.source) == Some("it") && self.target(id).is_err() => {
                self.implicit.ok_or("missing implicit argument")?
            }
            N::Name if self.cx.builtins.get(&(self.index, id)) == Some(&"next_tick") => {
                let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
                let delay = self.coerce(one, Type::Dynamic, s)?;
                self.emit(Op::Wait, &[delay], Type::Dynamic, s)?
            }
            N::Name if self.is_pi(id) => match expected {
                Some(Type::F32) => self.emit(Op::F32(std::f32::consts::PI.to_bits()), &[], Type::F32, s)?,
                _ => self.emit(Op::F64(std::f64::consts::PI.to_bits()), &[], Type::F64, s)?,
            },
            N::Name if let Some(name) = self.spatial_name(id) => {
                return self.refuse(s, format!("'{name}' is built in and has to be called here."));
            }
            N::Name | N::Member if let Some(&name) = self.cx.builtins.get(&(self.index, id)) => {
                self.cx.register_host_function(name);
                self.emit(Op::Effect(name.into()), &[], Type::Dynamic, s)?
            }
            N::Reference if c.len() == 1 => self.expr(c[0], expected)?,
            // What a block gives at its end may be nothing.
            N::Tail if c.len() == 1 => {
                let value = self.contextual(c[0], expected)?;
                self.or_null(value, expected.unwrap_or(Type::Unit), s)?
            }
            N::Block => {
                let value = |&last: &NodeId| {
                    !matches!(
                        ast.nodes[last].kind,
                        N::Assignment
                            | N::Statement
                            | N::While
                            | N::For
                            | N::Let
                            | N::Var
                            | N::Const
                            | N::Return
                            | N::Break
                            | N::Continue
                    )
                };
                if !c.is_empty() && !c.last().is_some_and(value) {
                    self.statements(c, false)?;
                    if self.current.is_none() {
                        return Err(LEFT);
                    }
                    let null = self.emit(Op::Null, &[], Type::Null, s)?;
                    match expected {
                        Some(expected) => self.coerce(null, expected, s)?,
                        None => null,
                    }
                } else if let Some(&last) = c.last() {
                    if c.len() > 1 {
                        self.statements(&c[..c.len() - 1], false)?;
                    }
                    let v = self.expr(last, expected)?;
                    if let Some(exp) = expected {
                        let v = self.or_null(v, exp, s)?;
                        self.coerce(v, exp, s)?
                    } else {
                        v
                    }
                } else {
                    let n = self.emit(Op::Null, &[], Type::Null, s)?;
                    if let Some(exp) = expected {
                        self.coerce(n, exp, s)?
                    } else {
                        n
                    }
                }
            }
            N::Path => {
                let target = if let Ok(slot) = self.target(id) {
                    self.read(slot, s)?
                } else {
                    let text = s.text(self.file.source).unwrap_or("");
                    let mut parts = text.split('.');
                    let first = parts.next().unwrap_or("");
                    let mut found = None;
                    for (slot, _g) in &self.cx.globals {
                        if self.cx.res.binding(*slot).name == first {
                            found = Some(*slot);
                            break;
                        }
                    }
                    let mut val = if let Some(slot) = found {
                        self.read(slot, s)?
                    } else {
                        self.emit(Op::Str(first.to_owned()), &[], Type::Str, s)?
                    };
                    for part in parts {
                        let d = self.coerce(val, Type::Dynamic, s)?;
                        val = self.emit(Op::Member(part.to_owned()), &[d], Type::Dynamic, s)?;
                    }
                    val
                };
                if let Some(exp) = expected {
                    self.coerce(target, exp, s)?
                } else {
                    target
                }
            }
            N::If if c.len() >= 2 => {
                let cond = self.expr(c[0], Some(Type::Bool))?;
                let then_b = self.builder.block();
                let else_b = self.builder.block();
                if super::leaves(&self.file.ast, id) {
                    self.branch(cond, then_b, else_b, s)?;
                    self.enter(then_b)?;
                    self.statement(c[1])?;
                    self.enter(else_b)?;
                    self.statement(c[2])?;
                    return Err(LEFT);
                }
                let done = self.builder.block();
                let merge_ty = expected.unwrap_or(Type::Dynamic);
                let result = self.builder.param(done, merge_ty)?;
                self.branch(cond, then_b, else_b, s)?;
                self.enter(then_b)?;
                let tv = self.expr(c[1], Some(merge_ty));
                if let Some(tv) = self.arrived(tv)? {
                    let tv = self.or_null(tv, merge_ty, s)?;
                    let tv = self.coerce(tv, merge_ty, s)?;
                    self.jump(done, &[tv], s)?;
                }
                self.enter(else_b)?;
                let ev = if let Some(&else_node) = c.get(2) {
                    let v = self.expr(else_node, Some(merge_ty));
                    self.arrived(v)?
                } else {
                    Some(self.emit(Op::Null, &[], Type::Null, s)?)
                };
                if let Some(ev) = ev {
                    let ev = self.or_null(ev, merge_ty, s)?;
                    let ev = self.coerce(ev, merge_ty, s)?;
                    self.jump(done, &[ev], s)?;
                }
                self.enter(done)?;
                result
            }
            N::Name => {
                if let Ok(slot) = self.target(id) {
                    let value = self.read(slot, s)?;
                    self.narrowed(id, value)?
                } else {
                    let name = s.text(self.file.source).unwrap_or("").to_owned();
                    // Where an enum is expected, a bare name is one of its cases.
                    let case = match expected {
                        Some(Type::Enum(enum_id)) => self
                            .cx
                            .module
                            .enums
                            .get(enum_id as usize)
                            .and_then(|e| e.variants.iter().find(|v| v.name == name))
                            .filter(|v| v.payload_types.is_empty())
                            .map(|v| (enum_id, v.tag)),
                        _ => None,
                    };
                    if let Some((enum_id, tag)) = case {
                        let op = Op::MakeVariantTag { enum_id, tag };
                        self.emit(op, &[], Type::Enum(enum_id), s)?
                    } else if let Some(of) = self.enum_with_case(&name) {
                        return self.refuse(s, format!("Nothing says here that '{name}' is a {of}. Write `{of}.{name}`."));
                    } else {
                        self.emit(Op::Str(name), &[], Type::Str, s)?
                    }
                }
            }
            N::Lambda => self.closure(id, s)?,
            N::Interpolation => self.template(id)?,
            N::List => self.list(
                c,
                if let Some(Type::List(el)) = expected {
                    Some(el.ty())
                } else {
                    None
                },
                s,
            )?,
            N::Object => self.object(c[0], expected, s)?,
            N::Is => {
                let written = ast.nodes[c[1]].span.text(self.file.source).unwrap_or("").trim().to_owned();
                if written == "null" {
                    let at = ast.nodes[c[1]].span;
                    return self.refuse(at, "`is` asks for a class. Write `== null`.".into());
                }
                let target = annotation(
                    &mut self.cx.module,
                    self.cx.shapes,
                    &self.cx.items,
                    self.index,
                    self.file,
                    id,
                );
                let Ok(Some(Type::Class(wanted))) = target else {
                    let at = ast.nodes[c[1]].span;
                    let message = format!("`is` asks for a class, and {written} is none. For the cases of an enum or a union there is `match`.");
                    return self.refuse(at, message);
                };
                let value = self.expr(c[0], None)?;
                let from = self.builder.ty(value)?;
                match from {
                    Type::Dynamic => {}
                    Type::Class(own) if self.cx.module.is_a(own, wanted) || self.cx.module.is_a(wanted, own) => {}
                    _ => {
                        let from = self.spelled(from);
                        return self.refuse(s, format!("{from} is never a {written}, so there is nothing to ask."));
                    }
                }
                let value = self.coerce(value, Type::Dynamic, s)?;
                self.emit(Op::IsA(wanted), &[value], Type::Bool, s)?
            }
            N::Cast => {
                let target = annotation(
                    &mut self.cx.module,
                    self.cx.shapes,
                    &self.cx.items,
                    self.index,
                    self.file,
                    id,
                )?
                .ok_or("missing cast target")?;
                let value = self.expr(c[0], None)?;
                let from = self.builder.ty(value)?;
                if from == target {
                    value
                } else if target.number() && (from.number() || from == Type::Dynamic) {
                    // The same conversion whether or not the width is known
                    // here; a dynamic value that is no number faults.
                    self.emit(Op::CastNum, &[value], target, s)?
                } else if from == Type::Dynamic {
                    self.coerce(value, target, s)?
                } else if let (Type::Class(id), Type::Class(wanted)) = (from, target) {
                    if !self.cx.module.is_a(id, wanted) && !self.cx.module.is_a(wanted, id) {
                        let (id, wanted) = (self.spelled(from), self.spelled(target));
                        return self.refuse(s, format!("{id} is never a {wanted}, neither builds on the other."));
                    }
                    let boxed = self.emit(Op::Box, &[value], Type::Dynamic, s)?;
                    self.emit(Op::Guard, &[boxed], target, s)?
                } else {
                    return Err("only dynamic guard casts supported");
                }
            }
            N::Try
                if ast.nodes[c[0]]
                    .operator
                    .and_then(|op| op.text(self.file.source))
                    == Some("await") =>
            {
                if self.cx.module.initializers.contains(&self.id) {
                    return Err("suspending initializer");
                }
                let protected = &ast.nodes[c[0]];
                // What is called may fail before there is anything to wait for. A plain function that waits does
                // all of its work in the call.
                let entered = self.emit(Op::TryEnter, &[], Type::Bool, s)?;
                let operand = self.builder.block();
                let handler = self.builder.block();
                self.branch(entered, operand, handler, s)?;
                self.enter(operand)?;
                let mut arg = self.awaitable(protected.children[0], protected.children.len() == 2)?;
                if protected.children.len() == 2 {
                    let deadline = self.expr(protected.children[1], Some(Type::Dynamic))?;
                    arg = self.emit(Op::WaitWithin, &[arg, deadline], Type::Dynamic, protected.span)?;
                }
                self.emit(Op::TryLeave, &[], Type::Unit, s)?;
                let result = self.emit(Op::TryYield, &[arg], Type::Dynamic, protected.span)?;
                let index = self.emit(Op::Int(0), &[], Type::Int, s)?;
                let index = self.coerce(index, Type::Dynamic, s)?;
                let ok = self.emit(Op::Index, &[result, index], Type::Dynamic, s)?;
                let ok = self.coerce(ok, Type::Bool, s)?;
                let yes = self.builder.block();
                let no = self.builder.block();
                let done = self.builder.block();
                let value = self.builder.param(done, Type::Dynamic)?;
                self.branch(ok, yes, no, s)?;
                self.enter(yes)?;
                let index = self.emit(Op::Int(1), &[], Type::Int, s)?;
                let index = self.coerce(index, Type::Dynamic, s)?;
                let item = self.emit(Op::Index, &[result, index], Type::Dynamic, s)?;
                self.jump(done, &[item], s)?;
                self.enter(handler)?;
                self.jump(no, &[], s)?;
                self.enter(no)?;
                let fallback = self.expr(c[1], Some(Type::Dynamic));
                if let Some(fallback) = self.arrived(fallback)? {
                    self.jump(done, &[fallback], s)?;
                }
                self.enter(done)?;
                value
            }
            N::Switch if !c.is_empty() => self.lower_switch(c, super::leaves(&self.file.ast, id), variants::arrives_as(expected), s)?,
            N::Try if c.len() == 2 => {
                // `try expr else fallback`: the fallback runs only when a
                // recoverable fault in `expr` unwinds to this handler.
                // Control leaving the operand would skip `TryLeave`, and a
                // suspension inside it is the job of `try await`.
                let mut todo = vec![c[0]];
                while let Some(n) = todo.pop() {
                    let node = &ast.nodes[n];
                    match node.kind {
                        N::Lambda | N::Function => continue,
                        N::Return | N::Break | N::Continue => {
                            self.at(node.span);
                            return Err("control flow leaving a try operand");
                        }
                        N::Unary
                            if node.operator.and_then(|o| o.text(self.file.source))
                                == Some("await") =>
                        {
                            self.at(node.span);
                            return Err("await inside a try operand");
                        }
                        _ => todo.extend(node.children.iter().copied()),
                    }
                }
                let entered = self.emit(Op::TryEnter, &[], Type::Bool, s)?;
                let protected = self.builder.block();
                // The handler only jumps on to the fallback, which is laid out
                // after the operand's blocks: registers the fallback reads stay
                // live across every instruction that can unwind to it.
                let handler = self.builder.block();
                self.branch(entered, protected, handler, s)?;
                self.enter(protected)?;
                let wanted = variants::arrives_as(expected);
                let value = self.expr(c[0], Some(wanted))?;
                let value = self.coerce(value, Type::Dynamic, s)?;
                self.emit(Op::TryLeave, &[], Type::Unit, s)?;
                let fallback = self.builder.block();
                let done = self.builder.block();
                let result = self.builder.param(done, Type::Dynamic)?;
                self.jump(done, &[value], s)?;
                self.enter(handler)?;
                self.jump(fallback, &[], s)?;
                self.enter(fallback)?;
                let alternative = self.expr(c[1], Some(wanted));
                if let Some(alternative) = self.arrived(alternative)? {
                    let alternative = self.coerce(alternative, Type::Dynamic, s)?;
                    self.jump(done, &[alternative], s)?;
                }
                self.enter(done)?;
                result
            }
            N::Unary if op == "await" => {
                if self.cx.module.initializers.contains(&self.id) {
                    return Err("suspending initializer");
                }
                let mut arg = self.awaitable(c[0], c.len() == 2)?;
                if c.len() == 2 {
                    let deadline = self.expr(c[1], Some(Type::Dynamic))?;
                    arg = self.emit(Op::WaitWithin, &[arg, deadline], Type::Dynamic, s)?;
                }
                self.emit(Op::Yield, &[arg], Type::Dynamic, s)?
            }
            N::Unary => {
                let inner = &ast.nodes[c[0]];
                let hint = if op == "!" {
                    Some(Type::Bool)
                } else {
                    expected.filter(|&t| {
                        matches!(t, Type::F32 | Type::F64 | Type::Int | Type::Measure(_))
                            && matches!(op, "-" | "+")
                    })
                };
                let v = if op == "-" && inner.kind == N::Literal {
                    self.literal(inner.span, hint, true)
                        .inspect_err(|_| self.at(s))?
                } else {
                    self.expr(c[0], hint)?
                };
                let ty = self.builder.ty(v)?;
                match op {
                    "!" if ty == Type::Bool => self.emit(Op::Not, &[v], ty, s)?,
                    "-" if ty.number()
                        || ty.is_vec()
                        || matches!(ty, Type::Measure(_) | Type::Dynamic) =>
                    {
                        self.emit(Op::Neg, &[v], ty, s)?
                    }
                    "+" if ty.number() || matches!(ty, Type::Measure(_) | Type::Dynamic) => v,
                    _ if ty.spatial() => {
                        let name = self.spelled(ty);
                        return self.refuse(
                            s,
                            format!("'{op}' does not take a {name}. inverse(…) turns it back."),
                        );
                    }
                    _ => return Err("unsupported prefix operation"),
                }
            }
            N::Binary if matches!(op, "&&" | "||" | "??") => self.short(op, c[0], c[1], s)?,
            N::Binary if op == "in" => self.is_in(c[0], c[1], s)?,
            N::Binary => {
                let mut lhs = self.operand(c[0], self.hint(c[1]).unwrap_or(Type::Dynamic))?;
                let rhs = self.operand(c[1], self.peer_of(lhs)?)?;
                if self.real(c[0])
                    && self.builder.ty(rhs)? == Type::F32
                    && self.builder.ty(lhs)? != Type::F32
                {
                    lhs = self.operand(c[0], Type::F32)?;
                }
                // Nobody waits for a number and multiplies what comes of it by a time.
                if ast.nodes[c[0]].kind == N::Unary
                    && ast.nodes[c[0]].operator.and_then(|op| op.text(self.file.source)) == Some("await")
                    && matches!(self.builder.ty(rhs)?, Type::Measure(Unit::Frames | Unit::Ms | Unit::Seconds))
                {
                    return self.refuse(
                        s,
                        IN_BRACKETS.into(),
                    );
                }
                if matches!(op, "==" | "!=") {
                    self.never_the_same(op, (c[0], lhs), (c[1], rhs))?;
                    self.never_the_same(op, (c[1], rhs), (c[0], lhs))?;
                }
                self.binary(op, lhs, rhs, s)?
            }
            N::CompareChain => self.comparisons(id)?,
            N::Conditional => self.choose(c, s, expected)?,
            N::Call => {
                if self.cx.module.initializers.contains(&self.id) && self.surely_waits(id) {
                    self.at(s);
                    return Err("suspending initializer");
                }
                let value = self.chain(id)?;
                self.read_into(id, value, expected)?
            }
            N::Member | N::Index | N::Slice => self.chain(id)?,
            _ => return Err("unsupported expression"),
        };
        Ok(value)
    }
    pub(super) fn list(&mut self, items: &[NodeId], ty: Option<Type>, s: Span) -> Result<Value> {
        let args = items
            .iter()
            .map(|&id| self.expr(id, ty))
            .collect::<Result<Args>>()?;
        self.emit(Op::List, &args, Type::Dynamic, s)
    }
}
