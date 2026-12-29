mod bundle;
mod debug;
mod execute;
mod left_out;
mod new;
mod plugin;
mod project;
mod replay;
pub mod running;
mod said;
mod skill;
mod terminal;
mod testing;
mod texts;
use left_out::{LeftOut, Why};
use texts::{Text, texts};
use hidl_syntax::files::{is_document, is_left_out};
use hidl_compiler::{
    Module, Resolution, Site,
    gameplay::schema,
    layouts,
    packages::{Code, Linked, Package, Purpose, extension, resolve_packages_with_effects},
    phases::timed,
    resolve,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone)]
struct Input {
    path: String,
    source: String,
}
impl Input {
    fn view(&self) -> Module<'_> {
        Module {
            path: &self.path,
            source: &self.source,
        }
    }
}
#[derive(Clone)]
struct SourceTree {
    manifest: Input,
    modules: Vec<Input>,
    /// Its scenes, prefabs and layouts. They aren't compiled, but decide which names the modules have.
    documents: Vec<Document>,
    /// What lies in its folder and wasn't read, on purpose.
    left_out: Vec<LeftOut>,
}
#[derive(Clone)]
struct Document {
    path: String,
    /// Or why it can't be read, with what can be read of it.
    source: Result<String, (String, String)>,
}
/// Whether this is a 3D project, as the editor and the engine decide it.
fn is_3d(trees: &[SourceTree]) -> bool {
    schema::is_3d(trees.iter().flat_map(|tree| &tree.documents).map(|document| match &document.source {
        Ok(source) | Err((_, source)) => source.as_str(),
    }))
}
fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}
fn load(root: PathBuf) -> Result<SourceTree, String> {
    let path = root.join("project.hor");
    if path.is_symlink() {
        return Err(format!("{}: symlink manifest", path.display()));
    }
    let manifest = Input {
        path: path.display().to_string(),
        source: fs::read_to_string(&path).map_err(|e| terminal::no_project(&root, &e))?,
    };
    let mut todo = vec![root.clone()];
    let mut modules = vec![];
    let mut documents = vec![];
    let mut left_out = vec![];
    while let Some(dir) = todo.pop() {
        let list = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut paths = list
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        paths.sort();
        for path in paths {
            let kind = fs::symlink_metadata(&path)
                .map_err(|e| e.to_string())?
                .file_type();
            if kind.is_dir() {
                let skip = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(is_left_out);
                if skip {
                    left_out.push(LeftOut { path, why: Why::Folder });
                } else if path.join("project.hor").try_exists().map_err(|e| e.to_string())? {
                    left_out.push(LeftOut { path, why: Why::Project });
                } else {
                    todo.push(path);
                }
            } else if kind.is_symlink() {
                left_out.push(LeftOut { path, why: Why::Link });
            } else if path.extension().is_some_and(|s| s != "hor" && s.eq_ignore_ascii_case("hor")) {
                left_out.push(LeftOut { path, why: Why::Ending });
            } else if kind.is_file()
                && path.extension().is_some_and(|s| s == "hor")
                && path != root.join("project.hor")
                && path != root.join("project.lock.hor")
            {
                let relative = path.strip_prefix(&root).map_err(|e| e.to_string())?;
                if is_document(&path.to_string_lossy()) {
                    let relative = relative.to_string_lossy().replace('\\', "/");
                    documents.push(document(&path, relative));
                    continue;
                }
                let relative = relative.to_str().ok_or("File names must be UTF-8")?;
                modules.push(Input {
                    path: relative.replace('\\', "/"),
                    source: read(&path)?,
                });
            }
        }
    }
    let settings = extension::settings_script(&manifest.source);
    modules.extend(settings.map(|source| Input { path: extension::SETTINGS_FILE.to_owned(), source }));
    Ok(SourceTree { manifest, modules, documents, left_out })
}
fn document(path: &Path, relative: String) -> Document {
    let bytes = fs::read(path);
    let source = match bytes {
        Ok(bytes) => String::from_utf8(bytes).map_err(|e| {
            (e.utf8_error().to_string(), String::from_utf8_lossy(e.as_bytes()).into_owned())
        }),
        Err(e) => Err((e.to_string(), String::new())),
    };
    Document { path: relative, source }
}
/// Load every `.hor` file under `root` (bounded, no symlinks, no build folders) for design queries.
fn design_workspace(root: &Path) -> Result<hidl_services::Analysis, String> {
    const MAX_FILES: usize = 10_000;
    const MAX_BYTES: u64 = 4 * 1024 * 1024;
    let mut analysis = hidl_services::Analysis::new();
    let mut todo = vec![root.to_path_buf()];
    let mut count = 0;
    while let Some(dir) = todo.pop() {
        let Ok(list) = fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = list.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for path in paths {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if meta.is_dir() {
                if !is_left_out(name) {
                    todo.push(path);
                }
            } else if meta.is_file()
                && meta.len() <= MAX_BYTES
                && path.extension().is_some_and(|e| e == "hor")
                && !path
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("/.hex/")
                && !path
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("\\.hex\\")
            {
                count += 1;
                if count > MAX_FILES {
                    return Err(format!(
                        "{}: more than {MAX_FILES} .hor files",
                        root.display()
                    ));
                }
                let Ok(rel) = path.strip_prefix(root) else {
                    continue;
                };
                let Some(rel) = rel.to_str() else {
                    continue;
                };
                analysis
                    .set_file(&rel.replace('\\', "/"), read(&path)?)
                    .map_err(|e| format!("{}: {e:?}", path.display()))?;
            }
        }
    }
    Ok(analysis)
}

