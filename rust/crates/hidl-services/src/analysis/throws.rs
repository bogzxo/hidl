//! What a function can throw, for its hover and the completion. The type of a function doesn't say it.
use super::queries::{Db, Source, Workspace, is_document, links, parse};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// The most texts that are shown.
const MOST: usize = 3;
/// A function: its file and where its name starts.
type Function = (Source, usize);

/// What a function does itself, outside of every `try` that would take it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Own {
    /// What it throws. A text that isn't written there is empty.
    texts: Vec<String>,
    calls: Vec<Call>,
    /// It is a `thread func`, whose error comes where somebody waits for its task.
    gives_task: bool,
    /// It waits for a task that it has in a name, `let work = load(); await work`.
    waits: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Call {
    function: Function,
    is_awaited: bool,
}

/// What the function whose name is at `name` can throw, as a sentence.
pub(super) fn said(db: &dyn Db, file: Source, name: Span) -> Option<String> {
    let texts = thrown(db, *file.workspace(db)).get(file.path(db))?.get(&name.start)?;
    let known: Vec<_> = texts.iter().filter(|text| !text.is_empty()).map(|text| format!("`{text}`")).collect();
    let shown = known.len().min(MOST);
    let more = match texts.len() - shown {
        0 => None,
        1 if shown == 0 => Some("an error".to_owned()),
        1 => Some("another error".to_owned()),
        more => Some(format!("one of {more} other errors")),
    };
    let mut parts: Vec<_> = known.into_iter().take(MOST).chain(more).collect();
    let last = parts.pop()?;
    Some(match parts.is_empty() {
        true => format!("Can throw {last}."),
        false => format!("Can throw {} or {last}.", parts.join(", ")),
    })
}

/// By the file and the start of the name, what each function that can throw something throws, itself or through others.
#[salsa::tracked(returns(ref))]
fn thrown(db: &dyn Db, workspace: Workspace) -> BTreeMap<String, BTreeMap<usize, Vec<String>>> {
    let is_script = |path: &str| !is_document(path) && !hidl_syntax::files::is_data(path);
    let files = || workspace.files(db).iter().filter(|(path, _)| is_script(path)).map(|(_, &file)| file);
    // To know who calls whom takes a look at the whole project, and many throw nothing.
    if !files().any(|file| throws(db, file)) {
        return BTreeMap::new();
    }
    let functions: Vec<(Function, &Own)> =
        files().flat_map(|file| own(db, file).iter().map(move |(start, own)| ((file, *start), own))).collect();
    let by_name: HashMap<Function, &Own> = functions.iter().copied().collect();
    let mut callers: HashMap<Function, Vec<Function>> = HashMap::new();
    for &(caller, own) in &functions {
        for call in &own.calls {
            if by_name.get(&call.function).is_some_and(|called| call.is_awaited || own.waits || !called.gives_task) {
                callers.entry(call.function).or_default().push(caller);
            }
        }
    }
    let mut all: BTreeMap<String, BTreeMap<usize, Vec<String>>> = BTreeMap::new();
    let mut add = |(file, start): Function, texts: &[String]| {
        let there = all.entry(file.path(db).to_owned()).or_default().entry(start).or_default();
        for text in texts {
            if !there.contains(text) {
                there.push(text.clone());
            }
        }
    };
    // Its own come first.
    let throwing = || functions.iter().filter(|(_, own)| !own.texts.is_empty());
    throwing().for_each(|&(function, own)| add(function, &own.texts));
    for &(function, own) in throwing() {
        let mut seen = HashSet::from([function]);
        let mut waiting = VecDeque::from([function]);
        while let Some(function) = waiting.pop_front() {
            for &caller in callers.get(&function).into_iter().flatten() {
                if seen.insert(caller) {
                    add(caller, &own.texts);
                    waiting.push_back(caller);
                }
            }
        }
    }
    all
}

#[salsa::tracked(returns(copy))]
fn throws(db: &dyn Db, file: Source) -> bool {
    parse(db, file).ast.nodes.iter().any(|node| node.kind == N::Throw)
}

