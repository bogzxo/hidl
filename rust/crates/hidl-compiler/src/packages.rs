use super::*;
use hidl_syntax::NodeKind as N;
use std::collections::{BTreeSet, VecDeque};

pub(crate) mod manifest;
mod visibility;
pub use manifest::{LintLevel, Manifest, ManifestError, parse_manifest};
pub use visibility::{Member, Visibility};

/// Source file view accepted by `compile_report` (alias of [`crate::Module`]).
pub type SourceView<'a> = crate::Module<'a>;

#[derive(Debug, Clone, Copy)]
pub struct Package<'m, 'a> {
    pub manifest: Module<'a>,
    /// Virtual paths relative to this package's root.
    pub modules: &'m [Module<'a>],
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Project {
    pub manifests: BTreeMap<String, Manifest>,
    pub packages: Vec<String>,
    pub namespaces: Vec<String>,
    pub visibility: BTreeMap<Slot, Visibility>,
    /// The first slot identifies the type. Parts follow canonical source order.
    pub parts: BTreeMap<Slot, Vec<Slot>>,
    pub members: BTreeMap<Slot, BTreeMap<String, Member>>,
}

#[derive(Default)]
pub(crate) struct Lookups {
    pub partial: BTreeMap<NodeId, Scope>,
    pub inaccessible: BTreeMap<String, Diagnostic>,
    pub qualified: BTreeMap<NodeId, Qualified>,
}

pub(crate) struct Qualified {
    pub root: String,
    pub span: Span,
    pub result: Result<Slot, Diagnostic>,
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('.')
        .map(|(i, _)| &path[..i])
        .chain(std::iter::once(path))
}

#[derive(Default)]
struct Namespace {
    files: Vec<usize>,
    names: Scope,
}

type Tree = BTreeMap<String, Namespace>;

/// Link a closed package set. Invalid manifests stop registration. Source diagnostics
/// retain the same file, span and slot model as standalone resolution.
pub fn resolve_packages<'a>(
    inputs: &[Package<'_, 'a>],
) -> Result<Resolution<'a>, Vec<ManifestError>> {
    resolve_packages_inner(inputs, |_| None, false, &[])
}

/// With names the host provides to every package, as [`resolve_with_effects`](crate::resolve_with_effects)
/// has them. Those of a Horizon project are its [`host_names`](crate::gameplay::schema::host_names).
pub fn resolve_packages_with_effects<'a>(
    inputs: &[Package<'_, 'a>],
    effects: &[&'static str],
) -> Result<Resolution<'a>, Vec<ManifestError>> {
    resolve_packages_inner(inputs, |_| None, false, effects)
}

/// Keep recovered declarations available to editors. Diagnostics still block compilation.
pub fn resolve_packages_cached<'a, 'p>(
    inputs: &[Package<'_, 'a>],
    lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
) -> Result<Resolution<'a>, Vec<ManifestError>> {
    resolve_packages_cached_with_effects(inputs, lookup, &[])
}

/// [`resolve_packages_cached`] with names the host provides.
pub fn resolve_packages_cached_with_effects<'a, 'p>(
    inputs: &[Package<'_, 'a>],
    lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
    effects: &[&'static str],
) -> Result<Resolution<'a>, Vec<ManifestError>> {
    resolve_packages_inner(inputs, lookup, true, effects)
}

fn resolve_packages_inner<'a, 'p>(
    inputs: &[Package<'_, 'a>],
    lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
    recover: bool,
    effects: &[&'static str],
) -> Result<Resolution<'a>, Vec<ManifestError>> {
    let (manifests, input) = manifest::collect(inputs)?;
    let valid_paths = input.iter().all(|(path, _, _)| path.is_some());
    let (mut out, globals, _) = prepare(input, lookup);
    let mut project = Project {
        manifests,
        ..Project::default()
    };
    if !out.errors.is_empty() && (!recover || !valid_paths) {
        out.project = Some(project);
        return Ok(finish(out));
    }
    let mut tree = Tree::new();
    for (file, f) in out.files.iter().enumerate() {
        let package = f.path.split_once('/').unwrap().0;
        let root = &project.manifests[package].namespace;
        let mut ns = None;
        for &id in &f.ast.nodes[f.ast.root].children {
            let n = &f.ast.nodes[id];
            let site = Site { file, span: n.span };
            match n.kind {
                N::Namespace => {
                    let Some(&child) = n.children.first() else {
                        continue;
                    };
                    let path = shapes::spelling(f, f.ast.nodes[child].span);
                    if ns.is_some() {
                        out.errors
                            .push(site.error("R003", "Duplicate file namespace"));
                    } else if !ancestors(&path).any(|p| p == root) {
                        out.errors
                            .push(site.error("R002", format!("Namespace outside '{root}'")));
                    } else {
                        ns = Some(path);
                    }
                }
                N::Import => out
                    .errors
                    .push(site.error("R001", "File imports require a standalone script")),
                _ => {}
            }
        }
        let ns = ns.unwrap_or_else(|| root.clone());
        tree.entry(ns.clone()).or_default().files.push(file);
        project.namespaces.push(ns);
        project.packages.push(package.to_owned());
    }
    visibility::register(&mut out, &mut project, &mut tree, &globals);
    let mut scopes = vec![];
    for (file, local) in globals.iter().enumerate() {
        scopes.push(link(&mut out, &project, &tree, file, local));
    }
    // A separate member scope keeps bare references valid across partial files.
    // These slots are never added to the namespace's exports.
    for (owner, parts) in project.parts.iter().filter(|(_, parts)| parts.len() > 1) {
        let mut merged = Scope::new();
        for (name, member) in &project.members[owner] {
            let file = member.site.file;
            let slots = &mut out.frames[file].slots;
            merged.insert(
                name.clone(),
                Slot {
                    frame: file,
                    index: slots.len(),
                },
            );
            slots.push(Binding {
                name: name.clone(),
                site: member.site,
                node: member.node,
                exported: false,
                captured: false,
                per_iteration: false,
            });
        }
        for &slot in parts {
            scopes[slot.frame]
                .package
                .as_mut()
                .unwrap()
                .partial
                .insert(out.binding(slot).node, merged.clone());
        }
    }
    out.groups = (0..out.files.len()).map(|i| vec![i]).collect();
    out.effects = effects.to_vec();
    walk::resolve_files(&mut out, scopes, effects);
    initialization(&mut out);
    visibility::check(&mut out, &project);
    out.project = Some(project);
    Ok(finish(out))
}

