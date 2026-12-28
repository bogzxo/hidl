use super::*;
use crate::{Applicability, Fix};
use std::sync::{Mutex, PoisonError};
use std::ops::Range;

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

pub(crate) fn access(f: &File<'_>, id: NodeId) -> Visibility {
    match prefix(f, id).next() {
        Some("private") => Visibility::Private,
        Some("internal") => Visibility::Internal,
        _ => Visibility::Public,
    }
}

/// Who sees a static member, which its class says as of every other member.
pub(crate) fn of_static(f: &File<'_>, id: NodeId) -> Option<Visibility> {
    let nodes = &f.ast.nodes;
    let mut classes = nodes[f.ast.root].children.iter();
    let class = classes.find(|&&class| f.ast.statics(class).any(|member| member == id))?;
    let before = nodes[*class]
        .children
        .iter()
        .take_while(|&&child| child < id);
    let label = before
        .filter(|&&child| nodes[child].kind == N::Access)
        .last();
    Some(label.map_or(unsaid(f, *class), |&label| access(f, label)))
}

/// Who sees the members of `class` that stand below no `public:`, `internal:` or `private:`. Whoever has an entity reads
/// what its behaviours have, so everybody sees what a behaviour has itself.
fn unsaid(f: &File<'_>, class: NodeId) -> Visibility {
    if f.ast.nodes[class].kind == N::Class && !f.ast.is_behaviour(class) { Visibility::Private } else { Visibility::Public }
}

/// The members of `class` that others see than the class itself.
pub(crate) fn seen(f: &File<'_>, class: NodeId) -> Vec<NodeId> {
    let (mut now, mut seen) = (unsaid(f, class), vec![]);
    for &member in &f.ast.nodes[class].children {
        match f.ast.nodes[member].kind {
            N::Access => now = access(f, member),
            _ if now != Visibility::Private => seen.push(member),
            _ => {}
        }
    }
    seen
}

