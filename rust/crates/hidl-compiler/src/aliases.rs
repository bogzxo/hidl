//! Type aliases, `type Percent = int in 0 to 100;`: what they stand for in each file that writes one.
//!
//! An alias is another name and never a type of its own. So everybody who reads a type gets it with the names replaced, see
//! [`File::type_text`], and the range that comes with one belongs to the declaration, see [`Resolution::limits`]. A program
//! without an alias has nothing of all this.
use super::*;
use hidl_syntax::NodeKind as N;
use std::borrow::Cow;
use std::ops::ControlFlow;

type Place = (usize, NodeId);

/// What the aliases in the types of a file stand for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aliased {
    /// By where it begins and ends, how a type is written without an alias.
    types: BTreeMap<(usize, usize), String>,
    /// By the declaration, the range that comes with its type.
    ranges: BTreeMap<NodeId, Place>,
}

impl File<'_> {
    /// How the type at `span` is written, without spaces if an alias stands in it.
    pub(crate) fn type_text(&self, span: Span) -> &str {
        self.without_aliases(span).unwrap_or_else(|| span.text(self.source).unwrap_or_default())
    }

    /// How the type at `span` is written without the aliases in it, if it has any.
    pub fn without_aliases(&self, span: Span) -> Option<&str> {
        self.aliased.types.get(&(span.start, span.end)).map(String::as_str)
    }

    /// Reads the type at `span` as if it stood in the file without the aliases. `None` for a type that has none.
    pub(crate) fn read_without<R>(&self, span: Span, read: impl FnOnce(&File<'_>, NodeId) -> R) -> Option<R> {
        let source = format!("var it: {} = 0;", self.without_aliases(span)?);
        let ast = hidl_syntax::parse(&source, Default::default()).ast;
        // What is around the others comes behind them.
        let ty = ast.nodes.iter().rposition(|node| node.kind == N::Type)?;
        let file = File { path: self.path.clone(), source: &source, ast, aliased: Aliased::default() };
        Some(read(&file, ty))
    }
}

impl Resolution<'_> {
    /// The range of what a declaration holds, with its file: the one behind its type, or the one that comes with the type.
    pub(crate) fn limits(&self, (file, declaration): Place) -> Option<Place> {
        let f = &self.files[file];
        f.ast.limits(declaration).map(|limits| (file, limits)).or_else(|| f.aliased.ranges.get(&declaration).copied())
    }
}

/// A part of a type: a word or a sign, or the name of a type that a script declares.
#[derive(Clone, Debug)]
enum Part {
    Text(String),
    Own(Slot),
}

impl Part {
    fn is(&self, text: &str) -> bool {
        matches!(self, Part::Text(own) if own == text)
    }
}

#[derive(Clone, Default)]
struct Meaning {
    parts: Vec<Part>,
    limits: Option<Place>,
}

impl Meaning {
    /// For what can't be told, so that it is no second mistake.
    fn unknown() -> Self {
        Self { parts: vec![Part::Text("dynamic".into())], limits: None }
    }
}

struct Aliases<'r, 's> {
    res: &'r Resolution<'s>,
    /// The types of scripts that the names in types mean.
    refs: BTreeMap<Place, Slot>,
    known: BTreeMap<Slot, Meaning>,
    /// The names that stand where a type is written.
    typed: BTreeSet<Place>,
    /// Those that are being found out just now, each needed by the one before.
    open: Vec<Slot>,
    /// Files that nobody has read yet and that are needed.
    missing: BTreeSet<usize>,
    errors: Vec<Diagnostic>,
}

/// Finds out what the aliases in all files that were read stand for. It gives the mistakes, and the files that have to be read
/// before it is certain.
pub(crate) fn settle(res: &mut Resolution<'_>) -> (Vec<Diagnostic>, BTreeSet<usize>) {
    for file in &mut res.files {
        file.aliased = Aliased::default();
    }
    let is_there = |file: &File<'_>| file.ast.top().any(|id| file.ast.nodes[id].kind == N::Alias);
    if !res.files.iter().any(is_there) {
        return Default::default();
    }
    let mut all = Aliases::new(res);
    let mut found = vec![];
    for file in 0..res.files.len() {
        if all.is_read(file) {
            found.push((file, all.file(file)));
        }
    }
    all.used_as_values();
    let (errors, missing) = (all.errors, all.missing);
    for (file, (aliased, names)) in found {
        res.files[file].aliased = aliased;
        res.file_scopes[file].behind = names;
    }
    (errors, missing)
}

