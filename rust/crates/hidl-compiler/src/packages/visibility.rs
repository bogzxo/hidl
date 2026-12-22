use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Private,
    Internal,
    Public,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Member {
    pub site: Site,
    pub visibility: Visibility,
    pub node: NodeId,
}

fn prefix<'a>(f: &File<'a>, id: NodeId) -> impl Iterator<Item = &'a str> {
    let n = &f.ast.nodes[id];
    let start = n
        .children
        .iter()
        .map(|&id| &f.ast.nodes[id])
        .take_while(|n| n.kind == N::Annotation)
        .last()
        .map_or(n.span.start, |a| a.span.end);
    f.ast
        .tokens_in(Span {
            start,
            end: n.span.end,
        })
        .iter()
        .map(|t| t.span.text(f.source).unwrap())
        .take_while(|&s| s != "{")
}

fn access(f: &File<'_>, id: NodeId) -> Visibility {
    match prefix(f, id).next() {
        Some("private") => Visibility::Private,
        Some("internal") => Visibility::Internal,
        _ => Visibility::Public,
    }
}

fn compatible(out: &Resolution<'_>, a: Slot, b: Slot) -> bool {
    let header = |slot: Slot| {
        let f = &out.files[slot.frame];
        let id = out.binding(slot).node;
        let n = &f.ast.nodes[id];
        if !matches!(n.kind, N::Class | N::Shape | N::Interface) {
            return None;
        }
        let tokens: Vec<_> = prefix(f, id).filter(|&s| s != "public").collect();
        tokens.contains(&"partial").then_some(tokens)
    };
    header(a).is_some_and(|a| header(b).as_ref() == Some(&a))
}

pub(super) fn register(
    out: &mut Resolution<'_>,
    p: &mut Project,
    tree: &mut Tree,
    globals: &[Scope],
) {
    for (file, scope) in globals.iter().enumerate() {
        let ns = tree.get_mut(&p.namespaces[file]).unwrap();
        let f = &out.files[file];
        for (key, &slot) in scope {
            let b = out.binding(slot);
            let id = b.node;
            let site = b.site;
            let n = &f.ast.nodes[id];
            p.visibility.insert(slot, access(f, id));
            let owner = *ns.names.entry(key.clone()).or_insert(slot);
            if owner != slot && !compatible(out, owner, slot) {
                out.errors.push(names::duplicate(site, out.binding(owner)));
                continue;
            }
            p.parts.entry(owner).or_default().push(slot);
            if !matches!(
                n.kind,
                N::Class | N::Interface | N::Shape | N::Union | N::Enum
            ) {
                continue;
            }
            let mut label = if n.kind == N::Class {
                Visibility::Private
            } else {
                Visibility::Public
            };
            let members = p.members.entry(owner).or_default();
            for &c in &n.children {
                let m = &f.ast.nodes[c];
                if m.kind == N::Access {
                    label = access(f, c);
                    continue;
                }
                if !matches!(
                    m.kind,
                    N::Field
                        | N::Let
                        | N::Var
                        | N::Const
                        | N::Function
                        | N::Event
                        | N::Computed
                        | N::Variant
                ) {
                    continue;
                }
                let Some(span) = m.name else { continue };
                let name = span.text(f.source).unwrap();
                let site = Site { file, span };
                if let Some(prev) = members.get(name) {
                    let mut e = site.error("R003", format!("Duplicate member '{name}'"));
                    e.related.push(prev.site);
                    out.errors.push(e);
                } else {
                    members.insert(
                        name.into(),
                        Member {
                            site,
                            visibility: label,
                            node: c,
                        },
                    );
                }
            }
        }
    }
}

type Targets = BTreeMap<(usize, NodeId), Slot>;

fn signature(
    out: &Resolution<'_>,
    p: &Project,
    targets: &Targets,
    file: usize,
    id: NodeId,
    errors: &mut Vec<Diagnostic>,
) {
    let nodes = &out.files[file].ast.nodes;
    let mut todo = vec![id];
    while let Some(i) = todo.pop() {
        for &c in &nodes[i].children {
            match nodes[c].kind {
                N::Type | N::Parameter | N::TypeParameter => todo.push(c),
                N::Path if nodes[i].kind == N::Type => {
                    if let Some(&slot) = targets.get(&(file, c))
                        && p.visibility
                            .get(&slot)
                            .is_some_and(|&v| v != Visibility::Public)
                    {
                        let mut e = Site {
                            file,
                            span: nodes[c].span,
                        }
                        .error(
                            "R002",
                            format!("Public signature exposes '{}'", out.binding(slot).name),
                        );
                        e.related.push(out.binding(slot).site);
                        errors.push(e);
                    }
                }
                _ => {}
            }
        }
    }
}

fn check_access(
    p: &Project,
    owner: Slot,
    context: Option<Slot>,
    site: Site,
    member: &Member,
    name: &str,
    errors: &mut Vec<Diagnostic>,
) {
    let allowed = match member.visibility {
        Visibility::Public => true,
        Visibility::Private => context == Some(owner),
        Visibility::Internal => p.packages[member.site.file] == p.packages[site.file],
    };
    if !allowed {
        let mut e = site.error("R002", format!("Inaccessible member '{name}'"));
        e.related.push(member.site);
        errors.push(e);
    }
}

