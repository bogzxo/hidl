//! `save("progress", value)` and `let progress: Progress = load("progress") ?? Progress { };`. They are functions of the
//! gameplay host. What they say about types is here.
use super::*;

/// The file of the engine's own functions, as the gameplay host names it.
pub(super) const ENGINE: &str = "horizon.hor";

impl Body<'_, '_, '_> {
    /// The function of the engine that is called, if its arguments need more than those of any other. A plain check of
    /// the project knows it by its name only.
    pub(super) fn engine_name(&self, callee: Value) -> Result<Option<&'static str>> {
        let name = match self.builder.ty(callee)? {
            Type::Func(target) => {
                // One that the compiler made has none.
                let Some(frame) = self.cx.res.frames.get(target.0 as usize) else {
                    return Ok(None);
                };
                let file = &self.cx.res.files[frame.file];
                if file.path != ENGINE {
                    return Ok(None);
                }
                file.ast.nodes[frame.owner].name.and_then(|name| name.text(file.source))
            }
            _ => match self.builder.op(callee) {
                Some(Op::Effect(name)) => Some(name.as_str()),
                _ => None,
            },
        };
        let mut known = ["change_scene", "spawn", "save", "load"].into_iter().chain(self.engine().functions.iter().map(|f| f.name));
        Ok(name.and_then(|name| known.find(|known| *known == name)))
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
