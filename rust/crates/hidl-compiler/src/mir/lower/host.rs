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
        Some(self.engine().component(crate::gameplay::type_of(ast, *field)?)?.name)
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
        let mut methods = match self.host_type(of) {
            Some(of) => return named(self.host_members(of)?, name),
            // Something beside or below an entity by the name it has in its document.
            None if ast.nodes[of].kind == N::Member => {
                let entity = self.host_type(ast.nodes[of].children[0])?;
                if !matches!(entity.trim_end_matches('?'), "me" | "Entity") {
                    return None;
                }
                self.engine().components.iter().flat_map(|c| c.members)
            }
            None => return None,
        };
        // An animation and a sound both have a `play`, and what the call gives says which is meant.
        let given = &call.children[1..];
        let first = methods.clone().find(|m| m.name == name && m.kind == MemberKind::Method)?;
        methods
            .find(|m| m.name == name && m.kind == MemberKind::Method && self.can_take(m, given))
            .or(Some(first))
    }

    /// Whether a call of `method` can look like this.
    fn can_take(&self, method: &Member, given: &[NodeId]) -> bool {
        let names: Vec<_> = given
            .iter()
            .map(|&arg| self.file.ast.nodes[arg].name.and_then(|span| span.text(self.file.source)))
            .collect();
        let known = |name: &&str| method.params.iter().any(|param| param.name == *name);
        given.len() <= method.params.len()
            && names.iter().flatten().all(known)
            && method.params.iter().enumerate().all(|(at, param)| {
                param.optional || names.get(at).is_some_and(|name| name.is_none()) || names.contains(&Some(param.name))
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
        let mut args = vec![];
        for (value, param) in values.into_iter().zip(method.params) {
            args.push(match value {
                Some(value) => {
                    let plain = match self.builder.made(value) {
                        Some((Op::Box, from)) => self.builder.ty(from[0])?,
                        _ => self.builder.ty(value)?,
                    };
                    if param.ty == "duration" && matches!(plain, Type::Int | Type::F32 | Type::F64) {
                        return self.refuse(span, format!("'{}' is a time, such as `300ms`.", param.name));
                    }
                    self.coerce(value, Type::Dynamic, span)?
                }
                None if param.optional => {
                    let null = self.emit(Op::Null, &[], Type::Null, span)?;
                    self.coerce(null, Type::Dynamic, span)?
                }
                None => {
                    let message = format!("`{}` needs `{}`. It takes {}.", method.name, param.name, method.signature());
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
