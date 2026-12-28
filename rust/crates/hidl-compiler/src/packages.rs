use super::*;
use crate::layouts::NAMESPACE as LAYOUTS;
use crate::scopes::Names;
use hidl_syntax::NodeKind as N;
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

pub use hidl_syntax::files;
mod actions;
pub mod extension;
pub mod lints;
mod settings;
pub mod sockets;
pub mod windows;
pub mod written;
pub(crate) mod manifest;
mod visibility;
pub use actions::{Action, Button, action, actions, engine_actions};
pub use lints::{LintLevel, Lints};
pub use manifest::{Manifest, ManifestError, UNKNOWN_FIELD, UnknownField, parse_manifest, typing_in, typing_of, unknown_fields};
pub use settings::test_limit;
pub use settings::{Block, Code, Purpose, Settings, blocks};
pub(crate) use visibility::{access, make_public, of_static, seen};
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
    /// The type that a part belongs to, for all parts but the first.
    pub(crate) owners: BTreeMap<Slot, Slot>,
}

#[derive(Default)]
pub(crate) struct Lookups {
    pub partial: BTreeMap<NodeId, Scope>,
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
    Linked::new(inputs, lookup, recover, effects).map(Linked::into_all)
}

/// The files of a project with what each declares, ready to resolve a single one.
///
/// To know what the names in a file mean takes the declarations of all files, but what is written inside of the
/// others only here and there. So [`file`](Self::file) costs about the time of that file, where
/// [`resolve_packages_cached_with_effects`] goes through the whole project.
pub struct Linked<'a> {
    /// Before the first request and between them only the declarations are in here.
    out: Resolution<'a>,
    project: Project,
    globals: Vec<Scope>,
    tree: Tree,
    shared: Shared,
    /// The members of types in parts, by file.
    partial: BTreeMap<usize, BTreeMap<NodeId, Scope>>,
    /// What is wrong with the syntax and the declarations.
    errors: Vec<Diagnostic>,
    /// How many slots each file has at its top.
    slots: Vec<usize>,
    /// What the files import by their paths, if they are scripts without a package.
    scripts: Option<(Vec<Import>, Vec<graph::LinkedScope>)>,
    state: State,
}

#[derive(PartialEq, Eq)]
enum State {
    /// Files can be resolved one by one.
    Open,
    /// The answer to every request is the whole project, which is not there yet.
    Whole,
    /// `out` is the answer to every request.
    Done,
}

impl<'a> Linked<'a> {
    /// For editors: declarations that the parser recovered are there, next to the errors.
    pub fn for_editor<'p>(
        inputs: &[Package<'_, 'a>],
        lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
        effects: &[&'static str],
    ) -> Result<Self, Vec<ManifestError>> {
        Self::new(inputs, lookup, true, effects)
    }

    /// For programs, with names the host provides.
    pub fn for_program(
        inputs: &[Package<'_, 'a>],
        effects: &[&'static str],
    ) -> Result<Self, Vec<ManifestError>> {
        Self::new(inputs, |_| None, false, effects)
    }

    fn new<'p>(
        inputs: &[Package<'_, 'a>],
        lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
        recover: bool,
        effects: &[&'static str],
    ) -> Result<Self, Vec<ManifestError>> {
        let (manifests, input) = manifest::collect(inputs)?;
        let valid_paths = input.iter().all(|(path, _, _)| path.is_some());
        let (mut out, globals, _) = prepare(input, lookup);
        out.effects = effects.to_vec();
        if manifests.contains_key(extension::LIBRARY.name) {
            out.effects.extend(extension::HOST_NAMES);
        }
        let mut linked = Self {
            project: Project {
                manifests,
                ..Project::default()
            },
            out,
            globals,
            tree: Tree::new(),
            shared: Shared::default(),
            partial: BTreeMap::new(),
            errors: vec![],
            slots: vec![],
            scripts: None,
            state: State::Open,
        };
        if !linked.out.errors.is_empty() && (!recover || !valid_paths) {
            linked.out.project = Some(std::mem::take(&mut linked.project));
            linked.out = finish(linked.out);
            linked.state = State::Done;
            return Ok(linked);
        }
        linked.declare();
        // What a worker may touch depends on everybody who calls it.
        if linked.out.files.iter().any(isolation::works) {
            linked.state = State::Whole;
        }
        Ok(linked)
    }

    /// Scripts that say which namespace they are in, but have no package. They
    /// see each other as the files of a package do, and may import files too.
    /// One that names no namespace is on its own.
    pub(crate) fn scripts(
        out: Resolution<'a>,
        globals: Vec<Scope>,
        imports: (Vec<Import>, Vec<graph::LinkedScope>),
    ) -> Resolution<'a> {
        let mut linked = Self {
            out,
            project: Project::default(),
            globals,
            tree: Tree::new(),
            shared: Shared::default(),
            partial: BTreeMap::new(),
            errors: vec![],
            slots: vec![],
            scripts: Some(imports),
            state: State::Whole,
        };
        linked.declare();
        let mut out = linked.into_all();
        out.scripts = out.project.take();
        out
    }

