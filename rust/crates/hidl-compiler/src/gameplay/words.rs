//! Where a script gives one of a few known names, such as the tag in `world.query(coin)`. There the name
//! stands for itself, as in a scene, unless the script has something of its own by that name.
use super::schema::{D2, D3, MemberKind, Param};
use hidl_syntax::{Ast, NodeId, NodeKind as N, layouts::nearest};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::OnceLock,
};

type Values = &'static [&'static str];

/// What can stand in one place: names of the project, or one of these.
#[derive(Clone, Copy)]
pub(crate) struct Kind {
    pub ty: &'static str,
    pub values: Values,
    /// What has the field the name is compared with or written into, `enemy` in `enemy.kind == chasing`.
    pub of: Option<NodeId>,
}

impl Kind {
    pub fn of(ty: &'static str, values: Values) -> Option<Self> {
        // Whether it can also be `null` says nothing about the names.
        let ty = ty.trim_end_matches('?');
        matches!(ty, "choice" | "tag" | "tags" | "layer" | "layers" | "action" | "component").then_some(Self { ty, values, of: None })
    }

    pub fn takes(&self, name: &str) -> bool {
        self.ty != "choice" || self.values.contains(&name)
    }
}

#[derive(Default)]
struct Table {
    fields: BTreeMap<&'static str, Vec<Kind>>,
    /// Those in a group of fields, by its name and theirs. More than one group has a `mode`.
    grouped: BTreeMap<(&'static str, &'static str), Kind>,
    /// The methods of an engine name have it in front, as in `world.query`.
    methods: BTreeMap<String, &'static [Param]>,
    functions: BTreeMap<&'static str, &'static [Param]>,
    /// The functions of a behaviour that the engine calls with such a name.
    calls: BTreeMap<&'static str, &'static [Param]>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Table::default();
        for schema in [&D2, &D3] {
            let calls = schema.calls.iter().filter(|call| call.params.iter().any(|p| Kind::of(p.ty, p.values).is_some()));
            table.calls.extend(calls.map(|call| (call.name, call.params)));
            for group in schema.groups() {
                let kinds = group.members.iter().filter_map(|member| Some((member, Kind::of(member.ty, member.values)?)));
                table.grouped.extend(kinds.map(|(member, kind)| ((group.name, member.name), kind)));
                // Whoever writes `environment.sky = color` is told where the word goes, and not that nobody knows it.
                if let Some(&kind) = table.grouped.get(&(group.name, "mode")) {
                    table.fields.entry(group.name).or_default().push(kind);
                }
            }
            let places = (schema.components.iter().map(|c| ("", c.members)))
                .chain(schema.groups().map(|group| ("", group.members)))
                .chain(schema.shapes.iter().map(|s| ("", s.members)))
                .chain(schema.roots.iter().map(|r| (r.name, r.members)));
            for (root, members) in places {
                for member in members {
                    if member.kind == MemberKind::Method {
                        if member.params.iter().any(|p| Kind::of(p.ty, p.values).is_some()) {
                            let name = if root.is_empty() { member.name.into() } else { format!("{root}.{}", member.name) };
                            table.methods.insert(name, member.params);
                        }
                    } else if let Some(kind) = Kind::of(member.ty, member.values) {
                        table.fields.entry(member.name).or_default().push(kind);
                    }
                }
            }
            let named = schema.functions.iter().filter(|f| f.params.iter().any(|p| Kind::of(p.ty, p.values).is_some()));
            table.functions.extend(named.map(|function| (function.name, function.params)));
        }
        table
    })
}

/// What can stand in the field that the member `id` names: in the one of a group, or else in any with that name.
fn kinds_of(ast: &Ast, id: NodeId) -> Option<Vec<Kind>> {
    let text = |id: NodeId| ast.nodes[id].name.and_then(|name| name.text(ast.source()));
    let of = *ast.nodes[id].children.first()?;
    let field = text(id)?;
    let group = text(of).filter(|_| ast.nodes[of].kind == N::Member);
    let grouped = group.and_then(|group| table().grouped.get(&(group, field))).map(std::slice::from_ref);
    let kinds = grouped.or_else(|| table().fields.get(field).map(Vec::as_slice))?;
    Some(kinds.iter().map(|&kind| Kind { of: Some(of), ..kind }).collect())
}

/// Whether the field that the member `id` names could take `name` as far as [`words`] knows, which says nothing then.
pub(crate) fn takes(ast: &Ast, id: NodeId, name: &str) -> bool {
    kinds_of(ast, id).is_some_and(|kinds| kinds.iter().any(|kind| kind.takes(name)))
}

/// Whether the file has a behaviour or a test in a scene, so that it is about the world of the engine.
pub(crate) fn is_game(ast: &Ast) -> bool {
    ast.nodes[ast.root].children.iter().any(|&id| ast.is_behaviour(id))
}

