//! Ranges that end one off: `for i in 0 to items.length` with `items[i]` in it, which goes one place too far, and
//! `1..last + 1`, which is `1 to last`.
use super::*;

/// What happens in a part of a loop, as far as that is sure.
#[derive(PartialEq)]
enum Way {
    /// It reads the place, whatever the values are.
    Reads,
    /// What stands behind it may never be reached.
    MayLeave,
    GoesOn,
}

impl Fits<'_, '_> {
    /// Looks at the range of a `for`, once its body is known.
    pub(super) fn ends_one_off(&mut self, names: NodeId, range: NodeId, body: NodeId) {
        let ast = self.ast();
        let &[start, end] = &ast.nodes[range].children[..] else { return };
        if !ast.takes_last(range) {
            return self.adds_one(range, start, end);
        }
        let length = &ast.nodes[flags::inside(ast, end)];
        let &[list] = &length.children[..] else { return };
        if length.kind != N::Member || bases::text(ast, length.name) != "length" {
            return;
        }
        let (all, at) = (self.spelled(list), self.spelled(names));
        if reads(ast, body, all, at) != Way::Reads {
            return;
        }
        // A map has a `length` too, and its keys may be anything.
        if !matches!(self.quietly(self.file, |fits| Some(fits.some(list))), List(_) | TEXT) {
            return;
        }
        let message = format!("`{at}` gets as far as `{all}.length` here, and the last place of `{all}` is one before that.");
        let new = format!("{}..{}", self.spelled(start), self.spelled(end));
        self.found.push(Site { file: self.file, span: ast.nodes[range].span }.warning("W021", message).instead(new));
    }

    /// `1..last + 1` between whole numbers.
    pub(super) fn adds_one(&mut self, whole: NodeId, start: NodeId, end: NodeId) {
        let ast = self.ast();
        let sum = &ast.nodes[end];
        let &[last, one] = &sum.children[..] else { return };
        if ast.takes_last(whole) || sum.kind != N::Binary || self.text(sum.operator) != "+" || self.spelled(one) != "1" {
            return;
        }
        let span = Span { start: ast.nodes[start].span.start, end: sum.span.end };
        let new = format!("{} to {}", self.spelled(start), self.spelled(last));
        let message = format!("A range with `to` has its last number in it, so `{new}` says the same.");
        self.found.push(Site { file: self.file, span }.hint("W022", message).instead(new));
    }
}

/// Whether `all[at]` stands in there where it is always reached.
fn reads(ast: &Ast, id: NodeId, all: &str, at: &str) -> Way {
    let node = &ast.nodes[id];
    let spelled = |id: NodeId| bases::text(ast, Some(ast.nodes[id].span));
    if node.kind == N::Index && matches!(node.children[..], [list, index] if spelled(list) == all && spelled(index) == at) {
        return Way::Reads;
    }
    let sure = match node.kind {
        N::Lambda | N::Function => return Way::GoesOn,
        N::Try => 0,
        // Only the condition, or the first side of it, is always looked at.
        N::If | N::Conditional | N::While | N::Switch => 1,
        N::Binary if matches!(bases::text(ast, node.operator), "&&" | "||" | "??") => 1,
        N::For => node.children.len() - 1,
        _ => node.children.len(),
    };
    for &part in &node.children[..sure] {
        match reads(ast, part, all, at) {
            Way::GoesOn => {}
            way => return way,
        }
    }
    let leaves = matches!(node.kind, N::Break | N::Continue | N::Return | N::Throw);
    if leaves || node.children[sure..].iter().any(|&part| may_leave(ast, part)) { Way::MayLeave } else { Way::GoesOn }
}

fn may_leave(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    match node.kind {
        N::Break | N::Continue | N::Return | N::Throw => true,
        N::Lambda | N::Function => false,
        _ => node.children.iter().any(|&part| may_leave(ast, part)),
    }
}
