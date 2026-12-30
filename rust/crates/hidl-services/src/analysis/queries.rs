use super::semantic::{Checked, Index, Links, Members, Model};
use super::*;
use hidl_compiler::{
    Module,
    packages::{self, Package},
};
use hidl_syntax::{presets, files, ParseOptions, ParseResult, TokenKind as K};
use std::sync::Mutex;

#[salsa::db]
pub(super) trait Db: salsa::Database {
    fn record(&self, path: &str, stage: fn(&mut QueryCounts) -> &mut u64);
}
#[derive(Clone, Default)]
#[salsa::db]
pub(super) struct Database {
    storage: salsa::Storage<Self>,
    counts: Arc<Mutex<BTreeMap<String, QueryCounts>>>,
}
#[salsa::db]
impl salsa::Database for Database {}
#[salsa::db]
impl Db for Database {
    fn record(&self, path: &str, stage: fn(&mut QueryCounts) -> &mut u64) {
        *stage(self.counts.lock().unwrap().entry(path.into()).or_default()) += 1;
    }
}
impl Database {
    pub fn counts(&self, path: &str) -> QueryCounts {
        self.counts
            .lock()
            .unwrap()
            .get(path)
            .copied()
            .unwrap_or_default()
    }
}

#[salsa::input]
pub(super) struct Workspace {
    #[returns(ref)]
    pub files: BTreeMap<String, Source>,
    #[returns(ref)]
    pub roots: BTreeSet<String>,
    #[returns(ref)]
    pub assets: BTreeSet<String>,
    /// See [`super::Analysis::set_has_all_assets`].
    pub has_all_assets: bool,
    /// What was last read of each `project.hor` that can't be read at the moment, by its path.
    #[returns(ref)]
    pub kept: BTreeMap<String, String>,
    /// Somebody asks for all scripts, one after the other.
    pub all_at_once: bool,
}
#[salsa::input]
pub(super) struct Source {
    pub workspace: Workspace,
    #[returns(deref)]
    pub path: String,
    #[returns(deref)]
    pub text: String,
}
impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Source")
            .field(&salsa::plumbing::AsId::as_id(self))
            .finish()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Lines(Vec<usize>);
impl Lines {
    fn end(&self, text: &str, line: usize) -> usize {
        self.0.get(line + 1).map_or(text.len(), |&n| {
            if n >= 2 && &text.as_bytes()[n - 2..n] == b"\r\n" {
                n - 2
            } else {
                n - 1
            }
        })
    }
    pub fn offset(&self, text: &str, pos: Position) -> Result<usize> {
        let start = *self.0.get(pos.line).ok_or(Error::InvalidPosition)?;
        let end = self.end(text, pos.line);
        let mut remaining = pos.character;
        for (i, c) in text[start..end].char_indices() {
            if remaining == 0 {
                return Ok(start + i);
            }
            remaining = remaining
                .checked_sub(c.len_utf16())
                .ok_or(Error::InvalidPosition)?;
        }
        if remaining == 0 {
            Ok(end)
        } else {
            Err(Error::InvalidPosition)
        }
    }
    pub fn position(&self, text: &str, byte: usize) -> Result<Position> {
        if !text.is_char_boundary(byte) {
            return Err(Error::InvalidPosition);
        }
        let line = self.0.partition_point(|&n| n <= byte) - 1;
        if byte > self.end(text, line) {
            return Err(Error::InvalidPosition);
        }
        Ok(Position::new(
            line,
            text[self.0[line]..byte].encode_utf16().count(),
        ))
    }
}
#[salsa::tracked(returns(ref))]
pub(super) fn lines(db: &dyn Db, file: Source) -> Lines {
    let text = file.text(db);
    let mut starts = vec![0];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' || (b == b'\r' && text.as_bytes().get(i + 1) != Some(&b'\n')) {
            starts.push(i + 1);
        }
    }
    Lines(starts)
}
pub(super) fn location(db: &dyn Db, file: Source, span: Span) -> Location {
    let pos = |byte| {
        lines(db, file)
            .position(file.text(db), byte)
            .unwrap_or_else(|_| {
                lines(db, file)
                    .position(file.text(db), byte.saturating_sub(1))
                    .unwrap_or_default()
            })
    };
    Location {
        path: file.path(db).into(),
        range: Range {
            start: pos(span.start),
            end: pos(span.end),
        },
    }
}