    fn declare(&mut self) {
        self.namespaces();
        visibility::register(
            &mut self.out,
            &mut self.project,
            &mut self.tree,
            &self.globals,
        );
        self.parts();
        self.slots = self.out.frames.iter().map(|f| f.slots.len()).collect();
        self.errors = std::mem::take(&mut self.out.errors);
    }

    /// The path of each file and the namespace it is in. `None` if some of the files can't be read.
    pub fn spaces(&self) -> Option<Vec<(String, String)>> {
        let names = &self
            .out
            .project
            .as_ref()
            .unwrap_or(&self.project)
            .namespaces;
        let paths = self.out.files.iter().map(|f| f.path.clone());
        (names.len() == self.out.files.len()).then(|| paths.zip(names.iter().cloned()).collect())
    }

    /// Every file resolved, as [`resolve_packages_with_effects`] does it.
    pub fn whole(self) -> Resolution<'a> {
        self.into_all()
    }

    /// All files, in the order of their paths. The place in this list is what [`file`](Self::file) wants.
    pub fn files(&self) -> &[File<'a>] {
        &self.out.files
    }

    /// The place of the file with this path, which starts with the name of its package.
    pub fn position(&self, path: &str) -> Option<usize> {
        self.out
            .files
            .binary_search_by(|f| f.path.as_str().cmp(path))
            .ok()
    }

    /// What the whole resolution says about this file: its scope, references, frames, imports and errors. There
    /// may be the same for some other files, which it needed to read. Errors in files it did not read are left out.
    pub fn file(&mut self, file: usize) -> &Resolution<'a> {
        if self.state == State::Open && !self.one(file) {
            self.state = State::Whole;
        }
        if self.state == State::Whole {
            self.all();
        }
        &self.out
    }

    fn into_all(mut self) -> Resolution<'a> {
        if self.state != State::Done {
            self.all();
        }
        self.out
    }

    fn all(&mut self) {
        self.reset();
        self.out.errors = std::mem::take(&mut self.errors);
        if let Some((imports, _)) = &mut self.scripts {
            self.out.imports = std::mem::take(imports);
        }
        let files = 0..self.out.files.len();
        crate::phases::timed("names", || {
            let imported = self.scripts.as_mut().map(|(_, imported)| std::mem::take(imported));
            let effects = std::mem::take(&mut self.out.effects);
            let known = walk::Effects::new(&effects);
            let all = crate::many::of_files(&self.out.files, |file| {
                self.resolved(file, imported.as_ref().map(|all| &all[file]), &known)
            });
            for (file, resolved) in all.into_iter().enumerate() {
                self.join(file, resolved);
            }
            self.out.effects = effects;
        });
        self.out.groups = files.clone().map(|i| vec![i]).collect();
        crate::phases::timed("first values", || initialization(&mut self.out));
        let read = files.clone().collect();
        let (errors, _) = crate::phases::timed("access", || visibility::check(&self.out, &self.project, files, &read));
        self.answer(errors);
        self.state = State::Done;
    }

    /// Whether this file could be resolved alone.
    fn one(&mut self, file: usize) -> bool {
        self.reset();
        self.out.part = Some(Part {
            file,
            read: BTreeSet::new(),
            seen: BTreeSet::new(),
        });
        let mut todo = BTreeSet::from([file]);
        let errors = loop {
            for file in todo {
                self.read(file);
            }
            let (_, behind) = aliases::settle(&mut self.out);
            if !behind.is_empty() {
                todo = behind;
                continue;
            }
            let files = file..file + 1;
            let read = &self.out.part.as_ref().unwrap().read;
            let (errors, mut missing) = visibility::check(&self.out, &self.project, files, read);
            missing.append(&mut shapes::examine(&self.out).1);
            if missing.is_empty() {
                break errors;
            }
            todo = missing;
        };
        let mut early = vec![];
        let mut others = vec![];
        for r in self.out.references.iter().filter(|r| r.site.file == file) {
            if let Some(slot) = initializes(&self.out, r) {
                if slot.frame == file {
                    early.push(uninitialized(&self.out, r.site, slot));
                } else {
                    others.push(slot.frame);
                }
            }
        }
        if self.leads(others, file) {
            return false;
        }
        let out = &mut self.out;
        let seen = &out.part.as_ref().unwrap().seen;
        let known = self.errors.iter().filter(|e| seen.contains(&e.site.file));
        out.errors.extend(known.cloned());
        out.errors.extend(early);
        self.answer(errors);
        true
    }

    /// Resolve a file for the sake of the one that was asked for, if it is not there yet.
    fn read(&mut self, file: usize) {
        if !self.out.part.as_mut().unwrap().read.insert(file) {
            return;
        }
        let before = self.out.references.len();
        self.resolve(file);
        let seen = &mut self.out.part.as_mut().unwrap().seen;
        seen.insert(file);
        for r in &self.out.references[before..] {
            if let Access::Global(slot) = r.access {
                seen.insert(slot.frame);
            }
        }
    }

    /// Whether one of the files `from` needs the file `to`, directly or through others.
    fn leads(&mut self, from: Vec<usize>, to: usize) -> bool {
        let mut seen = BTreeSet::new();
        let mut todo = from;
        while let Some(file) = todo.pop() {
            if file == to {
                return true;
            }
            if !seen.insert(file) {
                continue;
            }
            self.read(file);
            let imports = self.out.imports.iter().filter(|i| i.site.file == file);
            todo.extend(imports.map(|i| i.target));
            for r in self.out.references.iter().filter(|r| r.site.file == file) {
                if let Access::Global(slot) = r.access {
                    todo.push(slot.frame);
                }
            }
        }
        false
    }

    fn answer(&mut self, errors: Vec<Diagnostic>) {
        let out = &mut self.out;
        out.errors.extend(errors);
        let (errors, _) = aliases::settle(out);
        out.errors.extend(errors);
        out.project = Some(std::mem::take(&mut self.project));
        let errors = sockets::not_allowed(out);
        out.errors.extend(errors);
        sort(out);
    }

    /// Back to the declarations.
    fn reset(&mut self) {
        let out = &mut self.out;
        if let Some(project) = out.project.take() {
            self.project = project;
        }
        if let Some(part) = out.part.take() {
            for file in part.read {
                out.file_scopes[file] = FileScope::default();
                out.frames[file].slots.truncate(self.slots[file]);
            }
        }
        out.frames.truncate(out.files.len());
        out.imports.clear();
        out.references.clear();
        out.errors.clear();
        out.deferred.clear();
    }

    fn resolve(&mut self, file: usize) {
        let effects = std::mem::take(&mut self.out.effects);
        let resolved = self.resolved(file, None, &walk::Effects::new(&effects));
        self.out.effects = effects;
        self.join(file, resolved);
    }

    /// What the names in a file mean. `imported` is what it has from files that it imports by their paths.
    fn resolved(&self, file: usize, imported: Option<&graph::LinkedScope>, effects: &walk::Effects<'_>) -> Resolved {
        let mut imports = vec![];
        let mut errors = vec![];
        let place = Place { out: &self.out, p: &self.project, tree: &self.tree, shared: &self.shared, file };
        let mut scope = link(place, &self.globals[file], &mut imports, &mut errors);
        if let (Some(package), Some(partial)) = (&mut scope.package, self.partial.get(&file)) {
            package.partial.clone_from(partial);
        }
        if let Some(imported) = imported {
            for (name, &slot) in &imported.names.own {
                scope.names.own.entry(name.clone()).or_insert(slot);
            }
            scope.invalid.extend(imported.invalid.iter().cloned());
        }
        // The order of the files is looked at afterwards.
        let mut pending = BTreeSet::new();
        let walked = walk::resolve_file(&self.out, file, scope, &self.slots, &mut pending, effects);
        errors.extend(self.wrong_extension(file));
        Resolved { imports, errors, walked }
    }

    /// Settings and commands of an extension that don't fit to its project file.
    fn wrong_extension(&self, file: usize) -> Vec<Diagnostic> {
        let packages = &self.project.packages;
        let Some(manifest) = packages.get(file).and_then(|package| self.project.manifests.get(package)) else {
            return vec![];
        };
        let own = &self.out.files[file];
        let missing = manifest.extension.as_ref().map(|settings| extension::missing_settings(own, settings));
        let missing = missing.into_iter().flatten().map(|wrong| ("R001", wrong));
        let before = (0..file).filter(|&other| packages.get(other) == packages.get(file)).map(|other| &self.out.files[other]);
        let commands = extension::wrong_commands(own, before, manifest.extension.is_some());
        let commands = commands.into_iter().map(|wrong| ("T010", wrong));
        missing.chain(commands).map(|(code, (span, message))| Site { file, span }.error(code, message)).collect()
    }

    fn join(&mut self, file: usize, resolved: Resolved) {
        self.out.imports.extend(resolved.imports);
        self.out.errors.extend(resolved.errors);
        resolved.walked.join(&mut self.out, file);
    }

    fn namespaces(&mut self) {
        let Self {
            out,
            project,
            tree,
            scripts,
            ..
        } = self;
        for (file, f) in out.files.iter().enumerate() {
            let (package, root) = match scripts {
                Some(_) => (written::of(f).map_or("", |ours| ours.name()), None),
                None => {
                    let package = f.path.split_once('/').unwrap().0;
                    (package, Some(&project.manifests[package].namespace).filter(|root| !root.is_empty()))
                }
            };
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
                                .push(site.error("R003", "A file has one namespace, and this is the second"));
                        } else if let Some(root) = root
                            && !ancestors(&path).any(|p| p == root)
                        {
                            out.errors
                                .push(site.error("R002", format!("Namespace outside '{root}'")));
                        } else if root.is_none()
                            && scripts.is_none()
                            && let Some(other) = whose(&project.manifests, &project.packages, tree, package, &path)
                        {
                            out.errors.push(site.error("R003", format!("Namespace overlaps package '{other}'")));
                        } else {
                            ns = Some(path);
                        }
                    }
                    N::Import if scripts.is_none() => out
                        .errors
                        .push(site.error("R001", "A project finds its files by their namespace. Write `using` and the namespace")),
                    _ => {}
                }
            }
            // No package and no namespace can have this name.
            let alone = || format!("\0{file}");
            let package = match (&scripts, &ns) {
                (Some(_), None) => alone(),
                _ => package.to_owned(),
            };
            let ns = ns.unwrap_or_else(|| root.cloned().unwrap_or_else(alone));
            if let Some(known) = tree.get_mut(&ns) {
                known.files.push(file);
            } else {
                tree.entry(ns.clone()).or_default().files.push(file);
            }
            project.namespaces.push(ns);
            project.packages.push(package);
        }
    }

    /// A separate member scope keeps bare references valid across partial files.
    /// These slots are never added to the namespace's exports.
    fn parts(&mut self) {
        let Self { out, project, .. } = self;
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
                    is_type: false,
                    inherited: false,
                });
            }
            for &slot in parts {
                let node = out.binding(slot).node;
                let scopes = self.partial.entry(slot.frame).or_default();
                scopes.insert(node, merged.clone());
            }
        }
    }
}

