//! Calls of the standard library. Its functions take their values as a function of
//! a script with the same parameters does: an `int` or an `f32` becomes a `float`,
//! and what doesn't fit is an error here.
use super::*;
use crate::library::{self, Signature};

/// The type behind a word of the library, for those the compiler checks in full.
fn plain(word: &str) -> Option<Type> {
    Some(match word {
        "float" => Type::F64,
        "int" => Type::Int,
        "text" => Type::Str,
        "bool" => Type::Bool,
        "vec4" => Type::Vec4,
        "angle" => ANGLE,
        _ => return None,
    })
}

pub(super) const ANGLE: Type = Type::Measure(Unit::Deg);

/// Whether the function gives an angle.
fn turns(name: &str) -> bool {
    matches!(name, "asin" | "acos" | "atan" | "atan2")
}

impl Body<'_, '_, '_> {
    /// The function of the library that `callee` is, under any of its names, and the one it has there.
    pub(super) fn library_function(&self, callee: Value) -> Option<(String, Signature)> {
        let mut path = vec![];
        let mut at = callee;
        loop {
            match self.builder.made(at)? {
                (Op::Member(name), args) => {
                    path.push(name.as_str());
                    at = *args.first()?;
                }
                (Op::Core, _) => break,
                _ => return None,
            }
        }
        path.reverse();
        let path = path.join(".");
        let signature = library::signature(&path)?;
        Some((path, signature))
    }

    pub(super) fn call_library(
        &mut self,
        callee: Value,
        path: &str,
        c: &[NodeId],
        of: &Signature,
        apart: bool,
        s: Span,
    ) -> Result<Value> {
        let needed = of.params.iter().filter(|word| !word.ends_with('?')).count();
        if c.len() < needed || c.len() > of.params.len() && !of.open {
            return Err("wrong argument count");
        }
        let places = self.places(c, None)?;
        let mut args = Args::new();
        args.push(callee);
        let mut number = Type::Dynamic;
        for (&arg, place) in c.iter().zip(places) {
            let node = &self.file.ast.nodes[arg];
            let &[value] = &node.children[..] else {
                return Err("named or positioned argument");
            };
            let word = of.params.get(place).copied().unwrap_or("dynamic");
            if word.starts_with("map") {
                self.known_options(path, value)?;
            }
            let value = match plain(word) {
                Some(ty) => self.expr(value, Some(ty))?,
                None => self.library_value(value, word)?,
            };
            if word == "number" {
                number = self.builder.ty(value)?;
            }
            args.push(self.coerce(value, Type::Dynamic, node.span)?);
        }
        if apart {
            return self.begin_task(&args, plain(of.result).unwrap_or(Type::Dynamic), s);
        }
        let mut given = self.emit(Op::CallDyn, &args, Type::Dynamic, s)?;
        if library::waits(path) {
            given = self.emit(Op::Yield, &[given], Type::Dynamic, s)?;
        }
        match plain(of.result) {
            Some(ty) => self.coerce(given, ty, s),
            None if of.result == "number" => self.coerce(given, number, s),
            None => Ok(given),
        }
    }

    /// Refuses an option that the function doesn't have, if they are written out in the call.
    fn known_options(&mut self, path: &str, id: NodeId) -> Result<()> {
        let ast = &self.file.ast;
        let Some(&(_, known)) = library::OPTIONS.iter().find(|(name, _)| *name == path) else {
            return Ok(());
        };
        let Some(&body) = ast.nodes[id].children.first().filter(|_| ast.nodes[id].kind == N::Object) else {
            return Ok(());
        };
        for &entry in &ast.nodes[body].children {
            let entry = &ast.nodes[entry];
            let Some(at) = entry.name.filter(|_| entry.kind == N::Property) else { continue };
            let name = at.text(self.file.source).unwrap_or("").trim_matches('"');
            if known.contains(&name) {
                continue;
            }
            let names = || known.iter().copied();
            self.cx.suggestion = crate::names::typo(name, names()).or_else(|| crate::names::longer(name, names()));
            let (last, rest) = known.split_last().ok_or("wrong argument count")?;
            let message = format!("`{path}` has no option `{name}`. It takes {} and {last}.", rest.join(", "));
            return self.refuse(at, message);
        }
        Ok(())
    }

    /// A value for a parameter that may be left out, or of a type without a form here.
    fn library_value(&mut self, id: NodeId, word: &str) -> Result<Value> {
        let s = self.file.ast.nodes[id].span;
        if word == "dynamic" {
            return self.handed(id);
        }
        let value = self.expr(id, None)?;
        let from = self.builder.ty(value)?;
        let name = word.trim_end_matches('?');
        if from == Type::Dynamic || from == Type::Null && name != word {
            return Ok(value);
        }
        if let Some(ty) = plain(name) {
            return self.coerce(value, ty, s);
        }
        let single = matches!(
            from,
            Type::Null | Type::Bool | Type::Str | Type::Version | Type::Measure(_)
        ) || from.number()
            || from.is_vec()
            || matches!(from, Type::Quat | Type::Mat4);
        let wrong = match name {
            "number" => !from.number(),
            _ => single,
        };
        if wrong {
            let message = format!("Expected {name}, found {}.", self.spelled(from));
            return self.refuse(s, message);
        }
        Ok(value)
    }

    /// A call of `sqrt`, `clamp` and the like. The result has the type that adding the
    /// values together gives, and a number that is written out takes that of the others.
    pub(super) fn call_math(
        &mut self,
        callee: Value,
        name: &str,
        count: usize,
        c: &[NodeId],
        s: Span,
    ) -> Result<Value> {
        self.places(c, None)?;
        if c.len() != count {
            return Err("wrong argument count");
        }
        let mut given = Vec::with_capacity(count);
        for &argument in c {
            let &[value] = &self.file.ast.nodes[argument].children[..] else {
                return Err("named or positioned argument");
            };
            given.push(value);
        }
        let mut values = vec![None; count];
        let mut known = Vec::with_capacity(count);
        // Those that are written out come last, so that it is known what they are to be.
        for written in [false, true] {
            let narrow = !known.is_empty() && self.joined(&known) == Type::F32;
            let wanted = (written && narrow).then_some(Type::F32);
            for (slot, &id) in values.iter_mut().zip(&given) {
                if self.number_literal(id) == written {
                    let value = self.expr(id, wanted)?;
                    known.push(self.builder.ty(value)?);
                    *slot = Some(value);
                }
            }
        }
        let mut values: Args = values.into_iter().flatten().collect();
        let types: Vec<_> = values
            .iter()
            .map(|&value| self.builder.ty(value))
            .collect::<Result<_>>()?;
        let span = |lower: &Self, i: usize| lower.file.ast.nodes[c[i]].span;
        if let ("lerp" | "move_toward", &[from, to, _]) = (name, &types[..])
            && (from.is_vec() || to.is_vec())
        {
            return self.vectors_between(
                name,
                &values,
                if from.is_vec() { from } else { to },
                c,
                s,
            );
        }
        let odd = |ty: &Type| !ty.number() && !matches!(ty, Type::Dynamic | Type::Measure(_));
        if let Some(i) = types.iter().position(odd) {
            let message = format!("Expected number, found {}.", self.spelled(types[i]));
            return self.refuse(span(self, i), message);
        }
        let result = if types.iter().any(|ty| matches!(ty, Type::Measure(_))) {
            self.measured(name, &types, c, s)?
        } else if types.contains(&Type::Dynamic) {
            None
        } else if types.iter().all(|&ty| ty == Type::Int)
            && matches!(name, "abs" | "min" | "max" | "clamp")
        {
            Some(Type::Int)
        } else {
            let ty = self.joined(&types);
            for (i, value) in values.iter_mut().enumerate() {
                *value = self.as_float(*value, ty, span(self, i))?;
            }
            Some(ty)
        };
        let result = if turns(name) { Some(ANGLE) } else { result };
        // What a behaviour works with is an `f32`. Two values without a known type may be angles.
        let plain = match name {
            "sqrt" => true,
            "lerp" => types[..2].iter().any(|ty| ty.number()),
            "move_toward" => types.iter().any(|ty| ty.number()),
            _ => false,
        };
        let narrow = result.is_none() && plain && self.behaves();
        let mut args = Args::new();
        args.push(callee);
        for (i, value) in values.into_iter().enumerate() {
            args.push(self.coerce(value, Type::Dynamic, span(self, i))?);
        }
        let given = self.emit(Op::CallDyn, &args, Type::Dynamic, s)?;
        match result {
            Some(ty) => self.coerce(given, ty, s),
            None if narrow => self.emit(Op::CastNum, &[given], Type::F32, s),
            None => Ok(given),
        }
    }

    /// `lerp` and `move_toward` for two vectors, written out with what vectors have anyway.
    fn vectors_between(
        &mut self,
        name: &str,
        values: &[Value],
        ty: Type,
        c: &[NodeId],
        s: Span,
    ) -> Result<Value> {
        let span = |lower: &Self, i: usize| lower.file.ast.nodes[c[i]].span;
        for (i, &value) in values.iter().enumerate() {
            let own = self.builder.ty(value)?;
            let (fits, wanted) = match i {
                2 => (own.number(), "number".to_owned()),
                _ => (own == ty, self.spelled(ty)),
            };
            if !fits && own != Type::Dynamic {
                let message = format!("Expected {wanted}, found {}.", self.spelled(own));
                return self.refuse(span(self, i), message);
            }
        }
        let from = self.coerce(values[0], ty, span(self, 0))?;
        let to = self.coerce(values[1], ty, span(self, 1))?;
        let step = self.as_float(values[2], Type::F32, span(self, 2))?;
        let gap = self.binary("-", to, from, s)?;
        if name == "lerp" {
            let part = self.binary("*", gap, step, s)?;
            return self.binary("+", from, part, s);
        }
        let far = self.emit(Op::Spatial(SpatialOp::Length), &[gap], Type::F32, s)?;
        let there = self.binary("<=", far, step, s)?;
        let (arrives, goes, out) = (
            self.builder.block(),
            self.builder.block(),
            self.builder.block(),
        );
        let result = self.builder.param(out, ty)?;
        self.branch(there, arrives, goes, s)?;
        self.enter(arrives)?;
        self.jump(out, &[to], s)?;
        self.enter(goes)?;
        let share = self.binary("/", step, far, s)?;
        let part = self.binary("*", gap, share, s)?;
        let next = self.binary("+", from, part, s)?;
        self.jump(out, &[next], s)?;
        self.enter(out)?;
        Ok(result)
    }

    /// The same if one of the values has a unit. Gives the type of the result, if it is known.
    fn measured(
        &mut self,
        name: &str,
        types: &[Type],
        c: &[NodeId],
        s: Span,
    ) -> Result<Option<Type>> {
        let first = types.iter().enumerate().find_map(|(i, ty)| match ty {
            Type::Measure(unit) => Some((i, *unit)),
            _ => None,
        });
        let (first, unit) = first.ok_or("incompatible units")?;
        match name {
            "sin" | "cos" | "tan" if unit == Unit::Deg => return Ok(Some(Type::F64)),
            "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "sqrt" => {
                let wanted = match name {
                    "sin" | "cos" | "tan" => "angle or number of radians",
                    _ => "number",
                };
                let message = format!("Expected {wanted}, found {}.", self.spelled(types[first]));
                let span = self.file.ast.nodes[c[first]].span;
                return self.refuse(span, message);
            }
            _ => {}
        }
        // They compare and are added together as with an operator.
        let share = |(i, ty): (usize, &Type)| match ty {
            Type::Dynamic => true,
            Type::Measure(other) => (name != "lerp" || i < 2) && unit.compatible(*other),
            _ => name == "lerp" && i == 2,
        };
        if !types.iter().enumerate().all(share) || name == "lerp" && unit == Unit::Frames {
            self.at(s);
            return Err("incompatible units");
        }
        Ok((first == 0).then_some(types[0]))
    }
}
