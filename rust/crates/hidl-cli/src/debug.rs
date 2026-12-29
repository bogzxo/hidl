//! `hidl debug` / `hidl dap`: a zero-config DAP session. The debuggee is
//! compiled when the client's `launch` arrives, from the path given on the
//! command line or, failing that, the request's `program`, so an editor can
//! start the adapter and press F5 on any `.hor` file: a standalone script
//! or a project. Compile errors become the failed `launch` response.
use super::*;
use crate::testing::alone::{Asked, Ready};
use hidl_compiler::{Profile, Program, mir::FnId};
use hidl_debug::dap::{Launch, LaunchRequest};
use std::sync::Arc;

struct Built {
    program: Arc<Program>,
    entry: Option<FnId>,
    /// What the test needs that runs in place of `main`.
    test: Option<Ready>,
}

pub(crate) struct CliLauncher {
    /// Paths from the command line; empty to take `program`.
    pinned: Vec<PathBuf>,
    /// Arguments after `--`, used when the request has no `args`.
    cli_args: Vec<String>,
    flags: project::Flags,
    paths: Vec<PathBuf>,
    args: Vec<String>,
    /// What the program reads from its terminal.
    input: Option<String>,
    limits: hidl_runtime::vm::Limits,
    /// The test that is asked for.
    test: Option<Asked>,
    built: Option<Built>,
    /// Folders module paths are relative to, for absolute source paths.
    roots: Vec<PathBuf>,
    /// Tracks a failed launch target so repeated launch polls do not re-compile or re-emit errors.
    failed_launch: Option<(Vec<PathBuf>, Option<String>, Option<String>, Option<Asked>)>,
}

impl CliLauncher {
    pub(crate) fn new(pinned: Vec<PathBuf>, cli_args: Vec<String>, flags: project::Flags) -> Self {
        Self {
            pinned,
            cli_args,
            flags,
            paths: vec![],
            args: vec![],
            input: None,
            limits: execute::limits(),
            test: None,
            built: None,
            roots: vec![],
            failed_launch: None,
        }
    }
    /// `Err` says why the scripts don't compile, and `Ok(Err)` why the test in them can't start.
    fn build(&mut self) -> Result<Result<(), String>, String> {
        if let Some(path) = self.paths.first() {
            self.flags.settle(path);
        }
        let (program, entry, found) = with_sources(&self.paths, false, &self.flags, |res, root, _, trees| {
            // Whoever tries something out here knows that it isn't finished.
            let errors: Vec<_> = res.errors.iter().filter(|error| error.severity.is_error()).cloned().collect();
            diagnostics(res, &errors)?;
            let Some(asked) = &self.test else {
                let launch = execute::link(res, root, "debug", Profile::Debug)?;
                return Ok((launch.program, launch.entry, None));
            };
            let launch = execute::link_tests(res, root)?;
            let found = asked.find(res, root, trees, &launch.program, &launch.tests);
            Ok((launch.program, None, Some(found)))
        })?;
        let mut built = Built { program, entry, test: None };
        if let (Some(asked), Some(found)) = (&self.test, found) {
            let before = self.built.as_ref().and_then(|built| built.test.as_ref());
            let ready = found.and_then(|found| Ok((found.id, asked.prepare(&built.program, found, before, self.flags.test_limit)?)));
            let (id, ready) = match ready {
                Ok(ready) => ready,
                Err(why) => return Ok(Err(why)),
            };
            (built.entry, built.test) = (Some(id), Some(ready));
        }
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
        Ok(Ok(()))
    }
    /// The program as built, ready to run. A session hands its compiled code on
    /// to the machine that replaces its own.
    fn target(&self, compiled: bool) -> Result<hidl_debug::Target, String> {
        let Built { program, entry, test } = self.built.as_ref().ok_or("program not built")?;
        let mut vm = match (test, entry) {
            (Some(ready), &Some(id)) => ready.machine(program, self.limits, id)?,
            _ => execute::machine_with(program, self.limits)?,
        };
        if let Some(input) = &self.input {
            vm.heap_mut().set_input(input);
        }
        if compiled && !self.flags.force_vm {
            compile(&mut vm);
        }
        let args = if test.is_some() { vec![] } else { execute::arguments(&mut vm, *entry, &self.args)? };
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
    let meta = fs::metadata(&path).map_err(|e| format!("{raw}: can't open the program: {e}"))?;
    if meta.is_dir() {
        if !path.join("project.hor").is_file() {
            return Err(format!(
                "{raw}: a folder requires a project.hor. Use a .hor file instead"
            ));
        }
        return Ok(path);
    }
    if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("hor")) {
        return Err(format!("{raw}: the HIDL debugger only runs .hor files"));
    }
    Ok(path)
}

