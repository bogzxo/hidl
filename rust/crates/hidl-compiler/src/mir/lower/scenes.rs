//! `change_scene(scenes.cave, door: "west", fade: 0s)` and `spawn(prefabs.bolt, at: place, way: direction)`. The names
//! of the values are the parameters of the behaviours that are written `for scenes.cave` and `for prefabs.bolt`, so
//! they are checked like those of any other call.
use super::*;

const FADE: &str = "fade";

impl Body<'_, '_, '_> {
    pub(super) fn change_scene(
        &mut self,
        callee: Value,
        given: &[NodeId],
        s: Span,
    ) -> Result<Value> {
        let Some((&scene, given)) = given
            .split_first()
            .filter(|(scene, _)| self.said_name(**scene).is_none())
        else {
            return self.refuse(
                s,
                "Say first which scene it is, as in `change_scene(scenes.cave)`.".into(),
            );
        };
        let scene = self.value_of(scene)?;
        let named = self.named_in(scene, "scenes.");
        let place = self.file.ast.nodes[scene].span;
        let scene = self.expr(scene, None)?;
        if !matches!(self.builder.ty(scene)?, Type::Dynamic) {
            let written = place.text(self.file.source).unwrap_or("").trim_matches('"');
            let is_name = written.starts_with(|c: char| c.is_ascii_alphabetic());
            let is_name = is_name && written.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            let name = if is_name { written } else { "cave" };
            return self.refuse(place, format!("This is no scene. Scenes are named as in `scenes.{name}`."));
        }
        let mut fade = None;
        let values = self.emit(Op::Object, &[], Type::Dynamic, s)?;
        let mut seen: Vec<String> = vec![];
        for &argument in given {
            let span = self.file.ast.nodes[argument].span;
            let name = self.new_name(argument, &mut seen, "door: \"west\"")?;
            if name == FADE {
                let time = self.expr(self.value_of(argument)?, None)?;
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
            self.goes_along(values, "scenes", of, &name, argument)?;
        }
        let fade = match fade {
            Some(fade) => fade,
            None => {
                let null = self.emit(Op::Null, &[], Type::Null, s)?;
                self.coerce(null, Type::Dynamic, s)?
            }
        };
        self.call_engine(callee, &[scene, values, fade], s)
    }

    pub(super) fn spawn(&mut self, callee: Value, given: &[NodeId], s: Span) -> Result<Value> {
        let mut prefab = None;
        let mut at = None;
        let mut named = None;
        let mut values = None;
        let mut seen: Vec<String> = vec![];
        for (place, &argument) in given.iter().enumerate() {
            let span = self.file.ast.nodes[argument].span;
            let name = match place {
                0 | 1 if self.said_name(argument).is_none() => {
                    seen.push(["prefab", "at"][place].into());
                    seen[place].clone()
                }
                _ => self.new_name(argument, &mut seen, "way: this.facing")?,
            };
            let value = self.value_of(argument)?;
            match name.as_str() {
                "prefab" => {
                    named = self.named_in(value, "prefabs.");
                    prefab = Some(self.expr(value, Some(Type::Dynamic))?);
                }
                "at" => at = Some(self.expr(value, Some(Type::Dynamic))?),
                name => {
                    let Some(of) = &named else {
                        let message = "Values can go along only to a prefab that is named here, as in `spawn(prefabs.bolt, at: me.position, way: this.facing)`.";
                        return self.refuse(span, message.into());
                    };
                    let values = match values {
                        Some(values) => values,
                        None => *values.insert(self.emit(Op::Object, &[], Type::Dynamic, s)?),
                    };
                    self.goes_along(values, "prefabs", of, name, argument)?;
                }
            }
        }
        let Some(prefab) = prefab else {
            let message =
                "Say first which prefab it is, as in `spawn(prefabs.coin, at: me.position)`.";
            return self.refuse(s, message.into());
        };
        let Some(at) = at else {
            let message =
                "Say where the copy begins, as in `spawn(prefabs.coin, at: me.position)`.";
            return self.refuse(s, message.into());
        };
        let prefab = self.coerce(prefab, Type::Dynamic, s)?;
        let at = self.coerce(at, Type::Dynamic, s)?;
        let values = match values {
            Some(values) => values,
            None => {
                let null = self.emit(Op::Null, &[], Type::Null, s)?;
                self.coerce(null, Type::Dynamic, s)?
            }
        };
        self.call_engine(callee, &[prefab, at, values], s)
    }

    pub(super) fn said_name(&self, argument: NodeId) -> Option<&str> {
        let name = self.file.ast.nodes[argument].name?;
        name.text(self.file.source)
    }

    pub(super) fn value_of(&self, argument: NodeId) -> Result<NodeId> {
        let value = self.file.ast.nodes[argument].children.last();
        value.copied().ok_or("missing argument")
    }

    /// The name of a value that goes along, which stands there once. `example` is what one looks like.
    pub(super) fn new_name(
        &mut self,
        argument: NodeId,
        seen: &mut Vec<String>,
        example: &str,
    ) -> Result<String> {
        let span = self.file.ast.nodes[argument].span;
        let Some(name) = self.said_name(argument).map(str::to_owned) else {
            let message = format!("Say which value it is, as in `{example}`.");
            return self.refuse(span, message);
        };
        if seen.contains(&name) {
            return self.refuse(span, "This parameter already has a value.".into());
        }
        seen.push(name.clone());
        Ok(name)
    }

    /// `cave` of `scenes.cave`, if that is what stands there.
    fn named_in(&self, value: NodeId, root: &str) -> Option<String> {
        let written = self.file.ast.nodes[value].span.text(self.file.source)?;
        let name = written.strip_prefix(root)?;
        let is_name = !name.contains(['.', '(', '[', ' ']);
        is_name.then(|| name.to_owned())
    }

    /// Puts what is given for `name` into `values`, with the type that the behaviours `for scenes.cave` have for it.
    fn goes_along(
        &mut self,
        values: Value,
        root: &str,
        of: &str,
        name: &str,
        argument: NodeId,
    ) -> Result<()> {
        let span = self.file.ast.nodes[argument].span;
        let taking = self.behaviours_for(&format!("{root}.{of}"));
        let mut found: Option<(Type, (usize, NodeId), FnId)> = None;
        for &target in &taking {
            let known = self.parameter_names(target);
            let Some(place) = known.iter().position(|known| known == name) else {
                continue;
            };
            let frame = &self.cx.res.frames[target.0 as usize];
            let (file, owner) = (frame.file, frame.owner);
            let source = &self.cx.res.files[file];
            let node = classes::parameters(source, owner)[place];
            let ty = annotation(
                &mut self.cx.module,
                self.cx.shapes,
                &self.cx.items,
                file,
                source,
                node,
            )?;
            let ty = ty.unwrap_or(Type::Dynamic);
            match found {
                None => found = Some((ty, (file, node), target)),
                Some((first, _, other)) if first != ty => {
                    let name_of = |target: FnId| {
                        let frame = &self.cx.res.frames[target.0 as usize];
                        let source = &self.cx.res.files[frame.file];
                        let name = source.ast.nodes[frame.owner].name;
                        name.and_then(|name| name.text(source.source)).unwrap_or("")
                    };
                    let message = format!(
                        "`{name}` has one type in {} and another in {}. Both get this value, so give them the same type.",
                        name_of(other),
                        name_of(target)
                    );
                    return self.refuse(span, message);
                }
                Some(_) => {}
            }
        }
        let Some((ty, node, _)) = found else {
            let names = taking
                .iter()
                .flat_map(|&target| self.parameter_names(target));
            let names: Vec<String> = names.collect();
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            let names = (!taking.is_empty()).then_some(names);
            let message = crate::gameplay::not_taken(root, of, name, names.as_deref());
            return self.refuse(span, message);
        };
        self.at(span);
        let given = self.lent(self.value_of(argument)?, Some(ty), node)?;
        let given = self.coerce(given, ty, span)?;
        let given = self.coerce(given, Type::Dynamic, span)?;
        let key = self.emit(Op::Str(name.to_owned()), &[], Type::Str, span)?;
        let key = self.coerce(key, Type::Dynamic, span)?;
        self.emit(Op::Put, &[values, key, given], Type::Unit, span)?;
        Ok(())
    }

    /// Calls what the engine has for it.
    pub(super) fn call_engine(&mut self, callee: Value, given: &[Value], s: Span) -> Result<Value> {
        let apart = self.takes_apart();
        let (op, result, params) = match self.builder.ty(callee)? {
            Type::Func(target) => {
                if !self.cx.known.contains(&target) {
                    self.cx.compile(target)?;
                }
                self.at(s);
                let function = &self.cx.module.functions[target];
                (Op::Call, function.result, function.params.clone())
            }
            _ => (Op::CallDyn, Type::Dynamic, vec![]),
        };
        let mut args = vec![callee];
        for (at, &value) in given.iter().enumerate() {
            args.push(self.coerce(value, params.get(at).copied().unwrap_or(Type::Dynamic), s)?);
        }
        if apart {
            return self.begin_task(&args, result, s);
        }
        self.emit(op, &args, result, s)
    }

    /// The constructors of the behaviours that are written `for` this scene or prefab.
    fn behaviours_for(&self, wanted: &str) -> Vec<FnId> {
        let files = &self.cx.res.files;
        let frames = self.cx.res.frames.iter().enumerate();
        let found = frames.filter(|(_, frame)| {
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
                        // A prefab with capitals has a second name without.
                        crate::shapes::spelling(file, file.ast.nodes[path].span)
                            .eq_ignore_ascii_case(wanted)
                    })
                })
            }
        });
        found.map(|(index, _)| FnId(index as u32)).collect()
    }
}
