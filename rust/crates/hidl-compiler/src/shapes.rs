//! Static shape layouts and construction plans. Expressions are lowered by
//! the ordinary SSA builder. This pass never evaluates source code.
use crate::{Diagnostic, File, Resolution, Site, names};
use hidl_syntax::{NodeId, NodeKind as N, Span, TokenKind as K};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub site: Site,
    pub ty: String,
    pub documentation: Option<String>,
    pub primary: bool,
    pub range: Option<(f64, f64)>,
    pub default: Option<NodeId>,
    pub dependencies: Vec<(String, Site)>,
    pub(crate) node: NodeId,
    /// Its type is a parameter of the struct, as `b: B` in `struct Pair<A, B>`, so `null` may fit.
    pub(crate) is_open: bool,
}
/// Why a default value can't call a function of its struct.
pub(crate) const NOT_MADE: &str = "The struct isn't there yet while its fields get their values, so none of its functions \
                                   can be called for them.";

#[derive(Clone, Debug)]
pub struct Shape {
    pub name: String,
    pub module: String,
    pub site: Site,
    pub documentation: Option<String>,
    pub open: bool,
    /// Declared with `component`. What the engine makes of one also has the `entity` it is on.
    pub is_component: bool,
    pub fields: Vec<Field>,
    pub(crate) complex: bool,
}
impl Shape {
    pub(crate) fn default_order(&self) -> Result<Vec<usize>, &'static str> {
        let mut order = vec![];
        let mut seen = vec![0; self.fields.len()];
        for start in 0..self.fields.len() {
            if seen[start] != 0 {
                continue;
            }
            let mut stack = vec![(start, 0)];
            seen[start] = 1;
            while let Some(&mut (i, ref mut next)) = stack.last_mut() {
                if let Some((name, _)) = self.fields[i].dependencies.get(*next) {
                    *next += 1;
                    let j = self.offset(name).ok_or("unknown default dependency")?;
                    match seen[j] {
                        1 => return Err("dynamic default cycle"),
                        0 => {
                            seen[j] = 1;
                            stack.push((j, 0));
                        }
                        _ => {}
                    }
                } else {
                    stack.pop();
                    seen[i] = 2;
                    order.push(i);
                }
            }
        }
        Ok(order)
    }
    /// Whether an object with a value called `name` can still become one of these.
    pub fn takes(&self, name: &str) -> bool {
        self.open || self.is_component && name == "entity" || self.field(name).is_some()
    }
    pub fn offset(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.offset(name).map(|i| &self.fields[i])
    }
    pub fn identity(&self) -> String {
        format!("{}::{}", self.module, self.name)
    }
}
#[derive(Debug, Clone, Copy)]
pub enum Source {
    Explicit(NodeId),
    Flag,
    Default,
    Null,
}
#[derive(Debug, Clone)]
pub struct Init {
    pub name: String,
    pub site: Site,
    pub source: Source,
}
#[derive(Debug, Clone)]
pub struct Construction {
    pub shape: usize,
    /// Insertion order, independent of layout and evaluation order.
    pub fields: Vec<Init>,
    pub evaluation: Vec<usize>,
}
#[derive(Clone, Default, Debug)]
pub struct Analysis {
    pub(crate) names: BTreeMap<(usize, String), usize>,
    pub shapes: Vec<Shape>,
    pub errors: Vec<Diagnostic>,
    pub constructions: BTreeMap<(usize, NodeId), Construction>,
}

impl Analysis {
    /// Gives the structs the numbers they have in `known`, which lists them by [`Shape::identity`], and the new ones
    /// those behind. One that is gone leaves an empty place, so that nothing else gets its number.
    pub(crate) fn keep_numbers(&mut self, known: &[String]) {
        let mut found: Vec<_> = std::mem::take(&mut self.shapes).into_iter().map(Some).collect();
        let mut next_of = vec![0; found.len()];
        let mut places = std::collections::HashMap::new();
        for (at, shape) in found.iter().flatten().enumerate() {
            places.entry(shape.identity()).or_insert(at);
        }
        for identity in known {
            let was = identity.strip_prefix(GONE).unwrap_or(identity);
            let shape = places.get(was).and_then(|&at| {
                next_of[at] = self.shapes.len();
                found[at].take()
            });
            self.shapes.push(shape.unwrap_or_else(|| {
                let (module, name) = was.rsplit_once("::").unwrap_or(("", was));
                Shape {
                    name: name.to_owned(),
                    module: format!("{GONE}{module}"),
                    site: Site { file: 0, span: Span::default() },
                    documentation: None,
                    open: false,
                    is_component: false,
                    fields: vec![],
                    complex: true,
                }
            }));
        }
        for (at, shape) in found.into_iter().enumerate() {
            if let Some(shape) = shape {
                next_of[at] = self.shapes.len();
                self.shapes.push(shape);
            }
        }
        for id in self.names.values_mut() {
            *id = next_of[*id];
        }
        for plan in self.constructions.values_mut() {
            plan.shape = next_of[plan.shape];
        }
    }
}

