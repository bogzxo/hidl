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
    for mode in [&["run"][..], &["run", "--code", "interpreted"], &["run", "--aot"]] {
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
    // As the guide writes it. The ending that a system needs comes by itself, behind a dot of the name's own too.
    let exe = dir.join(format!("program.v2{}", std::env::consts::EXE_SUFFIX));
    let named = dir.join("program.v2");
    let args = ["build", "-o", named.to_str().unwrap(), project.to_str().unwrap()];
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

#[test]
fn a_program_asks_for_a_line() {
    use std::{io::Write, process::Stdio};
    let dir = std::env::temp_dir().join(format!("hidl-asks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ask.hor");
    let text = "func main() {\n    print(\"Name? \");\n    let name = read_line() ?? \"nobody\";\n    \
                println($\"Hello {name}\");\n    while true {\n        let line = read_line();\n        if line == null { \
                break; }\n        println(core.text.upper(line ?? \"\"));\n    }\n}\n";
    std::fs::write(&file, text).unwrap();
    for mode in [&["run"][..], &["run", "--code", "interpreted"], &["run", "--aot"]] {
        let mut command = Command::new(HIDL);
        let command = command
            .args(mode)
            .arg(&file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"Ann\r\nup\n\nlast")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        assert_eq!(said, "Name? Hello Ann\nUP\n\nLAST\n", "{mode:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `main` goes on with its own wait when what it started is through, and the time that it waited alone counts once.
#[test]
fn a_program_waits_beside_what_it_started() {
    let dir = std::env::temp_dir().join(format!("hidl-beside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("beside.hor");
    let text = "async func walk(time: duration) { await time; println(\"there\"); }\n\
                func main() {\n    walk(20ms);\n    await 60ms;\n    println(\"one\");\n    await 300ms;\n    walk(200ms);\n    \
                await 50ms;\n    println(\"two\");\n    await 300ms;\n    println(\"three\");\n}\n";
    std::fs::write(&file, text).unwrap();
    for mode in [&["run"][..], &["run", "--code", "interpreted"], &["run", "--aot"]] {
        let done = run(Path::new(HIDL), &[mode, &[file.to_str().unwrap()]].concat());
        assert_eq!(done, (Some(0), "there\none\ntwo\nthere\nthree\n".into(), "".into()), "{mode:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
