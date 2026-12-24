//! A function and the ones that take its place, or that an interface asks for: one name in several classes.
use super::*;
use hidl_syntax::{NodeId, NodeKind as N};
use semantic::Symbol;

/// A class or an interface with a function of the name, or between two that have one.
struct Class<'a> {
    name: &'a str,
    bases: Vec<&'a str>,
    symbol: Option<Symbol>,
}

/// The last part of a type's name.
fn simple(ty: &str) -> &str {
    let path = ty.split(['<', '(']).next().unwrap_or("");
    path.rsplit('.').next().unwrap_or("").trim()
}

impl Analysis {
    /// `symbol`, and the functions of other classes that have to be called the same.
    pub(super) fn family(&self, symbol: Symbol) -> Vec<Symbol> {
        if !matches!(symbol.kind, N::Function | N::Computed) {
            return vec![symbol];
        }
        let mut classes = vec![];
        for &file in self.workspace.files(&self.db).values() {
            if queries::is_document(file.path(&self.db)) {
                continue;
            }
            let ast = &queries::parse(&self.db, file).ast;
            let text = |id: NodeId| ast.nodes[id].span.text(ast.source()).unwrap_or("");
            for &id in &ast.nodes[ast.root].children {
                let node = &ast.nodes[id];
                if !matches!(node.kind, N::Class | N::Interface) {
                    continue;
                }
                let of = |kind: N| {
                    let children = node.children.iter().copied();
                    children.filter(move |&child| ast.nodes[child].kind == kind)
                };
                let named = |span: Option<Span>| span.and_then(|span| span.text(ast.source()));
                let function = of(N::Function)
                    .find(|&function| named(ast.nodes[function].name) == Some(&symbol.name));
                classes.push(Class {
                    name: named(node.name).unwrap_or(""),
                    bases: of(N::Type).map(|ty| simple(text(ty))).collect(),
                    symbol: function.and_then(|function| {
                        let span = ast.nodes[function].name?;
                        Some(Symbol::new(file, ast, function, span))
                    }),
                });
            }
        }
        let same = |one: &Symbol| one.file == symbol.file && one.span == symbol.span;
        let is_own = |class: &Class| class.symbol.as_ref().is_some_and(same);
        let Some(own) = classes.iter().position(is_own) else {
            return vec![symbol];
        };
        let mut named: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, class) in classes.iter().enumerate() {
            named.entry(class.name).or_default().push(at);
        }
        let below: Vec<BTreeSet<usize>> = (0..classes.len())
            .map(|class| {
                let mut found = BTreeSet::new();
                let mut left = vec![class];
                while let Some(at) = left.pop() {
                    let bases = classes[at].bases.iter().filter_map(|base| named.get(base));
                    left.extend(bases.flatten().copied().filter(|&base| found.insert(base)));
                }
                found
            })
            .collect();
        let mut family = BTreeSet::from([own]);
        let mut left = vec![own];
        while let Some(at) = left.pop() {
            for (other, class) in classes.iter().enumerate() {
                let related = below[at].contains(&other) || below[other].contains(&at);
                if related && class.symbol.is_some() && family.insert(other) {
                    left.push(other);
                }
            }
        }
        family
            .into_iter()
            .filter_map(|at| classes[at].symbol.clone())
            .collect()
    }
}
