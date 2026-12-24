//! What a script prints reaches stdout, the same with and without NativeAOT.
use std::{
    path::{Path, PathBuf},
    process::Command,
};
const HIDL: &str = env!("CARGO_BIN_EXE_hidl");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// A folder of the test's own with copies of `projects`, since a build writes
/// a lock file next to the manifest.
fn copies(name: &str, projects: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hidl-{name}-{}", std::process::id()));
    for project in projects {
        std::fs::create_dir_all(dir.join(project)).unwrap();
        for file in std::fs::read_dir(Path::new(FIXTURES).join(project)).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), dir.join(project).join(file.file_name())).unwrap();
        }
    }
    dir
}

fn run(exe: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(exe).args(args).output().unwrap();
    (
        o.status.code(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

#[test]
fn printed_text_is_shown_in_every_mode() {
    let dir = copies("output", &["output"]);
    let project = dir.join("output");
    let root = project.to_str().unwrap();
    for mode in [&["run"][..], &["run", "--vm"], &["run", "--aot"]] {
        let args = [mode, &[root, "--", "a", "b"]].concat();
        let (code, out, err) = run(Path::new(HIDL), &args);
        assert_eq!((code, &*err), (Some(7), ""), "{mode:?}");
        assert_eq!(out, "total 328350\ntenth 5\n", "{mode:?}");
        // The division by zero comes after the first line.
        let (code, out, err) = run(Path::new(HIDL), &[mode, &[root]].concat());
        assert_eq!((code, &*out), (Some(1), "total 328350\n"), "{mode:?}");
        assert!(err.contains("start.hor:6:"), "{mode:?} {err}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_built_program_prints_what_the_script_does() {
    let dir = copies("standalone", &["output"]);
    let project = dir.join("output");
    let exe = dir.join("program.exe");
    let args = [
        "build",
        "-o",
        exe.to_str().unwrap(),
        project.to_str().unwrap(),
    ];
    let (code, _, err) = run(Path::new(HIDL), &args);
    assert_eq!(code, Some(0), "{err}");
    let (good, bad) = (run(&exe, &["a", "b"]), run(&exe, &[]));
    // Whoever gets it doesn't get the script.
    let program = std::fs::read(&exe).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(good, (Some(7), "total 328350\ntenth 5\n".into(), "".into()));
    assert_eq!((bad.0, &*bad.1), (Some(1), "total 328350\n"));
    let source = b"println($\"total {";
    assert!(!program.windows(source.len()).any(|part| part == source));
}

/// Files that name each other with `using`, across packages too.
#[test]
fn a_built_program_links_projects_and_their_dependencies() {
    let dir = copies("linked", &["tool", "library"]);
    let (tool, library) = (dir.join("tool"), dir.join("library"));
    let exe = dir.join("program.exe");
    let args = [
        "build",
        "-o",
        exe.to_str().unwrap(),
        tool.to_str().unwrap(),
        library.to_str().unwrap(),
    ];
    let (code, _, err) = run(Path::new(HIDL), &args);
    assert_eq!(code, Some(0), "{err}");
    let done = run(&exe, &["a", "--flag"]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(done, (Some(4), "".into(), "".into()));
}