#[salsa::tracked(returns(ref))]
pub(super) fn parse(db: &dyn Db, file: Source) -> ParseResult {
    db.record(file.path(db), |c| &mut c.parse);
    let mut parsed = hidl_syntax::parse(file.text(db), ParseOptions::default());
    if let Some(kind) = presets::Kind::of(file.path(db)) {
        parsed.errors = presets::unread(kind, file.text(db), parsed.errors);
    }
    parsed
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Items {
    imports: BTreeSet<String>,
    namespace: Option<String>,
    uses: BTreeSet<String>,
    roots: BTreeSet<String>,
    /// The parts of the library it may have to do with that are written in HIDL, by their places in [`written::ALL`].
    written: Vec<usize>,
}

/// The type aliases of the workspace by their names, each with how the type is written that it stands for.
#[salsa::tracked(returns(ref))]
pub(super) fn aliases(db: &dyn Db, workspace: Workspace) -> BTreeMap<String, String> {
    let own = |&file: &Source| hidl_compiler::aliases::of_file(&parse(db, file).ast);
    let all = workspace.files(db).values().flat_map(own);
    all.map(|(name, ty)| (name.to_owned(), ty.to_owned())).collect()
}

#[salsa::tracked(returns(ref))]
fn items(db: &dyn Db, file: Source) -> Items {
    db.record(file.path(db), |c| &mut c.items);
    let ast = &parse(db, file).ast;
    let mut out = Items {
        written: (0..written::ALL.len()).filter(|&at| (written::ALL[at].is_in)(file.text(db))).collect(),
        ..Items::default()
    };
    for &id in &ast.nodes[ast.root].children {
        let n = &ast.nodes[id];
        match n.kind {
            N::Import => {
                if let Some(path) = ast
                    .tokens_in(n.span)
                    .iter()
                    .find(|t| t.kind == K::String)
                    .and_then(|t| t.span.text(ast.source()))
                    .and_then(|quoted| hidl_compiler::import_path(file.path(db), quoted))
                {
                    out.imports.insert(path);
                }
            }
            N::Namespace | N::Using => {
                if let Some(&i) = n.children.first() {
                    let path = ast
                        .tokens_in(ast.nodes[i].span)
                        .iter()
                        .filter_map(|t| t.span.text(ast.source()))
                        .collect::<String>();
                    if n.kind == N::Namespace {
                        out.namespace = Some(path);
                    } else {
                        out.uses.insert(path);
                    }
                }
            }
            _ => {}
        }
    }
    for pair in ast.tokens.windows(2) {
        if pair[0].kind == K::Word && pair[1].span.text(ast.source()) == Some(".") {
            out.roots
                .insert(pair[0].span.text(ast.source()).unwrap().into());
        }
    }
    out
}

fn directory<'a>(dirs: &'a BTreeSet<String>, path: &str) -> Option<&'a str> {
    dirs.iter()
        .filter(|dir| {
            if dir.is_empty() {
                true
            } else {
                path.strip_prefix(dir.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            }
        })
        .max_by_key(|dir| dir.len())
        .map(String::as_str)
}

#[derive(Debug, PartialEq, Eq)]
struct Project {
    manifests: BTreeMap<String, Source>,
    identities: BTreeMap<String, (String, String)>,
    versions: BTreeMap<String, [u32; 3]>,
    /// The names of the packages each one says it uses.
    dependencies: BTreeMap<String, Vec<String>>,
    /// A number that all projects have in common that one of them uses, or that use the same one. Two that have nothing to
    /// do with each other are linked apart, as if only one of them was open.
    groups: BTreeMap<String, usize>,
    typing: BTreeMap<String, hidl_compiler::TypingMode>,
    lints: BTreeMap<String, packages::Lints>,
    errors: Vec<Diagnostic>,
    /// The mistakes of a `project.hor` that somebody writes in. The rest goes on with what was last read of it.
    unfinished: Vec<Diagnostic>,
}
/// The text a project goes by.
fn settled(db: &dyn Db, ws: Workspace, manifest: Source) -> &str {
    ws.kept(db).get(manifest.path(db)).map_or(manifest.text(db), String::as_str)
}
impl Project {
    /// Whether the project in `dir` is linked with this group. The library of Hex is with each one that has an extension, and
    /// what is written in HIDL of the other one with each one that has nothing of its own with that name.
    fn is_in(&self, dir: &str, group: usize) -> bool {
        let is_extension = |(dir, uses): (&String, &Vec<String>)| self.groups[dir] == group && uses.iter().any(|name| name == extension::LIBRARY.name);
        let is_own = |of: &'static str| {
            move |(dir, (name, space)): (&String, &(String, String))| !is_library_folder(dir) && self.groups[dir] == group && (name == of || space == of)
        };
        self.groups.get(dir) == Some(&group)
            || match dir {
                LIBRARY_FOLDER => self.dependencies.iter().any(is_extension),
                _ => {
                    let written = written::ALL.iter().find(|written| written.folder == dir);
                    written.is_some_and(|written| !self.identities.iter().any(is_own(written.name())))
                }
            }
    }
}
#[salsa::tracked(returns(ref))]
fn project(db: &dyn Db, workspace: Workspace) -> Project {
    let mut config = Project {
        manifests: BTreeMap::new(),
        identities: BTreeMap::new(),
        versions: BTreeMap::new(),
        dependencies: BTreeMap::new(),
        groups: BTreeMap::new(),
        typing: BTreeMap::new(),
        lints: BTreeMap::new(),
        errors: vec![],
        unfinished: vec![],
    };
    let files = workspace.files(db);
    let mut read = vec![];
    for dir in workspace.roots(db) {
        let path = if dir.is_empty() {
            "project.hor".to_owned()
        } else {
            format!("{dir}/project.hor")
        };
        if let Some(&file) = files.get(&path) {
            config.manifests.insert(dir.clone(), file);
            let module = Module {
                path: &path,
                source: file.text(db),
            };
            let mut manifest = packages::parse_manifest(module);
            if let Err(e) = &manifest {
                let mistakes = match e.code == packages::UNKNOWN_FIELD {
                    true => packages::unknown_fields(module).into_iter().map(|one| unknown_field(db, files, module.source, one)).collect(),
                    false => vec![manifest_error(db, files, e.clone())],
                };
                manifest = packages::parse_manifest(Module { path: &path, source: settled(db, workspace, file) });
                match &manifest {
                    Ok(_) => config.unfinished.extend(mistakes),
                    Err(_) => config.errors.extend(mistakes),
                }
            }
            if let Ok(m) = manifest {
                config.dependencies.insert(dir.clone(), m.dependencies.keys().cloned().collect());
                config.versions.insert(dir.clone(), m.version);
                config.identities.insert(dir.clone(), (m.called().to_owned(), m.namespace.clone()));
                read.push((dir, m));
            }
        } else {
            config.errors.push(Diagnostic {
                code: "R001",
                severity: Severity::Error,
                location: Location {
                    path,
                    range: Range::default(),
                },
                message: "Missing project.hor".into(),
                related: vec![],
                related_messages: vec![],
                suggestion: None,
                help: None,
                fixes: vec![],
                cost: None,
                hot: false,
            });
        }
    }
    // One that others use is checked as they are.
    config.groups = groups(&config);
    for (dir, m) in &read {
        config.lints.insert((*dir).clone(), m.lints.clone());
        config.typing.insert((*dir).clone(), packages::typing_in(m, read.iter().map(|(_, m)| m)));
    }
    config
}

