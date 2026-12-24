//! `save("progress", value)` and `let progress: Progress = load("progress") ?? Progress { };`. They are functions of the
//! gameplay host. What they say about types is here.
use super::*;

/// The file of the engine's own functions, as the gameplay host names it.
const ENGINE: &str = "horizon.hor";

impl Body<'_, '_, '_> {
    /// Whether this is the function `name` of the engine, which a plain check of the project knows by its name only.
    pub(super) fn is_of_engine(&self, callee: Value, name: &str) -> Result<bool> {
        Ok(match self.builder.ty(callee)? {
            Type::Func(target) => {
                // One that the compiler made has none.
                let Some(frame) = self.cx.res.frames.get(target.0 as usize) else {
                    return Ok(false);
                };
                let file = &self.cx.res.files[frame.file];
                let known = file.ast.nodes[frame.owner].name;
                file.path == ENGINE && known.and_then(|known| known.text(file.source)) == Some(name)
            }
            _ => matches!(self.builder.op(callee), Some(Op::Effect(known)) if known == name),
        })
    }

    /// Refuses what can't be kept, as far as its type is known.
    pub(super) fn check_saved(&mut self, value: Value, s: Span) -> Result<()> {
        let mut ty = self.builder.ty(value)?;
        if let Some((Op::Box, from)) = self.builder.made(value) {
            ty = self.builder.ty(from[0])?;
        }
        let what = match ty {
            Type::Func(_) => "a function",
            Type::Task => "a task",
            Type::Class(_) => "an object of a class",
            _ => return Ok(()),
        };
        let message =
            format!("`save` can't keep {what}. It keeps numbers, texts, lists, maps and structs.");
        self.refuse(s, message)
    }
}
