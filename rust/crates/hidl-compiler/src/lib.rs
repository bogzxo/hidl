#![doc = include_str!("../../../../docs/agent/language/resolution.md")]
mod absent;
pub mod aliases;
mod arguments;
pub(crate) mod bases;
#[doc = include_str!("../../../../docs/agent/language/build.md")]
pub mod build;
pub mod bytecode;
pub use bytecode::{
    CompileOutput, Profile, Program, compile, compile_report, compile_report_resolved,
    compile_resolved, emit, try_compile,
};
mod chosen;
pub mod conditions;
pub mod environments;
mod fits;
pub mod gameplay;
mod graph;
pub mod inspector;
pub mod isolation;
pub mod layouts;
pub mod library;
pub mod limits;
pub mod made_up;
mod many;
pub mod markers;
pub mod mir;
pub mod movement;
mod names;
pub use names::{asked, field_for, habit};
pub use names::part_elsewhere;
pub mod narrow;
mod nulls;
mod scopes;
pub use scopes::FileScope;
#[doc = include_str!("../../../../docs/agent/language/packages.md")]
pub mod packages;
mod parsed;
pub mod perf;
pub mod phases;
mod room;
#[doc = include_str!("../../../../docs/agent/language/shapes.md")]
pub mod shapes;
pub mod tests;
pub mod tiles;
pub mod types;
pub use hidl_syntax::{Applicability, Severity};
pub use types::{TypeReport, TypeSeverity, TypingMode};
mod walk;
pub mod world;

use hidl_syntax::{Ast, NodeId, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Copy, Clone)]
pub struct Module<'a> {
    pub path: &'a str,
    pub source: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct File<'a> {
    pub path: String,
    pub source: &'a str,
    pub ast: std::sync::Arc<Ast>,
    /// What the type aliases in it stand for, once all names are known.
    pub aliased: aliases::Aliased,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub file: usize,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub edits: Vec<(Site, String)>,
    pub applicability: Applicability,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub site: Site,
    pub message: String,
    pub related: Vec<Site>,
    pub suggestion: Option<String>,
    pub severity: Severity,
    pub related_messages: Vec<(Site, String)>,
    pub help: Option<String>,
    pub fixes: Vec<Fix>,
    pub cost: Option<String>,
    pub hot: bool,
}

impl Diagnostic {
    /// The message, and with it the name that was probably meant.
    pub fn told(&self) -> String {
        told(&self.message, self.suggestion.as_deref())
    }

    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fixes.push(fix);
        self
    }

    /// The whole source this is about is to be written as `new`.
    pub(crate) fn instead(self, new: String) -> Self {
        let site = self.site;
        self.with_fix(Fix {
            title: format!("Write `{new}`"),
            edits: vec![(site, new)],
            applicability: Applicability::MachineApplicable,
        })
    }

    pub fn with_cost(mut self, cost: impl Into<String>) -> Self {
        self.cost = Some(cost.into());
        self
    }

    pub fn mark_hot(mut self) -> Self {
        self.hot = true;
        self
    }

    pub fn with_related_msg(mut self, site: Site, msg: impl Into<String>) -> Self {
        self.related.push(site);
        self.related_messages.push((site, msg.into()));
        self
    }
}

/// What is told where somebody keeps what a call of `function` gives, and that is nothing.
pub(crate) fn nothing(function: &str) -> String {
    format!(
        "`{function}` gives nothing back, so there is no value here. A function gives what stands behind its `return`, and the type of that \
         stands behind the brackets, as in `func {function}(): int`."
    )
}

