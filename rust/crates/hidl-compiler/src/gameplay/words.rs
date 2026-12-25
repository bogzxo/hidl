//! Where a script gives one of a few known names, such as the tag in `world.query(coin)`. There the name
//! stands for itself, as in a scene, unless the script has something of its own by that name.
use super::schema::{D2, D3, MemberKind, Param};
use hidl_syntax::{Ast, NodeId, NodeKind as N};
use std::{
    collections::BTreeMap,
    sync::OnceLock,
};

type Values = &'static [&'static str];

/// What can stand in one place: names of the project, or one of these.
#[derive(Clone, Copy)]
pub(crate) struct Kind {
    pub ty: &'static str,
    pub values: Values,
}

impl Kind {
    fn of(ty: &'static str, values: Values) -> Option<Self> {
        matches!(ty.trim_end_matches('?'), "choice" | "tag" | "layer" | "layers" | "action").then_some(Self { ty, values })
    }

    pub fn takes(&self, name: &str) -> bool {
        self.ty != "choice" || self.values.contains(&name)
    }
}

#[derive(Default)]
struct Table {
    fields: BTreeMap<&'static str, Vec<Kind>>,
    /// The methods of an engine name have it in front, as in `world.query`.
    methods: BTreeMap<String, &'static [Param]>,
    functions: BTreeMap<&'static str, &'static [Param]>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Table::default();
        for schema in [&D2, &D3] {
            let places = (schema.components.iter().map(|c| ("", c.members)))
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

/// Whether the file has a behaviour, so that it is about the world of the engine.
pub(crate) fn is_game(ast: &Ast) -> bool {
    let word = |id: NodeId| ast.nodes[id].operator?.text(ast.source());
    ast.nodes[ast.root].children.iter().any(|&id| word(id) == Some("behaviour"))
}

/// The names in a part of a behaviour that can stand for themselves.
pub fn in_part(ast: &Ast) -> Vec<NodeId> {
    places(ast).into_keys().collect()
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
                    let takes = |kind: &&Kind| kind.takes(text(Some(node.span)));
                    if let Some(&kind) = kinds.iter().find(takes).or(kinds.first()) {
                        words.insert(id, kind);
                    }
                }
                N::Group | N::List => todo.extend(&node.children),
                N::Conditional => todo.extend(&node.children[1..]),
                _ => {}
            }
        }
    };
    for node in &ast.nodes {
        let c = &node.children;
        let field = |id: NodeId| {
            let node = &ast.nodes[id];
            // `this.layer` is a field of the script's own.
            let of_engine = node.kind == N::Member && text(Some(ast.nodes[node.children[0]].span)) != "this";
            of_engine.then(|| table().fields.get(text(node.name))).flatten()
        };
        match node.kind {
            N::Assignment | N::Binary if c.len() >= 2 => {
                let compared = matches!(text(node.operator), "==" | "!=" | "in");
                if node.kind == N::Binary && !compared {
                    continue;
                }
                for (field_at, value) in [(c[0], c[1]), (c[1], c[0])] {
                    if let Some(kinds) = field(field_at) {
                        take(value, kinds);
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