pub(crate) fn denied(site: Site, b: &Binding) -> Diagnostic {
    let mut err = site.error("R002", format!("'{}' isn't public, so nobody outside of its file or its package can use it", b.name));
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

/// What [`Linked::resolved`] says about a file.
struct Resolved {
    imports: Vec<Import>,
    errors: Vec<Diagnostic>,
    walked: walk::Walked,
}

/// What the files of one package have in common.
#[derive(Default)]
struct Shared {
    /// By namespace and package.
    names: Mutex<BTreeMap<String, BTreeMap<String, Arc<Names>>>>,
    /// By package, the paths of all namespaces it sees, and of what is around them.
    prefixes: Mutex<BTreeMap<String, Arc<BTreeSet<String>>>>,
}

impl Shared {
    fn names(&self, p: &Project, package: &str, path: &str, ns: &Namespace) -> Arc<Names> {
        let mut known = self.names.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(names) = known.get(path).and_then(|by| by.get(package)) {
            return names.clone();
        }
        let sees = |slot: &Slot| match p.visibility[slot] {
            Visibility::Private => false,
            Visibility::Internal => p.packages[slot.frame] == package,
            Visibility::Public => true,
        };
        let (visible, hidden) = ns
            .names
            .iter()
            .map(|(name, &slot)| (name.clone(), slot))
            .partition(|(_, s)| sees(s));
        let names = Arc::new(Names { visible, hidden });
        let by = known.entry(path.to_owned()).or_default();
        by.insert(package.to_owned(), names.clone());
        names
    }

    fn prefixes<'t>(&self, package: &str, seen: impl Iterator<Item = &'t String>) -> Arc<BTreeSet<String>> {
        let mut known = self.prefixes.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(prefixes) = known.get(package) {
            return prefixes.clone();
        }
        let prefixes: Arc<BTreeSet<_>> = Arc::new(seen.flat_map(|path| ancestors(path)).map(str::to_owned).collect());
        known.insert(package.to_owned(), prefixes.clone());
        prefixes
    }
}