fn groups(config: &Project) -> BTreeMap<String, usize> {
    let mut groups: BTreeMap<_, _> = config.manifests.keys().cloned().zip(0..).collect();
    for (dir, uses) in &config.dependencies {
        let is_used = |(dir, (name, _)): &(&String, &(String, String))| !is_library_folder(dir) && uses.contains(name);
        for (used, _) in config.identities.iter().filter(is_used) {
            let (one, other) = (groups[dir], groups[used]);
            groups.values_mut().filter(|group| **group == other).for_each(|group| *group = one);
        }
    }
    groups
}

/// The mistake with what puts it right, another name or none at all.
fn unknown_field(db: &dyn Db, files: &BTreeMap<String, Source>, source: &str, one: packages::UnknownField) -> Diagnostic {
    let file = files[&one.error.path];
    let mut found = manifest_error(db, files, one.error);
    if let Some(near) = one.near {
        found.fixes.push(DiagnosticFix {
            title: format!("Change to `{near}`"),
            edits: vec![(found.location.clone(), near.into())],
            applicability: Applicability::MachineApplicable,
        });
    }
    let path: Vec<_> = one.path.iter().map(String::as_str).collect();
    if let Ok(without) = hidl_syntax::data::without_project_entry(source, &path) {
        // Only what is in the middle of the two texts is another.
        let same = |a: &mut dyn Iterator<Item = (char, char)>| a.take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
        let start = same(&mut source.chars().zip(without.chars()));
        let end = same(&mut source[start..].chars().rev().zip(without[start..].chars().rev()));
        let span = Span { start, end: source.len() - end };
        found.fixes.push(DiagnosticFix {
            title: "Remove this field".into(),
            edits: vec![(location(db, file, span), without[start..without.len() - end].into())],
            applicability: Applicability::MaybeIncorrect,
        });
    }
    found
}

fn manifest_error(
    db: &dyn Db,
    files: &BTreeMap<String, Source>,
    e: packages::ManifestError,
) -> Diagnostic {
    Diagnostic {
        code: e.code,
        severity: Severity::Error,
        location: location(
            db,
            files[&e.path],
            Span {
                start: e.start,
                end: e.end,
            },
        ),
        message: e.message,
        related: vec![],
        related_messages: vec![],
        suggestion: None,
        help: None,
        fixes: vec![],
        cost: None,
        hot: false,
    }
}

/// Whether this is a scene or a prefab.
pub(super) fn is_document(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".scene.hor") || lower.ends_with(".prefab.hor")
}

/// Whether it is the file that makes a folder a project.
pub(super) fn is_manifest(path: &str) -> bool {
    path.rsplit('/').next() == Some("project.hor")
}

/// Whether it is a layout, what a game shows over its scene.
pub(super) fn is_layout(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".layout.hor")
}

/// The namespace of the project in this folder. Nothing if its `project.hor` can't be read.
pub(super) fn namespace<'a>(db: &'a dyn Db, workspace: Workspace, folder: &str) -> Option<&'a str> {
    project(db, workspace).identities.get(folder).map(|(_, namespace)| namespace.as_str())
}

/// The layout that a script was made of.
#[salsa::tracked(returns(ref))]
pub(super) fn home(db: &dyn Db, made: Source) -> Option<hidl_compiler::layouts::Home> {
    hidl_compiler::layouts::home(made.text(db))
}

