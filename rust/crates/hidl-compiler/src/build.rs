//! What `project.hor` says about how the project is made, and what it is made for.
pub use crate::chosen::{Data, Wrong, choose};
use crate::{
    File, Module,
    packages::{Manifest, Purpose, manifest::fields, parse_manifest},
};
use hidl_syntax::{NodeKind as N, ParseOptions, Span, parse};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct OptionSpec {
    pub default: Data,
    pub doc: String,
}
#[derive(Debug)]
pub struct Recipe {
    pub manifest: Manifest,
    pub options: BTreeMap<String, OptionSpec>,
    pub typing: String,
    pub allow_loose: Vec<String>,
}
/// What a program is made for. `@if(…)` asks about it.
#[derive(Debug, Clone)]
pub struct Target {
    pub os: String,
    pub arch: String,
    /// Made to be worked on, and not to be given away.
    pub debug: bool,
    pub options: BTreeMap<String, Data>,
}
impl Default for Target {
    /// This computer, or the browser this runs in.
    fn default() -> Self {
        let web = cfg!(target_family = "wasm");
        Self {
            os: if web { "web" } else { std::env::consts::OS }.into(),
            arch: std::env::consts::ARCH.into(),
            debug: true,
            options: BTreeMap::new(),
        }
    }
}
/// The `///` lines above the entry at `at`.
pub(crate) fn docs(src: &str, at: usize) -> String {
    let mut lines = src[..at]
        .lines()
        .rev()
        .skip_while(|s| s.trim().is_empty())
        .map_while(|line| line.trim().strip_prefix("///").map(str::trim))
        .collect::<Vec<_>>();
    lines.reverse();
    lines.join(" ")
}
fn invalid(path: &str, s: Span, msg: impl std::fmt::Display) -> String {
    format!("{path}:{}..{} C005 {msg}", s.start, s.end)
}
/// The names `target.os` has.
pub const OS: &[&str] = &["windows", "macos", "linux", "web", "android", "ios"];
/// The names `target.arch` has.
pub const PROCESSORS: &[&str] = &["x86_64", "aarch64", "wasm32"];
impl Recipe {
    /// Static metadata only. No evaluator is available during option discovery.
    pub fn read(input: Module<'_>) -> Result<Self, String> {
        Self::fields(input).map_err(|said| {
            // Somebody who reads it counts lines and not bytes.
            let place = said.strip_prefix(&format!("{}:", input.path));
            let line = place.and_then(|place| {
                let (span, why) = place.split_once(' ')?;
                let start = span.split_once("..")?.0.parse::<usize>().ok()?;
                let before = input.source.get(..start)?;
                let line = 1 + before.matches('\n').count();
                let column = 1 + before.rsplit('\n').next()?.chars().count();
                let (code, why) = why.split_once(' ')?;
                Some(format!(
                    "{}:{line}:{column}: error[{code}]: {why}",
                    input.path
                ))
            });
            line.unwrap_or(said)
        })
    }
    fn fields(input: Module<'_>) -> Result<Self, String> {
        let diagnostic = |e: crate::packages::ManifestError| {
            format!("{}:{}..{} {} {}", e.path, e.start, e.end, e.code, e.message)
        };
        let manifest = parse_manifest(input).map_err(diagnostic)?;
        let f = File {
            path: input.path.into(),
            source: input.source,
            ast: parse(input.source, ParseOptions::default()).ast,
            aliased: Default::default(),
        };
        let nodes = &f.ast.nodes;
        let root = &nodes[f.ast.root].children;
        let project = root
            .iter()
            .map(|&i| &nodes[i])
            .find(|n| n.kind == N::Project)
            .unwrap();
        let props = fields(&f, *project.children.last().unwrap()).map_err(diagnostic)?;
        let text = |s: Span| s.text(f.source).unwrap();
        let typing = props
            .get("typing")
            .map_or("checked", |&i| text(nodes[i].span));
        if !matches!(typing, "loose" | "checked" | "strict") {
            return Err(invalid(
                input.path,
                project.span,
                "invalid value: expected loose, checked or strict",
            ));
        }
        let mut recipe = Self {
            manifest,
            typing: typing.into(),
            allow_loose: vec![],
            options: BTreeMap::new(),
        };
        if let Some(&i) = props.get("allow_loose") {
            if nodes[i].kind != N::List {
                return Err(invalid(
                    input.path,
                    nodes[i].span,
                    "invalid value: expected a list of namespaces",
                ));
            }
            for &j in &nodes[i].children {
                if !matches!(nodes[j].kind, N::Member | N::Name) {
                    return Err(invalid(
                        input.path,
                        nodes[j].span,
                        "invalid value: expected a namespace",
                    ));
                }
                recipe
                    .allow_loose
                    .push(crate::shapes::spelling(&f, nodes[j].span))
            }
        }
        if let Some(&i) = props.get("options") {
            if nodes[i].kind != N::Object {
                return Err(invalid(
                    input.path,
                    nodes[i].span,
                    "invalid value: expected an object of options",
                ));
            }
            let body = *nodes[i].children.last().unwrap();
            let options =
                fields(&f, body).map_err(|e| invalid(input.path, nodes[body].span, e.message))?;
            for &j in &nodes[body].children {
                let s = nodes[j].name.unwrap();
                let key = text(s);
                let id = options
                    .get(key)
                    .ok_or_else(|| invalid(input.path, s, "invalid value: expected an option name"))?;
                let default = Data::read(text(nodes[*id].span)).ok_or_else(|| {
                    invalid(input.path, nodes[*id].span, "invalid value: expected a number, text or a boolean as the default")
                })?;
                recipe.register(key, default, docs(f.source, s.start), s)?;
            }
        }
        if let Some(hook) = root
            .iter()
            .map(|&i| &nodes[i])
            .find(|n| n.kind == N::Function)
        {
            let why = "project.hor can't contain functions. Use `@if(…)` in a script for code that depends on an option or the platform";
            return Err(invalid(input.path, hook.name.unwrap_or(hook.span), why));
        }
        Ok(recipe)
    }
    fn register(
        &mut self,
        name: &str,
        default: Data,
        doc: String,
        span: Span,
    ) -> Result<(), String> {
        if self.options.contains_key(name)
            || !name.starts_with(|c: char| c == '_' || c.is_alphabetic())
            || !name.chars().all(|c| c == '_' || c.is_alphanumeric())
        {
            return Err(invalid(
                &self.manifest.path,
                span,
                format!("option '{name}' is invalid, reserved or a duplicate"),
            ));
        }
        self.options
            .insert(name.into(), OptionSpec { default, doc });
        Ok(())
    }
    /// `target` with the options of the project. `-D name=value` counts first, then the block for this purpose, and then
    /// what the project says of the option itself.
    pub fn target(&self, purpose: Purpose, overrides: &[String], target: Target) -> Result<Target, String> {
        self.with_options(&self.manifest.settings(purpose).options, overrides, target)
    }
    /// The same for a project that another one uses. Its `run` and `build` are for the work on itself, so its options
    /// have the values that stand beside them.
    pub fn target_of_dependency(&self, target: Target) -> Result<Target, String> {
        self.with_options(&[], &[], target)
    }
    fn with_options(&self, own: &[String], overrides: &[String], mut target: Target) -> Result<Target, String> {
        target.options = self
            .options
            .iter()
            .map(|(name, option)| (name.clone(), option.default.clone()))
            .collect();
        let mut seen = BTreeSet::new();
        for (is_own, said) in own.iter().map(|said| (true, said)).chain(overrides.iter().map(|said| (false, said))) {
            let (name, raw) = said
                .split_once('=')
                .ok_or_else(|| format!("C005 expected -D name=value, got {said}"))?;
            if !is_own && !seen.insert(name) {
                return Err(format!("C005 duplicate override {name}"));
            }
            let value = target.options.get_mut(name).ok_or_else(|| {
                format!(
                    "C005 unknown option {name}. Available: {:?}",
                    self.options.keys().collect::<Vec<_>>()
                )
            })?;
            let given = match value {
                Data::Text(_) => Some(Data::Text(raw.into())),
                Data::Float(_) => raw
                    .parse()
                    .ok()
                    .filter(|n: &f64| n.is_finite())
                    .map(Data::Float),
                _ => Data::read(raw).filter(|given| given.ty() == value.ty()),
            };
            *value = given.ok_or_else(|| format!("C005 expected {} for {name}", value.ty()))?;
        }
        Ok(target)
    }
    /// Refuses a name in `allow_loose` that no script of the project has.
    pub fn check_namespaces(&self, known: &BTreeSet<String>) -> Result<(), String> {
        match self.allow_loose.iter().find(|name| !known.contains(*name)) {
            Some(name) => Err(format!("C005 unknown loose namespace {name}")),
            None => Ok(()),
        }
    }
}
