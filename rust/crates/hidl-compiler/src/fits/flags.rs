//! Fields that only remember what `once` and `when` remember by themselves.
use super::*;

/// How a field is used as such a memory.
enum Kept {
    /// `if near && !this.shown { this.shown = true; … }`, with the rest of the condition.
    Ran(String),
    /// `if low && !this.was_low { … } this.was_low = low;`, with that condition.
    Before(String),
    /// `if this.shown { return; } this.shown = true; …` at the beginning of a function, with its word in front of `func`.
    First(String),
}

impl Fits<'_, '_> {
    /// Offers `once` and `when` for a field that nothing else reads or sets.
    pub(super) fn flags(&mut self) {
        let mut found = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_some_and(|part| part.file != file) || self.is_of_engine((file, 0)) {
                continue;
            }
            for class in (0..f.ast.nodes.len()).filter(|&id| f.ast.nodes[id].kind == N::Class) {
                for flag in children(&f.ast, class, N::Var).filter(|&flag| is_flag(&f.ast, flag)) {
                    let name = bases::text(&f.ast, f.ast.nodes[flag].name);
                    let Some((at, kept)) = kept(&f.ast, class, name) else { continue };
                    // It is declared, asked for and set, and nothing else in the project has its name.
                    if self.times_named(name) != 3 {
                        continue;
                    }
                    let message = match kept {
                        Kept::Ran(rest) if rest.is_empty() => {
                            format!("'{name}' only remembers that this ran. A `once func` does that by itself.")
                        }
                        Kept::Ran(rest) => format!("'{name}' only remembers that this ran. `once` does that by itself, as in `once {rest} {{ … }}`."),
                        Kept::First(word) => {
                            format!("'{name}' only remembers that this ran. A `once {word}func` does that by itself, and `reset()` lets it run again.")
                        }
                        Kept::Before(rest) => {
                            format!("'{name}' only remembers whether this was true before. `when` does that by itself, as in `when {rest} {{ … }}`.")
                        }
                    };
                    found.push(Site { file, span: at }.hint("W017", message));
                }
            }
        }
        self.found.extend(found);
    }

    /// How often anything in the project has this name, the declaration among it.
    fn times_named(&self, name: &str) -> usize {
        let of = |f: &File<'_>| f.ast.nodes.iter().filter(|node| node.name.is_some() && bases::text(&f.ast, node.name) == name).count();
        self.res.files.iter().map(of).sum()
    }
}

/// Whether this is a `bool` that begins with `false` and that nobody sets from outside.
fn is_flag(ast: &Ast, flag: NodeId) -> bool {
    let node = &ast.nodes[flag];
    let starts = node.children.last().is_some_and(|&value| said(ast, value) == "false");
    starts && children(ast, flag, N::Annotation).next().is_none()
}

fn said(ast: &Ast, id: NodeId) -> &str {
    bases::text(ast, Some(ast.nodes[id].span))
}

/// What a line or a value is without what is only around it.
pub(super) fn inside(ast: &Ast, mut id: NodeId) -> NodeId {
    while matches!(ast.nodes[id].kind, N::Statement | N::Tail | N::Group)
        && let &[only] = nulls::parts(ast, id)
    {
        id = only;
    }
    id
}

/// Whether this is the field `name` of the object that the function belongs to.
fn is_own(ast: &Ast, id: NodeId, name: &str) -> bool {
    let node = &ast.nodes[inside(ast, id)];
    bases::text(ast, node.name) == name
        && match node.kind {
            N::Name => true,
            N::Member => said(ast, node.children[0]) == "this",
            _ => false,
        }
}

/// What a line puts into the field `name`.
fn put(ast: &Ast, line: NodeId, name: &str) -> Option<NodeId> {
    let node = &ast.nodes[inside(ast, line)];
    let &[to, value] = (node.kind == N::Assignment && bases::text(ast, node.operator) == "=").then_some(&node.children[..])? else { return None };
    is_own(ast, to, name).then(|| inside(ast, value))
}

/// The parts of a condition between its `&&`.
fn all_of(ast: &Ast, id: NodeId, into: &mut Vec<NodeId>) {
    let id = inside(ast, id);
    let node = &ast.nodes[id];
    if node.kind == N::Binary && bases::text(ast, node.operator) == "&&" {
        node.children.iter().for_each(|&part| all_of(ast, part, into));
    } else {
        into.push(id);
    }
}

