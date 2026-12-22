//! Build the sample plugin with `cargo` and call it through the loader.
use hidl_ffi::{Library, PluginValue as P};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Write a `cdylib` crate under the test directory, build it and give the library.
fn build_crate(name: &str, cargo_toml: &str, source: &str) -> PathBuf {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(work.join("src")).unwrap();
    std::fs::write(work.join("Cargo.toml"), cargo_toml).unwrap();
    std::fs::write(work.join("src/lib.rs"), source).unwrap();

    let target = work.join("target");
    let cargo = |offline: bool| {
        let mut command = Command::new(env!("CARGO"));
        command
            .args(["build", "--manifest-path"])
            .arg(work.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .env_remove("CARGO_BUILD_TARGET");
        if offline {
            command.arg("--offline");
        }
        command.status().unwrap().success()
    };
    assert!(cargo(true) || cargo(false), "{name} did not build");
    target.join("debug").join(format!(
        "{}{}.{}",
        std::env::consts::DLL_PREFIX,
        name.replace('-', "_"),
        std::env::consts::DLL_EXTENSION
    ))
}

/// The fixture, copied out of the source tree and pointed at the SDK.
fn build() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = manifest_dir.join("tests/fixtures/sample-plugin");
    let sdk = manifest_dir.join("../hidl-plugin-sdk");
    let cargo_toml = std::fs::read_to_string(fixture.join("Cargo.toml"))
        .unwrap()
        .replace(
            "../../../../hidl-plugin-sdk",
            &sdk.to_str().unwrap().replace('\\', "/"),
        );
    let source = std::fs::read_to_string(fixture.join("src/lib.rs")).unwrap();
    build_crate("sample-plugin", &cargo_toml, &source)
}

/// A library with no dependencies that is not a usable plugin.
fn build_impostor(name: &str, source: &str) -> PathBuf {
    let cargo_toml = format!(
        "[workspace]\n[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\
         edition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n"
    );
    build_crate(name, &cargo_toml, source)
}

fn library() -> Library {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    Library::load(BUILT.get_or_init(build)).unwrap()
}

fn text(value: &str) -> P {
    P::Text(value.into())
}

#[test]
fn the_manifest_describes_every_function() {
    let library = library();
    let manifest = library.manifest();
    assert_eq!((&*manifest.name, &*manifest.version), ("sample", "0.1.0"));
    let names: Vec<&str> = manifest.functions.iter().map(|f| &*f.name).collect();
    assert_eq!(
        names,
        [
            "add", "scale", "greet", "flip", "negate", "total", "reversed", "echo", "refuse",
            "boom"
        ]
    );
    let add = &manifest.functions[0];
    assert_eq!(add.doc, "Add two numbers.");
    assert_eq!(
        add.params,
        [("a".into(), "int".into()), ("b".into(), "int".into())]
    );
    assert_eq!(add.result, "int");
    assert!(manifest.functions[9].params.is_empty());
}

#[test]
fn every_type_crosses_both_ways() {
    let library = library();
    let call = |name: &str, args: &[P]| library.call(name, args).unwrap();
    assert_eq!(call("add", &[P::Int(40), P::Int(2)]), P::Int(42));
    assert_eq!(
        call("scale", &[P::Float(1.5), P::Int(2)]),
        P::Float(3.0)
    );
    assert_eq!(call("greet", &[text("🐾 \"x\"")]), text("hello, 🐾 \"x\""));
    assert_eq!(
        call("flip", &[P::Bytes(vec![0, 1, 255])]),
        P::Bytes(vec![255, 1, 0])
    );
    assert_eq!(call("negate", &[P::Bool(true)]), P::Bool(false));
    assert_eq!(
        call("total", &[P::List(vec![P::Int(1), P::Int(2), P::Int(3)])]),
        P::Int(6)
    );
    let map = |entries: &[(&str, i64)]| {
        P::Map(
            entries
                .iter()
                .map(|&(key, value)| (key.to_owned(), P::Int(value)))
                .collect(),
        )
    };
    assert_eq!(
        call("reversed", &[map(&[("z", 1), ("a", 2)])]),
        map(&[("a", 2), ("z", 1)])
    );
    let nested = P::List(vec![P::Null, P::Float(2.0), map(&[("k", -1)])]);
    assert_eq!(call("echo", std::slice::from_ref(&nested)), nested);
}

#[test]
fn errors_and_panics_come_back_as_messages() {
    let library = library();
    assert_eq!(
        library.call("refuse", &[text("no")]),
        Err("refused: no".to_owned())
    );
    let panic = library.call("boom", &[]).unwrap_err();
    assert!(panic.contains("boom went the plugin"), "{panic}");
    let arity = library.call("add", &[P::Int(1)]).unwrap_err();
    assert!(arity.contains("takes 2 arguments"), "{arity}");
    let kind = library.call("greet", &[P::Int(1)]).unwrap_err();
    assert!(kind.contains("must be text"), "{kind}");
    let unknown = library.call("missing", &[]).unwrap_err();
    assert!(unknown.contains("unknown function"), "{unknown}");
    // The library still works after all of that.
    assert_eq!(library.call("add", &[P::Int(1), P::Int(1)]), Ok(P::Int(2)));
}

#[test]
fn files_that_are_not_plugins_are_refused() {
    let missing = Library::load(Path::new("no-such-library")).unwrap_err();
    assert!(missing.contains("no such library"), "{missing}");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(Library::load(&source).is_err());
}

#[test]
fn a_library_without_the_entry_symbol_is_refused() {
    let path = build_impostor(
        "no-symbol",
        "#[unsafe(no_mangle)]\npub extern \"C\" fn something_else() {}\n",
    );
    let error = Library::load(&path).unwrap_err();
    assert!(error.contains("missing symbol `hidl_plugin_v1`"), "{error}");
}

#[test]
fn another_interface_version_is_refused() {
    let path = build_impostor(
        "wrong-abi",
        "static VERSION: u32 = 2;\n\
         #[unsafe(no_mangle)]\n\
         pub extern \"C\" fn hidl_plugin_v1() -> *const u32 {\n    &VERSION\n}\n",
    );
    let error = Library::load(&path).unwrap_err();
    assert!(error.contains("version 2 is not supported"), "{error}");
}
