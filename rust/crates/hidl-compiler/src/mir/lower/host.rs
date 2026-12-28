//! What the engine gives a behaviour has the types its
//! [`schema`](crate::gameplay::schema) says. A value that is read from it is
//! checked once, and what follows is arithmetic on numbers and vectors. In 2D
//! that goes for what the engine's functions give, `input.axis(..)`, because a
//! script may write a pair of numbers where a field holds a vector.
use super::*;
use crate::gameplay::schema::{D2, D3, EngineSchema, Member, MemberKind, NAMES_3D};

fn named(members: &'static [Member], name: &str) -> Option<&'static Member> {
    members.iter().find(|m| m.name == name)
}

fn is_entity(ty: &str) -> bool {
    matches!(ty.trim_end_matches('?'), "me" | "Entity")
}

impl Body<'_, '_, '_> {
    /// The type of the engine that `id` has, if it is one of its names or
    /// something they lead to.
    pub(super) fn host_type(&self, id: NodeId) -> Option<&'static str> {
        let ast = &self.file.ast;
        let node = &ast.nodes[id];
        let text = |span: Option<Span>| span?.text(self.file.source);
        match node.kind {
            N::Name if self.target(id).is_err() => {
                let name = text(Some(node.span))?;
                Some(self.engine().root(name)?.name)
            }
            N::Name if self.is_of_host(id) => Some(self.engine().root(text(Some(node.span))?)?.name),
            N::Name => self.host_type(self.constant(id)?),
            N::Member if text(node.operator) == Some(".") => {
                let (of, name) = (self.host_type(node.children[0])?, text(node.name)?);
                // What may be `null` is a fault here if it is, whatever type it has.
                let member = match of.trim_end_matches('?') {
                    // Entities by name.
                    "nodes" | "scene" => return Some("Entity"),
                    "me" => {
                        if let Some(sibling) = self.sibling(name) {
                            return Some(sibling);
                        }
                        named(self.engine().root(of)?.members, name)?
                    }
                    of => {
                        named(self.host_members(of)?, name)?
                    }
                };
                (member.kind == MemberKind::Field).then_some(member.ty)
            }
            N::Call => {
                let callee = node.children[0];
                let target = &ast.nodes[callee];
                if target.kind != N::Member || text(target.operator) != Some(".") {
                    return None;
                }
                let of = self.host_type(target.children[0])?;
                let method = named(self.host_members(of)?, text(target.name)?)?;
                (method.kind == MemberKind::Method).then_some(method.ty)
            }
            _ => None,
        }
    }

    /// Whether `id` asks a scene for an entity by its name, as in `scene.Hero?.health` and `scene.Hero != null`. What is read
    /// from it with a `.` needs the entity, and the error there names it. A name that is missing in `nodes` may be there
    /// twice, so that one stays an error, which names the ways to them.
    pub(super) fn may_be_missing(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        let behind = self.file.source.get(node.span.end..).unwrap_or_default().trim_start();
        node.kind == N::Member
            && !behind.starts_with(['.', '['])
            && matches!(self.host_type(node.children[0]), Some("scene"))
    }

    /// The entity `name` of `all`, or `null` if there is none.
    pub(super) fn entity_or_null(&mut self, all: Value, name: &str, s: Span) -> Result<Value> {
        let done = self.builder.block();
        let result = self.builder.param(done, Type::Dynamic)?;
        let there = self.builder.block();
        let text = self.emit(Op::Str(name.into()), &[], Type::Str, s)?;
        let text = self.coerce(text, Type::Dynamic, s)?;
        let null = self.emit(Op::Null, &[], Type::Null, s)?;
        let null = self.coerce(null, Type::Dynamic, s)?;
        let is_there = self.emit(Op::In, &[text, all], Type::Bool, s)?;
        self.end(Term::Branch(is_there, [Edge::new(there, &[]), Edge::new(done, &[null])]), s)?;
        self.enter(there)?;
        let entity = self.emit(Op::Member(name.into()), &[all], Type::Dynamic, s)?;
        self.jump(done, &[entity], s)?;
        self.enter(done)?;
        Ok(result)
    }

    /// What the engine puts into a value of its type `ty`.
    pub(super) fn host_members(&self, ty: &str) -> Option<&'static [Member]> {
        // `pipeline` has nothing of its own in the table, it stands for the component.
        let ty = if ty == "pipeline" { "RenderPipeline2D" } else { ty };
        self.engine().shape(ty).or_else(|| self.engine().root(ty).map(|root| root.members))
    }

    /// The component a behaviour expects beside it under this name.
    fn sibling(&self, name: &str) -> Option<&'static str> {
        let mut id = self.id;
        while let Some(parent) = self.cx.module.functions[id].parent {
            id = parent;
        }
        let owner = self.cx.res.frames.get(id.0 as usize)?.owner;
        let ast = &self.file.ast;
        let field = ast.nodes[owner]
            .children
            .iter()
            .filter(|&&c| ast.nodes[c].kind == N::Contract)
            .flat_map(|&c| &ast.nodes[c].children)
            .find(|&&f| ast.nodes[f].name.and_then(|s| s.text(self.file.source)) == Some(name))?;
        Some(self.engine().component(&crate::gameplay::type_of(ast, *field)?)?.name)
    }

    /// Whether the name stands for something in the file of the engine's own functions, such as `debug`.
    fn is_of_host(&self, id: NodeId) -> bool {
        let Ok(slot) = self.target(id) else { return false };
        self.cx.res.files[self.cx.res.binding(slot).site.file].path == saves::ENGINE
    }

    /// What a `let` of one name was made from, as in `let hit = physics3d.raycast(..)`.
    fn constant(&self, id: NodeId) -> Option<NodeId> {
        let binding = self.cx.res.binding(self.target(id).ok()?);
        let ast = &self.file.ast;
        let node = ast.nodes.get(binding.node).filter(|_| binding.site.file == self.index)?;
        let named = node.name?.text(self.file.source)? == binding.name;
        (node.kind == N::Let && named).then(|| node.children.last().copied()).flatten()
    }

    /// The function `call` calls, if it is one of the engine's: `physics3d.raycast` or a method of a component.
    pub(super) fn host_method(&self, call: &hidl_syntax::Node) -> Option<&'static Member> {
        let ast = &self.file.ast;
        let callee = *call.children.first()?;
        if let Some(name) = self.cx.builtins.get(&(self.index, callee)) {
            let (root, name) = name.split_once('.')?;
            return named(self.engine().root(root)?.members, name);
        }
        let callee = &ast.nodes[callee];
        if callee.kind != N::Member {
            return None;
        }
        let name = callee.name?.text(self.file.source)?;
        let mut of = *callee.children.first()?;
        // `let animator = nodes.Model.animator` stands for what it was made from.
        while let Some(from) = self.constant(of).filter(|_| ast.nodes[of].kind == N::Name) {
            of = from;
        }
        let entity = match self.host_type(of) {
            Some(of) => return named(self.host_members(of)?, name),
            // Something beside or below an entity by the name it has in its document.
            None if ast.nodes[of].kind == N::Member => ast.nodes[of].children[0],
            None => return None,
        };
        let given = &call.children[1..];
        let is_known = match self.host_type(entity) {
            Some(ty) if is_entity(ty) => true,
            Some(_) => return None,
            // Behind `me.Eye` stands a component of that entity or something of a script. Names of arguments tell more.
            None if self.is_below_entity(entity) && self.names_some(given) => false,
            None => return None,
        };
        // A behaviour is a component as well. What it has under this name is meant if it can take what is given.
        if self.own_methods(name, given).next().is_some() {
            return None;
        }
        // An animation and a sound both have a `play`, and what the call gives says which is meant.
        self.component_method(name, given).or_else(|| self.component_methods(name).next().filter(|_| is_known))
    }

    fn is_of_component(&self, method: &Member) -> bool {
        self.engine().components.iter().any(|component| component.members.iter().any(|member| std::ptr::eq(member, method)))
    }

    /// The methods with this name that the components of the engine have.
    fn component_methods(&self, name: &str) -> impl Iterator<Item = &'static Member> {
        let all = self.engine().components.iter().flat_map(|component| component.members);
        all.filter(move |member| member.name == name && member.kind == MemberKind::Method)
    }
    fn component_method(&self, name: &str, given: &[NodeId]) -> Option<&'static Member> {
        self.component_methods(name).find(|method| self.can_take(method, given))
    }

    /// The functions with this name in classes of the scripts that a call with these arguments could mean.
    fn own_methods(&self, name: &str, given: &[NodeId]) -> impl Iterator<Item = (usize, NodeId)> {
        let all = self.cx.own_methods.get(name).into_iter().flatten().copied();
        all.filter(|&(index, function)| {
            let file = &self.cx.res.files[index];
            let taken: Vec<_> = classes::parameters(file, function)
                .into_iter()
                .map(|one| (classes::parameter_name(file, one), classes::default_value(file, one).is_some()))
                .collect();
            self.fits_in(taken.iter().map(|(name, optional)| (&**name, *optional)), given)
        })
    }

    /// The function that `me.door.show("a", loud: true)` calls, if a single one in the whole program has this name and can
    /// take that. Nothing else says what `me.door` is.
    pub(super) fn only_one_named(&self, callee: Value, given: &[NodeId]) -> Option<(usize, NodeId)> {
        let Some(Op::Member(name)) = self.builder.op(callee) else { return None };
        let mut all = self.own_methods(name, given).filter(|_| self.behaves());
        all.next().filter(|_| all.next().is_none() && self.component_method(name, given).is_none())
    }

    /// The names of the parameters for the same if there are several. Nothing if these arguments have other places in one.
    pub(super) fn meant_by_name(&self, callee: Value, given: &[NodeId]) -> Option<Vec<String>> {
        let Some(Op::Member(name)) = self.builder.op(callee) else { return None };
        if !self.behaves() {
            return None;
        }
        let mut all = self.own_methods(name, given).map(|(index, function)| {
            let file = &self.cx.res.files[index];
            let names = classes::parameters(file, function).into_iter();
            names.map(|one| classes::parameter_name(file, one)).collect::<Vec<_>>()
        });
        let first = all.next()?;
        let of_engine = self.component_method(name, given).map(|method| method.params.iter().map(|param| param.name.to_owned()).collect());
        let places = |names: &[String]| -> Vec<_> {
            let given = given.iter().map(|&one| self.file.ast.nodes[one].name.and_then(|name| name.text(self.file.source)));
            given.map(|given| names.iter().position(|name| Some(&**name) == given)).collect()
        };
        all.chain(of_engine).all(|other| places(&other) == places(&first)).then_some(first)
    }

    /// Whether this can be an entity below another one, as in `me.Eye` and `scene.Door.Lamp`.
    fn is_below_entity(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        node.kind == N::Member
            && node.operator.and_then(|dot| dot.text(self.file.source)) == Some(".")
            && match self.host_type(node.children[0]) {
                Some(ty) => is_entity(ty),
                None => self.is_below_entity(node.children[0]),
            }
    }

    /// Whether a call of `method` can look like this.
    fn can_take(&self, method: &Member, given: &[NodeId]) -> bool {
        self.fits_in(method.params.iter().map(|param| (param.name, param.optional)), given)
    }

    /// Whether what is `given` goes to parameters with these names, of which some can be left out.
    fn fits_in<'n>(&self, taken: impl Iterator<Item = (&'n str, bool)> + Clone, given: &[NodeId]) -> bool {
        let names: Vec<_> = given
            .iter()
            .map(|&arg| self.file.ast.nodes[arg].name.and_then(|span| span.text(self.file.source)))
            .collect();
        let known = |name: &&str| taken.clone().any(|(taken, _)| taken == *name);
        given.len() <= taken.clone().count()
            && names.iter().flatten().all(known)
            && taken.clone().enumerate().all(|(at, (name, optional))| {
                optional || names.get(at).is_some_and(|name| name.is_none()) || names.contains(&Some(name))
            })
    }

    pub(super) fn engine(&self) -> &'static EngineSchema {
        if self.in_3d() { &D3 } else { &D2 }
    }

    /// Whether the engine's 3D names are there.
    fn in_3d(&self) -> bool {
        NAMES_3D.iter().all(|name| self.cx.res.effects.contains(name))
    }

    /// The engine's function that is called, such as `physics3d.raycast`, if the call leaves out arguments or names
    /// some.
    pub(super) fn host_arguments(&self, call: &hidl_syntax::Node) -> Option<&'static Member> {
        let method = self.host_method(call)?;
        let given = &call.children[1..];
        (given.len() < method.params.len() || self.names_some(given)).then_some(method)
    }

    /// A call of a function of the engine with `null` for the arguments it leaves out, because it has a fixed number.
    /// Only a method of a component says itself what it takes for them. Two components can have one with the same name, so
    /// nothing is handed on behind the last one that is given.
    pub(super) fn host_call(&mut self, callee: Value, given: &[NodeId], method: &Member, span: Span) -> Result<Value> {
        let names: Vec<_> = method.params.iter().map(|param| param.name.to_owned()).collect();
        let places = self.places(given, Some(&names))?;
        let mut values = vec![None; names.len()];
        for (&arg, place) in given.iter().zip(places) {
            let arg = &self.file.ast.nodes[arg];
            if arg.children.len() != 1 {
                return Err("named or positioned argument");
            }
            values[place] = Some(self.expr(arg.children[0], Some(Type::Dynamic))?);
        }
        if self.is_of_component(method) {
            let left_out = |at: usize| method.params[at].optional;
            let given = (0..values.len()).rev().find(|&at| values[at].is_some() || !left_out(at));
            values.truncate(given.map_or(0, |last| last + 1));
        }
        let mut args = vec![];
        for (value, param) in values.into_iter().zip(method.params) {
            args.push(match value {
                Some(value) => {
                    let plain = match self.builder.made(value) {
                        Some((Op::Box, from)) => self.builder.ty(from[0])?,
                        _ => self.builder.ty(value)?,
                    };
                    if param.ty == "duration" && matches!(plain, Type::Int | Type::F32 | Type::F64) {
                        return self.refuse(span, format!("'{}' must be a time, for example `300ms`.", param.name));
                    }
                    self.coerce(value, Type::Dynamic, span)?
                }
                None if param.optional => {
                    let null = self.emit(Op::Null, &[], Type::Null, span)?;
                    self.coerce(null, Type::Dynamic, span)?
                }
                None => {
                    let message = format!("`{}` requires `{}`. Signature: {}.", method.name, param.name, method.signature());
                    return self.refuse(span, message);
                }
            });
        }
        self.call_engine(callee, &args, span)
    }

    /// `value`, which `id` read from the engine, with the type it has there.
    pub(super) fn host_value(&mut self, id: NodeId, value: Value) -> Result<Value> {
        if self.builder.ty(value)? != Type::Dynamic
            || !self.behaves()
            || !self.in_3d() && self.file.ast.nodes[id].kind != N::Call
        {
            return Ok(value);
        }
        let ty = match self.host_type(id) {
            Some("float") => Type::F32,
            Some("int") => Type::Int,
            Some("bool") => Type::Bool,
            Some("vec2") => Type::Vec2,
            Some("vec3") => Type::Vec3,
            Some("vec4") => Type::Vec4,
            Some("quat") => Type::Quat,
            Some("mat4") => Type::Mat4,
            Some("angle") => Type::Measure(Unit::Deg),
            _ => return Ok(value),
        };
        let span = self.file.ast.nodes[id].span;
        // A script may have put another number there.
        if ty == Type::F32 {
            return self.emit(Op::CastNum, &[value], ty, span);
        }
        self.coerce(value, ty, span)
    }
}