/// Where the field `name` is asked for, and what for.
fn kept(ast: &Ast, class: NodeId, name: &str) -> Option<(Span, Kept)> {
    let mut open: Vec<_> = ast.nodes[class].children.iter().map(|&id| (id, None)).collect();
    while let Some((id, body_of)) = open.pop() {
        let node = &ast.nodes[id];
        // A loop goes through many things with one memory, and what runs on another core has no room for any.
        if matches!(node.kind, N::For | N::While | N::Lambda | N::Class) || bases::text(ast, node.operator) == "thread" {
            continue;
        }
        if node.kind == N::Block {
            for (at, &line) in node.children.iter().enumerate() {
                let next = node.children.get(at + 1).and_then(|&next| put(ast, next, name));
                let found = in_line(ast, inside(ast, line), next, name);
                if let Some(found) = found.or_else(|| leaves_at_once(ast, body_of.filter(|_| at == 0)?, inside(ast, line), next?, name)) {
                    return Some(found);
                }
            }
        }
        let body_of = (node.kind == N::Function).then_some(id);
        open.extend(node.children.iter().map(|&child| (child, body_of)));
    }
    None
}

/// `if this.shown { return; }` as the first line of `function`, with what the line behind it puts into the field.
fn leaves_at_once(ast: &Ast, function: NodeId, line: NodeId, next: NodeId, name: &str) -> Option<(Span, Kept)> {
    let word = bases::text(ast, ast.nodes[function].operator);
    // A hook of the engine keeps its name, and there `once` stands inside.
    if ast.nodes[line].kind != N::If || word == "on" || said(ast, next) != "true" {
        return None;
    }
    let &[asked, block] = nulls::parts(ast, line) else { return None };
    let &[only] = &ast.nodes[block].children[..] else { return None };
    let only = &ast.nodes[inside(ast, only)];
    let is_it = is_own(ast, asked, name) && only.kind == N::Return && only.children.is_empty();
    let word = if word.is_empty() { String::new() } else { format!("{word} ") };
    is_it.then_some((ast.nodes[asked].span, Kept::First(word)))
}

/// An `if` that asks for the field in its condition. `next` is what the line behind it puts into the field.
fn in_line(ast: &Ast, line: NodeId, next: Option<NodeId>, name: &str) -> Option<(Span, Kept)> {
    if ast.nodes[line].kind != N::If {
        return None;
    }
    let &[asked, block] = nulls::parts(ast, line) else { return None };
    let has = |id: NodeId, what: &str| nulls::within(ast, id).any(|id| bases::text(ast, ast.nodes[id].operator) == what);
    // `once` and `when` can't wait in what they ask.
    if has(asked, "await") {
        return None;
    }
    let mut parts = vec![];
    all_of(ast, asked, &mut parts);
    let is_it = |&part: &NodeId| {
        let node = &ast.nodes[part];
        node.kind == N::Unary && bases::text(ast, node.operator) == "!" && is_own(ast, node.children[0], name)
    };
    let at = parts.iter().position(is_it)?;
    let span = ast.nodes[parts.remove(at)].span;
    let rest = parts.iter().map(|&part| said(ast, part)).collect::<Vec<_>>().join(" && ");
    if let Some(value) = next {
        let is_same = !rest.is_empty() && said(ast, value).split_whitespace().eq(rest.split_whitespace());
        return is_same.then_some((span, Kept::Before(rest)));
    }
    let sets = |line: &NodeId| put(ast, *line, name).is_some_and(|value| said(ast, value) == "true");
    let lines = &ast.nodes[block].children;
    // At the end it only counts if every way leads there.
    let leaves = || {
        let goes = |id: NodeId| matches!(ast.nodes[id].kind, N::Return | N::Break | N::Continue | N::Throw);
        has(block, "await") || nulls::within(ast, block).any(goes)
    };
    let ran = lines.first().is_some_and(sets) || lines.last().is_some_and(sets) && !leaves();
    ran.then_some((span, Kept::Ran(rest)))
}