/// What stands in front of the name of a struct, class or enum that only its number is left of. No script can write it.
pub(crate) const GONE: &str = "$gone:";

pub(crate) fn spelling(f: &File<'_>, span: Span) -> String {
    f.ast
        .tokens_in(span)
        .iter()
        .filter(|t| !t.kind.is_trivia())
        .map(|t| {
            let mut s = t.span;
            s.end = s.end.min(span.end);
            s.text(f.source).unwrap()
        })
        .collect()
}
/// The members of the struct that a default value asks for, as `x` or `this.x`.
fn dependencies(f: &File<'_>, file: usize, id: NodeId, fields: &[&str]) -> Vec<(String, Site)> {
    let mut todo = vec![id];
    let mut deps = vec![];
    while let Some(i) = todo.pop() {
        let n = &f.ast.nodes[i];
        if n.kind == N::Member
            && f.ast.nodes[n.children[0]].span.text(f.source) == Some("this")
            && let Some(span) = n.name
        {
            deps.push((span.text(f.source).unwrap().to_owned(), Site { file, span }));
        }
        if n.kind == N::Name
            && let Some(name) = n.span.text(f.source).filter(|name| fields.contains(name))
        {
            deps.push((name.to_owned(), Site { file, span: n.span }));
        }
        if n.kind != N::Lambda {
            todo.extend(n.children.iter().rev());
        }
    }
    deps
}
/// `A(a: 1)`, which is written `A { a: 1 }` for a struct.
fn called(f: &File<'_>, file: usize, id: NodeId, shape: &Shape) -> Diagnostic {
    let node = &f.ast.nodes[id];
    let fields = (node.children[1..].iter().enumerate())
        .map(|(index, &arg)| {
            let arg = &f.ast.nodes[arg];
            let value = f.ast.nodes[*arg.children.last()?].span.text(f.source)?;
            let name = match arg.name {
                Some(name) => name.text(f.source)?,
                None => &shape.fields.get(index)?.name,
            };
            Some(format!("{name}: {value}"))
        })
        .collect::<Option<Vec<_>>>();
    let new = match fields.as_deref() {
        Some([]) => format!("{} {{ }}", shape.name),
        Some(fields) => format!("{} {{ {} }}", shape.name, fields.join(", ")),
        None => format!("{} {{ … }}", shape.name),
    };
    let site = Site {
        file,
        span: node.span,
    };
    let error = site.error("P007", format!("A struct is written `{new}`."));
    if fields.is_some() {
        return error.instead(new);
    }
    error
}
fn declare(f: &File<'_>, file: usize, id: NodeId, errors: &mut Vec<Diagnostic>) -> Shape {
    let n = &f.ast.nodes[id];
    let span = n.name.unwrap();
    let mut shape = Shape {
        name: span.text(f.source).unwrap().into(),
        module: f.path.clone(),
        site: Site { file, span },
        documentation: f.ast.documentation(id, f.source),
        fields: vec![],
        open: false,
        is_component: n.operator.and_then(|word| word.text(f.source)) == Some("component"),
        complex: false,
    };
    let members = || n.children.iter().map(|&child| &f.ast.nodes[child]);
    let named = |kind: N| {
        let members = members().filter(move |member| member.kind == kind);
        members
            .filter_map(|member| member.name?.text(f.source))
            .collect::<Vec<_>>()
    };
    let (names, functions) = (named(N::Field), named(N::Function));
    let parameters = named(N::TypeParameter);
    for &child in &n.children {
        let field = &f.ast.nodes[child];
        match field.kind {
            N::Function => continue,
            N::Spread => {
                shape.open = true;
                continue;
            }
            N::Field => {}
            _ => {
                shape.complex = true;
                continue;
            }
        }
        let Some(key) = field.name else {
            shape.complex = true;
            continue;
        };
        let site = Site { file, span: key };
        let name = key.text(f.source).unwrap().to_owned();
        if let Some(old) = shape.field(&name) {
            let mut d = site.error("T003", format!("'{name}' is there twice"));
            d.related.push(old.site);
            errors.push(d);
            continue;
        }
        let mut info = Field {
            name,
            site,
            ty: String::new(),
            documentation: f.ast.documentation(child, f.source),
            primary: false,
            range: None,
            default: None,
            dependencies: vec![],
            node: child,
            is_open: false,
        };
        for &c in &field.children {
            let x = &f.ast.nodes[c];
            match x.kind {
                N::Type => info.ty = spelling(f, x.span),
                N::Annotation => match x.name.and_then(|s| s.text(f.source)) {
                    Some("primary") => {
                        if info.primary || shape.fields.iter().any(|f| f.primary) {
                            errors.push(site.error("T003", "Multiple primary fields"));
                        }
                        info.primary = true;
                    }
                    Some("range") => {
                        let args = x
                            .children
                            .iter()
                            .filter_map(|&i| {
                                spelling(f, f.ast.nodes[i].span)
                                    .replace('_', "")
                                    .parse::<f64>()
                                    .ok()
                            })
                            .collect::<Vec<_>>();
                        if let [lo, hi] = args[..]
                            && lo <= hi
                            && x.children.len() == 2
                            && info.range.is_none()
                        {
                            info.range = Some((lo, hi));
                        } else {
                            errors.push(site.error("T010", "`@range` takes the smallest and the largest number, as in `@range(0, 10)`."));
                        }
                    }
                    _ => shape.complex = true,
                },
                _ => {
                    info.default = Some(c);
                    info.dependencies = dependencies(f, file, c, &names);
                }
            }
        }
        let of = info.ty.as_str();
        info.is_open = parameters.contains(&of);
        if info.range.is_some() && !matches!(of, "int" | "frames" | "fr" | "float" | "f32" | "f64") {
            errors.push(site.error("T010", format!("`@range` is for a number, and '{}' is {of}.", info.name)));
        }
        shape.fields.push(info);
    }
    for field in &shape.fields {
        for (key, site) in &field.dependencies {
            if functions.contains(&key.as_str()) {
                errors.push(site.error("T010", NOT_MADE));
            } else if !shape.open && shape.field(key).is_none() {
                errors.push(unknown(&shape, *site, key));
            }
        }
    }
    shape
}

