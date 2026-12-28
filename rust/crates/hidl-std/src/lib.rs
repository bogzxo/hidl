#![doc = include_str!("../../../../docs/agent/runtime/core.md")]
use hidl_runtime::{
    Fields, Heap, Value as V, Vm,
    bindings::{Error, Export, Result},
};

const LIMIT: usize = 1 << 20;
const ITEMS: usize = 65536;
const SIZE: Error = Error::Data("core limit exceeded");
const TOO_LONG: Error = Error::Data("the text is too long");

/// Optional capability domains beyond the pure core library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    Sys,
    Ui,
    Fs,
    Net,
    Process,
    Env,
    Clock,
    Entropy,
    Ffi,
}

/// Empty by default. The pure library cannot reach the file system, the network,
/// processes, the environment, the clock, entropy, native libraries or the UI.
///
/// Without the crate's `system` feature only the pure library and `sys` exist.
/// The other grants then add nothing, and a script that uses them faults as if
/// they had not been granted.
#[derive(Default)]
#[non_exhaustive]
pub struct Capabilities {
    pub sys: Option<sys::System>,
    pub ui: bool,
    pub fs: bool,
    pub net: bool,
    pub process: bool,
    pub env: bool,
    pub clock: bool,
    pub entropy: bool,
    pub ffi: bool,
    /// Data limits. `None` keeps the sandbox limits (1 MiB text, 65,536 items, depth 48).
    pub limits: Option<Limits>,
}
impl Capabilities {
    pub fn with_sys(system: sys::System) -> Self {
        Self {
            sys: Some(system),
            ..Self::default()
        }
    }
    pub fn with_ui() -> Self {
        Self {
            ui: true,
            ..Self::default()
        }
    }
    /// UI only, as before.
    pub fn desktop() -> Self {
        Self::with_ui()
    }
    /// Pure modules only. Same as `default()`.
    pub fn sandboxed() -> Self {
        Self::default()
    }
    /// Everything except `sys`, with the host data limits.
    pub fn full() -> Self {
        Self {
            sys: None,
            ui: true,
            fs: true,
            net: true,
            process: true,
            env: true,
            clock: true,
            entropy: true,
            ffi: true,
            limits: Some(Limits::HOST),
        }
    }
    /// Grant by name: "ui", "fs", "net", "process", "env", "clock" (alias "time"),
    /// "entropy" (alias "random"), "ffi" and "log" (ignored: it is always on).
    /// Unknown names are returned.
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> (Self, Vec<String>) {
        let mut out = Self::default();
        let mut unknown = Vec::new();
        for name in names {
            match name {
                "ui" => out.ui = true,
                "fs" => out.fs = true,
                "net" => out.net = true,
                "process" => out.process = true,
                "env" => out.env = true,
                "clock" | "time" => out.clock = true,
                "entropy" | "random" => out.entropy = true,
                "ffi" => out.ffi = true,
                "log" => {}
                _ => unknown.push(name.to_owned()),
            }
        }
        (out, unknown)
    }
    pub fn allows(&self, capability: Capability) -> bool {
        match capability {
            Capability::Sys => self.sys.is_some(),
            Capability::Ui => self.ui,
            Capability::Fs => self.fs,
            Capability::Net => self.net,
            Capability::Process => self.process,
            Capability::Env => self.env,
            Capability::Clock => self.clock,
            Capability::Entropy => self.entropy,
            Capability::Ffi => self.ffi,
        }
    }
}

macro_rules! exports {
    ($($name:literal ($($arg:ident:$ty:literal),*) -> $out:literal => $call:expr),* $(,)?) => {
        &[$(Export::allocating(concat!("core.",$name),&[$((stringify!($arg),$ty)),*],$out,$call)),*]
    }
}
mod archive;
#[cfg(feature = "system")]
mod beside;
#[cfg(feature = "system")]
mod clock;
mod collections;
pub mod color;
mod compress;
mod crypto;
mod csv_codec;
mod data;
#[cfg(feature = "system")]
pub mod env;
#[cfg(feature = "system")]
mod ffi;
#[cfg(feature = "system")]
mod fs;
mod fit;
mod hor;
#[cfg(feature = "system")]
mod http_client;
#[cfg(feature = "server")]
mod http_server;
mod io;
mod json;
#[cfg(feature = "links")]
mod links;
pub mod math;
#[cfg(feature = "system")]
mod net;
mod path;
#[cfg(feature = "system")]
mod process;
mod regex_mod;
#[cfg(feature = "server")]
mod server;
pub mod spatial;
mod support;
pub mod sys;
mod toml_codec;
pub mod ui;
#[cfg(feature = "links")]
mod ws;

