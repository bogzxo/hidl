//! `std.fs`, `std.time`, `std.env`, `std.process` and operating system randomness.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Value as V, Vm};
use hidl_std::{Capabilities, install};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::made;

fn vm(source: &str) -> Vm {
    let program = try_compile(
        &[Module {
            path: "test.hor",
            source,
        }],
        Profile::Dev,
    )
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    let mut capabilities = Capabilities::default();
    capabilities.fs = true;
    capabilities.env = true;
    capabilities.clock = true;
    capabilities.entropy = true;
    capabilities.process = true;
    install(&mut vm, capabilities).unwrap();
    // Nobody looks after waits here, so another program has to be through at once.
    vm.set_can_wait(false);
    vm
}

/// Run `check(args..)` and give back the JSON text it returns.
fn check(source: &str, args: &[&str]) -> String {
    let mut vm = vm(source);
    let id = vm.program().lookup("test.hor", "check").unwrap();
    let args: Vec<V> = args.iter().map(|&a| V::Text(a.into())).collect();
    match vm.call(id, &args) {
        Ok(V::Text(json)) => json.as_str().to_owned(),
        other => panic!("{other:?} {:?}", vm.fault()),
    }
}

/// A new, empty folder. It stays behind in the target directory.
fn fresh(name: &str) -> PathBuf {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{name}-{}-{time}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn files_and_directories() {
    let dir = fresh("std-fs");
    let json = check(
        r#"
        func check(dir: text) {
            let file = path.join(dir, "a.txt");
            fs.write_text(file, "one\ntwo\n");
            fs.append_text(file, "three\n");
            let lines = fs.read_lines(file);
            fs.write_bytes(path.join(dir, "b.bin"), [1, 2, 255], true);
            let data = fs.read_bytes(path.join(dir, "b.bin"));
            fs.mkdir_all(path.join(dir, "sub"));
            fs.copy(file, path.join(dir, "sub/c.txt"));
            fs.rename(path.join(dir, "sub/c.txt"), path.join(dir, "sub/d.txt"));
            let names = fs.list_dir(dir);
            let walked = fs.walk(dir).length;
            let shallow = fs.walk(dir, 1).length;
            let matched = fs.glob(path.join(dir, "**/*.txt")).length;
            let details = fs.stat(file);
            let absent = fs.try_read_text(path.join(dir, "no.txt"));
            let failed = try fs.read_text(path.join(dir, "no.txt")) else "caught";
            fs.remove_file(file);
            let gone = fs.exists(file);
            fs.remove_dir(path.join(dir, "sub"), true);
            core.json.stringify([
                lines, data.length, names, walked, shallow, matched,
                details.size, details.is_file, absent, failed, gone,
                fs.is_dir(path.join(dir, "sub")),
            ])
        }
        "#,
        &[dir.to_str().unwrap()],
    );
    assert_eq!(
        json,
        r#"[["one","two","three"],3,["a.txt","b.bin","sub"],4,3,2,14,true,null,"caught",false,false]"#
    );
}

#[test]
fn temporary_files_are_created() {
    let json = check(
        r#"
        func check() {
            let file = fs.temp_file("hidl-test-");
            let made = fs.is_file(file);
            let named = regex.is_match("^hidl-test-", path.basename(file));
            fs.remove_file(file);
            core.json.stringify([made, named, fs.is_dir(fs.temp_dir())])
        }
        "#,
        &[],
    );
    assert_eq!(json, "[true,true,true]");
}

#[test]
fn clocks_and_randomness() {
    let json = check(
        r#"
        func check() {
            let start = time.instant_ns();
            time.sleep_ms(5);
            let bad = try time.format(0, "%Q") else "bad pattern";
            core.json.stringify([
                time.now_ms() > 1700000000000,
                time.elapsed_ms(start) >= 4.0,
                time.format(0, "%Y-%m-%d"),
                time.parse_iso("1970-01-01T00:00:01Z"),
                time.now_iso().length,
                bad,
                crypto.uuid_v4().length,
                crypto.random_bytes(16).length,
                crypto.random_int(7, 7),
                crypto.random_float() < 1.0,
            ])
        }
        "#,
        &[],
    );
    assert_eq!(
        json,
        r#"[true,true,"1970-01-01",1000,24,"bad pattern",36,16,7,true]"#
    );
}

#[test]
fn environment_and_script_arguments() {
    hidl_std::env::set_script_args(vec!["one".into(), "two".into()]);
    let json = check(
        r#"
        func check() => core.json.stringify([
            env.args(),
            env.os(),
            env.get("PATH") == null,
            env.get("HIDL_STD_SURELY_UNSET"),
        ]);
        "#,
        &[],
    );
    assert_eq!(
        json,
        format!(
            r#"[["one","two"],"{}",false,null]"#,
            std::env::consts::OS
        )
    );
}

#[test]
fn what_the_library_makes_has_its_parts() {
    let source = r#"
        func check(dir: text, program: text) {
            let files = path.join(dir, "files");
            fs.write_text(path.join(files, "a.txt"), "one");
            let packed = path.join(dir, "files.zip");
            archive.zip_dir(files, packed);
            let taped = path.join(dir, "files.tar");
            archive.tar_dir(files, taped);
            [
                fs.stat(packed), fs.walk(files)[0], process.run(program, ["--version"]),
                regex.find("[0-9]+", "ab 12"), regex.find_all("[a-z]", "ab")[1],
                regex.captures("a(b)?(?<rest>c)", "ac"), regex.captures_all("a(b)?", "a ab")[0],
                archive.list_zip(packed)[0], archive.list_tar(taped)[0],
            ]
        }
    "#;
    let mut vm = vm(source);
    let id = vm.program().lookup("test.hor", "check").unwrap();
    let dir = fresh("std-parts");
    std::fs::create_dir(dir.join("files")).unwrap();
    let args = [dir.to_str().unwrap(), env!("CARGO")].map(|given| V::Text(given.into()));
    let Ok(V::List(list)) = vm.call(id, &args) else { panic!("{:?}", vm.fault()) };
    let values = vm.heap().list(list).unwrap();
    let names = [
        "FileInfo", "FileEntry", "ProcessResult", "RegexMatch", "RegexMatch", "RegexCaptures", "RegexCaptures",
        "ArchiveEntry", "ArchiveEntry",
    ];
    assert_eq!(values.len(), names.len());
    for (name, value) in names.into_iter().zip(values) {
        made::has_its_parts(vm.heap(), name, value);
    }
}

#[test]
fn processes_run_without_a_shell() {
    let json = check(
        r#"
        func check(program: text) {
            let out = process.run(program, ["--version"]);
            let missing = try process.run("hidl-no-such-program", []) else "not found";
            core.json.stringify([
                out.ok, out.status, regex.is_match("^cargo ", out.stdout), missing,
                process.id() > 0,
            ])
        }
        "#,
        &[env!("CARGO")],
    );
    assert_eq!(json, r#"[true,0,true,"not found",true]"#);
}

#[test]
fn a_process_that_runs_too_long_is_stopped() {
    // A program and three arguments that keep it busy for about 30 seconds.
    let args: [&str; 4] = if cfg!(windows) {
        ["ping", "-n", "30", "127.0.0.1"]
    } else {
        ["sleep", "30", "0", "0"]
    };
    let started = std::time::Instant::now();
    let json = check(
        r#"
        func check(program: text, a: text, b: text, c: text) {
            let result = try process.run(program, [a, b, c], new { timeout_ms: 300 }) else "timed out";
            core.json.stringify([result])
        }
        "#,
        &args,
    );
    assert_eq!(json, r#"["timed out"]"#);
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}
