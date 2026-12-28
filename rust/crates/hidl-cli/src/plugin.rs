//! `hidl plugin`: Rust crates under `plugins/` that HIDL programs call through `std.ffi`.
//!
//! `build` compiles a crate, puts its library in `.hidl/plugins/` and writes a typed
//! binding module `plugins/<name>.hor`.

use hidl_compiler::{
    Module,
    packages::{Manifest, ManifestError, parse_manifest},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

/// The plugin SDK travels inside the `hidl` binary, so that building a plugin needs
/// nothing but `cargo`.
const SDK_MANIFEST: &str = include_str!("../../hidl-plugin-sdk/Cargo.toml");
const SDK_SOURCE: &str = include_str!("../../hidl-plugin-sdk/src/lib.rs");

const USAGE: &str = "usage: hidl plugin new NAME | build [NAME] | list";

const CRATE_MANIFEST: &str = r#"[workspace]

[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
# Written by `hidl plugin build`.
hidl-plugin-sdk = { path = "../../.hidl/sdk/hidl-plugin-sdk" }
"#;

const CRATE_SOURCE: &str = r#"//! The `{name}` plugin. Build it with `hidl plugin build {name}`.

use hidl_plugin_sdk::prelude::*;

fn greet(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Text(format!("hello, {}", args.text(0)?)))
}

hidl_plugin! {
    name: "{name}",
    version: "0.1.0",
    functions: [
        greet(who: text) -> text: "A greeting.",
    ]
}
"#;

/// Names that cannot be used as they are in a generated module.
const RESERVED: &[&str] = &[
    "abstract", "and", "annotation", "as", "async", "at", "await", "base", "behaviour", "break", "catch",
    "class",
    "component", "const", "continue", "do", "else", "em", "entity", "enum", "event",
    "expects", "extend", "false", "ffi", "fixed_tick", "for", "from", "frozen", "func", 
    "if", "import", "in", "interface", "internal", "it", "layout", "let",
    "loose", "match", "me", "mut", "namespace", "new", "not", "null", "on",
    "open", "or", "out", "override", "panel", "par", "partial", "prefab", "preview", "print",
    "private", "public", "pure", "record", "ref", "reload", "return", "scene", "sealed",
    "static", "struct", "style", "this",
    "thread", "throw", "tick", "true", "try", "type", "union", "using", "var", "version", "when", "while",
    "with", "within", "yield",
];

struct Paths {
    crate_dir: PathBuf,
    library: PathBuf,
    target: PathBuf,
    sdk: PathBuf,
    binding: PathBuf,
}

impl Paths {
    fn new(root: &Path, name: &str) -> Self {
        let state = root.join(".hidl");
        Self {
            crate_dir: root.join("plugins").join(name),
            library: state
                .join("plugins")
                .join(format!("{name}.{}", env::consts::DLL_EXTENSION)),
            target: state.join("plugins").join("target"),
            sdk: state.join("sdk").join("hidl-plugin-sdk"),
            binding: root.join("plugins").join(format!("{name}.hor")),
        }
    }
}

pub(crate) fn command(
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<u8, String> {
    let mut word = || {
        args.next()
            .map(|s| s.into_string().map_err(|_| USAGE.to_owned()))
            .transpose()
    };
    let subcommand = word()?.ok_or(USAGE)?;
    let name = word()?;
    if word()?.is_some() {
        return Err(USAGE.into());
    }
    let root = std::path::absolute(".").map_err(|e| e.to_string())?;
    match (subcommand.as_str(), name) {
        ("new", Some(name)) => new(&root, &name),
        ("build", name) => {
            let names = match name {
                Some(name) => vec![name],
                None => crates(&root)?,
            };
            if names.is_empty() {
                return Err("no plugins in plugins/. Create one with `hidl plugin new`".into());
            }
            for name in names {
                build(&root, &name)?;
            }
            Ok(0)
        }
        ("list", None) => list(&root),
        _ => Err(USAGE.into()),
    }
}

/// A plugin name is a crate name and a file name, so it holds no directory parts.
fn check_name(name: &str) -> Result<(), String> {
    let valid = name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(format!(
            "invalid plugin name `{name}`: use a letter followed by letters, digits, `_` or `-`"
        ))
    }
}

fn at(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |error| format!("{}: {error}", path.display())
}

fn new(root: &Path, name: &str) -> Result<u8, String> {
    check_name(name)?;
    let paths = Paths::new(root, name);
    if paths.crate_dir.exists() {
        return Err(format!("{}: already exists", paths.crate_dir.display()));
    }
    let source = paths.crate_dir.join("src");
    fs::create_dir_all(&source).map_err(at(&source))?;
    for (path, text) in [
        (paths.crate_dir.join("Cargo.toml"), CRATE_MANIFEST),
        (source.join("lib.rs"), CRATE_SOURCE),
    ] {
        fs::write(&path, text.replace("{name}", name)).map_err(at(&path))?;
    }
    println!("Created {}", paths.crate_dir.display());
    println!(
        "Add `rust_plugins: [{name}]` to project.hor, then run `hidl plugin build {name}`."
    );
    Ok(0)
}

/// The names of the plugin crates of a project, sorted.
fn crates(root: &Path) -> Result<Vec<String>, String> {
    let dir = root.join("plugins");
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    let mut names = vec![];
    for entry in fs::read_dir(&dir).map_err(at(&dir))? {
        let entry = entry.map_err(at(&dir))?;
        if entry.path().join("Cargo.toml").is_file()
            && let Some(name) = entry.file_name().to_str()
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

fn write_if_changed(path: &Path, text: &str) -> Result<(), String> {
    if fs::read_to_string(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    fs::write(path, text).map_err(at(path))
}

/// Put the SDK where the plugin crates expect it: the copy built into this binary, or
/// the one `HIDL_PLUGIN_SDK` points at.
fn install_sdk(sdk: &Path) -> Result<(), String> {
    let (manifest, source) = match env::var_os("HIDL_PLUGIN_SDK").filter(|v| !v.is_empty()) {
        Some(from) => {
            let from = PathBuf::from(from);
            let read = |path: PathBuf| fs::read_to_string(&path).map_err(at(&path));
            (
                read(from.join("Cargo.toml"))?,
                read(from.join("src").join("lib.rs"))?,
            )
        }
        None => (SDK_MANIFEST.to_owned(), SDK_SOURCE.to_owned()),
    };
    let dir = sdk.join("src");
    fs::create_dir_all(&dir).map_err(at(&dir))?;
    write_if_changed(&sdk.join("Cargo.toml"), &manifest)?;
    write_if_changed(&dir.join("lib.rs"), &source)
}

fn cargo() -> Command {
    Command::new(
        env::var_os("CARGO")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "cargo".into()),
    )
}

fn has_cargo() -> bool {
    cargo()
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn build(root: &Path, name: &str) -> Result<(), String> {
    check_name(name)?;
    let paths = Paths::new(root, name);
    let manifest = paths.crate_dir.join("Cargo.toml");
    if !manifest.is_file() {
        return Err(format!("{}: plugin crate not found", manifest.display()));
    }
    install_sdk(&paths.sdk)?;
    let status = cargo()
        .args(["build", "--release", "--manifest-path"])
        .arg(&manifest)
        .arg("--target-dir")
        .arg(&paths.target)
        // A cross target would move the output and could not be loaded here.
        .env_remove("CARGO_BUILD_TARGET")
        .current_dir(&paths.crate_dir)
        // Standard output may be a debug adapter session.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("plugin `{name}`: can't run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("plugin `{name}`: cargo build failed"));
    }
    let built = paths.target.join("release").join(format!(
        "{}{}.{}",
        env::consts::DLL_PREFIX,
        name.replace('-', "_"),
        env::consts::DLL_EXTENSION
    ));
    if !built.is_file() {
        return Err(format!(
            "{}: not produced by cargo. The crate requires `crate-type = [\"cdylib\"]`",
            built.display()
        ));
    }
    fs::copy(&built, &paths.library).map_err(at(&paths.library))?;
    // The copy keeps the time of the artifact; staleness is judged against this one.
    fs::File::options()
        .write(true)
        .open(&paths.library)
        .and_then(|file| file.set_modified(SystemTime::now()))
        .map_err(at(&paths.library))?;
    let library = hidl_ffi::Library::load(&paths.library)?;
    let binding = bindings(name, namespace(root)?.as_deref(), library.manifest());
    let header = header(name);
    if fs::read_to_string(&paths.binding).is_ok_and(|current| !current.starts_with(&header)) {
        return Err(format!(
            "{}: not generated by `hidl plugin build`. Move the file to another folder",
            paths.binding.display()
        ));
    }
    write_if_changed(&paths.binding, &binding)?;
    eprintln!("Built plugin {name}: {}", paths.library.display());
    Ok(())
}

/// The root namespace of the project at `root`, if there is a project.
fn namespace(root: &Path) -> Result<Option<String>, String> {
    Ok(manifest(root)?.map(|manifest| manifest.namespace))
}

fn manifest(root: &Path) -> Result<Option<Manifest>, String> {
    let path = root.join("project.hor");
    if !path.is_file() {
        return Ok(None);
    }
    let source = fs::read_to_string(&path).map_err(at(&path))?;
    let said = |e: ManifestError| format!("{}: {} {}", path.display(), e.code, e.message);
    let manifest = parse_manifest(Module { path: "project.hor", source: &source }).map_err(said)?;
    // The functions of a plugin are in it.
    match manifest.missing("namespace") {
        Some(missing) => Err(said(missing)),
        None => Ok(Some(manifest)),
    }
}

fn header(name: &str) -> String {
    format!("// plugins/{name}.hor - generated by `hidl plugin build`; do not edit.\n")
}

fn is_identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `name`, suffixed with `_` until it is neither reserved nor already used.
fn unused(name: &str, used: &[String]) -> String {
    let mut name = name.to_owned();
    while RESERVED.contains(&name.as_str()) || used.contains(&name) {
        name.push('_');
    }
    name
}

fn hidl_type(kind: &str) -> &'static str {
    match kind {
        "int" => "int",
        "float" => "float",
        "text" => "text",
        "bool" => "bool",
        "bytes" => "Buffer<u8>",
        "list" => "list",
        "map" => "map",
        _ => "dynamic",
    }
}

/// The module that wraps every function of a plugin with its types and documentation.
fn bindings(name: &str, namespace: Option<&str>, manifest: &hidl_ffi::Manifest) -> String {
    let mut out = header(name);
    if let Some(namespace) = namespace {
        out.push_str(&format!(
            "namespace {namespace}.Plugins.{};\n",
            name.replace('-', "_")
        ));
    }
    let mut functions = Vec::new();
    for function in &manifest.functions {
        // The names are written into source text, so they must be plain identifiers.
        if !is_identifier(&function.name)
            || !function.params.iter().all(|(param, _)| is_identifier(param))
        {
            eprintln!(
                "plugin `{name}`: skipped `{}` because the name isn't valid in HIDL",
                function.name.escape_debug()
            );
            continue;
        }
        let wrapper = unused(&function.name, &functions);
        let mut params = Vec::new();
        let mut declared = Vec::new();
        for (param, kind) in &function.params {
            let param = unused(param, &params);
            declared.push(format!("{param}: {}", hidl_type(kind)));
            params.push(param);
        }
        out.push('\n');
        for line in function.doc.lines() {
            out.push_str("/// ");
            out.extend(line.chars().filter(|c| !c.is_control()));
            out.push('\n');
        }
        out.push_str(&format!(
            "func {wrapper}({}): {} =>\n    ffi.plugin(\"{name}\").call(\"{}\", [{}]);\n",
            declared.join(", "),
            hidl_type(&function.result),
            function.name,
            params.join(", ")
        ));
        functions.push(wrapper);
    }
    out
}

fn list(root: &Path) -> Result<u8, String> {
    let dir = root.join(".hidl").join("plugins");
    let mut libraries = vec![];
    if dir.is_dir() {
        for entry in fs::read_dir(&dir).map_err(at(&dir))? {
            let path = entry.map_err(at(&dir))?.path();
            if path.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e == env::consts::DLL_EXTENSION)
            {
                libraries.push(path);
            }
        }
    }
    libraries.sort();
    if libraries.is_empty() {
        println!("No plugins built. Use `hidl plugin build`.");
        return Ok(0);
    }
    let mut failed = false;
    for path in libraries {
        match hidl_ffi::Library::load(&path) {
            Ok(library) => {
                let manifest = library.manifest();
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                println!("{name} {}", manifest.version);
                for function in &manifest.functions {
                    let params: Vec<String> = function
                        .params
                        .iter()
                        .map(|(name, kind)| format!("{name}: {kind}"))
                        .collect();
                    println!(
                        "  {}({}) -> {}  {}",
                        function.name,
                        params.join(", "),
                        function.result,
                        function.doc
                    );
                }
            }
            Err(error) => {
                failed = true;
                eprintln!("{error}");
            }
        }
    }
    Ok(u8::from(failed))
}

/// The latest change to any file of a plugin crate.
fn newest(dir: &Path) -> Option<SystemTime> {
    let mut latest = None;
    let mut todo = vec![dir.to_owned()];
    while let Some(dir) = todo.pop() {
        for entry in fs::read_dir(&dir).ok()?.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() {
                if name != "target" && !name.starts_with('.') {
                    todo.push(entry.path());
                }
            } else if let Ok(time) = entry.metadata().and_then(|m| m.modified()) {
                latest = latest.max(Some(time));
            }
        }
    }
    latest
}