/// The place that somebody sees. One in the script of a layout is one of the layout.
pub(super) fn shown(db: &dyn Db, workspace: Workspace, place: Location) -> Location {
    let found = || {
        let layout = format!("{}{LAYOUT}", place.path.strip_suffix(OF_LAYOUT)?);
        let files = workspace.files(db);
        let (&made, &layout) = (files.get(&place.path)?, files.get(&layout)?);
        let offset = |position| lines(db, made).offset(made.text(db), position).ok();
        let span = Span { start: offset(place.range.start)?, end: offset(place.range.end)? };
        Some(location(db, layout, home(db, made).as_ref()?.span(span)))
    };
    found().unwrap_or(place)
}

/// What the script of a layout says about it, which is all that has to do with types and names. While something can't be read,
/// only that counts.
fn of_layout(db: &dyn Db, layout: Source, known: &[Diagnostic]) -> Vec<Diagnostic> {
    let ws = *layout.workspace(db);
    let made = script_of_layout(layout.path(db)).and_then(|path| ws.files(db).get(&path).copied());
    let Some(made) = made else { return vec![] };
    let own = model(db, made).diagnostics.iter().filter(|found| found.severity == Severity::Error);
    let is_unread = own.clone().any(|found| found.code == "T011");
    let own = own.filter(|found| !is_unread || found.code == "T011").map(|found| {
        let place = |place: &Location| shown(db, ws, place.clone());
        Diagnostic {
            location: place(&found.location),
            related: found.related.iter().map(place).collect(),
            related_messages: found.related_messages.iter().map(|(at, message)| (place(at), message.clone())).collect(),
            fixes: vec![],
            ..found.clone()
        }
    });
    own.filter(|found| known.iter().all(|known| known.location.range != found.location.range)).collect()
}

/// The folder of the `project.hor` a file belongs to.
pub(super) fn package_root<'a>(db: &'a dyn Db, workspace: Workspace, path: &str) -> &'a str {
    directory(workspace.roots(db), path).unwrap_or("")
}

/// The packages somebody can use, each with its folder, its name and its version.
pub(super) fn packages(db: &dyn Db, ws: Workspace) -> impl Iterator<Item = (&str, &str, String)> {
    let config = project(db, ws);
    let packages = config.identities.iter().filter(|(folder, _)| !is_library_folder(folder));
    packages.map(|(folder, (name, _))| {
        let [major, minor, patch] = config.versions[folder];
        (folder.as_str(), name.as_str(), format!("{major}.{minor}.{patch}"))
    })
}

/// The scripts of the packages of a group by the namespace they are in.
#[derive(Debug, Default, PartialEq, Eq)]
struct Spaces {
    files: BTreeMap<String, Vec<Source>>,
    /// The namespace of each script, by its path.
    of: BTreeMap<String, String>,
}

#[salsa::tracked(returns(ref))]
fn spaces(db: &dyn Db, ws: Workspace, group: usize) -> Spaces {
    let config = project(db, ws);
    let mut out = Spaces::default();
    for (path, &file) in ws.files(db) {
        let Some(dir) = directory(ws.roots(db), path) else {
            continue;
        };
        if !config.is_in(dir, group) {
            continue;
        }
        let Some((_, root)) = config.identities.get(dir) else {
            continue;
        };
        if config.manifests.get(dir) == Some(&file) || files::is_document(path) {
            continue;
        }
        // Without a namespace a script is on its own.
        let Some(space) = items(db, file).namespace.as_ref().or(Some(root).filter(|root| !root.is_empty())) else {
            continue;
        };
        out.files.entry(space.clone()).or_default().push(file);
        out.of.insert(path.clone(), space.clone());
    }
    out
}

/// What a script can name by its namespace.
pub(super) struct Space<'a> {
    /// The scripts that are in it.
    pub files: &'a [Source],
    /// The namespaces that begin with it, by the word that comes next.
    pub below: BTreeSet<&'a str>,
    /// Whether it is one of the script's own package, which sees more of it.
    pub is_own: bool,
}

/// The namespace `path` as `file` sees it, where an empty path is what all of them begin with. A script sees those of its own
/// package and of the packages that `dependencies` names.
pub(super) fn space<'a>(db: &'a dyn Db, file: Source, path: &str) -> Option<Space<'a>> {
    let ws = *file.workspace(db);
    let own = directory(ws.roots(db), file.path(db))?;
    let config = project(db, ws);
    let is_known = |dir: &str| {
        let uses = config.dependencies.get(own);
        dir == own || (dir != LIBRARY_FOLDER && is_library_folder(dir)) || config.identities.get(dir).is_some_and(|(name, _)| uses.is_some_and(|uses| uses.contains(name)))
    };
    let mut found = Space { files: &[], below: BTreeSet::new(), is_own: false };
    for (space, files) in &spaces(db, ws, *config.groups.get(own)?).files {
        let rest = match path {
            "" => Some(space.as_str()),
            _ => space.strip_prefix(path),
        };
        // `Shop` isn't what `Shopping` begins with.
        let Some(rest) = rest.filter(|rest| path.is_empty() || rest.is_empty() || rest.starts_with('.')) else {
            continue;
        };
        let Some(dir) = files.first().and_then(|first| directory(ws.roots(db), first.path(db))) else {
            continue;
        };
        if !is_known(dir) {
            continue;
        }
        found.is_own |= dir == own;
        match rest.trim_start_matches('.').split('.').next().filter(|next| !next.is_empty()) {
            Some(next) => drop(found.below.insert(next)),
            None => found.files = files,
        }
    }
    (!found.files.is_empty() || !found.below.is_empty()).then_some(found)
}

