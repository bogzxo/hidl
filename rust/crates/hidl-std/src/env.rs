//! `std.env`: environment variables, script arguments and facts about the system.
//! Every function needs the `env` capability.

use crate::support::*;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Env], ENVIRONMENT)];

const ENVIRONMENT: &[Export] = &[
    export!("env.get"(name: "text") -> "text?" => get),
    export!("env.vars"() -> "map<text, text>" => vars),
    export!("env.args"() -> "list<text>" => args),
    export!("env.cwd"() -> "text" => cwd),
    export!("env.exe"() -> "text" => exe),
    export!("env.os"() -> "text" => os),
    export!("env.arch"() -> "text" => arch),
];

pub(crate) const DOCS: &[Doc] = &[
    ("env.get", "An environment variable, or `null` when unset."),
    ("env.vars", "Every environment variable."),
    ("env.args", "The arguments given to the script."),
    ("env.cwd", "The working directory."),
    ("env.exe", "The path of the running program."),
    ("env.os", "The operating system, such as `windows` or `linux`."),
    ("env.arch", "The processor architecture, such as `x86_64`."),
];

type Args = Arc<Mutex<Vec<String>>>;

thread_local! {
    static SCRIPT_ARGS: RefCell<Args> = RefCell::default();
}

/// The arguments as this thread has them, to be shared with the workers of its machine.
pub(crate) fn script_args() -> Args {
    SCRIPT_ARGS.with(|current| current.borrow().clone())
}
pub(crate) fn share_script_args(args: Args) {
    SCRIPT_ARGS.with(|current| *current.borrow_mut() = args);
}

/// Set what `env.args()` returns on this thread. Hosts call this before running a script.
pub fn set_script_args(args: Vec<String>) {
    *script_args().lock().unwrap_or_else(|e| e.into_inner()) = args;
}

fn get(_: &mut Heap, a: &[V]) -> Result<V> {
    match std::env::var_os(text(a, 0)?) {
        Some(value) => string(value.to_string_lossy().into_owned()),
        None => Ok(V::Null),
    }
}

fn vars(h: &mut Heap, _: &[V]) -> Result<V> {
    let mut entries: Vec<(String, String)> = std::env::vars_os()
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    entries.sort();
    let entries = entries
        .into_iter()
        .map(|(name, value)| Ok((name, string(value)?)))
        .collect::<Result<Vec<_>>>()?;
    map_of(h, entries)
}

fn args(h: &mut Heap, _: &[V]) -> Result<V> {
    let args = script_args().lock().unwrap_or_else(|e| e.into_inner()).clone();
    text_list_of(h, args)
}

fn cwd(_: &mut Heap, _: &[V]) -> Result<V> {
    let cwd = std::env::current_dir().map_err(|e| fail("env.cwd", e))?;
    string(cwd.to_string_lossy().into_owned())
}

fn exe(_: &mut Heap, _: &[V]) -> Result<V> {
    let exe = std::env::current_exe().map_err(|e| fail("env.exe", e))?;
    string(exe.to_string_lossy().into_owned())
}

fn os(_: &mut Heap, _: &[V]) -> Result<V> {
    string(std::env::consts::OS)
}

fn arch(_: &mut Heap, _: &[V]) -> Result<V> {
    string(std::env::consts::ARCH)
}