/// The names in a part of a behaviour that can stand for themselves.
pub fn in_part(ast: &Ast) -> Vec<NodeId> {
    places(ast).into_keys().collect()
}

/// The same with what has to stand there, in a script as well as in a part of one.
pub(crate) fn everywhere(ast: &Ast) -> BTreeMap<NodeId, Kind> {
    places(ast)
}

/// The names in the file that can stand for themselves, with what has to stand there. One that is
/// not among the values of a choice is here too, so that it is reported as that and not as an unknown name.
pub(crate) fn words(ast: &Ast) -> BTreeMap<NodeId, Kind> {
    if is_game(ast) { places(ast) } else { BTreeMap::new() }
}

fn places(ast: &Ast) -> BTreeMap<NodeId, Kind> {
    let text = |span: Option<hidl_syntax::Span>| span.and_then(|s| s.text(ast.source())).unwrap_or("");
    let mut words = BTreeMap::new();
    let mut take = |id: NodeId, kinds: &[Kind]| {
        let mut todo = vec![id];
        while let Some(id) = todo.pop() {
            let node = &ast.nodes[id];
            match node.kind {
                N::Name => {
                    let name = text(Some(node.span));
                    // Of those that don't take it, the one that has a name like it was meant.
                    let near = || kinds.iter().find(|kind| nearest(name, kind.values.iter().copied()).is_some());
                    if let Some(&kind) = kinds.iter().find(|kind| kind.takes(name)).or_else(near).or(kinds.first()) {
                        words.insert(id, kind);
                    }
                }
                N::Group | N::List => todo.extend(&node.children),
                N::Conditional => todo.extend(&node.children[1..]),
                _ => {}
            }
        }
    };
    // What the engine hands to a function, by the name it has there, such as the `state` of `func on_ragdoll(state)`.
    let mut handed = vec![];
    for node in ast.nodes.iter().filter(|node| node.kind == N::Function) {
        let Some(params) = table().calls.get(text(node.name)) else { continue };
        let own = node.children.iter().map(|&id| &ast.nodes[id]).filter(|child| child.kind == N::Parameter);
        // One of the script's own by that name hides it.
        let hidden = |name: &str| {
            let makes = |n: &&hidl_syntax::Node| matches!(n.kind, N::Let | N::Var | N::Const | N::Parameter) && text(n.name) == name;
            ast.nodes.iter().filter(|n| node.span.start <= n.span.start && n.span.end <= node.span.end).filter(makes).count() > 1
        };
        for (own, param) in own.zip(*params) {
            let kind = Kind::of(param.ty, param.values).filter(|_| !hidden(text(own.name)));
            handed.extend(kind.map(|kind| (node.span, text(own.name), kind)));
        }
    }
    for node in &ast.nodes {
        let c = &node.children;
        let field = |id: NodeId| {
            let node = &ast.nodes[id];
            if node.kind == N::Name {
                let is = |(whole, name, _): &&(hidl_syntax::Span, &str, Kind)| {
                    *name == text(Some(node.span)) && whole.start <= node.span.start && node.span.end <= whole.end
                };
                return handed.iter().find(is).map(|&(.., kind)| vec![kind]);
            }
            // `this.layer` is a field of the script's own.
            node.children.first().filter(|&&of| node.kind == N::Member && text(Some(ast.nodes[of].span)) != "this")?;
            kinds_of(ast, id)
        };
        match node.kind {
            N::Assignment | N::Binary if c.len() >= 2 => {
                let compared = matches!(text(node.operator), "==" | "!=" | "in");
                if node.kind == N::Binary && !compared {
                    continue;
                }
                for (field_at, value) in [(c[0], c[1]), (c[1], c[0])] {
                    if let Some(kinds) = field(field_at) {
                        take(value, &kinds);
                        break;
                    }
                }
            }
            N::Call if matches!(ast.nodes[c[0]].kind, N::Member | N::Name) => {
                let callee = &ast.nodes[c[0]];
                let methods = &table().methods;
                let whole = text(Some(callee.span));
                let params = match callee.kind {
                    N::Member => methods.get(whole).or_else(|| methods.get(text(callee.name))),
                    // One of the script's own takes what it says.
                    _ => table().functions.get(whole).filter(|_| {
                        !ast.nodes.iter().any(|node| node.kind == N::Function && text(node.name) == whole)
                    }),
                };
                let Some(params) = params else { continue };
                for (index, &argument) in c[1..].iter().enumerate() {
                    let argument_node = &ast.nodes[argument];
                    let (name, value) = match argument_node.kind {
                        N::Argument => (argument_node.name, argument_node.children.last().copied()),
                        _ => (None, Some(argument)),
                    };
                    let param = match name {
                        Some(_) => params.iter().find(|p| p.name == text(name)),
                        None => params.get(index),
                    };
                    if let (Some(value), Some(kind)) = (value, param.and_then(|p| Kind::of(p.ty, p.values))) {
                        take(value, &[kind]);
                    }
                }
            }
            _ => {}
        }
    }
    words
}