#[salsa::tracked(returns(ref))]
fn inputs(db: &dyn Db, file: Source) -> Vec<Source> {
    let ws = file.workspace(db);
    let files = ws.files(db);
    let dirs = ws.roots(db);
    let mut seen = BTreeSet::new();
    let mut stack = vec![file];
    let mut known = None;
    if let Some(dir) = directory(dirs, file.path(db)) {
        let p = project(db, *ws);
        if !p.errors.is_empty()
            || p.manifests.values().any(|f| *f == file)
            || files::is_document(file.path(db))
        {
            return vec![];
        }
        known = p.groups.get(dir).map(|&group| spaces(db, *ws, group));
    }
    let mut expanded = BTreeSet::new();
    while let Some(dep) = stack.pop() {
        let path = dep.path(db);
        if !seen.insert(path) {
            continue;
        }
        let header = items(db, dep);
        stack.extend(header.written.iter().filter_map(|&at| files.get(&written::ALL[at].place())));
        if let Some((ns, known)) = known.and_then(|known| Some((known.of.get(path)?, known))) {
            // `layouts.main` in `Notes` is `Notes.layouts.main`, and in `Notes.pages` as well.
            let is_below = |name: &str| {
                let around = ns.match_indices('.').map(|(end, _)| &ns[..end]).chain([ns.as_str()]);
                let mut rest = around.filter_map(|around| name.strip_prefix(around)?.strip_prefix('.'));
                rest.any(|rest| header.roots.contains(rest.split('.').next().unwrap()))
            };
            for (name, group) in &known.files {
                if (name == ns
                    || is_below(name)
                    || header.uses.contains(name)
                    || header.roots.contains(name.split('.').next().unwrap()))
                    && expanded.insert(name)
                {
                    stack.extend(group);
                }
            }
        } else {
            stack.extend(
                header
                    .imports
                    .iter()
                    .filter(|path| directory(dirs, path).is_none())
                    .filter_map(|path| files.get(path)),
            );
        }
    }
    seen.into_iter().map(|path| files[path]).collect()
}

#[salsa::tracked(returns(ref))]
pub(super) fn resolve(db: &dyn Db, file: Source) -> Model {
    db.record(file.path(db), |c| &mut c.resolve);
    if files::is_document(file.path(db)) {
        // Declarative UI layouts (`.layout.hor`), scenes, prefabs,
        // and `.hex/settings.hor` are not compiled as standalone HIDL code modules. Keep
        // resolved symbols for semantic highlighting/hover, but report only syntax errors so
        // editors never emit false `R001 Unknown name 'top_left'` squiggles.
        let parsed = parse(db, file);
        let diags = parsed
            .errors
            .iter()
            .map(|e| Diagnostic {
                code: e.code,
                severity: Severity::Error,
                location: location(db, file, e.span),
                message: e.message.clone(),
                related: vec![],
                related_messages: vec![],
                suggestion: None,
                help: None,
                fixes: (e.fix().into_iter())
                    .map(|(title, text)| DiagnosticFix {
                        title,
                        edits: vec![(location(db, file, e.span), text.into())],
                        applicability: Applicability::MachineApplicable,
                    })
                    .collect(),
                cost: None,
                hot: false,
            })
            .collect();
        let mut map = BTreeMap::new();
        map.insert(file.path(db).to_owned(), file);
        let modules = [Module {
            path: file.path(db),
            source: file.text(db),
        }];
        let res = hidl_compiler::resolve_cached(&modules, |p| map.get(p).map(|&f| parse(db, f)));
        let mut model = semantic::extract(db, file, &res, &map, hidl_compiler::TypingMode::Loose, &Checked::of(&res));
        model.diagnostics = diags;
        return model;
    }
    let ws = file.workspace(db);
    let dirs = ws.roots(db);
    let selected = inputs(db, file);
    let mut map = BTreeMap::new();
    if directory(dirs, file.path(db)).is_none() {
        let modules = selected
            .iter()
            .map(|&f| {
                map.insert(f.path(db).to_owned(), f);
                Module {
                    path: f.path(db),
                    source: f.text(db),
                }
            })
            .collect::<Vec<_>>();
        let res = hidl_compiler::resolve_cached(&modules, |p| map.get(p).map(|&f| parse(db, f)));
        return semantic::extract(db, file, &res, &map, hidl_compiler::TypingMode::default(), &Checked::of(&res));
    }
    let config = project(db, *ws);
    if !config.errors.is_empty() {
        return Model::errors(config.errors.clone());
    }
    let file_dir = directory(dirs, file.path(db)).unwrap();
    let typing_mode = config
        .typing
        .get(file_dir)
        .copied()
        .unwrap_or_default();
    let Some(&group) = config.groups.get(file_dir) else {
        return Model::default();
    };
    with_packages(db, *ws, group, selected, |packages, paths, effects| {
        let parsed = |p: &str| paths.get(p).map(|&f| parse(db, f));
        // Only this script is looked into, of the others what they declare.
        let mut linked = match packages::Linked::for_editor(packages, parsed, effects) {
            Err(errors) => {
                let files = ws.files(db);
                let error = |e| manifest_error(db, files, e);
                return Model::errors(errors.into_iter().map(error).collect());
            }
            Ok(linked) => linked,
        };
        let own = paths.iter().find(|&(_, &f)| f == file);
        let own = own.and_then(|(path, _)| linked.position(path));
        own.map_or_else(Model::default, |own| {
            let res = linked.file(own);
            semantic::extract(db, file, res, paths, typing_mode, &Checked::of(res))
        })
    })
}

