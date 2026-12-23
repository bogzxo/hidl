//! Engine-independent editor queries. Paths are canonical UTF-8 virtual paths.
use hidl_syntax::{NodeKind as N, Span};
use salsa::Setter;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
mod catalogue;
mod completion;
pub mod design;
pub mod designer;
pub mod features;
pub mod knowledge;
pub mod preview;
mod queries;
mod receiver;
mod std_library;
mod semantic;
pub mod world;
pub use completion::{Candidate, Completion, CompletionKind, Context, Detail, Provider, Request};
pub use design::{
    DesignNode, DesignProperty, DesignTree, DesignValue, PropertyKind, design_tree_of,
};
pub use designer::{
    DesignerError, DesignerErrorKind, DesignerOp, DesignerResult, apply_designer_ops,
};
pub(crate) use features::is_safe_token_suggestion;
pub use features::{
    CallHierarchyCall, CallHierarchyItem, CodeAction, CodeLens, ColorInfo, DocumentLink,
    DocumentSymbol, FoldingKind, FoldingRange, HeatmapEntry, InlayHint, InlayHintKind, InlineValue,
    LayoutNode, ParameterInfo, RgbaColor, SEMANTIC_TOKEN_MODIFIERS, SEMANTIC_TOKEN_TYPES,
    SelectionRange, SemanticToken, SignatureHelp, SignatureInfo, SymbolKind, TextEdit,
    WorkspaceEdit, WorkspaceSymbol, color_presentations,
};
pub use knowledge::{
    AssetEntry, BlameInfo, ComponentKindMeta, HostBindingKind, HostBindingMeta, HostContractMeta,
    Knowledge, LiveTelemetry, LiveValue, LocaleEntry, MacroExpansion, MoveInfo, ThemeColor,
};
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
}

impl Default for Analysis {
    fn default() -> Self {
        let db = Database::default();
        let workspace = Workspace::new(&db, BTreeMap::new(), BTreeSet::new(), BTreeSet::new());
        Self {
            db,
            workspace,
            rev: 0,
            versions: BTreeMap::new(),
            session: Arc::new(()),
            providers: completion::defaults(),
            ranking: Ranking::default(),
            knowledge: Knowledge::default(),
        }
    }
}

fn valid(path: &str) -> bool {
    !path.contains(['\\', ':', '\0']) && path.split('/').all(|p| !matches!(p, "" | "." | ".."))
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
        self.workspace.files(&self.db).keys().cloned().collect()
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
        if !valid(path) {
            return Err(Error::InvalidPath);
        }
        let text = source.into();
        if let Ok(file) = self.source(path) {
            if file.text(&self.db) == text {
                return Ok(self.versions[path]);
            }
            self.bump()?;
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
    /// [`Self::set_file`] for many. Returns the paths of those that can have such a path.
    pub fn add_files(&mut self, new: Vec<(String, String)>) -> Vec<String> {
        let mut files = self.workspace.files(&self.db).clone();
        let mut added = Vec::with_capacity(new.len());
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
        added
    }
    pub fn remove_file(&mut self, path: &str) -> Result<()> {
        self.source(path)?;
        self.bump()?;
        let mut files = self.workspace.files(&self.db).clone();
        files.remove(path);
        self.workspace.set_files(&mut self.db).to(files);
        self.versions.remove(path);
        Ok(())
    }
    /// Explicit package directories, each with a project.hor. Empty string names the workspace root.
    /// All remaining files are standalone.
    pub fn set_package_roots(&mut self, roots: &[&str]) -> Result<()> {
        if !roots.iter().all(|s| valid_root(s)) {
            return Err(Error::InvalidPath);
        }
        let dirs = roots.iter().map(|s| s.to_string()).collect();
        if self.workspace.roots(&self.db) != &dirs {
            self.bump()?;
            self.workspace.set_roots(&mut self.db).to(dirs);
        }
        Ok(())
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
        if let Some(sym) = self.symbol(path, position)? {
            return Ok(Some(sym.location(&self.db)));
        }
        // WP-3.11: fall back to macro-expanded declarations/members registered in Knowledge.
        let byte = self.offset(path, position)?;
        let file = self.source(path)?;
        let src = file.text(&self.db);
        if let Some(word) = word_at(src, byte) {
            for exp in self.knowledge.macros.values() {
                if (exp.name == word || exp.members.iter().any(|m| m == word))
                    && let Some(origin_path) = &exp.origin_path
                {
                    let line = exp.origin_line.unwrap_or(0);
                    return Ok(Some(Location {
                        path: origin_path.clone(),
                        range: Range {
                            start: Position::new(line, 0),
                            end: Position::new(line, 0),
                        },
                    }));
                }
            }
        }
        Ok(None)
    }
    /// WP-3.11: return the cached macro expansion at `position`, if any.
    pub fn expand_macro(&self, path: &str, position: Position) -> Result<Option<MacroExpansion>> {
        let byte = self.offset(path, position)?;
        let file = self.source(path)?;
        let src = file.text(&self.db);
        let Some(word) = word_at(src, byte) else {
            return Ok(None);
        };
        let found = self.knowledge.macros.get(word).cloned().or_else(|| {
            self.knowledge
                .macros
                .values()
                .find(|m| m.members.iter().any(|member| member == word))
                .cloned()
        });
        Ok(found)
    }
    /// Exact C2 binding identity, including its declaration. Input paths and offsets are sorted.
    pub fn references(&self, path: &str, position: Position) -> Result<Vec<Location>> {
        let byte = self.offset(path, position)?;
        let world = self.world_reference_locations(path, byte);
        let symbol = match (self.world_field(path, byte), &world) {
            (Some((file, at)), _) => self.symbol_in(file, at),
            (None, Some(_)) => None,
            (None, None) => self.symbol(path, position)?,
        };
        let mut result = world.unwrap_or_default();
        let Some(symbol) = symbol else {
            return Ok(result);
        };
        result.extend(self.world_references_of(symbol.file.path(&self.db), symbol.span));
        for &source in self.workspace.files(&self.db).values() {
            // Whoever uses it names it somewhere.
            if !source.text(&self.db).contains(&symbol.name) {
                continue;
            }
            let links = queries::links(&self.db, source);
            result.extend(links.references(&self.db, source, &symbol));
            self.member_references(source, &symbol, links, &mut result);
        }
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
        let Some(sym) = self.symbol(path, position)? else {
            return Ok(self.builtin_hover(self.source(path)?, self.offset(path, position)?));
        };
        let mut hover = sym.hover(&self.db);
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

fn word_at(src: &str, byte: usize) -> Option<&str> {
    let bytes = src.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'!';
    let mut start = byte.min(bytes.len());
    let mut end = start;
    while start > 0 && is_ident(bytes[start - 1]) {
        start -= 1;
    }
    while end < bytes.len() && is_ident(bytes[end]) {
        end += 1;
    }
    let word = src[start..end].trim_end_matches('!');
    (!word.is_empty()).then_some(word)
}
