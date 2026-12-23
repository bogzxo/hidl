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
                None if self.is_inherited(id, name) => {
                    let class = self.spelled(receiver);
                    return self.refuse(
                        at,
                        format!(
                            "{class} has no '{name}' of its own. What a class takes over from the class it builds on \
                             does not run yet."
                        ),
                    );
                }
                None => return Ok(()),
            },
            Type::Enum(_) => vec![],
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
        if let Some(reason) = self.not_run(name) {
            message.push_str(reason);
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

    /// Whether only a class that `id` builds on has `name`.
    fn is_inherited(&self, id: u32, name: &str) -> bool {
        let files = &self.cx.res.files;
        let Some((&start, _)) = self.cx.class_ids.iter().find(|(_, class)| **class == id) else { return false };
        let has = |(file, node): (usize, usize)| {
            let nodes = &files[file].ast.nodes;
            let named = |c: &usize| nodes[*c].name.and_then(|s| s.text(files[file].source)) == Some(name);
            nodes[node].children.iter().any(|c| nodes[*c].kind != N::Parameter && named(c))
        };
        // The class with the name of the first base that is one.
        let base = |(file, node): (usize, usize)| {
            let nodes = &files[file].ast.nodes;
            let bases = nodes[node].children.iter().filter(|&&c| nodes[c].kind == N::Type);
            let names: Vec<_> = bases.filter_map(|&c| nodes[c].span.text(files[file].source)).collect();
            files.iter().enumerate().find_map(|(at, file)| {
                let mut classes = file.ast.nodes.iter().enumerate().filter(|(_, n)| n.kind == N::Class);
                classes.find_map(|(id, n)| {
                    let own = n.name.and_then(|s| s.text(file.source))?;
                    names.iter().any(|name| name.split(['<', '(']).next() == Some(own)).then_some((at, id))
                })
            })
        };
        let mut seen = vec![start];
        while !has(seen[seen.len() - 1]) {
            match base(seen[seen.len() - 1]) {
                Some(next) if !seen.contains(&next) => seen.push(next),
                _ => return false,
            }
        }
        seen.len() > 1
    }

    /// Why `name` is not there although a declaration has it: what an `extend`
    /// adds and computed members are parsed, but only classes run the former
    /// and nothing runs the latter yet.
    fn not_run(&self, name: &str) -> Option<&'static str> {
        self.cx.res.files.iter().find_map(|file| {
            let nodes = &file.ast.nodes;
            nodes.iter().find_map(|node| {
                node.children.iter().find_map(|&child| {
                    let named = nodes[child].name.and_then(|s| s.text(file.source)) == Some(name);
                    match (node.kind, nodes[child].kind) {
                        _ if !named => None,
                        (N::Shape | N::Class | N::Extend, N::Computed) => {
                            Some(" Computed members do not run yet.")
                        }
                        (N::Extend, N::Function) => Some(" 'extend' adds members to classes only."),
                        _ => None,
                    }
                })
            })
        })
    }
}