/// `message`, with the name that was probably meant unless the message has it. Code such as a missing `;` is no name.
pub fn told(message: &str, suggestion: Option<&str>) -> String {
    let Some(new) = suggestion else {
        return message.to_owned();
    };
    let name = new.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && new
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'));
    if !name || message.contains(&format!("'{new}'")) || message.contains(&format!("`{new}`")) {
        return message.to_owned();
    }
    let end = if message.ends_with(['.', '?', '!']) {
        ""
    } else {
        "."
    };
    format!("{message}{end} Did you mean '{new}'?")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot {
    pub frame: usize,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Global(Slot),
    Local(usize),
    Capture(usize),
    Builtin(&'static str),
    /// The name stands for itself, as the tag in `world.query(coin)`.
    Word,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Reference {
    pub site: Site,
    pub node: NodeId,
    pub frame: usize,
    pub access: Access,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub name: String,
    pub site: Site,
    pub node: NodeId,
    pub exported: bool,
    pub captured: bool,
    /// Allocate a fresh cell for each iteration if this binding escapes.
    pub per_iteration: bool,
    /// It is a type. A variable of the same name, as in `let text: text = ""`, stands in nobody's way.
    pub is_type: bool,
    /// A class has it from one it builds on, whose file `site` names.
    pub inherited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub origin: Slot,
    /// Location in the immediate parent, forwarded through intervening closures.
    pub source: Access,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub file: usize,
    pub owner: NodeId,
    pub parent: Option<usize>,
    pub slots: Vec<Binding>,
    pub captures: Vec<Capture>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Import {
    pub site: Site,
    pub target: usize,
    pub selections: Vec<(Span, Slot)>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Resolution<'a> {
    /// Complete file-level lookup after precedence, visibility and ambiguity checks.
    pub file_scopes: Vec<FileScope>,
    /// Present only for manifest-driven package resolution.
    pub project: Option<packages::Project>,
    /// The same of scripts that have namespaces and no package.
    pub(crate) scripts: Option<packages::Project>,
    pub files: Vec<File<'a>>,
    pub frames: Vec<Frame>,
    pub imports: Vec<Import>,
    /// Dependency-first strongly connected components, then path order within a component.
    pub groups: Vec<Vec<usize>>,
    pub references: Vec<Reference>,
    pub errors: Vec<Diagnostic>,
    /// Syntax requiring a later package, member, staging or type pass.
    pub deferred: Vec<Site>,
    /// Host effect names given to [`resolve_with_effects`]. A host declaration
    /// wins over a standard-library alias of the same name.
    pub(crate) effects: Vec<&'static str>,
    /// Set when this is about one file of a project.
    pub(crate) part: Option<Part>,
    /// What [`fits`] has to say about it, once somebody asked.
    pub(crate) fits: std::sync::OnceLock<(Vec<Diagnostic>, fits::Answers)>,
}

/// One file of a project, with the others that had to be read to understand it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub file: usize,
    /// Resolved as well, from their beginning to their end.
    pub read: BTreeSet<usize>,
    /// Those, and the files with the declarations they refer to.
    pub seen: BTreeSet<usize>,
}

/// Names that reach a `core.<name>` standard-library module when no declaration
/// shadows them. `std` (the `core` root), `print` and `println` are aliases too,
/// but not modules.
pub const STD_MODULES: &[&str] = &[
    "math", "json", "hor", "hidl", "toml", "csv", "archive", "compress", "net", "http", "fs",
    "path", "regex", "crypto", "time", "env", "process", "ffi", "log", "random",
];

impl Resolution<'_> {
    /// Whether this is about all files, and not about one and what it can use.
    pub fn is_whole(&self) -> bool {
        self.part.is_none()
    }
    pub fn binding(&self, slot: Slot) -> &Binding {
        &self.frames[slot.frame].slots[slot.index]
    }
    /// Follow a lexical reference to its declaration, across files or closures.
    pub fn target(&self, r: &Reference) -> Option<Slot> {
        match r.access {
            Access::Builtin(_) | Access::Word => None,
            Access::Global(s) => Some(s),
            Access::Local(index) => Some(Slot {
                frame: r.frame,
                index,
            }),
            Access::Capture(i) => Some(self.frames[r.frame].captures[i].origin),
        }
    }
}

type Scope = BTreeMap<String, Slot>;

impl Frame {
    fn new(file: usize, owner: NodeId, parent: Option<usize>) -> Self {
        Self {
            file,
            owner,
            parent,
            slots: vec![],
            captures: vec![],
        }
    }
}

impl Site {
    pub fn error(self, code: &'static str, message: impl Into<String>) -> Diagnostic {
        self.diagnostic(Severity::Error, code, message)
    }

    pub fn warning(self, code: &'static str, message: impl Into<String>) -> Diagnostic {
        self.diagnostic(Severity::Warning, code, message)
    }

    pub fn info(self, code: &'static str, message: impl Into<String>) -> Diagnostic {
        self.diagnostic(Severity::Info, code, message)
    }

    pub fn hint(self, code: &'static str, message: impl Into<String>) -> Diagnostic {
        self.diagnostic(Severity::Hint, code, message)
    }

    pub(crate) fn diagnostic(
        self,
        severity: Severity,
        code: &'static str,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic {
            code,
            site: self,
            message: message.into(),
            related: vec![],
            suggestion: None,
            severity,
            related_messages: vec![],
            help: None,
            fixes: vec![],
            cost: None,
            hot: false,
        }
    }
}

/// Resolve a closed set of standalone files. Paths are virtual and relative
/// to the root of the supplied set. No ambient dependencies are loaded.
pub fn resolve<'a>(modules: &[Module<'a>]) -> Resolution<'a> {
    resolve_cached(modules, |_| None)
}

/// Canonical import target using exactly the same escaping and root policy as C2.
pub fn import_path(from: &str, quoted: &str) -> Option<String> {
    graph::canonical(from, &graph::decode(quoted)?)
}

/// Reuse compact C1 parses keyed by canonical path. A stale source is reparsed.
pub fn resolve_cached<'a, 'p>(
    modules: &[Module<'a>],
    lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
) -> Resolution<'a> {
    resolve_inner(modules, lookup, &[])
}

