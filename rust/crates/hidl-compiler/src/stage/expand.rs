use super::*;
use crate::{bytecode::CompileError, mir::LowerError};
use hidl_syntax::TokenKind;

struct Expansion<'a, E> {
    path: &'a str,
    ast: &'a Ast,
    context: Rc<Context>,
    limits: Budget,
    cache: &'a mut Cache,
    evaluator: &'a mut E,
    functions: BTreeMap<String, NodeId>,
    constants: BTreeMap<String, NodeId>,
    active: BTreeSet<NodeId>,
    edits: Vec<(Span, String)>,
    output: Output,
}
fn error(path: &str, span: Span, code: &'static str, message: impl Into<String>) -> Error {
    Error {
        path: path.into(),
        span,
        code,
        message: message.into(),
        trace: vec![],
        steps: 0,
    }
}
fn blank(s: &str) -> String {
    s.bytes()
        .map(|c| if c == b'\n' { '\n' } else { ' ' })
        .collect()
}

pub(super) fn expand<E: Evaluator>(
    cache: &mut Cache,
    evaluator: &mut E,
    input: Module<'_>,
    context: &Context,
    limits: Budget,
) -> Result<Output> {
    let path = input.path;
    if crate::graph::canonical("", path).as_deref() != Some(path) {
        return Err(error(
            path,
            Span::default(),
            "C001",
            "expected canonical virtual module path",
        ));
    }
    let parsed = parse(input.source, ParseOptions::default());
    if let Some(e) = parsed.errors.first() {
        return Err(error(path, e.span, e.code, &e.message));
    }
    let ast = &parsed.ast;
    let mut cx = Expansion {
        path,
        ast,
        cache,
        evaluator,
        context: Rc::new(context.clone()),
        limits,
        functions: BTreeMap::new(),
        constants: BTreeMap::new(),
        active: BTreeSet::new(),
        edits: vec![],
        output: Output {
            source: String::new(),
            constants: BTreeMap::new(),
            origins: vec![],
            cost: Cost::default(),
            dependencies: vec![],
        },
    };
    let root = &ast.nodes[ast.root].children;
    for &id in root {
        let node = &ast.nodes[id];
        if let Some(name) = node.name.and_then(|s| s.text(input.source)) {
            if node.kind == N::Function {
                cx.functions.insert(name.into(), id);
            }
            if node.kind == N::Const {
                cx.constants.insert(name.into(), id);
            }
        }
    }
    for &id in root {
        cx.visit(id, false, 0)?
    }
    cx.edits.sort_by_key(|(s, _)| s.start);
    let mut at = 0;
    for (span, replace) in cx.edits {
        if span.start < at {
            return Err(error(path, span, "C003", "overlapping expansions"));
        }
        cx.output.source.push_str(&input.source[at..span.start]);
        let start = cx.output.source.len();
        cx.output.source.push_str(&replace);
        cx.output.origins.push(Origin {
            source: span,
            generated: Span {
                start,
                end: cx.output.source.len(),
            },
        });
        at = span.end;
    }
    cx.output.source.push_str(&input.source[at..]);
    cx.output.dependencies.sort();
    cx.output.dependencies.dedup();
    Ok(cx.output)
}
impl<E: Evaluator> Expansion<'_, E> {
    fn text(&self, span: Span) -> &str {
        span.text(self.ast.source()).unwrap()
    }
    fn staged(&self, id: NodeId) -> bool {
        self.ast
            .tokens_in(self.ast.nodes[id].span)
            .iter()
            .take_while(|t| self.text(t.span) != "func")
            .any(|t| self.text(t.span) == "comptime")
    }
    fn remove(&mut self, s: Span) {
        self.edits.push((s, blank(self.text(s))))
    }
    fn visit(&mut self, id: NodeId, check: bool, depth: usize) -> Result<()> {
        let ast = self.ast;
        let n = &ast.nodes[id];
        if depth > 64 {
            return Err(error(self.path, n.span, "C002", "expansion depth"));
        }
        let children = &n.children;
        let mut span = n.span;
        let mut guards = vec![];
        let mut keep = !check;
        for &child in children {
            let a = &ast.nodes[child];
            if a.kind != N::Annotation || a.name.map(|s| self.text(s)) != Some("if") {
                continue;
            }
            let cond = a
                .children
                .first()
                .and_then(|&i| ast.nodes[i].children.first())
                .filter(|_| a.children.len() == 1)
                .ok_or_else(|| {
                    error(
                        self.path,
                        a.span,
                        "C005",
                        "@if requires one boolean expression",
                    )
                })?;
            let condition = ast.nodes[*cond].span;
            match self.query(condition, Some("bool"), false, !keep, depth)? {
                Some(Data::Bool(v)) => keep = v,
                None if !keep => {}
                _ => {
                    return Err(error(
                        self.path,
                        condition,
                        "C005",
                        "@if requires a boolean",
                    ));
                }
            }
            guards.push(a.span);
            span.start = a.span.end;
        }
        if !guards.is_empty() {
            if !keep {
                if matches!(n.kind, N::Function | N::Var | N::Let | N::Const) {
                    self.query(span, None, true, true, depth)?;
                }
                if !check {
                    self.remove(n.span);
                }
                return Ok(());
            }
            for guard in guards {
                self.remove(guard);
            }
        }
        match n.kind {
            N::Annotation | N::Quote | N::Macro => return Ok(()),
            N::Name if !check && self.text(span) == "debug" => {
                if let Some(value) = self.context.values.get("debug") {
                    self.edits.push((span, value.literal()));
                }
            }
            N::Member
                if !check
                    && matches!(
                        self.text(ast.nodes[children[0]].span),
                        "target" | "profile" | "config"
                    ) =>
            {
                let root = self.text(ast.nodes[children[0]].span);
                if let Some(Data::Object(fields)) = self.context.values.get(root) {
                    let key = self.text(n.name.unwrap());
                    let value = fields.iter().find(|(k, _)| k == key).ok_or_else(|| {
                        error(self.path, span, "C005", format!("unknown {root}.{key}"))
                    })?;
                    self.edits.push((span, value.1.literal()));
                }
            }
            N::Call if !check && self.text(ast.nodes[children[0]].span) == "config.has" => {
                if let Some(value) = self.query(span, Some("bool"), false, false, depth)? {
                    self.edits.push((span, value.literal()));
                }
            }
            N::Function if self.staged(id) => {
                if !check {
                    self.remove(span)
                }
            }
            N::Const => {
                let name = n
                    .name
                    .ok_or_else(|| error(self.path, span, "C003", "expected a constant name"))?;
                let key = self.text(name).to_owned();
                let expr = ast.nodes[*children.last().unwrap()].span;
                let ty = children
                    .iter()
                    .map(|&i| &ast.nodes[i])
                    .find(|c| c.kind == N::Type)
                    .map(|c| self.text(c.span).to_owned());
                let value = self.constant(id, check, depth)?;
                if !check {
                    let Some(v) = value else {
                        return Err(error(self.path, span, "C003", "invalid constant"));
                    };
                    if ty.is_none() && matches!(v, Data::F32(_)) {
                        self.edits
                            .push((span, format!("let {key}: f32 = {};", v.literal())));
                    } else {
                        if !matches!(v, Data::Text(_)) {
                            let token = ast
                                .tokens_in(span)
                                .iter()
                                .find(|t| self.text(t.span) == "const")
                                .unwrap();
                            self.edits.push((token.span, "let  ".into()));
                        }
                        self.edits.push((expr, v.literal()));
                    }
                }
            }
            N::Stage if ast.nodes[children[0]].kind == N::Block => {
                let body = &ast.nodes[children[0]];
                let mut names = Vec::new();
                for &item in &body.children {
                    let decl = &ast.nodes[item];
                    if decl.kind == N::Const {
                        names.push(
                            self.text(decl.name.ok_or_else(|| {
                                error(self.path, decl.span, "C003", "expected a named constant")
                            })?)
                            .to_owned(),
                        );
                    }
                }
                let inner = Span {
                    start: body.span.start + 1,
                    end: body.span.end - 1,
                };
                let value = self.evaluate(inner, None, Some(&names), check, depth)?;
                if let Some(Data::Object(fields)) = value {
                    let mut out = String::new();
                    for (key, value) in fields {
                        if self.output.constants.contains_key(&key)
                            || self.constants.contains_key(&key)
                        {
                            return Err(error(
                                self.path,
                                span,
                                "R003",
                                format!("duplicate constant {key}"),
                            ));
                        }
                        let ty = value
                            .spelling()
                            .map(|s| format!(": {s}"))
                            .unwrap_or_default();
                        out.push_str(&format!("let {key}{ty} = {}; ", value.literal()));
                        self.output.constants.insert(key, value);
                    }
                    self.edits.push((span, out));
                }
            }
            N::Stage => {
                let selected = {
                    let cond = ast.nodes[children[0]].span;
                    match self.query(cond, Some("bool"), false, check, depth)? {
                        Some(Data::Bool(v)) => {
                            if v {
                                1
                            } else {
                                2
                            }
                        }
                        None if check => usize::MAX,
                        _ => {
                            return Err(error(
                                self.path,
                                cond,
                                "C003",
                                "expected a boolean condition",
                            ));
                        }
                    }
                };
                let mut start = span.start;
                for (i, &child) in children.iter().enumerate().skip(1) {
                    let body = &ast.nodes[child];
                    let skip = check || i != selected;
                    if !skip {
                        self.remove(Span {
                            start,
                            end: body.span.start + 1,
                        });
                        start = body.span.end - 1;
                    }
                    for &item in &body.children {
                        self.visit(item, skip, depth + 1)?
                    }
                }
                if !check {
                    self.remove(Span {
                        start,
                        end: span.end,
                    })
                }
            }
            N::Unary if n.operator.is_some_and(|s| self.text(s) == "comptime") => {
                if let Some(value) = self.query(span, None, false, check, depth)? {
                    self.edits.push((span, value.literal()))
                }
            }
            _ if check
                && matches!(
                    n.kind,
                    N::Function | N::Let | N::Var | N::Statement | N::If | N::While | N::For
                ) =>
            {
                self.query(span, None, true, true, depth)?;
            }
            _ => {
                // Traverse only subtrees containing a directive. An ordinary
                // expression retains the parser and lowerer's own depth limits.
                if !ast.tokens_in(span).iter().any(|t| {
                    matches!(
                        self.text(t.span),
                        "comptime"
                            | "const"
                            | "compile_error"
                            | "@"
                            | "target"
                            | "profile"
                            | "config"
                            | "debug"
                    )
                }) {
                    return Ok(());
                }
                if n.kind == N::Quote {
                    return Ok(());
                }
                if n.kind == N::Name && self.text(span) == "compile_error" {
                    return Err(error(
                        self.path,
                        span,
                        "C001",
                        "compile_error is only available during staging",
                    ));
                }
                for &i in children {
                    self.visit(i, check, depth + 1)?
                }
            }
        }
        Ok(())
    }
    fn constant(&mut self, id: NodeId, check: bool, depth: usize) -> Result<Option<Data>> {
        let n = &self.ast.nodes[id];
        let name = self
            .text(
                n.name
                    .ok_or_else(|| error(self.path, n.span, "C003", "constant name"))?,
            )
            .to_owned();
        if !check && let Some(v) = self.output.constants.get(&name) {
            if self.constants.get(&name).is_some_and(|&other| other != id) {
                return Err(error(self.path, n.span, "R003", "duplicate constant"));
            }
            return Ok(Some(v.clone()));
        }
        if depth >= self.limits.depth.min(32) {
            return Err(error(self.path, n.span, "C002", "staged dependency depth"));
        }
        if !self.active.insert(id) {
            return Err(error(
                self.path,
                n.span,
                "C003",
                format!("constant cycle involving {name}"),
            ));
        }
        let expr = self.ast.nodes[*n.children.last().unwrap()].span;
        let ty = n
            .children
            .iter()
            .map(|&i| &self.ast.nodes[i])
            .find(|c| c.kind == N::Type)
            .map(|c| self.text(c.span).to_owned());
        let value = self
            .query(expr, ty.as_deref(), false, check, depth + 1)
            .map_err(|mut e| {
                e.trace.insert(0, name.clone());
                e
            })?;
        self.active.remove(&id);
        if let Some(v) = &value {
            if matches!(v, Data::Unit) {
                return Err(error(
                    self.path,
                    expr,
                    "C003",
                    "a constant must have a value",
                ));
            }
            self.output.constants.insert(name.clone(), v.clone());
            self.constants.insert(name, id);
        }
        Ok(value)
    }
    fn dependencies(
        &mut self,
        span: Span,
        check: bool,
        depth: usize,
    ) -> Result<(BTreeSet<NodeId>, BTreeSet<String>)> {
        let mut helpers = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut todo = vec![span];
        while let Some(current) = todo.pop() {
            for node in self.ast.nodes.iter().filter(|n| {
                n.kind == N::Name && n.span.start >= current.start && n.span.end <= current.end
            }) {
                let name = self.text(node.span).to_owned();
                if !names.insert(name.clone()) {
                    continue;
                }
                if let Some(&func) = self.functions.get(&name) {
                    helpers.insert(func);
                    todo.push(self.ast.nodes[func].span);
                } else if let Some(&decl) = self.constants.get(&name) {
                    self.constant(decl, check, depth + 1)?;
                }
            }
        }
        Ok((helpers, names))
    }
    fn staged_text(
        &mut self,
        span: Span,
        out: &mut String,
        locations: &mut Vec<(usize, usize, Span)>,
    ) -> Result<()> {
        let mut edits = vec![];
        let mut available = self.limits.bytes.saturating_sub(out.len());
        let ast = self.ast;
        let quote_spans: Vec<Span> = ast
            .nodes
            .iter()
            .filter(|node| {
                node.kind == N::Quote
                    && node.span.start >= span.start
                    && node.span.end <= span.end
            })
            .map(|node| node.span)
            .collect();
        for t in ast.tokens_in(span) {
            if t.kind != TokenKind::Word {
                continue;
            }
            let in_quote = quote_spans
                .iter()
                .any(|qs| t.span.start >= qs.start && t.span.end <= qs.end);
            match self.text(t.span) {
                "comptime" if !in_quote => edits.push((t.span, "        ".into())),
                "const" if !in_quote => edits.push((t.span, "let  ".into())),
                "compile_error" if !in_quote => edits.push((t.span, "core.stage.fail".into())),
                "await" | "ffi" if !in_quote => {
                    return Err(error(
                        self.path,
                        t.span,
                        "C001",
                        "suspension or foreign code in a staged query",
                    ));
                }
                _ => {}
            }
        }
        for n in &ast.nodes {
            if n.kind == N::Assignment
                && n.span.start >= span.start
                && n.span.end <= span.end
                && let Some(t) = ast.tokens_in(ast.nodes[n.children[0]].span).first()
                && self.context.values.contains_key(self.text(t.span))
            {
                return Err(error(
                    self.path,
                    t.span,
                    "C005",
                    "compile-time inputs are immutable",
                ));
            }
            if n.kind != N::Call || n.span.start < span.start || n.span.end > span.end {
                continue;
            }
            let name = self.text(ast.nodes[n.children[0]].span);
            if name == "config.has" && n.children.len() == 2 {
                edits.push((
                    Span {
                        start: n.span.start,
                        end: ast.nodes[n.children[1]].span.start,
                    },
                    "core.map.contains(config,".into(),
                ));
                continue;
            }
            if name != "read_input" {
                continue;
            }
            let denied = || {
                error(
                    self.path,
                    n.span,
                    "C001",
                    "read_input requires a declared literal text path",
                )
            };
            if n.children.len() != 2 {
                return Err(denied());
            }
            let arg = &ast.nodes[n.children[1]];
            let raw = arg
                .children
                .first()
                .map(|&i| self.text(ast.nodes[i].span))
                .ok_or_else(denied)?;
            let path = crate::graph::decode(raw).ok_or_else(denied)?;
            if crate::graph::canonical("", &path).as_deref() != Some(&path) {
                return Err(denied());
            }
            let bytes = self.context.resources.get(&path).ok_or_else(denied)?;
            if bytes.len() > available {
                return Err(error(
                    self.path,
                    n.span,
                    "C002",
                    "input exceeds staged bytes",
                ));
            }
            let value = std::str::from_utf8(bytes).map_err(|_| denied())?;
            let literal = format!("{value:?}");
            available = available.checked_sub(literal.len()).ok_or_else(|| {
                error(
                    self.path,
                    n.span,
                    "C002",
                    "input literals exceed staged bytes",
                )
            })?;
            edits.push((n.span, literal));
            self.output.dependencies.push(path);
        }
        edits.sort_by_key(|(s, _)| s.start);
        let mut at = span.start;
        for (s, value) in edits {
            if at > s.start {
                return Err(error(self.path, s, "C001", "overlapping staged calls"));
            }
            locations.push((
                out.len(),
                s.start - at,
                Span {
                    start: at,
                    end: s.start,
                },
            ));
            out.push_str(&ast.source()[at..s.start]);
            locations.push((out.len(), value.len(), s));
            out.push_str(&value);
            at = s.end;
        }
        locations.push((
            out.len(),
            span.end - at,
            Span {
                start: at,
                end: span.end,
            },
        ));
        out.push_str(&ast.source()[at..span.end]);
        Ok(())
    }

    fn query(
        &mut self,
        span: Span,
        ty: Option<&str>,
        statement: bool,
        check: bool,
        depth: usize,
    ) -> Result<Option<Data>> {
        self.evaluate(
            span,
            ty,
            if statement { Some(&[]) } else { None },
            check,
            depth,
        )
    }
    fn evaluate(
        &mut self,
        span: Span,
        ty: Option<&str>,
        outputs: Option<&[String]>,
        check: bool,
        depth: usize,
    ) -> Result<Option<Data>> {
        let (helpers, names) = self.dependencies(span, check, depth)?;
        let mut code = String::new();
        let mut locations = vec![];
        let limits = self.limits;
        let path = self.path;
        let budget_error = || {
            error(
                path,
                span,
                "C002",
                format!("transitive staged budget {limits:?}"),
            )
        };
        for name in names {
            if let Some(data) = self
                .output
                .constants
                .get(&name)
                .or_else(|| self.context.values.get(&name))
            {
                let annotation = data
                    .spelling()
                    .map(|ty| format!(":{ty}"))
                    .unwrap_or_default();
                code.push_str(&format!("let {name}{annotation} = {};\n", data.literal()));
                if code.len() > self.limits.bytes {
                    return Err(budget_error());
                }
            } else if let Some(decl) = self.ast.nodes[self.ast.root]
                .children
                .iter()
                .map(|&id| &self.ast.nodes[id])
                .find(|n| {
                    matches!(n.kind, N::Shape | N::Class | N::Enum | N::Union)
                        && n.name.is_some_and(|sp| self.text(sp) == name)
                })
            {
                let fields: Vec<String> = decl
                    .children
                    .iter()
                    .map(|&c| &self.ast.nodes[c])
                    .filter(|m| matches!(m.kind, N::Field | N::Let | N::Var | N::Const | N::Variant))
                    .filter_map(|m| m.name.map(|sp| format!("{:?}", self.text(sp))))
                    .collect();
                code.push_str(&format!(
                    "let {name} = new {{ name: {name:?}, fields: [{}] }};\n",
                    fields.join(", ")
                ));
                if code.len() > self.limits.bytes {
                    return Err(budget_error());
                }
            }
        }
        for id in helpers {
            let site = self.ast.nodes[id].span;
            self.staged_text(site, &mut code, &mut locations)?;
            code.push('\n');
            if code.len() > self.limits.bytes {
                return Err(budget_error());
            }
        }
        code.push_str("func __hidl_query()");
        if let Some(ty) = ty {
            code.push_str(": ");
            code.push_str(ty)
        }
        code.push_str(" { ");
        self.staged_text(span, &mut code, &mut locations)?;
        if let Some(keys) = outputs {
            code.push_str("\nnew {");
            for key in keys {
                code.push_str(&format!("{key}: {key},"));
            }
            code.push('}');
        }
        code.push_str("\n}");
        if code.len() > self.limits.bytes {
            return Err(budget_error());
        }
        let key = Key {
            path: self.path.to_owned(),
            source: code,
            context: self.context.clone(),
            limits: self.limits,
        };
        let remap = |site: Span| {
            let map = |pos: usize, end: bool| {
                for &(start, len, original) in &locations {
                    if (start < pos || !end && start == pos)
                        && (pos < start + len || end && pos == start + len)
                    {
                        return if len == original.end - original.start {
                            original.start + pos - start
                        } else if end {
                            original.end
                        } else {
                            original.start
                        };
                    }
                }
                if end { span.end } else { span.start }
            };
            Span {
                start: map(site.start, false),
                end: map(site.end, true),
            }
        };
        let outcome = if let Some(hit) = self.cache.entries.get(&key) {
            if check {
                return Ok(None);
            }
            self.cache.hits += 1;
            hit.clone()
        } else {
            let file = Module {
                path: "query.hor",
                source: &key.source,
            };
            let res = crate::resolve(&[file]);
            if let Some(e) = res.errors.first() {
                let code = if e.code == "R001" { "C001" } else { "C003" };
                let location = res.files[0]
                    .ast
                    .nodes
                    .iter()
                    .find(|n| {
                        n.kind == N::Call
                            && res.files[0].ast.nodes[n.children[0]].span == e.site.span
                    })
                    .map_or(e.site.span, |n| n.span);
                return Err(error(self.path, remap(location), code, &e.message));
            }
            let nodes = res.files[0].ast.nodes.len();
            if nodes > self.limits.nodes {
                return Err(budget_error());
            }
            let program = crate::compile_resolved(&res, Profile::Debug).map_err(|err| {
                let (at, why) = match err {
                    CompileError::Lower(LowerError::Unsupported(site, why)) => {
                        (remap(site.span), why.into())
                    }
                    CompileError::Type(d) | CompileError::Shape(d) if !d.is_empty() => {
                        (remap(d[0].site.span), d[0].message.clone())
                    }
                    other => (span, format!("{other:?}")),
                };
                error(self.path, at, "C003", why)
            })?;
            if check {
                return Ok(None);
            }
            let spent = self.output.cost;
            let limits = Budget {
                bytes: self
                    .limits
                    .bytes
                    .checked_sub(spent.bytes + key.source.len())
                    .ok_or_else(budget_error)?,
                steps: self
                    .limits
                    .steps
                    .checked_sub(spent.steps)
                    .ok_or_else(budget_error)?,
                nodes: self
                    .limits
                    .nodes
                    .checked_sub(spent.nodes + nodes)
                    .ok_or_else(budget_error)?,
                depth: self.limits.depth,
            };
            self.cache.evaluations += 1;
            let mut outcome = self.evaluator.evaluate(program, limits).map_err(|mut e| {
                e.path = self.path.to_owned();
                e.span = remap(e.span);
                if e.code == "C002" {
                    e.steps += spent.steps;
                    if let Some(node) = self
                        .ast
                        .nodes
                        .iter()
                        .filter(|n| {
                            n.kind == N::While
                                && n.span.start <= e.span.start
                                && n.span.end >= e.span.end
                        })
                        .min_by_key(|n| n.span.end - n.span.start)
                        && let Some(token) = self.ast.tokens_in(node.span).first()
                    {
                        e.span = token.span;
                    }
                }
                e
            })?;
            outcome.cost.bytes = outcome.cost.bytes.saturating_add(key.source.len());
            outcome.cost.nodes = outcome.cost.nodes.saturating_add(nodes);
            self.cache.entries.insert(key, outcome.clone());
            outcome
        };
        let cost = &mut self.output.cost;
        cost.bytes = cost.bytes.saturating_add(outcome.cost.bytes);
        cost.steps = cost.steps.saturating_add(outcome.cost.steps);
        cost.nodes = cost.nodes.saturating_add(outcome.cost.nodes);
        if cost.bytes > self.limits.bytes
            || cost.steps > self.limits.steps
            || cost.nodes > self.limits.nodes
        {
            return Err(budget_error());
        }
        if outputs.is_none() && outcome.value == Data::Unit {
            return Err(error(self.path, span, "C003", "expected a value"));
        }
        Ok(Some(outcome.value))
    }
}