/// Puts `public:` above the member whose name stands at `member`, and above the one behind it what counted there before.
/// `None` for a class that nobody here can change.
pub(crate) fn make_public(files: &[File<'_>], member: Site) -> Option<Fix> {
    let f = &files[member.file];
    let is_ours = f.path != crate::gameplay::ENGINE && f.source != super::extension::LIBRARY.script.source && !super::written::is_ours(f) && !crate::layouts::is_made(f.source);
    let nodes = &f.ast.nodes;
    let is_around = |id: &NodeId| {
        let span = nodes[*id].span;
        span.start <= member.span.start && member.span.end <= span.end
    };
    let class = nodes[f.ast.root].children.iter().find(|&id| is_ours && is_around(id))?;
    let parts = &nodes[*class].children;
    let at = parts.iter().position(is_around)?;
    let label = parts[..at].iter().rev().find(|&&part| nodes[part].kind == N::Access);
    let before = match label.map(|&label| access(f, label)) {
        Some(Visibility::Internal) => "internal:",
        _ => "private:",
    };
    let above = |part: NodeId, word: &str| {
        let line = |at: usize| f.source[..at].rfind('\n').map_or(0, |end| end + 1);
        let start = nodes[part].span.start;
        let mut at = line(start);
        if !f.source[at..start].trim().is_empty() {
            return (Site { file: member.file, span: Span { start, end: start } }, format!("{word} "));
        }
        // A comment belongs to what stands below it.
        while at > 0 && f.source[line(at - 1)..at].trim_start().starts_with("//") {
            at = line(at - 1);
        }
        (Site { file: member.file, span: Span { start: at, end: at } }, format!("{word}\n"))
    };
    let next = parts.get(at + 1).filter(|&&next| nodes[next].kind != N::Access);
    let edits = std::iter::once(above(parts[at], "public:")).chain(next.map(|&next| above(next, before))).collect();
    let title = format!("Make '{}' public", member.span.text(f.source)?);
    Some(Fix { title, edits, applicability: Applicability::MaybeIncorrect })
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
            p.visibility
                .insert(slot, of_static(f, id).unwrap_or_else(|| access(f, id)));
            let owner = *ns.names.entry(key.clone()).or_insert(slot);
            if owner != slot {
                let before = out.binding(owner);
                let guarded =
                    |b: &crate::Binding| chosen::is_guarded(&out.files[b.site.file].ast, b.node);
                if guarded(b) || guarded(before) {
                    continue;
                }
                if !compatible(out, owner, slot) {
                    out.errors.push(names::duplicate(site, out.binding(owner)));
                    continue;
                }
                p.owners.insert(slot, owner);
            }
            p.parts.entry(owner).or_default().push(slot);
            if !matches!(
                n.kind,
                N::Class | N::Interface | N::Shape | N::Union | N::Enum
            ) {
                continue;
            }
            let mut label = unsaid(f, id);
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
                    if [c, prev.node]
                        .iter()
                        .any(|&id| chosen::is_guarded(&f.ast, id))
                    {
                        continue;
                    }
                    let mut e = site.error("R003", format!("'{name}' is there twice"));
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

/// What each node of the files that were read refers to.
struct Targets {
    files: Vec<Option<Vec<(NodeId, Slot)>>>,
    /// The other files that somebody asked for.
    missing: Mutex<BTreeSet<usize>>,
}

impl Targets {
    fn new(out: &Resolution<'_>, read: &BTreeSet<usize>) -> Self {
        let mut files = vec![None; out.files.len()];
        for &file in read {
            files[file] = Some(vec![]);
        }
        for r in &out.references {
            if let (Some(slot), Some(file)) = (out.target(r), &mut files[r.site.file]) {
                file.push((r.node, slot));
            }
        }
        for file in files.iter_mut().flatten() {
            // Of two for the same node the later one counts.
            file.reverse();
            file.sort_by_key(|&(node, _)| node);
            file.dedup_by_key(|&mut (node, _)| node);
        }
        let missing = Mutex::default();
        Self { files, missing }
    }
    fn get(&self, file: usize, node: NodeId) -> Option<Slot> {
        let Some(known) = &self.files[file] else {
            self.missing.lock().unwrap_or_else(PoisonError::into_inner).insert(file);
            return None;
        };
        known
            .binary_search_by_key(&node, |&(node, _)| node)
            .ok()
            .map(|i| known[i].1)
    }
}

/// The types of bindings.
struct Types<'a, 's> {
    out: &'a Resolution<'s>,
    p: &'a Project,
    targets: &'a Targets,
    /// Those that take their type from another binding.
    known: BTreeMap<Slot, Option<Slot>>,
}

impl Types<'_, '_> {
    /// The type of a binding, or the binding that has the same type.
    fn step(&self, slot: Slot) -> Option<Result<Slot, Slot>> {
        let Self {
            out, p, targets, ..
        } = self;
        if slot.frame < out.files.len() && p.members.contains_key(&slot) {
            return Some(Ok(slot));
        }
        let file = out.binding(slot).site.file;
        let nodes = &out.files[file].ast.nodes;
        let n = &nodes[out.binding(slot).node];
        let mut children = n.children.iter().map(|&i| &nodes[i]);
        if let Some(ty) = children.find(|n| n.kind == N::Type)
            && let Some(&path) = ty.children.first()
            && let Some(s) = targets.get(file, path)
        {
            return Some(Ok(self.behind(s)));
        }
        if !names::variable(n.kind) {
            return None;
        }
        let mut value = *n.children.last()?;
        while matches!(nodes[value].kind, N::Call | N::Construction | N::Group)
            && let Some(&first) = nodes[value].children.first()
        {
            value = first;
        }
        targets.get(file, value).map(Err)
    }
    /// The type that a type alias stands for, if that is one of a script. Every other type stands for itself.
    fn behind(&self, slot: Slot) -> Slot {
        let mut at = slot;
        // One that stands for itself is a mistake of its own.
        for _ in 0..16 {
            let binding = self.out.binding(at);
            let nodes = &self.out.files[binding.site.file].ast.nodes;
            if nodes[binding.node].kind != N::Alias {
                break;
            }
            let ty = nodes[binding.node].children.iter().map(|&child| &nodes[child]).find(|child| child.kind == N::Type);
            let Some(next) = ty.and_then(|ty| self.targets.get(binding.site.file, *ty.children.first()?)) else { break };
            at = next;
        }
        at
    }
    fn of(&mut self, slot: Slot) -> Option<Slot> {
        let mut end = match self.step(slot)? {
            Ok(ty) => return Some(ty),
            Err(next) => next,
        };
        // Follow aliases once per binding. Cycles have no inferred receiver.
        let mut path = vec![slot];
        let ty = loop {
            if let Some(&ty) = self.known.get(&end) {
                break ty;
            }
            if path.contains(&end) {
                break None;
            }
            match self.step(end) {
                Some(Err(next)) => {
                    path.push(end);
                    end = next;
                }
                Some(Ok(ty)) => break Some(ty),
                None => break None,
            }
        };
        self.known.extend(path.into_iter().map(|slot| (slot, ty)));
        ty
    }
}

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
                    if let Some(slot) = targets.get(file, c)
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

/// `class` is the name of what `owner` declares.
#[allow(clippy::too_many_arguments)]
fn check_access(
    out: &Resolution<'_>,
    p: &Project,
    class: &str,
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
        let message = match member.visibility {
            Visibility::Internal => format!("'{name}' is internal, so only the package it is in can use it."),
            _ => names::private(name, class),
        };
        let mut e = site.error("R002", message);
        e.related.push(member.site);
        // Another package is somebody else's.
        let is_near = p.packages[member.site.file] == p.packages[site.file];
        e.fixes.extend(is_near.then(|| make_public(&out.files, member.site)).flatten());
        errors.push(e);
    }
}

/// The member of a type with this name, and the class that declares it, which may be one that `owner` builds on.
fn member<'p>(
    out: &Resolution<'_>,
    p: &'p Project,
    owner: Slot,
    name: &str,
) -> Option<(Slot, &'p Member)> {
    if let Some(member) = p.members.get(&owner)?.get(name) {
        return Some((owner, member));
    }
    let class = (owner.frame, out.binding(owner).node);
    if out.files[class.0].ast.nodes[class.1].kind != N::Class {
        return None;
    }
    bases::chain(&out.files, class)
        .into_iter()
        .find_map(|(file, node)| {
            let index = out.frames[file].slots.iter().position(|b| b.node == node)?;
            let slot = Slot { frame: file, index };
            let owner = p.owners.get(&slot).copied().unwrap_or(slot);
            Some((owner, p.members.get(&owner)?.get(name)?))
        })
}

