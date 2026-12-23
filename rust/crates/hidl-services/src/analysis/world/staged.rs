//! The names there are while a project is built: in `@if(…)`, in `comptime if (…)` and after `target.` or `config.`
//! in other compile time code.
use super::documents::{Offer, Offers, Spot, row};
use super::*;

type Name = (&'static str, &'static str, &'static str);

const ROOTS: &[Name] = &[
    (
        "target",
        "the machine it is built for",
        "What the program is built for: `os`, `arch` and `has_jit`.",
    ),
    (
        "config",
        "options of project.hor",
        "The `options` of `project.hor`, or what `hidl build -D name=value` says.",
    ),
    (
        "debug",
        "bool",
        "Whether it is built with the profile `debug`.",
    ),
    (
        "profile",
        "how it is built",
        "The profile it is built with, by its `name`.",
    ),
];
const TARGET: &[Name] = &[
    (
        "os",
        "text",
        "The system: `windows`, `macos`, `linux`, `android`, `ios`, `web` or `wasi`.",
    ),
    (
        "arch",
        "text",
        "The processor: `x86_64`, `aarch64`, `wasm32`, `x86`, `arm` or `riscv64`.",
    ),
    (
        "has_jit",
        "bool",
        "Whether scripts can be made into machine code while the program runs. Not on iOS or the web.",
    ),
];
const SYSTEMS: &[&str] = &["windows", "macos", "linux", "android", "ios", "web", "wasi"];
const PROCESSORS: &[&str] = &["x86_64", "aarch64", "wasm32", "x86", "arm", "riscv64"];
const PROFILES: &[&str] = &["Debug", "Dev", "Release"];

impl Analysis {
    pub(in crate::analysis) fn staged_offers(
        &self,
        path: &str,
        byte: usize,
        start: usize,
    ) -> Option<Offers> {
        let file = self.source(path).ok()?;
        let db = &self.db;
        let ast = &queries::parse(db, file).ast;
        let spot = Spot::read(ast, start);
        let count = spot.tokens.len();
        let guard = |frame: &documents::Frame| {
            let words = spot.words(frame.header.clone());
            frame.opener == b'('
                && matches!(
                    words.as_slice(),
                    [.., "@", "if"] | [.., "comptime", "if"] | ["@if"]
                )
        };
        let inside = spot.frames.iter().any(guard);
        let mut staged = inside || spot.entry().contains(&"comptime");
        staged |= spot
            .frames
            .iter()
            .any(|frame| spot.words(frame.header.clone()).contains(&"comptime"));
        if !staged {
            return None;
        }
        let words = spot.words(count.saturating_sub(4)..count);
        let names = |names: &[Name], kind: CompletionKind| {
            names
                .iter()
                .map(|&(name, detail, doc)| row(name, kind, detail, doc))
                .collect::<Vec<_>>()
        };
        let texts = |names: &[&str]| {
            names
                .iter()
                .map(|&name| {
                    row(name, CompletionKind::Constant, "", "").inserts(format!("\"{name}\""))
                })
                .collect()
        };
        let model = queries::resolve(db, file);
        let shadowed = |name: &str| model.visible(byte).contains_key(name);
        let offers = match words.as_slice() {
            [.., "target", "."] if !shadowed("target") => names(TARGET, CompletionKind::Field),
            [.., "profile", "."] if !shadowed("profile") => names(
                &[("name", "text", "`Debug`, `Dev` or `Release`.")],
                CompletionKind::Field,
            ),
            [.., "config", "."] if !shadowed("config") => self.options(path),
            [.., "."] => return None,
            [.., "os", "==" | "!="] => texts(SYSTEMS),
            [.., "arch", "==" | "!="] => texts(PROCESSORS),
            [.., "profile", ".", "name", "==" | "!="] | [.., ".", "name", "==" | "!="] => {
                texts(PROFILES)
            }
            _ if inside => names(ROOTS, CompletionKind::Constant),
            _ => return None,
        };
        Some(Offers {
            start,
            end: byte,
            offers,
        })
    }

    /// The options of the project a file belongs to, with what `project.hor` says about them.
    fn options(&self, path: &str) -> Vec<Offer> {
        let (db, workspace) = (&self.db, self.workspace);
        let root = queries::package_root(db, workspace, path);
        let manifest = if root.is_empty() {
            "project.hor".to_owned()
        } else {
            format!("{root}/project.hor")
        };
        let Some(&file) = workspace.files(db).get(&manifest) else {
            return Vec::new();
        };
        let ast = &queries::parse(db, file).ast;
        let below = |id: NodeId| ast.nodes[id].children.iter().copied();
        let project = below(ast.root).filter(|&id| ast.nodes[id].kind == N::Project);
        let options = project
            .flat_map(below)
            .flat_map(below)
            .filter(|&id| name(ast, id) == Some("options"));
        let bodies = options.flat_map(below).flat_map(below);
        let rows = bodies.flat_map(below).filter_map(|id| {
            let span = ast.nodes[id].name?;
            let (comment, value) = semantic::declared(db, file, span);
            let kind = match value.as_deref() {
                Some("true" | "false") => "bool",
                Some(text) if text.starts_with('"') => "text",
                Some(text) if text.contains('.') => "float",
                _ => "int",
            };
            let value = value.map(|value| format!("Default: `{value}`"));
            let doc: Vec<_> = comment.into_iter().chain(value).collect();
            let mut row = row(
                span.text(ast.source())?,
                CompletionKind::Constant,
                kind,
                &doc.join("\n\n"),
            );
            row.definition = Some(queries::location(db, file, span));
            Some(row)
        });
        rows.collect()
    }
}
