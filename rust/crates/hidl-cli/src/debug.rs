//! `hidl debug` / `hidl dap`: a zero-config DAP session. The debuggee is
//! compiled when the client's `launch` arrives, from the path given on the
//! command line or, failing that, the request's `program`, so an editor can
//! start the adapter and press F5 on any `.hor` file: a standalone script
//! or a project. Compile errors become the failed `launch` response.
use super::*;
use hidl_compiler::{Profile, Program, mir::FnId};
use hidl_debug::dap::{Launch, LaunchRequest};
use std::sync::Arc;

pub(crate) struct CliLauncher {
    /// Paths from the command line; empty to take `program`.
    pinned: Vec<PathBuf>,
    /// Arguments after `--`, used when the request has no `args`.
    cli_args: Vec<String>,
    flags: project::Flags,
    paths: Vec<PathBuf>,
    args: Vec<String>,
    limits: hidl_runtime::vm::Limits,
    built: Option<(Arc<Program>, Option<FnId>)>,
    /// Folders module paths are relative to, for absolute source paths.
    roots: Vec<PathBuf>,
    /// Tracks a failed launch target so repeated launch polls do not re-compile or re-emit errors.
    failed_launch: Option<(Vec<PathBuf>, Option<String>, Option<String>)>,
}

impl CliLauncher {
    pub(crate) fn new(pinned: Vec<PathBuf>, cli_args: Vec<String>, flags: project::Flags) -> Self {
        Self {
            pinned,
            cli_args,
            flags,
            paths: vec![],
            args: vec![],
            limits: Default::default(),
            built: None,
            roots: vec![],
            failed_launch: None,
        }
    }
    fn build(&mut self) -> Result<(), String> {
        if let Some(path) = self.paths.first() {
            self.flags.settle(path);
        }
        let built = with_sources(&self.paths, false, &self.flags, |res, root, _, _| {
            diagnostics(res, &res.errors)?;
            let launch = execute::link(res, root, "debug", Profile::Debug)?;
            Ok((launch.program, launch.entry))
        })?;
        self.built = Some(built);
        self.roots = self
            .paths
            .iter()
            .filter_map(|p| {
                let dir = if p.is_dir() {
                    p.clone()
                } else {
                    p.parent()
                        .filter(|d| !d.as_os_str().is_empty())
                        .unwrap_or(Path::new("."))
                        .to_path_buf()
                };
                dir.canonicalize().ok().map(plain)
            })
            .collect();
        Ok(())
    }
    /// The program as built, ready to run. A session hands its compiled code on
    /// to the machine that replaces its own.
    fn target(&self, compiled: bool) -> Result<hidl_debug::Target, String> {
        let (program, entry) = self.built.as_ref().ok_or("the program is not built")?;
        let mut vm = execute::machine_with(program, self.limits)?;
        if compiled && !self.flags.force_vm {
            compile(&mut vm);
        }
        let args = execute::arguments(&mut vm, *entry, &self.args)?;
        Ok(hidl_debug::Target {
            vm,
            entry: *entry,
            args,
        })
    }
}

/// Have a debug session run as compiled code. It is worth a moment before the
/// script starts, because one that is a single long loop gets no other chance.
pub(crate) fn compile(vm: &mut hidl_runtime::Vm) {
    vm.compile_with(Arc::new(hidl_native::Compiler));
    vm.await_native(std::time::Duration::from_secs(1));
}

/// Drop the `\\?\` prefix `canonicalize` adds on Windows.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path,
    }
}

/// A launch `program` as a local path: a `.hor` file or a project folder.
fn program(raw: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(raw);
    let meta = fs::metadata(&path).map_err(|e| format!("{raw}: cannot open the program: {e}"))?;
    if meta.is_dir() {
        if !path.join("project.hor").is_file() {
            return Err(format!(
                "{raw}: a folder program needs a project.hor; launch a .hor file instead"
            ));
        }
        return Ok(path);
    }
    if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("hor")) {
        return Err(format!("{raw}: the HIDL debugger runs .hor files"));
    }
    Ok(path)
}

