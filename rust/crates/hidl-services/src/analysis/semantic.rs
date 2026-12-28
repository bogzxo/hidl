use super::*;
use hidl_compiler::{Resolution, Site, Slot, library, packages::Visibility};
use hidl_syntax::{Ast, NodeId, TokenKind as K};
use queries::{Db, location, parse};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Symbol {
    pub file: Source,
    pub node: NodeId,
    pub span: Span,
    pub name: String,
    pub kind: N,
    pub ty: Option<String>,
    pub required: bool,
}
#[salsa::tracked(returns(ref))]
fn with_docs(db: &dyn Db, file: Source) -> Ast {
    let options = hidl_syntax::ParseOptions {
        retain_trivia: true,
    };
    std::sync::Arc::unwrap_or_clone(hidl_syntax::parse(file.text(db), options).ast)
}

/// The comment in front of the declaration whose name is at `name`, and what it is set to there.
pub(super) fn declared(db: &dyn Db, file: Source, name: Span) -> (Option<String>, Option<String>) {
    let ast = with_docs(db, file);
    // The name on its own is a node as well, in front of what it names.
    let Some(id) = ast.nodes.iter().rposition(|node| node.name == Some(name)) else {
        return (None, None);
    };
    let node = &ast.nodes[id];
    if node.kind == N::Try {
        return (library::made(library::ERROR).map(|made| made.doc.to_owned()), None);
    }
    let value = node.children.last().map(|&value| &ast.nodes[value]);
    let value = value.filter(|value| !matches!(value.kind, N::Type | N::Limits) && value.span.start > name.end);
    let value = value
        .and_then(|value| value.span.text(ast.source()))
        .map(str::to_owned);
    (ast.documentation(id, ast.source()), value)
}