impl<'r, 's> Aliases<'r, 's> {
    fn new(res: &'r Resolution<'s>) -> Self {
        let is_name = |r: &&Reference| {
            let node = &res.files[r.site.file].ast.nodes[r.node];
            node.kind == N::Path && node.name == Some(node.span)
        };
        let refs = res.references.iter().filter(is_name).filter_map(|r| match r.access {
            Access::Global(slot) => Some(((r.site.file, r.node), slot)),
            _ => None,
        });
        Self {
            res,
            refs: refs.collect(),
            known: BTreeMap::new(),
            typed: BTreeSet::new(),
            open: vec![],
            missing: BTreeSet::new(),
            errors: vec![],
        }
    }

    fn is_read(&self, file: usize) -> bool {
        self.res.part.as_ref().is_none_or(|part| part.read.contains(&file))
    }

    fn place(&self, slot: Slot) -> Place {
        let binding = self.res.binding(slot);
        (binding.site.file, binding.node)
    }

    fn is_alias(&self, slot: Slot) -> bool {
        let (file, node) = self.place(slot);
        self.res.files[file].ast.nodes[node].kind == N::Alias
    }

    /// The alias that a type consists of, but for a `?`.
    fn alias(&self, (file, ty): Place) -> Option<Slot> {
        let &path = self.res.files[file].ast.nodes[ty].children.first()?;
        self.refs.get(&(file, path)).copied().filter(|&slot| self.is_alias(slot))
    }

    fn meaning(&mut self, slot: Slot) -> Meaning {
        if let Some(known) = self.known.get(&slot) {
            return known.clone();
        }
        if let Some(first) = self.open.iter().position(|&open| open == slot) {
            self.circle(first);
            return Meaning::unknown();
        }
        let (file, node) = self.place(slot);
        if !self.is_read(file) {
            self.missing.insert(file);
            return Meaning::unknown();
        }
        self.open.push(slot);
        let ast = &self.res.files[file].ast;
        let meaning = match ty_of(ast, node) {
            Some(ty) => {
                let parts = self.parts((file, ty));
                let limits = ast.limits(node).map(|limits| (file, limits));
                Meaning { parts, limits: limits.or_else(|| self.alias((file, ty)).and_then(|alias| self.meaning(alias).limits)) }
            }
            None => Meaning::unknown(),
        };
        self.open.pop();
        self.known.insert(slot, meaning.clone());
        meaning
    }

    /// The aliases that are open from `first` on need each other.
    fn circle(&mut self, first: usize) {
        let mut all = self.open[first..].to_vec();
        let site = |slot: &Slot| self.res.binding(*slot).site;
        // It begins with the one that is written first, wherever somebody asked.
        let start = (0..all.len()).min_by_key(|&at| (site(&all[at]).file, site(&all[at]).span.start)).unwrap_or(0);
        all.rotate_left(start);
        let mut names: Vec<_> = all.iter().map(|&slot| format!("'{}'", self.res.binding(slot).name)).collect();
        let last = names.pop().unwrap_or_default();
        let message = match names.is_empty() {
            true => format!("{last} stands for itself, so it is no type"),
            false => format!("{} and {last} stand for each other, so none of them is a type", names.join(", ")),
        };
        let site = site(&all[0]);
        if !self.errors.iter().any(|error| error.site == site && error.code == "R004") {
            self.errors.push(site.error("R004", message));
        }
    }

    /// What a type consists of, without aliases.
    fn parts(&mut self, (file, ty): Place) -> Vec<Part> {
        let f = &self.res.files[file];
        let nodes = &f.ast.nodes;
        let (mut names, mut todo) = (BTreeMap::new(), vec![ty]);
        while let Some(id) = todo.pop() {
            match self.refs.get(&(file, id)) {
                Some(&slot) => drop(names.insert(nodes[id].span.start, (nodes[id].span.end, slot))),
                None => todo.extend(&nodes[id].children),
            }
        }
        let span = nodes[ty].span;
        let (mut all, mut read) = (vec![], span.start);
        // Where an alias begins that stands right in front.
        let mut before = None;
        for token in f.ast.tokens_in(span).iter().filter(|token| !token.kind.is_trivia() && token.span.start < span.end) {
            if token.span.start < read {
                continue;
            }
            let alias = before.take();
            if let Some(&(end, slot)) = names.get(&token.span.start) {
                read = end;
                if self.is_alias(slot) {
                    before = Some(all.len());
                    let meaning = self.meaning(slot);
                    all.extend(meaning.parts);
                } else {
                    all.push(Part::Own(slot));
                }
                continue;
            }
            let text = Span { end: token.span.end.min(span.end), ..token.span }.text(f.source).unwrap_or_default();
            if text == "?" {
                if let Some(alias) = alias {
                    without_result(&mut all, alias);
                }
                if all.last().is_some_and(|last| last.is("?")) {
                    continue;
                }
            }
            all.push(Part::Text(text.to_owned()));
        }
        all
    }

