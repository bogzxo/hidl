use super::*;
use super::world::places::{Order, Place};
use hidl_compiler::{library, packages::written};
use hidl_syntax::{Ast, TokenKind as K};
use semantic::Symbol;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompletionKind {
    #[default]
    Text,
    Function,
    Field,
    Variable,
    Class,
    Interface,
    Module,
    Struct,
    Enum,
    EnumMember,
    Constant,
    Value,
    Unit,
    Keyword,
    Snippet,
    Color,
    File,
    Reference,
    Event,
    Style,
    Annotation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    Expression,
    Type,
    Member,
    Field,
}
pub struct Request<'a> {
    pub path: &'a str,
    pub position: Position,
    pub context: Context,
    pub receiver: Option<&'a str>,
    pub prefix: &'a str,
    pub expected: Option<&'a str>,
    pub available: &'a [Candidate],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub label: String,
    pub ty: Option<String>,
    pub required: bool,
    pub kind: CompletionKind,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub insert_text: Option<String>,
    pub snippet: bool,
    pub additional_edits: Vec<(Range, String)>,
    pub catalogue_id: Option<&'static str>,
}
impl Candidate {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ty: None,
            required: false,
            kind: CompletionKind::Text,
            detail: None,
            documentation: None,
            insert_text: None,
            snippet: false,
            additional_edits: Vec::new(),
            catalogue_id: None,
        }
    }
}
pub trait Provider: Send + Sync {
    fn supports(&self, context: Context) -> bool;
    fn complete(&self, request: &Request<'_>, out: &mut Vec<Candidate>);
    fn detail(&self, _: &Candidate) -> Option<String> {
        None
    }
}
struct Symbols;
impl Provider for Symbols {
    fn supports(&self, _: Context) -> bool {
        true
    }
    fn complete(&self, r: &Request<'_>, out: &mut Vec<Candidate>) {
        out.extend_from_slice(r.available);
    }
}
/// The types of the language, the likely ones first.
const TYPES: &[(&str, &str)] = &[
    ("int", "An integer."),
    ("float", "A 64-bit floating-point number."),
    ("bool", "`true` or `false`."),
    ("text", "Text, for example `\"hello\"`."),
    ("vec2", "A vector of two numbers, for example a position in 2D."),
    ("vec3", "A vector of three numbers, for example a position in 3D."),
    ("list", "A list of values of one type, for example `list<int>`."),
    ("map", "Values stored by key, for example `map<text, int>`."),
    ("color", "A color, for example `0xff8800`."),
    ("duration", "A duration, for example `0.5s` or `200ms`."),
    ("angle", "An angle, for example `90deg`."),
    ("f32", "A 32-bit floating-point number, as used by the engine."),
    ("dynamic", "A value of any type. Its members are checked at runtime."),
    ("Task", "The result of an `async func` or a `thread func`. Use `await` to wait for it or `task.stop()` to stop it."),
    ("frames", "A duration in fixed ticks of the game, for example `4fr`."),
    ("vec4", "A vector of four numbers."),
    ("quat", "A rotation in 3D."),
    ("mat4", "A 4×4 matrix with position, rotation and scale in 3D."),
    ("Buffer", "A byte buffer for compact storage of many numbers."),
    ("frozen", "A read-only value, for example `frozen list<int>`."),
    ("length", "A width or height in a layout, for example `8px` or `50%`."),
    ("percent", "A percentage, for example `50%`."),
    ("size", "A width and a height."),
    ("motion", "A fighting game input, for example `236P`."),
];

/// Whether the caret is in the list of what a class or an interface builds on, behind its `:`.
fn is_base(ast: &Ast, start: usize) -> bool {
    let text = ast.source();
    let before = ast.tokens[..ast.tokens.partition_point(|token| token.span.end <= start)].iter().rev();
    let words = before.filter(|token| !token.kind.is_trivia()).map(|token| token.span.text(text).unwrap_or(""));
    let mut line: Vec<_> = words.take_while(|word| !matches!(*word, ";" | "{" | "}")).collect();
    line.reverse();
    let Some(at) = line.iter().position(|word| matches!(*word, "class" | "interface")) else { return false };
    let mut depth = 0;
    let colon = line[at..].iter().any(|word| {
        match *word {
            "(" | "<" | "[" => depth += 1,
            ")" | ">" | "]" => depth -= 1,
            _ => {}
        }
        *word == ":" && depth == 0
    });
    colon && depth == 0 && matches!(line.last(), Some(&(":" | ",")))
}

struct Language;
impl Provider for Language {
    fn supports(&self, c: Context) -> bool {
        c == Context::Type
    }
    fn complete(&self, r: &Request<'_>, out: &mut Vec<Candidate>) {
        let _ = r;
        let of_library = library::MADE.iter().map(|made| (made.name, made.doc));
        out.extend(TYPES.iter().copied().chain(of_library).chain(written::ALL.iter().flat_map(|written| written.types).copied()).map(|(name, doc)| {
            let mut c = Candidate::new(name);
            c.kind = CompletionKind::Keyword;
            c.documentation = Some(doc.to_owned());
            c
        }));
    }
}
/// The place of [`Language`] in what follows.
const LANGUAGE: usize = 1;
pub(super) fn defaults() -> Vec<Box<dyn Provider>> {
    vec![Box::new(Symbols), Box::new(Language)]
}

#[derive(Debug, Clone)]
pub struct Completion {
    pub candidate: Candidate,
    pub replacement: Range,
    pub context: Context,
    pub score: i64,
    provider: usize,
    revision: u64,
    session: Arc<()>,
    symbol: Option<Symbol>,
    definition: Option<Location>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub declaration: String,
    pub documentation: Option<String>,
    pub definition: Option<Location>,
}

/// The parameters of `(a: int, b: text): bool` without their brackets, and what comes back.
pub(super) fn split_signature(detail: &str) -> Option<(&str, &str)> {
    let inner = detail.strip_prefix('(')?;
    let mut depth = 1;
    let end = inner.char_indices().find_map(|(at, ch)| {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(at)
    })?;
    let result = inner[end + 1..].trim_start().strip_prefix(':');
    Some((&inner[..end], result.unwrap_or("").trim()))
}

/// Name, type and default value of every parameter.
pub(super) fn parameters_of(parameters: &str) -> impl Iterator<Item = (&str, &str, Option<&str>)> {
    let mut depth = 0;
    let parts = parameters.split(move |ch| {
        match ch {
            '(' | '<' | '[' | '{' => depth += 1,
            ')' | '>' | ']' | '}' => depth -= 1,
            _ => {}
        }
        ch == ',' && depth == 0
    });
    parts
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, ty) = part.split_once(':').unwrap_or((part, ""));
            let (ty, default) = match ty.split_once('=') {
                Some((ty, default)) => (ty, Some(default.trim())),
                None => (ty, None),
            };
            (name.trim().trim_end_matches('?'), ty.trim(), default)
        })
}

