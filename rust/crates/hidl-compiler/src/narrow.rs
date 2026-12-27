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
            // What a function requires is so in all of it.
            N::Function => {
                let body = c.last().filter(|&&body| ast.nodes[body].kind != N::Rule);
                for rule in c.iter().filter_map(|&part| ast.rule(part)).filter(|rule| rule.word == "requires") {
                    if let (Some(&body), None) = (body, rule.guard) {
                        holds(rule.condition, true, ast.nodes[body].span);
                    }
                }
            }
            N::Rule if let [condition, guard] = c[..] => holds(guard, true, ast.nodes[condition].span),
            N::Binary if c.len() == 2 && matches!(operator(ast, node), "&&" | "||") => {
                holds(c[0], operator(ast, node) == "&&", ast.nodes[c[1]].span);
            }
            // Behind an `if` that leaves, its condition didn't hold.
            N::Block => {
                for &statement in c {
                    let inner = &ast.nodes[statement];
                    // A `once` can go on although its condition holds, as it did what it does already.
                    if inner.kind == N::If && inner.operator.is_none() && inner.children.len() == 2 && leaves(ast, inner.children[1]) {
                        let within = Span { start: inner.span.end, end: node.span.end };
                        holds(inner.children[0], false, within);
                    }
                    // Nothing goes on behind an `assert` that isn't so.
                    if inner.kind == N::Assert
                        && let Some(&condition) = crate::nulls::parts(ast, statement).first()
                    {
                        holds(condition, true, Span { start: inner.span.end, end: node.span.end });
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

/// What to write where `object` has no such member although an `is` around it asked about the same. The answer only
/// counts for a name, and only if it is about one class.
pub(crate) fn advice(ast: &Ast, object: NodeId) -> Option<String> {
    let text = |id: NodeId| ast.nodes[id].span.text(ast.source());
    let (span, own) = (ast.nodes[object].span, text(object)?);
    let holds = |outer: Span, inner: Span| outer.start <= inner.start && inner.end <= outer.end;
    let mut around = ast.nodes.iter().filter(|node| match node.kind {
        N::If | N::Conditional | N::While => true,
        N::Binary => operator(ast, node) == "&&",
        _ => false,
    });
    let question = around.find_map(|node| {
        let (condition, then) = (ast.nodes[*node.children.first()?].span, ast.nodes[*node.children.get(1)?].span);
        // Behind a `!` it says what the name isn't.
        let is_denied = |of: Span| {
            let denies = |node: &hidl_syntax::Node| node.kind == N::Unary && operator(ast, node) == "!";
            ast.nodes.iter().any(|node| denies(node) && holds(condition, node.span) && holds(node.span, of))
        };
        let about = |one: &&hidl_syntax::Node| one.kind == N::Is && holds(condition, one.span) && text(one.children[0]) == Some(own);
        ast.nodes.iter().filter(|_| holds(then, span)).filter(about).find(|one| !is_denied(one.span))
    })?;
    if ast.nodes[object].kind != N::Name {
        let class = question.children.get(1).and_then(|&class| text(class))?;
        return Some(format!(" It could be another one by now. Write `let one = {own};` before, and then ask `one is {class}`."));
    }
    let counts = |one: &Narrowing| text(one.name) == Some(own) && holds(one.within, span);
    let known = narrowings(ast).iter().any(counts);
    (!known).then(|| " It can be of more than one class here. Ask for each in an `if` of its own.".to_owned())
}

/// Whether no way through this gets to its end.
pub(crate) fn leaves(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    // In an editor an `@if` may stand in front of a statement.
    let c = crate::nulls::parts(ast, id);
    let is = |id: NodeId, word: &str| ast.nodes[id].span.text(ast.source()).map(str::trim) == Some(word);
    match node.kind {
        N::Return | N::Throw | N::Break | N::Continue => true,
        N::Block => c.iter().any(|&child| leaves(ast, child)),
        N::While => c.len() == 2 && is(c[0], "true") && !breaks(ast, c[1]),
        N::Statement | N::Tail | N::Group => c.last().is_some_and(|&last| leaves(ast, last)),
        N::If => c.len() == 3 && leaves(ast, c[1]) && leaves(ast, c[2]),
        N::Try => c.len() == 2 && c.iter().all(|&way| leaves(ast, way)),
        N::Switch => {
            let body = |&arm: &NodeId| ast.nodes[arm].children.last().copied();
            // The last arm is `_ => …` without a condition.
            let takes_all = c.last().is_some_and(|&arm| match ast.nodes[arm].children[..] {
                [pattern, _] => is(pattern, "_"),
                _ => false,
            });
            takes_all && c[1..].iter().all(|arm| body(arm).is_some_and(|body| leaves(ast, body)))
        }
        _ => false,
    }
}
/// Whether there is a `break` in the body of a loop that ends this one.
fn breaks(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    match node.kind {
        N::Break => true,
        N::While | N::For | N::Function | N::Lambda | N::Class => false,
        _ => node.children.iter().any(|&child| breaks(ast, child)),
    }
}
