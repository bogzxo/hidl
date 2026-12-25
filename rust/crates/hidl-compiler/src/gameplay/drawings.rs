//! `debug.line(…)` and what else a script draws for its author. A published game has none of it: the whole statement goes,
//! together with its arguments.
use super::{
    Finding, Own,
    schema::{D2, D3, MemberKind},
    text,
};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::{collections::BTreeSet, ops::Range};

const NAME: &str = "debug";

/// The functions of the engine that nobody stands in front of, and what a list has, as far as they change something.
const CHANGING: [&str; 12] = [
    "spawn",
    "destroy",
    "quit",
    "change_scene",
    "save",
    "play_sound",
    "tween",
    "push",
    "pop",
    "remove",
    "clear",
    "insert",
];

/// Every call such as `debug.line(…)`.
fn calls(ast: &Ast) -> impl Iterator<Item = (NodeId, Span)> {
    ast.nodes.iter().enumerate().filter_map(|(id, node)| {
        let callee = &ast.nodes[*node.children.first().filter(|_| node.kind == N::Call)?];
        let root = &ast.nodes[*callee
            .children
            .first()
            .filter(|_| callee.kind == N::Member)?];
        (root.kind == N::Name && text(ast, Some(root.span)) == Some(NAME))
            .then_some((id, root.span))
    })
}

/// The statement that is this call and nothing else, with what it stands in.
fn statement(ast: &Ast, call: NodeId) -> Option<(NodeId, NodeId)> {
    // Whoever holds a node comes behind it.
    let holder = |id: NodeId| {
        let all = ast.nodes.iter().enumerate().skip(id);
        all.filter(|(_, node)| node.children.contains(&id))
            .map(|(holder, _)| holder)
            .next()
    };
    let statement =
        holder(call).filter(|&id| matches!(ast.nodes[id].kind, N::Statement | N::Tail))?;
    Some((statement, holder(statement)?))
}

/// The namespace in this declaration, as `Game.Items`.
fn space(ast: &Ast, declaration: &hidl_syntax::Node) -> Option<String> {
    let path = ast.nodes[*declaration.children.first()?].span;
    Some(path.text(ast.source())?.split_whitespace().collect())
}

/// The namespace of a file, which is that of its project if it names none.
fn space_of(ast: &Ast, project: Option<&str>) -> Option<String> {
    let mut top = ast.nodes[ast.root].children.iter().map(|&id| &ast.nodes[id]);
    let named = top.find(|node| node.kind == N::Namespace);
    named.and_then(|node| space(ast, node)).or_else(|| project.map(str::to_owned))
}

/// Whether other files of its namespace see something in it by that name.
fn declares(ast: &Ast) -> bool {
    let mut top = ast.nodes[ast.root].children.iter().map(|&id| &ast.nodes[id]);
    top.any(|node| text(ast, node.name) == Some(NAME))
}

/// Whether the file has something of its own by that name. `spaces` are the namespaces that have.
fn is_taken(ast: &Ast, own: Option<&str>, spaces: &BTreeSet<String>) -> bool {
    if own.is_some_and(|own| spaces.contains(own)) {
        return true;
    }
    ast.nodes.iter().any(|node| match node.kind {
        N::Import => {
            let source = node.span.text(ast.source()).unwrap_or("");
            !source.contains("horizon.hor\"")
                && ast
                    .tokens_in(node.span)
                    .iter()
                    .any(|token| token.span.text(ast.source()) == Some(NAME))
        }
        // `using Tools;` brings everything in, and `using Tools.{debug};` what it names.
        N::Using => match &node.children[..] {
            [_] => space(ast, node).is_some_and(|space| spaces.contains(&space)),
            [_, named @ ..] => named.iter().any(|&name| text(ast, Some(ast.nodes[name].span)) == Some(NAME)),
            [] => false,
        },
        N::Let
        | N::Var
        | N::Const
        | N::Pattern
        | N::Binding
        | N::Parameter
        | N::For
        | N::Function
        | N::Class
        | N::Shape
        | N::Enum
        | N::Union => text(ast, node.name) == Some(NAME),
        _ => false,
    })
}

/// The scripts of a program as a published game has them, or nothing for those that stay as they are. It takes all
/// scripts at once, each with the namespace of its project, because one file may have a `debug` that another one uses.
///
/// No byte moves: what is left out becomes blank. A script with mistakes in its syntax stays as it is, and whoever
/// compiles it reports them.
pub fn undrawn(files: &[(Option<&str>, &str)]) -> Vec<Option<String>> {
    let mut out = vec![None; files.len()];
    if !files.iter().any(|(_, source)| source.contains("debug.")) {
        return out;
    }
    let read = |&(project, source): &(Option<&str>, &str)| {
        let parsed = source.contains(NAME).then(|| crate::parsed::one(source)).flatten()?;
        let own = space_of(&parsed.ast, project);
        parsed.errors.is_empty().then_some((parsed, own))
    };
    let read: Vec<_> = files.iter().map(read).collect();
    let declaring = read.iter().flatten().filter(|(parsed, _)| declares(&parsed.ast));
    let spaces: BTreeSet<_> = declaring.filter_map(|(_, own)| own.clone()).collect();
    for ((out, file), (_, source)) in out.iter_mut().zip(&read).zip(files) {
        let Some((parsed, own)) = file else { continue };
        let places = left_out(&parsed.ast);
        if places.is_empty() || is_taken(&parsed.ast, own.as_deref(), &spaces) {
            continue;
        }
        let mut text = source.as_bytes().to_vec();
        for (place, _) in &places {
            text[place.clone()].iter_mut().filter(|byte| !matches!(byte, b'\n' | b'\r')).for_each(|byte| *byte = b' ');
        }
        // Behind an `if` something has to stand, unless that went as well.
        for (place, _) in places.iter().filter(|(_, needs_block)| *needs_block) {
            text[place.start..place.start + 2].copy_from_slice(b"{}");
        }
        *out = Some(String::from_utf8(text).expect("only whole tokens became blanks"));
    }
    out
}