/// How something without a declaration in the project would be declared.
pub(super) fn declaration_of(
    label: &str,
    detail: Option<&str>,
    kind: CompletionKind,
    member: bool,
) -> String {
    match (detail, detail.and_then(split_signature)) {
        (_, Some((parameters, result))) if kind == CompletionKind::Function => {
            let result = Some(result).filter(|result| !matches!(*result, "" | "void"));
            let result = result.map_or(String::new(), |result| format!(": {result}"));
            format!("func {label}({parameters}){result}")
        }
        (Some(detail), _) if member && kind == CompletionKind::Field => {
            format!("{label}: {detail}")
        }
        (detail, _) => detail.unwrap_or(label).to_owned(),
    }
}

/// What another file has and this one doesn't import yet.
const BROUGHT_IN: &str = "IS12";
/// The name of an argument.
const ARGUMENT: &str = "IS13";
/// A case of the enum that is wanted.
const CASE: &str = "IS2";
/// One of the project's names, where nothing but such a name or something that holds one fits.
pub(super) const NAMED: &str = "IS27";

/// The row that writes every field a value still needs, each with a value that is allowed.
fn every_field(fields: &[Candidate], of: Option<&str>, before: &str) -> Option<Candidate> {
    let needed: Vec<_> = fields.iter().filter(|field| field.required).collect();
    if needed.len() < 2 {
        return None;
    }
    let blank = |ty: &str| match ty {
        _ if ty.ends_with('?') => "null",
        "int" => "0",
        "float" | "f32" => "0.0",
        "bool" => "false",
        "text" => "\"\"",
        _ if ty.starts_with("list") => "[]",
        _ => "",
    };
    let written = needed.iter().enumerate().map(|(at, field)| {
        let value = blank(field.ty.as_deref().unwrap_or_default());
        format!("{}: ${{{}:{value}}}", field.label, at + 1)
    });
    // On a line of its own each of them has one.
    let own_line = before.rsplit('\n').next().is_some_and(|line| line.trim().is_empty());
    let mut row = Candidate::new(format!("Fill {} fields", needed.len()));
    row.kind = CompletionKind::Snippet;
    row.insert_text = Some(match own_line {
        true => written.map(|field| field + ",").collect::<Vec<_>>().join("\n"),
        false => written.collect::<Vec<_>>().join(", "),
    });
    row.snippet = true;
    row.required = true;
    row.detail = of.map(|of| format!("struct {of}"));
    row.documentation = Some("Adds every field that has no default value.".to_owned());
    Some(row)
}