#[cfg(feature = "server")]
pub use http_server::{run_event_loop, run_event_loop_with};
pub use io::{Reader, read_lines_with};
pub use support::Limits;

/// Root used to resolve `ffi.plugin(name)` and relative plugin paths.
#[cfg(feature = "system")]
pub fn set_project_root(root: Option<std::path::PathBuf>) {
    support::set_project_root(root);
}
/// The folder of the project that runs, if it is one.
#[cfg(feature = "system")]
pub fn project_root() -> Option<std::path::PathBuf> {
    support::project_root()
}

/// The pure functions that predate the module table.
const CORE: &[&[Export]] = &[
    math::FUNCTIONS,
    collections::FUNCTIONS,
    collections::PADS,
    color::FUNCTIONS,
    data::FUNCTIONS,
    io::FUNCTIONS,
];

/// One library module: its export groups, documentation and handle kinds.
struct Module {
    groups: &'static [support::Group],
    docs: &'static [support::Doc],
    handles: &'static [support::HandleKind],
}

macro_rules! module {
    ($name:ident) => {
        Module {
            groups: $name::GROUPS,
            docs: $name::DOCS,
            handles: &[],
        }
    };
    ($name:ident, handles) => {
        Module {
            groups: $name::GROUPS,
            docs: $name::DOCS,
            handles: $name::HANDLES,
        }
    };
}

/// Every module is listed once; installation, `exports` and the catalogue follow.
const MODULES: &[Module] = &[
    module!(json),
    module!(fit),
    module!(hor),
    module!(toml_codec),
    module!(csv_codec),
    module!(compress),
    module!(archive),
    module!(regex_mod),
    module!(crypto),
    module!(path),
    #[cfg(feature = "system")]
    module!(fs),
    #[cfg(feature = "system")]
    module!(clock),
    #[cfg(feature = "system")]
    module!(env),
    #[cfg(feature = "system")]
    module!(process),
    #[cfg(feature = "system")]
    module!(net, handles),
    #[cfg(feature = "system")]
    module!(http_client),
    #[cfg(feature = "server")]
    module!(http_server, handles),
    #[cfg(feature = "links")]
    module!(ws),
    module!(ui),
    #[cfg(feature = "system")]
    module!(ffi, handles),
];

fn groups() -> impl Iterator<Item = &'static support::Group> {
    MODULES.iter().flat_map(|module| module.groups)
}

/// The pure library: the earlier `core.*` functions and every group that needs no
/// capability.
pub fn exports() -> impl Iterator<Item = Export> {
    CORE.iter()
        .copied()
        .chain(
            groups()
                .filter(|(requires, _)| requires.is_empty())
                .map(|&(_, exports)| exports),
        )
        .flatten()
        .copied()
}
/// Install the pure library plus every group whose capabilities are all granted.
pub fn install(vm: &mut Vm, capabilities: Capabilities) -> Result<()> {
    if capabilities.sys.is_some() {
        sys::check_available(vm)?;
    }
    let mut funcs: Vec<Export> = exports().collect();
    funcs.extend(
        groups()
            .filter(|(requires, _)| {
                !requires.is_empty() && requires.iter().all(|&c| capabilities.allows(c))
            })
            .flat_map(|&(_, exports)| exports)
            .copied(),
    );
    vm.install_core(&funcs)?;
    if capabilities.net || capabilities.process || capabilities.ui {
        vm.set_outside(outside(vm));
    }
    // Set on every installation, so one host's limits do not stay for the next VM.
    let limits = capabilities.limits.unwrap_or(Limits::SANDBOX);
    support::set_limits(limits);
    #[cfg(feature = "system")]
    let args = env::script_args();
    vm.set_worker_setup(move || {
        support::set_limits(limits);
        #[cfg(feature = "system")]
        env::share_script_args(args.clone());
    });
    if let Some(sys) = capabilities.sys {
        sys.install(vm)?;
    }
    Ok(())
}

/// What [`exports`] gives and web sockets that a script opens, for a game. It has no server and none of the rest that a program gets
/// with [`install`].
#[cfg(feature = "links")]
pub fn install_with_links(vm: &mut Vm) -> Result<()> {
    let links = ws::GROUPS.iter().flat_map(|&(_, exports)| exports).copied();
    let funcs: Vec<Export> = exports().chain(links).collect();
    vm.install_core(&funcs)?;
    vm.set_outside(outside(vm));
    Ok(())
}

