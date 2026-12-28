//! What somebody at a terminal reads: the help, and files by the names they have from here.
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

const OVERVIEW: &str = "HIDL, the language of games made with Horizon

  hidl new NAME [--app | --2d]           Makes a new project, a terminal program, one with a window or a 2D game
  hidl run [FILE | FOLDER] [-- WORDS]    Runs a script, a project or a game
  hidl check [FILE | FOLDER]             Looks for mistakes and runs nothing
  hidl test [FILE | FOLDER]              Runs the tests, each written test \"a sentence\" { … }
  hidl build [FILE | FOLDER] [-o NAME]   Makes a program that runs without HIDL
  hidl fmt FILE | FOLDER                 Puts spaces and line breaks where they belong

  hidl bench       Says how long a script takes
  hidl replay      Records a run, and checks that another one goes the same way
  hidl plugin      Makes and builds plugins in Rust
  hidl diff        Says what changed between two scripts, scenes or prefabs
  hidl merge       Puts two changes of one file together
  hidl debug, dap, lsp, design           What editors speak with
  hidl version

Without a file or a folder it is the folder you are in. All options of a command:
hidl run --help";

const USAGE: &str = "hidl new NAME [--app | --2d]    (a folder NAME with a terminal program, one with a window, or a 2D game)
hidl run [-D name=value] [--code machine|interpreted] [--sandbox] [FILE | FOLDER [DEPENDENCY ...]] [-- WORDS]
hidl check [--strict | --typing loose|checked|strict] [--deny-warnings] [--perf-report] [--sources-only] [--message-format human|json] [FILE | FOLDER [DEPENDENCY ...]]
hidl check --packages FOLDER [DEPENDENCY ...]
hidl test [--only WORDS] [--seed N] [--list] [--message-format human|json] [--sandbox] [FILE | FOLDER [DEPENDENCY ...]]
hidl build [-o NAME] [-D name=value] [--strict | --typing loose|checked|strict] [--deny-warnings] [--message-format human|json] [--code machine|interpreted] [--debug] [--target windows-x64|linux-x64|linux-arm64|macos-arm64|ios-arm64|android-arm64] [--emit-hni FILE] [--emit-mir] [FILE | FOLDER [DEPENDENCY ...]]
hidl fmt [--check] FILE | FOLDER
hidl bench [--runs N] [FILE | FOLDER [DEPENDENCY ...]]
hidl replay record [--ticks N] [--entry NAME] [--digest-every N] [--rate HZ] [--out FILE] FILE | FOLDER [DEPENDENCY ...]
hidl replay verify [--entry NAME] [--digest-every N] [--rate HZ] RECORDING FILE | FOLDER [DEPENDENCY ...]
hidl plugin new NAME          (a crate in Rust under plugins/NAME)
hidl plugin build [NAME]      (needs cargo, and writes plugins/NAME.hor)
hidl plugin list
hidl diff [--structural] BEFORE.hor AFTER.hor | -
hidl merge BASE.hor OURS.hor THEIRS.hor [-o OUT.hor]
hidl debug [--test SENTENCE [--seed N]] [-D name=value] [--code machine|interpreted] [--sandbox] [FILE | FOLDER [DEPENDENCY ...]] [-- WORDS]
hidl dap [FILE | FOLDER [DEPENDENCY ...]] [-- WORDS]   (without a file, launch.program names it)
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
    let path = path.strip_prefix(".").unwrap_or(&path);
    path.to_string_lossy().replace('\\', "/")
}

/// Why a folder can't be read as a project, and what to write in its place.
pub fn no_project(folder: &Path, why: &std::io::Error) -> String {
    let name = shown(&folder.to_string_lossy());
    let name = if name.is_empty() { "." } else { &name };
    if why.kind() != std::io::ErrorKind::NotFound {
        return format!("{name}/project.hor: {why}");
    }
    if !folder.exists() {
        return format!("There is no file or folder '{name}'");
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
            format!(". A single script is named with its file, such as `hidl run {file}`")
        }
        None => ". `hidl new NAME` makes a new one".into(),
    };
    format!("'{name}' is no project, it has no file project.hor{script}")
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