/// How well a value of a type fits where another one is wanted, and less than nothing if it doesn't.
fn fits(wanted: Option<&str>, ty: Option<&str>) -> i64 {
    let (Some(wanted), Some(ty)) = (wanted, ty) else {
        return 0;
    };
    let may_miss = |ty: &str| ty.trim_end().ends_with('?');
    let missing = i64::from(may_miss(ty) && !may_miss(wanted)) * 10;
    let plain = |ty: &'_ str| {
        ty.trim_start_matches("func → ")
            .trim_end_matches('?')
            .to_owned()
    };
    let (wanted, ty) = (plain(wanted), plain(ty));
    let number = |ty: &str| matches!(ty, "int" | "float" | "f32" | "f64" | "number");
    let head = |ty: &str| ty.split('<').next().unwrap_or_default().to_owned();
    match () {
        () if [&wanted, &ty].iter().any(|ty| matches!(&ty[..], "" | "dynamic")) => 0,
        () if wanted == ty => 60 - missing,
        // A whole number has no place for a part behind the point.
        () if wanted == "int" && matches!(&ty[..], "float" | "f32" | "f64") => -25,
        () if number(&wanted) && number(&ty) && ty != "int" && wanted != "int" => 60 - missing,
        () if number(&wanted) && number(&ty) => 50 - missing,
        () if head(&wanted) == head(&ty) => 30 - missing,
        () => -25,
    }
}

impl Completion {
    /// What is behind the name in the list: the names of the parameters in brackets, and the type or the origin.
    pub fn row(&self) -> (Option<String>, Option<&str>) {
        let detail = self.candidate.detail.as_deref();
        if self.candidate.kind != CompletionKind::Function {
            return (None, detail.or(self.candidate.ty.as_deref()));
        }
        match detail.and_then(split_signature) {
            Some((parameters, result)) => {
                let names: Vec<_> = parameters_of(parameters).map(|(name, ..)| name).collect();
                let result = Some(result).filter(|result| !matches!(*result, "" | "void"));
                (Some(format!("({})", names.join(", "))), result)
            }
            None => (None, detail),
        }
    }

    /// Whether it is called, and if so whether it takes anything.
    pub fn takes_arguments(&self) -> Option<bool> {
        let called =
            self.candidate.kind == CompletionKind::Function && self.candidate.insert_text.is_none();
        let detail = self.candidate.detail.as_deref().filter(|_| called)?;
        split_signature(detail).map(|(parameters, _)| !parameters.trim().is_empty())
    }
}

fn fuzzy(prefix: &str, label: &str) -> Option<i64> {
    if prefix.is_empty() {
        return Some(0);
    }
    if label.starts_with(prefix) {
        // What is written out already is what is meant, and not a longer name that starts the same.
        return Some(if label == prefix { 340 } else { 300 });
    }
    let mut chars = label.bytes();
    let mut gaps = 0;
    for b in prefix.bytes() {
        gaps += chars.position(|x| x.eq_ignore_ascii_case(&b))?;
    }
    Some(if gaps == 0 {
        230
    } else {
        120 - gaps.min(100) as i64
    })
}

fn prefix_start(text: &str, byte: usize) -> usize {
    byte - text.as_bytes()[..byte]
        .iter()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
        .count()
}
fn before(ast: &Ast, offset: usize) -> Option<Span> {
    let i = ast.tokens.partition_point(|t| t.span.end <= offset);
    ast.tokens[..i]
        .iter()
        .rev()
        .find(|t| t.kind != K::Eof)
        .map(|t| t.span)
}