impl Launch for CliLauncher {
    fn rebuilds(&self) -> bool {
        true
    }
    fn absolute_path(&self, program_path: &str) -> Option<String> {
        let relative = Path::new(program_path);
        if relative.is_absolute() {
            return Some(program_path.to_owned());
        }
        self.roots
            .iter()
            .map(|r| r.join(relative))
            .find(|p| p.is_file())
            .or_else(|| self.roots.first().map(|r| r.join(relative)))
            .map(|p| p.display().to_string())
    }
    fn launch(&mut self, request: &LaunchRequest) -> Result<hidl_debug::Target, String> {
        self.flags.overrides.clear();
        self.paths = if !self.pinned.is_empty() {
            self.pinned.clone()
        } else if let Some(text) = &request.source {
            // Unsaved editor tab: compile the text; imports resolve from
            // the program's folder (or `cwd`) when it exists.
            let named = request.program.as_deref().map(PathBuf::from);
            let name = named
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .filter(|n| n.ends_with(".hor"))
                .unwrap_or("untitled.hor")
                .to_owned();
            let dir = named
                .as_ref()
                .and_then(|p| p.parent())
                .filter(|d| !d.as_os_str().is_empty() && d.is_dir())
                .map(Path::to_path_buf)
                .or_else(|| request.cwd.as_ref().map(PathBuf::from).filter(|d| d.is_dir()))
                .unwrap_or_else(|| PathBuf::from("."));
            self.flags.overrides.push((name.clone(), text.clone()));
            vec![dir.join(name)]
        } else if let Some(p) = &request.program {
            if let Some((name, folder)) = game(Path::new(p)) {
                let folder = folder.display();
                return Err(format!("{name} is a game. Start its debugger with `hidl debug \"{folder}\"`"));
            }
            vec![program(p)?]
        } else {
            vec![PathBuf::from(".")]
        };
        self.args = if request.args.is_empty() {
            self.cli_args.clone()
        } else {
            request.args.clone()
        };
        self.limits = hidl_runtime::vm::Limits::default();
        if let Some(n) = request.step_limit {
            self.limits.steps = n;
        }
        let key = (
            self.paths.clone(),
            request.program.clone(),
            request.source.clone(),
        );
        if self.failed_launch.as_ref() == Some(&key) {
            return Err("launch halted after prior compile error".to_owned());
        }
        if let Err(err) = self.build() {
            self.built = None;
            self.failed_launch = Some(key);
            return Err(err);
        }
        self.failed_launch = None;
        self.target(true)
    }
    fn fresh(&mut self) -> Result<hidl_debug::Target, String> {
        if self.built.is_none() {
            return Err("the program is not built".to_owned());
        }
        self.target(false)
    }
    fn recompile(&mut self, path: &str, source: &str) -> Result<hidl_debug::Target, String> {
        let previous = self.flags.overrides.clone();
        self.flags.overrides.retain(|(p, _)| p != path);
        self.flags.overrides.push((path.to_owned(), source.to_owned()));
        if let Err(e) = self.build() {
            self.flags.overrides = previous;
            return Err(format!("the fix does not compile:\n{e}"));
        }
        self.target(true)
    }
}

/// The name and the folder of the game that `path` belongs to, if it is a game that is to be debugged and no script
/// for itself. That is its folder, or one of its files without a `main`.
pub(crate) fn game(path: &Path) -> Option<(String, PathBuf)> {
    let path = PathBuf::from(hidl_debug::dap::program_path(&path.to_string_lossy(), None));
    let path = std::path::absolute(path).ok()?;
    if path.is_file() {
        let parsed = hidl_syntax::parse(&fs::read_to_string(&path).ok()?, Default::default()).ast;
        let main = |id: hidl_syntax::NodeId| {
            let node = &parsed.nodes[id];
            node.kind == hidl_syntax::NodeKind::Function && node.name.and_then(|name| name.text(parsed.source())) == Some("main")
        };
        if parsed.top().any(main) {
            return None;
        }
    }
    let folder = path.ancestors().find(|folder| folder.join("project.hor").is_file())?;
    let source = fs::read_to_string(folder.join("project.hor")).ok()?;
    let manifest = hidl_compiler::build::Recipe::read(Module { path: "project.hor", source: &source }).ok()?.manifest;
    (manifest.entry_scene.is_some() && manifest.entry.is_none()).then(|| (manifest.called().to_owned(), folder.to_owned()))
}

/// Serve DAP on stdio until the client disconnects.
pub(crate) fn serve(paths: Vec<PathBuf>, args: Vec<String>, flags: project::Flags) -> Result<u8, String> {
    let launcher = CliLauncher::new(paths, args, flags);
    hidl_debug::serve_dap_launch(std::io::stdin(), std::io::stdout(), Box::new(launcher))
        .map_err(|e| format!("DAP error: {e}"))?;
    Ok(0)
}