impl Launch for CliLauncher {
    fn rebuilds(&self) -> bool {
        true
    }
    fn skips_waits(&self) -> bool {
        self.test.is_some()
    }
    fn rest(&mut self, vm: &mut hidl_runtime::Vm) -> bool {
        // A request of the client wakes no window, so somebody has to look for one.
        const MOST: std::time::Duration = std::time::Duration::from_millis(10);
        hidl_std::ui::rest(vm, vm.quiet_for().map_or(MOST, |quiet| quiet.min(MOST)))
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
            // A script of a project has the name of its package in front.
            .or_else(|| std::path::absolute(terminal::shown(program_path)).ok().filter(|path| path.is_file()))
            .or_else(|| self.roots.first().map(|r| r.join(relative)))
            .map(|p| p.display().to_string())
    }
    fn launch(&mut self, request: &LaunchRequest) -> Result<hidl_debug::Target, String> {
        self.flags.overrides.clear();
        let test = request.test.clone().or_else(|| self.flags.only.clone());
        self.test = test.map(|test| Asked { test, seed: request.seed.or(self.flags.seed), file: None });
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
            if self.test.is_none()
                && let Some((name, folder)) = game(Path::new(p))
            {
                let folder = folder.display();
                return Err(format!("{name} is a game. Debug it with `hidl debug \"{folder}\"`"));
            }
            vec![program(p)?]
        } else {
            vec![PathBuf::from(".")]
        };
        if let (Some(test), [path]) = (&mut self.test, &mut self.paths[..])
            && let Some((project, script)) = project_of_tests(path, request.source.is_some())?
        {
            *path = project;
            for (name, _) in &mut self.flags.overrides {
                name.clone_from(&script);
            }
            test.file = Some(script);
        }
        self.args = if request.args.is_empty() {
            self.cli_args.clone()
        } else {
            request.args.clone()
        };
        self.input.clone_from(&request.input);
        self.limits = execute::limits();
        if let Some(n) = request.step_limit {
            self.limits.steps = n;
        }
        let key = (
            self.paths.clone(),
            request.program.clone(),
            request.source.clone(),
            self.test.clone(),
        );
        if self.failed_launch.as_ref() == Some(&key) {
            return Err("launch stopped because of the compile error above".to_owned());
        }
        self.built = None;
        if let Err(err) = self.build().and_then(|test| test) {
            self.failed_launch = Some(key);
            return Err(err);
        }
        self.failed_launch = None;
        self.target(true)
    }
    fn fresh(&mut self) -> Result<hidl_debug::Target, String> {
        if self.built.is_none() {
            return Err("program not built".to_owned());
        }
        self.target(false)
    }
    fn recompile(&mut self, path: &str, source: &str) -> Result<hidl_debug::Target, String> {
        let previous = self.flags.overrides.clone();
        self.flags.overrides.retain(|(p, _)| p != path);
        self.flags.overrides.push((path.to_owned(), source.to_owned()));
        let built = match self.build() {
            Ok(built) => built,
            Err(e) => Err(format!("the change doesn't compile:\n{e}")),
        };
        if built.is_err() {
            self.flags.overrides = previous;
        }
        built.and_then(|()| self.target(true))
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

#[cfg(test)]
mod tests {
    use super::*;
    use hidl_runtime::vm::{Status, Vm};
    use hidl_std::ui::{self, Host, Part, Window};
    use serde_json::{Value as J, json};
    use std::io::{Read, Write};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    const PROJECT: &str = "project { name: \"Notes\", namespace: Notes, version: 1.0.0, entry: Notes.main, typing: checked, }";
    const PROGRAM: &str = "namespace Notes;

class Notebook {
public:
    var notes: list<text> = [];
    func add() {
        let title = $\"Note {this.notes.length + 1}\";
        this.notes.push(title);
    }
}

func main(): int {
    let app = Notebook();
    ui.run(app, layouts.main, title: \"Notes\");
    app.notes.length
}
";
    const LAYOUT: &str = "layout for Notebook
stack main {
    label count { $\"{notes.length}\" },
    button add { label: \"Add\", on_pressed: add() },
}
";

    /// The two ends of a pipe in memory.
    struct Reads(Receiver<Vec<u8>>, Vec<u8>);
    struct Writes(Sender<Vec<u8>>);

    impl Read for Reads {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            if self.1.is_empty() {
                self.1 = self.0.recv().unwrap_or_default();
            }
            let n = into.len().min(self.1.len());
            into[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }

    impl Write for Writes {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let _ = self.0.send(bytes.to_vec());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Presses the button so many times, one after the other, and closes the window then.
    struct Presses {
        left: usize,
        window: Option<Window>,
        shown: Sender<String>,
    }

    impl Host for Presses {
        fn rest(&mut self, vm: &mut Vm, _: Duration) {
            self.window = self.window.take().or_else(ui::wanted);
            let Some(window) = &self.window else { return };
            assert_eq!(vm.status(), Status::Ready, "a call that stands still has the thread for itself");
            let drawn = vm.debug_unseen(|vm| ui::draw(vm, window.layout.handle(), &[])).unwrap();
            let parts = &drawn.root.as_ref().unwrap().children;
            let named = |name: &str| parts.iter().find(|part: &&Part| part.name == name).unwrap();
            let count = named("count").properties.iter().find(|(name, _)| name == "text").and_then(|(_, text)| text.text());
            self.shown.send(count.unwrap().to_owned()).unwrap();
            if self.left == 0 {
                self.window.take().unwrap().close(0);
                return;
            }
            self.left -= 1;
            let (_, at) = named("add").events.iter().find(|(name, _)| name == "on_pressed").unwrap();
            crate::begin(vm, "pressed", drawn.calls[*at].handle(), &[]).unwrap();
        }
    }

    struct Client {
        send: Sender<Vec<u8>>,
        said: std::io::BufReader<Reads>,
        seq: u64,
    }

    impl Client {
        fn ask(&mut self, command: &str, arguments: J) {
            self.seq += 1;
            let body = json!({"seq":self.seq,"type":"request","command":command,"arguments":arguments}).to_string();
            self.send.send(format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()).unwrap();
        }
        /// The next message that is `what`, an event or the answer to a command.
        fn next(&mut self, what: &str) -> J {
            use std::io::BufRead;
            loop {
                let (mut head, mut empty) = (String::new(), String::new());
                self.said.read_line(&mut head).unwrap();
                self.said.read_line(&mut empty).unwrap();
                let size = head.trim().strip_prefix("Content-Length: ").unwrap_or_else(|| panic!("no {what} came")).parse().unwrap();
                let mut body = vec![0; size];
                self.said.read_exact(&mut body).unwrap();
                let message: J = serde_json::from_slice(&body).unwrap();
                assert_ne!(message["success"], false, "{message}");
                if message["event"] == what || message["command"] == what {
                    return message["body"].clone();
                }
            }
        }
    }

    /// A process debugs one project and keeps where its files are, so the tests take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Debugs the program with whoever `host` makes before its window.
    fn debugged(host: impl FnOnce() -> Option<Box<dyn Host>> + Send + 'static, scenario: impl FnOnce(&mut Client, &Path)) {
        let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let folder = tempfile::Builder::new().prefix("hidl debug").tempdir().unwrap();
        for (file, text) in [("project.hor", PROJECT), ("scripts/Main.hor", PROGRAM), ("layouts/main.layout.hor", LAYOUT)] {
            fs::create_dir_all(folder.path().join(file).parent().unwrap()).unwrap();
            fs::write(folder.path().join(file), text).unwrap();
        }
        let ((send, asked), (says, said)) = (channel(), channel());
        let project = folder.path().to_owned();
        let session = std::thread::Builder::new().stack_size(16 << 20).spawn(move || {
            ui::set_host(host());
            let launcher = CliLauncher::new(vec![project], vec![], project::Flags::default());
            let served = hidl_debug::serve_dap_launch(Reads(asked, vec![]), Writes(says), Box::new(launcher));
            ui::set_host(None);
            served
        });
        let mut client = Client { send, said: std::io::BufReader::new(Reads(said, vec![])), seq: 0 };
        client.ask("initialize", json!({}));
        scenario(&mut client, folder.path());
        client.ask("disconnect", json!({}));
        session.unwrap().join().unwrap().unwrap();
    }

    #[test]
    fn what_a_window_calls_stops_at_a_breakpoint_and_goes_on() {
        let (shown, seen) = channel();
        let host = move || Some(Box::new(Presses { left: 3, window: None, shown }) as Box<dyn Host>);
        debugged(host, |client, folder| {
            let script = folder.join("scripts/Main.hor");
            client.ask("setBreakpoints", json!({"source":{"path":script},"breakpoints":[{"line":8}]}));
            client.ask("launch", json!({}));
            client.ask("configurationDone", json!({}));
            for title in ["Note 1", "Note 2", "Note 3"] {
                assert_eq!(client.next("stopped")["reason"], "breakpoint");
                client.ask("stackTrace", json!({"threadId":1}));
                let frame = client.next("stackTrace")["stackFrames"][0].clone();
                assert_eq!(frame["line"], 8);
                client.ask("evaluate", json!({"expression":"title","frameId":frame["id"]}));
                assert!(client.next("evaluate")["result"].as_str().unwrap().contains(title));
                client.ask("continue", json!({"threadId":1}));
            }
            assert_eq!(client.next("exited")["exitCode"], 3);
        });
        assert_eq!(seen.iter().collect::<Vec<_>>(), ["0", "1", "2", "3"]);
    }

    /// The client looked for a file of the library in the folder of the project, where it never was.
    #[test]
    fn a_call_of_the_library_names_no_file_of_the_project() {
        debugged(|| None, |client, folder| {
            client.ask("setExceptionBreakpoints", json!({"filters":["uncaught"]}));
            client.ask("launch", json!({}));
            client.ask("configurationDone", json!({}));
            assert_eq!(client.next("stopped")["reason"], "exception");
            client.ask("stackTrace", json!({"threadId":1}));
            let frames = client.next("stackTrace")["stackFrames"].clone();
            let library = &frames[0]["source"];
            assert_eq!((library["path"].as_str(), library["origin"].as_str()), (None, Some("HIDL library")), "{frames}");
            let own = PathBuf::from(frames[1]["source"]["path"].as_str().unwrap());
            assert_eq!(own.canonicalize().unwrap(), folder.join("scripts/Main.hor").canonicalize().unwrap());
            // Its text is there for whoever wants to read it.
            client.ask("source", json!({"sourceReference":library["sourceReference"]}));
            assert!(client.next("source")["content"].as_str().unwrap().contains("func run"));
        });
    }
}
