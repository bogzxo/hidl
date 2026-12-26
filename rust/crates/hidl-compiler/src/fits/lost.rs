//! `this.coins += await this.count();`, which reads the coins before the wait and sets them behind it. What somebody else adds
//! in between is lost.
use super::*;

impl Fits<'_, '_> {
    /// Looks through all files. This comes behind everything else, once every call is known.
    pub(super) fn lost(&mut self) {
        let mut found = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_some_and(|part| part.file != file) || self.is_of_engine((file, 0)) {
                continue;
            }
            let ast = &f.ast;
            for node in ast.nodes.iter().filter(|node| node.kind == N::Assignment) {
                let &[.., to, value] = &node.children[..] else { continue };
                let sign = bases::text(ast, node.operator);
                if sign == "=" || !self.is_shared((file, to)) || !self.waits_in((file, value)) {
                    continue;
                }
                let name = bases::text(ast, ast.nodes[to].name.or(Some(ast.nodes[to].span)));
                if self.times_set(name) < 2 && !in_async(ast, node.span) {
                    continue;
                }
                let target = bases::text(ast, Some(ast.nodes[to].span));
                let message = format!(
                    "`{target}` is read before the wait and set behind it, so what others change in between is lost. Wait first, as in \
                     `let more = {}; {target} {sign} more;`.",
                    short(bases::text(ast, Some(ast.nodes[value].span)))
                );
                found.push(Site { file, span: node.operator.unwrap_or(node.span) }.warning("W019", message));
            }
        }
        self.found.extend(found);
    }

    /// Whether others can reach what stands there: a field, or a variable of the file.
    fn is_shared(&self, (file, id): Place) -> bool {
        let ast = &self.of(file).ast;
        match ast.nodes[id].kind {
            N::Member => true,
            N::Name => self.refs.get(&(file, id)).is_some_and(|&slot| {
                let binding = self.res.binding(slot);
                let of = &self.of(binding.site.file).ast;
                let (at, kind) = (of.nodes[binding.node].span, of.nodes[binding.node].kind);
                let is_inside = |node: &Node| matches!(node.kind, N::Function | N::Lambda) && node.span.start < at.start && at.end <= node.span.end;
                kind == N::Var && !of.nodes.iter().any(is_inside)
            }),
            _ => false,
        }
    }

    /// Whether the value at `id` waits for something before it is there.
    fn waits_in(&self, (file, id): Place) -> bool {
        let ast = &self.of(file).ast;
        let node = &ast.nodes[id];
        match node.kind {
            N::Lambda | N::Function => return false,
            N::Unary if bases::text(ast, node.operator) == "await" => return true,
            N::Call if self.holds((file, id)) => return true,
            _ => {}
        }
        node.children.iter().any(|&child| self.waits_in((file, child)))
    }

    /// How many lines of the project change something with this name.
    fn times_set(&self, name: &str) -> usize {
        let of = |f: &File<'_>| {
            let sets = f.ast.nodes.iter().filter(|node| node.kind == N::Assignment).filter_map(|node| node.children.iter().rev().nth(1));
            sets.filter(|&&to| bases::text(&f.ast, f.ast.nodes[to].name.or(Some(f.ast.nodes[to].span))) == name).count()
        };
        self.res.files.iter().map(of).sum()
    }
}

/// Whether the innermost function around `at` can run several times beside itself.
fn in_async(ast: &Ast, at: Span) -> bool {
    let around = ast.nodes.iter().filter(|node| node.kind == N::Function && node.span.start < at.start && at.end <= node.span.end);
    around.min_by_key(|node| node.span.end - node.span.start).is_some_and(|node| bases::text(ast, node.operator) == "async")
}

/// A value for a message, which stays on one line.
fn short(value: &str) -> &str {
    if value.len() > 50 || value.contains('\n') { "await …" } else { value }
}
