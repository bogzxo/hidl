//! Engine-independent editor queries. Paths are canonical UTF-8 virtual paths.
use hidl_compiler::{Module, packages::{extension, written}};
use hidl_syntax::{NodeKind as N, Span, formatter};
use salsa::Setter;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
mod catalogue;
mod completion;
pub mod design;
pub mod designer;
mod family;
pub mod features;
pub mod knowledge;
mod mistakes;
pub mod preview;
mod queries;
mod receiver;
mod std_library;
mod semantic;
mod throws;
pub mod world;
pub use completion::{Candidate, Completion, CompletionKind, Context, Detail, Provider, Request};
pub use design::{
    DesignNode, DesignProperty, DesignTree, DesignValue, PropertyKind, design_tree_of,
};
pub use designer::{
    DesignerError, DesignerErrorKind, DesignerOp, DesignerResult, apply_designer_ops,
};
pub use features::{
    CallHierarchyCall, CallHierarchyItem, CodeAction, CodeLens, ColorInfo, DocumentLink,
    DocumentSymbol, FoldingKind, FoldingRange, HeatmapEntry, InlayHint, InlayHintKind, InlineValue,
    LayoutNode, ParameterInfo, RgbaColor, SEMANTIC_TOKEN_MODIFIERS, SEMANTIC_TOKEN_TYPES,
    SelectionRange, SemanticToken, SignatureHelp, SignatureInfo, SymbolKind, TextEdit,
    WorkspaceEdit, WorkspaceSymbol, color_presentations,
};
pub use knowledge::{
    AssetEntry, BlameInfo, ComponentKindMeta, HostBindingKind, HostBindingMeta, HostContractMeta,
    Knowledge, LiveTelemetry, LiveValue, LocaleEntry, MoveInfo, ThemeColor,
};
pub(crate) use mistakes::{Mistakes, Scripts};
pub use preview::{Preview, PreviewNode, PreviewOptions, PreviewProperty};
use queries::{Database, Source, Workspace};

