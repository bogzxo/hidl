use super::*;
use hidl_compiler::{
    Profile,
    packages::{Code, Purpose, Settings, lints, parse_manifest},
    build::{Recipe, Target, choose},
    gameplay::drawings,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Write, time::Duration};

/// Diagnostic output format selected via `--message-format`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MessageFormat {
    #[default]
    Human,
    Json,
}

#[derive(Clone)]
pub struct Flags {
    /// Source text that replaces a module's file contents, keyed by the
    /// module path the compiler sees (`hidl/fix` while debugging).
    pub overrides: Vec<(String, String)>,
    pub defines: Vec<String>,
    pub profile: Profile,
    /// Which block of `project.hor` counts.
    pub purpose: Purpose,
    /// What the command line says itself, which counts more than that block.
    pub said: Said,
    /// Explicit `--typing` override; `None` falls back to `project.hor` `typing:` or to the usual one.
    pub typing: Option<hidl_compiler::TypingMode>,
    pub strict: bool,
    pub deny_warnings: bool,
    pub message_format: MessageFormat,
    pub perf_report: bool,
    /// The folder is a copy with the sources alone, so nothing is said about a file that isn't there.
    pub sources_only: bool,
    pub emit_mir: bool,
    pub aot: bool,
    pub force_vm: bool,
    pub emit_hni: Option<PathBuf>,
    pub target: Option<String>,
    pub output: Option<PathBuf>,
    /// `--sandbox`: run with the pure library only.
    pub sandbox: bool,
    /// Build missing or outdated plugins before loading the project.
    pub build_plugins: bool,
    /// `--only NAME`: the tests with this in their names.
    pub only: Option<String>,
    /// The script whose tests are run, as its project calls it, where the command line names one of a game.
    pub only_file: Option<String>,
    /// `--list`: says which tests there are and runs none.
    pub list: bool,
    /// How long a test may take.
    pub test_limit: Duration,
    /// `--seed N`: which values a test with parameters is given.
    pub seed: Option<u64>,
}
impl Default for Flags {
    fn default() -> Self {
        Self {
            overrides: vec![],
            defines: vec![],
            profile: Profile::Debug,
            purpose: Purpose::Run,
            said: Said::default(),
            typing: None,
            strict: false,
            deny_warnings: false,
            message_format: MessageFormat::Human,
            perf_report: false,
            sources_only: false,
            emit_mir: false,
            aot: false,
            force_vm: false,
            emit_hni: None,
            target: None,
            output: None,
            sandbox: false,
            build_plugins: false,
            only: None,
            only_file: None,
            list: false,
            test_limit: Settings::usual(Purpose::Run).test_limit,
            seed: None,
        }
    }
}
/// What was written on the command line, of what a block of `project.hor` can say too.
#[derive(Clone, Copy, Default)]
pub struct Said {
    pub code: Option<Code>,
    pub debug: Option<bool>,
    pub deny_warnings: Option<bool>,
}
impl Flags {
    /// Takes what the command line leaves open from the project at `path`. A project that can't be read is reported by
    /// whoever reads its scripts.
    pub fn settle(&mut self, path: &Path) {
        let file = if path.is_file() { path.to_owned() } else { path.join("project.hor") };
        let is_project = file.file_name().is_some_and(|name| name == "project.hor") && file.is_file();
        let source = if is_project { read(&file).ok() } else { None };
        let manifest = source.and_then(|source| parse_manifest(Module { path: "project.hor", source: &source }).ok());
        let own = manifest.map(|manifest| manifest.settings(self.purpose).clone()).unwrap_or_else(|| Settings::usual(self.purpose));
        self.force_vm = self.said.code.unwrap_or(own.code) == Code::Interpreted;
        self.deny_warnings = self.said.deny_warnings.unwrap_or(own.deny_warnings);
        self.test_limit = own.test_limit;
        // An image of machine code is only made for what is given away.
        if self.purpose == Purpose::Build && self.emit_hni.is_none() {
            let debug = self.said.debug.unwrap_or(own.debug);
            self.profile = if debug { Profile::Debug } else { Profile::Release };
        }
    }
}
pub fn help(root: &Path) -> Result<u8, String> {
    let path = if root.is_file() {
        root.to_owned()
    } else {
        root.join("project.hor")
    };
    println!("{}", terminal::help("build"));
    if path.is_symlink() {
        return Err("symlink manifest".into());
    }
    if path.is_file() {
        let r = Recipe::read(Module {
            path: "project.hor",
            source: &read(&path)?,
        })?;
        for (k, o) in r.options {
            println!(
                "-D {k}=<{}> (default {}) {}",
                o.default.ty(),
                o.default.literal(),
                o.doc
            );
        }
    }
    Ok(0)
}