/// What there is to say about the declaration whose name is at `name`: the comment in front of it, and what it can throw.
pub(super) fn documented(db: &dyn Db, file: Source, name: Span) -> Option<String> {
    let parts = [declared(db, file, name).0, throws::said(db, file, name)];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

impl Symbol {
    /// The parameter of this name, if a function or a class with one is what is declared here.
    pub fn parameter(&self, db: &dyn Db, name: &str) -> Option<Self> {
        let ast = &parse(db, self.file).ast;
        let declared = ast.nodes.get(self.node).filter(|node| matches!(node.kind, N::Function | N::Class))?;
        let own = |id: NodeId| ast.nodes[id].name.filter(|own| own.text(ast.source()) == Some(name));
        let is_it = |&id: &NodeId| ast.nodes[id].kind == N::Parameter && own(id).is_some();
        let parameter = declared.children.iter().copied().find(is_it)?;
        Some(Self::new(self.file, ast, parameter, own(parameter)?))
    }
    pub fn new(file: Source, ast: &Ast, id: NodeId, span: Span) -> Self {
        let node = &ast.nodes[id];
        let mut ty = node
            .children
            .iter()
            .map(|&i| &ast.nodes[i])
            .find(|n| n.kind == N::Type)
            .and_then(|n| n.span.text(ast.source()))
            .map(str::to_owned);
        if ty.is_none()
            && matches!(node.kind, N::Let | N::Var | N::Const | N::Field)
            && let Some(&last) = node.children.last()
        {
            let expr = &ast.nodes[last];
            if expr.kind == N::Literal {
                ty = ast
                    .tokens_in(expr.span)
                    .first()
                    .and_then(|t| match t.kind {
                        K::Decimal | K::Hex => Some("int"),
                        K::Real => Some("float"),
                        K::String => Some("text"),
                        _ if matches!(t.span.text(ast.source()), Some("true" | "false")) => {
                            Some("bool")
                        }
                        _ => None,
                    })
                    .map(str::to_owned);
            } else if matches!(expr.kind, N::Construction | N::Call)
                && let Some(&c) = expr.children.first()
            {
                // `Point(..)`/`Point { .. }` construct a `Point`; a call to a
                // function such as `collatz(27)` returns its result type,
                // which `infer` takes from the callee's declaration.
                ty = ast.nodes[c]
                    .span
                    .text(ast.source())
                    .filter(|name| {
                        expr.kind == N::Construction
                            || name.chars().next().is_some_and(char::is_uppercase)
                    })
                    .map(str::to_owned);
            }
        }
        if node.kind == N::Try {
            ty = Some(library::ERROR.to_owned());
        }
        let name = span.text(ast.source()).unwrap().to_owned();
        let required = node.kind == N::Field
            && !ty.as_deref().is_some_and(|t| t.ends_with('?'))
            && !ast
                .tokens_in(node.span)
                .iter()
                .any(|t| t.span.text(ast.source()) == Some("="));
        Self {
            file,
            node: id,
            span,
            name,
            // It is read like a field, and shown like one.
            kind: if node.is_computed(ast.source()) {
                N::Computed
            } else {
                node.kind
            },
            ty,
            required,
        }
    }
    pub fn location(&self, db: &dyn Db) -> Location {
        location(db, self.file, self.span)
    }
    pub fn hover(&self, db: &dyn Db) -> Hover {
        if self.kind == N::Try {
            // The name in `catch (error)`.
            return Hover {
                name: self.name.clone(),
                declaration: format!("{}: {}", self.name, library::ERROR),
                documentation: library::made(library::ERROR).map(|made| made.doc.to_owned()),
                definition: self.location(db),
            };
        }
        let ast = with_docs(db, self.file);
        let n = &ast.nodes[self.node];
        // What stands behind an `ensures`.
        if self.kind == N::Rule {
            let function = ast.nodes.iter().find(|node| node.kind == N::Function && node.children.contains(&self.node));
            let name = function.and_then(|function| function.name?.text(ast.source()));
            return Hover {
                name: self.name.clone(),
                declaration: self.name.clone(),
                documentation: name.map(|name| format!("The result of `{name}`.")),
                definition: self.location(db),
            };
        }
        // Its rules belong to the head of a function, and in them can stand a function as well.
        let body = n.children.last().map(|&body| &ast.nodes[body]).filter(|body| {
            self.kind == N::Function && !matches!(body.kind, N::Parameter | N::Type | N::Limits | N::Rule | N::TypeParameter | N::Annotation)
        });
        let end = if let Some(body) = body {
            body.span.start
        } else if matches!(
            self.kind,
            N::Function | N::Shape | N::Class | N::Interface | N::Enum | N::Union
        ) {
            ast.tokens_in(n.span)
                .iter()
                .find(|t| matches!(t.span.text(ast.source()), Some("{" | "=>")))
                .map(|t| t.span.start)
                .unwrap_or(n.span.end)
        } else {
            n.span.end
        };
        let text = ast.source()[n.span.start..end].trim();
        let text = body.and_then(|_| text.strip_suffix("=>")).map_or(text, str::trim_end);
        // The body in braces of a computed member says nothing on one line.
        let text = match self.kind {
            N::Computed => text
                .split_once("=> {")
                .map_or(text, |(before, _)| before.trim_end()),
            _ => text,
        };
        let mut declaration = text.chars().take(240).collect::<String>();
        if declaration.len() < text.len() {
            declaration.push('…');
        }
        Hover {
            name: self.name.clone(),
            declaration,
            documentation: {
                let comment = ast.documentation(self.node, ast.source()).or_else(|| self.called(ast));
                let parts: Vec<_> = [comment, throws::said(db, self.file, self.span)].into_iter().flatten().collect();
                (!parts.is_empty()).then(|| parts.join("\n\n"))
            },
            definition: self.location(db),
        }
    }
    /// When the engine calls this function of a behaviour, if it is one of those.
    fn called(&self, ast: &Ast) -> Option<String> {
        let schemas = [
            &hidl_compiler::gameplay::schema::D2,
            &hidl_compiler::gameplay::schema::D3,
        ];
        let mut calls = schemas.iter().flat_map(|schema| schema.calls);
        let call = calls.find(|call| self.kind == N::Function && call.name == self.name)?;
        let of_behaviour = |node: &hidl_syntax::Node| {
            let word = ast
                .tokens_in(node.span)
                .iter()
                .find(|t| !t.kind.is_trivia());
            node.kind == N::Class
                && node.children.contains(&self.node)
                && word.and_then(|t| t.span.text(ast.source())) == Some("behaviour")
        };
        ast.nodes
            .iter()
            .any(of_behaviour)
            .then(|| call.doc.to_owned())
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub globals: BTreeMap<String, Symbol>,
    locals: Vec<(Span, Symbol)>,
    links: BTreeMap<usize, Symbol>,
    pub diagnostics: Vec<Diagnostic>,
    fields: Members,
}
impl Model {
    pub fn errors(diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            diagnostics,
            ..Self::default()
        }
    }
    pub fn visible(&self, byte: usize) -> BTreeMap<&str, &Symbol> {
        let mut visible = self
            .globals
            .values()
            .map(|s| (s.name.as_str(), s))
            .collect::<BTreeMap<_, _>>();
        for (span, s) in &self.locals {
            if span.start <= byte && byte < span.end {
                visible.insert(&s.name, s);
            }
        }
        visible
    }
}

/// What is found by going through all files of a resolution.
pub(super) struct Checked {
    shapes: Vec<hidl_compiler::Diagnostic>,
    /// C001 to C005.
    isolation: Vec<hidl_compiler::Diagnostic>,
}
impl Checked {
    pub fn of(res: &Resolution<'_>) -> Self {
        let isolation = if res.errors.is_empty() { hidl_compiler::isolation::check(res) } else { vec![] };
        Self { shapes: hidl_compiler::shapes::analyze(res).errors, isolation }
    }
}

pub(super) fn extract(
    db: &dyn Db,
    file: Source,
    res: &Resolution<'_>,
    paths: &BTreeMap<String, Source>,
    typing_mode: hidl_compiler::TypingMode,
    checked: &Checked,
) -> Model {
    let mut model = Model::default();
    let source = |i: usize| paths[&res.files[i].path];
    let position = |site: Site| location(db, source(site.file), site.span);
    let Some(index) = res.files.iter().position(|f| paths[&f.path] == file) else {
        return model;
    };
    let symbol = |slot: Slot| symbol_at(res, slot, &source);
    let ast = &res.files[index].ast;
    // A class has its static members, and no file names them alone.
    for (name, s) in res.file_scopes[index]
        .iter()
        .filter(|(name, _)| !name.contains('.'))
    {
        model.globals.insert(name.to_owned(), symbol(s));
    }
    let mut scopes = vec![ast.nodes[ast.root].span; ast.nodes.len()];
    // A name of a block is there from the end of its declaration on.
    let mut from = vec![0; ast.nodes.len()];
    let declares = |kind: N| matches!(kind, N::Let | N::Var | N::Const);
    for (id, n) in ast.nodes.iter().enumerate().rev() {
        let scope = if matches!(
            n.kind,
            N::Function
                | N::Lambda
                | N::Block
                | N::For
                | N::Arm
                | N::Class
                | N::Shape
                | N::Interface
                | N::Handler
                | N::Event
                | N::If
                | N::While
        ) {
            let mut span = n.span;
            if ast.source()[span.end..].trim().is_empty()
                && !ast.source()[..span.end].ends_with(['}', ';'])
            {
                span.end = ast.source().len() + 1;
            } else if n.kind == N::Lambda && !ast.source()[..span.end].ends_with('}') {
                // `i => i|` and `i => |)`: the caret stands behind what is there so far.
                let rest = &ast.source()[span.end..];
                span.end += rest.len() - rest.trim_start().len() + 1;
            }
            span
        } else {
            scopes[id]
        };
        if n.kind == N::Lambda {
            // `item => …` carries its parameter itself.
            scopes[id] = scope;
        }
        for &c in &n.children {
            scopes[c] = scope;
            from[c] = match n.kind {
                N::Block if declares(ast.nodes[c].kind) => ast.nodes[c].span.end,
                kind if declares(kind) && ast.nodes[c].kind == N::Pattern => from[id],
                _ => 0,
            };
        }
        if n.kind == N::Try && n.name.is_some() && let Some(&then) = n.children.get(1) {
            // The name in `catch (error)` is there in what stands behind it, and while that is being written.
            let mut span = ast.nodes[then].span;
            let rest = &ast.source()[span.end..];
            if !ast.source()[..span.end].ends_with('}') {
                span.end += rest.len() - rest.trim_start().len() + 1;
            }
            scopes[id] = span;
        }
    }
    for frame in res.frames.iter().filter(|f| f.file == index) {
        for b in frame.slots.iter().filter(|b| !b.inherited) {
            let s = symbol_in(file, &res.files[index], b.node, b.site.span);
            // The `result` behind an `ensures` is offered there, whether something names it already or not.
            if ast.nodes[ast.root].children.binary_search(&b.node).is_err() && ast.nodes[b.node].kind != N::Rule {
                let mut around = scopes[b.node];
                around.start = around.start.max(from[b.node]);
                model.locals.push((around, s.clone()));
            }
            model.links.insert(s.span.start, s);
        }
        for b in frame.slots.iter().filter(|b| b.inherited) {
            let around = scopes[ast.nodes[frame.owner].children[0]];
            let s = symbol_in(source(b.site.file), &res.files[b.site.file], b.node, b.site.span);
            model.locals.push((around, s));
        }
    }
    model
        .locals
        .sort_by_key(|(s, _)| std::cmp::Reverse(s.end - s.start));
    for r in &res.references {
        if r.site.file == index
            && let Some(target) = res.target(r)
        {
            model.links.insert(r.site.span.start, symbol(target));
        }
    }
    for import in res.imports.iter().filter(|i| i.site.file == index) {
        for &(span, slot) in &import.selections {
            model.links.insert(span.start, symbol(slot));
        }
    }
    let convert_diag = |e: &hidl_compiler::Diagnostic| Diagnostic {
        code: e.code,
        severity: e.severity,
        location: position(e.site),
        message: e.message.clone(),
        related: e.related.iter().copied().map(position).collect(),
        related_messages: e
            .related_messages
            .iter()
            .map(|(site, msg)| (position(*site), msg.clone()))
            .collect(),
        suggestion: e.suggestion.clone(),
        help: e.help.clone(),
        fixes: e
            .fixes
            .iter()
            .map(|f| DiagnosticFix {
                title: f.title.clone(),
                edits: f
                    .edits
                    .iter()
                    .map(|(site, text)| (position(*site), text.clone()))
                    .collect(),
                applicability: f.applicability,
            })
            .collect(),
        cost: e.cost.clone(),
        hot: e.hot,
    };
    let mut seen_diags = BTreeSet::new();
    let mut push_diag = |e: &hidl_compiler::Diagnostic| {
        if e.site.file == index && seen_diags.insert((e.code, e.site.span.start, e.site.span.end)) {
            model.diagnostics.push(convert_diag(e));
        }
    };
    checked.shapes.iter().chain(&checked.isolation).for_each(&mut push_diag);
    // The warnings and the hints about speed of a script on its own.
    // What stands behind an `@if(…)` that isn't so here is no part of the program. No place moves. With an option, which
    // only a project has, nobody knows what is left out.
    let choose = |f: &hidl_compiler::File<'_>| hidl_compiler::build::choose(f.source, &Default::default());
    if res.errors.is_empty()
        && checked.shapes.is_empty()
        && res.project.is_none()
        && let Ok(chosen) = res.files.iter().map(choose).collect::<std::result::Result<Vec<_>, _>>()
    {
        let views: Vec<hidl_compiler::Module<'_>> = res
            .files
            .iter()
            .zip(&chosen)
            .map(|(f, chosen)| hidl_compiler::Module {
                path: &f.path,
                source: chosen.as_deref().unwrap_or(f.source),
            })
            .collect();
        let report =
            hidl_compiler::compile_report(&views, hidl_compiler::Profile::Dev, typing_mode);
        for e in &report.diagnostics {
            if e.site.file < res.files.len() {
                push_diag(e);
            }
        }
    }
    // Consult C2's declaration identities before assembling member lists. A
    // private declaration in a different file must never leak by simple name.
    for r in res.references.iter().filter(|r| r.site.file == index) {
        if let Some(slot) = res.target(r)
            && let Some(path) = ast.nodes[r.node].span.text(ast.source())
            && path.contains('.')
            && let Some(fields) = fields_of(res, slot, Some(index), &source)
        {
            let path = path.split_whitespace().collect::<String>();
            model.fields.insert(path, fields);
        }
    }
    // The members of a type take as long as what is written in it, and a game has thousands of types. A
    // script gets those of the types it names, and of the types that what it names has or gives.
    let scope = &res.file_scopes[index];
    let mut known = BTreeSet::new();
    let mut left: Vec<String> = Vec::new();
    let mut name_all = |text: &str, left: &mut Vec<String>| {
        for word in text.split(|c: char| !c.is_alphanumeric() && c != '_') {
            if !word.is_empty() && !known.contains(word) {
                known.insert(word.to_owned());
                left.push(word.to_owned());
            }
        }
    };
    name_all(ast.source(), &mut left);
    let linked = model.links.values();
    let types = linked.chain(model.fields.values().flat_map(BTreeMap::values));
    for ty in types.filter_map(|symbol| symbol.ty.as_deref()) {
        name_all(ty, &mut left);
    }
    while let Some(name) = left.pop() {
        let Some(slot) = scope.get(&name) else {
            continue;
        };
        if let Some(ty) = model.globals.get(&name).and_then(|s| s.ty.as_deref()) {
            name_all(ty, &mut left);
        }
        if let Some(fields) = fields_of(res, slot, Some(index), &source) {
            for ty in fields.values().filter_map(|field| field.ty.as_deref()) {
                name_all(ty, &mut left);
            }
            model.fields.insert(name, fields);
        }
    }
    model
}

/// What a script of the package of `viewer`, or of another one, can use of the type at `slot`.
/// `None` when that is no type.
fn fields_of(
    res: &Resolution<'_>,
    slot: Slot,
    viewer: Option<usize>,
    source: &impl Fn(usize) -> Source,
) -> Option<Fields> {
    let b = res.binding(slot);
    let f = &res.files[b.site.file];
    if !matches!(
        f.ast.nodes[b.node].kind,
        N::Shape | N::Class | N::Interface | N::Enum | N::Union
    ) {
        return None;
    }
    let mut members = Fields::new();
    if let Some(p) = &res.project
        && let Some(fields) = p.members.get(&slot)
    {
        for (key, m) in fields {
            if m.visibility == Visibility::Private
                || (m.visibility == Visibility::Internal
                    && viewer.is_none_or(|index| p.packages[m.site.file] != p.packages[index]))
            {
                continue;
            }
            let symbol = symbol_in(source(m.site.file), &res.files[m.site.file], m.node, m.site.span);
            members.insert(key.clone(), symbol);
        }
        return Some(members);
    }
    let class = &f.ast.nodes[b.node];
    let is_behaviour = class.operator.and_then(|word| word.text(f.source)) == Some("behaviour");
    let mut public = class.kind != N::Class || is_behaviour;
    for &c in &f.ast.nodes[b.node].children {
        let n = &f.ast.nodes[c];
        if n.kind == N::Access {
            public = n.span.text(f.source).unwrap().trim().starts_with("public");
        }
        if public
            && matches!(
                n.kind,
                N::Field
                    | N::Computed
                    | N::Function
                    | N::Event
                    | N::Variant
                    | N::Let
                    | N::Var
                    | N::Const
            )
            && let Some(span) = n.name
        {
            let s = symbol_in(source(b.site.file), f, c, span);
            members.insert(s.name.clone(), s);
        }
    }
    Some(members)
}

type Fields = BTreeMap<String, Symbol>;
pub(super) type Members = BTreeMap<String, Fields>;

/// What the names of types in one script have.
pub(super) trait Owners {
    fn fields(&self, name: &str) -> Option<&Fields>;
}
impl Owners for Members {
    fn fields(&self, name: &str) -> Option<&Fields> {
        self.get(name)
    }
}

/// The declarations the words of a script mean, without anything about these declarations.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct Links(Vec<Link>);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Link {
    word: Span,
    file: Source,
    declared: Span,
}
impl Links {
    pub fn of(index: &Index) -> Self {
        let link = |(&start, (end, symbol)): (&usize, &(usize, Symbol))| Link {
            word: Span { start, end: *end },
            file: symbol.file,
            declared: symbol.span,
        };
        Self(index.links.iter().map(link).collect())
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }
    /// The file and the start of the name of what the word that starts at `byte` means.
    pub fn target(&self, byte: usize) -> Option<(Source, usize)> {
        let at = self.0.binary_search_by_key(&byte, |link| link.word.start).ok()?;
        Some((self.0[at].file, self.0[at].declared.start))
    }
    pub fn starts_at(&self, byte: usize) -> bool {
        self.0
            .binary_search_by_key(&byte, |link| link.word.start)
            .is_ok()
    }
    pub fn references<'a>(
        &'a self,
        db: &'a dyn Db,
        file: Source,
        symbol: &'a Symbol,
    ) -> impl Iterator<Item = Location> + 'a {
        self.0
            .iter()
            .filter(|link| link.file == symbol.file && link.declared == symbol.span)
            .map(move |link| location(db, file, link.word))
    }
}