fn unknown(shape: &Shape, site: Site, key: &str) -> Diagnostic {
    let mut d = names::unknown(site, key, shape.fields.iter().map(|f| f.name.as_str()));
    d.code = "T003";
    d.message = format!("Unknown field '{key}' of {}", shape.name);
    d.related.push(shape.site);
    d
}

fn literal_check(f: &File<'_>, file: usize, field: &Field, id: NodeId) -> Option<Diagnostic> {
    let n = &f.ast.nodes[id];
    let raw = spelling(f, n.span);
    let ty = field.ty.trim_end_matches('?');
    let bad = if raw == "null" {
        !field.ty.ends_with('?') && ty != "dynamic" && !field.is_open
    } else if n.kind == N::Literal {
        let k = f.ast.tokens_in(n.span)[0].kind;
        match ty {
            "text" => k != K::String,
            "bool" => !matches!(raw.as_str(), "true" | "false"),
            "int" => !matches!(k, K::Hex | K::Decimal),
            "f32" | "float" | "f64" => !matches!(k, K::Real | K::Decimal | K::Hex),
            _ => false,
        }
    } else {
        false
    };
    let site = Site { file, span: n.span };
    let mut d = if bad {
        site.error("T010", format!("{} expects {}", field.name, field.ty))
    } else if let Some((lo, hi)) = field.range
        && let Ok(v) = raw
            .strip_suffix("fr")
            .unwrap_or(&raw)
            .replace('_', "")
            .parse::<f64>()
        && !(lo..=hi).contains(&v)
    {
        site.error("T010", format!("'{}' goes from {lo} to {hi}, and {v} is outside of that.", field.name))
    } else {
        return None;
    };
    d.related.push(field.site);
    Some(d)
}