fn design(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<u8, String> {
    use hidl_services::lsp::{hex, uri::path_to_file_uri};
    let usage =
        "usage: hidl design tree|preview INPUT.hor | hidl design edit INPUT.hor OPERATIONS.json";
    let action = args
        .next()
        .and_then(|s| s.into_string().ok())
        .ok_or(usage)?;
    let input = PathBuf::from(args.next().ok_or(usage)?);
    let operations = if action == "edit" {
        Some(PathBuf::from(args.next().ok_or(usage)?))
    } else {
        None
    };
    if args.next().is_some() || !matches!(action.as_str(), "tree" | "preview" | "edit") {
        return Err(usage.into());
    }
    let file = input
        .canonicalize()
        .map_err(|e| format!("{}: {e}", input.display()))?;
    let root = file.parent().ok_or(usage)?.to_path_buf();
    let analysis = design_workspace(&root)?;
    let virtual_path = file
        .strip_prefix(&root)
        .ok()
        .and_then(|p| p.to_str())
        .ok_or("File names must be UTF-8")?
        .replace('\\', "/");
    let to_uri = |p: &str| path_to_file_uri(&root.join(p));
    match action.as_str() {
        "tree" => {
            let tree = analysis
                .design_tree(&virtual_path)
                .map_err(|e| format!("{e:?}"))?;
            let json = hex::design_tree_json(&tree, &to_uri(&virtual_path), None, None);
            println!("{}", String::from_utf8_lossy(&json.to_bytes()));
        }
        "preview" => {
            let preview = analysis
                .preview(
                    &virtual_path,
                    hidl_services::analysis::PreviewOptions::default(),
                )
                .map_err(|e| format!("{e:?}"))?;
            let json = hex::preview_json(&preview, None, &to_uri);
            println!("{}", String::from_utf8_lossy(&json.to_bytes()));
        }
        _ => {
            let path = operations.ok_or(usage)?;
            let raw = hidl_services::lsp::json::Json::parse(&read(&path)?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let list = raw
                .as_array()
                .or_else(|| raw.get("operations").and_then(|o| o.as_array()))
                .ok_or(
                    "OPERATIONS.json must be an array of operations or { \"operations\": [...] }",
                )?;
            let ops = hex::designer_ops_from_json(list)
                .map_err(|e| format!("{} {}", e.kind, e.message))?;
            let result = analysis
                .designer_edits(&virtual_path, &ops)
                .map_err(|e| format!("{} {}", e.kind.as_str(), e.message))?;
            print!("{}", result.text);
        }
    }
    Ok(0)
}

fn structural_diff(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<u8, String> {
    use hidl_git::ValueChange;
    use std::io::Read;

    let usage = "usage: hidl diff [--structural] (- | BEFORE.hor AFTER.hor)";
    let mut first = args.next().ok_or(usage)?;
    if first == "--structural" {
        first = args.next().ok_or(usage)?;
    }
    let (before, after) = if first == "-" {
        if args.next().is_some() {
            return Err(usage.into());
        }
        let mut raw = String::new();
        std::io::stdin()
            .read_to_string(&mut raw)
            .map_err(|e| format!("failed to read stdin: {e}"))?;
        let rest = raw
            .strip_prefix("---before\n")
            .or_else(|| raw.strip_prefix("---before\r\n"))
            .ok_or("expected stdin starting with ---before line")?;
        if let Some((b, a)) = rest.split_once("\n---after\n") {
            (b.to_owned(), a.to_owned())
        } else if let Some((b, a)) = rest.split_once("\r\n---after\r\n") {
            (b.to_owned(), a.to_owned())
        } else {
            return Err("expected ---after separator line on stdin".into());
        }
    } else {
        let second = args.next().ok_or(usage)?;
        if args.next().is_some() {
            return Err(usage.into());
        }
        (read(Path::new(&first))?, read(Path::new(&second))?)
    };

    for change in hidl_git::diff_hor_sources(&before, &after) {
        match change {
            ValueChange::Added { path, value } => println!("+ {path} = {value}"),
            ValueChange::Removed { path, value } => println!("- {path} = {value}"),
            ValueChange::Changed { path, old, new } => println!("~ {path}: {old} -> {new}"),
            ValueChange::Renamed { from, to, value } => println!("R {from} -> {to} = {value}"),
            ValueChange::BodyChanged { path } => println!("~ {path} (body modified)"),
        }
    }
    Ok(0)
}

fn structural_merge(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<u8, String> {
    let usage = "usage: hidl merge BASE.hor OURS.hor THEIRS.hor [-o OUT.hor]";
    let base_path = PathBuf::from(args.next().ok_or(usage)?);
    let ours_path = PathBuf::from(args.next().ok_or(usage)?);
    let theirs_path = PathBuf::from(args.next().ok_or(usage)?);
    let mut out_path: Option<PathBuf> = None;
    if let Some(flag) = args.next() {
        if flag == "-o" {
            out_path = Some(PathBuf::from(args.next().ok_or(usage)?));
        } else {
            return Err(usage.into());
        }
    }
    if args.next().is_some() {
        return Err(usage.into());
    }
    let outcome =
        hidl_git::merge_hor_sources(&read(&base_path)?, &read(&ours_path)?, &read(&theirs_path)?);
    if let Some(path) = out_path {
        fs::write(&path, &outcome.merged).map_err(|e| format!("{}: {e}", path.display()))?;
    } else {
        print!("{}", outcome.merged);
    }
    if outcome.is_clean() {
        Ok(0)
    } else {
        for conflict in &outcome.conflicts {
            eprintln!("conflict: {}", conflict.path);
        }
        Ok(1)
    }
}

fn exit_code_from_value(value: hidl_runtime::Value) -> Result<u8, String> {
    match value {
        hidl_runtime::Value::Null => Ok(0),
        hidl_runtime::Value::Int(code) => code
            .try_into()
            .map_err(|_| format!("exit code {code} outside 0..255")),
        _ => Ok(0),
    }
}

/// What linking `p` again needs: the checked manifests, without the options,
/// lints and hooks that only the build reads.
fn bundled_packages(p: &hidl_compiler::packages::Project) -> Vec<bundle::BundledPackage> {
    let number = |v: [u32; 3]| format!("{}.{}.{}", v[0], v[1], v[2]);
    p.manifests
        .values()
        .map(|m| {
            let dependencies: Vec<_> = m
                .dependencies
                .iter()
                .map(|(name, version)| format!("\"{name}\": {}", number(*version)))
                .collect();
            bundle::BundledPackage {
                manifest_path: m.path.clone(),
                manifest: format!(
                    "project {{ name: {:?},{} version: {}, dependencies: {{ {} }} }}",
                    m.name,
                    if m.namespace.is_empty() { String::new() } else { format!(" namespace: {},", m.namespace) },
                    number(m.version),
                    dependencies.join(", ")
                ),
                modules: (0u32..)
                    .zip(&p.packages)
                    .filter(|(_, package)| **package == m.name)
                    .map(|(i, _)| i)
                    .collect(),
            }
        })
        .collect()
}

fn embedded_entry(
    program: &hidl_compiler::Program,
    file: &Option<String>,
    name: &Option<String>,
) -> Result<Option<hidl_compiler::mir::FnId>, String> {
    let (Some(file), Some(name)) = (file, name) else {
        return Ok(None);
    };
    program
        .lookup(file, name)
        .map(Some)
        .ok_or_else(|| format!("embedded program has no entry {name} in {file}"))
}

fn run_embedded(embedded: bundle::Bundle) -> Result<u8, String> {
    execute::ask_the_terminal();
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|a| {
            a.into_string()
                .map_err(|_| "Arguments must be UTF-8".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    // Plugins ship beside the executable, under `.hidl/plugins/`.
    execute::set_grant(execute::Grant {
        sandbox: false,
        uses: embedded.uses.clone(),
        root: env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_owned)),
    });
    if let Some(image_bytes) = embedded.aot_image {
        // Precompiled `HZNI0001` NativeAOT image: 0 ms source parsing/compiling at launch.
        let loaded = hidl_aot::LoadedAotImage::from_bytes(&image_bytes)?;
        let entry = embedded_entry(loaded.program(), &embedded.entry_file, &embedded.entry_fn)?;
        let out = &mut std::io::stdout();
        let value = match embedded.interpreted {
            true => execute::interpret(loaded.program(), entry, &args, out)?,
            false => execute::invoke_loaded_aot(&loaded, entry, &args, out)?,
        };
        return exit_code_from_value(value);
    }
    let views: Vec<Module<'_>> = embedded
        .modules
        .iter()
        .map(|(path, source)| Module { path, source })
        .collect();
    let release = |res: &Resolution<'_>| execute::compile(res, false, hidl_compiler::Profile::Release, embedded.typing);
    let program = std::sync::Arc::new(if embedded.packages.is_empty() {
        release(&resolve(&views))?
    } else {
        let modules: Vec<Vec<_>> = embedded
            .packages
            .iter()
            .map(|p| p.modules.iter().map(|&i| views[i as usize]).collect())
            .collect();
        let packages: Vec<_> = embedded
            .packages
            .iter()
            .zip(&modules)
            .map(|(p, modules)| Package {
                manifest: Module {
                    path: &p.manifest_path,
                    source: &p.manifest,
                },
                modules,
            })
            .collect();
        // Only the bundle of a 3D project has a document.
        let names = schema::host_names(schema::is_3d(embedded.modules.iter().map(|(_, source)| source.as_str())));
        let res = resolve_packages_with_effects(&packages, names)
            .map_err(|e| format!("embedded program manifest error: {e:?}"))?;
        release(&res)?
    });
    let entry = embedded_entry(&program, &embedded.entry_file, &embedded.entry_fn)?;
    let run = if embedded.interpreted { execute::interpret } else { execute::invoke };
    exit_code_from_value(run(&program, entry, &args, &mut std::io::stdout())?)
}

pub use bundle::{BUNDLE_MAGIC, Bundle, load_embedded, write_self_contained};

/// Fast startup check for standalone executables stamped by `hidl build`.
///
/// Inspects the tail of `std::env::current_exe()` for a `HIDLBUN1` bundle footer.
/// Returns `None` immediately when running as normal `hidl` or `hex-ide.exe`.
/// When a bundle is present, executes it directly and returns its exit code.
pub fn try_run_bundled_self() -> Option<i32> {
    run_bundled_self().map(|ended| {
        ended.unwrap_or_else(|why| {
            eprintln!("{why}");
            1
        })
    })
}

/// The same for a host that tells itself what went wrong.
pub fn run_bundled_self() -> Option<Result<i32, String>> {
    let embedded = bundle::load_embedded().transpose()?;
    Some(embedded.and_then(run_embedded).map(i32::from))
}

/// What went wrong in the machine, with the file, the line and what stands there. Nothing if nothing has.
pub fn fault_text(vm: &hidl_runtime::vm::Vm) -> Option<String> {
    vm.fault().map(|fault| execute::format_fault(vm.program(), fault))
}

/// Calls what a part of a window calls. Gives the call, or what went wrong if it failed before it had to wait for anything. The
/// program goes on in both cases.
pub fn begin(
    vm: &mut hidl_runtime::vm::Vm,
    name: &str,
    function: hidl_runtime::Handle<hidl_runtime::Closure>,
    args: &[hidl_runtime::Value],
) -> Result<hidl_runtime::TaskId, String> {
    let task = vm.start(name, function, args)?;
    let Some(why) = fault_text(vm) else { return Ok(task) };
    vm.fail_started();
    vm.heard(task);
    let _ = vm.take_started(task);
    Err(why)
}

/// Runs any `hidl` CLI subcommand (`run`, `check`, `fmt`, `test`,
/// `lsp`, `design`, `debug`, `replay`, `build`) in-process without calling
/// `std::process::exit`.
pub fn run_cli_args<I, S>(args: I) -> i32
where
    I: IntoIterator<Item = S>,
    S: Into<std::ffi::OsString>,
{
    match command_from_iter(args.into_iter().map(Into::into)) {
        Ok(code) => i32::from(code),
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

fn command_from_iter(raw_args: impl Iterator<Item = std::ffi::OsString>) -> Result<u8, String> {
    let raw_args: Vec<_> = raw_args.collect();
    let mut args = raw_args.iter().cloned().peekable();
    let command = args.next();
    if command.as_ref().is_none_or(|s| s == "--help" || s == "-h" || s == "help") {
        let of = args.next().and_then(|s| s.into_string().ok()).unwrap_or_default();
        println!("{}", terminal::help(&of));
        return Ok(0);
    }
    if args.next_if(|s| s == "--help" || s == "-h").is_some() {
        let of = command.as_deref().and_then(|s| s.to_str()).unwrap_or_default();
        if of == "build" {
            return project::help(&args.next().map_or(PathBuf::from("."), PathBuf::from));
        }
        println!("{}", terminal::help(of));
        return Ok(0);
    }
    if command
        .as_ref()
        .is_some_and(|s| s == "--version" || s == "-V" || s == "version")
    {
        println!("hidl {}", env!("HIDL_VERSION"));
        return Ok(0);
    }
    if command.as_ref().is_some_and(|s| s == "diff") {
        return structural_diff(args);
    }
    if command.as_ref().is_some_and(|s| s == "merge") {
        return structural_merge(args);
    }
    if command.as_ref().is_some_and(|s| s == "lsp") {
        let usage = "usage: hidl lsp [--stdio | --tcp 127.0.0.1:PORT]";
        match args.next().as_deref().and_then(|s| s.to_str()) {
            None | Some("--stdio") => {
                if args.next().is_some() {
                    return Err(usage.into());
                }
                hidl_services::serve_lsp().map_err(|e| format!("LSP error: {e}"))?;
                return Ok(0);
            }
            Some("--tcp") => {
                let raw = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or(usage)?;
                if args.next().is_some() {
                    return Err(usage.into());
                }
                let addr: std::net::SocketAddr = raw
                    .parse()
                    .map_err(|e| format!("invalid loopback address '{raw}': {e}"))?;
                let listener = hidl_services::serve_lsp_tcp(addr)
                    .map_err(|e| format!("LSP TCP bind error: {e}"))?;
                if let Ok(bound) = listener.local_addr() {
                    eprintln!("hidl-lsp listening on {bound}");
                }
                listener
                    .serve_one()
                    .map_err(|e| format!("LSP error: {e}"))?;
                return Ok(0);
            }
            _ => return Err(usage.into()),
        }
    }
    if command.as_ref().is_some_and(|s| s == "design") {
        return design(args);
    }
    if command.as_ref().is_some_and(|s| s == "new") {
        return new::command(args);
    }
    if command.as_ref().is_some_and(|s| s == "skill") {
        return skill::command(args);
    }
    if command.as_ref().is_some_and(|s| s == "plugin") {
        return plugin::command(args);
    }
    if command
        .as_ref()
        .is_some_and(|s| s == "bench" || s == "bench-aot")
    {
        return bench_aot(args);
    }
    if command.as_ref().is_some_and(|s| s == "replay") {
        let request = replay::parse(args)?;
        return with_sources(
            &request.paths,
            false,
            &project::Flags::default(),
            |res, root, _, _| {
                diagnostics(res, &res.errors)?;
                replay::run(&request, res, root)
            },
        );
    }
    if command.as_ref().is_some_and(|s| s == "fmt") {
        let check = args.next_if(|v| v == "--check").is_some();
        let (Some(path), None) = (args.next(), args.next()) else {
            return Err(terminal::wrong("fmt", "Missing file or folder"));
        };
        return layout(Path::new(&path), check);
    }
    let Some(mode @ ("run" | "test" | "check" | "debug" | "dap" | "build")) =
        command.as_deref().and_then(|s| s.to_str())
    else {
        let command = command.as_deref().unwrap_or_default().to_string_lossy();
        let known = "new run check test build fmt bench replay plugin skill diff merge debug dap lsp design version";
        let hint = hidl_syntax::layouts::hint(&command, known.split(' '));
        if command.ends_with(".hor") || Path::new(command.as_ref()).is_dir() {
            return Err(format!("Missing command. Use `hidl run {command}` or `hidl check {command}`"));
        }
        return Err(terminal::wrong("", &format!("Unknown command '{command}'{hint}")));
    };
    let mode = if mode == "dap" { "debug" } else { mode };
    let only_resolve = mode == "check" && args.next_if(|a| a == "--packages").is_some();
    let mut paths = vec![];
    let mut inputs = vec![];
    let mut flags = project::Flags {
        build_plugins: matches!(mode, "run" | "test" | "debug" | "build"),
        purpose: if mode == "build" { Purpose::Build } else { Purpose::Run },
        ..Default::default()
    };
    let mut help = false;
    let mut verify_jit = false;
    let mut emit_clif = false;
    while let Some(arg) = args.next() {
        if (mode == "run" && arg == "--jit") || (mode == "build" && arg == "--verify-i1") {
            verify_jit = true;
            continue;
        }
        if mode == "build" && arg == "--emit-clif" {
            emit_clif = true;
            continue;
        }
        if matches!(mode, "run" | "test" | "debug") && arg == "--sandbox" {
            flags.sandbox = true;
            continue;
        }
        if !only_resolve && arg == "-D" {
            flags.defines.push(
                args.next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or("C005 expected -D name=value")?,
            );
            continue;
        }
        if arg == "--help" {
            help = true;
            continue;
        }
        if arg == "--emit-mir" && mode == "build" {
            flags.emit_mir = true;
            continue;
        }
        if arg == "--only" && mode == "test" {
            let name = args.next().and_then(|name| name.into_string().ok());
            flags.only = Some(name.ok_or_else(|| terminal::wrong("test", "Missing name"))?);
            continue;
        }
        if arg == "--seed" && matches!(mode, "test" | "debug") {
            let seed = args.next().and_then(|seed| seed.to_str()?.parse().ok());
            flags.seed = Some(seed.ok_or_else(|| terminal::wrong(mode, "Missing seed. A failed test prints the number to use"))?);
            continue;
        }
        if arg == "--test" && mode == "debug" {
            let name = args.next().and_then(|name| name.into_string().ok());
            flags.only = Some(name.ok_or_else(|| terminal::wrong(mode, "Missing test name"))?);
            continue;
        }
        if arg == "--list" && mode == "test" {
            flags.list = true;
            continue;
        }
        if arg == "--aot" && mode == "run" {
            flags.aot = true;
            continue;
        }
        if arg == "--code" && matches!(mode, "run" | "debug" | "build") {
            let code = args.next().as_deref().and_then(|s| s.to_str()).and_then(Code::parse);
            flags.said.code = Some(code.ok_or("C005 `--code` must be machine or interpreted")?);
            continue;
        }
        if mode == "build" && arg == "--emit-hni" {
            let out = args
                .next()
                .ok_or("C005 expected output path after --emit-hni")?;
            flags.emit_hni = Some(PathBuf::from(out));
            flags.profile = hidl_compiler::Profile::Release;
            continue;
        }
        if matches!(mode, "check" | "build") && arg == "--strict" {
            flags.strict = true;
            flags.typing = Some(hidl_compiler::TypingMode::Strict);
            continue;
        }
        if matches!(mode, "check" | "build")
            && let Some(yes) = switch(&arg, "--deny-warnings")?
        {
            flags.said.deny_warnings = Some(yes);
            continue;
        }
        if mode == "build"
            && let Some(yes) = switch(&arg, "--debug")?
        {
            flags.said.debug = Some(yes);
            continue;
        }
        if mode == "check" && arg == "--sources-only" {
            flags.sources_only = true;
            continue;
        }
        if mode == "check" && arg == "--perf-report" {
            flags.perf_report = true;
            continue;
        }
        if matches!(mode, "check" | "build" | "test")
            && let Some(raw) = arg.to_str()
            && let Some(fmt) = raw.strip_prefix("--message-format=")
        {
            flags.message_format = match fmt {
                "human" => project::MessageFormat::Human,
                "json" => project::MessageFormat::Json,
                _ => return Err("C005 expected --message-format=human or json".into()),
            };
            continue;
        }
        if matches!(mode, "check" | "build" | "test") && arg == "--message-format" {
            flags.message_format = match args.next().as_deref().and_then(|s| s.to_str()) {
                Some("human") => project::MessageFormat::Human,
                Some("json") => project::MessageFormat::Json,
                _ => return Err("C005 expected --message-format human or json".into()),
            };
            continue;
        }
        if matches!(mode, "check" | "build") && arg == "--typing" {
            flags.typing = Some(match args.next().as_deref().and_then(|s| s.to_str()) {
                Some("loose") => hidl_compiler::TypingMode::Loose,
                Some("checked") => hidl_compiler::TypingMode::Checked,
                Some("strict") => {
                    flags.strict = true;
                    hidl_compiler::TypingMode::Strict
                }
                _ => return Err("C005 expected --typing loose, checked or strict".into()),
            });
            continue;
        }
        if mode == "build" && (arg == "-o" || arg == "--out") {
            let out = args
                .next()
                .ok_or("C005 expected output path after -o/--out")?;
            flags.output = Some(PathBuf::from(out));
            continue;
        }
        if mode == "build" && arg == "--target" {
            let target = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or("C005 expected target name after --target")?;
            if hidl_native::Target::parse(&target).is_none() {
                return Err(format!(
                    "C005 unknown target '{target}' (expected windows-x64, linux-x64, linux-arm64, macos-arm64, ios-arm64, android-arm64)"
                ));
            }
            flags.target = Some(target);
            continue;
        }
        if arg == "--" && matches!(mode, "run" | "debug") {
            inputs = args
                .map(|a| a.into_string().map_err(|_| "Arguments must be UTF-8"))
                .collect::<Result<Vec<_>, _>>()?;
            break;
        }
        if arg.to_string_lossy().starts_with('-') {
            let why = format!("Unknown option '{}' for `hidl {mode}`", arg.to_string_lossy());
            return Err(terminal::wrong(mode, &why));
        }
        paths.push(PathBuf::from(arg));
    }
    if mode == "debug" {
        // Without a path the client's launch `program` selects the file.
        if let [path] = &paths[..]
            && flags.only.is_none()
            && let Some((name, folder)) = debug::game(path)
        {
            let told = told_to_player(&flags, vec!["--dap".into()])?;
            return play(&name, &folder, &told);
        }
        let paths = paths
            .into_iter()
            .map(|p| PathBuf::from(hidl_debug::dap::program_path(&p.to_string_lossy(), None)))
            .collect::<Vec<_>>();
        if !paths.is_empty() && !hidl_std::ui::has_host() {
            // Scripts that can't be read are for the client, which hears of them when it launches the program.
            let app = with_sources(&paths, false, &flags, |res, _, _, _| Ok(with_windows(res, &raw_args)));
            if let Some(code) = app.unwrap_or(Ok(None))? {
                return Ok(code);
            }
        }
        return debug::serve(paths, inputs, flags);
    }
    if paths.is_empty() {
        if only_resolve {
            return Err(terminal::wrong(mode, "Missing folder"));
        }
        paths.push(PathBuf::from("."))
    }
    if help {
        if mode == "build" {
            return project::help(&paths[0]);
        }
        println!("{}", terminal::help(mode));
        return Ok(0);
    }
    if let [path] = &mut paths[..]
        && path.is_file()
        && is_document(&path.to_string_lossy())
    {
        *path = project_of_document(path, mode)?;
    }
    if mode == "test"
        && let [path] = &mut paths[..]
        && let Some((project, script)) = project_of_tests(path, false)?
    {
        *path = project;
        flags.only_file = Some(script);
    }
    // The player reads the game itself, so it starts one the same way here and in the debugger. It hears what the language
    // says of the scripts. Whether they fit the scenes and prefabs is asked here, so that nothing starts that `check` refuses.
    if mode == "run"
        && (paths[0].is_dir() || paths[0].file_name().is_some_and(|name| name == "project.hor"))
        && let Some((name, folder)) = debug::game(&paths[0])
    {
        if flags.build_plugins {
            plugin::ensure_built(&folder)?;
        }
        if terminal::player().is_some() {
            flags.settle(&paths[0]);
            let is_wrong = with_sources(&paths, only_resolve, &flags, |res, _, _, trees| {
                Ok(emit_diagnostics(res, &res.errors, &flags, false)? || project::check_world(trees, true)?.say(&flags)?)
            })?;
            if is_wrong {
                return Ok(1);
            }
        }
        return play(&name, &folder, &with_saved_files(told_to_player(&flags, inputs)?));
    }
    flags.settle(&paths[0]);
    let done = with_sources(&paths, only_resolve, &flags, |res, root, lock, trees| {
        if mode == "check" {
            left_out::say(trees);
        }
        if !res.errors.is_empty() {
            let mut all = res.errors.clone();
            if mode == "check" {
                all.extend(hidl_compiler::types::all_errors(res, Some(resolve_typing_config(res, root, &flags).0)));
            }
            if emit_diagnostics(res, &all, &flags, matches!(mode, "check" | "test"))? {
                return Ok(1);
            }
        }
        if only_resolve {
            if res.project.is_none() {
                return Err(terminal::wrong(mode, "Packages require a folder with a project.hor"));
            }
            println!(
                "Resolved {} packages, {} modules",
                paths.len(),
                own_files(res)
            );
            return Ok(0);
        }
        if let Some(name) = game(res, root).filter(|_| mode == "build" && !flags.emit_mir && flags.emit_hni.is_none()) {
            return Err(format!(
                "{name} is a game with scenes. Use Publish… in Hex to build it with the player and its files"
            ));
        }
        if mode == "check" {
            let (typing_mode, allow_loose) = resolve_typing_config(res, root, &flags);
            let mut warned = 0;
            let (launch, mut said) = if res.project.is_none() {
                let views: Vec<Module<'_>> = res
                    .files
                    .iter()
                    .map(|f| Module {
                        path: &f.path,
                        source: f.source,
                    })
                    .collect();
                let out =
                    hidl_compiler::compile_report(&views, hidl_compiler::Profile::Dev, typing_mode);
                let mut said = out.diagnostics;
                if out.program.is_none() {
                    // Compiling stops at the first mistake. Whoever checks wants all of them.
                    for one in hidl_compiler::types::all_errors(res, Some(typing_mode)) {
                        let known = |known: &hidl_compiler::Diagnostic| (known.code, known.site) == (one.code, one.site);
                        if one.severity.is_error() && !said.iter().any(known) {
                            said.push(one);
                        }
                    }
                    said.sort_by_key(|d| (d.site.file, d.site.span.start));
                }
                for (number, file) in res.files.iter().enumerate() {
                    let hints = hidl_compiler::inspector::check(&file.ast, &Default::default());
                    for finding in hints.into_iter().map(|finding| finding.diagnostic(number)) {
                        // The compiler knows the fields of a component or a struct itself.
                        if !said.iter().any(|known| (known.code, known.site) == (finding.code, finding.site)) {
                            said.push(finding);
                        }
                    }
                }
                if emit_diagnostics(res, &said, &flags, true)? {
                    return Ok(1);
                }
                let Some(program) = out.program else {
                    return Ok(1);
                };
                let launch = execute::link_program(res, root, mode, std::sync::Arc::new(program))?;
                (launch, said)
            } else {
                let extra = timed("diagnostics", || collect_project_diagnostics(res, typing_mode, &allow_loose));
                if emit_diagnostics(res, &extra, &flags, true)? {
                    return Ok(1);
                }
                // Neither needs the other, and in a large game they take about as long as each other.
                let (world, launch) = std::thread::scope(|scope| {
                    let world = scope.spawn(|| timed("world", || project::check_world(trees, !flags.sources_only)));
                    let launch = execute::link_as(res, root, mode, hidl_compiler::Profile::Dev, typing_mode);
                    (world.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)), launch)
                });
                let world = world?;
                warned += world.warnings();
                if world.say(&flags)? {
                    return Ok(1);
                }
                let launch = match launch {
                    Ok(launch) => launch,
                    Err(said) => {
                        // Compiling stops at the first mistake. Whoever checks wants all of them.
                        let mut all = hidl_compiler::types::all_errors(res, Some(typing_mode));
                        all.retain(|d| d.severity.is_error());
                        return match emit_diagnostics(res, &all, &flags, true)? {
                            true => Ok(1),
                            false => Err(said),
                        };
                    }
                };
                // The compiled program has the warnings of all scripts, and the hints about speed for whoever asks for them.
                let is_new = |d: &&hidl_compiler::Diagnostic| d.code.starts_with('W') || flags.perf_report && d.code.starts_with('S');
                let more: Vec<_> = launch.program.diagnostics().iter().filter(is_new).cloned().collect();
                if emit_diagnostics(res, &more, &flags, true)? {
                    return Ok(1);
                }
                let mut extra = extra;
                extra.extend(more);
                (launch, extra)
            };
            if flags.perf_report || asks_for_machine_code(res) {
                let functions = hidl_aot::compile_aot_image(&launch.program).map(|image| image.functions).unwrap_or_default();
                let slow = hidl_compiler::perf::apply_lint_controls(res, interpreted(res, launch.program.mir(), &functions));
                if emit_diagnostics(res, &slow, &flags, true)? {
                    return Ok(1);
                }
                said.extend(slow);
                if flags.perf_report && flags.message_format == project::MessageFormat::Human {
                    print_perf_report(launch.program.mir(), &functions, &said);
                }
            }
            warned += said.iter().filter(|d| d.severity == hidl_compiler::Severity::Warning).count();
            if flags.message_format == project::MessageFormat::Human {
                let files = own_files(res) + trees.iter().map(|tree| 1 + tree.documents.len()).sum::<usize>();
                let errors = terminal::count(files, "file");
                match warned {
                    0 => println!("Checked {errors}, no problems found"),
                    _ => println!("Checked {errors}, {}", terminal::count(warned, "warning")),
                }
            }
            return Ok(0);
        }
        if mode == "build" {
            // What comes out is a copy of the program that makes it, so that has to have windows.
            if !flags.emit_mir
                && flags.emit_hni.is_none()
                && let Some(code) = with_windows(res, &raw_args)?
            {
                return Ok(code);
            }
            let (typing_mode, allow_loose) = resolve_typing_config(res, root, &flags);
            let launch = if res.project.is_none() {
                let views: Vec<Module<'_>> = res
                    .files
                    .iter()
                    .map(|f| Module {
                        path: &f.path,
                        source: f.source,
                    })
                    .collect();
                let out = hidl_compiler::compile_report(&views, flags.profile, typing_mode);
                if emit_diagnostics(res, &out.diagnostics, &flags, false)? {
                    return Ok(1);
                }
                let Some(program) = out.program else {
                    return Ok(1);
                };
                execute::link_program(res, root, mode, std::sync::Arc::new(program))?
            } else {
                let extra = collect_project_diagnostics(res, typing_mode, &allow_loose);
                if emit_diagnostics(res, &extra, &flags, false)? {
                    return Ok(1);
                }
                execute::link_as(res, root, mode, flags.profile, typing_mode)?
            };
            if let Some(hni_path) = &flags.emit_hni {
                let hni_started = std::time::Instant::now();
                let report = hidl_aot::compile_aot_image(&launch.program)?;
                if let Some(parent) = hni_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("{}: {e}", parent.display()))?;
                }
                fs::write(hni_path, &report.image_bytes)
                    .map_err(|e| format!("{}: {e}", hni_path.display()))?;
                let native_count = report.functions.iter().filter(|f| f.native).count();
                let simd_count = report.functions.iter().filter(|f| f.simd).count();
                let total_fns = report.functions.len();
                let hni_ms = hni_started.elapsed().as_secs_f64() * 1e3;
                eprintln!(
                    "Wrote AOT image {} ({} bytes, digest={:016x}, {native_count}/{total_fns} native, {simd_count} SIMD, {:.1} ms)",
                    hni_path.display(),
                    report.image_bytes.len(),
                    report.program_digest,
                    hni_ms
                );
                if flags.output.is_none() {
                    return Ok(0);
                }
            }
            let text = hidl_compiler::mir::print(launch.program.mir())
                .map_err(|e| format!("invalid build output {e:?}"))?;
            if let Some(lock) = lock {
                project::write_lock(Path::new(root).with_file_name("project.lock.hor"), lock)?;
            }
            if !flags.emit_mir {
                let baked = hidl_native::bake_data(&launch.program);
                let target = match &flags.target {
                    Some(name) => hidl_native::Target::parse(name).ok_or("unknown target")?,
                    None => hidl_native::Target::host(),
                };
                let root_dir = Path::new(root)
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                let stem = res
                    .project
                    .as_ref()
                    .and_then(|p| p.manifests.values().find(|m| m.path == root))
                    .map(|m| match flags.output.is_none() && m.missing("name").is_some() {
                        true => Err(UNNAMED_PROGRAM),
                        false => Ok(hidl_compiler::packages::naming::word_of(&m.name)),
                    })
                    .transpose()?
                    .unwrap_or_else(|| {
                        Path::new(root)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("app")
                            .to_owned()
                    });
                let ext = if matches!(target, hidl_native::Target::WindowsX64) {
                    ".exe"
                } else {
                    ""
                };
                let mut out_path = flags.output.clone().unwrap_or_else(|| root_dir.join(&stem));
                // Windows starts nothing without its ending. A name such as `shop.v2` keeps all of its own.
                if !out_path.to_string_lossy().to_ascii_lowercase().ends_with(ext) {
                    out_path.as_mut_os_string().push(ext);
                }
                let clif_mod = hidl_native::lower_module(launch.program.mir())
                    .map_err(|e| format!("CLIF lowering failed: {e}"))?;
                let clif_fn_count = clif_mod.functions.len();
                if emit_clif {
                    let clif_path = out_path.with_extension("clif");
                    fs::write(&clif_path, hidl_native::print_clif(&clif_mod))
                        .map_err(|e| format!("{}: {e}", clif_path.display()))?;
                    eprintln!(
                        "Wrote CLIF IR {} ({clif_fn_count} functions)",
                        clif_path.display()
                    );
                }
                if verify_jit {
                    let _ = execute::dispatch_with_jit("run", res, root, &[], true)?;
                    eprintln!("Verified I1 JIT==VM equivalence");
                }
                let mut embedded_aot_image: Option<Vec<u8>> = None;
                if target == hidl_native::Target::host() {
                    embedded_aot_image = Some(hidl_aot::compile_aot_image(&launch.program)?.image_bytes);
                } else if std::env::var_os("HIDL_RUNNER_STUB").is_none_or(|stub| stub.is_empty()) {
                    return Err(format!(
                        "Building for {} requires a computer of that type, and this one is {}",
                        target.name(),
                        hidl_native::Target::host().name()
                    ));
                }
                let (entry_file, entry_fn) =
                    match launch.entry.and_then(|id| launch.program.entry(id)) {
                        Some(e) => (Some(e.path.clone()), Some(e.name.clone())),
                        None => (None, None),
                    };
                let uses = granted_names(res, root);
                let pkg = if embedded_aot_image.is_some() {
                    // Self-contained NativeAOT executable: embeds precompiled `.hni`
                    // native machine code with zero raw `.hor` source text.
                    bundle::Bundle {
                        entry_file,
                        entry_fn,
                        target_name: target.name().to_owned(),
                        interpreted: flags.force_vm,
                        typing: resolve_typing_config(res, root, &flags).0,
                        modules: Vec::new(),
                        packages: Vec::new(),
                        mir_text: Vec::new(),
                        baked_data: Vec::new(),
                        aot_image: embedded_aot_image,
                        uses,
                    }
                } else {
                    let mut modules: Vec<(String, String)> = res
                        .files
                        .iter()
                        .enumerate()
                        .map(|(i, f)| {
                            // Linking puts the package's name in front again.
                            let package = res.project.as_ref().map(|p| p.packages[i].as_str());
                            let path = package
                                .and_then(|name| f.path.strip_prefix(name)?.strip_prefix('/'))
                                .unwrap_or(&f.path);
                            (path.to_owned(), f.source.to_owned())
                        })
                        .collect();
                    if is_3d(trees) {
                        // It belongs to no package. Linking again reads from it that this is a 3D project.
                        modules.push(("bundle.scene.hor".into(), "scene 3d".into()));
                    }
                    bundle::Bundle {
                        entry_file,
                        entry_fn,
                        target_name: target.name().to_owned(),
                        interpreted: flags.force_vm,
                        typing: resolve_typing_config(res, root, &flags).0,
                        modules,
                        packages: res.project.as_ref().map_or_else(Vec::new, bundled_packages),
                        mir_text: text.as_bytes().to_vec(),
                        baked_data: baked.bytes,
                        aot_image: None,
                        uses,
                    }
                };
                bundle::write_self_contained(&out_path, &pkg)?;
                if shows_a_window(res) {
                    bundle::without_terminal(&out_path)?;
                }
                let size = fs::metadata(&out_path).map_or(0, |file| file.len());
                println!(
                    "Built {}, a program for {} ({:.1} MB)",
                    terminal::written(&out_path),
                    target.name(),
                    size as f64 / 1e6
                );
                return Ok(0);
            }
            print!("{text}");
            return Ok(0);
        }
        if mode == "run" {
            if let Some(code) = with_windows(res, &raw_args)? {
                return Ok(code);
            }
            execute::ask_the_terminal();
        }
        let _noted = (mode == "run").then(|| running::note(&paths, &flags));
        if mode == "run" && flags.aot {
            let launch = execute::link(res, root, mode, hidl_compiler::Profile::Release)?;
            let value = execute::invoke_aot(
                &launch.program,
                launch.entry,
                &inputs,
                &mut std::io::stdout(),
            )?;
            return exit_code_from_value(value);
        }
        if mode == "run" && flags.force_vm {
            return execute::dispatch("run", res, root, &inputs, true);
        }
        if mode == "test" {
            return match execute::link(res, root, mode, hidl_compiler::Profile::Debug) {
                Ok(launch) => testing::run(res, root, trees, (launch.program, launch.tests), &flags),
                // Compiling stops at the first mistake. A program that reads the messages gets all of them.
                Err(said) if flags.message_format == project::MessageFormat::Json => {
                    let mut all = hidl_compiler::types::all_errors(res, Some(execute::typing_of(res, root)));
                    all.retain(|d| d.severity.is_error());
                    match emit_diagnostics(res, &all, &flags, true)? {
                        true => Ok(1),
                        false => Err(said),
                    }
                }
                Err(said) => Err(said),
            };
        }
        execute::dispatch_with_jit(mode, res, root, &inputs, verify_jit)
    });
    match done {
        // Whoever reads JSON gets what stopped it before there was a program in the same form.
        Err(why) if flags.message_format == project::MessageFormat::Json => {
            said::json(&why).iter().for_each(|line| println!("{line}"));
            Ok(1)
        }
        done => done,
    }
}

fn script(path: &Path, overrides: &[(String, String)]) -> Result<Vec<Input>, String> {
    use hidl_syntax::{NodeKind, ParseOptions, TokenKind, parse};
    use std::collections::BTreeSet;
    let root = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let mut pending = vec![
        path.file_name()
            .and_then(|s| s.to_str())
            .ok_or("File names must be UTF-8")?
            .to_string(),
    ];
    let mut seen = BTreeSet::new();
    let mut files = vec![];
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let full = root.join(&name);
        // Unsaved editor text (`launch.source`, `hidl/fix`) wins over disk
        // and need not exist there yet.
        let source = match overrides.iter().rev().find(|(p, _)| p == &name) {
            Some((_, text)) if name.ends_with(".hor") && !name.contains("..") => text.clone(),
            _ => {
                if !full.is_file() && !files.is_empty() {
                    continue;
                }
                let real = full
                    .canonicalize()
                    .map_err(|e| format!("{}: {e}", full.display()))?;
                if !real.starts_with(&root) || real.extension().is_none_or(|ext| ext != "hor") {
                    return Err(format!("Invalid script path {name}"));
                }
                read(&real)?
            }
        };
        let parsed = parse(&source, ParseOptions::default());
        if parsed.errors.is_empty() {
            let ast = &parsed.ast;
            for &id in &ast.nodes[ast.root].children {
                let n = &ast.nodes[id];
                if n.kind == NodeKind::Import
                    && let Some(t) = ast
                        .tokens_in(n.span)
                        .iter()
                        .find(|t| t.kind == TokenKind::String)
                    && let Some(import) = t
                        .span
                        .text(&source)
                        .and_then(|q| hidl_compiler::import_path(&name, q))
                {
                    pending.push(import);
                }
            }
        }
        files.push(Input { path: name, source });
    }
    Ok(files)
}

/// Each `layout for …` of a project is one of its scripts too.
fn add_layouts(tree: &mut SourceTree) {
    let Ok(recipe) = hidl_compiler::build::Recipe::read(tree.manifest.view()) else { return };
    let documents = tree.documents.iter().filter_map(|document| Some(Module { path: &document.path, source: document.source.as_ref().ok()? }));
    let documents: Vec<_> = documents.collect();
    let modules: Vec<_> = tree.modules.iter().map(Input::view).collect();
    let made = layouts::scripts(&recipe.manifest.namespace, &modules, &documents);
    tree.modules.extend(made.into_iter().map(|(path, source)| Input { path, source }));
}

fn with_sources<T>(
    paths: &[PathBuf],
    only_resolve: bool,
    flags: &project::Flags,
    action: impl FnOnce(&Resolution<'_>, &str, Option<&str>, &[SourceTree]) -> Result<T, String>,
) -> Result<T, String> {
    let unsaved = paths[0]
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| flags.overrides.iter().any(|(p, _)| p == n));
    if (paths[0].is_file() || unsaved) && paths[0].file_name().is_none_or(|n| n != "project.hor") {
        if !flags.defines.is_empty() {
            return Err("C005 options require project.hor".into());
        }
        if let [script, other, ..] = paths {
            let (script, other) = (script.display(), other.display());
            return Err(format!(
                "Only one script is allowed. It loads others with `import`. To pass `{other}` to the script, put it after `--`: `hidl run {script} -- {other}`."
            ));
        }
        let mut files = script(&paths[0], &flags.overrides)?;
        if !only_resolve {
            let target = project::target(flags);
            files.iter_mut().try_for_each(|file| project::choose_in(file, &target))?;
        }
        let res = resolve(&files.iter().map(Input::view).collect::<Vec<_>>());
        execute::set_grant(execute::Grant {
            sandbox: flags.sandbox,
            uses: None,
            root: std::path::absolute(folder_of(&paths[0])).ok(),
        });
        let folder = paths[0].parent().unwrap_or(Path::new("")).to_owned();
        terminal::set_places(vec![(String::new(), folder)]);
        return action(&res, &files[0].path, None, &[]);
    }
    let project_folder = if paths[0].file_name().is_some_and(|n| n == "project.hor") {
        folder_of(&paths[0])
    } else {
        paths[0].as_path()
    };
    if flags.build_plugins && !only_resolve {
        plugin::ensure_built(project_folder)?;
    }
    let mut trees = paths
        .iter()
        .map(|path| {
            if path.file_name().is_some_and(|n| n == "project.hor") {
                load(
                    path.parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or(Path::new("."))
                        .to_owned(),
                )
            } else {
                load(path.clone())
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let names = trees.iter().map(|tree| {
        let manifest = hidl_compiler::build::Recipe::read(tree.manifest.view()).ok()?.manifest;
        Some(format!("{}/", manifest.called()))
    });
    let names: Vec<_> = names.collect();
    for (tree, name) in trees.iter_mut().zip(&names) {
        let documents = tree.documents.iter_mut().filter_map(|document| Some((&document.path, document.source.as_mut().ok()?)));
        for (path, source) in tree.modules.iter_mut().map(|module| (&module.path, &mut module.source)).chain(documents) {
            // The debugger calls a script as the program does, with its package in front.
            let is_it = |given: &str| given == path || name.as_deref().is_some_and(|name| given.strip_prefix(name) == Some(path));
            if let Some((_, text)) = flags.overrides.iter().rev().find(|(path, _)| is_it(path)) {
                source.clone_from(text);
            }
        }
    }
    // One that isn't saved yet belongs to the project as well.
    for (path, source) in &flags.overrides {
        let is_known = trees.iter().zip(&names).any(|(tree, name)| {
            let own = name.as_deref().and_then(|name| path.strip_prefix(name)).unwrap_or(path);
            let of_tree = tree.modules.iter().map(|module| &module.path).chain(tree.documents.iter().map(|document| &document.path));
            own == "project.hor" || of_tree.into_iter().any(|known| known == own || known == path)
        });
        if !is_known && !is_document(path) {
            trees[0].modules.push(Input { path: path.clone(), source: source.clone() });
        }
    }
    trees.iter_mut().for_each(add_layouts);
    let places = names.into_iter().zip(&trees).filter_map(|(name, tree)| Some((name?, folder_of(Path::new(&tree.manifest.path)).to_owned())));
    terminal::set_places(places.collect());
    let lock = if only_resolve {
        None
    } else {
        Some(timed("prepare", || project::prepare(&mut trees, flags))?)
    };
    let res = resolve_trees(&trees)?;
    execute::set_grant(execute::Grant {
        sandbox: flags.sandbox,
        uses: granted_names(&res, &trees[0].manifest.path),
        root: std::path::absolute(project_folder).ok(),
    });
    action(&res, &trees[0].manifest.path, lock.as_deref(), &trees)
}
/// The folder of the project that a scene, a layout or another file without a script belongs to. Only with it can
/// anybody say whether the names in there are right.
fn project_of_document(path: &Path, mode: &str) -> Result<PathBuf, String> {
    let name = terminal::shown(&path.to_string_lossy());
    if mode != "check" {
        return Err(format!("'{name}' has no script to {mode}. Use the folder of its project"));
    }
    project_around(path).ok_or_else(|| format!("'{name}' must be checked with its project, but no parent folder has a project.hor"))
}
/// The nearest folder around a file that is a project.
fn project_around(path: &Path) -> Option<PathBuf> {
    let is_project = |folder: &&Path| folder.join("project.hor").is_file();
    let nearest = |path: &Path| path.ancestors().skip(1).find(is_project).map(Path::to_owned);
    let folder = nearest(path).or_else(|| nearest(&std::path::absolute(path).ok()?))?;
    Some(if folder.as_os_str().is_empty() { PathBuf::from(".") } else { folder })
}
/// The project that a script with tests belongs to, and what it calls the script. The tests see all of the project.
/// `is_new` if its text comes from somewhere else and it needn't be there.
fn project_of_tests(path: &Path, is_new: bool) -> Result<Option<(PathBuf, String)>, String> {
    if !(is_new || path.is_file()) || path.file_name().is_some_and(|name| name == "project.hor") {
        return Ok(None);
    }
    let name = terminal::shown(&path.to_string_lossy());
    let Some(folder) = project_around(path) else {
        if is_new {
            return Ok(None);
        }
        let script = hidl_syntax::parse(&read(path)?, Default::default()).ast;
        if script.top().any(|id| script.scene_test(id).is_some()) {
            return Err(format!("'{name}' has a test in a scene, but no parent folder has a project.hor"));
        }
        return Ok(None);
    };
    let whole = |path: &Path| std::path::absolute(path).map_err(|e| format!("{name}: {e}"));
    let own = whole(path)?.strip_prefix(whole(&folder)?).map_err(|e| format!("{name}: {e}"))?.to_string_lossy().replace('\\', "/");
    // A script in a folder that the project leaves out is one for itself.
    let belongs = !own.split('/').rev().skip(1).any(is_left_out);
    Ok(belongs.then_some((folder, own)))
}
/// The folder a file is in, `.` for a bare file name.
fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
/// Whether `arg` is the switch `name`, and what it says. `--debug=false` is for a project that says otherwise.
fn switch(arg: &std::ffi::OsStr, name: &str) -> Result<Option<bool>, String> {
    let Some(rest) = arg.to_str().and_then(|arg| arg.strip_prefix(name)) else { return Ok(None) };
    match rest {
        "" | "=true" => Ok(Some(true)),
        "=false" => Ok(Some(false)),
        _ if rest.starts_with('=') => Err(format!("C005 `{name}` must be true or false, for example `{name}=false`")),
        _ => Ok(None),
    }
}
const UNNAMED_PROGRAM: &str =
    "The project has no name for the program. Add `name: \"Shop\",` to project.hor or use `-o NAME`";
/// What the player gets to know of the command line, behind `args`. It reads `project.hor` itself.
fn told_to_player(flags: &project::Flags, mut args: Vec<String>) -> Result<Vec<String>, String> {
    if let Some(define) = flags.defines.first() {
        let (name, value) = define.split_once('=').unwrap_or((define, "true"));
        // A text has quotes there.
        let value = match hidl_compiler::build::Data::read(value) {
            Some(_) => value.to_owned(),
            None => format!("{value:?}"),
        };
        return Err(format!(
            "A game with scenes reads its options from project.hor. Add `run: {{ options: {{ {name}: {value} }} }}` there"
        ));
    }
    if let Some(code) = flags.said.code {
        args.extend(["--code".into(), code.name().into()]);
    }
    Ok(args)
}
/// A game that somebody plays takes the files that are saved while it runs. One without a window, also one that writes
/// images, is over before that, and where an editor or a debugger looks into a game, that one saves the files.
fn with_saved_files(mut args: Vec<String>) -> Vec<String> {
    let others = ["--headless-ticks", "--render", "--bridge", "--dap", "--watch"];
    if !args.iter().any(|arg| others.contains(&arg.as_str())) {
        args.push("--watch".into());
    }
    args
}
/// Runs a game in the player, which has the input and output of this program. Gives what it ended with.
fn play(name: &str, folder: &Path, args: &[String]) -> Result<u8, String> {
    let Some(player) = terminal::player() else {
        return Err(format!(
            "{name} is a game with scenes. Run it in Hex with F5, or put `horizon-player` next to `hidl`"
        ));
    };
    let done = std::process::Command::new(&player).arg("--project").arg(folder).args(args).status();
    let done = done.map_err(|e| format!("{}: {e}", player.display()))?;
    Ok(done.code().map_or(1, |code| (code & 0xff) as u8))
}
/// Whether the program shows a window of its own, with `ui.run`.
fn shows_a_window(res: &Resolution<'_>) -> bool {
    use hidl_compiler::packages::{windows, written};
    res.files.iter().any(|file| !written::is_ours(file) && windows::shows_one(file.source))
}
/// Runs or debugs a program with windows in the program beside this one that has some, with the same command line. Nothing if it has none,
/// or if this is that program.
fn with_windows(res: &Resolution<'_>, args: &[std::ffi::OsString]) -> Result<Option<u8>, String> {
    if hidl_std::ui::has_host() || !shows_a_window(res) {
        return Ok(None);
    }
    let Some(app) = terminal::beside("horizon-app") else {
        return Err("`horizon-app` not found. Apps with a window need it next to `hidl`".into());
    };
    let done = std::process::Command::new(&app).args(args).status().map_err(|e| format!("{}: {e}", app.display()))?;
    Ok(Some(done.code().map_or(1, |code| (code & 0xff) as u8)))
}
/// The name of a project that begins with a scene, and has no function to begin with.
fn game<'a>(res: &'a Resolution<'_>, root: &str) -> Option<&'a str> {
    let manifest = res.project.as_ref()?.manifests.values().find(|m| m.path == root)?;
    (manifest.entry_scene.is_some() && manifest.entry.is_none()).then_some(manifest.name.as_str())
}
/// Puts spaces and line breaks where they belong, in one file or in all of a folder.
fn layout(path: &Path, check: bool) -> Result<u8, String> {
    let mut files = vec![];
    let mut todo = vec![path.to_owned()];
    while let Some(path) = todo.pop() {
        if !path.is_dir() {
            files.push(path);
            continue;
        }
        for entry in fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            let entry = entry.map_err(|e| e.to_string())?.path();
            let name = entry.file_name().and_then(|name| name.to_str()).unwrap_or("");
            let own = entry.is_dir() && !entry.is_symlink() && !is_left_out(name);
            if own || name.ends_with(".hor") && name != "project.lock.hor" {
                todo.push(entry);
            }
        }
    }
    files.sort();
    let mut changed = 0;
    for path in &files {
        let input = read(path)?;
        let parsed = hidl_syntax::parse(&input, hidl_syntax::ParseOptions { retain_trivia: true });
        let name = terminal::shown(&path.to_string_lossy());
        if let Some(e) = parsed.errors.first() {
            let (line, col) = line_col(&input, e.span.start);
            let mut message = format!("{name}:{line}:{col}: error[{}]: {}", e.code, e.message);
            if let Some(s) = snippet(&input, e.span.start, e.span.end) {
                message.push('\n');
                message.push_str(&s);
            }
            return Err(message);
        }
        let output = hidl_syntax::format(&parsed.ast);
        if input == output {
            continue;
        }
        changed += 1;
        if check {
            println!("{name} isn't formatted");
        } else {
            fs::write(path, output).map_err(|e| format!("{name}: {e}"))?;
            println!("{name}");
        }
    }
    let all = terminal::count(files.len(), "file");
    println!("{changed} of {all} {}", if check { "to format" } else { "changed" });
    Ok(u8::from(check && changed > 0))
}
/// The capability names a project asks for with `uses:`. An app keeps its UI.
fn granted_names(res: &Resolution<'_>, manifest_path: &str) -> Option<Vec<String>> {
    let manifest = res
        .project
        .as_ref()?
        .manifests
        .values()
        .find(|m| m.path == manifest_path)?;
    let mut names = manifest.uses.clone()?;
    if manifest.entry_scene.is_some() {
        names.push("ui".into());
    }
    Some(names)
}
/// How many scripts somebody wrote, without those of the library.
fn own_files(res: &Resolution<'_>) -> usize {
    res.files.iter().filter(|file| !hidl_compiler::packages::written::is_ours(file) && !layouts::is_made(file.source)).count()
}
fn resolve_trees(trees: &[SourceTree]) -> Result<Resolution<'_>, String> {
    timed("resolve", || link_trees(trees).map(Linked::whole))
}
/// The files of a project with what each declares.
fn link_trees(trees: &[SourceTree]) -> Result<Linked<'_>, String> {
    let sources: Vec<Vec<_>> = trees
        .iter()
        .map(|t| t.modules.iter().map(Input::view).collect())
        .collect();
    let packages: Vec<_> = trees
        .iter()
        .zip(&sources)
        .map(|(tree, modules)| Package {
            manifest: tree.manifest.view(),
            modules,
        })
        .collect();
    let names = schema::host_names(is_3d(trees));
    Linked::for_program(&packages, names).map_err(|errors| {
        let source = |path: &str| {
            trees
                .iter()
                .flat_map(|t| std::iter::once(&t.manifest).chain(&t.modules))
                .find(|i| i.path == path)
                .map(|i| i.source.as_str())
        };
        errors
            .iter()
            .map(|e| match source(&e.path) {
                Some(text) => {
                    let (line, col) = line_col(text, e.start);
                    let mut out = format!("{}:{line}:{col}: error[{}]: {}", terminal::shown(&e.path), e.code, e.message);
                    if let Some(s) = snippet(text, e.start, e.end) {
                        out.push('\n');
                        out.push_str(&s);
                    }
                    out
                }
                None => format!("{}:{}..{} {} {}", e.path, e.start, e.end, e.code, e.message),
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}
/// `path:line:col` (1-based, columns in characters) for a byte offset.
pub(crate) fn line_col(source: &str, offset: usize) -> (usize, usize) {
    Text::new(Module { path: "", source }).place(offset)
}
/// The line that a place begins in, with a mark below it.
pub(crate) fn snippet(source: &str, start: usize, end: usize) -> Option<String> {
    Text::new(Module { path: "", source }).marked(start, end)
}
fn resolve_typing_config(
    res: &Resolution<'_>,
    root: &str,
    flags: &project::Flags,
) -> (hidl_compiler::TypingMode, Vec<String>) {
    let mut allow_loose = Vec::new();
    if res.project.is_some()
        && let Ok(source) = read(Path::new(root))
        && let Ok(recipe) = hidl_compiler::build::Recipe::read(Module {
            path: root,
            source: &source,
        })
    {
        allow_loose = recipe.allow_loose;
    }
    (flags.typing.unwrap_or_else(|| execute::typing_of(res, root)), allow_loose)
}

fn collect_project_diagnostics(
    res: &Resolution<'_>,
    typing_mode: hidl_compiler::TypingMode,
    allow_loose: &[String],
) -> Vec<hidl_compiler::Diagnostic> {
    let mut out = hidl_compiler::isolation::check(res);
    for report in hidl_compiler::types::check_with_mode(res, typing_mode, allow_loose) {
        let mut diag = report.diagnostic;
        diag.severity = match report.severity {
            hidl_compiler::TypeSeverity::Warning => hidl_compiler::Severity::Warning,
            hidl_compiler::TypeSeverity::Error => hidl_compiler::Severity::Error,
        };
        out.push(diag);
    }
    out
}

fn format_diagnostic_human(files: &[Text<'_>], e: &hidl_compiler::Diagnostic) -> String {
    let location = |site: Site| {
        let file = &files[site.file];
        let (line, col) = file.place(site.span.start);
        format!("{}:{line}:{col}", terminal::shown(file.path))
    };
    let mut lines = vec![format!(
        "{}: {}[{}]: {}",
        location(e.site),
        e.severity.label(),
        e.code,
        e.told()
    )];
    if let Some(s) = files[e.site.file].marked(e.site.span.start, e.site.span.end) {
        lines.push(s);
    }
    if let Some(cost) = &e.cost {
        lines.push(format!("  cost: {cost}"));
    }
    for (site, msg) in &e.related_messages {
        lines.push(format!("  related {}: {msg}", location(*site)));
    }
    for &site in &e.related {
        if !e.related_messages.iter().any(|(s, _)| *s == site) {
            lines.push(format!("  related {}", location(site)));
        }
    }
    if let Some(help) = &e.help {
        lines.push(format!("  help: {help}"));
    }
    for fix in &e.fixes {
        lines.push(format!("  fix: {}", fix.title));
    }
    lines.join("\n")
}

fn format_diagnostic_json(files: &[Text<'_>], e: &hidl_compiler::Diagnostic) -> String {
    use hidl_services::lsp::json::Json;

    let span_fields = |site: Site| {
        let file = &files[site.file];
        let [(line, col), (end_line, end_col)] = file.places(site.span);
        (terminal::shown(file.path), line, col, end_line, end_col)
    };
    let (file, line, col, end_line, end_col) = span_fields(e.site);
    let mut o = Json::object();
    o.insert("code", Json::from(e.code));
    o.insert("severity", Json::from(e.severity.label()));
    o.insert("file", Json::from(file));
    o.insert("line", Json::from(line));
    o.insert("col", Json::from(col));
    o.insert("end_line", Json::from(end_line));
    o.insert("end_col", Json::from(end_col));
    o.insert("message", Json::from(e.told()));
    o.insert("suggestion", e.suggestion.as_deref().map_or(Json::Null, Json::from));
    o.insert("help", e.help.as_deref().map_or(Json::Null, Json::from));
    o.insert("cost", e.cost.as_deref().map_or(Json::Null, Json::from));
    o.insert("hot", Json::Bool(e.hot));

    let mut related = Vec::new();
    for (site, msg) in &e.related_messages {
        let (rf, rl, rc, rel, rec) = span_fields(*site);
        let mut r = Json::object();
        r.insert("file", Json::from(rf));
        r.insert("line", Json::from(rl));
        r.insert("col", Json::from(rc));
        r.insert("end_line", Json::from(rel));
        r.insert("end_col", Json::from(rec));
        r.insert("message", Json::from(msg.as_str()));
        related.push(r);
    }
    for &site in &e.related {
        if !e.related_messages.iter().any(|(s, _)| *s == site) {
            let (rf, rl, rc, rel, rec) = span_fields(site);
            let mut r = Json::object();
            r.insert("file", Json::from(rf));
            r.insert("line", Json::from(rl));
            r.insert("col", Json::from(rc));
            r.insert("end_line", Json::from(rel));
            r.insert("end_col", Json::from(rec));
            r.insert("message", Json::from("related site"));
            related.push(r);
        }
    }
    o.insert("related", Json::array(related));

    let fixes = e
        .fixes
        .iter()
        .map(|fix| {
            let mut f = Json::object();
            f.insert("title", Json::from(fix.title.as_str()));
            let app = match fix.applicability {
                hidl_compiler::Applicability::MachineApplicable => "machine_applicable",
                hidl_compiler::Applicability::MaybeIncorrect => "maybe_incorrect",
                hidl_compiler::Applicability::Manual => "manual",
            };
            f.insert("applicability", Json::from(app));
            let edits = fix
                .edits
                .iter()
                .map(|(site, new_text)| {
                    let (ef, el, ec, eel, eec) = span_fields(*site);
                    let mut ed = Json::object();
                    ed.insert("file", Json::from(ef));
                    ed.insert("line", Json::from(el));
                    ed.insert("col", Json::from(ec));
                    ed.insert("end_line", Json::from(eel));
                    ed.insert("end_col", Json::from(eec));
                    ed.insert("new_text", Json::from(new_text.as_str()));
                    ed
                })
                .collect();
            f.insert("edits", Json::array(edits));
            f
        })
        .collect();
    o.insert("fixes", Json::array(fixes));

    String::from_utf8(o.to_bytes()).unwrap_or_default()
}

/// Emit diagnostics according to `flags.message_format` and `--deny-warnings`.
/// Returns `Ok(true)` if execution should exit non-zero (used in JSON mode so no extra
/// non-JSON error text is printed), `Err(msg)` on fatal errors in human mode, or `Ok(false)`
/// when execution may proceed.
fn emit_diagnostics(
    res: &Resolution<'_>,
    diags: &[hidl_compiler::Diagnostic],
    flags: &project::Flags,
    json_to_stdout: bool,
) -> Result<bool, String> {
    emit_diagnostics_in(&texts(res), diags, flags, json_to_stdout)
}
/// What is said of a script that was made of a layout is said of the layout. A style that stands in three parts has a mistake once,
/// and nobody can change the script.
fn of_layouts(files: &[Text<'_>], diags: &[hidl_compiler::Diagnostic]) -> Vec<hidl_compiler::Diagnostic> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = diags.to_vec();
    out.retain_mut(|diag| {
        let file = &files[diag.site.file];
        if !file.is_made() {
            return true;
        }
        diag.fixes.clear();
        seen.insert((diag.site.file, file.places(diag.site.span), diag.code, diag.message.clone()))
    });
    out
}
/// The same for files that aren't those of a program.
fn emit_diagnostics_in(
    files: &[Text<'_>],
    diags: &[hidl_compiler::Diagnostic],
    flags: &project::Flags,
    json_to_stdout: bool,
) -> Result<bool, String> {
    if diags.is_empty() {
        return Ok(false);
    }
    let diags = &of_layouts(files, diags)[..];
    let is_fatal = |d: &hidl_compiler::Diagnostic| {
        d.severity.is_error()
            || (flags.deny_warnings && d.severity == hidl_compiler::Severity::Warning)
    };
    match flags.message_format {
        project::MessageFormat::Json => {
            let mut fatal = false;
            for d in diags {
                if is_fatal(d) {
                    fatal = true;
                }
                let line = format_diagnostic_json(files, d);
                if json_to_stdout {
                    println!("{line}");
                } else {
                    eprintln!("{line}");
                }
            }
            Ok(fatal)
        }
        project::MessageFormat::Human => {
            let mut fatal_lines = Vec::new();
            for d in diags {
                let formatted = format_diagnostic_human(files, d);
                if is_fatal(d) {
                    fatal_lines.push(formatted);
                } else {
                    eprintln!("{formatted}");
                }
            }
            if !fatal_lines.is_empty() {
                return Err(fatal_lines.join("\n"));
            }
            Ok(false)
        }
    }
}

fn fmt_duration_us(us: f64) -> String {
    if us >= 1_000.0 {
        format!("{:.3} ms", us / 1_000.0)
    } else {
        format!("{us:.1} us")
    }
}

fn bench_aot(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<u8, String> {
    let usage = "usage: hidl bench [--runs N] [--compare-aot] [INPUT [DEPENDENCY_ROOT ...]]";
    let mut runs: usize = 15;
    let mut paths = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--compare-aot" {
            continue;
        }
        if arg == "--runs" {
            let raw = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or("C005 expected run count after --runs")?;
            runs = raw
                .parse::<usize>()
                .ok()
                .filter(|&n| n > 0)
                .ok_or("C005 expected positive integer after --runs")?;
            continue;
        }
        if arg.to_string_lossy().starts_with('-') {
            return Err(usage.into());
        }
        paths.push(PathBuf::from(arg));
    }
    if paths.is_empty() {
        paths.push(PathBuf::from("."));
    }
    let flags = project::Flags {
        profile: hidl_compiler::Profile::Release,
        ..project::Flags::default()
    };
    with_sources(&paths, false, &flags, |res, root, _, _| {
        diagnostics(res, &res.errors)?;
        let launch = execute::link(res, root, "run", hidl_compiler::Profile::Release)?;
        let entry_id = launch.entry;
        let entry_name = entry_id
            .and_then(|id| launch.program.entry(id))
            .map(|e| e.name.as_str())
            .unwrap_or("main")
            .to_owned();

        // Precompile the `.hni` NativeAOT image once.
        let aot_compile_start = std::time::Instant::now();
        let aot_report = hidl_aot::compile_aot_image(&launch.program)?;
        let aot_compile_us = aot_compile_start.elapsed().as_secs_f64() * 1e6;
        let native_count = aot_report.functions.iter().filter(|f| f.native).count();
        let simd_count = aot_report.functions.iter().filter(|f| f.simd).count();
        let total_fns = aot_report.functions.len();

        // What each run printed, compared like the results.
        let mut vm_output = Vec::new();
        let mut aot_output = Vec::new();

        // (1) Cold Without NativeAOT: Source -> Bytecode VM.
        let vm_cold_start = std::time::Instant::now();
        let vm_cold_result = if res.project.is_none() {
            let views: Vec<Module<'_>> = res
                .files
                .iter()
                .map(|f| Module {
                    path: &f.path,
                    source: f.source,
                })
                .collect();
            let cold_res = resolve(&views);
            let cold_launch =
                execute::link(&cold_res, root, "run", hidl_compiler::Profile::Release)?;
            execute::interpret(&cold_launch.program, cold_launch.entry, &[], &mut vm_output)?
        } else {
            let cold_launch = execute::link(res, root, "run", hidl_compiler::Profile::Release)?;
            execute::interpret(&cold_launch.program, cold_launch.entry, &[], &mut vm_output)?
        };
        let vm_cold_us = vm_cold_start.elapsed().as_secs_f64() * 1e6;

        // (2) Cold With NativeAOT: Precompiled `.hni` Image -> Native Execution.
        let aot_cold_start = std::time::Instant::now();
        let loaded = hidl_aot::LoadedAotImage::from_bytes(&aot_report.image_bytes)?;
        let aot_cold_result =
            execute::invoke_loaded_aot(&loaded, entry_id, &[], &mut aot_output)?;
        let aot_cold_us = aot_cold_start.elapsed().as_secs_f64() * 1e6;

        if vm_cold_result != aot_cold_result {
            return Err(format!(
                "AOT and VM results differ: vm={vm_cold_result:?} aot={aot_cold_result:?}"
            ));
        }
        if vm_output != aot_output {
            return Err("AOT and VM output differs".into());
        }

        // Warm iterations (median of `runs`).
        let mut vm_samples = Vec::with_capacity(runs);
        let mut aot_samples = Vec::with_capacity(runs);
        for _ in 0..runs {
            let t0 = std::time::Instant::now();
            vm_output.clear();
            let v = execute::interpret(&launch.program, entry_id, &[], &mut vm_output)?;
            vm_samples.push(t0.elapsed().as_secs_f64() * 1e6);

            aot_output.clear();
            let t1 = std::time::Instant::now();
            let a = execute::invoke_loaded_aot(&loaded, entry_id, &[], &mut aot_output)?;
            aot_samples.push(t1.elapsed().as_secs_f64() * 1e6);

            if v != a || vm_output != aot_output {
                return Err(format!(
                    "AOT and VM results differ after warmup: vm={v:?} aot={a:?}"
                ));
            }
        }
        vm_samples.sort_by(f64::total_cmp);
        aot_samples.sort_by(f64::total_cmp);
        let vm_warm_us = vm_samples[runs / 2];
        let aot_warm_us = aot_samples[runs / 2];

        let cold_speedup = if aot_cold_us > 0.0 {
            vm_cold_us / aot_cold_us
        } else {
            1.0
        };
        let warm_speedup = if aot_warm_us > 0.0 {
            vm_warm_us / aot_warm_us
        } else {
            1.0
        };

        println!("HIDL NativeAOT vs Bytecode VM Benchmark ({root}, entry={entry_name})");
        println!(
            "  AOT image: {} bytes, digest={:016x}, {native_count}/{total_fns} native ({simd_count} SIMD), compile={}",
            aot_report.image_bytes.len(),
            aot_report.program_digest,
            fmt_duration_us(aot_compile_us),
        );
        println!(
            "  {:<28} | {:>12} | {:>12} | {:>8}",
            "Phase", "Without AOT", "With AOT", "Speedup"
        );
        println!("  {:-<28}-+-{:-<12}-+-{:-<12}-+-{:-<8}", "", "", "", "");
        println!(
            "  {:<28} | {:>12} | {:>12} | {:>7.2}x",
            "Cold (load+compile+run)",
            fmt_duration_us(vm_cold_us),
            fmt_duration_us(aot_cold_us),
            cold_speedup
        );
        println!(
            "  {:<28} | {:>12} | {:>12} | {:>7.2}x",
            format!("Warm median ({runs} runs)"),
            fmt_duration_us(vm_warm_us),
            fmt_duration_us(aot_warm_us),
            warm_speedup
        );
        println!("  Result verified identical: {aot_cold_result:?}");
        Ok(0)
    })
}

/// Whether a project wants to hear of S007 each time. Making machine code takes a while, so otherwise only
/// `--perf-report` does it.
fn asks_for_machine_code(res: &Resolution<'_>) -> bool {
    use hidl_compiler::packages::LintLevel;
    let mut projects = res.project.iter().flat_map(|project| project.manifests.values());
    projects.any(|manifest| matches!(manifest.lints.get("S007"), Some(LintLevel::Warn | LintLevel::Deny)))
}

/// The functions that a built program doesn't have as machine code.
fn interpreted(
    res: &Resolution<'_>,
    mir: &hidl_compiler::mir::Module,
    functions: &[hidl_aot::AotFunctionReport],
) -> Vec<hidl_compiler::Diagnostic> {
    // In the order of the module, since names repeat between classes and files. What stands outside of all functions runs
    // once and never has machine code, so nobody can do anything about it. Nor about what the compiler adds around a hook or a
    // `once`, whose own function is told of.
    let is_own = |function: &hidl_compiler::mir::Function| function.name != "<init>" && !function.name.starts_with("$hidl.");
    // Nor about a parameter that isn't written anywhere.
    let is_written = |function: &hidl_compiler::mir::Function, compiled: &hidl_aot::AotFunctionReport| {
        let reason = compiled.fallback_reason.as_deref().unwrap_or_default();
        let index = reason.strip_prefix("parameter ").and_then(|rest| rest.split(' ').next()?.parse::<usize>().ok());
        let file = res.files.get(function.source.0 as usize);
        let (Some(index), Some(file)) = (index, file) else { return true };
        hidl_compiler::perf::is_written_parameter(file, function, index.saturating_sub(1))
    };
    let slow = mir.functions.values().zip(functions);
    let slow = slow.filter(|(function, compiled)| !compiled.native && is_own(function) && is_written(function, compiled));
    let hint = |(function, compiled): (&hidl_compiler::mir::Function, &hidl_aot::AotFunctionReport)| {
        let reason = compiled.fallback_reason.as_deref().unwrap_or("it uses a construct that can't be compiled to machine code yet");
        let site = Site { file: function.source.0 as usize, span: function.span };
        site.hint("S007", format!("`{}` can't be compiled to machine code and is interpreted in built programs: {reason}", function.name))
    };
    slow.map(hint).collect()
}

fn print_perf_report(mir: &hidl_compiler::mir::Module, functions: &[hidl_aot::AotFunctionReport], diags: &[hidl_compiler::Diagnostic]) {
    let mut fn_count = 0usize;
    let mut hot_count = 0usize;
    let mut total_ops = 0usize;
    let mut total_static = 0usize;
    let mut aot_native_count = 0usize;
    let mut aot_simd_count = 0usize;
    println!("Performance report:");
    for (fn_id, func) in mir.functions.iter() {
        fn_count += 1;
        let path = mir
            .files
            .get(func.source)
            .map_or("<unknown>", |f| f.path.as_str());
        let ops = func.insts.len();
        let dyn_ops = func
            .insts
            .values()
            .filter(|inst| func.values[inst.result].ty == hidl_compiler::mir::Type::Dynamic)
            .count();
        let static_ops = ops.saturating_sub(dyn_ops);
        total_ops += ops;
        total_static += static_ops;
        let is_hot = mir.thread_functions.contains(&fn_id)
            || func.name.contains("fixed_tick")
            || func.name.contains("frame_tick")
            || func.name.contains("tick")
            || diags.iter().any(|d| {
                d.hot
                    && d.site.file == func.source.0 as usize
                    && d.site.span.start >= func.span.start
                    && d.site.span.end <= func.span.end
            });
        if is_hot {
            hot_count += 1;
        }
        let pct = if ops == 0 {
            100.0
        } else {
            (static_ops as f64 / ops as f64) * 100.0
        };
        let heat = if is_hot { "hot" } else { "cold" };
        let aot_badge = match functions.get(fn_id.0 as usize) {
            Some(r) if r.native && r.simd => {
                aot_native_count += 1;
                aot_simd_count += 1;
                "[AOT+SIMD]".to_owned()
            }
            Some(r) if r.native => {
                aot_native_count += 1;
                "[AOT]".to_owned()
            }
            Some(r) => {
                let reason = r
                    .fallback_reason
                    .as_deref()
                    .unwrap_or("unsupported construct");
                format!("[VM-Fallback: {reason}]")
            }
            None => "[VM-Fallback: not lowered]".to_owned(),
        };
        println!(
            "  {path}::{} [{heat}] {aot_badge}: {static_ops}/{ops} static ops ({pct:.0}%), {dyn_ops} dynamic",
            func.name
        );
    }
    let overall_pct = if total_ops == 0 {
        100.0
    } else {
        (total_static as f64 / total_ops as f64) * 100.0
    };
    let count = |code: &str| diags.iter().filter(|d| d.code.starts_with(code)).count();
    println!(
        "Summary: {fn_count} functions ({hot_count} hot), {aot_native_count}/{fn_count} AOT ({aot_simd_count} SIMD), {total_static}/{total_ops} static ops ({overall_pct:.0}%), {} ({} of them S007)",
        terminal::count(count("S"), "performance hint"),
        count("S007")
    );
}

fn diagnostics(res: &Resolution<'_>, errors: &[hidl_compiler::Diagnostic]) -> Result<(), String> {
    if !errors.is_empty() {
        let (files, mut fatal) = (texts(res), Vec::new());
        for e in errors {
            let formatted = format_diagnostic_human(&files, e);
            if e.severity.is_error() {
                fatal.push(formatted);
            } else {
                eprintln!("{formatted}");
            }
        }
        if !fatal.is_empty() {
            return Err(fatal.join("\n"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_game_that_is_played_takes_saved_files() {
        let told = |args: &[&str]| super::with_saved_files(args.iter().map(|arg| arg.to_string()).collect()).join(" ");
        assert_eq!(told(&["--scene", "scenes/Cave.scene.hor"]), "--scene scenes/Cave.scene.hor --watch");
        assert_eq!(told(&["--headless-ticks", "600"]), "--headless-ticks 600");
        assert_eq!(told(&["--render", "shots"]), "--render shots");
        assert_eq!(told(&["--headless-ticks", "600", "--watch"]), "--headless-ticks 600 --watch");
    }
    #[test]
    fn guide_tracks_executed_sources() {
        let docs = include_str!("../../../../docs/agent/language/cli.md").replace("\r\n", "\n");
        let fragments = docs
            .split("```hor file=tool/")
            .skip(1)
            .map(|s| s.split_once("```").unwrap().0.split_once('\n').unwrap().1.trim())
            .collect::<Vec<_>>();
        let sources = [
            include_str!("../tests/fixtures/tool/project.hor"),
            include_str!("../tests/fixtures/tool/start.hor"),
        ]
        .map(|s| s.trim().replace("\r\n", "\n"));
        assert_eq!(fragments, sources);
    }
}