fn lock_text(trees: &[SourceTree], recipes: &[Recipe]) -> String {
    let mut entries = BTreeMap::new();
    for (tree, r) in trees.iter().zip(recipes).skip(1) {
        let mut hash = Sha256::new();
        let mut sources = tree
            .modules
            .iter()
            .map(|m| (m.path.as_str(), m.source.as_str()))
            .collect::<BTreeMap<_, _>>();
        sources.insert("project.hor", &tree.manifest.source);
        for (path, source) in sources {
            for field in [path, source] {
                hash.update((field.len() as u64).to_le_bytes());
                hash.update(field);
            }
        }
        let [a, b, c] = r.manifest.version;
        let name = &r.manifest.name;
        entries.insert(
            name,
            format!(
                "    new {{name: {name:?}, version: {a}.{b}.{c}, identity: \"{:x}\"}},\n",
                hash.finalize()
            ),
        );
    }
    format!(
        "// Generated by hidl build\nlet packages = [\n{}];\n",
        entries.into_values().collect::<String>()
    )
}
pub fn write_lock(path: PathBuf, text: &str) -> Result<(), String> {
    if path.is_symlink() {
        return Err(format!("{} symlink lock", path.display()));
    }
    if path.try_exists().map_err(|e| e.to_string())? {
        if read(&path)?.replace("\r\n", "\n") == text {
            return Ok(());
        }
        return Err(format!(
            "{} C005 dependency lock differs, review before replacing it",
            path.display()
        ));
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("{} {e}", path.display()))
}
/// What the program is made for, by what the command line says.
pub fn target(flags: &Flags) -> Target {
    let mut target = Target { debug: flags.profile != Profile::Release, ..Target::default() };
    // A name such as `macos-arm64`.
    if let Some((os, arch)) = flags.target.as_deref().and_then(|name| name.split_once('-')) {
        target.os = os.into();
        target.arch = if arch == "arm64" { "aarch64" } else { "x86_64" }.into();
    }
    target
}
/// Leaves out of a script what stands behind an `@if(…)` that isn't so.
pub fn choose_in(file: &mut Input, target: &Target) -> Result<(), String> {
    match choose(&file.source, target) {
        Ok(None) => Ok(()),
        Ok(Some(chosen)) => {
            file.source = chosen;
            Ok(())
        }
        Err(wrong) => Err(wrong.iter().map(|wrong| {
            let (line, col) = line_col(&file.source, wrong.span.start);
            let shown = snippet(&file.source, wrong.span.start, wrong.span.end).unwrap_or_default();
            format!("{}:{line}:{col}: error[C005]: {}\n{shown}", file.path, wrong.message)
        }).collect::<Vec<_>>().join("\n")),
    }
}
pub fn prepare(trees: &mut [SourceTree], flags: &Flags) -> Result<String, String> {
    let linked = link_trees(trees)?;
    let Some(spaces) = linked.spaces() else {
        let index = linked.whole();
        diagnostics(&index, &index.errors)?;
        return Err("incomplete namespace index".into());
    };
    let recipes = trees
        .iter()
        .map(|t| Recipe::read(t.manifest.view()))
        .collect::<Result<Vec<_>, _>>()?;
    let lock = lock_text(trees, &recipes);
    for (i, (recipe, tree)) in recipes.iter().zip(trees.iter_mut()).enumerate() {
        let prefix = format!("{}/", recipe.manifest.called());
        let names = spaces.iter().filter(|(path, _)| path.starts_with(&prefix)).map(|(_, name)| name.clone());
        recipe.check_namespaces(&names.collect())?;
        let target = match i {
            0 => recipe.target(flags.purpose, &flags.defines, target(flags))?,
            _ => recipe.target_of_dependency(target(flags))?,
        };
        tree.modules.sort_by(|a, b| a.path.cmp(&b.path));
        for module in &mut tree.modules {
            choose_in(module, &target)?;
        }
    }
    if !target(flags).debug {
        let spaces = recipes.iter().map(|recipe| Some(&recipe.manifest.namespace[..]).filter(|space| !space.is_empty()));
        let files: Vec<_> = spaces.zip(&*trees).flat_map(|(space, tree)| tree.modules.iter().map(move |file| (space, &file.source[..]))).collect();
        let undrawn = drawings::undrawn(&files);
        for (module, undrawn) in trees.iter_mut().flat_map(|tree| &mut tree.modules).zip(undrawn) {
            if let Some(undrawn) = undrawn {
                module.source = undrawn;
            }
        }
    }
    Ok(lock)
}

