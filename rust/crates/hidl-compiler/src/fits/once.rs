//! What `once` and `when` can stand for, and what `reset()` means.
use super::*;

/// The function that `reset()` stands behind.
enum Asked {
    /// A `once func`.
    Once(Place),
    /// One that runs each time.
    Other,
    Nothing,
}

impl Fits<'_, '_> {
    /// `boil.reset()` and `door.open.reset()` let a `once func` run again. Gives whether `call` is one of these.
    pub(super) fn resets(&mut self, call: NodeId) -> bool {
        let node = self.node(call);
        let callee = self.node(node.children[0]);
        if callee.kind != N::Member || self.text(callee.name) != "reset" {
            return false;
        }
        let named = self.bare(callee.children[0]);
        let function = match self.named_function(named) {
            Asked::Once(function) => function,
            Asked::Other => {
                let name = self.text(self.node(named).name.or(Some(self.node(named).span))).to_owned();
                let message = format!("`{name}` isn't a `once func` and has no `reset()`.");
                self.found.push(Site { file: self.file, span: callee.name.unwrap_or_default() }.error("T010", message));
                self.answers.resets.insert((self.file, call), None);
                self.arguments(&node.children[1..]);
                return true;
            }
            Asked::Nothing => return false,
        };
        if let Some(&first) = node.children.get(1) {
            let message = "`reset()` expects no arguments.";
            self.found.push(self.site(first).error("T010", message));
            self.arguments(&node.children[1..]);
        }
        self.answers.resets.insert((self.file, call), Some(function));
        true
    }

    fn named_function(&mut self, named: NodeId) -> Asked {
        let of = |fits: &Self, place: Place| {
            let ast = &fits.of(place.0).ast;
            match ast.nodes[place.1].kind {
                N::Function if ast.is_once(place.1) => Asked::Once(place),
                N::Function if !ast.nodes[place.1].is_computed(ast.source()) => Asked::Other,
                _ => Asked::Nothing,
            }
        };
        if let Some(place) = self.target(named) {
            return of(self, place);
        }
        let node = self.node(named);
        if node.kind != N::Member {
            return Asked::Nothing;
        }
        // Another object can have a field of this name with a `reset` of its own, and then nothing here looks at it.
        let name = self.text(node.name);
        let res = self.res;
        let mut functions = res.files.iter().flat_map(|f| f.ast.nodes.iter().map(move |node| (f, node)));
        if !functions.any(|(f, node)| node.kind == N::Function && bases::text(&f.ast, node.name) == name) {
            return Asked::Nothing;
        }
        let (ty, _) = self.receiver(named);
        let Made(class, _) = ty else { return Asked::Nothing };
        let members = self.members(class);
        members.get(name).map_or(Asked::Nothing, |&(place, _)| of(self, place))
    }