/// Another project than `package` that `path` belongs to. One that says no namespace of its own may take any that is free.
fn whose<'m>(
    manifests: &'m BTreeMap<String, Manifest>,
    packages: &'m [String],
    tree: &Tree,
    package: &str,
    path: &str,
) -> Option<&'m str> {
    let overlaps = |own: &str| ancestors(path).any(|one| one == own) || ancestors(own).any(|one| one == path);
    let mut others = manifests.values().filter(|m| m.name != package && !m.namespace.is_empty());
    let first = || Some(packages[*tree.get(path)?.files.first()?].as_str());
    others.find(|m| overlaps(&m.namespace)).map(|m| m.name.as_str()).or_else(first).filter(|&name| name != package)
}

/// A file and all that is around it.
#[derive(Clone, Copy)]
struct Place<'p, 'a> {
    out: &'p Resolution<'a>,
    p: &'p Project,
    tree: &'p Tree,
    shared: &'p Shared,
    file: usize,
}

fn link(place: Place<'_, '_>, local: &Scope, imports: &mut Vec<Import>, errors: &mut Vec<Diagnostic>) -> graph::LinkedScope {
    let Place { out, p, tree, shared, file } = place;
    let f = &out.files[file];
    let package = p.packages[file].as_str();
    let manifest = p.manifests.get(package);
    let visible = |ns: &&Namespace| {
        ns.files.first().is_some_and(|&i| {
            p.packages[i] == package
                || written::is_ours(&out.files[i])
                || manifest.is_some_and(|m| m.dependencies.contains_key(&p.packages[i]))
        })
    };
    let own = &tree[&p.namespaces[file]];
    let mut scope = FileScope {
        // Partial declarations use a single canonical identity in every part.
        own: local
            .iter()
            .map(|(name, &slot)| (name.clone(), own.names.get(name).copied().unwrap_or(slot)))
            .collect(),
        namespace: Some(shared.names(p, package, &p.namespaces[file], own)),
        ..FileScope::default()
    };
    let mut invalid = BTreeSet::new();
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
        let Some((path, ns)) = tree.get_key_value(&path).filter(|(_, ns)| visible(ns)) else {
            errors.push(names::unknown(
                site,
                &path,
                tree.iter()
                    .filter(|(_, s)| visible(s))
                    .map(|(s, _)| s.as_str()),
            ));
            continue;
        };
        if n.children.len() == 1 {
            scope.used.push(shared.names(p, package, path, ns));
            for &target in &ns.files {
                if target != file {
                    imports.push(Import {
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
                        scope.selected.entry(name.into()).or_default().insert(slot);
                        if slot.frame != file {
                            imports.push(Import {
                                site: at,
                                target: slot.frame,
                                selections: vec![(span, slot)],
                            });
                        }
                    }
                    other => {
                        invalid.insert(name.to_owned());
                        errors.push(if let Some(&s) = other {
                            denied(at, out.binding(s))
                        } else {
                            names::unknown(at, name, ns.names.keys().map(String::as_str))
                        });
                    }
                }
            }
        }
    }
    for ours in written::ALL.into_iter().filter(|_| !written::is_ours(f)) {
        let is_there = |ns: &&Namespace| ns.files.iter().any(|&i| written::is_ours(&out.files[i]));
        let Some(ns) = tree.get(ours.name()).filter(is_there) else { continue };
        // As if the file named them in a `using`, unless something else has the name here.
        for &(name, _) in ours.types {
            if scope.find(name).is_none()
                && let Some(&slot) = ns.names.get(name)
            {
                scope.selected.entry(name.into()).or_default().insert(slot);
            }
        }
    }
    let prefixes = shared.prefixes(package, tree.iter().filter(|(_, ns)| visible(ns)).map(|(path, _)| path));
    let mut pkg = Lookups::default();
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
    prefixes: &BTreeSet<String>,
    pkg: &mut Lookups,
) {
    let f = &out.files[file];
    // `layouts.main` is the function of the project's own layout, whose namespace begins with the one of the project.
    let layouts = ancestors(&p.namespaces[file]).map(|own| format!("{own}.{LAYOUTS}")).find(|path| prefixes.contains(path));
    let layouts = layouts.filter(|_| !prefixes.contains(LAYOUTS));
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
                match &layouts {
                    Some(layouts) if key == LAYOUTS => path.push_str(layouts),
                    _ if prefixes.contains(key) => path.push_str(key),
                    _ => break,
                }
            } else {
                let ns = tree.get(&path);
                path.push('.');
                path.push_str(key);
                if !prefixes.contains(path.as_str()) {
                    let at = Site { file, span: part };
                    let result = match ns.and_then(|s| s.names.get(key)) {
                        Some(&slot) if accessible(p, file, slot) => Ok(slot),
                        Some(&slot) => Err(denied(at, out.binding(slot))),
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
                            root: match &layouts {
                                Some(layouts) if path.strip_prefix(layouts.as_str()).is_some_and(|rest| rest.starts_with('.')) => LAYOUTS.into(),
                                _ => path.split('.').next().unwrap().into(),
                            },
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

/// The variable that has to have its value before this is read while the file starts.
fn initializes(out: &Resolution<'_>, r: &Reference) -> Option<Slot> {
    let Access::Global(slot) = r.access else {
        return None;
    };
    let file = r.site.file;
    let n = &out.files[slot.frame].ast.nodes[out.binding(slot).node];
    let late = file == slot.frame && r.site.span.start >= n.span.end;
    (r.frame == file && names::variable(n.kind) && !late).then_some(slot)
}

fn uninitialized(out: &Resolution<'_>, site: Site, slot: Slot) -> Diagnostic {
    let b = out.binding(slot);
    let mut e = site.error(
        "R004",
        names::too_early(&b.name),
    );
    e.related.push(b.site);
    e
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
        let file = r.site.file;
        let Some(slot) = initializes(out, r).filter(|slot| order[slot.frame] >= order[file]) else {
            continue;
        };
        let mut e = uninitialized(out, r.site, slot);
        if file != slot.frame {
            let place = e.related.pop();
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
            e.related.extend(place);
        }
        out.errors.push(e);
    }
}
