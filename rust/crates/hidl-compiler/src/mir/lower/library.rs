//! Calls of the standard library. Its functions take their values as a function of
//! a script with the same parameters does: an `int` or an `f32` becomes a `float`,
//! and what doesn't fit is an error here.
use super::*;
use crate::library::{self, Signature};

/// The functions without a module that calculate with any numbers, and how many.
const MATH: [(&str, usize); 14] = [
    ("abs", 1),
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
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
        _ => return None,
    })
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

    /// Look at the values of a call of `sqrt`, `clamp` and the like. `args` begins
    /// with the function.
    pub(super) fn math_values(&mut self, args: &Args, c: &[NodeId]) -> Result<()> {
        let Some(Op::Effect(name)) = self.builder.op(args[0]) else {
            return Ok(());
        };
        let Some(&(_, count)) = MATH.iter().find(|(known, _)| known == name) else {
            return Ok(());
        };
        if c.len() != count {
            return Err("wrong argument count");
        }
        for (&value, &node) in args[1..].iter().zip(c) {
            let from = match self.builder.made(value) {
                Some((Op::Box, of)) => self.builder.ty(of[0])?,
                _ => self.builder.ty(value)?,
            };
            if !from.number() && !matches!(from, Type::Dynamic | Type::Measure(_)) {
                let message = format!("Expected number, found {}.", self.spelled(from));
                let span = self.file.ast.nodes[node].span;
                return self.refuse(span, message);
            }
        }
        Ok(())
    }
}
