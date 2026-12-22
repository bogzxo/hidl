use hidl_compiler::mir;
use std::{fs, process::Command};
#[test]
fn target_and_option_change_emitted_mir() {
    let scratch = std::env::temp_dir().join(format!(
        "hidl-build-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&scratch).unwrap();
    let run = |args: &[&str], code: i32| {
        let out = Command::new(env!("CARGO_BIN_EXE_hidl"))
            .current_dir(&scratch)
            .args(args)
            .output()
            .unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?} {err}");
        if code == 1 {
            err
        } else {
            String::from_utf8(out.stdout).unwrap()
        }
    };
    fs::write(
        scratch.join("project.hor"),
        r#"project { name:"arena",namespace:Arena,version:1.0.0,entry:Arena.main,
    options:{
        /// Report each transition.
        trace:false
    }
}
func build(b:Build){
    b.option("level", int, default: 0);
    if (config.trace) b.define(nameof(level),2);
    if (target.os == ios) b.exclude(Arena.DebugTools);
}"#,
    )
    .unwrap();
    fs::write(
        scratch.join("main.hor"),
        r#"namespace Arena;
@if(config.trace) func trace():int=>config.level;
@if(debug) func debug_only():bool=>true;
comptime if(target.has_jit) { const native=10; } else { const native=1; }
func main(args:list<text>):int=>native+config.level;"#,
    )
    .unwrap();
    fs::write(
        scratch.join("tools.hor"),
        "namespace Arena.DebugTools; func tools():int=>42;",
    )
    .unwrap();
    let help = run(&["build", "--help"], 0);
    assert!(help.contains("Report each transition.") && help.contains("level=<int>"));
    let lock = scratch.join("project.lock.hor");
    assert!(!lock.exists());
    for (os, trace, profile, expected) in [
        ("linux", "true", "debug", 12),
        ("ios", "false", "release", 1),
    ] {
        let platform = format!("platform={os}");
        let flag = format!("trace={trace}");
        let text = run(
            &["build", "-D", &platform, "-D", &flag, "--profile", profile],
            0,
        );
        let m = mir::parse(&text.replace("\r\n", "\n")).unwrap();
        mir::verify(&m).unwrap();
        let has = |name: &str| m.functions.values().any(|f| f.name == name);
        assert_eq!(has("trace"), trace == "true");
        assert_eq!(has("debug_only"), profile == "debug");
        assert_eq!(has("tools"), os != "ios");
        run(&["run", "-D", &platform, "-D", &flag], expected);
    }
    let contents = fs::read_to_string(lock).unwrap();
    assert!(
        hidl_syntax::parse(&contents, Default::default())
            .errors
            .is_empty()
    );
    assert!(run(&["build", "-D", "trace=1"], 1).contains("C005 expected bool"));
    assert!(run(&["build", "-D", "trace=true", "-D", "trace=false"], 1).contains("C005 repeated"));
    assert!(run(&["build", "-D", "typo=false"], 1).contains("unknown option"));
}
