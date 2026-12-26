//! What a hook `on change health(old) { }` is given, and hooks that never run or never end.
use super::*;

impl Fits<'_, '_> {
    /// The value from before has the type of the variable.
    pub(super) fn hands_before(&mut self, function: NodeId) {
        let Some(variable) = self.ast().on_change(function).and_then(|name| self.target(name)) else { return };
        let Some(parameter) = children(self.ast(), function, N::Parameter).next() else { return };
        let ty = self.declared(variable);
        let Some(written) = self.written((self.file, parameter)) else {
            if let Some(name) = self.node(parameter).name {
                self.handed.insert((self.file, name.start), ty);
            }
            return;
        };
        if ty != Any && written != ty {
            let of = bases::name(&self.res.files, variable);
            let name = self.text(self.node(parameter).name);
            let message = format!("'{name}' is what '{of}' was before, and that is {}. Leave the type out.", self.name(&ty));
            self.found.push(self.site(parameter).error("T010", message));
        }
    }

    /// Looks at each hook, once every type is known.
    pub(super) fn changes(&mut self) {
        let mut hooks = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_none_or(|part| part.file == file) {
                hooks.extend((0..f.ast.nodes.len()).filter_map(|id| Some((file, id, f.ast.on_change(id)?))));
            }
        }
        for (file, hook, name) in hooks {
            let Some(&slot) = self.refs.get(&(file, name)) else { continue };
            let binding = self.res.binding(slot);
            let variable = (binding.site.file, binding.node);
            self.goes_round(file, hook, &binding.name);
            let is_var = self.kind(variable) == N::Var;
            if !is_var || !matches!(self.declared(variable), List(_) | Map(_)) || self.is_set_somewhere(&binding.name) {
                continue;
            }
            let of = &binding.name;
            let message = format!(
                "This never runs, as nothing gives '{of}' another value. What is put into it stays in the same one. Write `this.{of} = …` \
                 with a new one, or call a function where it changes."
            );
            self.found.push(Site { file, span: self.of(file).ast.nodes[name].span }.warning("W016", message));
        }
    }

    /// Whether an assignment names it, of whatever object.
    fn is_set_somewhere(&self, name: &str) -> bool {
        self.res.files.iter().any(|f| {
            let mut set = f.ast.nodes.iter().filter(|node| node.kind == N::Assignment).filter_map(|node| node.children.first());
            set.any(|&to| bases::text(&f.ast, f.ast.nodes[to].name) == name)
        })
    }

    /// Up to its first `await` a hook can set its own variable. Behind that it would run again.
    fn goes_round(&mut self, file: usize, hook: NodeId, of: &str) {
        let ast = &self.of(file).ast;
        let (mut waits, mut sets) = (vec![], vec![]);
        let mut open = ast.nodes[hook].children.to_vec();
        while let Some(id) = open.pop() {
            let node = &ast.nodes[id];
            match node.kind {
                N::Lambda | N::Function => continue,
                N::Unary if bases::text(ast, node.operator) == "await" => waits.push(node.span.start),
                N::Assignment => {
                    let to = &ast.nodes[node.children[0]];
                    let is_own = to.kind == N::Name || to.kind == N::Member && bases::text(ast, Some(ast.nodes[to.children[0]].span)) == "this";
                    if is_own && bases::text(ast, to.name) == of {
                        sets.push(node.span);
                    }
                }
                _ => {}
            }
            open.extend(&node.children);
        }
        let Some(first) = waits.into_iter().min() else { return };
        for span in sets.into_iter().filter(|set| set.start > first) {
            let message = format!(
                "Behind an `await` this calls `on change {of}` again, which may go round for ever. Set it in front of the first `await`."
            );
            self.found.push(Site { file, span }.warning("W015", message));
        }
    }
}
