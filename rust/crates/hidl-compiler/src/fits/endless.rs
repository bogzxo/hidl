//! Loops in a behaviour that never end and never wait, in which the game stands still until it gives up on them.
use super::*;

impl Fits<'_, '_> {
    /// Looks through the behaviours for a `while true` that nothing leaves. This comes behind everything else, once every call
    /// is known.
    pub(super) fn endless(&mut self) {
        let mut found = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_some_and(|part| part.file != file) || self.is_of_engine((file, 0)) {
                continue;
            }
            let ast = &f.ast;
            let behaviours: Vec<_> = (0..ast.nodes.len()).filter(|&id| ast.is_behaviour(id)).map(|id| ast.nodes[id].span).collect();
            for (id, node) in ast.nodes.iter().enumerate().filter(|(_, node)| node.kind == N::While) {
                let Some((&condition, body)) = nulls::parts(ast, id).split_first() else { continue };
                let always = bases::text(ast, Some(ast.nodes[flags::inside(ast, condition)].span)) == "true";
                if !always || !behaviours.iter().any(|class| class.start <= node.span.start && node.span.end <= class.end) {
                    continue;
                }
                if body.iter().any(|&body| self.may_leave((file, body), Around::Loop, &mut BTreeSet::new())) {
                    continue;
                }
                let message = "Nothing ends this loop and nothing waits in it, so the game stands still. `await 1fr;` in it goes on in the next tick.";
                let word = Span { end: node.span.start + "while".len(), ..node.span };
                found.push(Site { file, span: word }.warning("W018", message));
            }
        }
        self.found.extend(found);
    }

    /// Whether something in there waits or leaves what is around it. Everything that isn't known for sure may.
    fn may_leave(&self, (file, id): Place, around: Around, seen: &mut BTreeSet<Place>) -> bool {
        let ast = &self.of(file).ast;
        let node = &ast.nodes[id];
        let around = match node.kind {
            N::Lambda | N::Function => return false,
            N::Throw => return true,
            N::Return => return around != Around::Function,
            N::Break => return around == Around::Loop,
            N::Unary if bases::text(ast, node.operator) == "await" => return true,
            N::Call if self.call_may_leave((file, id), seen) => return true,
            N::For | N::While if around == Around::Loop => Around::InnerLoop,
            _ => around,
        };
        node.children.iter().any(|&child| self.may_leave((file, child), around, seen))
    }

    /// Whether a call waits or ends with a mistake.
    fn call_may_leave(&self, (file, call): Place, seen: &mut BTreeSet<Place>) -> bool {
        let ast = &self.of(file).ast;
        let Some(&callee) = ast.nodes[call].children.first() else { return true };
        let node = &ast.nodes[callee];
        if let Some(function) = self.calls.get(&(file, call)).copied().or_else(|| self.plainly_called((file, call))) {
            return self.function_may_leave(function, seen);
        }
        // Some value that is a function.
        if let Some(&slot) = self.refs.get(&(file, callee)) {
            let binding = self.res.binding(slot);
            let kind = self.of(binding.site.file).ast.nodes[binding.node].kind;
            return !matches!(kind, N::Class | N::Shape | N::Union);
        }
        if !matches!(node.kind, N::Name | N::Member) {
            return true;
        }
        // Something of the engine or of the library, or a function of the project on something whose type isn't known.
        let name = bases::text(ast, node.name.or(Some(node.span)));
        let named = self.res.files.iter().enumerate().flat_map(|(file, f)| {
            let is_named = move |&id: &NodeId| bases::text(&f.ast, f.ast.nodes[id].name) == name;
            (0..f.ast.nodes.len()).filter(is_named).map(move |id| (file, id, f.ast.nodes[id].kind))
        });
        named.collect::<Vec<_>>().into_iter().any(|(file, id, kind)| match kind {
            N::Function => self.function_may_leave((file, id), seen),
            // A function that a value holds may do anything.
            _ => matches!(kind, N::Parameter | N::Field | N::Let | N::Var | N::Const),
        })
    }

    fn function_may_leave(&self, (file, function): Place, seen: &mut BTreeSet<Place>) -> bool {
        let children = &self.of(file).ast.nodes[function].children;
        seen.insert((file, function)) && children.iter().any(|&child| self.may_leave((file, child), Around::Function, seen))
    }
}

/// What a `break` and a `return` leave.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    /// The loop that is looked at.
    Loop,
    /// A loop in that one.
    InnerLoop,
    /// A function that is called in the loop.
    Function,
}
