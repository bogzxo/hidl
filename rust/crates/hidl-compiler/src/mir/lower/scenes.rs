//! `change_scene(scenes.cave, door: "west", fade: 0s)`. The names of the values are the parameters of the behaviour
//! that is written `for scenes.cave`, so they are checked like those of any other call.
use super::*;

/// The file of the engine's own functions, as the gameplay host names it.
const ENGINE: &str = "horizon.hor";
const NAME: &str = "change_scene";
const FADE: &str = "fade";

impl Body<'_, '_, '_> {
    /// Whether this is the engine's function, which a plain check of the project knows by its name only.
    pub(super) fn changes_scene(&self, callee: Value) -> Result<bool> {
        Ok(match self.builder.ty(callee)? {
            Type::Func(target) => {
                let frame = &self.cx.res.frames[target.0 as usize];
                let file = &self.cx.res.files[frame.file];
                let name = file.ast.nodes[frame.owner]
                    .name
                    .and_then(|name| name.text(file.source));
                file.path == ENGINE && name == Some(NAME)
            }
            _ => matches!(self.builder.op(callee), Some(Op::Effect(name)) if name == NAME),
        })
    }

    pub(super) fn change_scene(
        &mut self,
        callee: Value,
        given: &[NodeId],
        s: Span,
    ) -> Result<Value> {
        let ast = &self.file.ast;
        let written = |id: NodeId| {
            ast.nodes[id]
                .name
                .and_then(|name| name.text(self.file.source))
        };
        let value = |id: NodeId| {
            ast.nodes[id]
                .children
                .last()
                .copied()
                .ok_or("missing argument")
        };
        let Some((&scene, given)) = given
            .split_first()
            .filter(|(scene, _)| written(**scene).is_none())
        else {
            return self.refuse(
                s,
                "Say first which scene it is, as in `change_scene(scenes.cave)`.".into(),
            );
        };
        let scene = value(scene)?;
        let named = ast.nodes[scene]
            .span
            .text(self.file.source)
            .unwrap_or_default();
        let named = named
            .strip_prefix("scenes.")
            .filter(|name| !name.contains(['.', '(', '[', ' ']));
        let named = named.map(str::to_owned);
        let place = ast.nodes[scene].span;
        let scene = self.expr(scene, None)?;
        if !matches!(self.builder.ty(scene)?, Type::Dynamic) {
            return self.refuse(
                place,
                "This is no scene. Scenes are named as in `scenes.cave`.".into(),
            );
        }
        let mut fade = None;
        let values = self.emit(Op::Object, &[], Type::Dynamic, s)?;
        let mut seen: Vec<String> = vec![];
        for &argument in given {
            let span = ast.nodes[argument].span;
            let Some(name) = written(argument) else {
                let message = "Say which value it is, as in `door: \"west\"`.";
                return self.refuse(span, message.into());
            };
            if seen.iter().any(|before| before == name) {
                return self.refuse(span, "This parameter already has a value.".into());
            }
            seen.push(name.to_owned());
            if name == FADE {
                let time = self.expr(value(argument)?, None)?;
                if !matches!(self.builder.ty(time)?, Type::Dynamic | Type::Measure(_)) {
                    return self.refuse(
                        span,
                        "`fade` is a time, such as `0.5s`, or `0s` for none.".into(),
                    );
                }
                fade = Some(self.coerce(time, Type::Dynamic, span)?);
                continue;
            }
            let Some(of) = &named else {
                let message = "Values can go along only to a scene that is named here, as in `change_scene(scenes.cave, door: \"west\")`.";
                return self.refuse(span, message.into());
            };
            let taking = self.behaviours_for(&format!("scenes.{of}"));
            let found = taking.iter().find_map(|&target| {
                let place = self
                    .parameter_names(target)
                    .iter()
                    .position(|known| known == name)?;
                Some((target, place))
            });
            let Some((target, place)) = found else {
                let message = match &taking[..] {
                    [] => format!(
                        "Nothing in the scene takes `{name}`. Write a behaviour `for scenes.{of}` with a parameter `{name}`."
                    ),
                    _ => {
                        let names: Vec<_> = taking
                            .iter()
                            .flat_map(|&target| self.parameter_names(target))
                            .collect();
                        match names.is_empty() {
                            true => format!(
                                "The behaviour `for scenes.{of}` has no parameter `{name}`."
                            ),
                            false => format!(
                                "The behaviour `for scenes.{of}` has no parameter `{name}`, only {}.",
                                names.join(", ")
                            ),
                        }
                    }
                };
                return self.refuse(span, message);
            };
            let frame = &self.cx.res.frames[target.0 as usize];
            let file = frame.file;
            let source = &self.cx.res.files[file];
            let node = classes::parameters(source, frame.owner)[place];
            let ty = annotation(
                &mut self.cx.module,
                self.cx.shapes,
                &self.cx.items,
                file,
                source,
                node,
            )?;
            let ty = ty.unwrap_or(Type::Dynamic);
            self.at(span);
            let given = self.lent(value(argument)?, Some(ty), (file, node))?;
            let given = self.coerce(given, ty, span)?;
            let given = self.coerce(given, Type::Dynamic, span)?;
            let key = self.emit(Op::Str(name.to_owned()), &[], Type::Str, span)?;
            let key = self.coerce(key, Type::Dynamic, span)?;
            self.emit(Op::Put, &[values, key, given], Type::Unit, span)?;
        }
        let fade = match fade {
            Some(fade) => fade,
            None => {
                let null = self.emit(Op::Null, &[], Type::Null, s)?;
                self.coerce(null, Type::Dynamic, s)?
            }
        };
        let (op, result) = match self.builder.ty(callee)? {
            Type::Func(target) => {
                if !self.cx.known.contains(&target) {
                    self.cx.compile(target)?;
                }
                self.at(s);
                (Op::Call, self.cx.module.functions[target].result)
            }
            _ => (Op::CallDyn, Type::Dynamic),
        };
        self.emit(op, &[callee, scene, values, fade], result, s)
    }

    /// The constructors of the behaviours that are written `for` this scene.
    fn behaviours_for(&self, scene: &str) -> Vec<FnId> {
        let files = &self.cx.res.files;
        let frames = self.cx.res.frames.iter().enumerate();
        let wanted = frames.filter(|(_, frame)| {
            let file = &files[frame.file];
            let node = &file.ast.nodes[frame.owner];
            node.kind == N::Class && classes::is_behaviour(file, frame.owner) && {
                let mut targets = node
                    .children
                    .iter()
                    .filter(|&&id| file.ast.nodes[id].kind == N::Reference);
                targets.any(|&id| {
                    let path = file.ast.nodes[id].children.first();
                    path.is_some_and(|&path| {
                        crate::shapes::spelling(file, file.ast.nodes[path].span) == scene
                    })
                })
            }
        });
        wanted.map(|(index, _)| FnId(index as u32)).collect()
    }
}
