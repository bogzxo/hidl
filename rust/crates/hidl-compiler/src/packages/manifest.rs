use super::*;
use hidl_syntax::{Node, ParseOptions, parse};
use super::{extension::LIBRARY, lints::{self, Lints}, written};
use hidl_syntax::TokenKind as K;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub path: String,
    /// Empty if the project doesn't say, and so is the namespace. A version that isn't there is 0.0.0. See
    /// [`Self::called`] and [`Self::missing`].
    pub name: String,
    pub namespace: String,
    pub version: [u32; 3],
    pub dependencies: BTreeMap<String, [u32; 3]>,
    /// Static reference and use site. Resolve the target after linking.
    pub entry: Option<(String, Span)>,
    /// `entry_scene: ".."`: the path of the scene a game starts with. Empty while there is none yet.
    pub entry_scene: Option<String>,
    pub build_hook: Option<Span>,
    pub typing: Option<crate::types::TypingMode>,
    pub lints: Lints,
    /// `uses: [..]`: the capabilities the program asks for. `None` leaves the
    /// choice to the host.
    pub uses: Option<Vec<String>>,
    /// `rust_plugins: [..]`: the plugin crates under `plugins/` the project needs.
    pub rust_plugins: Vec<String>,
    /// Of an extension of Hex, its settings with their types. [`extension::read`](super::extension::read) has the rest.
    pub extension: Option<BTreeMap<String, &'static str>>,
    /// Who made it, or the first of them.
    pub author: Option<String>,
    /// `save_folder: ".."`: where a game keeps what its players reach, whatever its name is by now.
    pub save_folder: Option<String>,
    pub loading: LoadingScreen,
    /// `simulate_ahead: true`: the next frame is simulated while the last one is rendered.
    pub simulate_ahead: bool,
    /// `fullscreen: true`: the window of a game starts in full screen.
    pub fullscreen: bool,
    /// Whether animated characters use soft motion. On by default.
    pub soft_body_motion: bool,
    fixed_update_budget_share: Option<u32>,
    /// `run: { .. }`: for playing, running and debugging.
    pub run: Settings,
    /// `build: { .. }`: for what is given away.
    pub build: Settings,
    /// The word `project`.
    word: Span,
    sites: BTreeMap<String, Span>,
    dependency_sites: BTreeMap<String, Span>,
}

/// What a game shows while it loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadingScreen {
    /// `loading_screen: false` leaves it out.
    pub is_shown: bool,
    /// `loading_image: ".."`: the path of an image in place of the mark of the engine.
    pub image: Option<String>,
    /// `loading_color: "#rrggbb"`: what is behind it.
    pub color: Option<[u8; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ManifestError {
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub code: &'static str,
    pub message: String,
}

pub(super) fn error(path: &str, span: Span, code: &'static str, message: impl Into<String>) -> ManifestError {
    ManifestError {
        path: path.to_owned(),
        start: span.start,
        end: span.end,
        code,
        message: message.into(),
    }
}

/// Whether others can name a package so behind `dependencies`. What a project is called is up to [`naming::wrong_name`].
fn valid_package(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b' '))
}

/// Whether every system takes this for a folder.
fn valid_folder(name: &str) -> bool {
    let ends = |c: char| c == ' ' || c == '.';
    let device = name.split('.').next().unwrap_or_default().trim_end();
    !name.is_empty()
        && name.chars().count() <= 120
        && !name.starts_with(ends)
        && !name.ends_with(ends)
        && !name.contains(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c))
        && !naming::is_device(device)
}

/// The braces of the first `project` of a file.
pub(super) fn project(f: &File<'_>) -> Option<NodeId> {
    let nodes = &f.ast.nodes;
    let mut all = nodes[f.ast.root].children.iter().map(|&id| &nodes[id]);
    all.find(|node| node.kind == N::Project)?.children.last().copied()
}