/// The types a script of a whole project knows by name.
struct Known<'a> {
    /// The objects it makes itself and the types it names with their namespace.
    own: Members,
    scope: &'a hidl_compiler::FileScope,
    types: &'a BTreeMap<(Slot, bool), Fields>,
    same_package: &'a dyn Fn(Slot) -> bool,
}
impl Owners for Known<'_> {
    fn fields(&self, name: &str) -> Option<&Fields> {
        self.own.get(name).or_else(|| {
            let slot = self.scope.get(name)?;
            self.types.get(&(slot, (self.same_package)(slot)))
        })
    }
}

/// The [`Links`] of all scripts of a project from one look at it. Asking for the [`Index`] of each
/// looks at the whole project every time.
pub(super) fn links(
    db: &dyn Db,
    res: &Resolution<'_>,
    paths: &BTreeMap<String, Source>,
) -> BTreeMap<String, Links> {
    let files: Vec<Source> = res.files.iter().map(|f| paths[&f.path]).collect();
    let source = |i: usize| files[i];
    let package = |i: usize| res.project.as_ref().map(|p| &p.packages[i]);
    let several = (1..files.len()).any(|i| package(i) != package(0));
    let mut types = BTreeMap::new();
    for (frame, slots) in res
        .frames
        .iter()
        .map(|f| &f.slots)
        .enumerate()
        .take(files.len())
    {
        for index in 0..slots.len() {
            let slot = Slot { frame, index };
            let Some(fields) = fields_of(res, slot, Some(slot.frame), &source) else {
                continue;
            };
            if several && let Some(fields) = fields_of(res, slot, None, &source) {
                types.insert((slot, false), fields);
            }
            types.insert((slot, true), fields);
        }
    }
    let mut frames = vec![vec![]; files.len()];
    for frame in &res.frames {
        frames[frame.file].push(frame);
    }
    let mut references = vec![vec![]; files.len()];
    for reference in &res.references {
        references[reference.site.file].push(reference);
    }
    let mut imports = vec![vec![]; files.len()];
    for import in &res.imports {
        imports[import.site.file].push(import);
    }
    let of = |index: usize| {
        let file = files[index];
        let ast = &res.files[index].ast;
        let mut model = Model::default();
        for binding in frames[index]
            .iter()
            .flat_map(|frame| &frame.slots)
            .filter(|b| !b.inherited)
        {
            let symbol = symbol_in(file, &res.files[index], binding.node, binding.site.span);
            model.links.insert(symbol.span.start, symbol);
        }
        let symbol = |slot| symbol_at(res, slot, &source);
        let same_package = |slot| package(res.binding(slot).site.file) == package(index);
        for r in &references[index] {
            let Some(target) = res.target(r) else {
                continue;
            };
            model.links.insert(r.site.span.start, symbol(target));
            if let Some(path) = ast.nodes[r.node].span.text(ast.source())
                && path.contains('.')
                && let Some(fields) = types.get(&(target, same_package(target)))
            {
                let path = path.split_whitespace().collect();
                model.fields.insert(path, fields.clone());
            }
        }
        for &(span, slot) in imports[index].iter().flat_map(|import| &import.selections) {
            model.links.insert(span.start, symbol(slot));
        }
        let known = Known {
            own: shapes(db, file, &model),
            scope: &res.file_scopes[index],
            types: &types,
            same_package: &same_package,
        };
        Links::of(&infer(db, file, &model, &known))
    };
    (0..files.len())
        .map(|index| (files[index].path(db).to_owned(), of(index)))
        .collect()
}