/// Host declarations visible to this runtime module graph only. Installation
/// remains a separate VM capability check.
pub fn resolve_with_effects<'a>(
    modules: &[Module<'a>],
    effects: &[&'static str],
) -> Resolution<'a> {
    resolve_inner(modules, |_| None, effects)
}
fn resolve_inner<'a, 'p>(
    modules: &[Module<'a>],
    lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
    effects: &[&'static str],
) -> Resolution<'a> {
    let mut input: Vec<_> = modules
        .iter()
        .map(|m| (graph::canonical("", m.path), m.path, m.source))
        .collect();
    for ours in packages::written::ALL.into_iter().filter(|ours| ours.is_wanted(modules.iter().map(|m| m.source))) {
        input.push((Some(ours.beside.into()), ours.beside, ours.library.script.source));
    }
    let (mut out, globals, ids) = prepare(input, lookup);
    let (imports, scopes) = graph::link(&out.files, &ids, &globals, &out.frames, &mut out.errors);
    out.effects = effects.to_vec();
    let names = |f: &File<'_>| {
        let mut nodes = f.ast.nodes[f.ast.root].children.iter();
        nodes.any(|&id| f.ast.nodes[id].kind == hidl_syntax::NodeKind::Namespace)
    };
    if out.files.iter().any(names) {
        return packages::Linked::scripts(out, globals, (imports, scopes));
    }
    out.imports = imports;
    out.groups = graph::order(out.files.len(), &out.imports);
    walk::resolve_files(&mut out, scopes, effects);
    finish(out)
}

fn prepare<'a, 'p>(
    mut modules: Vec<(Option<String>, &str, &'a str)>,
    lookup: impl Fn(&str) -> Option<&'p hidl_syntax::ParseResult>,
) -> (Resolution<'a>, Vec<Scope>, BTreeMap<String, usize>) {
    modules.sort_unstable();
    let given = modules.iter().map(|(path, raw, source)| {
        let known = lookup(path.as_deref().unwrap_or(raw))?;
        let same =
            known.ast.source() == *source && !known.ast.tokens.iter().any(|t| t.kind.is_trivia());
        same.then(|| known.clone())
    });
    let given: Vec<Option<hidl_syntax::ParseResult>> = given.collect();
    let missing: Vec<_> = modules
        .iter()
        .zip(&given)
        .filter(|(_, given)| given.is_none())
        .map(|(module, _)| module.2)
        .collect();
    let mut read = phases::timed("parse", || parsed::all(&missing)).into_iter();
    let mut parses = given.into_iter();
    let mut files = vec![];
    let mut errors = vec![];
    let mut ids = BTreeMap::new();
    for (path, raw, source) in modules {
        let file = files.len();
        let site = Site {
            file,
            span: Span::default(),
        };
        let path = if let Some(path) = path {
            if let Some(&prev) = ids.get(&path) {
                let mut error = site.error("R003", format!("Duplicate module {path}"));
                error.related.push(Site { file: prev, ..site });
                errors.push(error);
            } else {
                ids.insert(path.clone(), file);
            }
            path
        } else {
            errors.push(site.error("R001", "Expected a file path inside the script root"));
            raw.to_string()
        };
        let Some(parsed) = parses.next().flatten().or_else(|| read.next()) else {
            unreachable!("every file was read")
        };
        errors.extend(parsed.errors.into_iter().map(|d| {
            Diagnostic {
                code: d.code,
                fixes: (d.fix().into_iter())
                    .map(|(title, text)| Fix {
                        title,
                        edits: vec![(Site { file, span: d.span }, text.into())],
                        applicability: Applicability::MachineApplicable,
                    })
                    .collect(),
                site: Site { file, span: d.span },
                related: d.related().map(|span| Site { file, span }).collect(),
                message: d.message,
                suggestion: d.insert.filter(|text| !text.is_empty()).map(str::to_owned),
                severity: d.severity,
                related_messages: vec![],
                help: None,
                cost: None,
                hot: false,
            }
        }));
        files.push(File {
            path,
            source,
            ast: parsed.ast,
            aliased: Default::default(),
        });
    }
    errors.extend(layouts::mistakes(files.iter().enumerate().map(|(file, f)| (file, f.source))));
    let mut frames: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, f)| Frame::new(i, f.ast.root, None))
        .collect();
    let mut globals = vec![];
    for (i, f) in files.iter().enumerate() {
        globals.push(names::globals(i, f, &mut frames[i], &mut errors));
    }
    let out = Resolution {
        file_scopes: vec![FileScope::default(); files.len()],
        files,
        frames,
        errors,
        project: None,
        scripts: None,
        imports: vec![],
        groups: vec![],
        references: vec![],
        deferred: vec![],
        effects: vec![],
        part: None,
        fits: Default::default(),
    };
    (out, globals, ids)
}

fn finish(mut out: Resolution<'_>) -> Resolution<'_> {
    let (errors, _) = aliases::settle(&mut out);
    out.errors.extend(errors);
    let errors = packages::sockets::not_allowed(&out);
    out.errors.extend(errors);
    sort(&mut out);
    out
}

fn sort(out: &mut Resolution<'_>) {
    out.references
        .sort_by_key(|r| (r.site.file, r.site.span.start));
    out.errors
        .sort_by_key(|e| (e.site.file, e.site.span.start, e.code));
    out.deferred.sort_by_key(|s| (s.file, s.span.start));
}