pub(crate) fn fields(
    f: &File<'_>,
    body: NodeId,
) -> Result<BTreeMap<String, NodeId>, ManifestError> {
    let mut out = BTreeMap::new();
    for &id in &f.ast.nodes[body].children {
        let n = &f.ast.nodes[id];
        let invalid = || {
            error(
                &f.path,
                n.span,
                "R001",
                "Expected a static project property",
            )
        };
        let key = n.name.ok_or_else(invalid)?;
        let raw = key.text(f.source).ok_or_else(invalid)?;
        let name = graph::decode(raw).unwrap_or_else(|| raw.to_owned());
        let value = *n.children.last().ok_or_else(invalid)?;
        if n.kind != N::Property || (n.children.len() > 1 && f.ast.nodes[n.children[0]].span != key)
        {
            return Err(invalid());
        }
        if out.insert(name.clone(), value).is_some() {
            return Err(error(
                &f.path,
                key,
                "R003",
                format!("Duplicate project property '{name}'"),
            ));
        }
    }
    Ok(out)
}

/// A static list of names, written bare (`[fs, net]`) or quoted.
fn names_list(f: &File<'_>, id: NodeId, what: &str) -> Result<Vec<String>, ManifestError> {
    let node = &f.ast.nodes[id];
    let invalid = |span: Span| {
        error(
            &f.path,
            span,
            "R001",
            format!("Expected a list of {what}"),
        )
    };
    if node.kind != N::List {
        return Err(invalid(node.span));
    }
    node.children
        .iter()
        .map(|&item| {
            let span = f.ast.nodes[item].span;
            let raw = span.text(f.source).ok_or_else(|| invalid(span))?;
            let name = graph::decode(raw).unwrap_or_else(|| raw.trim().to_owned());
            let valid = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
            if valid { Ok(name) } else { Err(invalid(span)) }
        })
        .collect()
}

fn version(f: &File<'_>, id: NodeId) -> Result<[u32; 3], ManifestError> {
    let span = f.ast.nodes[id].span;
    let invalid = || {
        error(
            &f.path,
            span,
            "R001",
            "A version must be three numbers without quotes: 0.1.0",
        )
    };
    if !matches!(f.ast.tokens_in(span),[t] if t.kind==K::Version) {
        return Err(invalid());
    }
    let mut parts = span.text(f.source).unwrap().split('.');
    let mut next = || {
        parts
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(invalid)
    };
    Ok([next()?, next()?, next()?])
}

/// What can stand in the braces of a `project`.
const FIELDS: [&str; 34] = [
    "name",
    "namespace",
    "version",
    "entry",
    "typing",
    "allow_loose",
    "dependencies",
    "options",
    "entry_scene",
    "lints",
    "layers",
    "tags",
    "actions",
    "keep",
    "uses",
    "rust_plugins",
    "save_folder",
    "loading_screen",
    "loading_image",
    "loading_color",
    "simulate_ahead",
    "fullscreen",
    "soft_body_motion",
    "fixed_update_budget_share",
    "run",
    "build",
    "extension",
    // What an editor keeps with the project, for its own windows.
    "authors",
    "icon",
    "theme",
    "assets",
    "locales",
    "capabilities",
    "window",
];

/// A field that is `true` or `false`. None if it isn't there.
fn switch(f: &File<'_>, props: &BTreeMap<String, NodeId>, field: &str) -> Result<Option<bool>, ManifestError> {
    let Some(&id) = props.get(field) else { return Ok(None) };
    let span = f.ast.nodes[id].span;
    match span.text(f.source) {
        Some("true") => Ok(Some(true)),
        Some("false") => Ok(Some(false)),
        _ => Err(error(&f.path, span, "R001", "Expected true or false")),
    }
}