/// The functions of a file by where their names start.
#[salsa::tracked(returns(ref))]
fn own(db: &dyn Db, file: Source) -> Vec<(usize, Own)> {
    let ast = &parse(db, file).ast;
    let target = |byte| links(db, file).target(byte);
    let functions = ast.nodes.iter().filter(|node| node.kind == N::Function);
    let named = functions.filter_map(|node| {
        let mut walk = Walk { ast, target: &target, caught: Vec::new(), own: Own::default() };
        walk.own.gives_task = matches!(walk.text(node.operator), "async" | "thread");
        walk.all(&node.children);
        Some((node.name?.start, walk.own))
    });
    named.collect()
}

struct Walk<'a> {
    ast: &'a Ast,
    target: &'a dyn Fn(usize) -> Option<Function>,
    /// The names of the errors that a `catch` around it holds, which are those of its first side.
    caught: Vec<&'a str>,
    own: Own,
}
impl<'a> Walk<'a> {
    fn text(&self, span: Option<Span>) -> &'a str {
        span.and_then(|span| span.text(self.ast.source())).unwrap_or("").trim()
    }

    fn all(&mut self, nodes: &[NodeId]) {
        nodes.iter().for_each(|&id| self.node(id, false));
    }

    fn node(&mut self, id: NodeId, is_awaited: bool) {
        let node = &self.ast.nodes[id];
        match node.kind {
            // These run when somebody calls them.
            N::Function | N::Lambda => {}
            N::Throw => {
                if let Some(&value) = node.children.first() {
                    self.throw(value);
                }
                self.all(&node.children);
            }
            N::Try if let &[first, second] = &node.children[..] => {
                let name = self.text(node.name);
                if !name.is_empty() && self.passes_on(second, name) {
                    self.node(first, false);
                }
                self.caught.push(name);
                self.node(second, false);
                self.caught.pop();
            }
            N::Unary if self.text(node.operator) == "await" => {
                self.own.waits |= node.children.iter().any(|&id| self.ast.nodes[id].kind != N::Call);
                node.children.iter().for_each(|&id| self.node(id, true));
            }
            N::Call => {
                let name = node.children.first().and_then(|&called| self.ast.nodes[called].name);
                if let Some(function) = name.and_then(|name| (self.target)(name.start)) {
                    self.own.calls.push(Call { function, is_awaited });
                }
                self.all(&node.children);
                // One that goes through a list, as in `lines.map(line => read(line))`, runs here.
                for &argument in &node.children {
                    let argument = &self.ast.nodes[argument];
                    let value = argument.children.last().filter(|_| argument.kind == N::Argument);
                    let value = value.map_or(argument, |&value| &self.ast.nodes[value]);
                    if value.kind == N::Lambda && !matches!(self.text(value.operator), "async" | "thread") {
                        self.all(&value.children);
                    }
                }
            }
            _ => self.all(&node.children),
        }
    }

    fn throw(&mut self, value: NodeId) {
        let node = &self.ast.nodes[value];
        let written = self.text(Some(node.span));
        if node.kind == N::Name && self.caught.contains(&written) {
            return;
        }
        let holes = written.strip_prefix("$\"").and_then(|rest| rest.strip_suffix('"'));
        let text = hidl_syntax::unquote(written).or_else(|| holes.map(str::to_owned)).unwrap_or_default();
        let mut line = text.lines().next().unwrap_or("").replace('`', "'");
        if let Some((end, _)) = line.char_indices().nth(80) {
            line.truncate(end);
            line.push('…');
        }
        if !self.own.texts.contains(&line) {
            self.own.texts.push(line);
        }
    }

    /// Whether the error called `name` is thrown again somewhere in `id`.
    fn passes_on(&self, id: NodeId, name: &str) -> bool {
        let node = &self.ast.nodes[id];
        let is_it = |&value: &NodeId| self.ast.nodes[value].kind == N::Name && self.text(Some(self.ast.nodes[value].span)) == name;
        node.kind == N::Throw && node.children.first().is_some_and(is_it)
            || node.children.iter().any(|&child| self.passes_on(child, name))
    }
}