/// Whether the file is a source: a script, a scene, a prefab or a layout. What the engine uses as it does a
/// image or a model is told among the other files.
fn is_source(path: &Path) -> bool {
    let name = path.to_string_lossy().to_ascii_lowercase();
    name.ends_with(".hor") && !hidl_syntax::files::is_data(&name)
}

/// Every file of a project apart from the sources, by its path from `root`.
fn files(root: &Path) -> Result<Vec<String>, String> {
    let mut todo = vec![root.to_owned()];
    let mut found = vec![];
    while let Some(folder) = todo.pop() {
        let entries = fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let (path, kind) = (entry.path(), entry.file_type().map_err(|e| e.to_string())?);
            if kind.is_dir() {
                if !is_left_out(&entry.file_name().to_string_lossy()) && !path.join("project.hor").exists() {
                    todo.push(path);
                }
            } else if kind.is_file()
                && !is_source(&path)
                && let Some(path) = path.strip_prefix(root).ok().and_then(Path::to_str)
            {
                found.push(path.replace('\\', "/"));
            }
        }
    }
    Ok(found)
}

/// Checks what the scripts and documents of a project say about the engine's world, with what the editor uses for
/// that. In 2D that is what scripts do with the engine's components. Prints nothing, so the project can be compiled
/// meanwhile. With `is_all` the folders have every file of the project, and one that isn't there is missing.
pub fn check_world(trees: &[SourceTree], is_all: bool) -> Result<WorldReport<'_>, String> {
    // Without a scene or a prefab there is no engine.
    if trees.iter().all(|tree| tree.documents.is_empty()) {
        return Ok(WorldReport::default());
    }
    let recipes = trees.iter().map(|tree| Recipe::read(tree.manifest.view())).collect::<Result<Vec<_>, String>>()?;
    let names: Vec<_> = recipes.iter().map(|recipe| recipe.manifest.called().to_owned()).collect();
    let lints: BTreeMap<_, _> = names.iter().zip(&recipes).map(|(name, recipe)| (name.as_str(), &recipe.manifest.lints)).collect();
    let mut analysis = hidl_services::Analysis::new();
    let mut sources = BTreeMap::new();
    let mut unreadable = vec![];
    let mut damaged = vec![];
    for (tree, name) in trees.iter().zip(&names) {
        sources.insert(format!("{name}/project.hor"), tree.manifest.source.as_str());
        sources.extend(tree.modules.iter().map(|m| (format!("{name}/{}", m.path), m.source.as_str())));
        for document in &tree.documents {
            let path = format!("{name}/{}", document.path);
            match &document.source {
                Ok(source) => {
                    sources.insert(path, source);
                }
                Err((why, _)) => unreadable.push(format!("{path}: {why}")),
            }
        }
        for file in files(folder_of(Path::new(&tree.manifest.path)))? {
            // A name the editor has no use for can't be in a project's texts either.
            let _ = analysis.set_asset_file(&format!("{name}/{file}"), true);
            if file.to_ascii_lowercase().ends_with(".glb")
                && let Some(why) = damage_of_model(&folder_of(Path::new(&tree.manifest.path)).join(&file))
            {
                damaged.push(format!("{file}: {why}"));
            }
        }
    }
    if is_3d(trees) && !unreadable.is_empty() {
        return Err(unreadable.join("\n"));
    }
    let failed = |path: &str, e| format!("{path}: {e:?}");
    let added = analysis.add_files(sources.iter().map(|(path, source)| (path.clone(), (*source).to_owned())).collect());
    if added.len() < sources.len()
        && let Some(path) = sources.keys().find(|&path| !added.contains(path))
    {
        return Err(failed(path, hidl_services::analysis::Error::InvalidPath));
    }
    let roots: Vec<_> = names.iter().map(String::as_str).collect();
    analysis.set_package_roots(&roots).map_err(|e| failed("project.hor", e))?;
    analysis.set_has_all_assets(is_all).map_err(|e| failed("project.hor", e))?;
    analysis.set_all_at_once(true);
    let files: Vec<_> = sources.keys().map(String::as_str).collect();
    let found = analysis.findings_3d_of(&files).map_err(|e| failed("project.hor", e))?;
    let found = files.iter().zip(found).flat_map(|(&path, found)| found.into_iter().map(move |finding| (path, finding)));
    let found = found.filter_map(|(path, finding)| {
        let own = path.split_once('/').and_then(|(name, _)| lints.get(name)).copied();
        let severity = lints::severity(finding.code, finding.severity(), sources[path], finding.span.start, own)?;
        Some((path.to_owned(), severity, finding))
    });
    let found = found.collect();
    Ok(WorldReport { sources, found, damaged })
}