/// The three fields for what a game shows while it loads.
fn loading_screen(f: &File<'_>, props: &BTreeMap<String, NodeId>) -> Result<LoadingScreen, ManifestError> {
    let value = |field: &str| props.get(field).map(|&id| f.ast.nodes[id].span);
    let wrong = |span, message: &str| error(&f.path, span, "R001", message);
    let text = |span: Span| {
        let text = span.text(f.source).filter(|_| matches!(f.ast.tokens_in(span), [token] if token.kind == K::String));
        text.and_then(graph::decode).filter(|text| !text.is_empty())
    };
    let is_shown = switch(f, props, "loading_screen")?.unwrap_or(true);
    let image = value("loading_image").map(|span| {
        let ends = |path: &str| [".png", ".jpg", ".jpeg", ".aseprite", ".ase"].iter().any(|end| path.to_ascii_lowercase().ends_with(end));
        let message = "Expected the path of a PNG, JPEG or Aseprite file in quotes, such as \"assets/loading.png\"";
        text(span).filter(|path| ends(path)).ok_or_else(|| wrong(span, message))
    });
    let color = value("loading_color").map(|span| {
        let read = |color: &str| {
            let digits = color.strip_prefix('#').filter(|digits| digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))?;
            let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
            Some([r, g, b])
        };
        text(span).and_then(|color| read(&color)).ok_or_else(|| wrong(span, "Expected a color in quotes, such as \"#101014\""))
    });
    Ok(LoadingScreen { is_shown, image: image.transpose()?, color: color.transpose()? })
}

/// The code of a field that isn't known, in the project itself or in `run`, `build` and `lints`.
pub const UNKNOWN_FIELD: &str = "C006";

/// A field of a `project.hor` that isn't known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownField {
    /// Its name behind that of its block, as `hidl_syntax::data::without_project_entry` takes them.
    pub path: Vec<String>,
    /// The field it was most likely meant to be.
    pub near: Option<&'static str>,
    /// The message of the check. Its place is the name.
    pub error: ManifestError,
}

/// All fields that aren't known, where [`parse_manifest`] stops at the first mistake. None if the syntax is wrong.
pub fn unknown_fields(input: Module<'_>) -> Vec<UnknownField> {
    let parsed = parse(input.source, ParseOptions::default());
    if !parsed.errors.is_empty() {
        return vec![];
    }
    let f = File { source: input.source, path: input.path.into(), ast: parsed.ast, aliased: Default::default() };
    let Some(body) = project(&f) else { return vec![] };
    let mut found = unknown_in(&f, body, None, &FIELDS);
    let inside = |block: &str| {
        let field = f.ast.nodes[body].children.iter().map(|&id| &f.ast.nodes[id]).find(|field| name_of(&f, field) == block)?;
        let value = f.ast.nodes.get(*field.children.last()?).filter(|value| value.kind == N::Object)?;
        value.children.last().copied()
    };
    if let Some(inner) = inside("lints") {
        found.extend(lints::unknown(&f, inner));
    }
    for (block, own) in [("run", &settings::RUN[..]), ("build", &settings::BUILD[..])] {
        if let Some(inner) = inside(block) {
            let mut fields = unknown_in(&f, inner, Some(block), own);
            // `debug` in `run` is known, and there is more to say about it.
            fields.retain(|one| !one.path.last().is_some_and(|name| settings::is_known(name)));
            found.extend(fields);
        }
    }
    found.sort_by_key(|one| one.error.start);
    found
}

/// The name of a field, without the quotes that it may have.
pub(super) fn name_of(f: &File<'_>, field: &Node) -> String {
    let raw = field.name.and_then(|name| name.text(f.source)).unwrap_or_default();
    graph::decode(raw).unwrap_or_else(|| raw.to_owned())
}

/// The fields of a project that had another name once, and the one they have now.
const RENAMED: [(&str, &str); 1] = [("states", "snapshots")];