pub(super) fn check(out: &mut Resolution<'_>, p: &Project) {
    let targets: Targets = out
        .references
        .iter()
        .filter_map(|r| out.target(r).map(|s| ((r.site.file, r.node), s)))
        .collect();
    let mut errors = vec![];
    let mut owners = BTreeMap::new();
    for (&owner, parts) in &p.parts {
        for &slot in parts {
            let id = out.binding(slot).node;
            if p.members.contains_key(&owner) {
                owners.insert((slot.frame, id), owner);
            }
            if p.visibility[&slot] == Visibility::Public {
                signature(out, p, &targets, slot.frame, id, &mut errors);
            }
        }
        if p.visibility[&owner] == Visibility::Public
            && let Some(members) = p.members.get(&owner)
        {
            for m in members
                .values()
                .filter(|m| m.visibility == Visibility::Public)
            {
                signature(out, p, &targets, m.site.file, m.node, &mut errors);
            }
        }
    }
    let mut declared = BTreeMap::new();
    let mut aliases = BTreeMap::new();
    for (frame, scope) in out.frames.iter().enumerate() {
        let nodes = &out.files[scope.file].ast.nodes;
        for (index, b) in scope.slots.iter().enumerate() {
            let slot = Slot { frame, index };
            if p.members.contains_key(&slot) {
                declared.insert(slot, slot);
                continue;
            }
            let n = &nodes[b.node];
            if let Some(ty) = n
                .children
                .iter()
                .map(|&i| &nodes[i])
                .find(|n| n.kind == N::Type)
                && let Some(&path) = ty.children.first()
                && let Some(&s) = targets.get(&(scope.file, path))
            {
                declared.insert(slot, s);
            } else if names::variable(n.kind)
                && let Some(&expr) = n.children.last()
            {
                let mut value = expr;
                while matches!(nodes[value].kind, N::Call | N::Construction | N::Group)
                    && !nodes[value].children.is_empty()
                {
                    value = nodes[value].children[0];
                }
                if let Some(&s) = targets.get(&(scope.file, value)) {
                    aliases.insert(slot, s);
                }
            }
        }
    }
    // Follow aliases once per binding. Cycles have no inferred receiver.
    while let Some((slot, target)) = aliases.pop_first() {
        let mut path = vec![slot];
        let mut end = target;
        while let Some(s) = aliases.remove(&end) {
            path.push(end);
            end = s;
        }
        if let Some(&ty) = declared.get(&end) {
            for s in path {
                declared.insert(s, ty);
            }
        }
    }
    for (file, f) in out.files.iter().enumerate() {
        let nodes = &f.ast.nodes;
        let mut enclosing = vec![None; nodes.len()];
        for (id, n) in nodes.iter().enumerate().rev() {
            let owner = owners.get(&(file, id)).copied().or(enclosing[id]);
            for &c in &n.children {
                enclosing[c] = owner;
            }
        }
        let mut types = vec![None; nodes.len()];
        for (id, n) in nodes.iter().enumerate() {
            types[id] = targets
                .get(&(file, id))
                .and_then(|s| declared.get(s))
                .copied();
            if n.kind == N::Name && n.span.text(f.source) == Some("this") {
                types[id] = enclosing[id];
            }
            if matches!(n.kind, N::Call | N::Construction | N::Group)
                && let Some(&c) = n.children.first()
            {
                types[id] = types[c];
            }
            // Construction keys are writes, subject to the same access checks as reads.
            let constructed = match n.kind {
                N::Construction => types[id].zip(n.children.last().copied()),
                N::Let | N::Var | N::Const | N::Field => {
                    let ty = n
                        .children
                        .iter()
                        .find(|&&c| nodes[c].kind == N::Type)
                        .and_then(|&t| nodes[t].children.first())
                        .and_then(|&i| types[i]);
                    ty.zip(n.children.last().and_then(|&c| {
                        (nodes[c].kind == N::Object)
                            .then(|| nodes[c].children.last().copied())
                            .flatten()
                    }))
                }
                _ => None,
            };
            if let Some((owner, body)) = constructed
                && let Some(members) = p.members.get(&owner)
            {
                for &key in &nodes[body].children {
                    if let Some(span) = nodes[key].name {
                        let raw = span.text(f.source).unwrap();
                        let name = graph::decode(raw).unwrap_or_else(|| raw.into());
                        if let Some(m) = members.get(&name) {
                            check_access(
                                p,
                                owner,
                                enclosing[id],
                                Site { file, span },
                                m,
                                &name,
                                &mut errors,
                            );
                        }
                    }
                }
            }
            if n.kind != N::Member || targets.contains_key(&(file, id)) {
                continue;
            }
            let Some(owner) = types[n.children[0]] else {
                continue;
            };
            let Some(span) = n.name else { continue };
            let name = span.text(f.source).unwrap();
            let Some(member) = p.members.get(&owner).and_then(|m| m.get(name)) else {
                continue;
            };
            check_access(
                p,
                owner,
                enclosing[id],
                Site { file, span },
                member,
                name,
                &mut errors,
            );
            let decl = &out.files[member.site.file].ast.nodes;
            if let Some(ty) = decl[member.node]
                .children
                .iter()
                .map(|&i| &decl[i])
                .find(|n| n.kind == N::Type)
                && let Some(&path) = ty.children.first()
            {
                types[id] = targets.get(&(member.site.file, path)).copied();
            }
        }
    }
    out.errors.extend(errors);
}