/// Before a project runs or builds: compile each plugin its manifest declares when the
/// library or the binding module is missing, or the library is older than its sources.
pub(crate) fn ensure_built(root: &Path) -> Result<(), String> {
    // A broken manifest is reported, with its place, by the compiler.
    let Ok(Some(manifest)) = manifest(root) else {
        return Ok(());
    };
    if manifest.rust_plugins.is_empty() {
        return Ok(());
    }
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    for name in &manifest.rust_plugins {
        check_name(name)?;
        let paths = Paths::new(&root, name);
        let built = fs::metadata(&paths.library).and_then(|m| m.modified()).ok();
        let stale = match built {
            Some(built) => {
                !paths.binding.is_file()
                    || newest(&paths.crate_dir).is_some_and(|changed| changed > built)
            }
            None => true,
        };
        if !stale {
            continue;
        }
        if paths.crate_dir.join("Cargo.toml").is_file() && has_cargo() {
            build(&root, name)?;
        } else if built.is_none() {
            return Err(format!(
                "plugin `{name}` is missing: {} doesn't exist and can't be built here",
                paths.library.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_are_typed_and_avoid_reserved_names() {
        let manifest = hidl_ffi::Manifest {
            name: "kit".into(),
            version: "0.1.0".into(),
            functions: vec![hidl_ffi::Function {
                name: "match".into(),
                doc: "First line.\nSecond line.".into(),
                params: vec![
                    ("type".into(), "bytes".into()),
                    ("type_".into(), "other".into()),
                ],
                result: "int".into(),
            }],
        };
        assert_eq!(
            bindings("text-kit", Some("Game"), &manifest),
            "// plugins/text-kit.hor - generated by `hidl plugin build`; do not edit.\n\
             namespace Game.Plugins.text_kit;\n\
             \n\
             /// First line.\n\
             /// Second line.\n\
             func match_(type_: Buffer<u8>, type__: dynamic): int =>\n    \
             ffi.plugin(\"text-kit\").call(\"match\", [type_, type__]);\n"
        );
    }

    #[test]
    fn names_cannot_reach_other_directories() {
        for name in ["", "../x", "a/b", "a\\b", "1a", "-a", "a.b"] {
            assert!(check_name(name).is_err(), "{name}");
        }
        assert!(check_name("text-kit_2").is_ok());
    }
}