/// The fields in `body` that aren't `known`. `block` is its name, if it isn't the project itself.
pub(super) fn unknown_in(f: &File<'_>, body: NodeId, block: Option<&str>, known: &[&'static str]) -> Vec<UnknownField> {
    let fields = f.ast.nodes[body].children.iter().map(|&id| &f.ast.nodes[id]);
    // One that is there already can't be meant.
    let there: Vec<_> = fields.clone().map(|field| name_of(f, field)).collect();
    let free = known.iter().copied().filter(|known| !there.iter().any(|name| name == known));
    let unknown = fields.filter_map(|field| {
        let (span, name) = (field.name?, name_of(f, field));
        if known.contains(&name.as_str()) {
            return None;
        }
        let what = block.map_or("A project".to_owned(), |block| format!("`{block}`"));
        let renamed = RENAMED.iter().find(|(old, new)| *old == name && free.clone().any(|known| known == *new));
        let (near, hint) = match renamed {
            Some((_, new)) => (Some(*new), format!(". Use '{new}'")),
            None => (hidl_syntax::layouts::nearest(&name, free.clone()), hidl_syntax::layouts::hint(&name, free.clone())),
        };
        let error = error(&f.path, span, UNKNOWN_FIELD, format!("{what} has no field '{name}'{hint}"));
        let path = block.map(str::to_owned).into_iter().chain([name]).collect();
        Some(UnknownField { path, near, error })
    });
    unknown.collect()
}

impl Manifest {
    /// Share of the real frame interval available for fixed ticks. Zero disables the time limit.
    pub fn fixed_update_budget_share(&self) -> Option<f32> {
        self.fixed_update_budget_share.map(f32::from_bits)
    }

    /// What the block for this purpose says.
    pub fn settings(&self, purpose: Purpose) -> &Settings {
        match purpose {
            Purpose::Run => &self.run,
            Purpose::Build => &self.build,
        }
    }

    /// Its name, or the one that stands for it where every project has one, as in the paths of its scripts.
    pub fn called(&self) -> &str {
        if self.name.is_empty() { UNNAMED } else { &self.name }
    }

    /// Says so if the project has no `field`, for whoever can't do without its `name`, its `namespace` or its `version`.
    /// One that is only checked and started needs none of them.
    pub fn missing(&self, field: &str) -> Option<ManifestError> {
        let needed = [
            ("name", "The project requires a name: `name: \"Shop\",`"),
            ("namespace", "The project requires a namespace: `namespace: Shop,`. All its files start with it"),
            ("version", "The project requires a version: `version: 0.1.0,`"),
        ];
        let (_, says) = needed.into_iter().find(|(key, _)| *key == field && !self.sites.contains_key(field))?;
        Some(error(&self.path, self.word, "R001", says))
    }
}

const UNNAMED: &str = "project";

/// How much scripts say about their types if they are linked together, which is what the project says that none of the
/// others uses. A dependency has no say in it.
pub fn typing_of<'a>(manifests: impl Iterator<Item = &'a Manifest> + Clone) -> TypingMode {
    let first = manifests.clone().find(|manifest| manifest.name != LIBRARY.name && written::named(&manifest.name).is_none());
    first.map_or_else(TypingMode::default, |manifest| typing_in(manifest, manifests))
}

/// The same for one of several projects that are open together and may have nothing to do with each other.
pub fn typing_in<'a>(manifest: &'a Manifest, all: impl Iterator<Item = &'a Manifest> + Clone) -> TypingMode {
    let mut started = manifest;
    let mut seen = BTreeSet::from([&manifest.name]);
    while let Some(user) = all.clone().find(|one| one.dependencies.contains_key(&started.name) && !seen.contains(&one.name)) {
        seen.insert(&user.name);
        started = user;
    }
    started.typing.unwrap_or_default()
}

/// A `project.hor` in which nothing is a project, with what stands there instead.
pub(super) fn no_block(f: &File<'_>) -> ManifestError {
    let first = f.ast.nodes[f.ast.root].children.first();
    let span = first.map_or(Span::default(), |&first| f.ast.nodes[first].span);
    error(&f.path, span, "R001", "project.hor must contain one block: 'project { name: \"Game\", namespace: Game, version: 0.1.0 }'")
}

