//! Members of values whose type is known. Under checked typing a name that no
//! value of the type has is an error here, and not a fault once the line runs.
//! For what a class or a behaviour declares that is so in every typing, because
//! writing to a misspelled field would quietly make a new one.
use super::{structs::own_name, *};
use crate::gameplay::{Finding, schema::MemberKind};
use hidl_syntax::Node;

/// What other languages call a member, for names too far from it to be a typo.
const OTHER_NAMES: [(&str, &str); 9] = [
    ("remove_at", "remove"),
    ("delete", "remove"),
    ("erase", "remove"),
    ("add", "push"),
    ("append", "push"),
    ("push_back", "push"),
    ("pop_back", "pop"),
    ("size", "length"),
    ("count", "length"),
];

impl Body<'_, '_, '_> {
    /// Refuse the member `n` names if no value of type `receiver` has it.
    /// A type whose members are not all known here accepts every name.
    pub(super) fn known_member(&mut self, receiver: Type, n: &Node) -> Result<()> {
        let source = self.file.source;
        let Some((at, name)) = n.name.and_then(|at| Some((at, at.text(source)?))) else {
            return Ok(());
        };
        if !self.typed() && !matches!(receiver, Type::Class(_)) {
            return Ok(());
        }
        let owned = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        let lanes = |count: usize| {
            let letters = &["x", "y", "z", "w"][..count];
            let swizzle = (1..=4).contains(&name.len())
                && name.chars().all(|c| letters.contains(&c.to_string().as_str()));
            (swizzle, owned(letters))
        };
        let members: Vec<String> = match receiver {
            Type::List(_) => owned(&["length", "len", "push", "pop", "remove", "map", "filter"]),
            Type::Str | Type::Buffer(_) => owned(&["length", "len"]),
            Type::Task => owned(&["done", "cancel", "detach", "deliver_after"]),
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
                letters.extend(owned(&["length", "len"]));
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
            Type::Class(id) => match self.class_members(id) {
                Some(members) => members,
                None => return Ok(()),
            },
            Type::Enum(_) => vec![],
            Type::Map(..) => {
                let map = self.file.ast.nodes[n.children[0]].span;
                let map = map.text(self.file.source).unwrap_or("map");
                let message = format!(
                    "A map has no members. {map}[\"{name}\"] reads what stands at a key, and core.map.keys({map}).length counts them."
                );
                return self.refuse(at, message);
            }
            _ => return Ok(()),
        };
        if members.iter().any(|member| member == name) {
            return Ok(());
        }

        let candidates = || members.iter().map(String::as_str);
        let suggestion = OTHER_NAMES
            .iter()
            .find(|(other, member)| *other == name && candidates().any(|m| m == *member))
            .map(|(_, member)| (*member).to_owned())
            .or_else(|| crate::names::typo(name, candidates()))
            .or_else(|| crate::names::longer(name, candidates()));
        let mut message = format!("{} has no member '{name}'.", self.spelled(receiver));
        if let Some(class) = self.has_static(receiver, name) {
            message = format!("'{name}' is a static member. Write `{class}.{name}`.");
        } else if matches!(receiver, Type::Enum(_)) {
            message.push_str(" 'match' reads what a case holds.");
        } else if let Some(member) = &suggestion {
            message.push_str(&format!(" Did you mean '{member}'?"));
        } else if let Some((last, rest)) = members.split_last()
            && members.len() <= 8
        {
            message.push_str(&match rest {
                [] => format!(" It has {last}."),
                _ => format!(" It has {} and {last}.", rest.join(", ")),
            });
        }
        self.cx.suggestion = suggestion;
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
        if written && member.is_shown() {
            return self.refuse(at, format!("'{name}' can only be read."));
        }
        Ok(())
    }

    /// Everything an instance of the class has, or `None` if the host can add to what its declaration lists.
    fn class_members(&self, id: u32) -> Option<Vec<String>> {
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
                    N::Parameter if behaviour => {
                        members.extend(nodes[child].name.and_then(|s| s.text(source.source)));
                    }
                    N::Type | N::Parameter | N::TypeParameter | N::Annotation => {}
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