fn outside(vm: &Vm) -> hidl_runtime::vm::Outside {
    #[cfg(feature = "system")]
    let guard = std::rc::Rc::new((ws::guard(vm), beside::Guard(vm.heap().world())));
    #[cfg(all(feature = "links", not(feature = "system")))]
    let guard = ws::guard(vm);
    #[cfg(feature = "links")]
    return hidl_runtime::vm::Outside { next: next_waiter, starts, expects, serves, keep: ws::keep, back: ws::back, guard };
    #[cfg(not(feature = "links"))]
    {
        let _ = vm;
        let guard = std::rc::Rc::new(());
        hidl_runtime::vm::Outside { next: next_waiter, starts, expects, serves, keep: |_| std::rc::Rc::new(()), back: |_, _| {}, guard }
    }
}

/// Who goes on with something from the network, from another program or from somebody who sits before a window.
fn next_waiter(vm: &mut Vm, begins: bool) -> Option<hidl_runtime::vm::Came> {
    #[cfg(feature = "links")]
    if let Some(next) = ws::next_waiter(vm, begins) {
        return Some(next);
    }
    let _ = begins;
    #[cfg(feature = "system")]
    if let Some(next) = beside::next_waiter(vm) {
        return Some(next);
    }
    ui::next_waiter(vm)
}

/// Starts the handlers of servers.
fn starts(vm: &mut Vm) -> std::result::Result<bool, hidl_runtime::Trap> {
    #[cfg(feature = "server")]
    return http_server::deliver(vm);
    #[cfg(not(feature = "server"))]
    {
        let _ = vm;
        Ok(false)
    }
}

/// Whether something may still come: the program has a connection, a server with handlers, a window or a question to somebody, or
/// it waits for an answer.
fn expects(vm: &Vm) -> bool {
    hears_network(vm) || is_answered(vm) || ui::has_some(vm)
}

/// Whether something may come from the network that nobody has to ask for.
fn hears_network(vm: &Vm) -> bool {
    #[cfg(feature = "links")]
    if ws::has_some(vm) {
        return true;
    }
    serves(vm)
}

/// Whether a function waits for the answer of a server or for another program.
fn is_answered(vm: &Vm) -> bool {
    #[cfg(feature = "system")]
    return beside::has_some(vm);
    #[cfg(not(feature = "system"))]
    {
        let _ = vm;
        false
    }
}

/// Whether the program has a server with handlers.
fn serves(vm: &Vm) -> bool {
    #[cfg(feature = "server")]
    return http_server::is_serving(vm);
    #[cfg(not(feature = "server"))]
    {
        let _ = vm;
        false
    }
}

/// Has the thread sleep until the machine has something to do. For whoever runs a program that waits.
pub fn rest(vm: &mut Vm) {
    use std::time::Duration;
    /// A worker that is through should be heard of soon.
    const SHORT: Duration = Duration::from_micros(200);
    // Whoever has the window draws meanwhile, and wakes up when somebody does something.
    let most = vm.quiet_for().unwrap_or(Duration::from_millis(4));
    // What comes from the network wakes no window yet, so somebody has to look.
    let most = if hears_network(vm) || is_answered(vm) { most.min(Duration::from_millis(10)) } else { most };
    if ui::rest(vm, most) {
        return;
    }
    #[cfg(feature = "system")]
    if is_answered(vm) {
        // Each of the two has a bell of its own, so with both of them somebody has to look now and then.
        let most = if hears_network(vm) { Duration::from_millis(2) } else { Duration::from_millis(50) };
        return beside::rest(vm.quiet_for().unwrap_or(SHORT).clamp(SHORT, most));
    }
    #[cfg(feature = "links")]
    if vm.expects_outside() {
        // Something that comes from the network wakes it. Somebody may also want to stop the program.
        const LONG: Duration = Duration::from_millis(50);
        return ws::rest(vm.quiet_for().unwrap_or(SHORT).clamp(SHORT, LONG));
    }
    let _ = vm;
    std::thread::sleep(SHORT);
}

/// Says goodbye on all web sockets of this thread and waits a little until that is out. For a program that ends.
#[cfg(feature = "links")]
pub fn leave_network() {
    ws::leave();
}

/// One standard-library function, for editors and tools.
#[derive(Clone, Debug)]
pub struct CatalogEntry {
    /// Full export name, such as `core.fs.read_text`.
    pub name: &'static str,
    /// Module name; empty for a top-level function such as `print`.
    pub module: &'static str,
    pub function: &'static str,
    pub params: &'static [(&'static str, &'static str)],
    pub result: &'static str,
    /// Empty when the function has no documentation.
    pub doc: &'static str,
    pub requires: &'static [Capability],
    /// Trailing `?` parameters may be omitted.
    pub variadic: bool,
}

fn entry(export: Export, requires: &'static [Capability]) -> CatalogEntry {
    let name = export.name();
    let path = name.strip_prefix("core.").unwrap_or(name);
    let (module, function) = path.split_once('.').unwrap_or(("", path));
    let doc = MODULES
        .iter()
        .flat_map(|module| module.docs)
        .find(|(documented, _)| *documented == path)
        .map_or("", |&(_, doc)| doc);
    CatalogEntry {
        name,
        module,
        function,
        params: export.params(),
        result: export.result(),
        doc,
        requires,
        variadic: export.variadic(),
    }
}

