//! What `if animal is Dog` says about `animal` where it holds. Only the text is looked at, so the editor knows the
//! same as the compiler. Whether the name can change in between is for them to find out.
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};

/// In `within`, what `name` means is an object of the class that `question` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Narrowing {
    pub question: NodeId,
    pub name: NodeId,
    pub within: Span,
}

/// All of a file, one that lies in another behind it.
pub fn narrowings(ast: &Ast) -> Vec<Narrowing> {
    if !ast.nodes.iter().any(|node| node.kind == N::Is) {
        return vec![];
    }
    let mut found = vec![];
    for node in ast.nodes.iter().rev() {
        let c = &node.children;
        let mut holds = |condition: NodeId, truth: bool, within: Span| {
            let mut sure = vec![];
            facts(ast, condition, truth, &mut sure);
            found.extend(sure.into_iter().map(|(question, name)| Narrowing { question, name, within }));
        };
        match node.kind {
            N::If | N::Conditional if c.len() >= 2 => {
                holds(c[0], true, ast.nodes[c[1]].span);
                if let Some(&other) = c.get(2) {
                    holds(c[0], false, ast.nodes[other].span);
                }
            }
            N::While if c.len() == 2 => holds(c[0], true, ast.nodes[c[1]].span),
            N::Binary if c.len() == 2 && matches!(operator(ast, node), "&&" | "||") => {
                holds(c[0], operator(ast, node) == "&&", ast.nodes[c[1]].span);
            }
            // Behind an `if` that leaves, its condition didn't hold.
            N::Block => {
                for &statement in c {
                    let inner = &ast.nodes[statement];
                    if inner.kind == N::If && inner.children.len() == 2 && leaves(ast, inner.children[1]) {
                        let within = Span { start: inner.span.end, end: node.span.end };
                        holds(inner.children[0], false, within);
                    }
                }
            }
            _ => {}
        }
    }
    found.sort_by_key(|one| (one.within.start, std::cmp::Reverse(one.within.end)));
    found
}

fn operator<'a>(ast: &'a Ast, node: &hidl_syntax::Node) -> &'a str {
    node.operator.and_then(|span| span.text(ast.source())).unwrap_or("")
}

/// The questions that have the answer yes if `condition` came out as `truth`, and the names they are about.
fn facts(ast: &Ast, condition: NodeId, truth: bool, sure: &mut Vec<(NodeId, NodeId)>) {
    let node = &ast.nodes[condition];
    let c = &node.children;
    match (node.kind, operator(ast, node)) {
        (N::Group, _) if c.len() == 1 => facts(ast, c[0], truth, sure),
        (N::Unary, "!") => facts(ast, c[0], !truth, sure),
        (N::Binary, op @ ("&&" | "||")) if (op == "&&") == truth => {
            c.iter().for_each(|&part| facts(ast, part, truth, sure));
        }
        (N::Is, _) if truth && ast.nodes[c[0]].kind == N::Name => sure.push((condition, c[0])),
        _ => {}
    }
}

/// Whether nothing after this statement runs.
fn leaves(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    match node.kind {
        N::Return | N::Break | N::Continue => true,
        N::Block => node.children.last().is_some_and(|&last| leaves(ast, last)),
        N::If => node.children.len() == 3 && node.children[1..].iter().all(|&way| leaves(ast, way)),
        _ => false,
    }
}
