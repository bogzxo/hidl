//! `hidl plugin new`, `build` and `list`, and a program that calls the plugin. These
//! build a real `cdylib` with `cargo`.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn hidl(dir: &Path, args: &[&str], expected: i32) -> (String, String) {
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../hidl-plugin-sdk");
    let output = Command::new(env!("CARGO_BIN_EXE_hidl"))
        .current_dir(dir)
        .env("HIDL_PLUGIN_SDK", sdk)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let (stdout, stderr) = (text(output.stdout), text(output.stderr));
    assert_eq!(
        output.status.code(),
        Some(expected),
        "{args:?} {stdout} {stderr}"
    );
    (stdout, stderr)
}

/// A new, empty folder. It stays behind in the target directory.
fn fresh() -> PathBuf {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-project-{}-{time}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_project_builds_and_calls_its_plugin() {
    let dir = fresh();
    hidl(&dir, &["plugin", "new", "kit"], 0);
    // An existing crate is not overwritten.
    hidl(&dir, &["plugin", "new", "kit"], 1);
    std::fs::write(
        dir.join("project.hor"),
        "project { name: \"game\", namespace: Game, version: 1.0.0, entry: Game.Main.start, \
         uses: [ffi], rust_plugins: [kit] }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.hor"),
        r#"namespace Game.Main;
using Game.Plugins.kit;
func start(args: list<text>): int {
    println(ffi.plugin("kit").call("greet", ["there"]));
    println(greet("you"));
    println(Game.Plugins.kit.greet("me"));
    0
}
"#,
    )
    .unwrap();

    hidl(&dir, &["plugin", "build"], 0);
    let bindings = std::fs::read_to_string(dir.join("plugins/kit.hor")).unwrap();
    assert!(
        bindings.contains("namespace Game.Plugins.kit;")
            && bindings.contains("func greet(who: text): text"),
        "{bindings}"
    );
    let (listed, _) = hidl(&dir, &["plugin", "list"], 0);
    assert!(
        listed.contains("kit 0.1.0") && listed.contains("greet(who: text) -> text"),
        "{listed}"
    );

    let expected = "hello, there\nhello, you\nhello, me\n";
    assert_eq!(hidl(&dir, &["run"], 0).0, expected);

    // A missing library is built before the program runs.
    let library = dir
        .join(".hidl/plugins")
        .join(format!("kit.{}", std::env::consts::DLL_EXTENSION));
    std::fs::remove_file(&library).unwrap();
    assert_eq!(hidl(&dir, &["run"], 0).0, expected);
    assert!(library.is_file());

    // The sandbox has no `ffi`.
    hidl(&dir, &["run", "--sandbox"], 1);
}