    /// How a type is written in a file. A type that the file can't name there gets into `names`.
    fn spelled(&self, file: usize, parts: &[Part], names: &mut BTreeMap<String, Slot>) -> String {
        let mut all = String::new();
        for part in parts {
            let word = match part {
                Part::Text(text) => text.clone(),
                Part::Own(slot) => self.name(file, *slot, names),
            };
            let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            if is_word(all.chars().last()) && is_word(word.chars().next()) {
                all.push(' ');
            }
            all.push_str(&word);
        }
        all
    }

    fn name(&self, file: usize, slot: Slot, names: &mut BTreeMap<String, Slot>) -> String {
        let name = &self.res.binding(slot).name;
        let ast = &self.res.files[file].ast;
        let is_parameter = || ast.nodes.iter().any(|node| node.kind == N::TypeParameter && node.name.and_then(|own| own.text(ast.source())) == Some(name));
        let name = match self.res.file_scopes[file].find(name) {
            Some(scopes::Found::One(own)) if own == slot && !is_parameter() => return name.clone(),
            None if !is_parameter() => name.clone(),
            // The file means something else by this name.
            _ => {
                let path = &self.res.files[slot.frame].path;
                format!("{}.{name}", path.rsplit_once('.').map_or(&**path, |(path, _)| path).replace('/', "."))
            }
        };
        names.insert(name.clone(), slot);
        name
    }

    /// What the aliases in a file stand for, and the types behind them that the file has no name for.
    fn file(&mut self, file: usize) -> (Aliased, BTreeMap<String, Slot>) {
        let ast = &self.res.files[file].ast;
        let (mut aliased, mut names) = (Aliased::default(), BTreeMap::new());
        // The types with an alias in them. What is inside of something has the smaller number.
        let mut with_alias = BTreeSet::new();
        // Those that stand behind the name of what they are the type of.
        let mut declared = BTreeSet::new();
        for (id, node) in ast.nodes.iter().enumerate() {
            match node.kind {
                N::Type => {
                    self.typed.extend(node.children.first().map(|&name| (file, name)));
                    if self.alias((file, id)).is_none() && !node.children.iter().any(|child| with_alias.contains(child)) {
                        continue;
                    }
                    with_alias.insert(id);
                    let parts = self.parts((file, id));
                    aliased.types.insert((node.span.start, node.span.end), self.spelled(file, &parts, &mut names));
                }
                N::Alias | N::Field | N::Parameter | N::Let | N::Var | N::Const | N::Function | N::Lambda => {
                    let Some((ty, alias)) = ty_of(ast, id).and_then(|ty| Some((ty, self.alias((file, ty))?))) else { continue };
                    declared.insert(ty);
                    let Some(limits) = self.meaning(alias).limits else { continue };
                    if let Some(own) = ast.limits(id) {
                        let message = format!("{}, so there can't be another one behind it", self.has_range(alias, limits));
                        self.errors.push(Site { file, span: ast.nodes[own].span }.error("T010", message));
                    } else if node.kind != N::Alias {
                        aliased.ranges.insert(id, limits);
                    }
                }
                N::Class | N::Interface | N::Extend => {
                    let what = if node.kind == N::Extend { "`extend` names the class itself" } else { "What a class builds on is named itself" };
                    for &ty in node.children.iter().filter(|&&child| ast.nodes[child].kind == N::Type) {
                        let Some(alias) = self.alias((file, ty)) else { continue };
                        declared.insert(ty);
                        let parts = self.meaning(alias).parts;
                        let own = self.spelled(file, &parts, &mut BTreeMap::new());
                        let message = format!("{what}, and `{}` is an alias. Write `{own}`", self.res.binding(alias).name);
                        self.errors.push(Site { file, span: ast.nodes[ty].span }.error("T010", message).instead(own));
                    }
                }
                _ => {}
            }
        }
        for &ty in with_alias.difference(&declared) {
            let Some(alias) = self.alias((file, ty)) else { continue };
            let meaning = self.meaning(alias);
            let Some(limits) = meaning.limits else { continue };
            let without = self.spelled(file, &meaning.parts, &mut BTreeMap::new());
            let message = format!(
                "{}, and nobody would look at it here. A range belongs to a field, a variable or a parameter. Write `{without}`, or make a \
                 `struct` with a field that has the range",
                self.has_range(alias, limits)
            );
            self.errors.push(Site { file, span: ast.nodes[ty].span }.error("T010", message));
        }
        (aliased, names)
    }