/// Which bytes go, and whether an empty block has to stand there, because something such as an `if` needs a statement.
fn left_out(ast: &Ast) -> Vec<(Range<usize>, bool)> {
    let out = |(call, _)| {
        let (statement, holder) = statement(ast, call)?;
        let span = ast.nodes[statement].span;
        let next = ast
            .tokens
            .partition_point(|token| token.span.start < span.end);
        let semicolon = ast
            .tokens
            .get(next)
            .filter(|token| token.span.text(ast.source()) == Some(";"));
        let end = semicolon.map_or(span.end, |token| token.span.end);
        Some((
            span.start..end,
            !matches!(ast.nodes[holder].kind, N::Block | N::File),
        ))
    };
    calls(ast).filter_map(out).collect()
}

/// Says where such a call isn't a statement of its own, so that it can't be left out, and where leaving it out would
/// change the game.
pub fn check(ast: &Ast, shadowed: &dyn Fn(usize) -> Option<Own>) -> Vec<Finding> {
    let mut findings = vec![];
    if !ast.source().contains("debug.") {
        return findings;
    }
    for (call, root) in calls(ast).filter(|(_, root)| shadowed(root.start).is_none()) {
        let node = &ast.nodes[call];
        if statement(ast, call).is_none() {
            let shown = ast.nodes[node.children[0]]
                .span
                .text(ast.source())
                .unwrap_or(NAME);
            let message = format!(
                "`{shown}(…)` gives nothing and has to be a statement of its own, such as `{{ {shown}(…); }}`, because a \
                 published game leaves it out."
            );
            findings.push(Finding {
                span: root,
                code: "T010",
                message,
                suggestion: None,
            });
            continue;
        }
        let mut seen = BTreeSet::new();
        if let Some(by) = node.children[1..]
            .iter()
            .find_map(|&given| changes(ast, given, &mut seen))
        {
            let shown = ast.nodes[ast.nodes[by].children[0]]
                .span
                .text(ast.source())
                .unwrap_or("");
            let message = format!(
                "A published game leaves this line out, and `{shown}(…)` with it, which changes the game. Call it before, \
                 as in `let value = {shown}(…);`."
            );
            findings.push(Finding {
                span: ast.nodes[by].span,
                code: "W004",
                message,
                suggestion: None,
            });
        }
    }
    findings
}

/// The first call below `id` that changes something of the game, as far as this file tells.
fn changes(ast: &Ast, id: NodeId, seen: &mut BTreeSet<NodeId>) -> Option<NodeId> {
    let node = &ast.nodes[id];
    if node.kind == N::Call {
        let callee = &ast.nodes[node.children[0]];
        let name = text(ast, callee.name.or(Some(callee.span))).unwrap_or("");
        let own = |&(_, node): &(NodeId, &hidl_syntax::Node)| {
            node.kind == N::Function && text(ast, node.name) == Some(name)
        };
        let changing = match ast.nodes.iter().enumerate().find(own) {
            Some((function, _)) => seen.insert(function) && writes(ast, function, seen),
            None => {
                CHANGING.contains(&name)
                    || callee
                        .span
                        .text(ast.source())
                        .is_some_and(|callee| callee.starts_with("random."))
                    || callee.kind == N::Member && is_of_engine(name)
            }
        };
        if changing {
            return Some(id);
        }
    }
    node.children
        .iter()
        .find_map(|&child| changes(ast, child, seen))
}

/// Whether a function of the script writes something that isn't its own, or calls what does.
fn writes(ast: &Ast, function: NodeId, seen: &mut BTreeSet<NodeId>) -> bool {
    let mut todo = vec![function];
    let (mut own, mut written) = (BTreeSet::new(), vec![]);
    while let Some(id) = todo.pop() {
        let node = &ast.nodes[id];
        match node.kind {
            N::Let | N::Var | N::Parameter | N::For => own.extend(text(ast, node.name)),
            N::Assignment => {
                let target = &ast.nodes[node.children[0]];
                if target.kind != N::Name {
                    return true;
                }
                written.extend(text(ast, Some(target.span)));
            }
            _ => {}
        }
        todo.extend(&node.children);
    }
    written.iter().any(|name| !own.contains(name))
        || ast.nodes[function]
            .children
            .iter()
            .any(|&child| changes(ast, child, seen).is_some())
}

/// Whether a function of the engine by this name is there for what it does and gives no answer.
fn is_of_engine(name: &str) -> bool {
    let of = |schema: &'static super::schema::EngineSchema| {
        let components = schema
            .components
            .iter()
            .flat_map(|component| component.members);
        components.chain(schema.roots.iter().flat_map(|root| root.members))
    };
    let mut all = of(&D2).chain(of(&D3));
    all.any(|member| {
        member.name == name
            && member.kind == MemberKind::Method
            && (member.ty == "void" || name.starts_with("set_"))
    })
}