impl Analysis {
    pub fn register_provider(&mut self, provider: impl Provider + 'static) {
        self.providers.push(Box::new(provider));
    }
    /// Ranking input from a host or debugger. Clearing the session clears its evidence.
    pub fn set_runtime_evidence(&mut self, counts: BTreeMap<String, u32>) {
        self.ranking.evidence = counts;
    }
    pub fn accepted(&mut self, item: &Completion) -> Result<()> {
        self.validate(item)?;
        self.ranking.sequence = self.ranking.sequence.saturating_add(1);
        self.ranking
            .recent
            .insert(item.candidate.label.clone(), self.ranking.sequence);
        Ok(())
    }
    fn validate(&self, item: &Completion) -> Result<()> {
        if !Arc::ptr_eq(&self.session, &item.session) || self.rev != item.revision {
            return Err(Error::Stale);
        }
        Ok(())
    }
    pub fn resolve_completion(&self, item: &Completion) -> Result<Detail> {
        self.validate(item)?;
        if let Some(symbol) = &item.symbol {
            let hover = self.said(symbol);
            Ok(Detail {
                declaration: hover.declaration,
                documentation: hover
                    .documentation
                    .or_else(|| item.candidate.documentation.clone()),
                definition: Some(hover.definition),
            })
        } else {
            let (label, detail) = (&item.candidate.label, item.candidate.detail.as_deref());
            let declaration = match (detail, item.candidate.kind) {
                (Some(path), _) if item.candidate.catalogue_id == Some(BROUGHT_IN) => {
                    let there = self.source(path).ok();
                    let symbol =
                        there.and_then(|file| queries::resolve(&self.db, file).globals.get(label));
                    symbol.map_or(String::new(), |symbol| self.said(symbol).declaration)
                }
                (detail, kind) => {
                    declaration_of(label, detail, kind, item.context == Context::Member)
                }
            };
            let documentation = item.candidate.documentation.clone().or_else(|| {
                self.providers
                    .get(item.provider)
                    .and_then(|p| p.detail(&item.candidate))
            });
            Ok(Detail {
                declaration,
                documentation,
                definition: item.definition.clone(),
            })
        }
    }
    /// What an editor shows by itself behind a bracket or a space that was just typed. The Enter key takes what is in
    /// such a list, so it has names alone, where they are all that fits, such as the actions in `input.pressed(`.
    pub fn names_that_fit(&self, path: &str, position: Position) -> Result<Vec<Completion>> {
        let mut items = self.completions(path, position)?;
        items.retain(|item| matches!(item.candidate.catalogue_id, Some(CASE | NAMED)));
        Ok(items)
    }

