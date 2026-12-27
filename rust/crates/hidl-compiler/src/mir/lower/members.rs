//! Members of values whose type is known. A name that no value of the type has
//! is an error here in every typing, and not a fault once the line runs.
use super::{structs::own_name, *};
use crate::gameplay::{Finding, schema::MemberKind};
use hidl_syntax::Node;

impl Body<'_, '_, '_> {
    /// Refuse the member `n` names if no value of type `receiver` has it.
    /// A type whose members are not all known here accepts every name.
    pub(super) fn known_member(&mut self, receiver: Type, n: &Node) -> Result<()> {
        let source = self.file.source;
        let Some((at, name)) = n.name.and_then(|at| Some((at, at.text(source)?))) else {
            return Ok(());
        };
        let owned = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        let lanes = |count: usize| {
            let letters = &["x", "y", "z", "w"][..count];
            let swizzle = (1..=4).contains(&name.len())
                && name.chars().all(|c| letters.contains(&c.to_string().as_str()));
            (swizzle, owned(letters))
        };
        let module = match receiver {
            Type::Str => "text",
            Type::List(_) => "list",
            Type::Map(..) => "map",
            _ => "",
        };
        if !module.is_empty() {
            let of = n.children.first().and_then(|&of| self.file.ast.nodes[of].span.text(source));
            if let Some(how) = crate::names::asked(module, of, name) {
                let message = format!("{} has no member '{name}'. {how}", self.spelled(receiver));
                return self.refuse(at, message);
            }
        }
        let members: Vec<String> = match receiver {
            Type::List(_) => owned(crate::names::LIST),
            Type::Str if name != "length" => {
                let (message, suggestion) = crate::names::no_member_of_text(None, name);
                self.cx.suggestion = suggestion;
                return self.refuse(at, message);
            }
            Type::Str | Type::Buffer(_) => owned(&["length"]),
            Type::Task => owned(crate::names::TASK),
            Type::Vec2 | Type::Vec3 | Type::Vec4 => {
                let count = receiver.vec_lanes().map_or(0, usize::from);
                let (swizzle, letters) = lanes(count);
                if swizzle || ["r", "g", "b", "a"][..count].contains(&name) {
                    return Ok(());
                }
                letters
            }
            Type::Tuple | Type::Product(_) => {
                // Only two to four items can be read by letter.
                let count = match receiver {
                    Type::Product(id) => self.cx.module.products[id as usize].len(),
                    _ => 4,
                };
                let (swizzle, mut letters) = lanes(if count > 4 { 0 } else { count });
                if swizzle {
                    return Ok(());
                }
                letters.extend(owned(&["length"]));
                letters
            }
            Type::Record(id) => {
                let shape = &self.cx.shapes.shapes[id as usize];
                if shape.open {
                    return Ok(());
                }
                let fields = shape.fields.iter().map(|field| field.name.clone());
                let functions = self.cx.struct_functions.iter();
                let functions = functions.filter(|(_, of)| of.iter().any(|(record, _)| *record == id));
                fields.chain(functions.map(|(name, _)| name.clone())).collect()
            }
            Type::Class(id) => match self.class_members(id, false) {
                Some(members) => members,
                None => return Ok(()),
            },
            Type::Enum(_) => vec![],
            Type::Map(..) if ["length", "remove", "clear"].contains(&name) => return Ok(()),
            Type::Map(..) => {
                let map = self.file.ast.nodes[n.children[0]].span;
                let map = map.text(self.file.source).unwrap_or("map");
                let own = crate::names::habit(name).filter(|own| ["length", "remove", "clear"].contains(own));
                let message = match own {
                    Some(own) => format!("{} has no member '{name}'. It is called '{own}'.", self.spelled(receiver)),
                    None => format!("A map has length, remove and clear. {map}[\"{name}\"] reads what stands at a key."),
                };
                return self.refuse(at, message);
            }
            _ => return Ok(()),
        };
        if members.iter().any(|member| member == name) {
            return Ok(());
        }

        let what = self.spelled(receiver);
        let nodes = &self.file.ast.nodes;
        let is_it = |&called: &NodeId| std::ptr::eq(&nodes[called], n);
        let is_called = nodes.iter().any(|call| call.kind == N::Call && call.children.first().is_some_and(is_it));
        let functions = match receiver {
            Type::Class(id) if is_called => self.class_members(id, true).unwrap_or_default(),
            _ => vec![],
        };
        let (mut message, suggestion) = crate::names::no_member_called(&what, name, &functions, &members);
        if let Some(class) = self.has_static(receiver, name) {
            message = format!("'{name}' is a static member. Write `{class}.{name}`.");
        } else if matches!(receiver, Type::Enum(_)) {
            message = format!("{what} has no member '{name}'. 'match' reads what a case holds.");
        } else if suggestion.is_none()
            && let Some(own) = crate::library::beside(module, name)
        {
            message = format!("{what} has no member '{name}'. Write `{own}(…)`, with the {module} as its first value.");
        } else if let (Type::Class(_), None, Some(&object)) = (receiver, &suggestion, n.children.first()) {
            message.push_str(&crate::narrow::advice(&self.file.ast, object).unwrap_or_default());
        }
        self.cx.suggestion = suggestion;
        self.refuse(at, message)
    }

    /// Refuse to set the member `n` names if a value of the type `of` has none, or works it out itself, such as the
    /// `length` of a list.
    pub(super) fn fixed_member(&mut self, of: Type, n: &Node) -> Result<()> {
        let Some((at, name)) = n.name.and_then(|at| Some((at, at.text(self.file.source)?))) else {
            return Ok(());
        };
        let message = match of {
            Type::Task if name == "paused" => return Ok(()),
            Type::Str | Type::List(_) | Type::Map(_) | Type::Buffer(_) | Type::Task => match name {
                "length" | "running" => format!("'{name}' can only be read."),
                _ => format!("'{name}' is a function and can't be set."),
            },
            Type::Bool | Type::Int | Type::F32 | Type::F64 | Type::Measure(_) => {
                format!("{} has no members, so there is no '{name}' to set.", self.spelled(of))
            }
            _ => return Ok(()),
        };
        self.refuse(at, message)
    }

    /// The class with a static member of this name, of the one of an object and those that it builds on.
    fn has_static(&self, receiver: Type, name: &str) -> Option<&str> {
        let Type::Class(id) = receiver else { return None };
        let files = &self.cx.res.files;
        let place = *self.cx.class_ids.iter().find(|(_, of)| **of == id)?.0;
        let above = crate::bases::chain(files, place);
        let has = |&(file, class): &(usize, NodeId)| {
            let file = &files[file];
            let mut spans = file.ast.statics(class).flat_map(|id| crate::names::bindings(file, id));
            spans.any(|span| span.text(file.source) == Some(name))
        };
        Some(crate::bases::name(files, [place].into_iter().chain(above).find(has)?))
    }

    /// Refuse the member `n` names if the engine has no such thing where it is known what it has, and a write to one
    /// that can only be read. The engine would never see either. The document of an entity gives it components with
    /// names of their own, so of those it is only known here that nobody gives a new value to the old name of a field.
    pub(super) fn engine_member(&mut self, n: &Node, written: bool) -> Result<()> {
        let source = self.file.source;
        let Some((at, name)) = n.name.and_then(|at| Some((at, at.text(source)?))) else {
            return Ok(());
        };
        let Some(ty) = self.host_type(n.children[0]) else {
            return Ok(());
        };
        let entity = matches!(ty.trim_end_matches('?'), "me" | "Entity");
        let members = self.host_members(if entity { "me" } else { ty }).unwrap_or(&[]);
        if members.is_empty() {
            return Ok(());
        }
        let of = &self.file.ast.nodes[n.children[0]];
        let spelled = of.span.text(source).unwrap_or(ty);
        let Some(member) = members.iter().find(|member| member.name == name) else {
            let names = members.iter().map(|member| member.name);
            let found = Finding::missing_member(&format!("'{spelled}'"), ty, name, names);
            if entity && !(written && found.code == "P007") {
                return Ok(());
            }
            (self.cx.code, self.cx.suggestion) = (found.code, found.suggestion.clone());
            return self.refuse(at, found.full());
        };
        if written && member.kind == MemberKind::Method {
            return self.refuse(at, format!("'{name}' is a function and can't be set."));
        }
        if written && member.is_group() {
            return self.refuse(at, crate::gameplay::group_stays(member, &format!("{spelled}.{name}")));
        }
        if written && member.is_shown() {
            return self.refuse(at, format!("'{name}' can only be read."));
        }
        Ok(())
    }

    /// Everything an instance of the class has, or `None` if the host can add to what its declaration lists.
    fn class_members(&self, id: u32, only_functions: bool) -> Option<Vec<String>> {
        // The parameters of a behaviour are fields.
        let behaviour = self.cx.behaviours.contains(&id);
        if !behaviour && !self.cx.items.classes.contains(&id) {
            return None;
        }
        let mut members = Vec::new();
        let mut line: Vec<u32> = self.cx.module.line(id).collect();
        line.reverse();
        for id in line {
            let (file, node) = self.cx.class_place(id)?;
            let source = &self.cx.res.files[file];
            let nodes = &source.ast.nodes;
            for &child in &nodes[node].children {
                match nodes[child].kind {
                    kind if only_functions && kind != N::Function => {}
                    N::Parameter if behaviour => {
                        members.extend(nodes[child].name.and_then(|s| s.text(source.source)));
                    }
                    N::Type | N::Limits | N::Rule | N::Parameter | N::TypeParameter | N::Annotation => {}
                    N::Argument | N::Access => {}
                    // A hook is for the host.
                    N::Function if nodes[child].operator.and_then(|s| s.text(source.source)) == Some("on") => {}
                    _ => members.extend(nodes[child].name.and_then(|s| s.text(source.source))),
                }
            }
        }
        let mut members: Vec<String> = members.into_iter().map(str::to_owned).collect();
        for (function, class) in &self.cx.class_fn_to_id {
            if self.cx.module.is_a(id, *class) {
                let added = self.cx.extensions.get(function).into_iter().flatten();
                members.extend(added.map(|&f| own_name(&self.cx.module.functions[f].name).to_owned()));
            }
        }
        // A function that was replaced is there once.
        let mut seen = std::collections::BTreeSet::new();
        members.retain(|member| seen.insert(member.clone()));
        Some(members)
    }
}