/// What [`resolve`] says about each script of the packages, by its path. They are linked once for all of them, where
/// asking for each of them links it anew with all it can use.
#[salsa::tracked(returns(ref))]
fn resolve_all(db: &dyn Db, ws: Workspace) -> BTreeMap<String, Model> {
    let config = project(db, ws);
    if !config.errors.is_empty() {
        return BTreeMap::new();
    }
    let files = ws.files(db).values().copied();
    let scripts: Vec<Source> = files.filter(|&f| is_script_of_package(db, ws, f)).collect();
    let groups: BTreeSet<_> = config.groups.values().copied().collect();
    let of = |group| with_packages(db, ws, group, &scripts, |packages, paths, effects| {
        let parsed = |p: &str| paths.get(p).map(|&f| parse(db, f));
        let Ok(mut linked) = packages::Linked::for_editor(packages, parsed, effects) else {
            return BTreeMap::new();
        };
        let mut models = BTreeMap::new();
        // With a worker in the game every script gets the whole of it, which is looked through once then.
        let mut whole = None;
        for (path, &file) in paths {
            let Some(own) = linked.position(path) else { continue };
            let dir = package_root(db, ws, file.path(db));
            // The library of Hex goes with every extension and is looked into on its own.
            if config.groups.get(dir) != Some(&group) {
                continue;
            }
            let typing = config.typing.get(dir).copied().unwrap_or_default();
            let res = linked.file(own);
            let only_this;
            let checked = if res.is_whole() {
                &*whole.get_or_insert_with(|| Checked::of(res))
            } else {
                only_this = Checked::of(res);
                &only_this
            };
            models.insert(file.path(db).to_owned(), semantic::extract(db, file, res, paths, typing, checked));
        }
        models
    });
    groups.into_iter().flat_map(of).collect()
}

/// [`resolve`], from [`resolve_all`] while somebody asks for all scripts.
pub(super) fn model(db: &dyn Db, file: Source) -> &Model {
    let ws = *file.workspace(db);
    if *ws.all_at_once(db)
        && is_script_of_package(db, ws, file)
        && let Some(model) = resolve_all(db, ws).get(file.path(db))
    {
        return model;
    }
    resolve(db, file)
}

/// The packages of a group with those of these scripts that are in it, the file each path in them belongs to, and what
/// the host of the game adds.
fn with_packages<R>(
    db: &dyn Db,
    ws: Workspace,
    group: usize,
    scripts: &[Source],
    then: impl FnOnce(
        &[Package<'_, '_>],
        &BTreeMap<String, Source>,
        &[&'static str],
    ) -> R,
) -> R {
    let dirs = ws.roots(db);
    let config = project(db, ws);
    let mut map = BTreeMap::new();
    let mut packages = BTreeMap::new();
    for &f in scripts {
        let dir = directory(dirs, f.path(db)).unwrap();
        if !config.is_in(dir, group) {
            continue;
        }
        let path = if dir.is_empty() {
            f.path(db)
        } else {
            &f.path(db)[dir.len() + 1..]
        };
        map.insert(format!("{}/{path}", config.identities[dir].0), f);
        packages.entry(dir).or_insert_with(Vec::new).push(Module {
            path,
            source: f.text(db),
        });
    }
    let entries = config
        .manifests
        .iter()
        .filter(|(dir, _)| config.is_in(dir, group))
        .map(|(dir, &manifest)| Package {
            manifest: Module {
                path: manifest.path(db),
                source: settled(db, ws, manifest),
            },
            modules: packages.get(dir.as_str()).map_or(&[][..], Vec::as_slice),
        })
        .collect::<Vec<_>>();
    let names = hidl_compiler::gameplay::schema::host_names(world::is_3d(db, ws));
    then(&entries, &map, names)
}

/// A package with its `project.hor` and its scripts by their paths in it.
pub(super) struct PackageScripts<'a> {
    pub name: &'a str,
    /// Nothing for a library, which goes with every project that needs it.
    pub group: Option<usize>,
    pub manifest: Source,
    pub scripts: Vec<(String, Source)>,
}

