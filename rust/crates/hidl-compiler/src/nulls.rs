//! Where a name or a path like `this.target` or `prices[name]` can't be `null` any more, because the script asked for it or
//! gave it a value. Follows the branches of a function. What the types of these names are is for [`crate::fits`] to know.
use crate::narrow::leaves;
use hidl_syntax::{Ast, NodeId, NodeKind as N, TokenKind};
use std::collections::BTreeMap;

/// The names and paths that were asked for or got a value. They aren't `null` as long as none of these values is.
type State = BTreeMap<String, Vec<NodeId>>;
/// The same for each place that reads one of them.
pub(crate) type Sure = BTreeMap<NodeId, Vec<NodeId>>;

struct Walk<'a> {
    ast: &'a Ast,
    state: State,
    /// How many functions the walk is in.
    functions: usize,
    sure: Sure,
}

pub(crate) fn sure(ast: &Ast) -> Sure {
    // Without a `null` or an item there is nothing to ask for.
    if !ast.source().contains(['?', '[']) && !ast.source().contains("null") {
        return Sure::new();
    }
    let mut walk = Walk { ast, state: State::new(), functions: 0, sure: Sure::new() };
    walk.visit(ast.root);
    walk.sure
}

/// Whether `value` is something, whatever its names are.
pub(crate) fn is_something(ast: &Ast, value: NodeId) -> bool {
    let node = &ast.nodes[value];
    let text = || node.span.text(ast.source()).unwrap_or("").trim();
    match node.kind {
        N::Literal => text() != "null",
        N::Interpolation | N::Object | N::Construction | N::List | N::Lambda => true,
        // A class makes an instance, and `Hero.make()` gives whatever it wants to.
        N::Call => {
            let called = &ast.nodes[node.children[0]];
            let name = called.name.unwrap_or(called.span).text(ast.source()).unwrap_or("");
            name.trim().starts_with(|c: char| c.is_ascii_uppercase())
        }
        _ => false,
    }
}

/// What an `if` or a `while` is made of, without an `@if` that stands in front of it in an editor. The children of all else.
pub(crate) fn parts(ast: &Ast, id: NodeId) -> &[NodeId] {
    let node = &ast.nodes[id];
    let is_note = |&&child: &&NodeId| ast.nodes[child].kind == N::Annotation;
    let notes = match node.kind {
        N::If | N::While => node.children.iter().take_while(is_note).count(),
        _ => 0,
    };
    &node.children[notes..]
}

/// Everything in `id`, with itself.
pub(crate) fn within(ast: &Ast, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    let mut left = vec![id];
    std::iter::from_fn(move || {
        let id = left.pop()?;
        left.extend(&ast.nodes[id].children);
        Some(id)
    })
}

/// Whether `?.` stands in the chain up to `id`, so that nothing behind it is worked out if there is nothing there.
pub(crate) fn is_left_out(ast: &Ast, mut id: NodeId) -> bool {
    loop {
        let node = &ast.nodes[id];
        if !matches!(node.kind, N::Member | N::Index | N::Slice | N::Call) {
            return false;
        }
        if node.operator.and_then(|operator| operator.text(ast.source())) == Some("?.") {
            return true;
        }
        id = node.children[0];
    }
}

/// What is said about a value that may be `null` where it has to be something. `instead` is another way to write it.
pub(crate) fn message(what: &str, instead: Option<String>) -> String {
    let or = instead.map_or_else(String::new, |instead| format!(", or write `{instead}`"));
    let is_path = what.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '?' | '[' | ']' | '"'));
    match is_path {
        true => format!("'{what}' may be null here. Ask `if ({what} != null)` first{or}."),
        false => format!("This may be null here. Give it a name and ask for that first{or}."),
    }
}

/// Whether `path` is `of` or a part of it.
fn is_part(path: &str, of: &str) -> bool {
    path.strip_prefix(of).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
}

/// Whether `path` is an item, `prices[name]`, and `of` is in its key.
fn has_in_key(path: &str, of: &str) -> bool {
    path.match_indices('[').any(|(at, _)| {
        path[at + 1..].strip_prefix(of).is_some_and(|rest| rest.starts_with(['.', '[', ']']))
    })
}

