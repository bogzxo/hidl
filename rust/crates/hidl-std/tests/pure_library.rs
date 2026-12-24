//! The pure library: what `hidl-std` holds without its `system` feature, for
//! hosts in a browser or on a phone. It is the same with the feature, so a
//! script finds the same functions wherever it runs.
//!
//! `cargo test -p hidl-std --no-default-features --test pure_library` runs this
//! against the small build.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Value, Vm};
use hidl_std::{Capabilities, Capability, install};

/// Module, and its functions in the order they are exported.
const PURE: &[(&str, &str)] = &[
    (
        "math",
        "sin cos tan asin acos atan exp exp2 log log2 log10 sqrt cbrt floor ceil round \
         trunc abs pick atan2 pow hypot",
    ),
    ("random", "int float pick seed bits unit"),
    ("value", "len typeof"),
    ("format", "render"),
    ("text", "length trim upper lower contains slice starts_with ends_with replace index_of int float split join"),
    ("list", "slice concat reverse contains index_of sort"),
    ("map", "keys values contains with without"),
    ("color", "from_hex oklch to_oklch lighter darker gradient"),
    ("hidl", "parse stringify"),
    ("", "print println"),
    ("log", "info warn error"),
    ("json", "parse try_parse stringify stringify_pretty encode get_path"),
    ("hor", "encode encode_pretty decode try_decode apply"),
    ("toml", "parse try_parse stringify"),
    ("csv", "parse stringify"),
    ("compress", "gzip gunzip deflate inflate zlib unzlib lz4 unlz4 to_text"),
    ("archive", "create_zip read_zip"),
    (
        "regex",
        "is_match find find_all captures captures_all replace replace_all split escape",
    ),
    (
        "crypto",
        "sha256 sha512 blake3 sha256_bytes blake3_bytes hmac_sha256 base64_encode \
         base64_decode base64url_encode base64url_decode hex_encode hex_decode \
         constant_time_eq",
    ),
    (
        "path",
        "join join_all dirname basename stem ext with_ext normalize is_absolute \
         relative separator",
    ),
];

/// Those a script can call. The compiler has a few of its own, whose names have a `$`.
fn named() -> impl Iterator<Item = &'static str> {
    hidl_std::exports().map(|export| export.name()).filter(|name| !name.contains('$'))
}

#[test]
fn the_pure_library_has_exactly_these_exports() {
    let expected: Vec<String> = PURE
        .iter()
        .flat_map(|(module, functions)| {
            functions.split_whitespace().map(move |function| match *module {
                "" => format!("core.{function}"),
                module => format!("core.{module}.{function}"),
            })
        })
        .collect();
    let exports: Vec<_> = named().collect();
    assert_eq!(exports, expected);
    assert_eq!(exports.len(), 129);
}

/// The catalogue is what editors show. It lists the rest only where it exists.
#[test]
fn only_the_system_feature_adds_functions_that_need_a_capability() {
    let catalog = hidl_std::catalog();
    let pure = catalog.iter().filter(|entry| entry.requires.is_empty());
    assert_eq!(pure.count(), named().count());
    let needs = |capability| catalog.iter().any(|e| e.requires.contains(&capability));
    for capability in [
        Capability::Ui,
        Capability::Fs,
        Capability::Net,
        Capability::Process,
        Capability::Env,
        Capability::Clock,
        Capability::Entropy,
        Capability::Ffi,
    ] {
        assert_eq!(needs(capability), cfg!(feature = "system"), "{capability:?}");
    }
    assert_eq!(hidl_std::handle_kinds().is_empty(), !cfg!(feature = "system"));
}

#[test]
fn a_script_runs_on_the_pure_library() {
    let source = r#"
        func main(): text {
            println("score {7}");
            log.warn(math.sqrt(16.0));
            let turned = quat.axis_angle(vec3(0.0, 1.0, 0.0), 90.0) * vec3(0.0, 0.0, -1.0);
            let saved = json.parse(json.stringify({ x: math.round(turned.x), tags: ["a"] }));
            let packed = archive.read_zip(archive.create_zip({ "a.txt": hor.encode(saved) }));
            compress.to_text(packed["a.txt"]) + path.stem("maps/one.hor")
        }
    "#;
    let sources = [Module {
        path: "main.hor",
        source,
    }];
    // Granting more than there is does not stop the installation.
    for capabilities in [Capabilities::default(), Capabilities::full()] {
        let program = try_compile(&sources, Profile::Release).unwrap();
        let main = program.lookup("main.hor", "main").unwrap();
        let mut vm = Vm::load(program).unwrap();
        install(&mut vm, capabilities).unwrap();
        let result = vm.call(main, &[]);
        assert!(vm.fault().is_none(), "{:?}", vm.fault());
        let expected = r#"{ "x": -1.0, "tags": ["a"] }one"#;
        assert_eq!(result, Ok(Value::Text(expected.into())));
        assert_eq!(vm.take_output(), "score {7}\n[warn] 4\n");
    }
}