/// Zero-based line and UTF-16 code unit offset, matching LSP.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub character: usize,
}
impl Position {
    pub const fn new(line: usize, character: usize) -> Self {
        Self { line, character }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub path: String,
    pub range: Range,
}
pub use hidl_compiler::{Applicability, Severity};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticFix {
    pub title: String,
    pub edits: Vec<(Location, String)>,
    pub applicability: Applicability,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub location: Location,
    pub message: String,
    pub related: Vec<Location>,
    pub related_messages: Vec<(Location, String)>,
    pub suggestion: Option<String>,
    pub help: Option<String>,
    pub fixes: Vec<DiagnosticFix>,
    pub cost: Option<String>,
    pub hot: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hover {
    pub name: String,
    pub declaration: String,
    pub documentation: Option<String>,
    pub definition: Location,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidPath,
    MissingFile,
    InvalidPosition,
    InvalidRange,
    Stale,
    VersionOverflow,
    /// Another thing at the same place already has the new name.
    NameTaken,
}
pub type Result<T> = std::result::Result<T, Error>;
pub struct Edit<'a> {
    pub version: u64,
    pub range: Range,
    pub replacement: &'a str,
}

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub struct QueryCounts {
    pub parse: u64,
    pub items: u64,
    pub resolve: u64,
    pub shapes: u64,
    pub types: u64,
    pub diagnostics: u64,
    pub usage: u64,
}

#[derive(Default)]
struct Ranking {
    recent: BTreeMap<String, u64>,
    evidence: BTreeMap<String, u32>,
    sequence: u64,
}

pub struct Analysis {
    db: Database,
    workspace: Workspace,
    rev: u64,
    versions: BTreeMap<String, u64>,
    session: Arc<()>,
    providers: Vec<Box<dyn Provider>>,
    ranking: Ranking,
    knowledge: Knowledge,
    /// What compiling the scripts said last.
    mistakes: Mistakes,
    /// Those that could be found while some names aren't known.
    first_mistakes: Mistakes,
    /// Which scripts weren't checked, as another one can't be read.
    held_up: Mistakes,
}

impl Default for Analysis {
    fn default() -> Self {
        let db = Database::default();
        let workspace = Workspace::new(&db, BTreeMap::new(), BTreeSet::new(), BTreeSet::new(), false, BTreeMap::new(), false);
        Self {
            db,
            workspace,
            rev: 0,
            versions: BTreeMap::new(),
            session: Arc::new(()),
            providers: completion::defaults(),
            ranking: Ranking::default(),
            knowledge: Knowledge::default(),
            mistakes: Mistakes::default(),
            first_mistakes: Mistakes::default(),
            held_up: Mistakes::default(),
        }
    }
}

fn valid(path: &str) -> bool {
    !path.contains(['\\', ':', '\0']) && path.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

/// Where the functions of Hex are for the editor. No folder of a project is called that.
const LIBRARY_FOLDER: &str = "<hex>";

/// Whether nobody has written what is in this folder.
fn is_library_folder(folder: &str) -> bool {
    folder == LIBRARY_FOLDER || written::ALL.iter().any(|written| written.folder == folder)
}

/// Whether a file is one that no one has written, a library, the settings of an extension or the script of a layout.
fn is_of_library(path: &str) -> bool {
    path.split_once('/').is_some_and(|(folder, _)| is_library_folder(folder))
        || path.ends_with(extension::SETTINGS_FILE)
        || path.ends_with(OF_LAYOUT)
}

/// What the name of the script ends in that a layout for a class stands for.
const OF_LAYOUT: &str = ".<layout>.hor";
const LAYOUT: &str = ".layout.hor";

/// Where the script of a layout is.
fn script_of_layout(path: &str) -> Option<String> {
    let name = path.get(..path.len().checked_sub(LAYOUT.len())?)?;
    queries::is_layout(path).then(|| format!("{name}{OF_LAYOUT}"))
}

fn valid_root(path: &str) -> bool {
    path.is_empty() || valid(path)
}

pub struct Document<'a> {
    analysis: &'a mut Analysis,
    path: String,
}
impl Document<'_> {
    pub fn version(&self) -> u64 {
        self.analysis.versions[&self.path]
    }
    pub fn text(&self) -> &str {
        self.analysis.text(&self.path).unwrap()
    }
    /// Reject mismatched versions, split surrogate pairs and reversed ranges atomically.
    pub fn update(&mut self, edit: Edit<'_>) -> Result<u64> {
        if self.version() != edit.version {
            return Err(Error::Stale);
        }
        let a = self.analysis.offset(&self.path, edit.range.start)?;
        let b = self.analysis.offset(&self.path, edit.range.end)?;
        if a > b {
            return Err(Error::InvalidRange);
        }
        let mut text = self.text().to_owned();
        text.replace_range(a..b, edit.replacement);
        self.analysis.set_file(&self.path, text)
    }
}
impl Analysis {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn knowledge(&self) -> &Knowledge {
        &self.knowledge
    }
    pub fn knowledge_mut(&mut self) -> &mut Knowledge {
        &mut self.knowledge
    }
    pub fn set_knowledge(&mut self, knowledge: Knowledge) {
        self.knowledge = knowledge;
    }
    pub fn file_paths(&self) -> Vec<String> {
        self.workspace.files(&self.db).keys().filter(|path| !is_of_library(path)).cloned().collect()
    }
    fn source(&self, path: &str) -> Result<Source> {
        self.workspace
            .files(&self.db)
            .get(path)
            .copied()
            .ok_or(Error::MissingFile)
    }
    pub fn text(&self, path: &str) -> Result<&str> {
        Ok(self.source(path)?.text(&self.db))
    }
    pub fn document(&mut self, path: &str) -> Result<Document<'_>> {
        self.source(path)?;
        Ok(Document {
            analysis: self,
            path: path.into(),
        })
    }
    fn bump(&mut self) -> Result<u64> {
        self.rev = self.rev.checked_add(1).ok_or(Error::VersionOverflow)?;
        Ok(self.rev)
    }
    pub fn set_file(&mut self, path: &str, source: impl Into<String>) -> Result<u64> {
        if !valid(path) || is_of_library(path) {
            return Err(Error::InvalidPath);
        }
        let source = source.into();
        let wanted = written::ALL.map(|written| (written.is_in)(&source));
        let version = self.put_file(path, source)?;
        if queries::is_manifest(path) {
            self.library()?;
        } else {
            self.written(wanted)?;
        }
        self.layouts()?;
        Ok(version)
    }
    fn put_file(&mut self, path: &str, text: String) -> Result<u64> {
        if let Ok(file) = self.source(path) {
            if file.text(&self.db) == text {
                return Ok(self.versions[path]);
            }
            self.bump()?;
            if queries::is_manifest(path) {
                self.keep(path, file, &text);
            }
            file.set_text(&mut self.db).to(text);
        } else {
            self.bump()?;
            let file = Source::new(&self.db, self.workspace, path.to_owned(), text);
            let mut files = self.workspace.files(&self.db).clone();
            files.insert(path.into(), file);
            self.workspace.set_files(&mut self.db).to(files);
        }
        self.versions.insert(path.to_owned(), self.rev);
        Ok(self.rev)
    }
    /// A `project.hor` that somebody writes in can't be read for a while. The scripts go on with what it said before.
    fn keep(&mut self, path: &str, file: Source, new: &str) {
        let is_read = |source: &str| hidl_compiler::packages::parse_manifest(hidl_compiler::Module { path, source }).is_ok();
        let kept = self.workspace.kept(&self.db);
        let had = kept.contains_key(path);
        let mut next = kept.clone();
        match is_read(new) {
            true if had => drop(next.remove(path)),
            false if !had && is_read(file.text(&self.db)) => drop(next.insert(path.to_owned(), file.text(&self.db).to_owned())),
            _ => return,
        }
        self.workspace.set_kept(&mut self.db).to(next);
    }
    /// [`Self::set_file`] for many. Returns the paths of those that can have such a path.
    pub fn add_files(&mut self, new: Vec<(String, String)>) -> Vec<String> {
        let mut files = self.workspace.files(&self.db).clone();
        let mut added = Vec::with_capacity(new.len());
        let scripts = || new.iter().filter(|(path, _)| !queries::is_manifest(path));
        let wanted = written::ALL.map(|written| scripts().any(|(_, text)| (written.is_in)(text)));
        for (path, text) in new {
            if files.contains_key(&path) {
                if self.set_file(&path, text).is_ok() {
                    added.push(path);
                }
            } else if valid(&path) && self.bump().is_ok() {
                let file = Source::new(&self.db, self.workspace, path.clone(), text);
                files.insert(path.clone(), file);
                self.versions.insert(path.clone(), self.rev);
                added.push(path);
            }
        }
        if files.len() != self.workspace.files(&self.db).len() {
            self.workspace.set_files(&mut self.db).to(files);
        }
        if added.iter().any(|path| queries::is_manifest(path)) {
            let _ = self.library();
        }
        let _ = self.written(wanted);
        let _ = self.layouts();
        added
    }
    /// Each layout for a class is a script too. So its function has a name and a type like any other, and what the layout says is
    /// checked while somebody writes it. Nobody sees where the script is, all that is said of it is said of the layout.
    fn layouts(&mut self) -> Result<()> {
        let files = self.workspace.files(&self.db);
        let mut old: Vec<_> = files.keys().filter(|path| path.ends_with(OF_LAYOUT)).cloned().collect();
        let mut layouts: BTreeMap<&str, Vec<Module>> = BTreeMap::new();
        for (path, file) in files.iter().filter(|(path, _)| queries::is_layout(path)) {
            let source = file.text(&self.db);
            if hidl_compiler::layouts::is_one(path, source) {
                layouts.entry(queries::package_root(&self.db, self.workspace, path)).or_default().push(Module { path, source });
            }
        }
        if layouts.is_empty() && old.is_empty() {
            return Ok(());
        }
        let mut new = vec![];
        for (root, documents) in layouts {
            let Some(namespace) = queries::namespace(&self.db, self.workspace, root) else {
                // While somebody writes in the project, what was there last goes on.
                old.retain(|path| queries::package_root(&self.db, self.workspace, path) != root);
                continue;
            };
            let is_own = |(path, _): &(&String, &Source)| {
                !hidl_syntax::files::is_document(path)
                    && !queries::is_manifest(path)
                    && !path.ends_with(OF_LAYOUT)
                    && queries::package_root(&self.db, self.workspace, path) == root
            };
            let scripts = files.iter().filter(is_own).map(|(_, &file)| &*queries::parse(&self.db, file).ast);
            let made = hidl_compiler::layouts::scripts_of(namespace, scripts, &documents);
            new.extend(made.into_iter().filter_map(|(path, text)| Some((script_of_layout(&path)?, text))));
        }
        for path in old.into_iter().filter(|path| new.iter().all(|(made, _)| made != path)) {
            self.forget(&path)?;
        }
        for (path, text) in new {
            self.put_file(&path, text)?;
        }
        Ok(())
    }
    /// The functions of Hex are there as soon as one of the projects is an extension, as files of a package like any other.
    /// Nobody sees where they are.
    fn library(&mut self) -> Result<()> {
        let files = self.workspace.files(&self.db);
        let mut roots = self.workspace.roots(&self.db).clone();
        let inside = |root: &str, name: &str| if root.is_empty() { name.to_owned() } else { format!("{root}/{name}") };
        let manifest = |root: &String| Some((root.clone(), files.get(&inside(root, "project.hor"))?.text(&self.db).to_owned()));
        let projects = roots.iter().filter(|root| !is_library_folder(root)).filter_map(manifest);
        let extensions: Vec<_> = projects.filter(|(_, text)| extension::is_one(text)).collect();
        for (root, manifest) in &extensions {
            let path = inside(root, extension::SETTINGS_FILE);
            match extension::settings_script(manifest) {
                Some(script) => {
                    self.put_file(&path, script)?;
                }
                // While somebody writes in the project, what was there last goes on.
                None if extension::has_settings(manifest) => {}
                None if self.source(&path).is_ok() => self.forget(&path)?,
                None => {}
            }
        }
        if roots.contains(LIBRARY_FOLDER) || extensions.is_empty() {
            return Ok(());
        }
        roots.insert(LIBRARY_FOLDER.to_owned());
        self.put_library(LIBRARY_FOLDER, &extension::LIBRARY, roots)
    }
    /// What is written in HIDL of the library is there as soon as a script names it, in the same way. `wanted` says it for each
    /// of [`written::ALL`].
    fn written(&mut self, wanted: [bool; written::ALL.len()]) -> Result<()> {
        for (written, is_wanted) in written::ALL.into_iter().zip(wanted) {
            let mut roots = self.workspace.roots(&self.db).clone();
            if is_wanted && roots.insert(written.folder.to_owned()) {
                self.put_library(written.folder, &written.library, roots)?;
            }
        }
        Ok(())
    }
    fn put_library(&mut self, folder: &str, library: &extension::Library, roots: BTreeSet<String>) -> Result<()> {
        for (name, text) in [("project.hor", library.manifest.source), (library.script.path, library.script.source)] {
            self.put_file(&format!("{folder}/{name}"), text.to_owned())?;
        }
        self.bump()?;
        self.workspace.set_roots(&mut self.db).to(roots);
        Ok(())
    }
    pub fn remove_file(&mut self, path: &str) -> Result<()> {
        self.forget(path)?;
        self.layouts()
    }
    fn forget(&mut self, path: &str) -> Result<()> {
        self.source(path)?;
        self.bump()?;
        let mut files = self.workspace.files(&self.db).clone();
        files.remove(path);
        self.workspace.set_files(&mut self.db).to(files);
        if self.workspace.kept(&self.db).contains_key(path) {
            let mut kept = self.workspace.kept(&self.db).clone();
            kept.remove(path);
            self.workspace.set_kept(&mut self.db).to(kept);
        }
        self.versions.remove(path);
        Ok(())
    }
    /// Explicit package directories, each with a project.hor. Empty string names the workspace root.
    /// All remaining files are standalone.
    pub fn set_package_roots(&mut self, roots: &[&str]) -> Result<()> {
        if !roots.iter().all(|s| valid_root(s)) {
            return Err(Error::InvalidPath);
        }
        let dirs: BTreeSet<_> = roots.iter().map(|s| s.to_string()).collect();
        let mut known = self.workspace.roots(&self.db).clone();
        known.retain(|folder| !is_library_folder(folder));
        if known != dirs {
            self.bump()?;
            self.workspace.set_roots(&mut self.db).to(dirs);
        }
        self.library()?;
        let files = self.workspace.files(&self.db);
        let wanted = written::ALL.map(|written| files.contains_key(&written.place()));
        self.written(wanted)?;
        self.layouts()
    }
    /// For somebody who asks about every script, as a check of a whole project does: what is found out for one of them
    /// is found out for all at once then. An editor, which asks about the one script that changes, waits longer with it.
    pub fn set_all_at_once(&mut self, all_at_once: bool) {
        if *self.workspace.all_at_once(&self.db) != all_at_once {
            self.workspace.set_all_at_once(&mut self.db).to(all_at_once);
        }
    }
    pub fn counts(&self, path: &str) -> QueryCounts {
        self.db.counts(path)
    }
    pub fn offset(&self, path: &str, pos: Position) -> Result<usize> {
        let file = self.source(path)?;
        queries::lines(&self.db, file).offset(file.text(&self.db), pos)
    }
    pub fn position(&self, path: &str, byte: usize) -> Result<Position> {
        let file = self.source(path)?;
        queries::lines(&self.db, file).position(file.text(&self.db), byte)
    }
    pub fn diagnostics(&self, path: &str) -> Result<&[Diagnostic]> {
        Ok(queries::diagnostics(&self.db, self.source(path)?))
    }
    pub fn format(&self, path: &str) -> Result<String> {
        Ok(hidl_syntax::format(
            &queries::parse(&self.db, self.source(path)?).ast,
        ))
    }
    /// What formatting changes in `range`.
    pub fn format_range(&self, path: &str, range: Range) -> Result<Vec<TextEdit>> {
        self.format_part(path, Span { start: self.offset(path, range.start)?, end: self.offset(path, range.end)? })
    }
    /// What formatting changes in the statement or the entry that a `;`, a `}` or a `,` in front of `position` has finished.
    pub fn format_finished(&self, path: &str, position: Position) -> Result<Vec<TextEdit>> {
        let end = self.offset(path, position)?;
        match formatter::finished_at(&queries::parse(&self.db, self.source(path)?).ast, end) {
            Some(part) => self.format_part(path, part),
            None => Ok(vec![]),
        }
    }
    fn format_part(&self, path: &str, part: Span) -> Result<Vec<TextEdit>> {
        let changes = formatter::format_part(&queries::parse(&self.db, self.source(path)?).ast, part);
        let edit = |change: formatter::Change| {
            let (start, end) = (self.position(path, change.span.start)?, self.position(path, change.span.end)?);
            Ok(TextEdit { range: Range { start, end }, new_text: change.text })
        };
        changes.into_iter().map(edit).collect()
    }
    fn symbol(&self, path: &str, position: Position) -> Result<Option<semantic::Symbol>> {
        let byte = self.offset(path, position)?;
        Ok(self.symbol_in(self.source(path)?, byte))
    }
    fn symbol_in(&self, file: Source, byte: usize) -> Option<semantic::Symbol> {
        let index = queries::types(&self.db, file);
        let known = index.at(byte).cloned();
        known.or_else(|| self.member_symbol(file, byte))
    }
    pub fn goto(&self, path: &str, position: Position) -> Result<Option<Location>> {
        if let Some(definition) = self.world_definition(path, self.offset(path, position)?) {
            return Ok(Some(definition));
        }
        let of_layout = self.symbol_of_layout(path, self.offset(path, position)?);
        if let Some(sym) = of_layout.map_or_else(|| self.symbol(path, position), |sym| Ok(Some(sym)))? {
            // The `result` behind an `ensures` comes from the function in front of it.
            if sym.kind == N::Rule {
                let ast = &queries::parse(&self.db, sym.file).ast;
                let function = ast.nodes.iter().find(|node| node.kind == N::Function && node.children.contains(&sym.node));
                return Ok(function.and_then(|function| Some(queries::location(&self.db, sym.file, function.name?))));
            }
            // There is no file to go to for a function of Hex.
            let to = queries::shown(&self.db, self.workspace, sym.location(&self.db));
            return Ok(Some(to).filter(|to| !is_of_library(&to.path)));
        }
        Ok(None)
    }
    /// What a word in a layout for a class means, by its script.
    fn symbol_of_layout(&self, path: &str, byte: usize) -> Option<semantic::Symbol> {
        let made = self.source(&script_of_layout(path)?).ok()?;
        let at = queries::home(&self.db, made).as_ref()?.script(byte)?;
        self.symbol_in(made, at)
    }
    /// Exact C2 binding identity, including its declaration. Input paths and offsets are sorted.
    pub fn references(&self, path: &str, position: Position) -> Result<Vec<Location>> {
        let byte = self.offset(path, position)?;
        let world = self.world_reference_locations(path, byte);
        let symbol = match (self.world_field(path, byte), &world) {
            (Some((file, at)), _) => self.symbol_in(file, at),
            (None, Some(_)) => None,
            (None, None) => match self.symbol_of_layout(path, byte) {
                Some(symbol) => Some(symbol),
                None => self.symbol(path, position)?,
            },
        };
        let mut result = world.unwrap_or_default();
        let Some(symbol) = symbol else {
            return Ok(result);
        };
        result.extend(self.world_references_of(symbol.file.path(&self.db), symbol.span));
        let family = self.family(symbol);
        for &source in self.workspace.files(&self.db).values() {
            // Whoever uses it names it somewhere.
            if !source.text(&self.db).contains(&family[0].name) {
                continue;
            }
            let links = queries::links(&self.db, source);
            for symbol in &family {
                result.extend(links.references(&self.db, source, symbol));
            }
            self.member_references(source, &family, links, &mut result);
        }
        // Of the script of a layout only the names count that stand in the layout as well.
        result = result.into_iter().filter_map(|place| {
            if !place.path.ends_with(OF_LAYOUT) {
                return Some(place);
            }
            let place = queries::shown(&self.db, self.workspace, place);
            let file = self.source(&place.path).ok()?;
            let of = |position| queries::lines(&self.db, file).offset(file.text(&self.db), position).ok();
            let written = file.text(&self.db).get(of(place.range.start)?..of(place.range.end)?)?;
            family.iter().any(|symbol| symbol.name == written).then_some(place)
        }).collect();
        result.sort_by(|a, b| (&a.path, a.range.start).cmp(&(&b.path, b.range.start)));
        result.dedup();
        Ok(result)
    }
    /// Hover for a standard-library function or module that no declaration shadows.
    fn library_hover(&self, path: &str, byte: usize) -> Result<Option<Hover>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let text = ast.source();
        // Only real code: not the inside of a string or a comment.
        let first = ast.tokens.partition_point(|t| t.span.end < byte);
        let in_word = ast.tokens.iter().skip(first).take(2).any(|t| {
            t.span.start <= byte
                && byte <= t.span.end
                && t.span.text(text).is_some_and(|word| {
                    !word.is_empty()
                        && word
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                })
        });
        if !in_word {
            return Ok(None);
        }
        let (written, start) = std_library::path_at(text, byte);
        let head = std_library::head(written);
        if queries::resolve(&self.db, file)
            .visible(byte)
            .contains_key(head)
        {
            return Ok(None);
        }
        let range = Range {
            start: self.position(path, start)?,
            end: self.position(path, start + written.len())?,
        };
        Ok(std_library::hover(written, path, range))
    }
    pub fn hover(&self, path: &str, position: Position) -> Result<Option<Hover>> {
        if let Some(hover) = self.world_hover(path, self.offset(path, position)?) {
            return Ok(Some(hover));
        }
        if let Some(hover) = self.library_hover(path, self.offset(path, position)?)? {
            return Ok(Some(hover));
        }
        let of_layout = self.symbol_of_layout(path, self.offset(path, position)?);
        let Some(sym) = of_layout.map_or_else(|| self.symbol(path, position), |sym| Ok(Some(sym)))? else {
            let (file, byte) = (self.source(path)?, self.offset(path, position)?);
            if let Some((span, written, doc)) = world::places::word_in_place(&queries::parse(&self.db, file).ast, byte) {
                return Ok(Some(Hover {
                    name: span.text(file.text(&self.db)).unwrap_or_default().to_owned(),
                    declaration: written.to_owned(),
                    documentation: Some(doc.to_owned()),
                    definition: queries::location(&self.db, file, span),
                }));
            }
            return Ok(self.builtin_hover(file, byte));
        };
        let mut hover = self.said(&sym);
        hover.definition = queries::shown(&self.db, self.workspace, hover.definition);
        // WP-5.6: append live runtime value from attached debug session when available.
        let mut extra = Vec::new();
        if let Some(live) = self.knowledge.telemetry.live_values.get(&hover.name) {
            let mut line = format!("Live value: `{}`", live.value);
            if let Some(ty) = &live.ty {
                line.push_str(&format!(" : {ty}"));
            }
            if let Some(tick) = live.tick {
                line.push_str(&format!(" (tick {tick})"));
            }
            extra.push(line);
        }
        // SC2: append per-value blame when supplied by hidl-git.
        if let Some(blame) = self.knowledge.blame.get(&hover.name) {
            extra.push(format!(
                "Blame: {} ({}) — {}",
                blame.author, blame.commit, blame.summary
            ));
        }
        if !extra.is_empty() {
            let suffix = extra.join("\n\n");
            hover.documentation = Some(match hover.documentation {
                Some(doc) => format!("{doc}\n\n{suffix}"),
                None => suffix,
            });
        }
        Ok(Some(hover))
    }
}