/// The list or the map of an item, `prices` for `prices[name]`.
fn holder(path: &str) -> Option<&str> {
    let mut depth = 0;
    let start = path.strip_suffix(']')?.char_indices().rev().find(|&(_, c)| {
        depth += i32::from(c == ']') - i32::from(c == '[');
        depth < 0
    });
    start.map(|(at, _)| &path[..at])
}

/// Whether `path` is an item of `holder` or a part of one.
fn is_item(path: &str, holder: &str) -> bool {
    path.strip_prefix(holder).is_some_and(|rest| rest.starts_with('['))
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

    fn name(&self, id: NodeId) -> Option<&str> {
        self.ast.nodes[id].name?.text(self.ast.source())
    }

    /// `this.target.body` for `this.target?.body`. Nothing for what isn't made of names.
    fn path(&self, id: NodeId) -> Option<String> {
        let node = &self.ast.nodes[id];
        match node.kind {
            N::Name => Some(self.text(id).to_owned()),
            N::Group if node.children.len() == 1 => self.path(node.children[0]),
            N::Member => {
                let below = node.children[0];
                let mut path = match self.text(below) {
                    "this" => "this".to_owned(),
                    _ => self.path(below)?,
                };
                path.push('.');
                path.push_str(self.name(id)?);
                Some(path)
            }
            N::Index if node.children.len() == 2 => self.item(node.children[0], node.children[1]),
            _ => None,
        }
    }

    /// The path of `of[key]`, if the key is a name, a path or written out.
    fn item(&self, of: NodeId, key: NodeId) -> Option<String> {
        let key = match self.ast.nodes[key].kind {
            N::Literal => self.text(key).to_owned(),
            _ => self.path(key)?,
        };
        Some(format!("{}[{key}]", self.path(of)?))
    }

    /// What was known about `path` and its parts isn't any more, and what was known of items with it as their key neither.
    fn forget(&mut self, path: &str) {
        self.state.retain(|known, _| !is_part(known, path) && !has_in_key(known, path));
    }

    /// `path` is what `value` is from here on.
    fn becomes(&mut self, path: String, value: NodeId) {
        self.forget(&path);
        if let Some(holder) = holder(&path) {
            // Another key may be the same one.
            let items = self.state.iter_mut().filter(|(known, _)| is_item(known, holder));
            items.for_each(|(_, values)| values.push(value));
        }
        self.state.insert(path, vec![value]);
    }

    /// The list or the map that the call at `id` takes something out of, or puts something into in front of the rest.
    fn emptied(&self, id: NodeId) -> Option<String> {
        let &callee = self.ast.nodes[id].children.first()?;
        let node = &self.ast.nodes[callee];
        let takes = node.kind == N::Member && matches!(self.name(callee)?, "remove" | "clear" | "pop" | "insert");
        if takes { self.path(node.children[0]) } else { None }
    }

    /// Visits `id`, whose declarations end with it.
    fn scope(&mut self, id: NodeId, visit: impl FnOnce(&mut Self)) {
        let before = self.state.clone();
        visit(self);
        let declared = |n: &hidl_syntax::Node| {
            matches!(n.kind, N::Let | N::Var | N::Const | N::Parameter | N::For)
                || matches!(n.kind, N::Lambda | N::Try) && n.name.is_some()
        };
        let own = self.ast.nodes[id].children.iter().copied().chain([id]);
        let own = own.filter(|&c| declared(&self.ast.nodes[c]));
        let own: Vec<_> = own.flat_map(|id| self.names(id)).collect();
        for name in own {
            self.forget(&name);
            let outer = before.iter().filter(|(path, _)| is_part(path, &name));
            self.state.extend(outer.map(|(path, values)| (path.clone(), values.clone())));
        }
    }

    /// The names a declaration makes.
    fn names(&self, id: NodeId) -> Vec<String> {
        let node = &self.ast.nodes[id];
        let pattern = node.children.iter().find(|&&c| self.ast.nodes[c].kind == N::Pattern);
        let Some(&pattern) = pattern else {
            return self.name(id).map(Into::into).into_iter().collect();
        };
        let words = self.ast.tokens_in(self.ast.nodes[pattern].span).iter();
        words
            .filter(|t| t.kind == TokenKind::Word)
            .filter_map(|t| t.span.text(self.ast.source()).map(Into::into))
            .collect()
    }

    /// The paths that aren't `null` if `condition` came out as `truth`, each with the values that this depends on.
    fn asked(&self, condition: NodeId, truth: bool) -> Vec<(String, Vec<NodeId>)> {
        let c = &self.ast.nodes[condition].children;
        match (self.ast.nodes[condition].kind, self.operator(condition)) {
            (N::Group, _) => self.asked(c[0], truth),
            (N::Unary, "!") => self.asked(c[0], !truth),
            (N::Binary, op @ ("&&" | "||")) if (op == "&&") == truth => {
                [self.asked(c[0], truth), self.asked(c[1], truth)].concat()
            }
            (N::Binary, op @ ("!=" | "==")) => match [self.text(c[0]), self.text(c[1])] {
                [_, "null"] if (op == "!=") == truth => self.there(c[0]),
                ["null", _] if (op == "!=") == truth => self.there(c[1]),
                _ => vec![],
            },
            // An object of a class is one.
            (N::Is, _) if truth => self.there(c[0]),
            // A map has an item for the key. Whether it is a map is for the types to say.
            (N::Binary, "in") if truth => self.item(c[1], c[0]).map(|path| (path, vec![condition])).into_iter().collect(),
            _ => vec![],
        }
    }

    /// If `a?.b` is something, `a` is something too.
    fn there(&self, id: NodeId) -> Vec<(String, Vec<NodeId>)> {
        let mut found: Vec<_> = self.path(id).into_iter().collect();
        let mut at = id;
        while !found.is_empty() && self.ast.nodes[at].kind == N::Member {
            let below = self.ast.nodes[at].children[0];
            if self.operator(at) == "?." {
                found.extend(self.path(below));
            }
            at = below;
        }
        found.into_iter().map(|path| (path, vec![])).collect()
    }

    fn narrow(&mut self, paths: Vec<(String, Vec<NodeId>)>) {
        self.state.extend(paths);
    }

    /// Reads the ways that part at `condition`, and goes on with what holds after both.
    fn branches(&mut self, condition: NodeId, ways: [Option<NodeId>; 2]) {
        self.visit(condition);
        let before = self.state.clone();
        let mut after: Option<State> = None;
        for (way, truth) in ways.into_iter().zip([true, false]) {
            self.state.clone_from(&before);
            self.narrow(self.asked(condition, truth));
            if let Some(way) = way {
                self.visit(way);
                if leaves(self.ast, way) {
                    continue;
                }
            }
            self.meet(&mut after);
        }
        self.state = after.unwrap_or(before);
    }

    /// What holds after one more of several ways that come together.
    fn meet(&self, after: &mut Option<State>) {
        let Some(after) = after else {
            *after = Some(self.state.clone());
            return;
        };
        after.retain(|path, values| match self.state.get(path) {
            Some(more) => {
                values.extend(more);
                values.sort_unstable();
                values.dedup();
                true
            }
            None => false,
        });
    }

    /// Reads both sides of a `try`. Whatever the first one does may have happened when the second begins, or not.
    fn attempt(&mut self, id: NodeId, operand: NodeId, other: NodeId) {
        let before = self.state.clone();
        let mut after = None;
        self.visit(operand);
        if !leaves(self.ast, operand) {
            self.meet(&mut after);
        }
        self.state.clone_from(&before);
        self.again(&[operand]);
        if let Some(name) = self.name(id).map(str::to_owned) {
            self.forget(&name);
        }
        self.visit(other);
        if !leaves(self.ast, other) {
            self.meet(&mut after);
        }
        self.state = after.unwrap_or(before);
    }

    /// Visits a body that may run again after what it did.
    fn again(&mut self, body: &[NodeId]) {
        let ast = self.ast;
        for &id in body {
            for id in within(ast, id) {
                let node = &ast.nodes[id];
                match node.kind {
                    N::Assignment if let [.., to, value] = node.children[..] && let Some(path) = self.path(to) => {
                        match is_something(ast, value) {
                            true => self.state.retain(|known, _| !has_in_key(known, &path)),
                            false => {
                                self.forget(&path);
                                if let Some(holder) = holder(&path) {
                                    self.state.retain(|known, _| !is_item(known, holder));
                                }
                            }
                        }
                    }
                    N::Call if let Some(of) = self.emptied(id) => self.state.retain(|known, _| !is_item(known, &of)),
                    _ => {}
                }
            }
        }
    }

    fn visit(&mut self, id: NodeId) {
        let ast = self.ast;
        let node = &ast.nodes[id];
        let c = parts(ast, id);
        match node.kind {
            N::Name | N::Member | N::Index => {
                if let Some(path) = self.path(id)
                    && let Some(values) = self.state.get(&path)
                {
                    self.sure.insert(id, values.clone());
                }
                self.all(c);
            }
            N::Let | N::Var | N::Const | N::Parameter => {
                self.all(c);
                let names = self.names(id);
                names.iter().for_each(|name| self.forget(name));
                if let (Some(&value), [name]) = (c.last(), &names[..])
                    && !matches!(node.kind, N::Parameter)
                    && !matches!(ast.nodes[value].kind, N::Type | N::Limits | N::Annotation | N::Pattern)
                    && c.iter().all(|&c| ast.nodes[c].kind != N::Pattern)
                    // Any function can write to a field.
                    && self.functions > 0
                {
                    self.becomes(name.clone(), value);
                }
            }
            // In an editor an `@if` may stand in front of these two.
            N::Assignment if let [.., to, value] = c[..] && self.operator(id) == "=" => {
                // What gets a value isn't read, only what it is a part of.
                self.all(&ast.nodes[to].children);
                self.visit(value);
                if let Some(path) = self.path(to) {
                    self.becomes(path, value);
                }
            }
            // Of `i += 1` it is known that `i` isn't `null`, but `list[i]` is another item.
            N::Assignment => {
                self.all(c);
                if let [.., to, _] = c[..]
                    && let Some(path) = self.path(to)
                {
                    self.state.retain(|known, _| !has_in_key(known, &path));
                }
            }
            N::Rule if let Some(rule) = ast.rule(id) => {
                let before = self.state.clone();
                self.condition(rule);
                self.state = before;
                if rule.word == "requires" && rule.guard.is_none() {
                    self.narrow(self.asked(rule.condition, true));
                }
            }
            // The text is only asked for if it isn't so.
            N::Assert if !c.is_empty() => {
                self.visit(c[0]);
                let before = self.state.clone();
                self.narrow(self.asked(c[0], false));
                self.all(&c[1..]);
                self.state = before;
                self.narrow(self.asked(c[0], true));
            }
            N::Call => {
                self.all(c);
                if let Some(of) = self.emptied(id) {
                    self.state.retain(|known, _| !is_item(known, &of));
                }
            }
            // Behind a `once` or a `when` its condition may hold or not, whatever the block does.
            N::If if self.ast.remembers(id).is_some() => {
                self.visit(c[0]);
                let mut after = Some(self.state.clone());
                self.narrow(self.asked(c[0], true));
                self.visit(c[1]);
                if !leaves(self.ast, c[1]) {
                    self.meet(&mut after);
                }
                self.state = after.unwrap_or_default();
            }
            N::If | N::Conditional if c.len() >= 2 => {
                self.branches(c[0], [Some(c[1]), c.get(2).copied()]);
            }
            N::Try if let &[operand, other] = c => self.scope(id, |walk| walk.attempt(id, operand, other)),
            N::Binary if matches!(self.operator(id), "&&" | "||") => {
                self.visit(c[0]);
                let before = self.state.clone();
                self.narrow(self.asked(c[0], self.operator(id) == "&&"));
                self.visit(c[1]);
                self.state = before;
            }
            N::Switch if !c.is_empty() => {
                self.visit(c[0]);
                let before = self.state.clone();
                for &arm in &c[1..] {
                    // After an arm that ran none of the others does.
                    let known = self.state.clone();
                    let takes = ast.arm(arm);
                    let is_value = |&one: &NodeId| !matches!(self.text(one), "null" | "_");
                    if takes.as_ref().is_some_and(|arm| arm.patterns.iter().all(is_value)) {
                        self.narrow(self.there(c[0]));
                    }
                    self.visit(arm);
                    self.state = known;
                    let takes = takes.filter(|arm| arm.guard.is_none());
                    if takes.is_some_and(|arm| arm.patterns.iter().any(|&one| self.text(one) == "null")) {
                        self.narrow(self.there(c[0]));
                    }
                }
                self.state = before;
                self.again(&c[1..]);
            }
            N::While if c.len() == 2 => {
                self.again(&c[1..]);
                self.visit(c[0]);
                let before = self.state.clone();
                self.narrow(self.asked(c[0], true));
                self.visit(c[1]);
                self.state = before;
                // A `break` gets out without the condition.
                if !within(ast, c[1]).any(|id| ast.nodes[id].kind == N::Break) {
                    self.narrow(self.asked(c[0], false));
                }
            }
            N::For if c.len() >= 2 => self.scope(id, |walk| {
                walk.visit(c[1]);
                walk.again(&c[2..]);
                for name in walk.names(id) {
                    walk.forget(&name);
                }
                let before = walk.state.clone();
                walk.all(&c[2..]);
                walk.state = before;
            }),
            N::Function | N::Lambda | N::Handler | N::Class => self.scope(id, |walk| {
                let before = walk.state.clone();
                if let (N::Lambda, Some(name)) = (node.kind, walk.name(id).map(str::to_owned)) {
                    walk.forget(&name);
                }
                let function = usize::from(node.kind != N::Class);
                walk.functions += function;
                for &part in c {
                    match ast.rule(part).filter(|rule| rule.word == "ensures") {
                        Some(rule) => walk.promise(id, part, rule),
                        None => walk.visit(part),
                    }
                }
                walk.functions -= function;
                walk.state = before;
            }),
            N::Arm => self.scope(id, |walk| {
                let arm = ast.arm(id);
                for &part in c {
                    // Its result is only worked out if the guard holds.
                    if let Some(guard) = arm.as_ref().filter(|arm| arm.result == part).and_then(|arm| arm.guard) {
                        walk.narrow(walk.asked(guard, true));
                    }
                    walk.visit(part);
                }
            }),
            N::Block => self.scope(id, |walk| walk.all(c)),
            _ => self.all(c),
        }
    }

    fn all(&mut self, ids: &[NodeId]) {
        for &id in ids {
            self.visit(id);
        }
    }

    /// The condition of a rule, which is only asked where the one behind `when` is so.
    fn condition(&mut self, rule: hidl_syntax::Rule) {
        if let Some(guard) = rule.guard {
            self.visit(guard);
            self.narrow(self.asked(guard, true));
        }
        self.visit(rule.condition);
    }

    /// What a function ensures is asked when it is done. Of what was known before it only what no function could write to is
    /// left then, but what stands in `old(…)` is from before.
    fn promise(&mut self, function: NodeId, id: NodeId, rule: hidl_syntax::Rule) {
        let ast = self.ast;
        let before = self.state.clone();
        for call in within(ast, id).filter(|&call| ast.nodes[call].kind == N::Call) {
            if let [callee, given @ ..] = &ast.nodes[call].children[..] && self.text(*callee) == "old" {
                self.all(given);
            }
        }
        self.state.retain(|known, _| known.chars().all(|letter| letter.is_alphanumeric() || letter == '_'));
        self.again(&ast.nodes[function].children);
        self.condition(rule);
        self.state = before;
    }
}
