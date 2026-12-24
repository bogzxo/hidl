//! Calls of the standard library. Its functions take their values as a function of
//! a script with the same parameters does: an `int` or an `f32` becomes a `float`,
//! and what doesn't fit is an error here.
use super::*;
use crate::library::{self, Signature};

/// The functions without a module that calculate with any numbers, and how many.
pub(super) const MATH: [(&str, usize); 17] = [
    ("abs", 1),
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
    ("asin", 1),
    ("acos", 1),
    ("atan", 1),
    ("sqrt", 1),
    ("floor", 1),
    ("ceil", 1),
    ("round", 1),
    ("min", 2),
    ("max", 2),
    ("atan2", 2),
    ("clamp", 3),
    ("lerp", 3),
    ("move_toward", 3),
];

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
        c: &[NodeId],
        of: &Signature,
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
            let value = match plain(word) {
                Some(ty) => self.expr(value, Some(ty))?,
                None => self.library_value(value, word)?,
            };
            if word == "number" {
                number = self.builder.ty(value)?;
            }
            args.push(self.coerce(value, Type::Dynamic, node.span)?);
        }
        let given = self.emit(Op::CallDyn, &args, Type::Dynamic, s)?;
        match plain(of.result) {
            Some(ty) => self.coerce(given, ty, s),
            None if of.result == "number" => self.coerce(given, number, s),
            None => Ok(given),
        }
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
