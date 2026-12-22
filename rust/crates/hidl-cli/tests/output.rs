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
fn standalone_executables_print_the_same_with_and_without_aot() {
    let dir = copies("standalone", &["output"]);
    let project = dir.join("output");
    let mut seen = vec![];
    for (name, flags) in [("vm.exe", &[][..]), ("aot.exe", &["--aot"])] {
        let exe = dir.join(name);
        let args = [
            &["build", "--release"],
            flags,
            &["-o", exe.to_str().unwrap(), project.to_str().unwrap()],
        ]
        .concat();
        let (code, _, err) = run(Path::new(HIDL), &args);
        assert_eq!(code, Some(0), "{err}");
        seen.push((run(&exe, &["a", "b"]), run(&exe, &[])));
    }
    std::fs::remove_dir_all(&dir).unwrap();
    let (good, bad) = &seen[0];
    assert_eq!(
        good,
        &(Some(7), "total 328350\ntenth 5\n".into(), "".into())
    );
    assert_eq!((bad.0, &*bad.1), (Some(1), "total 328350\n"));
    assert_eq!(seen[0], seen[1]);
}

/// Files that name each other with `using`, across packages too.
#[test]
fn standalone_executables_link_projects_and_their_dependencies() {
    let dir = copies("linked", &["tool", "library"]);
    let (tool, library) = (dir.join("tool"), dir.join("library"));
    let mut seen = vec![];
    for (name, flags) in [("vm.exe", &[][..]), ("aot.exe", &["--aot"])] {
        let exe = dir.join(name);
        let roots = [tool.to_str().unwrap(), library.to_str().unwrap()];
        let args = [
            &["build", "--release"],
            flags,
            &["-o", exe.to_str().unwrap()],
            &roots,
        ]
        .concat();
        let (code, _, err) = run(Path::new(HIDL), &args);
        assert_eq!(code, Some(0), "{err}");
        seen.push(run(&exe, &["a", "--flag"]));
    }
    std::fs::remove_dir_all(&dir).unwrap();
    for done in seen {
        assert_eq!(done, (Some(4), "".into(), "".into()));
    }
}