    pub fn completions(&self, path: &str, position: Position) -> Result<Vec<Completion>> {
        let byte = self.offset(path, position)?;
        let file = self.source(path)?;
        // What stands in a sheet or in a list of clips is known to those who write it, and no name of a script fits.
        let is_preset = hidl_compiler::environments::is_preset(path);
        if hidl_syntax::files::is_data(path) && !hidl_compiler::tiles::is_tiles(path) && !is_preset {
            return Ok(vec![]);
        }
        let db = &self.db;
        let ast = &queries::parse(db, file).ast;
        let text = ast.source();
        let token = ast.tokens.partition_point(|t| t.span.end < byte);
        // Compact trees omit trivia. Inspect only the gap containing the caret.
        let gap = token.checked_sub(1).map_or(0, |i| ast.tokens[i].span.end);
        if ast.tokens.get(token).is_some_and(|t| t.span.start >= byte) && gap < byte {
            let trivia = &text[gap..byte];
            if trivia.contains('/')
                && hidl_syntax::lex(
                    trivia,
                    hidl_syntax::ParseOptions {
                        retain_trivia: true,
                    },
                )
                .tokens
                .iter()
                .any(|t| {
                    t.span.end == trivia.len()
                        && (matches!(t.kind, K::Comment | K::DocComment)
                            || (t.kind == K::BlockComment && !trivia.ends_with("*/")))
                })
            {
                return Ok(vec![]);
            }
        }
        let start = prefix_start(text, byte);
        let dot = before(ast, start).filter(|s| matches!(s.text(text), Some("." | "?.")));
        let after_dot = || {
            let found = dot.and_then(|dot| self.member_completions(file, dot.start, byte));
            found.or_else(|| Some((self.space_completions(file, start)?, None)))
        };
        if !queries::is_document(path)
            && !is_preset
            && let Some((members, wanted)) = after_dot()
        {
            let prefix = &text[start..byte];
            let replacement = Range {
                start: self.position(path, start)?,
                end: position,
            };
            // What this file does with its values says what it is likely to do next.
            let mut used: BTreeMap<&str, i64> = BTreeMap::new();
            for pair in ast.tokens.windows(2) {
                if matches!(pair[0].span.text(text), Some("." | "?."))
                    && pair[1].span.start != start
                {
                    *used
                        .entry(pair[1].span.text(text).unwrap_or(""))
                        .or_default() += 1;
                }
            }
            let mut items: Vec<_> = members
                .into_iter()
                .filter_map(|(candidate, symbol, definition)| {
                    let mut score = fuzzy(prefix, &candidate.label)?;
                    score += fits(wanted.as_deref(), candidate.ty.as_deref());
                    // What the library does with it comes behind what it has itself.
                    score -= 40 * i64::from(!candidate.additional_edits.is_empty());
                    score += used
                        .get(candidate.label.as_str())
                        .map_or(0, |times| 2 * times.min(&10));
                    if let Some(&seq) = self.ranking.recent.get(&candidate.label) {
                        score += 80 - (self.ranking.sequence - seq).min(80) as i64;
                    }
                    Some(Completion {
                        candidate,
                        replacement,
                        context: Context::Member,
                        score,
                        provider: usize::MAX,
                        revision: self.rev,
                        session: self.session.clone(),
                        symbol,
                        definition,
                    })
                })
                .collect();
            items.sort_by(|a, b| {
                b.score
                    .cmp(&a.score)
                    .then(a.candidate.label.cmp(&b.candidate.label))
            });
            return Ok(items);
        }
        let documents = self
            .document_offers(path, byte, start)
            .or_else(|| self.layout_offers(path, byte, start))
            .or_else(|| self.tiles_offers(path, byte, start))
            .or_else(|| self.staged_offers(path, byte, start))
            .or_else(|| self.code_offers(path, byte, start));
        if let Some(documents) = documents {
            let prefix = &text[documents.start..byte];
            let replacement = Range {
                start: self.position(path, documents.start)?,
                end: self.position(path, documents.end)?,
            };
            let usage = queries::usage(db, self.workspace);
            let mut items = Vec::new();
            for (at, offer) in documents.offers.into_iter().enumerate() {
                let label = offer.candidate.label.as_str();
                // Nobody types the folders of a file they look for.
                let file = label
                    .rsplit('/')
                    .next()
                    .and_then(|name| fuzzy(prefix, name));
                let Some(mut score) = fuzzy(prefix, label).max(file) else {
                    continue;
                };
                score += 40 - at.min(40) as i64;
                // What a project writes often comes first, but the values of a field have an order of their own.
                if matches!(
                    offer.candidate.kind,
                    CompletionKind::Field | CompletionKind::Struct
                ) {
                    score += i64::from(usage.get(label).copied().unwrap_or(0).min(20));
                }
                if let Some(&seq) = self.ranking.recent.get(label) {
                    score += 80 - (self.ranking.sequence - seq).min(80) as i64;
                }
                items.push(Completion {
                    candidate: offer.candidate,
                    replacement,
                    context: Context::Field,
                    score,
                    provider: usize::MAX,
                    revision: self.rev,
                    session: self.session.clone(),
                    symbol: None,
                    definition: offer.definition,
                });
            }
            items.sort_by_key(|item| std::cmp::Reverse(item.score));
            return Ok(items);
        }
        if let Some(options) = self.world_completions(path, byte, start) {
            let prefix = &text[options.start..byte];
            let replacement = Range {
                start: self.position(path, options.start)?,
                end: position,
            };
            let mut result = Vec::new();
            for (label, member) in options.members {
                let Some(mut score) = fuzzy(prefix, &label) else {
                    continue;
                };
                let mut candidate = Candidate::new(&label);
                candidate.kind = receiver::world_kind(member.kind);
                candidate.ty = Some(member.ty.clone());
                candidate.documentation = self.world_documentation(&member);
                if member.partial {
                    score -= 100;
                    candidate.detail = Some(format!(
                        "{} · some attachment sites; declare expects to require it",
                        member.ty
                    ));
                } else {
                    candidate.detail = Some(member.signature());
                }
                if options.insert_colon && member.kind == world::WorldKind::Field {
                    candidate.insert_text = Some(format!("{label}: "));
                }
                result.push(Completion {
                    candidate,
                    replacement,
                    context: options.context,
                    score,
                    provider: usize::MAX,
                    revision: self.rev,
                    session: self.session.clone(),
                    symbol: None,
                    definition: member.location(&self.db, self.workspace),
                });
            }
            result.sort_by(|a, b| {
                b.score
                    .cmp(&a.score)
                    .then(a.candidate.label.cmp(&b.candidate.label))
            });
            return Ok(result);
        }
        let prev = before(ast, start);
        let word = prev.and_then(|s| s.text(text));
        let model = queries::resolve(db, file);
        let index = queries::types(db, file);
        let members = queries::shapes(db, file);
        let mut symbols = model.visible(byte);
        let mut receiver = None;
        let mut expected = None;
        let mut field_owner = None;
        let mut field_key = None;
        let mut context = Context::Expression;
        // `json.`, `std.json.` and `core.json.` all complete the same members.
        let mut library_receiver = None;
        let is_argument = word == Some(":") && world::documents::is_value_of_argument(ast, start);
        let base = matches!(word, Some(":" | ",")) && is_base(ast, start);
        if matches!(word, Some("." | "?.")) {
            context = Context::Member;
            let chain = std_library::path_before(text, start);
            let taken_by_host = self.knowledge.host_bindings.iter().any(|b| {
                b.name
                    .strip_prefix(chain)
                    .is_some_and(|rest| rest.starts_with('.'))
            });
            if !taken_by_host && !symbols.contains_key(std_library::head(chain)) {
                library_receiver = std_library::canonical(chain);
            }
            let token = before(ast, prev.unwrap().start);
            receiver = token.and_then(|s| s.text(text));
            let resolved = token
                .and_then(|s| index.at(s.start))
                .or_else(|| receiver.and_then(|r| symbols.get(r).copied()));
            let owner = token
                .and_then(|s| index.receiver(s.end))
                .or_else(|| resolved.and_then(|s| s.ty.as_deref()));
            symbols.clear();
            if let Some(fields) = owner.and_then(|ty| members.get(ty.trim_end_matches('?'))) {
                symbols.extend(fields.iter().map(|(name, s)| (name.as_str(), s)));
            }
        } else if matches!(word, Some("as" | "is")) || base {
            context = Context::Type;
            symbols.retain(|_, s| match word {
                Some("as") => {
                    matches!(s.kind, N::Class | N::Interface | N::Shape | N::Union | N::Enum | N::Alias | N::TypeParameter)
                }
                Some("is") => s.kind == N::Class,
                _ => matches!(s.kind, N::Class | N::Interface),
            });
        } else {
            let body = index
                .bodies
                .iter()
                .filter(|&(&id, _)| {
                    let span = ast.nodes[id].span;
                    span.start < start
                        && (byte < span.end
                            || (span.end <= byte
                                && text[span.end..byte].trim().is_empty()
                                && !text[..span.end].ends_with('}')))
                })
                .min_by_key(|&(&id, _)| {
                    let s = ast.nodes[id].span;
                    s.end - s.start
                });
            if let Some((&id, owner)) = body {
                field_owner = Some(owner.as_str());
                let fields = &members[owner];
                if matches!(word, Some("{" | ",")) {
                    context = Context::Field;
                    receiver = Some(owner);
                    let used = ast.nodes[id]
                        .children
                        .iter()
                        .map(|&c| &ast.nodes[c])
                        .filter_map(|n| n.name)
                        .filter(|s| s.start != start)
                        .filter_map(|s| s.text(text))
                        .collect::<BTreeSet<_>>();
                    symbols.clear();
                    symbols.extend(
                        fields
                            .iter()
                            .filter(|(name, _)| !used.contains(name.as_str()))
                            .map(|(name, s)| (name.as_str(), s)),
                    );
                } else if word == Some(":") {
                    field_key = before(ast, prev.unwrap().start).and_then(|s| s.text(text));
                    expected = field_key
                        .and_then(|key| fields.get(key))
                        .and_then(|s| s.ty.as_deref());
                }
            } else if word == Some(":")
                && !is_argument
                && !world::documents::is_value_of_object(ast, start)
                && !before(ast, prev.unwrap().start)
                    .and_then(|s| s.text(text))
                    .is_some_and(world::documents::is_label)
            {
                context = Context::Type;
                symbols.retain(|_, s| {
                    matches!(
                        s.kind,
                        N::Class | N::Interface | N::Shape | N::Union | N::Enum | N::Alias | N::TypeParameter
                    )
                });
            } else if word == Some("=") {
                expected = ast
                    .nodes
                    .iter()
                    .find(|n| {
                        matches!(n.kind, N::Let | N::Var | N::Const)
                            && n.span.start < start
                            && n.span.end >= byte
                    })
                    .and_then(|n| n.name)
                    .and_then(|s| index.at(s.start))
                    .and_then(|s| s.ty.as_deref());
            }
        }

        let mut cat = self.detect_catalogue_context(
            ast,
            byte,
            start,
            field_owner,
            field_key,
            expected,
            model,
        );
        if (is_argument || matches!(context, Context::Member | Context::Type))
            && matches!(cat, catalogue::CatalogueContext::CallArg { .. })
        {
            // The name of an argument can't stand after a dot or behind another one, and isn't a type.
            cat = catalogue::CatalogueContext::Standard;
        }
        let in_string = ast
            .tokens
            .get(token)
            .is_some_and(|t| t.span.start < byte && matches!(t.kind, K::String | K::Text));
        // Anything can be an argument, not only its name.
        let argument = matches!(cat, catalogue::CatalogueContext::CallArg { .. });
        if argument || cat == catalogue::CatalogueContext::Standard {
            if in_string || (start < text.len() && text.as_bytes()[start].is_ascii_digit()) {
                return Ok(vec![]);
            }
        }
        let ws_index = self.workspace_index(path);

        let replace_start = match &cat {
            catalogue::CatalogueContext::Unit { .. } => {
                let mut i = byte;
                while i > 0
                    && (text.as_bytes()[i - 1].is_ascii_alphabetic()
                        || text.as_bytes()[i - 1] == b'%')
                {
                    i -= 1;
                }
                i
            }
            catalogue::CatalogueContext::Locale { relative, .. } => text[..byte]
                .rfind('$')
                .map_or(start, |d| d + 1 + usize::from(*relative)),
            catalogue::CatalogueContext::Asset {
                in_string: true, ..
            }
            | catalogue::CatalogueContext::Motion => ast
                .tokens
                .get(token)
                .map_or(start, |t| (t.span.start + 1).min(byte)),
            _ => start,
        };
        let prefix = &text[replace_start..byte];
        let known = match context {
            Context::Expression => self.types_of(file, symbols.values().copied()),
            _ => BTreeMap::new(),
        };
        let behind = text[byte..].trim_start_matches(|ch: char| ch.is_alphanumeric() || ch == '_');
        let has_colon = behind.trim_start().starts_with(':');
        let mut available = symbols
            .values()
            .map(|s| {
                let mut c = Candidate::new(s.name.clone());
                c.ty = s.ty.clone().or_else(|| known.get(s.name.as_str()).cloned());
                c.required = s.required;
                c.kind = match s.kind {
                    N::Function => CompletionKind::Function,
                    N::Field | N::Property | N::Computed => CompletionKind::Field,
                    N::Shape | N::Alias => CompletionKind::Struct,
                    N::Class => CompletionKind::Class,
                    N::Interface => CompletionKind::Interface,
                    N::Enum => CompletionKind::Enum,
                    N::Variant => CompletionKind::EnumMember,
                    N::Const => CompletionKind::Constant,
                    N::Event => CompletionKind::Event,
                    N::Style => CompletionKind::Style,
                    _ => CompletionKind::Variable,
                };
                if context == Context::Field {
                    c.catalogue_id = Some("IS1");
                    if !has_colon && c.kind == CompletionKind::Field {
                        c.insert_text = Some(format!("{}: ", s.name));
                    }
                }
                c
            })
            .collect::<Vec<_>>();
        // The fields of a struct in the order it has them.
        let place = |label: &str| {
            let at = symbols.get(label)?.span.start;
            (context == Context::Field)
                .then(|| symbols.values().filter(|other| other.span.start < at).count() as i64)
        };
        if context == Context::Field && !has_colon {
            available.sort_by_key(|field| place(&field.label));
            available.extend(every_field(&available, receiver, &text[..start]));
        }
        let request = Request {
            path,
            position,
            context,
            receiver,
            prefix,
            expected,
            available: &available,
        };
        let usage = queries::usage(db, self.workspace);
        let wanted = (context == Context::Expression)
            .then(|| self.wanted_at(file, start, byte))
            .flatten();
        let replacement = Range {
            start: self.position(path, replace_start)?,
            end: position,
        };
        let mut seen = BTreeSet::new();
        let mut items = vec![];
        let order = (context == Context::Expression)
            .then(|| self.order_at(path, start))
            .flatten();
        let mut push_candidate = |candidate: Candidate, provider_idx: usize, more: i64| {
            let label = candidate.label.as_str();
            let Some(mut score) = fuzzy(prefix, label) else {
                return;
            };
            if !seen.insert(label.to_owned()) {
                return;
            }
            if (context == Context::Field || cat != catalogue::CatalogueContext::Standard)
                && candidate.required
            {
                score += 1000;
            }
            if expected.is_some() && expected == candidate.ty.as_deref() {
                score += 500;
            }
            score += fits(wanted.as_deref(), candidate.ty.as_deref());
            // What is here already comes before what has to be brought in.
            if candidate.catalogue_id == Some(BROUGHT_IN) {
                score -= 60;
            }
            match place(label) {
                Some(place) => score -= place.min(40),
                None if candidate.kind != CompletionKind::Keyword => {
                    score += i64::from(usage.get(label).copied().unwrap_or(0).min(40));
                }
                None => {}
            }
            if wanted.is_some()
                && candidate.ty.is_none()
                && matches!(candidate.kind, CompletionKind::Module | CompletionKind::Function)
            {
                // It gives nothing that is known to fit, `input` where a number is wanted.
                score -= 40;
            }
            if candidate.catalogue_id == Some(ARGUMENT) {
                // A scene and a prefab take their values by name alone.
                let by_name = matches!(&cat, catalogue::CatalogueContext::CallArg { callee, .. }
                    if callee.starts_with("scenes.") || callee.starts_with("prefabs."));
                score += if by_name { 150 } else { 30 };
            }
            if context == Context::Type
                && let Some(at) = TYPES.iter().position(|ty| ty.0 == label)
            {
                score += 10 - at as i64;
            }
            score += more + order.as_ref().map_or(0, |order| order.weight(&candidate));
            score += i64::from(
                self.ranking
                    .evidence
                    .get(label)
                    .copied()
                    .unwrap_or(0)
                    .min(100),
            );
            if let Some(&seq) = self.ranking.recent.get(label) {
                score += 80 - (self.ranking.sequence - seq).min(80) as i64;
            }
            let symbol = symbols.get(label).map(|s| (*s).clone());
            items.push(Completion {
                candidate,
                replacement,
                context,
                score,
                provider: provider_idx,
                revision: self.rev,
                session: self.session.clone(),
                symbol,
                definition: None,
            });
        };

        let mut cat_candidates = Vec::new();
        self.collect_catalogue_candidates(
            path,
            context,
            &cat,
            library_receiver.as_deref().or(receiver),
            expected.or(wanted.as_deref()),
            field_owner,
            field_key,
            byte,
            ast,
            model,
            &ws_index,
            &mut cat_candidates,
        );
        if !argument && cat != catalogue::CatalogueContext::Standard {
            for c in cat_candidates {
                push_candidate(c, usize::MAX, 0);
            }
        } else if order
            .as_ref()
            .is_some_and(|order| order.place == Place::After)
        {
            for (c, more) in order.iter().flat_map(Order::words) {
                push_candidate(c, usize::MAX, more);
            }
        } else {
            for (i, provider) in self
                .providers
                .iter()
                .enumerate()
                // Nothing that the language has is a class.
                .filter(|&(at, p)| p.supports(context) && !(at == LANGUAGE && (base || word == Some("is"))))
            {
                let mut candidates = vec![];
                provider.complete(&request, &mut candidates);
                for candidate in candidates {
                    let there = symbols.get(candidate.label.as_str());
                    if order
                        .as_ref()
                        .zip(there)
                        .is_some_and(|(order, symbol)| order.is_out(symbol))
                    {
                        continue;
                    }
                    push_candidate(candidate, i, 0);
                }
            }
            for c in cat_candidates {
                push_candidate(c, usize::MAX, 0);
            }
            if context == Context::Type && word != Some("is") && !base {
                for c in self.engine_types() {
                    push_candidate(c, usize::MAX, -30);
                }
            }
            if let Some(order) = &order {
                for (c, more) in self
                    .engine_names(path, byte, order)
                    .into_iter()
                    .chain(order.words())
                {
                    push_candidate(c, usize::MAX, more);
                }
                for c in Self::globals() {
                    // `pi` is one of these, and not a name of the script.
                    let own = if c.kind == CompletionKind::Field { -45 } else { 0 };
                    push_candidate(c, usize::MAX, own);
                }
            }
            // The module names themselves, once something has been typed.
            if context == Context::Expression && !prefix.is_empty() {
                for module in ["std"].into_iter().chain(written::ALL.map(written::Written::name)).chain(hidl_compiler::STD_MODULES.iter().copied()) {
                    let mut c = Candidate::new(module);
                    c.kind = CompletionKind::Module;
                    c.detail = Some("standard library".to_owned());
                    push_candidate(c, usize::MAX, 0);
                }
                let spaces = queries::space(db, file, "").into_iter().flat_map(|all| all.below);
                for name in spaces {
                    let mut c = Candidate::new(name);
                    c.kind = CompletionKind::Module;
                    c.detail = Some("namespace".to_owned());
                    push_candidate(c, usize::MAX, 0);
                }
            }
        }
        items.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(a.candidate.label.cmp(&b.candidate.label))
        });
        Ok(items)
    }
}