/// Read static metadata. Build functions never run during resolution. Only what is there can be wrong, and
/// [`Manifest::missing`] has the rest.
pub fn parse_manifest(input: Module<'_>) -> Result<Manifest, ManifestError> {
    let parsed = parse(input.source, ParseOptions::default());
    if let Some(e) = parsed.errors.first() {
        return Err(error(input.path, e.span, e.code, &e.message));
    }
    let f = File {
        source: input.source,
        path: input.path.into(),
        ast: parsed.ast,
        aliased: Default::default(),
    };
    let nodes = &f.ast.nodes;
    let mut blocks = nodes[f.ast.root]
        .children
        .iter()
        .map(|&id| &nodes[id])
        .filter(|n| n.kind == N::Project);
    let block = blocks
        .next()
        .ok_or_else(|| no_block(&f))?;
    if let Some(n) = blocks.next() {
        return Err(error(input.path, n.span, "R003", "Duplicate project block"));
    }
    let props = fields(&f, *block.children.last().unwrap())?;
    let mut unknown = unknown_in(&f, *block.children.last().unwrap(), None, &FIELDS);
    if unknown.len() > 1 {
        // All of them are told at once, or somebody takes one out and hears of the next.
        let names: Vec<_> = unknown.iter().map(|one| format!("'{}'", one.path[0])).collect();
        let (last, rest) = names.split_last().unwrap();
        unknown[0].error.message = format!("Unknown project fields {} and {last}", rest.join(", "));
    }
    if let Some(first) = unknown.into_iter().next() {
        return Err(first.error);
    }
    let name = props.get("name").map(|&id| {
        let span = nodes[id].span;
        let text = span.text(f.source).filter(|_| matches!(f.ast.tokens_in(span),[t] if t.kind==K::String));
        let name = text.and_then(graph::decode).ok_or_else(|| "Expected a string literal, such as `\"Ada's Yard\"`".to_owned());
        let name = name.and_then(|name| naming::wrong_name(&name).map_or(Ok(name), Err));
        name.map_err(|why| error(input.path, span, "R001", why))
    });
    let name = name.transpose()?.unwrap_or_default();
    let namespace = props.get("namespace").map(|&id| {
        let span = nodes[id].span;
        let tokens = f.ast.tokens_in(span);
        let is_path = tokens.iter().enumerate().all(|(i, t)| match i % 2 {
            0 => t.kind == K::Word,
            _ => t.span.text(f.source) == Some("."),
        });
        match is_path && !tokens.len().is_multiple_of(2) {
            true => Ok(shapes::spelling(&f, span)),
            false => Err(error(input.path, span, "R001", "Expected a root namespace")),
        }
    });
    let namespace = namespace.transpose()?.unwrap_or_default();
    let own_version = props.get("version").map(|&id| version(&f, id)).transpose()?.unwrap_or_default();
    let mut dependencies = BTreeMap::new();
    let mut dependency_sites = BTreeMap::new();
    if let Some(&id) = props.get("dependencies") {
        let n = &nodes[id];
        if n.kind != N::Object {
            return Err(error(
                input.path,
                n.span,
                "R001",
                "Expected a dependency object",
            ));
        }
        for (key, id) in fields(&f, *n.children.last().unwrap())? {
            let span = nodes[id].span;
            let why = match valid_package(&key) {
                _ if key == name => "A project can't depend on itself".to_owned(),
                true => String::new(),
                false => format!("Invalid package name '{key}'. Package names start with a letter or digit and contain only a-z, A-Z, 0-9, spaces, - and _"),
            };
            if !why.is_empty() {
                return Err(error(input.path, span, "R001", why));
            }
            dependency_sites.insert(key.clone(), span);
            dependencies.insert(key, version(&f, id)?);
        }
    }
    let extension = super::extension::read(input)?;
    let extension = extension.map(|it| it.settings.into_iter().map(|one| (one.name, one.kind.ty())).collect());
    if extension.is_some() {
        dependency_sites.insert(LIBRARY.name.to_owned(), nodes[props["extension"]].span);
        dependencies.insert(LIBRARY.name.to_owned(), LIBRARY.version);
    }
    let entry = if let Some(&id) = props.get("entry") {
        let span = nodes[id].span;
        let ts = f.ast.tokens_in(span);
        if ts.len() < 3
            || ts.len().is_multiple_of(2)
            || !ts.iter().enumerate().all(|(i, t)| {
                if i % 2 == 0 {
                    t.kind == K::Word
                } else {
                    t.span.text(f.source) == Some(".")
                }
            })
        {
            return Err(error(
                input.path,
                span,
                "T007",
                "Expected a qualified function reference for entry",
            ));
        }
        Some((shapes::spelling(&f, span), span))
    } else {
        None
    };
    let typing = if let Some(&id) = props.get("typing") {
        let span = nodes[id].span;
        let raw = span.text(f.source).unwrap_or("");
        let word = graph::decode(raw).unwrap_or_else(|| raw.trim().to_owned());
        let parsed = crate::types::TypingMode::parse(&word).ok_or_else(|| {
            error(
                input.path,
                span,
                "R001",
                format!("'typing' must be loose, checked or strict, not '{word}'"),
            )
        })?;
        Some(parsed)
    } else {
        None
    };
    let lints = props.get("lints").map(|&id| lints::read(&f, id)).transpose()?.unwrap_or_default();
    let uses = props
        .get("uses")
        .map(|&id| names_list(&f, id, "capability"))
        .transpose()?;
    let rust_plugins = props
        .get("rust_plugins")
        .map(|&id| names_list(&f, id, "plugin"))
        .transpose()?
        .unwrap_or_default();
    let author = props.get("authors").and_then(|&id| {
        let mut texts = f.ast.tokens_in(nodes[id].span).iter().filter(|t| t.kind == K::String);
        graph::decode(texts.next()?.span.text(f.source)?)
    });
    let save_folder = props.get("save_folder").map(|&id| {
        let span = nodes[id].span;
        let text = span.text(f.source).filter(|_| matches!(f.ast.tokens_in(span), [t] if t.kind == K::String));
        text.and_then(graph::decode).filter(|name| valid_folder(name)).ok_or_else(|| {
            let message = "Expected a folder name that is valid on all systems, such as \"coin-run\"";
            error(input.path, span, "R001", message)
        })
    });
    let save_folder = save_folder.transpose()?;
    let loading = loading_screen(&f, &props)?;
    let simulate_ahead = switch(&f, &props, "simulate_ahead")?.unwrap_or(false);
    let fullscreen = switch(&f, &props, "fullscreen")?.unwrap_or(false);
    let soft_body_motion = switch(&f, &props, "soft_body_motion")?.unwrap_or(true);
    let fixed_update_budget_share = props.get("fixed_update_budget_share").map(|&id| {
        let span = nodes[id].span;
        span.text(f.source)
            .and_then(|text| text.parse::<f32>().ok())
            .filter(|value| (0.0..=1.0).contains(value))
            .map(|value| (value + 0.0).to_bits())
            .ok_or_else(|| error(input.path, span, "R001", "Expected a share from 0 to 1"))
    }).transpose()?;
    let entry_scene = props.get("entry_scene").map(|&id| {
        let span = nodes[id].span;
        let text = span.text(f.source).filter(|_| matches!(f.ast.tokens_in(span), [t] if t.kind == K::String));
        text.and_then(graph::decode).ok_or_else(|| {
            let message = "Expected a scene path in quotes, such as \"scenes/Main.scene.hor\"";
            error(input.path, span, "R001", message)
        })
    });
    let entry_scene = entry_scene.transpose()?;
    if let Some(&id) = props.get("actions")
        && let Some((span, message)) = super::actions::read(&f, id).1
    {
        return Err(error(input.path, span, "R001", message));
    }
    let [run, build] = settings::read(&f, &props)?;
    let build_hook = nodes[f.ast.root]
        .children
        .iter()
        .map(|&id| &nodes[id])
        .find(|n| n.kind == N::Function && n.name.and_then(|s| s.text(f.source)) == Some("build"))
        .map(|n| n.span);
    Ok(Manifest {
        entry,
        entry_scene,
        build_hook,
        typing,
        lints,
        uses,
        rust_plugins,
        extension,
        author,
        save_folder,
        loading,
        simulate_ahead,
        fullscreen,
        soft_body_motion,
        fixed_update_budget_share,
        run,
        build,
        path: f.path.clone(),
        name,
        namespace,
        version: own_version,
        dependencies,
        dependency_sites,
        word: Span { end: block.span.start + "project".len(), ..block.span },
        sites: props.into_iter().map(|(k, v)| (k, nodes[v].span)).collect(),
    })
}

