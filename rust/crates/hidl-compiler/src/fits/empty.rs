//! `let points: int = this.show();`, of a function that gives nothing back.
use super::*;

/// Whether this is `a ?? b`.
fn is_other(ast: &Ast, id: NodeId) -> bool {
    ast.nodes[id].kind == N::Binary && bases::text(ast, ast.nodes[id].operator) == "??"
}

impl Fits<'_, '_> {
    /// Looks through all files. This comes behind everything else, once every call is known.
    pub(super) fn empty(&mut self) {
        let mut found = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_some_and(|part| part.file != file) || self.is_of_engine((file, 0)) {
                continue;
            }
            let ast = &f.ast;
            let mut kept = vec![];
            for (id, node) in ast.nodes.iter().enumerate() {
                match node.kind {
                    N::Let | N::Var | N::Const | N::Field | N::Parameter => kept.extend(self.initial((file, id))),
                    N::Assignment => kept.extend(node.children.last()),
                    // `this.target ?? this.hit();` calls `hit` if there is no target, and nobody asks what comes of it.
                    N::Binary if is_other(ast, id) => kept.extend(node.children.first()),
                    N::Binary | N::CompareChain => kept.extend(&node.children),
                    // Other functions may take the call itself, as `race` and `all` do.
                    N::Call if self.takes_values((file, id)) => {
                        kept.extend(node.children[1..].iter().filter_map(|&argument| ast.nodes[argument].children.last()));
                    }
                    _ => {}
                }
            }
            let mut next = 0;
            while let Some(&id) = kept.get(next) {
                next += 1;
                if is_other(ast, id) {
                    kept.extend(ast.nodes[id].children.last());
                }
                if let Some(name) = self.gives_none((file, id)) {
                    found.push(Site { file, span: ast.nodes[id].span }.error("T010", crate::nothing(name)));
                }
            }
        }
        self.found.extend(found);
    }

    /// Whether what stands in the brackets of this call is worked out before it.
    fn takes_values(&self, (file, call): Place) -> bool {
        let ast = &self.of(file).ast;
        let callee = &ast.nodes[ast.nodes[call].children[0]];
        self.calls.contains_key(&(file, call)) || callee.kind == N::Name && matches!(bases::text(ast, Some(callee.span)), "print" | "println")
    }

    /// The name of the function that is called there and gives nothing back.
    fn gives_none(&self, (file, id): Place) -> Option<&str> {
        let ast = &self.of(file).ast;
        let is_awaited = ast.nodes[id].kind == N::Unary && bases::text(ast, ast.nodes[id].operator) == "await";
        let call = if is_awaited { *ast.nodes[id].children.first()? } else { id };
        let &(of, function) = self.calls.get(&(file, call))?;
        let of = &self.of(of).ast;
        let node = &of.nodes[function];
        let word = if is_awaited { "async" } else { "" };
        // One that another class replaces may give something there.
        let is_sure = node.kind == N::Function
            && bases::text(of, node.operator) == word
            && !of.is_once(function)
            && children(of, function, N::Type).next().is_none()
            && !["open", "abstract", "override"].iter().any(|word| bases::has_word(of, node, word))
            && gives_nothing(of, function);
        is_sure.then(|| bases::text(of, node.name))
    }
}