/// Every standard-library function, the earlier `core.*` ones included, in a stable order.
pub fn catalog() -> Vec<CatalogEntry> {
    let core = CORE.iter().copied().flatten().map(|&e| entry(e, &[]));
    let modules = groups().flat_map(|&(requires, exports)| {
        exports.iter().map(move |&export| entry(export, requires))
    });
    // What only the compiler calls has a `$`.
    core.chain(modules).filter(|entry| !entry.name.contains('$') && !is_inside(entry.name)).collect()
}

/// Whether only the part of the library that is written in HIDL calls this function. Nobody else can.
fn is_inside(name: &str) -> bool {
    name.starts_with("core.ws.") || name.starts_with("core.ui.")
}

/// The functions that aren't in the [`catalog`] because only the part of the library that is written in HIDL calls them.
pub fn inside() -> Vec<CatalogEntry> {
    let all = groups().flat_map(|&(requires, exports)| exports.iter().map(move |&export| entry(export, requires)));
    all.filter(|entry| is_inside(entry.name)).collect()
}

/// Handle kinds and their `(method, export)` tables, for editor member completion.
pub fn handle_kinds() -> Vec<(&'static str, &'static [(&'static str, &'static str)])> {
    MODULES
        .iter()
        .flat_map(|module| module.handles)
        .copied()
        .collect()
}
fn text(a: &[V], i: usize) -> Result<&str> {
    match &a[i] {
        V::Text(s) if s.as_str().len() <= support::limits().text_bytes => Ok(s.as_str()),
        V::Text(_) => Err(TOO_LONG),
        _ => Err(Error::Argument(i)),
    }
}
fn int(a: &[V], i: usize) -> Result<i64> {
    match a[i] {
        V::Int(x) => Ok(x),
        _ => Err(Error::Argument(i)),
    }
}
fn fields<'a>(heap: &'a Heap, v: &V) -> Result<&'a Fields> {
    match v {
        V::Object(h) => Ok(heap.object(*h)?),
        V::Map(h) => Ok(heap.map(*h)?),
        _ => Err(Error::Argument(0)),
    }
}
fn string(s: String) -> Result<V> {
    if s.len() > support::limits().text_bytes {
        return Err(TOO_LONG);
    }
    Ok(V::Text(s.into()))
}
fn append(out: &mut String, s: &str) -> Result<()> {
    if s.len() + out.len() > support::limits().text_bytes {
        return Err(TOO_LONG);
    }
    out.push_str(s);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn full_capabilities_install() {
        let program = hidl_compiler::try_compile(
            &[hidl_compiler::Module {
                path: "test.hor",
                source: "func main() => 0;",
            }],
            hidl_compiler::Profile::Dev,
        )
        .unwrap();
        let mut vm = Vm::load(program).unwrap();
        install(&mut vm, Capabilities::full()).unwrap();
        support::set_limits(Limits::SANDBOX);
    }

    #[test]
    fn every_module_export_is_documented_and_every_document_names_an_export() {
        let exported: BTreeSet<&str> = groups()
            .flat_map(|&(_, exports)| exports)
            .map(|export| export.name())
            // Only the compiler calls these, or the library itself.
            .filter(|name| !name.contains('$') && !is_inside(name))
            .collect();
        let documented: BTreeSet<String> = MODULES
            .iter()
            .flat_map(|module| module.docs)
            .map(|(name, _)| format!("core.{name}"))
            .collect();
        let documented: BTreeSet<&str> = documented.iter().map(String::as_str).collect();
        let undocumented: Vec<_> = exported.difference(&documented).collect();
        let unknown: Vec<_> = documented.difference(&exported).collect();
        assert!(undocumented.is_empty(), "no documentation: {undocumented:?}");
        // The documentation is the same without the functions of `system`.
        if cfg!(feature = "system") {
            assert!(unknown.is_empty(), "no such export: {unknown:?}");
        }
    }

    #[test]
    fn every_handle_method_names_an_export() {
        let catalog = catalog();
        for (kind, methods) in handle_kinds() {
            for (method, export) in methods {
                assert!(
                    catalog.iter().any(|entry| entry.name == *export),
                    "{kind}.{method} -> {export}"
                );
            }
        }
    }

    #[test]
    fn catalogue_names_are_unique() {
        let catalog = catalog();
        let names: BTreeSet<&str> = catalog.iter().map(|entry| entry.name).collect();
        assert_eq!(names.len(), catalog.len());
    }
}