/// Hands over the packages and what the host of the game adds. Nothing without packages, or if a `project.hor` has a
/// mistake.
pub(super) fn scripts<R>(
    db: &dyn Db,
    ws: Workspace,
    then: impl FnOnce(&[PackageScripts<'_>], &'static [&'static str]) -> R,
) -> Option<R> {
    let config = project(db, ws);
    if config.manifests.is_empty() || !config.errors.is_empty() || !config.unfinished.is_empty() {
        return None;
    }
    let mut packages: BTreeMap<&str, Vec<(String, Source)>> = BTreeMap::new();
    for &file in ws.files(db).values().filter(|&&file| is_script_of_package(db, ws, file)) {
        let path = file.path(db);
        let dir = package_root(db, ws, path);
        let own = path[dir.len()..].trim_start_matches('/');
        packages.entry(dir).or_default().push((own.to_owned(), file));
    }
    let of = |(dir, &manifest): (&String, &Source)| {
        let scripts = packages.remove(dir.as_str()).unwrap_or_default();
        PackageScripts { name: &config.identities[dir].0, group: (!is_library_folder(dir)).then(|| config.groups[dir]), manifest, scripts }
    };
    let packages: Vec<_> = config.manifests.iter().map(of).collect();
    let names = hidl_compiler::gameplay::schema::host_names(world::is_3d(db, ws));
    Some(then(&packages, names))
}

/// Whether a file is a script of a package, which can use the others without an import.
fn is_script_of_package(db: &dyn Db, ws: Workspace, file: Source) -> bool {
    let path = file.path(db);
    directory(ws.roots(db), path).is_some()
        && !files::is_document(path)
        && !project(db, ws).manifests.values().any(|&m| m == file)
}

#[salsa::tracked(returns(ref))]
fn links_of_packages(db: &dyn Db, ws: Workspace) -> BTreeMap<String, Links> {
    if !project(db, ws).errors.is_empty() {
        return BTreeMap::new();
    }
    let files = ws.files(db).values().copied();
    let scripts: Vec<Source> = files.filter(|&f| is_script_of_package(db, ws, f)).collect();
    let groups: BTreeSet<_> = project(db, ws).groups.values().copied().collect();
    let of = |group| {
        with_packages(db, ws, group, &scripts, |packages, paths, effects| {
            let parsed = |p: &str| paths.get(p).map(|&f| parse(db, f));
            packages::resolve_packages_cached_with_effects(packages, parsed, effects)
                .map_or_else(|_| BTreeMap::new(), |res| semantic::links(db, &res, paths))
        })
    };
    groups.into_iter().flat_map(of).collect()
}

/// What [`types`] links the words of a file to, for looking through many files. The first one of a
/// project is as slow as [`types`], and all others are there with it.
#[salsa::tracked(returns(ref))]
pub(super) fn links(db: &dyn Db, file: Source) -> Links {
    let ws = *file.workspace(db);
    if is_script_of_package(db, ws, file) {
        let links = links_of_packages(db, ws).get(file.path(db));
        return links.cloned().unwrap_or_default();
    }
    Links::of(types(db, file))
}

#[salsa::tracked(returns(ref))]
pub(super) fn shapes(db: &dyn Db, file: Source) -> Members {
    db.record(file.path(db), |c| &mut c.shapes);
    semantic::shapes(db, file, model(db, file))
}
#[salsa::tracked(returns(ref))]
pub(super) fn types(db: &dyn Db, file: Source) -> Index {
    db.record(file.path(db), |c| &mut c.types);
    semantic::infer(db, file, model(db, file), shapes(db, file))
}
#[salsa::tracked(returns(ref))]
pub(super) fn diagnostics(db: &dyn Db, file: Source) -> Vec<Diagnostic> {
    db.record(file.path(db), |c| &mut c.diagnostics);
    let mut result = model(db, file).diagnostics.clone();
    let config = project(db, *file.workspace(db));
    let of = directory(file.workspace(db).roots(db), file.path(db));
    if !files::is_document(file.path(db)) && of.is_some() {
        result.extend(config.unfinished.iter().cloned());
    }
    let lints = of.and_then(|dir| config.lints.get(dir));
    let loud = |finding: &hidl_compiler::gameplay::Finding| {
        packages::lints::severity(finding.code, finding.severity(), file.text(db), finding.span.start, lints)
    };
    // A value of the wrong type, or one that may be `null`, is told once, where the language itself has seen it as well.
    let wrong = result.iter().filter(|known| matches!(known.code, "T010" | "T016"));
    let wrong: Vec<_> = wrong.map(|known| (known.code, known.location.range)).collect();
    let is_said = |finding: &hidl_compiler::gameplay::Finding| {
        let here = location(db, file, finding.span).range;
        let holds = |(code, known): &(&str, Range)| {
            *code == finding.code && known.start.line == here.start.line && known.start <= here.start && here.end <= known.end
        };
        wrong.iter().any(holds)
    };
    let findings = world::findings(db, file).iter().filter(|finding| !is_said(finding));
    result.extend(findings.filter_map(|finding| {
        Some(Diagnostic {
            code: finding.code,
            severity: loud(finding)?,
            location: location(db, file, finding.span),
            message: finding.message.clone(),
            related: vec![],
            related_messages: vec![],
            suggestion: finding.suggestion.clone(),
            help: None,
            fixes: vec![],
            cost: None,
            hot: false,
        })
    }));
    result.extend(world::diagnostics(db, file));
    let lacks_scene = |known: &&mut Diagnostic| known.suggestion.as_deref() == Some(hidl_compiler::tests::A_SCENE);
    for lacking in result.iter_mut().filter(lacks_scene) {
        world::name_a_scene(db, file, lacking);
    }
    if files::is_document(file.path(db)) {
        world::regrouped::offer(db, file, &mut result);
    }
    if is_layout(file.path(db)) {
        let of_script = of_layout(db, file, &result);
        result.extend(of_script);
    }
    result
}

#[salsa::tracked(returns(ref))]
fn counts(db: &dyn Db, file: Source) -> BTreeMap<String, u32> {
    db.record(file.path(db), |c| &mut c.usage);
    let mut counts = BTreeMap::new();
    for t in &parse(db, file).ast.tokens {
        if t.kind == K::Word {
            *counts
                .entry(t.span.text(file.text(db)).unwrap().into())
                .or_default() += 1;
        }
    }
    counts
}
#[salsa::tracked(returns(ref))]
pub(super) fn usage(db: &dyn Db, ws: Workspace) -> BTreeMap<String, u32> {
    let mut result = BTreeMap::new();
    for &file in ws.files(db).values() {
        for (name, n) in counts(db, file) {
            *result.entry(name.clone()).or_default() += n;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare(analysis: &Analysis) -> usize {
        let db = &analysis.db;
        let mut most = 0;
        for (path, &file) in analysis.workspace.files(db) {
            let alone = Links::of(types(db, file));
            assert_eq!(links(db, file), &alone, "{path}");
            most = most.max(alone.len());
        }
        most
    }

    #[test]
    fn one_look_at_a_project_links_the_words_as_a_look_at_each_script_does() {
        let mut analysis = Analysis::new();
        let files = [
            (
                "game/project.hor",
                "project { name: \"Game\", namespace: Game, version: 0.1.0, dependencies: { \
                 library: 1.0.0 } }",
            ),
            (
                "library/project.hor",
                "project { name: \"library\", namespace: Library, version: 1.0.0 }",
            ),
            (
                "library/shared.hor",
                "namespace Library;\npublic class Shared {\npublic:\n    var open: int = 1;\n\
                 internal:\n    var ours: int = 2;\n}\nclass Inner { public: var deep: int = 1; }\n",
            ),
            (
                "library/user.hor",
                "namespace Library;\nfunc use_it(s: Shared, i: Inner): int { return s.open + \
                 s.ours + i.deep; }\n",
            ),
            (
                "game/hero.hor",
                "namespace Game;\nusing Library;\nclass Hero {\npublic:\n    var next: Hero? = \
                 null;\n    var health: int = 3;\n    var held: Shared = Shared();\n    \
                 func hurt(by: int): int { return this.health - by; }\n}\n",
            ),
            (
                "game/play.hor",
                "namespace Game;\nusing Library.{Shared};\nfunc play(h: Hero): int {\n    \
                 let mine = Hero();\n    let point = { x: 1, y: 2 };\n    let other = \
                 Library.Shared();\n    let f = (n) => n + point.x;\n    return \
                 h.next.next.health + mine.hurt(2) + point.y + h.held.open + other.ours + f(3);\n}\n",
            ),
            (
                "game/broken.hor",
                "namespace Game;\nfunc broken(h: Hero) { h.health. ; let a = ",
            ),
            ("game/start.scene.hor", "scene Start { entity Hero { } }"),
            (
                "alone.hor",
                "import { b } from \"beside.hor\";\nlet a = b;\n",
            ),
            ("beside.hor", "export let b = 2;\n"),
        ];
        for (path, text) in files {
            analysis.set_file(path, text).unwrap();
        }
        analysis.set_package_roots(&["game", "library"]).unwrap();
        // Everything is found but what the other package keeps to itself.
        let found = analysis.diagnostics("game/play.hor").unwrap();
        assert!(
            found.len() == 1 && found[0].message.contains("'ours'"),
            "{found:?}"
        );
        assert!(compare(&analysis) > 20);
    }

    #[test]
    fn one_look_at_a_game_links_the_words_as_a_look_at_each_script_does() {
        let games = concat!(env!("CARGO_MANIFEST_DIR"), "/../hidl-cli/tests/fixtures/games");
        for sample in std::fs::read_dir(games).unwrap().flatten() {
            let mut analysis = Analysis::new();
            let mut paths = crate::lsp::uri::WorkspacePaths::default();
            paths.add_root_path(sample.path());
            paths.index_workspace(&mut analysis);
            assert!(compare(&analysis) > 20, "{:?}", sample.path());
        }
    }
}
