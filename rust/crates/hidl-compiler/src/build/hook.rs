//! Resolve Build method operands statically, then lower them to query-local
//! typed slots. The reference VM owns all control flow and computation.
use super::*;

#[derive(Debug)]
pub(super) struct Hook {
    body: String,
    actions: Vec<Action>,
    path: String,
    span: Span,
}
#[derive(Debug, Eq, PartialEq)]
enum Action {
    Exclude(String),
    Define(String),
}

pub(super) fn read(f: &File<'_>, i: usize, recipe: &mut Recipe) -> Result<Hook, String> {
    let nodes = &f.ast.nodes;
    let func = &nodes[i];
    let raw = |s: Span| s.text(f.source).unwrap();
    let signature = || invalid(&f.path, func.span, "expected func build(b: Build) { ... }");
    let [param, block] = func.children[..] else {
        return Err(signature());
    };
    let param = &nodes[param];
    let block = &nodes[block];
    if param.kind != N::Parameter
        || param.children.len() != 1
        || raw(nodes[param.children[0]].span) != "Build"
        || block.kind != N::Block
    {
        return Err(signature());
    }
    let receiver = raw(param.name.ok_or_else(signature)?);
    let mut actions = vec![];
    let mut edits = vec![];
    let direct: BTreeSet<_> = block.children.iter().copied().collect();
    let mut statements = BTreeMap::new();
    for (id, n) in nodes.iter().enumerate() {
        if n.kind == N::Statement
            && let Some(&call) = n.children.first()
        {
            statements.insert(call, id);
        }
    }
    let start = block.span.start + 1;
    let end = block.span.end - 1;
    for (id, n) in nodes.iter().enumerate() {
        if n.span.start < start || n.span.end > end {
            continue;
        }
        if n.name.is_some_and(|s| raw(s).starts_with("__hidl_")) {
            return Err(invalid(&f.path, n.span, "reserved build identifier"));
        }
        if n.kind != N::Call {
            continue;
        }
        let method = &nodes[n.children[0]];
        if method.kind != N::Member || raw(nodes[method.children[0]].span) != receiver {
            continue;
        }
        let fail = |msg: &str| invalid(&f.path, n.span, msg);
        let statement = *statements
            .get(&id)
            .ok_or_else(|| fail("Build methods require a statement"))?;
        let args = &n.children[1..];
        let value = |arg: usize| raw(nodes[nodes[arg].children[0]].span);
        let (action, expr) = match (method.name.map(raw), args) {
            (Some("option"), &[k, t, d]) => {
                if !direct.contains(&statement) || nodes[d].name.map(raw) != Some("default") {
                    return Err(fail(
                        "expected unconditional Build.option with named default",
                    ));
                }
                let key = graph::decode(value(k))
                    .ok_or_else(|| fail("expected a literal option name"))?;
                let default = scalar(value(d))
                    .filter(|x| x.spelling() == Some(value(t)))
                    .ok_or_else(|| fail("option type must match default"))?;
                recipe.register(&key, default, docs(f.source, n.span.start), n.span)?;
                edits.push((nodes[statement].span, String::new()));
                continue;
            }
            (Some("exclude"), &[ns]) => {
                let arg = &nodes[nodes[ns].children[0]];
                if !matches!(arg.kind, N::Name | N::Member) {
                    return Err(fail("exclude requires a namespace reference"));
                }
                (
                    Action::Exclude(crate::shapes::spelling(f, arg.span)),
                    "true",
                )
            }
            (Some("define"), &[name, v]) => {
                let call = &nodes[nodes[name].children[0]];
                if call.kind != N::Call
                    || call.children.len() != 2
                    || raw(nodes[call.children[0]].span) != "nameof"
                    || nodes[nodes[call.children[1]].children[0]].kind != N::Name
                {
                    return Err(fail("define requires nameof(option)"));
                }
                (Action::Define(value(call.children[1]).into()), value(v))
            }
            _ => {
                return Err(fail(
                    "expected option, exclude or define with valid arguments",
                ));
            }
        };
        let slot = actions
            .iter()
            .position(|a| a == &action)
            .unwrap_or_else(|| {
                actions.push(action);
                actions.len() - 1
            });
        edits.push((n.span, format!("__hidl_slot{slot} = {expr}")));
    }
    edits.sort_by_key(|(s, _)| s.start);
    let mut body = String::new();
    let mut at = start;
    for (span, expr) in edits {
        if at > span.start {
            return Err(invalid(&f.path, span, "nested build operations"));
        }
        body.push_str(&f.source[at..span.start]);
        body.push_str(&expr);
        at = span.end;
    }
    body.push_str(&f.source[at..end]);
    Ok(Hook {
        body,
        actions,
        path: f.path.clone(),
        span: func.span,
    })
}
impl Hook {
    pub(super) fn run(
        &self,
        cache: &mut Cache,
        vm: &mut impl Evaluator,
        context: &Context,
        budget: Budget,
        namespaces: &BTreeSet<String>,
        options: &mut BTreeMap<String, Data>,
    ) -> Result<BTreeSet<String>, String> {
        let fail = |msg: String| invalid(&self.path, self.span, msg);
        let mut module = String::from("comptime {\n");
        for (i, action) in self.actions.iter().enumerate() {
            let value = match action {
                Action::Exclude(ns) if namespaces.contains(ns) => &Data::Bool(false),
                Action::Exclude(ns) => return Err(fail(format!("unknown namespace {ns}"))),
                Action::Define(name) => options
                    .get(name)
                    .ok_or_else(|| fail(format!("unknown option {name}")))?,
            };
            module.push_str(&format!(
                "var __hidl_slot{i}:{} = {};\n",
                value.spelling().unwrap(),
                value.literal()
            ));
        }
        module.push_str(&self.body);
        for i in 0..self.actions.len() {
            module.push_str(&format!("\nconst __hidl_out{i}=__hidl_slot{i};"));
        }
        module.push_str("\n}");
        let out = cache
            .expand(
                vm,
                Module {
                    path: "project.hor",
                    source: &module,
                },
                context,
                budget,
            )
            .map_err(|e| fail(format!("build hook {e}")))?;
        let mut excluded = BTreeSet::new();
        for (i, action) in self.actions.iter().enumerate() {
            let result = out
                .constants
                .get(&format!("__hidl_out{i}"))
                .ok_or_else(|| fail("build did not produce configuration values".into()))?;
            match action {
                Action::Exclude(ns) if result == &Data::Bool(true) => {
                    excluded.insert(ns.clone());
                }
                Action::Exclude(_) => {}
                Action::Define(k) => {
                    if options[k].spelling() != result.spelling() {
                        return Err(fail(format!("wrong type for {k}")));
                    }
                    options.insert(k.clone(), result.clone());
                }
            }
        }
        Ok(excluded)
    }
}