impl Analysis {
    pub(crate) fn nominal(&self, file: usize, ty: &str) -> Option<crate::mir::Type> {
        use crate::mir::{Element, Type};
        // `Pair<int, text>` is made and checked like `Pair`.
        let lookup = |name: &str| {
            let name = name.split_once('<').map_or(name, |(name, _)| name);
            self.names
                .get(&(file, name.to_owned()))
                .map(|id| *id as u32)
        };
        if let Some(item) = ty.strip_prefix("list<").and_then(|s| s.strip_suffix('>')) {
            return lookup(item).map(|id| Type::List(Element::Record(id)));
        }
        if let Some(item) = ty
            .strip_prefix("map<text,")
            .and_then(|s| s.strip_suffix('>'))
        {
            return lookup(item).map(|id| Type::Map(Element::Record(id)));
        }
        lookup(ty).map(Type::Record)
    }

    fn plan(
        &mut self,
        f: &File<'_>,
        file: usize,
        id: NodeId,
        shape_id: usize,
        mut fields: Vec<Init>,
    ) {
        let shape = &self.shapes[shape_id];
        let site = Site {
            file,
            span: f.ast.nodes[id].span,
        };
        let mut indices = BTreeMap::new();
        let before = self.errors.len();
        for (i, item) in fields.iter().enumerate() {
            if let Some(prev) = indices.insert(item.name.clone(), i) {
                let mut d = item
                    .site
                    .error("T003", format!("'{}' is there twice", item.name));
                d.related.push(fields[prev].site);
                self.errors.push(d);
            }
            if let Some(field) = shape.field(&item.name) {
                match item.source {
                    Source::Explicit(n) => self.errors.extend(literal_check(f, file, field, n)),
                    Source::Flag if field.ty != "bool" && field.ty != "dynamic" => self
                        .errors
                        .push(item.site.error("T010", {
                            let name = &item.name;
                            format!("A name alone means `{name}: true`, and '{name}' is no bool. Write `{name}: {name}`")
                        })),
                    _ => {}
                }
            } else if !shape.open {
                self.errors.push(unknown(shape, item.site, &item.name));
            }
        }
        if before != self.errors.len() {
            return;
        }
        let explicit = fields.len();
        for field in &shape.fields {
            if indices.contains_key(&field.name) {
                continue;
            }
            let source = if field.default.is_some() {
                Source::Default
            } else if field.ty.ends_with('?') {
                Source::Null
            } else {
                let mut d = site.error("T003", format!("{} requires {}", shape.name, field.name));
                d.related.push(field.site);
                self.errors.push(d);
                continue;
            };
            indices.insert(field.name.clone(), fields.len());
            fields.push(Init {
                name: field.name.clone(),
                site: field.site,
                source,
            });
        }
        if before != self.errors.len() {
            return;
        }
        // Iterative tri-colour DFS. Explicit overrides can break default cycles.
        let mut seen = vec![0; fields.len()];
        seen[..explicit].fill(2);
        let mut evaluation = (0..explicit).collect::<Vec<_>>();
        for start in explicit..fields.len() {
            if seen[start] == 2 {
                continue;
            }
            let mut stack = vec![(start, 0)];
            seen[start] = 1;
            while let Some(&mut (i, ref mut next)) = stack.last_mut() {
                let field = shape.field(&fields[i].name).unwrap();
                if let Some((key, at)) = field.dependencies.get(*next) {
                    *next += 1;
                    let Some(&j) = indices.get(key) else {
                        // Without a spread the declaration has said so.
                        if shape.open {
                            self.errors.push(unknown(shape, *at, key));
                        }
                        return;
                    };
                    match seen[j] {
                        0 => {
                            seen[j] = 1;
                            stack.push((j, 0));
                        }
                        1 => {
                            let mut path = stack
                                .iter()
                                .skip_while(|(k, _)| *k != j)
                                .map(|(k, _)| fields[*k].name.as_str())
                                .collect::<Vec<_>>();
                            path.push(key);
                            let mut d =
                                at.error("R004", format!("These default values need each other, so none of them can be first: {}", path.join(" -> ")));
                            d.related = stack.iter().map(|(k, _)| fields[*k].site).collect();
                            self.errors.push(d);
                            return;
                        }
                        _ => {}
                    }
                } else {
                    seen[i] = 2;
                    evaluation.push(i);
                    stack.pop();
                }
            }
        }
        self.constructions.insert(
            (file, id),
            Construction {
                shape: shape_id,
                fields,
                evaluation,
            },
        );
    }

