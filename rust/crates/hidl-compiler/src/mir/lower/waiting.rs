//! `within`, `race` and `all` end a task. A plain function that waits is none: whoever calls it waits with it, so the
//! limit would only be looked at once the function is through.
use super::*;
use std::collections::BTreeSet;

type Place = (usize, NodeId);

impl Body<'_, '_, '_> {
    /// Refuses `id` where a task has to stand, if what stands there is known to give none.
    pub(super) fn is_task(&mut self, value: Value, id: NodeId, word: &str) -> Result<()> {
        let ty = self.builder.ty(value)?;
        if ty == Type::Task {
            return Ok(());
        }
        let waits = self.surely_waits(id);
        if ty == Type::Dynamic && !waits {
            return Ok(());
        }
        let span = self.file.ast.nodes[id].span;
        let text = span.text(self.file.source).unwrap_or("");
        let message = match waits {
            true => format!(
                "`{word}` is for tasks, and {text} is none: whoever calls a function that waits waits with it, so it would \
                 run to its end first. If it only works something out, make it a `thread func`. Otherwise count the time \
                 in a loop with `await 1fr;`."
            ),
            false => format!("`{word}` is for tasks. A call of a `thread func` gives one, {text} does not."),
        };
        self.refuse(span, message)
    }

    /// Whether the call at `id` is one of a plain function that waits, whichever of those with its name it means.
    pub(super) fn surely_waits(&self, id: NodeId) -> bool {
        let waits = |&place: &Place| !self.is_thread(place) && self.waits(place, &mut BTreeSet::new());
        self.called(id).is_some_and(|all| !all.is_empty() && all.iter().all(waits))
    }

    /// The functions of this program that the call at `id` may mean, or nothing if it is no call of one by its name.
    /// Of a method only the name is known here, so it is every function that has it.
    fn called(&self, mut id: NodeId) -> Option<Vec<Place>> {
        let ast = &self.file.ast;
        while ast.nodes[id].kind == N::Group {
            id = ast.nodes[id].children[0];
        }
        if ast.nodes[id].kind != N::Call {
            return None;
        }
        let callee = ast.nodes[id].children[0];
        if let Some(place) = self.declared_at((self.index, callee)) {
            return Some(vec![place]);
        }
        let name = ast.nodes[callee].name.filter(|_| ast.nodes[callee].kind == N::Member)?;
        let name = name.text(self.file.source)?;
        let mut all = vec![];
        for (index, file) in self.cx.res.files.iter().enumerate() {
            let named = |(_, node): &(NodeId, &hidl_syntax::Node)| {
                node.kind == N::Function && node.name.and_then(|own| own.text(file.source)) == Some(name)
            };
            all.extend(file.ast.nodes.iter().enumerate().filter(named).map(|(node, _)| (index, node)));
        }
        Some(all)
    }

    /// The function that the name at `place` means.
    fn declared_at(&self, place: Place) -> Option<Place> {
        let binding = self.cx.res.binding(*self.cx.refs.get(&place)?);
        let found = (binding.site.file, binding.node);
        (self.cx.res.files[found.0].ast.nodes[found.1].kind == N::Function).then_some(found)
    }

    fn is_thread(&self, (file, function): Place) -> bool {
        let file = &self.cx.res.files[file];
        file.ast.nodes[function].operator.and_then(|word| word.text(file.source)) == Some("thread")
    }

    /// Whether a function has an `await` of its own, or calls one by its name that has.
    fn waits(&self, function: Place, seen: &mut BTreeSet<Place>) -> bool {
        if !seen.insert(function) {
            return false;
        }
        let (index, function) = function;
        let file = &self.cx.res.files[index];
        let mut todo: Vec<_> = file.ast.nodes[function].children.to_vec();
        while let Some(id) = todo.pop() {
            let node = &file.ast.nodes[id];
            match node.kind {
                // What is in there waits when it is called, and not here.
                N::Lambda | N::Function => continue,
                N::Unary if node.operator.and_then(|op| op.text(file.source)) == Some("await") => return true,
                N::Call => {
                    let called = self.declared_at((index, node.children[0]));
                    if called.is_some_and(|called| !self.is_thread(called) && self.waits(called, seen)) {
                        return true;
                    }
                }
                _ => {}
            }
            todo.extend(&node.children);
        }
        false
    }
}
