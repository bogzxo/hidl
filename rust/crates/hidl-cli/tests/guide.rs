//! Every example of `docs/guide` that is no part of a game is run here, and has to print what stands below it.
//! The chapters with the games are played by the tests of Horizon.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Fence {
    /// What stands behind the three quotes.
    kind: String,
    line: usize,
    text: String,
}

fn fences(chapter: &str) -> Vec<Fence> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/guide")
        .join(chapter);
    let text = fs::read_to_string(path).unwrap();
    let mut fences = Vec::new();
    let mut open: Option<Fence> = None;
    for (index, line) in text.lines().enumerate() {
        match (line.strip_prefix("```"), &mut open) {
            (Some(kind), None) => {
                let (kind, text) = (kind.trim().to_owned(), String::new());
                let line = index + 1;
                open = Some(Fence { kind, line, text });
            }
            (Some(_), Some(_)) => fences.extend(open.take()),
            (None, Some(fence)) => {
                fence.text.push_str(line);
                fence.text.push('\n');
            }
            (None, None) => {}
        }
    }
    assert!(open.is_none(), "{chapter} has a fence without an end");
    fences
}

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("hidl-guide-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn put(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    /// Whether `hidl` went well there, and what it said.
    fn hidl(&self, args: &[&str]) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
        let output = command.args(args).current_dir(&self.0).output().unwrap();
        let said = [output.stdout, output.stderr].concat();
        let said = String::from_utf8(said).unwrap().replace("\r\n", "\n");
        (output.status.success(), said)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(chapter: &str, name: &str) {
    let folder = Folder::new(name);
    let fences = fences(chapter);
    let mut examples = 0;
    for (index, fence) in fences.iter().enumerate() {
        let at = format!("{chapter}:{}", fence.line);
        let below = || {
            let below = fences.get(index + 1).filter(|f| f.kind == "text");
            &below.unwrap_or_else(|| panic!("{at} has no output")).text
        };
        let check = |file: &str| {
            // No warning either, in the mode every new project has.
            let (well, said) = folder.hidl(&["check", "--typing", "checked", file]);
            assert!(well && !said.contains("warning"), "{at}\n{said}");
            let (well, said) = folder.hidl(&["check", "--typing", "strict", file]);
            assert!(well, "{at}, strict\n{said}");
        };
        match fence.kind.as_str() {
            "hor run" => {
                folder.put("hello.hor", &fence.text);
                check("hello.hor");
                let (well, said) = folder.hidl(&["run", "hello.hor"]);
                assert!(well, "{at}\n{said}");
                assert_eq!(&said, below(), "{at}");
            }
            "hor wrong" => {
                folder.put("hello.hor", &fence.text);
                let (well, said) = folder.hidl(&["check", "hello.hor"]);
                assert!(!well && said.contains(below().trim()), "{at}\n{said}");
            }
            "hor fails" => {
                folder.put("hello.hor", &fence.text);
                check("hello.hor");
                let (well, said) = folder.hidl(&["run", "hello.hor"]);
                assert!(!well && said.contains(below().trim()), "{at}\n{said}");
            }
            "sh" => {
                check(".");
                let args: Vec<_> = fence.text.trim().split(' ').collect();
                assert_eq!(args[0], "hidl", "{at}");
                let (well, said) = folder.hidl(&args[1..]);
                assert!(well, "{at}\n{said}");
                assert!(said.contains(below().trim()), "{at}\n{said}");
            }
            "text" => continue,
            kind => match kind.strip_prefix("hor file=") {
                Some(file) => folder.put(file, &fence.text),
                None => panic!("{at} is of no known kind, {kind:?}"),
            },
        }
        examples += 1;
    }
    assert!(examples > 5, "{chapter} has {examples} examples");
}

#[test]
fn the_first_script() {
    read("1-first-script.md", "first");
}

#[test]
fn own_types() {
    read("2-types.md", "types");
}

#[test]
fn time_and_files() {
    read("3-time-and-files.md", "time");
}

/// The games as they are at the end of their chapters. Horizon's tests play them.
#[test]
fn the_games_are_checked() {
    for (name, chapter) in [("2d", "4-game-2d.md")] {
        let folder = Folder::new(name);
        for fence in fences(chapter) {
            if let Some(file) = fence.kind.strip_prefix("hor file=") {
                folder.put(file, &fence.text);
            }
        }
        for typing in ["checked", "strict"] {
            let (well, said) = folder.hidl(&["check", "--typing", typing, "."]);
            assert!(well && !said.contains("warning"), "{chapter}\n{said}");
        }
    }
}

#[test]
fn a_script_takes_the_time_it_waits() {
    let folder = Folder::new("waits");
    folder.put(
        "hello.hor",
        "func main() { await 150ms; await 6fr; println(\"done\"); }",
    );
    let started = std::time::Instant::now();
    assert_eq!(
        folder.hidl(&["run", "hello.hor"]),
        (true, "done\n".to_owned())
    );
    assert!(started.elapsed().as_millis() >= 250);
}