    fn object(&mut self, f: &File<'_>, file: usize, id: NodeId, shape: usize) {
        let node = &f.ast.nodes[id];
        let Some(&body) = node.children.last() else {
            return;
        };
        if f.ast.nodes[body].kind != N::Body {
            return;
        }
        let mut fields = vec![];
        for &c in &f.ast.nodes[body].children {
            let n = &f.ast.nodes[c];
            let (key, source) = match n.kind {
                N::Property if n.children.len() == 2 && n.name.is_some() => {
                    let span = n.name.unwrap();
                    if f.ast.tokens_in(f.ast.nodes[n.children[0]].span).len() != 1 {
                        return;
                    }
                    (span, Source::Explicit(n.children[1]))
                }
                N::Flag if n.name.is_some() => (n.name.unwrap(), Source::Flag),
                N::Spread | N::Computed | N::Binding | N::Handler => return,
                _ => {
                    let Some(p) = self.shapes[shape].fields.iter().find(|v| v.primary) else {
                        self.errors
                            .push(Site { file, span: n.span }.error("T003", "No primary field"));
                        return;
                    };
                    fields.push(Init {
                        name: p.name.clone(),
                        site: Site { file, span: n.span },
                        source: Source::Explicit(c),
                    });
                    continue;
                }
            };
            fields.push(Init {
                name: key.text(f.source).unwrap().into(),
                site: Site { file, span: key },
                source,
            });
        }
        self.plan(f, file, id, shape, fields);
    }
    fn table(&mut self, f: &File<'_>, file: usize, id: NodeId, shape: usize) {
        let rows = &f.ast.nodes[id].children;
        let header = &f.ast.nodes[rows[0]].children;
        let mut columns = vec![];
        for &c in header {
            let span = f.ast.nodes[c].span;
            let name = span.text(f.source).unwrap();
            if self.shapes[shape].field(name).is_none() || columns.contains(&name) {
                self.errors.push(
                    Site { file, span }.error("T008", format!("Invalid or repeated column {name}")),
                );
                return;
            }
            columns.push(name);
        }
        for &r in &rows[1..] {
            let row = &f.ast.nodes[r];
            if row.children.len() != header.len() {
                self.errors.push(
                    Site {
                        file,
                        span: row.span,
                    }
                    .error(
                        "T008",
                        format!(
                            "Expected {} columns, got {}",
                            header.len(),
                            row.children.len()
                        ),
                    ),
                );
                continue;
            }
            let fields = columns
                .iter()
                .zip(&row.children)
                .map(|(k, &c)| Init {
                    name: (*k).into(),
                    site: Site {
                        file,
                        span: f.ast.nodes[c].span,
                    },
                    source: Source::Explicit(c),
                })
                .collect();
            self.plan(f, file, r, shape, fields);
        }
    }
}

/// Check resolved declarations and all identifiable concrete construction sites.
pub fn analyze(res: &Resolution<'_>) -> Analysis {
    examine(res).0
}