fn denied(out: &Resolution<'_>, site: Site, slot: Slot) -> Diagnostic {
    let b = out.binding(slot);
    let mut err = site.error("R002", format!("Inaccessible declaration '{}'", b.name));
    err.related.push(b.site);
    err
}

fn accessible(p: &Project, file: usize, slot: Slot) -> bool {
    match p.visibility[&slot] {
        Visibility::Private => slot.frame == file,
        Visibility::Internal => p.packages[file] == p.packages[slot.frame],
        Visibility::Public => true,
    }
}

type Choices = BTreeMap<String, BTreeSet<Slot>>;

fn link(
    out: &mut Resolution<'_>,
    p: &Project,
    tree: &Tree,
    file: usize,
    local: &Scope,
) -> graph::LinkedScope {
    let f = &out.files[file];
    let manifest = &p.manifests[&p.packages[file]];
    let visible = |ns: &&Namespace| {
        ns.files.first().is_some_and(|&i| {
            p.packages[file] == p.packages[i] || manifest.dependencies.contains_key(&p.packages[i])
        })
    };
    let mut pkg = Lookups::default();
    let mut scope = Scope::new();
    let mut invalid = BTreeSet::new();
    let mut explicit = Choices::new();
    let mut wildcard = Choices::new();
    let mut current = Choices::new();
    let mut hidden = Scope::new();
    for (name, &slot) in &tree[&p.namespaces[file]].names {
        if accessible(p, file, slot) {
            current.entry(name.clone()).or_default().insert(slot);
        } else {
            hidden.insert(name.clone(), slot);
        }
    }
    for &id in &f.ast.nodes[f.ast.root].children {
        let n = &f.ast.nodes[id];
        if n.kind != N::Using {
            continue;
        }
        let Some(&child) = n.children.first() else {
            continue;
        };
        let span = f.ast.nodes[child].span;
        let path = shapes::spelling(f, span);
        let site = Site { file, span };
        let Some(ns) = tree.get(&path).filter(visible) else {
            out.errors.push(names::unknown(
                site,
                &path,
                tree.iter()
                    .filter(|(_, s)| visible(s))
                    .map(|(s, _)| s.as_str()),
            ));
            continue;
        };
        if n.children.len() == 1 {
            for (name, &slot) in &ns.names {
                if accessible(p, file, slot) {
                    wildcard.entry(name.clone()).or_default().insert(slot);
                } else {
                    hidden.insert(name.clone(), slot);
                }
            }
            for &target in &ns.files {
                if target != file {
                    out.imports.push(Import {
                        site,
                        target,
                        selections: vec![],
                    });
                }
            }
        } else {
            for &c in &n.children[1..] {
                let span = f.ast.nodes[c].span;
                let name = span.text(f.source).unwrap();
                let at = Site { file, span };
                match ns.names.get(name) {
                    Some(&slot) if accessible(p, file, slot) => {
                        explicit.entry(name.into()).or_default().insert(slot);
                        if slot.frame != file {
                            out.imports.push(Import {
                                site: at,
                                target: slot.frame,
                                selections: vec![(span, slot)],
                            });
                        }
                    }
                    other => {
                        invalid.insert(name.to_owned());
                        out.errors.push(if let Some(&s) = other {
                            denied(out, at, s)
                        } else {
                            names::unknown(at, name, ns.names.keys().map(String::as_str))
                        });
                    }
                }
            }
        }
    }
    for (key, target) in hidden {
        if !invalid.contains(&key) {
            pkg.inaccessible
                .insert(key, denied(out, out.binding(target).site, target));
        }
    }
    for level in [wildcard, explicit, current] {
        for (name, slots) in level {
            if slots.len() == 1 {
                pkg.inaccessible.remove(&name);
                scope.insert(name, *slots.first().unwrap());
            } else {
                scope.remove(&name);
                let related: Vec<_> = slots.iter().map(|&s| out.binding(s).site).collect();
                let mut e = related[0].error("R001", format!("Ambiguous name '{name}'"));
                e.related = related;
                pkg.inaccessible.insert(name, e);
            }
        }
    }
    for (name, &slot) in local {
        // Partial declarations use a single canonical identity in every part.
        scope.insert(
            name.clone(),
            tree[&p.namespaces[file]]
                .names
                .get(name)
                .copied()
                .unwrap_or(slot),
        );
    }
    let mut prefixes = BTreeSet::new();
    for (path, ns) in tree {
        if visible(&ns) {
            prefixes.extend(ancestors(path));
        }
    }
    qualify(out, p, file, tree, &prefixes, &mut pkg);
    graph::LinkedScope {
        names: scope,
        invalid,
        package: Some(pkg),
    }
}

