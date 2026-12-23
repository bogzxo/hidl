//! What strict mode asks for before a member of a `T?` is read: a check for `null` that the reading can't
//! get past. Follows the branches of a function for its parameters and local names.
use hidl_syntax::{Ast, NodeId, NodeKind as N, TokenKind};
use std::collections::BTreeMap;

/// Of a name in sight.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Known {
    /// Whether its type ends in `?`.
    nullable: bool,
    /// Whether it can be `null` here.
    maybe: bool,
}

type State = BTreeMap<String, Known>;

struct Walk<'a> {
    ast: &'a Ast,
    state: State,
    /// How many functions the walk is in.
    functions: usize,
    found: Vec<(NodeId, String)>,
}

/// The members that are read of a name that may be `null` there, and that name.
pub(crate) fn unchecked(ast: &Ast) -> Vec<(NodeId, String)> {
    let mut walk = Walk {
        ast,
        state: State::new(),
        functions: 0,
        found: vec![],
    };
    walk.visit(ast.root);
    walk.found
}

impl Walk<'_> {
    fn text(&self, id: NodeId) -> &str {
        let span = self.ast.nodes[id].span;
        span.text(self.ast.source()).unwrap_or("").trim()
    }

    fn operator(&self, id: NodeId) -> &str {
        let span = self.ast.nodes[id].operator;
        span.and_then(|s| s.text(self.ast.source())).unwrap_or("")
    }

    fn name(&self, id: NodeId) -> Option<String> {
        self.ast.nodes[id]
            .name?
            .text(self.ast.source())
            .map(Into::into)
    }

    /// Declares the name of `id`, by the type that stands there.
    fn declare(&mut self, id: NodeId) {
        let children = &self.ast.nodes[id].children;
        let ty = children
            .iter()
            .find(|&&c| self.ast.nodes[c].kind == N::Type);
        let nullable = ty.is_some_and(|&ty| self.text(ty).ends_with('?'));
        if let Some(name) = self.name(id) {
            let maybe = nullable;
            self.state.insert(name, Known { nullable, maybe });
        }
    }

    /// Visits `id`, whose declarations end with it.
    fn scope(&mut self, id: NodeId, visit: impl FnOnce(&mut Self)) {
        let before = self.state.clone();
        visit(self);
        let declared = |n: &hidl_syntax::Node| {
            matches!(n.kind, N::Let | N::Var | N::Const | N::Parameter | N::For)
                || n.kind == N::Lambda && n.name.is_some()
        };
        let own: Vec<_> = self.ast.nodes[id].children.iter().copied().collect();
        for id in own
            .into_iter()
            .chain([id])
            .filter(|&c| declared(&self.ast.nodes[c]))
        {
            for name in self.names(id) {
                match before.get(&name) {
                    Some(&known) => self.state.insert(name, known),
                    None => self.state.remove(&name),
                };
            }
        }
    }

    /// The names a declaration makes.
    fn names(&self, id: NodeId) -> Vec<String> {
        let node = &self.ast.nodes[id];
        let pattern = node
            .children
            .iter()
            .find(|&&c| self.ast.nodes[c].kind == N::Pattern);
        let Some(&pattern) = pattern else {
            return self.name(id).into_iter().collect();
        };
        let words = self.ast.tokens_in(self.ast.nodes[pattern].span).iter();
        words
            .filter(|t| t.kind == TokenKind::Word)
            .filter_map(|t| t.span.text(self.ast.source()).map(Into::into))
            .collect()
    }

    /// The names that aren't `null` if `condition` came out as `truth`.
    fn sure(&self, condition: NodeId, truth: bool) -> Vec<String> {
        let c = &self.ast.nodes[condition].children;
        match (self.ast.nodes[condition].kind, self.operator(condition)) {
            (N::Group, _) => self.sure(c[0], truth),
            (N::Unary, "!") => self.sure(c[0], !truth),
            (N::Binary, "&&") if truth => [self.sure(c[0], true), self.sure(c[1], true)].concat(),
            (N::Binary, "||") if !truth => {
                [self.sure(c[0], false), self.sure(c[1], false)].concat()
            }
            (N::Binary, op @ ("!=" | "==")) if (op == "!=") == truth => match [c[0], c[1]] {
                [name, null] | [null, name]
                    if self.text(null) == "null" && self.ast.nodes[name].kind == N::Name =>
                {
                    vec![self.text(name).to_owned()]
                }
                _ => vec![],
            },
            _ => vec![],
        }
    }

    fn narrow(&mut self, names: Vec<String>) {
        for name in names {
            if let Some(known) = self.state.get_mut(&name) {
                known.maybe = false;
            }
        }
    }

    /// Whether nothing after this statement runs.
    fn leaves(&self, id: NodeId) -> bool {
        let node = &self.ast.nodes[id];
        match node.kind {
            N::Return | N::Break | N::Continue => true,
            N::Block => node.children.last().is_some_and(|&last| self.leaves(last)),
            N::If => node.children.len() == 3 && node.children[1..].iter().all(|&b| self.leaves(b)),
            _ => false,
        }
    }

    /// Whether `value` is something, whatever happens.
    fn is_something(&self, value: NodeId) -> bool {
        let node = &self.ast.nodes[value];
        match node.kind {
            N::Literal => self.text(value) != "null",
            N::Interpolation | N::Object | N::Construction | N::List | N::Lambda => true,
            N::Name => self
                .state
                .get(self.text(value))
                .is_some_and(|known| known.nullable && !known.maybe),
            // A class makes an instance.
            N::Call => self
                .text(value)
                .starts_with(|c: char| c.is_ascii_uppercase()),
            _ => false,
        }
    }

    /// Reads the ways that part at `condition`, and goes on with what holds after both.
    fn branches(&mut self, condition: NodeId, ways: [Option<NodeId>; 2]) {
        self.visit(condition);
        let before = self.state.clone();
        let mut after: Option<State> = None;
        for (way, truth) in ways.into_iter().zip([true, false]) {
            self.state.clone_from(&before);
            self.narrow(self.sure(condition, truth));
            if let Some(way) = way {
                self.visit(way);
                if self.leaves(way) {
                    continue;
                }
            }
            let Some(after) = &mut after else {
                after = Some(self.state.clone());
                continue;
            };
            for (name, known) in after {
                known.maybe |= self.state.get(name).is_some_and(|other| other.maybe);
            }
        }
        self.state = after.unwrap_or(before);
    }

    /// Visits a body that may run again after what it did.
    fn again(&mut self, body: &[NodeId]) {
        for &id in body {
            let span = self.ast.nodes[id].span;
            for node in &self.ast.nodes {
                if node.kind == N::Assignment
                    && span.start <= node.span.start
                    && node.span.end <= span.end
                    && !self.is_something(node.children[1])
                {
                    let name = self.text(node.children[0]).to_owned();
                    if let Some(known) = self.state.get_mut(&name) {
                        known.maybe = known.nullable;
                    }
                }
            }
        }
    }

    fn visit(&mut self, id: NodeId) {
        let ast = self.ast;
        let node = &ast.nodes[id];
        let c = &node.children;
        match node.kind {
            N::Member => {
                self.visit(c[0]);
                if ast.nodes[c[0]].kind == N::Name && self.operator(id) != "?." {
                    let name = self.text(c[0]).to_owned();
                    if self.state.get(&name).is_some_and(|known| known.maybe) {
                        self.found.push((id, name));
                    }
                }
            }
            N::Let | N::Var | N::Const | N::Parameter => {
                self.all(c);
                self.declare(id);
                if c.iter().any(|&c| ast.nodes[c].kind == N::Pattern) {
                    for name in self.names(id) {
                        let (nullable, maybe) = (false, false);
                        self.state.insert(name, Known { nullable, maybe });
                    }
                } else if let Some(&value) = c.last()
                    && node.kind != N::Parameter
                    // Any function can write to a field.
                    && self.functions > 0
                    && self.is_something(value)
                {
                    self.narrow(self.names(id));
                }
            }
            N::Assignment if c.len() == 2 && self.operator(id) == "=" => {
                self.all(c);
                let name = self.text(c[0]).to_owned();
                let something = self.is_something(c[1]);
                if let Some(known) = self.state.get_mut(&name) {
                    known.maybe = known.nullable && !something;
                }
            }
            N::If | N::Conditional if c.len() >= 2 => {
                self.branches(c[0], [Some(c[1]), c.get(2).copied()]);
            }
            N::Binary if matches!(self.operator(id), "&&" | "||") => {
                self.visit(c[0]);
                let before = self.state.clone();
                self.narrow(self.sure(c[0], self.operator(id) == "&&"));
                self.visit(c[1]);
                self.state = before;
            }
            N::Switch if !c.is_empty() => {
                self.visit(c[0]);
                let before = self.state.clone();
                for &arm in &c[1..] {
                    self.visit(arm);
                    let caught = self.text(arm).strip_prefix("null");
                    if caught.is_some_and(|rest| rest.trim_start().starts_with("=>")) {
                        self.narrow(vec![self.text(c[0]).to_owned()]);
                    }
                }
                self.state = before;
            }
            N::While if c.len() == 2 => {
                self.again(&c[1..]);
                self.visit(c[0]);
                let before = self.state.clone();
                self.narrow(self.sure(c[0], true));
                self.visit(c[1]);
                self.state = before;
                // A `break` gets out without the condition.
                let body = ast.nodes[c[1]].span;
                let breaks = ast.nodes.iter().any(|n| {
                    n.kind == N::Break && body.start <= n.span.start && n.span.end <= body.end
                });
                if !breaks {
                    self.narrow(self.sure(c[0], false));
                }
            }
            N::For if c.len() >= 2 => self.scope(id, |walk| {
                walk.visit(c[1]);
                walk.again(&c[2..]);
                for name in walk.names(id) {
                    let (nullable, maybe) = (false, false);
                    walk.state.insert(name, Known { nullable, maybe });
                }
                let before = walk.state.clone();
                walk.all(&c[2..]);
                walk.state = before;
            }),
            N::Function | N::Lambda | N::Handler | N::Class => self.scope(id, |walk| {
                let before = walk.state.clone();
                if let (N::Lambda, Some(name)) = (node.kind, walk.name(id)) {
                    let (nullable, maybe) = (false, false);
                    walk.state.insert(name, Known { nullable, maybe });
                }
                let function = usize::from(node.kind != N::Class);
                walk.functions += function;
                walk.all(c);
                walk.functions -= function;
                walk.state = before;
            }),
            N::Block | N::Arm => self.scope(id, |walk| walk.all(c)),
            _ => self.all(c),
        }
    }

    fn all(&mut self, ids: &[NodeId]) {
        for &id in ids {
            self.visit(id);
        }
    }
}