/// The analysis, and for a resolution of one file the others that have to be read before it is certain.
pub(crate) fn examine(res: &Resolution<'_>) -> (Analysis, BTreeSet<usize>) {
    let mut a = Analysis::default();
    let mut missing = BTreeSet::new();
    if !res.errors.is_empty() {
        a.errors.clone_from(&res.errors);
        return (a, missing);
    }
    let mut names = BTreeMap::new();
    let part = res.part.as_ref();
    let seen = |file: &usize| part.is_none_or(|part| part.seen.contains(file));
    for (file, f) in res.files.iter().enumerate().filter(|(file, _)| seen(file)) {
        let ast = &f.ast;
        for &id in &ast.nodes[ast.root].children {
            if ast.nodes[id].kind != N::Shape || ast.nodes[id].name.is_none() {
                continue;
            }
            let shape = declare(f, file, id, &mut a.errors);
            for field in &shape.fields {
                if let Some(default) = field.default {
                    a.errors.extend(literal_check(f, file, field, default));
                }
            }
            names.insert((file, shape.name.clone()), a.shapes.len());
            a.shapes.push(shape);
        }
    }
    if a.shapes.is_empty() {
        return (a, missing);
    }
    if part.is_some() || res.project.is_some() || res.scripts.is_some() {
        for r in &res.references {
            if let crate::Access::Global(slot) = r.access
                && let Some(&index) = names.get(&(slot.frame, res.binding(slot).name.clone()))
            {
                let f = &res.files[r.site.file];
                names.insert((r.site.file, spelling(f, f.ast.nodes[r.node].span)), index);
            }
        }
    } else {
        for import in &res.imports {
            for &(span, slot) in &import.selections {
                if let Some(&index) = names.get(&(slot.frame, res.binding(slot).name.clone())) {
                    names.insert(
                        (
                            import.site.file,
                            span.text(res.files[import.site.file].source)
                                .unwrap()
                                .into(),
                        ),
                        index,
                    );
                }
            }
        }
    }
    a.names = names;
    use crate::mir::{Element, Type};
    let asked = |file: &usize| part.is_none_or(|part| part.file == *file);
    for (file, f) in res.files.iter().enumerate().filter(|(file, _)| asked(file)) {
        let ast = &f.ast;
        let mut targets = BTreeMap::new();
        // Parser arena IDs are postorder. Visit parents first to propagate
        // contextual types through nested records, lists, maps and table cells.
        for (id, n) in ast.nodes.iter().enumerate().rev() {
            if matches!(n.kind, N::Let | N::Var | N::Field | N::Function)
                && let Some(ty) = n.children.iter().find(|&&c| ast.nodes[c].kind == N::Type)
                && let Some(&init) = n.children.last()
                && init != *ty
            {
                let name = spelling(f, ast.nodes[*ty].span);
                if let Some(target) = a.nominal(file, name.trim_end_matches('?')) {
                    targets.insert(init, target);
                } else if ast.nodes[init].kind == N::Construction
                    && name != "dynamic"
                    && let Some(&path) = ast.nodes[init].children.first()
                    && a.names
                        .contains_key(&(file, spelling(f, ast.nodes[path].span)))
                {
                    a.errors.push(
                        Site {
                            file,
                            span: ast.nodes[init].span,
                        }
                        .error("T010", format!("Expected {name}")),
                    );
                }
            }
            let expected = targets.get(&id).copied();
            match (n.kind, expected) {
                (N::Construction, _) if n.children.len() == 2 && n.name.is_none() => {
                    let name = spelling(f, ast.nodes[n.children[0]].span);
                    if let Some(&s) = a.names.get(&(file, name)) {
                        if let Some(target) = expected
                            && target != Type::Record(s as u32)
                        {
                            a.errors.push(
                                Site { file, span: n.span }
                                    .error("T010", "This is made as another struct than the one that belongs here"),
                            );
                        }
                        a.object(f, file, id, s);
                    }
                }
                (N::Call, _)
                    if ast.nodes[n.children[0]].kind == N::Name
                        && let Some(&s) = a
                            .names
                            .get(&(file, spelling(f, ast.nodes[n.children[0]].span))) =>
                {
                    let error = called(f, file, id, &a.shapes[s]);
                    a.errors.push(error);
                }
                (N::Object, Some(Type::Record(s))) => a.object(f, file, id, s as usize),
                (N::List, Some(Type::List(el))) => {
                    for &child in &n.children {
                        targets.insert(child, el.ty());
                    }
                }
                (N::Object, Some(Type::Map(el))) => {
                    for &entry in &ast.nodes[n.children[0]].children {
                        let e = &ast.nodes[entry];
                        if e.kind == N::Property
                            && let Some(&value) = e.children.last()
                        {
                            targets.insert(value, el.ty());
                        }
                    }
                }
                (N::Table, Some(Type::List(Element::Record(s)))) => {
                    a.table(f, file, id, s as usize)
                }
                (N::Group, Some(ty)) => {
                    targets.insert(n.children[0], ty);
                }
                (N::Conditional, Some(ty)) => {
                    for &c in &n.children[1..] {
                        targets.insert(c, ty);
                    }
                }
                _ => {}
            }
            if let Some(plan) = a.constructions.get(&(file, id)) {
                let shape = &a.shapes[plan.shape];
                for item in &plan.fields {
                    if let Source::Explicit(value) = item.source
                        && let Some(field) = shape.field(&item.name)
                    {
                        let home = field.site.file;
                        if let Some(ty) = a.nominal(home, field.ty.trim_end_matches('?')) {
                            targets.insert(value, ty);
                        } else if part.is_some_and(|part| !part.read.contains(&home)) {
                            missing.insert(home);
                        }
                    }
                }
            }
        }
    }
    a.errors
        .sort_by_key(|d| (d.site.file, d.site.span.start, d.code));
    (a, missing)
}