fn qualify(
    out: &Resolution<'_>,
    p: &Project,
    file: usize,
    tree: &Tree,
    prefixes: &BTreeSet<&str>,
    pkg: &mut Lookups,
) {
    let f = &out.files[file];
    let mut paths = BTreeMap::<NodeId, String>::new();
    for (id, n) in f.ast.nodes.iter().enumerate() {
        let Some(span) = n.name else { continue };
        let mut path = String::new();
        if n.kind == N::Member {
            let Some(base) = paths.remove(&n.children[0]) else {
                continue;
            };
            path = base;
        } else if !matches!(n.kind, N::Name | N::Path) {
            continue;
        }
        let mut segments =
            names::words(f, if n.kind == N::Path { n.span } else { span }).peekable();
        while let Some(part) = segments.next() {
            let key = part.text(f.source).unwrap();
            if path.is_empty() {
                if !prefixes.contains(key) {
                    break;
                }
                path.push_str(key);
            } else {
                let ns = tree.get(&path);
                path.push('.');
                path.push_str(key);
                if !prefixes.contains(path.as_str()) {
                    let at = Site { file, span: part };
                    let result = match ns.and_then(|s| s.names.get(key)) {
                        Some(&slot) if accessible(p, file, slot) => Ok(slot),
                        Some(&slot) => Err(denied(out, at, slot)),
                        None => Err(names::unknown(
                            at,
                            key,
                            ns.into_iter()
                                .flat_map(|s| s.names.keys().map(String::as_str)),
                        )),
                    };
                    pkg.qualified.insert(
                        id,
                        Qualified {
                            root: path.split('.').next().unwrap().into(),
                            span: part,
                            result,
                        },
                    );
                    break;
                }
            }
            if segments.peek().is_none() {
                paths.insert(id, path);
                break;
            }
        }
    }
}

fn initialization(out: &mut Resolution<'_>) {
    let mut edges = BTreeMap::new();
    for i in &out.imports {
        edges.insert((i.site.file, i.target), i.site);
    }
    for r in &out.references {
        if let Access::Global(s) = r.access
            && s.frame != r.site.file
            && let std::collections::btree_map::Entry::Vacant(e) =
                edges.entry((r.site.file, s.frame))
        {
            e.insert(r.site);
            out.imports.push(Import {
                site: r.site,
                target: s.frame,
                selections: vec![],
            });
        }
    }
    out.groups = graph::order(out.files.len(), &out.imports);
    let mut order = vec![0; out.files.len()];
    for (pos, &i) in out.groups.iter().flatten().enumerate() {
        order[i] = pos;
    }
    for r in &out.references {
        let Access::Global(slot) = r.access else {
            continue;
        };
        let file = r.site.file;
        if r.frame != file || order[slot.frame] < order[file] {
            continue;
        }
        let b = out.binding(slot);
        let n = &out.files[slot.frame].ast.nodes[b.node];
        if !names::variable(n.kind) || (file == slot.frame && r.site.span.start >= n.span.end) {
            continue;
        }
        let mut e = r.site.error(
            "R004",
            format!("Read of '{}' before initialization", b.name),
        );
        if file != slot.frame {
            e.related.push(edges[&(file, slot.frame)]);
            let mut todo = VecDeque::from([slot.frame]);
            let mut via = BTreeMap::new();
            while let Some(i) = todo.pop_front() {
                if i == file {
                    break;
                }
                for (&(_, target), &site) in edges.range((i, 0)..=(i, usize::MAX)) {
                    if target != slot.frame
                        && let std::collections::btree_map::Entry::Vacant(v) = via.entry(target)
                    {
                        v.insert(site);
                        todo.push_back(target);
                    }
                }
            }
            let mut i = file;
            let mut chain = vec![];
            while let Some(s) = via.get(&i) {
                chain.push(*s);
                i = s.file;
            }
            e.related.extend(chain.into_iter().rev());
        }
        e.related.push(b.site);
        out.errors.push(e);
    }
}