fn symbol_at(res: &Resolution<'_>, slot: Slot, source: &impl Fn(usize) -> Source) -> Symbol {
    let b = res.binding(slot);
    let file = b.site.file;
    symbol_in(source(file), &res.files[file], b.node, b.site.span)
}

/// A symbol whose type is written without type aliases, so that everybody knows what it has.
fn symbol_in(file: Source, f: &hidl_compiler::File<'_>, id: NodeId, span: Span) -> Symbol {
    let mut symbol = Symbol::new(file, &f.ast, id, span);
    let ty = f.ast.nodes[id].children.iter().map(|&child| &f.ast.nodes[child]).find(|child| child.kind == N::Type);
    if let Some(ty) = ty.and_then(|ty| f.without_aliases(ty.span)) {
        symbol.ty = Some(ty.to_owned());
    }
    symbol
}

pub(super) fn shapes(db: &dyn Db, file: Source, model: &Model) -> Members {
    let mut members = model.fields.clone();
    let ast = &parse(db, file).ast;
    // Recover loose object members even while a constructor is unfinished.
    for (id, n) in ast.nodes.iter().enumerate() {
        if matches!(n.kind, N::Let | N::Var)
            && let Some(name) = n.name
            && let Some(&last) = n.children.last()
            && ast.nodes[last].kind == N::Object
            && let Some(&body) = ast.nodes[last].children.last()
        {
            let fields = members.entry(object_key(id, name)).or_default();
            for &i in &ast.nodes[body].children {
                if let Some(span) = ast.nodes[i].name {
                    let s = Symbol::new(file, ast, i, span);
                    fields.insert(s.name.clone(), s);
                }
            }
        }
    }
    members
}

