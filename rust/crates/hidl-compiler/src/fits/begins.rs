//! What begins anew in every tick, because nothing in front of it keeps it from that.
use super::*;

/// The hooks that run again and again.
const HOOKS: [&str; 2] = ["tick", "fixed_tick"];

impl Fits<'_, '_> {
    /// Looks through all hooks for calls of functions that wait. This comes behind everything else, once every call is known.
    pub(super) fn begin_again(&mut self) {
        let mut found = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_some_and(|part| part.file != file) {
                continue;
            }
            let hooks = f.ast.nodes.iter().enumerate().filter(|(_, node)| {
                node.kind == N::Function
                    && bases::text(&f.ast, node.operator) == "on"
                    && HOOKS.contains(&bases::text(&f.ast, node.name))
            });
            for (hook, node) in hooks {
                for call in self.surely((file, hook)).into_iter().filter(|&id| f.ast.nodes[id].kind == N::Call) {
                    let Some(&function) = self.calls.get(&(file, call)) else { continue };
                    if !self.waits(function, &mut BTreeSet::new()) {
                        continue;
                    }
                    let name = bases::text(&f.ast, node.name);
                    let function = bases::text(&self.of(function.0).ast, self.of(function.0).ast.nodes[function.1].name);
                    let message = format!(
                        "`{function}` waits, and `on {name}` begins it again each time, while the ones before still run. Call it \
                         behind a condition, or in `on ready`."
                    );
                    found.push(Site { file, span: f.ast.nodes[call].span }.warning("W013", message));
                }
            }
        }
        self.found.extend(found);
    }

    /// Whether a function waits each time it is called.
    fn waits(&self, function: Place, seen: &mut BTreeSet<Place>) -> bool {
        let nodes = &self.of(function.0).ast.nodes;
        // Work on another core holds up nobody here.
        if !seen.insert(function) || bases::text(&self.of(function.0).ast, nodes[function.1].operator) == "thread" {
            return false;
        }
        self.surely(function).into_iter().any(|id| match nodes[id].kind {
            N::Unary => bases::text(&self.of(function.0).ast, nodes[id].operator) == "await",
            // Whoever calls an `async func` doesn't wait for it.
            _ => self.plainly_called((function.0, id)).is_some_and(|called| {
                let of = &self.of(called.0).ast;
                bases::text(of, of.nodes[called.1].operator) != "async" && self.waits(called, seen)
            }),
        })
    }

    /// Whether a call holds up whoever makes it, because the function waits and isn't an `async func`.
    pub(super) fn holds(&self, call: Place) -> bool {
        let Some(called) = self.calls.get(&call).copied().or_else(|| self.plainly_called(call)) else { return false };
        let of = &self.of(called.0).ast;
        bases::text(of, of.nodes[called.1].operator) != "async" && self.waits(called, &mut BTreeSet::new())
    }

    /// The function that a call means by its name alone, or as `this.name()` in its class. An editor that checks one file knows
    /// no types of the others, and it should say the same.
    pub(super) fn plainly_called(&self, (file, call): Place) -> Option<Place> {
        let ast = &self.of(file).ast;
        let callee = ast.nodes[call].children.first().copied()?;
        let node = &ast.nodes[callee];
        if let Some(&slot) = self.refs.get(&(file, callee)) {
            let binding = self.res.binding(slot);
            let found = (binding.site.file, binding.node);
            return (self.of(found.0).ast.nodes[found.1].kind == N::Function).then_some(found);
        }
        if node.kind != N::Member || node.children.first().and_then(|&of| ast.nodes[of].span.text(ast.source())) != Some("this") {
            return None;
        }
        let name = bases::text(ast, node.name);
        let is_around = |id: &&NodeId| ast.nodes[**id].kind == N::Function;
        let classes = ast.nodes.iter().filter(|class| {
            matches!(class.kind, N::Class | N::Shape) && class.span.start <= node.span.start && node.span.end <= class.span.end
        });
        let class = classes.min_by_key(|class| class.span.end - class.span.start)?;
        let mut functions = class.children.iter().filter(is_around);
        functions.find(|&&id| bases::text(ast, ast.nodes[id].name) == name).map(|&id| (file, id))
    }

    /// The calls and the `await`s that a function gets to whenever it runs. None of those behind a condition, in a loop or in a
    /// function of its own, and none behind a line that may leave.
    fn surely(&self, (file, function): Place) -> Vec<NodeId> {
        let ast = &self.of(file).ast;
        let mut found = vec![];
        let Some(&body) = ast.nodes[function].children.last().filter(|&&body| ast.nodes[body].kind != N::Parameter) else {
            return found;
        };
        self.reached(ast, body, &mut found);
        found
    }

    /// Whether what stands behind `id` is reached for sure as well.
    fn reached(&self, ast: &Ast, id: NodeId, found: &mut Vec<NodeId>) -> bool {
        let node = &ast.nodes[id];
        match node.kind {
            N::Lambda | N::Function => return true,
            N::Return | N::Throw | N::Break | N::Continue => {
                for &child in &node.children {
                    self.reached(ast, child, found);
                }
                return false;
            }
            N::If | N::Switch | N::Conditional | N::For | N::While | N::Try => return !leaves_somewhere(ast, id),
            N::Binary if matches!(bases::text(ast, node.operator), "&&" | "||" | "??") => {
                // Only the left side is certain.
                return node.children.first().is_none_or(|&left| self.reached(ast, left, found));
            }
            N::Call | N::Unary => found.push(id),
            _ => {}
        }
        node.children.iter().all(|&child| self.reached(ast, child, found))
    }
}

/// Whether something in there ends the function.
fn leaves_somewhere(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    match node.kind {
        N::Return | N::Throw => true,
        N::Lambda | N::Function => false,
        _ => node.children.iter().any(|&child| leaves_somewhere(ast, child)),
    }
}