    /// Looks at each `once` and `when`, once every call is known.
    pub(super) fn remembering(&mut self) {
        let mut found = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_some_and(|part| part.file != file) {
                continue;
            }
            let ast = &f.ast;
            // What stands around each node, the outermost first.
            let mut open = vec![(ast.root, vec![])];
            while let Some((id, around)) = open.pop() {
                if let Some(word) = ast.remembers(id) {
                    found.extend(self.wrong_statement(file, id, word, &around));
                } else if ast.is_once(id) {
                    found.extend(self.wrong_function(file, id, &around));
                }
                let mut around = around;
                around.push(id);
                open.extend(ast.nodes[id].children.iter().rev().map(|&child| (child, around.clone())));
            }
        }
        self.found.extend(found);
    }

    /// What has no object of its own that could remember something.
    fn has_no_room(&self, file: usize, word: &str, span: Span, around: &[NodeId]) -> Option<Diagnostic> {
        let ast = &self.of(file).ast;
        let inner = around.iter().rev().map(|&id| ast.nodes[id].kind).find(|kind| matches!(kind, N::Shape | N::Extend | N::Class))?;
        let why = match inner {
            N::Shape => "each copy of a struct is a separate value. Use a class",
            N::Extend => "`extend` can't add fields. Use it in the class itself",
            _ => return None,
        };
        let message = format!("`{word}` can't store its state here: {why}.");
        Some(Site { file, span }.error("P004", message))
    }

    fn wrong_statement(&self, file: usize, id: NodeId, word: &str, around: &[NodeId]) -> Vec<Diagnostic> {
        let ast = &self.of(file).ast;
        let node = &ast.nodes[id];
        let (at, asked) = (node.operator.unwrap_or(node.span), node.children[0]);
        let mut found: Vec<_> = self.has_no_room(file, word, at, around).into_iter().collect();
        if let Some(waits) = self.waiting_in(file, asked) {
            let message = format!("`{word}` evaluates this condition repeatedly and can't wait. Use `await` before it: `let done = await …;`.");
            found.push(Site { file, span: ast.nodes[waits].span }.error("T010", message));
        }
        // The names of the loops around it, up to the function it is in.
        let functions = |id: &&NodeId| !matches!(ast.nodes[**id].kind, N::Function | N::Lambda | N::Class);
        let loops = around.iter().rev().take_while(functions).filter(|&&id| ast.nodes[id].kind == N::For);
        for &around in loops {
            let of = ast.nodes[around].children[0];
            let mut open = vec![asked];
            while let Some(part) = open.pop() {
                open.extend(&ast.nodes[part].children);
                let means = self.refs.get(&(file, part)).map(|&slot| self.res.binding(slot));
                let Some(means) = means.filter(|means| (means.site.file, means.node) == (file, of)) else { continue };
                let name = &means.name;
                let message = format!(
                    "`{word}` has one state for this line, not one per `{name}`, so the first `{name}` counts for all. Move it to a function in the class of `{name}`."
                );
                found.push(Site { file, span: at }.warning("W014", message));
                return found;
            }
        }
        found
    }

    fn wrong_function(&self, file: usize, id: NodeId, around: &[NodeId]) -> Vec<Diagnostic> {
        let ast = &self.of(file).ast;
        let node = &ast.nodes[id];
        let at = node.name.unwrap_or(node.span);
        let mut found: Vec<_> = self.has_no_room(file, "once func", at, around).into_iter().collect();
        let body = node.children.last().filter(|&&body| !matches!(ast.nodes[body].kind, N::Parameter | N::Type | N::Limits | N::Rule | N::Annotation));
        if bases::text(ast, node.operator).is_empty()
            && let Some(waits) = body.and_then(|&body| self.waiting_in(file, body))
        {
            let name = bases::text(ast, node.name);
            let message = format!(
                "A second call of a `once func` returns immediately, so it can't wait. Use `once async func {name}`: each call then returns the same task."
            );
            found.push(Site { file, span: ast.nodes[waits].span }.error("T010", message));
        }
        found
    }

    /// Something in there that can wait, an `await` or a call of a function that has one.
    fn waiting_in(&self, file: usize, id: NodeId) -> Option<NodeId> {
        self.waiting(file, id, &mut BTreeSet::new())
    }

    fn waiting(&self, file: usize, id: NodeId, seen: &mut BTreeSet<Place>) -> Option<NodeId> {
        let ast = &self.of(file).ast;
        let node = &ast.nodes[id];
        let waits = match node.kind {
            N::Lambda | N::Function => return None,
            N::Unary => bases::text(ast, node.operator) == "await",
            N::Call if self.path_of_library((file, node.children[0])).is_some_and(library::waits) => true,
            N::Call => self.calls.get(&(file, id)).copied().or_else(|| self.plainly_called((file, id))).is_some_and(|(file, function)| {
                let called = &self.of(file).ast;
                bases::text(called, called.nodes[function].operator).is_empty()
                    && seen.insert((file, function))
                    && called.nodes[function].children.last().is_some_and(|&body| self.waiting(file, body, seen).is_some())
            }),
            _ => false,
        };
        if waits {
            return Some(id);
        }
        node.children.iter().find_map(|&child| self.waiting(file, child, seen))
    }
}