type Inputs<'a> = Vec<(Option<String>, &'a str, &'a str)>;
pub(super) fn collect<'a>(
    inputs: &[Package<'_, 'a>],
) -> Result<(BTreeMap<String, Manifest>, Inputs<'a>), Vec<ManifestError>> {
    let mut modules = vec![];
    let mut errors = vec![];
    let mut manifests = BTreeMap::new();
    let mut roots = BTreeMap::new();
    // Who gives it along himself, as an editor does that shows it, has the same one.
    let is_there = |input: &Package<'_, 'a>| input.manifest.source == LIBRARY.manifest.source;
    let library = Package { manifest: LIBRARY.manifest, modules: &[LIBRARY.script] };
    let wanted = inputs.iter().any(|input| super::extension::is_one(input.manifest.source)) && !inputs.iter().any(is_there);
    let sources = || inputs.iter().flat_map(|input| input.modules).map(|module| module.source);
    let named = written::ALL.into_iter().filter(|ours| ours.is_wanted(sources()));
    // A project with this name has its own.
    let is_taken = |name: &str| inputs.iter().any(|input| parse_manifest(input.manifest).is_ok_and(|m| m.called() == name || m.namespace == name));
    let written: Vec<_> = named.filter(|ours| !is_taken(ours.name())).map(|ours| (ours.library.manifest, [ours.library.script])).collect();
    let written: Vec<_> = written.iter().map(|(manifest, modules)| Package { manifest: *manifest, modules }).collect();
    let mut inputs = inputs
        .iter()
        .chain(wanted.then_some(&library))
        .chain(&written)
        .collect::<Vec<_>>();
    inputs.sort_by_key(|p| (p.manifest.path, p.manifest.source));
    for input in inputs {
        match parse_manifest(input.manifest) {
            Err(e) => errors.push(e),
            Ok(mut m) => {
                // Only one can do without a name, since nobody can use it.
                if m.name.is_empty() && manifests.values().any(|other: &Manifest| other.missing("name").is_some()) {
                    errors.extend(m.missing("name"));
                    continue;
                }
                m.name = m.called().to_owned();
                if manifests.contains_key(&m.name) {
                    errors.push(error(
                        &m.path,
                        m.sites.get("name").copied().unwrap_or(m.word),
                        "R003",
                        format!("Duplicate package '{}'", m.name),
                    ));
                    continue;
                }
                for module in input.modules {
                    let path = graph::canonical("", module.path).map(|s| format!("{}/{s}", m.name));
                    modules.push((path, module.path, module.source));
                }
                if !m.namespace.is_empty() {
                    roots.insert(m.namespace.clone(), m.name.clone());
                }
                manifests.insert(m.name.clone(), m);
            }
        }
    }
    for m in manifests.values() {
        for prefix in ancestors(&m.namespace) {
            if let Some(other) = roots.get(prefix)
                && other != &m.name
            {
                errors.push(error(
                    &m.path,
                    m.sites["namespace"],
                    "R003",
                    format!("Namespace overlaps package '{other}'"),
                ));
            }
        }
        for (name, wanted) in &m.dependencies {
            if manifests.get(name).map(|m| m.version) != Some(*wanted) {
                errors.push(error(
                    &m.path,
                    m.dependency_sites[name],
                    "R001",
                    format!(
                        "Missing dependency '{name}' at {}.{}.{}",
                        wanted[0], wanted[1], wanted[2]
                    ),
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok((manifests, modules))
    } else {
        errors.sort();
        Err(errors)
    }
}
