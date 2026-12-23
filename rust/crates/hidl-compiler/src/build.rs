//! Static project metadata and deterministic VM-backed configuration.
use crate::{
    Evaluator, File, Module, Profile, graph,
    packages::{Manifest, manifest::fields, parse_manifest},
    stage::{Budget, Cache, Context, Data, Error, Output},
};
use hidl_syntax::{NodeKind as N, ParseOptions, Span, parse};
use std::collections::{BTreeMap, BTreeSet};

mod hook;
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
    hook: Option<hook::Hook>,
}
#[derive(Debug, Clone)]
pub struct Target {
    pub os: String,
    pub arch: String,
    pub has_jit: bool,
    pub profile: Profile,
}
impl Default for Target {
    fn default() -> Self {
        let os = std::env::consts::OS;
        Self {
            os: os.into(),
            arch: std::env::consts::ARCH.into(),
            has_jit: !matches!(os, "ios" | "unknown" | "wasi"),
            profile: Profile::Debug,
        }
    }
}
#[derive(Debug)]
pub struct Settings {
    pub context: Context,
    pub excluded: BTreeSet<String>,
    pub target: Target,
}
pub struct Request<'a> {
    pub target: Target,
    pub overrides: &'a [String],
    pub namespaces: &'a BTreeSet<String>,
    pub inputs: Context,
    pub budget: Budget,
}
impl Settings {
    pub fn excludes(&self, namespace: &str) -> bool {
        self.excluded.iter().any(|ns| {
            namespace == ns
                || namespace
                    .strip_prefix(ns)
                    .is_some_and(|s| s.starts_with('.'))
        })
    }
    pub fn expand(
        &self,
        cache: &mut Cache,
        vm: &mut impl Evaluator,
        input: Module<'_>,
        budget: Budget,
    ) -> Result<Output, Error> {
        cache.expand(vm, input, &self.context, budget)
    }
}
fn docs(src: &str, at: usize) -> String {
    let mut lines = src[..at]
        .lines()
        .rev()
        .skip_while(|s| s.trim().is_empty())
        .map_while(|line| line.trim().strip_prefix("///").map(str::trim))
        .collect::<Vec<_>>();
    lines.reverse();
    lines.join(" ")
}
fn scalar(raw: &str) -> Option<Data> {
    match raw {
        "true" => Some(Data::Bool(true)),
        "false" => Some(Data::Bool(false)),
        _ if raw.starts_with('"') => graph::decode(raw).map(Data::Text),
        _ if raw.contains(['.', 'e', 'E']) => raw
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| Data::F64(n.to_bits())),
        _ => raw.parse().ok().map(Data::Int),
    }
}
fn invalid(path: &str, s: Span, msg: impl std::fmt::Display) -> String {
    format!("{path}:{}..{} C005 {msg}", s.start, s.end)
}
const OS: &[&str] = &[
    "windows", "linux", "macos", "android", "ios", "web", "wasi", "unknown",
];
const ARCH: &[&str] = &["x86_64", "aarch64", "wasm32", "x86", "arm", "riscv64"];
impl Recipe {
    /// Static metadata only. No evaluator is available during option discovery.
    pub fn read(input: Module<'_>) -> Result<Self, String> {
        Self::fields(input).map_err(|said| {
            // Somebody who reads it counts lines and not bytes.
            let place = said.strip_prefix(&format!("{}:", input.path));
            let line = place.and_then(|place| {
                let (span, why) = place.split_once(' ')?;
                let start = span.split_once("..")?.0.parse::<usize>().ok()?;
                let line = 1 + input.source.get(..start)?.matches('\n').count();
                Some(format!("{}:{line}: {why}", input.path))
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
        for (key, &id) in &props {
            if !matches!(
                key.as_str(),
                "name"
                    | "namespace"
                    | "version"
                    | "entry"
                    | "typing"
                    | "allow_loose"
                    | "dependencies"
                    | "options"
                    | "entry_scene"
                    | "layers"
                    | "tags"
                    | "actions"
                    | "keep"
                    | "uses"
                    | "rust_plugins"
                    // What an editor keeps with the project, for its own windows.
                    | "authors"
                    | "icon"
                    | "profile"
                    | "timeline_ticks"
                    | "digest_every"
                    | "theme"
                    | "assets"
                    | "locales"
                    | "capabilities"
                    | "window"
            ) {
                return Err(invalid(
                    input.path,
                    nodes[id].span,
                    format!("unknown project field {key}"),
                ));
            }
        }
        let typing = props
            .get("typing")
            .map_or("loose", |&i| text(nodes[i].span));
        if !matches!(typing, "loose" | "checked" | "strict") {
            return Err(invalid(
                input.path,
                project.span,
                "expected loose, checked, or strict typing",
            ));
        }
        let mut recipe = Self {
            manifest,
            typing: typing.into(),
            allow_loose: vec![],
            options: BTreeMap::new(),
            hook: None,
        };
        if let Some(&i) = props.get("allow_loose") {
            if nodes[i].kind != N::List {
                return Err(invalid(
                    input.path,
                    nodes[i].span,
                    "expected a list of namespace references",
                ));
            }
            for &j in &nodes[i].children {
                if !matches!(nodes[j].kind, N::Member | N::Name) {
                    return Err(invalid(
                        input.path,
                        nodes[j].span,
                        "expected a namespace reference",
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
                    "expected an options object",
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
                    .ok_or_else(|| invalid(input.path, s, "expected an option identifier"))?;
                let default = scalar(text(nodes[*id].span)).ok_or_else(|| {
                    invalid(input.path, nodes[*id].span, "expected a scalar default")
                })?;
                recipe.register(key, default, docs(f.source, s.start), s)?;
            }
        }
        for &i in root {
            let n = &nodes[i];
            if n.kind == N::Function && n.name.map(text) == Some("build") {
                if recipe.hook.is_some() {
                    return Err(invalid(input.path, n.span, "duplicate build function"));
                }
                recipe.hook = Some(hook::read(&f, i, &mut recipe)?);
            }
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
        if matches!(name, "platform" | "arch" | "has")
            || self.options.contains_key(name)
            || !name.starts_with(|c: char| c == '_' || c.is_alphabetic())
            || !name.chars().all(|c| c == '_' || c.is_alphanumeric())
        {
            return Err(invalid(
                &self.manifest.path,
                span,
                format!("invalid, reserved or duplicate option '{name}'"),
            ));
        }
        self.options
            .insert(name.into(), OptionSpec { default, doc });
        Ok(())
    }
    pub fn configure(
        &self,
        cache: &mut Cache,
        vm: &mut impl Evaluator,
        request: Request<'_>,
    ) -> Result<Settings, String> {
        let Request {
            mut target,
            overrides,
            namespaces,
            mut inputs,
            budget,
        } = request;
        for ns in &self.allow_loose {
            if !namespaces.contains(ns) {
                return Err(format!("C005 unknown loose namespace {ns}"));
            }
        }
        let mut options: BTreeMap<_, _> = self
            .options
            .iter()
            .map(|(k, s)| (k.clone(), s.default.clone()))
            .collect();
        let mut seen = BTreeSet::new();
        for arg in overrides {
            let (k, raw) = arg
                .split_once('=')
                .ok_or_else(|| format!("C005 expected -D name=value, got {arg}"))?;
            if !seen.insert(k) {
                return Err(format!("C005 repeated override {k}"));
            }
            match k {
                "platform" if OS.contains(&raw) => {
                    target.os = raw.into();
                    target.has_jit = !matches!(raw, "ios" | "web" | "wasi" | "unknown");
                }
                "arch" if ARCH.contains(&raw) => target.arch = raw.into(),
                "arch" | "platform" => return Err(format!("C005 unsupported {k} {raw}")),
                _ => {
                    let default = options.get_mut(k).ok_or_else(|| {
                        format!(
                            "C005 unknown option {k}, available {:?}",
                            self.options.keys().collect::<Vec<_>>()
                        )
                    })?;
                    let expected = default.spelling().unwrap();
                    let value = match default {
                        Data::Text(_) => Some(Data::Text(raw.into())),
                        Data::F64(_) => raw
                            .parse::<f64>()
                            .ok()
                            .filter(|f| f.is_finite())
                            .map(|v| Data::F64(v.to_bits())),
                        _ => scalar(raw),
                    };
                    *default = value
                        .filter(|v| v.spelling() == Some(expected))
                        .ok_or_else(|| format!("C005 expected {expected} for {k}"))?;
                }
            }
        }
        if target.arch == "wasm32" {
            target.has_jit = false;
        }
        for &name in OS.iter().chain(ARCH) {
            inputs.values.insert(name.into(), Data::Text(name.into()));
        }
        inputs
            .values
            .insert("debug".into(), Data::Bool(target.profile == Profile::Debug));
        inputs.values.insert(
            "target".into(),
            Data::Object(vec![
                ("os".into(), Data::Text(target.os.clone())),
                ("arch".into(), Data::Text(target.arch.clone())),
                ("has_jit".into(), Data::Bool(target.has_jit)),
            ]),
        );
        inputs.values.insert(
            "profile".into(),
            Data::Object(vec![(
                "name".into(),
                Data::Text(format!("{:?}", target.profile)),
            )]),
        );
        inputs.values.insert(
            "config".into(),
            Data::Object(options.clone().into_iter().collect()),
        );
        let mut excluded = BTreeSet::new();
        if let Some(hook) = &self.hook {
            excluded = hook.run(cache, vm, &inputs, budget, namespaces, &mut options)?;
            inputs
                .values
                .insert("config".into(), Data::Object(options.into_iter().collect()));
        }
        Ok(Settings {
            target,
            context: inputs,
            excluded,
        })
    }
}