/// What is wrong in `files`, and which files have to be read besides those in `read` before that is certain.
pub(super) fn check(
    out: &Resolution<'_>,
    p: &Project,
    files: Range<usize>,
    read: &BTreeSet<usize>,
) -> (Vec<Diagnostic>, BTreeSet<usize>) {
    let targets = Targets::new(out, read);
    let first = files.start;
    let errors = crate::many::of_files(&out.files[files], |at| of_file(out, p, &targets, first + at));
    (errors.concat(), targets.missing.into_inner().unwrap_or_else(PoisonError::into_inner))
}

fn of_file(out: &Resolution<'_>, p: &Project, targets: &Targets, file: usize) -> Vec<Diagnostic> {
    let mut declared = Types { out, p, targets, known: BTreeMap::new() };
    let mut errors = vec![];
    let f = &out.files[file];
    let nodes = &f.ast.nodes;
    // The types whose members are here, by the node that has them.
    let mut owners = vec![];
    for (index, b) in out.frames[file].slots.iter().enumerate() {
        let slot = Slot { frame: file, index };
        let owner = p.owners.get(&slot).copied().unwrap_or(slot);
        let Some(&visibility) = p.visibility.get(&slot) else {
            continue;
        };
        if !p.parts.contains_key(&owner) {
            continue;
        }
        // An alias is the way to hand on a type whose name nobody else is to write.
        if visibility == Visibility::Public && nodes[b.node].kind != N::Alias {
            signature(out, p, targets, file, b.node, &mut errors);
        }
        let Some(members) = p.members.get(&owner) else {
            continue;
        };
        owners.push((b.node, owner));
        if p.visibility[&owner] == Visibility::Public {
            let here = members.values().filter(|m| m.site.file == file);
            for m in here.filter(|m| m.visibility == Visibility::Public) {
                signature(out, p, targets, file, m.node, &mut errors);
            }
        }
    }
    let mut enclosing = vec![None; nodes.len()];
    owners.sort_unstable();
    for (id, n) in nodes.iter().enumerate().rev() {
        let own = owners
            .pop_if(|&mut (node, _)| node == id)
            .map(|(_, owner)| owner);
        let owner = own.or(enclosing[id]);
        for &c in &n.children {
            enclosing[c] = owner;
        }
    }
    let mut types = vec![None; nodes.len()];
    let mut known = targets.files[file].iter().flatten().peekable();
    for (id, n) in nodes.iter().enumerate() {
        let target = known
            .next_if(|&&(node, _)| node == id)
            .map(|&(_, slot)| slot);
        types[id] = target.and_then(|slot| declared.of(slot));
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
                            out,
                            p,
                            &out.binding(owner).name,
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
        if let Some(b) = target.map(|slot| out.binding(slot))
            && b.inherited
            && let Some(class) = enclosing[id]
            && let Some((owner, found)) = member(out, p, class, &b.name)
        {
            let site = Site { file, span: n.span };
            check_access(out, p, &out.binding(owner).name, owner, enclosing[id], site, found, &b.name, &mut errors);
        }
        if let Some(slot) = target
            && let Some((class, name)) = out.binding(slot).name.split_once('.')
            && let Some(&visibility) = p.visibility.get(&slot)
        {
            let place =
                |slot: Slot| (&p.namespaces[slot.frame], out.binding(slot).name.as_str());
            let context =
                enclosing[id].filter(|&of| place(of) == (&p.namespaces[slot.frame], class));
            let owner = context.unwrap_or(slot);
            let site = Site {
                file,
                span: n.name.unwrap_or(n.span),
            };
            let member = Member {
                site: out.binding(slot).site,
                visibility,
                node: out.binding(slot).node,
            };
            check_access(out, p, class, owner, context, site, &member, name, &mut errors);
        }
        if n.kind != N::Member || target.is_some() {
            continue;
        }
        let Some(owner) = types[n.children[0]] else {
            continue;
        };
        let Some(span) = n.name else { continue };
        let name = span.text(f.source).unwrap();
        let Some((owner, member)) = member(out, p, owner, name) else {
            continue;
        };
        check_access(
            out,
            p,
            &out.binding(owner).name,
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
            types[id] = targets.get(member.site.file, path).map(|slot| declared.behind(slot));
        }
    }
    errors
}