    /// `Percent` comes with a range, `in 0 to 100`
    fn has_range(&self, alias: Slot, (file, limits): Place) -> String {
        let f = &self.res.files[file];
        let range = f.ast.nodes[limits].span.text(f.source).unwrap_or_default();
        format!("`{}` comes with a range, `{range}`", self.res.binding(alias).name)
    }

    /// `Foe { hp: 3 }` with an alias, which only stands for a type where one is written.
    fn used_as_values(&mut self) {
        let res = self.res;
        for r in &res.references {
            let Access::Global(slot) = r.access else { continue };
            if !self.is_alias(slot) || self.typed.contains(&(r.site.file, r.node)) {
                continue;
            }
            let name = &res.binding(slot).name;
            let stands_for = self.meaning(slot);
            let mut hidden = BTreeMap::new();
            let own = self.spelled(r.site.file, &stands_for.parts, &mut hidden);
            let message = format!("`{name}` is an alias for `{own}`, and an alias only stands where a type is written.");
            let is_one = matches!(stands_for.parts[..], [Part::Own(_)]);
            let error = r.site.error("T010", if is_one { format!("{message} Write `{own}` here") } else { message });
            self.errors.push(if is_one && hidden.is_empty() { error.instead(own) } else { error });
        }
    }
}

/// The type aliases of a file, by their names, each with how the type is written that it stands for.
pub fn of_file(ast: &Ast) -> impl Iterator<Item = (&str, &str)> {
    let text = |span: Option<Span>| span.and_then(|span| span.text(ast.source())).map(str::trim);
    let all = ast.top().filter(|&id| ast.nodes[id].kind == N::Alias);
    all.filter_map(move |id| Some((text(ast.nodes[id].name)?, text(Some(ast.nodes[ty_of(ast, id)?].span))?)))
}

/// How the type of a declaration is written, where only its file is there. An alias of that file is replaced if the type
/// consists of nothing else, and every other one stays.
pub(crate) fn within_file(ast: &Ast, declaration: NodeId) -> Option<Cow<'_, str>> {
    let line = line_within(ast, declaration);
    let text = |id: NodeId| ast.nodes[ty_of(ast, id)?].span.text(ast.source()).map(str::trim);
    let ty = text(*line.last()?)?;
    let may_be_null = line.iter().any(|&id| text(id).is_some_and(|ty| ty.ends_with('?')));
    Some(if may_be_null && !ty.ends_with('?') { format!("{ty}?").into() } else { ty.into() })
}

/// The range of what a declaration holds, as far as its file alone says it.
pub(crate) fn limits_within(ast: &Ast, declaration: NodeId) -> Option<NodeId> {
    line_within(ast, declaration).into_iter().find_map(|id| ast.limits(id))
}

/// A declaration, the alias that is its type, the one that this stands for, and so on.
fn line_within(ast: &Ast, declaration: NodeId) -> Vec<NodeId> {
    let text = |span: Option<Span>| span.and_then(|span| span.text(ast.source())).map(str::trim);
    let mut line = vec![declaration];
    // One that stands for itself is a mistake of its own.
    while line.len() < 16 {
        let ty = ty_of(ast, line[line.len() - 1]).and_then(|ty| text(Some(ast.nodes[ty].span)));
        let Some(ty) = ty.map(|ty| ty.trim_end_matches('?').trim_end()) else { break };
        let is_it = |id: &NodeId| ast.nodes[*id].kind == N::Alias && text(ast.nodes[*id].name) == Some(ty);
        let Some(alias) = ast.top().find(is_it) else { break };
        line.push(alias);
    }
    line
}

/// The type behind the name of a declaration.
fn ty_of(ast: &Ast, id: NodeId) -> Option<NodeId> {
    ast.nodes[id].children.iter().copied().find(|&child| ast.nodes[child].kind == N::Type)
}

/// `Rule?` for `type Rule = func(int): bool;` is `func(int)?`, as the `?` would belong to the result otherwise.
fn without_result(all: &mut Vec<Part>, alias: usize) {
    if !all[alias..].first().is_some_and(|first| first.is("func")) {
        return;
    }
    let end = all[alias..].iter().try_fold((0, alias), |(depth, at), part| {
        let depth = depth + usize::from(part.is("(")) - usize::from(part.is(")"));
        if part.is(")") && depth == 0 { ControlFlow::Break(at) } else { ControlFlow::Continue((depth, at + 1)) }
    });
    if let ControlFlow::Break(end) = end {
        all.truncate(end + 1);
    }
}