/// What [`check_world`] found.
#[derive(Default)]
pub struct WorldReport<'a> {
    sources: BTreeMap<String, &'a str>,
    found: Vec<(String, hidl_compiler::Severity, hidl_compiler::gameplay::Finding)>,
    damaged: Vec<String>,
}

impl WorldReport<'_> {
    pub fn warnings(&self) -> usize {
        self.found.iter().filter(|(_, severity, _)| *severity == hidl_compiler::Severity::Warning).count()
    }

    /// Prints it, and returns whether there was a mistake.
    pub fn say(self, flags: &Flags) -> Result<bool, String> {
        let stops = !self.found.is_empty() && {
            // Printing needs a resolution of the files that are printed, and the documents are in no other.
            let modules: Vec<_> = self.sources.iter().map(|(path, source)| Module { path, source }).collect();
            let printed = resolve(&modules);
            let number = |path: &String| printed.files.iter().position(|file| file.path == *path);
            let found = self.found.into_iter().filter_map(|(path, severity, finding)| {
                let mut diagnostic = finding.diagnostic(number(&path)?);
                diagnostic.severity = severity;
                Some(diagnostic)
            });
            emit_diagnostics(&printed, &found.collect::<Vec<_>>(), flags, true)?
        };
        match self.damaged.is_empty() {
            true => Ok(stops),
            false => Err(self.damaged.join("\n")),
        }
    }
}

/// What is wrong with a model, as far as its first bytes tell. The game would start without it and only say so in its log.
fn damage_of_model(path: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let there = file.metadata().ok()?.len();
    let mut start = [0; 20];
    if file.read_exact(&mut start).is_err() {
        return Some("this model is empty or cut off");
    }
    let number = |at: usize| u64::from(u32::from_le_bytes([start[at], start[at + 1], start[at + 2], start[at + 3]]));
    if &start[..4] != b"glTF" || &start[16..20] != b"JSON" {
        return Some("this is no glTF model");
    }
    (number(8) > there || number(12) + 20 > there).then_some("this model is cut off")
}