/// Whose a field is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holder {
    Engine,
    /// A class or a struct of the script. Its fields hold what the script says, whatever the engine calls its own.
    Script,
    Unknown,
}

/// What is known around a place in a script.
pub(crate) struct Around<'a> {
    /// The type of the name that starts at a byte, and `None` if the script has no such name.
    pub typed: &'a dyn Fn(usize) -> Option<Option<String>>,
    /// What the engine puts there, `me` and `scene` with their parts.
    pub world: Option<&'a super::World>,
}

/// Whose the fields of `of` are.
pub(crate) fn holder(ast: &Ast, of: NodeId, around: &Around<'_>) -> Holder {
    let node = &ast.nodes[of];
    // The names a script doesn't have are of the engine.
    if node.kind == N::Name && (around.typed)(node.span.start).is_none() {
        return Holder::Engine;
    }
    let Some(ty) = type_of_value(ast, of, around) else { return Holder::Unknown };
    let ty = ty.trim_end_matches('?');
    let of_engine = [&D2, &D3].iter().any(|schema| schema.shape(ty).is_some() || schema.root(ty).is_some());
    match ty.starts_with(char::is_uppercase) {
        _ if of_engine => Holder::Engine,
        true => Holder::Script,
        false => Holder::Unknown,
    }
}

/// The type of a value, as far as the file says it itself.
fn type_of_value(ast: &Ast, id: NodeId, around: &Around<'_>) -> Option<String> {
    let text = |span: Option<hidl_syntax::Span>| span.and_then(|s| s.text(ast.source())).unwrap_or("");
    let node = &ast.nodes[id];
    match node.kind {
        N::Group => type_of_value(ast, *node.children.first()?, around),
        N::Name => (around.typed)(node.span.start)?.or_else(|| {
            let name = text(Some(node.span));
            let is_it = |id: &NodeId| ast.nodes[*id].span.start < node.span.start && text(ast.nodes[*id].name) == name;
            declared_type(ast, (0..ast.nodes.len()).filter(is_it).last()?)
        }),
        N::Member if text(Some(ast.nodes[*node.children.first()?].span)) == "this" => {
            let is_around = |class: &&hidl_syntax::Node| class.kind == N::Class && class.span.start <= node.span.start && node.span.end <= class.span.end;
            let class = ast.nodes.iter().filter(is_around).last()?;
            declared_type(ast, *class.children.iter().find(|&&child| text(ast.nodes[child].name) == text(node.name))?)
        }
        // A component, or a behaviour of the script. Their names are known where the engine puts them.
        N::Member => {
            let place = place(ast, id, around)?;
            Some(place.ty.clone()).filter(|ty| !place.open && !ty.is_empty())
        }
        N::Index => {
            let whole = type_of_value(ast, *node.children.first()?, around)?;
            let inside = whole.trim_end_matches('?').strip_suffix('>')?;
            let item = inside.strip_prefix("list<").or_else(|| inside.strip_prefix("map<")?.split_once(',').map(|(_, item)| item));
            Some(item?.trim().to_owned())
        }
        // `Enemy()` makes an `Enemy`.
        N::Call => {
            let name = text(Some(ast.nodes[*node.children.first()?].span));
            name.starts_with(char::is_uppercase).then(|| name.to_owned())
        }
        _ => None,
    }
}

/// What `me.look` or `scene.Boss.body` leads to.
fn place<'a>(ast: &Ast, id: NodeId, around: &Around<'a>) -> Option<&'a super::Place> {
    let node = &ast.nodes[id];
    match node.kind {
        N::Name if (around.typed)(node.span.start).is_none() => around.world?.get(node.span.text(ast.source())?),
        N::Member => place(ast, *node.children.first()?, around)?.children.get(node.name?.text(ast.source())?),
        _ => None,
    }
}

/// The type a declaration is written with, or that of what it begins with if that says it.
fn declared_type(ast: &Ast, id: NodeId) -> Option<String> {
    let node = &ast.nodes[id];
    if !matches!(node.kind, N::Let | N::Var | N::Const | N::Field | N::Parameter) {
        return None;
    }
    let written = super::type_of(ast, id).map(Cow::into_owned);
    written.or_else(|| {
        let value = node.children.last().filter(|&&value| ast.nodes[value].kind == N::Call)?;
        type_of_value(ast, *value, &Around { typed: &|_| None, world: None })
    })
}
