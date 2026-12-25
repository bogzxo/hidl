use hidl_compiler::mir;
use std::{fs, process::Command};

/// Only what the engine draws is left out of a release build.
#[test]
fn a_release_build_keeps_a_debug_of_the_project() {
    let folder = std::env::temp_dir().join(format!("hidl-own-debug-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir(&folder).unwrap();
    for (file, text) in [
        ("project.hor", "project { name: \"notes\", namespace: Notes, version: 1.0.0, entry: Notes.main }"),
        ("log.hor", "class Log { public: func note(n: int) { print(n); } }\ninternal let debug = Log();\n"),
        ("main.hor", "func count(): int { return 7; }\nfunc main() { debug.note(count()); }\n"),
    ] {
        fs::write(folder.join(file), text).unwrap();
    }
    let build = ["build", "--emit-mir", "--profile", "release"];
    let out = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(&folder).args(build).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let module = mir::parse(&String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")).unwrap();
    assert!(module.functions.values().any(|f| f.name == "count"), "the call is gone");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_program_has_what_its_target_and_its_options_ask_for() {
    let folder = std::env::temp_dir().join(format!("hidl-build-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir(&folder).unwrap();
    let run = |args: &[&str], code: i32| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
        let out = command.current_dir(&folder).args(args).output().unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?} {err}");
        match code {
            1 => err,
            _ => String::from_utf8(out.stdout).unwrap(),
        }
    };
    let project = r#"project { name:"arena",namespace:Arena,version:1.0.0,entry:Arena.main,
    options:{
        /// Report each transition.
        trace:false,
        level:0,
    }
}
"#;
    let main = r#"namespace Arena;
@if(config.trace) func trace():int=>1;
@if(profile.debug) func debug_only():bool=>true;
@if(target.os == "ios") func small():int=>2;
@if(config.level == 2) const LEVEL = 2;
@if(config.level != 2) const LEVEL = 1;
func main(args:list<text>):int=>10+LEVEL;"#;
    fs::write(folder.join("project.hor"), project).unwrap();
    fs::write(folder.join("main.hor"), main).unwrap();
    let help = run(&["build", "--help"], 0);
    assert!(help.contains("Report each transition.") && help.contains("level=<int>"));
    let lock = folder.join("project.lock.hor");
    assert!(!lock.exists());
    for (os, trace, level, profile) in [
        ("linux-x64", "true", 2, "debug"),
        ("ios-arm64", "false", 0, "release"),
    ] {
        let trace_is = format!("trace={trace}");
        let level_is = format!("level={level}");
        let options = ["-D", &trace_is, "-D", &level_is];
        let build = ["build", "--emit-mir", "--target", os, "--profile", profile];
        let text = run(&[&build[..], &options].concat(), 0);
        let module = mir::parse(&text.replace("\r\n", "\n")).unwrap();
        mir::verify(&module).unwrap();
        let has = |name: &str| module.functions.values().any(|f| f.name == name);
        assert_eq!(has("trace"), trace == "true");
        assert_eq!(has("debug_only"), profile == "debug");
        assert_eq!(has("small"), os == "ios-arm64");
        run(
            &[&["run"][..], &options].concat(),
            if level == 2 { 12 } else { 11 },
        );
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

    // What is wrong with a condition is said with its place.
    let twice = main.replace("config.trace", "config.trase");
    fs::write(folder.join("main.hor"), twice).unwrap();
    let said = run(&["check", "."], 1);
    assert!(
        said.contains("main.hor:2:5: error[C005]: project.hor has no option 'trase'"),
        "{said}"
    );
    fs::write(folder.join("main.hor"), main).unwrap();
    fs::write(
        folder.join("project.hor"),
        format!("{project}func build(b: Build) {{ }}"),
    )
    .unwrap();
    assert!(run(&["check", "."], 1).contains("project.hor has no functions"));
    fs::remove_dir_all(folder).unwrap();
}