fn object_key(id: NodeId, name: Span) -> String {
    format!("#{}@{id}", name.start)
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Index {
    links: BTreeMap<usize, (usize, Symbol)>,
    pub bodies: BTreeMap<NodeId, String>,
    receivers: BTreeMap<usize, String>,
}
impl Index {
    /// Links the `tip` in `pay(3, tip: 1)` to the parameter it names.
    fn name_arguments(&mut self, db: &dyn Db, ast: &Ast, call: &hidl_syntax::Node) {
        let Some((&callee, given)) = call.children.split_first() else { return };
        let callee = &ast.nodes[callee];
        let Some(called) = self.starting_at(callee.name.unwrap_or(callee.span).start).cloned() else { return };
        for name in given.iter().map(|&one| &ast.nodes[one]).filter(|one| one.kind == N::Argument).filter_map(|one| one.name) {
            if let Some(parameter) = name.text(ast.source()).and_then(|name| called.parameter(db, name)) {
                self.links.insert(name.start, (name.end, parameter));
            }
        }
    }
    pub fn receiver(&self, offset: usize) -> Option<&str> {
        self.receivers.get(&offset).map(String::as_str)
    }
    pub fn starting_at(&self, byte: usize) -> Option<&Symbol> {
        self.links.get(&byte).map(|(_, symbol)| symbol)
    }
    pub fn at(&self, byte: usize) -> Option<&Symbol> {
        self.links
            .range(..=byte)
            .next_back()
            .and_then(|(_, (end, s))| (byte <= *end).then_some(s))
    }
}
pub(super) fn infer(db: &dyn Db, file: Source, model: &Model, members: &dyn Owners) -> Index {
    let mut index = Index::default();
    let ast = &parse(db, file).ast;
    let mut types = vec![None::<String>; ast.nodes.len()];
    let mut inferred = BTreeMap::new();
    for (&start, s) in &model.links {
        if let Some(t) = ast
            .tokens
            .get(ast.tokens.partition_point(|t| t.span.end <= start))
        {
            index.links.insert(start, (t.span.end, s.clone()));
        }
    }
    for (id, n) in ast.nodes.iter().enumerate() {
        let base = n.children.first().copied();
        if let Some(span) = n.name
            && let Some(s) = model.links.get(&span.start)
        {
            let loose = object_key(s.node, s.span);
            types[id] = s.ty.clone().or_else(|| {
                if s.file == file && members.fields(&loose).is_some() {
                    return Some(loose);
                }
                if s.file == file
                    && let Some(ty) = inferred.get(&s.node)
                {
                    return Some(String::clone(ty));
                }
                if matches!(
                    s.kind,
                    N::Shape | N::Class | N::Enum | N::Interface | N::Union
                ) {
                    let name = n
                        .span
                        .text(ast.source())?
                        .split_whitespace()
                        .collect::<String>();
                    return Some(if members.fields(&name).is_some() {
                        name
                    } else {
                        s.name.clone()
                    });
                }
                None
            });
        }
        match n.kind {
            N::Member => {
                if let Some(owner) = base.and_then(|c| types[c].as_deref())
                    && let Some(span) = n.name
                    && let Some(s) = members
                        .fields(owner.trim_end_matches('?'))
                        .and_then(|fields| fields.get(span.text(ast.source()).unwrap()))
                {
                    types[id] = s.ty.clone();
                    index.links.insert(span.start, (span.end, s.clone()));
                }
            }
            N::Call | N::Group | N::Construction => {
                if let Some(c) = base {
                    types[id] = types[c].clone();
                }
            }
            _ => {}
        }
        if n.kind == N::Call {
            index.name_arguments(db, ast, n);
        }
        if matches!(n.kind, N::Let | N::Var | N::Const)
            && !n.children.iter().any(|&c| ast.nodes[c].kind == N::Type)
            && let Some(ty) = n.children.last().and_then(|&i| types[i].clone())
        {
            inferred.insert(id, ty.clone());
            types[id] = Some(ty);
        }
        if matches!(n.kind, N::Name | N::Member | N::Call | N::Group)
            && let Some(ty) = &types[id]
        {
            index.receivers.insert(n.span.end, ty.clone());
        }
        if matches!(
            n.kind,
            N::Construction | N::Let | N::Var | N::Const | N::Field
        ) && let Some(ty) = &types[id]
            && let Some(&last) = n.children.last()
        {
            let body = if ast.nodes[last].kind == N::Object {
                ast.nodes[last].children.last().copied()
            } else {
                Some(last)
            };
            if let Some(body) = body
                && ast.nodes[body].kind == N::Body
                && let Some(fields) = members.fields(ty)
            {
                index.bodies.insert(body, ty.clone());
                for &prop in &ast.nodes[body].children {
                    if let Some(span) = ast.nodes[prop].name
                        && let Some(s) = fields.get(span.text(ast.source()).unwrap())
                    {
                        index.links.insert(span.start, (span.end, s.clone()));
                    }
                }
            }
        }
    }
    index
}
