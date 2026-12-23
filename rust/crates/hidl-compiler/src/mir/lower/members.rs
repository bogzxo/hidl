//! Members of values whose type is known. Under checked typing a name that no
//! value of the type has is an error here, and not a fault once the line runs.
//! For what a class or a behaviour declares that is so in every typing, because
//! writing to a misspelled field would quietly make a new one.
use super::*;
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
                shape.fields.iter().map(|field| field.name.clone()).collect()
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
            .or_else(|| crate::names::typo(name, candidates()));
        let mut message = format!("{} has no member '{name}'.", self.spelled(receiver));
        if matches!(receiver, Type::Enum(_)) {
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

    /// Everything an instance of the class has, or `None` if a subclass, a base
    /// or the host can add to what its declaration lists.
    fn class_members(&self, id: u32) -> Option<Vec<String>> {
        // The parameters of a behaviour are fields.
        let behaviour = self.cx.behaviours.contains(&id);
        if !behaviour && !self.cx.items.classes.contains(&id) {
            return None;
        }
        let &(file, node) = self.cx.class_ids.iter().find(|(_, class)| **class == id)?.0;
        let source = &self.cx.res.files[file];
        let nodes = &source.ast.nodes;
        let mut members = Vec::new();
        for &child in &nodes[node].children {
            match nodes[child].kind {
                N::Type if !behaviour => return None,
                N::Parameter if behaviour => {
                    members.extend(nodes[child].name.and_then(|s| s.text(source.source)));
                }
                N::Type | N::Parameter | N::TypeParameter | N::Annotation | N::Computed => {}
                // A hook is for the host.
                N::Function if nodes[child].operator.and_then(|s| s.text(source.source)) == Some("on") => {}
                _ => members.extend(nodes[child].name.and_then(|s| s.text(source.source))),
            }
        }
        let mut members: Vec<String> = members.into_iter().map(str::to_owned).collect();
        for (function, class) in &self.cx.class_fn_to_id {
            if *class == id {
                let added = self.cx.extensions.get(function).into_iter().flatten();
                members.extend(added.map(|&f| self.cx.module.functions[f].name.clone()));
            }
        }
        Some(members)
    }

    /// Whether class `id` builds on class `base`, also through others.
    pub(super) fn builds_on(&self, id: u32, base: u32) -> bool {
        let files = &self.cx.res.files;
        let name = |id: u32| self.cx.module.classes[id as usize].name.as_str();
        let mut seen = std::collections::BTreeSet::new();
        let mut todo = vec![name(id)];
        while let Some(class) = todo.pop() {
            if !seen.insert(class) {
                continue;
            }
            if class == name(base) {
                return true;
            }
            for file in files {
                let nodes = &file.ast.nodes;
                let same = |n: &&hidl_syntax::Node| {
                    n.kind == N::Class && n.name.and_then(|s| s.text(file.source)) == Some(class)
                };
                for class in nodes.iter().filter(same) {
                    let bases = class.children.iter().filter(|&&c| nodes[c].kind == N::Type);
                    let names = bases.filter_map(|&c| nodes[c].span.text(file.source)?.split('<').next());
                    todo.extend(names.map(str::trim));
                }
            }
        }
        false
    }
}
