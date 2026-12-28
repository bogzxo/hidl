//! What somebody at a terminal reads: the help, and files by the names they have from here.
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

const OVERVIEW: &str = "HIDL, the programming language of the Horizon engine

  hidl new NAME [--app | --2d]           Create a terminal program, an app with a window or a 2D game
  hidl run [FILE | FOLDER] [-- WORDS]    Run a script, a project or a game
  hidl check [FILE | FOLDER]             Report errors without running anything
  hidl test [FILE | FOLDER]              Run the tests, written as test \"a sentence\" { … }
  hidl build [FILE | FOLDER] [-o NAME]   Build a standalone program
  hidl fmt FILE | FOLDER                 Format scripts

  hidl bench       Measure how long a script takes
  hidl replay      Record a run, or verify that a new run matches a recording
  hidl plugin      Create and build Rust plugins
  hidl skill       Print the folder of the agent skills
  hidl diff        Compare two scripts, scenes or prefabs
  hidl merge       Merge two changed versions of a file
  hidl debug, dap, lsp, design           Interfaces for editors
  hidl version

The default is the current folder. For all options of a command, use for example:
hidl run --help";

const USAGE: &str = "hidl new NAME [--app | --2d]    (creates the folder NAME with a terminal program, an app with a window or a 2D game)
hidl run [-D name=value] [--code machine|interpreted] [--sandbox] [FILE | FOLDER [DEPENDENCY ...]] [-- WORDS]
hidl check [--strict | --typing loose|checked|strict] [--deny-warnings] [--perf-report] [--sources-only] [--message-format human|json] [FILE | FOLDER [DEPENDENCY ...]]
hidl check --packages FOLDER [DEPENDENCY ...]
hidl test [--only WORDS] [--seed N] [--list] [--message-format human|json] [--sandbox] [FILE | FOLDER [DEPENDENCY ...]]
hidl build [-o NAME] [-D name=value] [--strict | --typing loose|checked|strict] [--deny-warnings] [--message-format human|json] [--code machine|interpreted] [--debug] [--target windows-x64|linux-x64|linux-arm64|macos-arm64|ios-arm64|android-arm64] [--emit-hni FILE] [--emit-mir] [FILE | FOLDER [DEPENDENCY ...]]
hidl fmt [--check] FILE | FOLDER
hidl bench [--runs N] [FILE | FOLDER [DEPENDENCY ...]]
hidl replay record [--ticks N] [--entry NAME] [--digest-every N] [--rate HZ] [--out FILE] FILE | FOLDER [DEPENDENCY ...]
hidl replay verify [--entry NAME] [--digest-every N] [--rate HZ] RECORDING FILE | FOLDER [DEPENDENCY ...]
hidl plugin new NAME          (creates a Rust crate in plugins/NAME)
hidl plugin build [NAME]      (requires cargo, writes plugins/NAME.hor)
hidl plugin list
hidl skill [NAME]             (prints the folder of the agent skills, or one skill)
hidl diff [--structural] BEFORE.hor AFTER.hor | -
hidl merge BASE.hor OURS.hor THEIRS.hor [-o OUT.hor]
hidl debug [--test SENTENCE [--seed N]] [-D name=value] [--code machine|interpreted] [--sandbox] [FILE | FOLDER [DEPENDENCY ...]] [-- WORDS]
hidl dap [FILE | FOLDER [DEPENDENCY ...]] [-- WORDS]   (without a file, uses launch.program)
hidl lsp [--stdio | --tcp 127.0.0.1:PORT]
hidl design tree|preview FILE
hidl design edit FILE OPERATIONS.json";

/// The options of one command, or what the commands are.
pub fn help(command: &str) -> String {
    let start = format!("hidl {command} ");
    let lines: Vec<_> = USAGE
        .lines()
        .filter(|line| line.starts_with(&start))
        .collect();
    match lines[..] {
        [] => OVERVIEW.into(),
        _ => lines.join("\n"),
    }
}

/// `why` a command line was not taken, and how it is written.
pub fn wrong(command: &str, why: &str) -> String {
    format!("{why}\n\n{}", help(command))
}

/// The packages that were read: what the paths of their files begin with, and the folder that stands for.
static PLACES: Mutex<Vec<(String, PathBuf)>> = Mutex::new(vec![]);

pub fn set_places(places: Vec<(String, PathBuf)>) {
    *PLACES.lock().unwrap_or_else(PoisonError::into_inner) = places;
}

/// The path of a file as it is called from the folder somebody is in. Inside of the compiler it begins with the name
/// of its package.
pub fn shown(path: &str) -> String {
    let places = PLACES.lock().unwrap_or_else(PoisonError::into_inner);
    let of = |(prefix, folder): &(String, PathBuf)| {
        Some(folder.join(path.strip_prefix(prefix.as_str())?))
    };
    let path = places
        .iter()
        .find_map(of)
        .unwrap_or_else(|| PathBuf::from(path));
    written(&path)
}

/// A path that already begins at the folder somebody is in, such as the one behind `-o`.
pub fn written(path: &Path) -> String {
    path.strip_prefix(".").unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// Why a folder can't be read as a project, and what to write in its place.
pub fn no_project(folder: &Path, why: &std::io::Error) -> String {
    let name = shown(&folder.to_string_lossy());
    let name = if name.is_empty() { "." } else { &name };
    if why.kind() != std::io::ErrorKind::NotFound {
        return format!("{name}/project.hor: {why}");
    }
    if !folder.exists() {
        return format!("'{name}' not found");
    }
    let files = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    let mut scripts: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|kind| kind == "hor"))
        .filter(|file| !hidl_syntax::files::is_document(&file.to_string_lossy()))
        .collect();
    scripts.sort();
    let script = match scripts.first() {
        Some(file) => {
            let file = shown(&file.to_string_lossy());
            format!(". To run a single script, use its file name: `hidl run {file}`")
        }
        None => ". Use `hidl new NAME` to create a project".into(),
    };
    format!("'{name}' isn't a project. It has no project.hor{script}")
}

/// `1 file`, `3 files`.
pub fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

/// Horizon's player, which runs a game. It stands beside this program, or where the system looks for programs.
pub fn player() -> Option<PathBuf> {
    beside("horizon-player")
}
/// Another program that belongs to this one, beside it or where the system looks for programs.
pub fn beside(name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe()
        .ok()
        .and_then(|own| Some(own.parent()?.to_owned()));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = beside.into_iter().chain(std::env::split_paths(&path));
    folders
        .map(|folder: PathBuf| folder.join(&name))
        .find(|file: &PathBuf| Path::is_file(file))
}
