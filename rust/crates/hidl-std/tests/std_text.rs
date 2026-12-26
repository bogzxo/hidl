//! `std.path`, `std.regex` and the pure part of `std.crypto`.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Value as V, Vm};
use hidl_std::{Capabilities, install};

fn run(source: &str, profile: Profile) -> (Result<V, hidl_runtime::Trap>, Vm) {
    let program = try_compile(
        &[Module {
            path: "test.hor",
            source,
        }],
        profile,
    )
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    install(&mut vm, Capabilities::default()).unwrap();
    let id = vm.program().lookup("test.hor", "check").unwrap();
    let result = vm.call(id, &[]);
    (result, vm)
}

/// Every profile must give the same JSON from `check()`.
fn expect(source: &str, json: &str) {
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let (result, vm) = run(source, profile);
        assert_eq!(
            result,
            Ok(V::Text(json.into())),
            "{profile:?} {:?}",
            vm.fault()
        );
    }
}

#[test]
fn paths_are_handled_as_text() {
    expect(
        r#"
        func slashes(value: text) => regex.replace_all("\\\\", value, "/");
        func check() => core.json.stringify([
            path.basename("dir/file.tar.gz"),
            path.stem("dir/file.tar.gz"),
            path.ext("dir/file.tar.gz"),
            path.dirname("a/b/c"),
            path.dirname("c"),
            path.with_ext("a/x.txt", ".md"),
            slashes(path.normalize("a/./b/../c")),
            slashes(path.relative("a/b/c", "a/d")),
            slashes(path.join("a", "b")),
            slashes(path.join_all(["a", "b", "c"])),
            path.is_absolute("a"),
        ]);
        "#,
        r#"["file.tar.gz","file.tar","gz","a/b","","a/x.md","a/c","../b/c","a/b","a/b/c",false]"#,
    );
}

#[test]
fn regular_expressions_count_characters() {
    expect(
        r#"
        func check() {
            let hit = regex.find("w.r", "héllo wörld");
            let all = regex.find_all("[0-9]+", "a1 b22 c333");
            let found = regex.captures("(?P<year>[0-9]+)-([0-9]+)", "on 2026-12 now");
            let invalid = try regex.is_match("(", "x") else "bad pattern";
            core.json.stringify([
                regex.is_match("^a+$", "aaa"),
                regex.is_match("^a+$", "ab"),
                hit?.start, hit?.end, hit?.text,
                all.length, all[2].text,
                found?.groups, found?.named.year,
                regex.captures("x", "y"),
                regex.find("x", "y"),
                regex.replace("o", "foo", "0"),
                regex.replace_all("(o)", "foo", "$1$1"),
                regex.split("[, ]+", "a, b c"),
                regex.escape("a.b"),
                invalid,
            ])
        }
        "#,
        r#"[true,false,6,9,"wör",3,"333",["2026","12"],"2026",null,null,"f0o","foooo",["a","b","c"],"a\\.b","bad pattern"]"#,
    );
}

#[test]
fn digests_and_encodings_match_known_values() {
    expect(
        r#"
        func check() {
            let invalid = try crypto.base64_decode("!!") else "bad base64";
            core.json.stringify([
                crypto.sha256("abc"),
                crypto.blake3(""),
                crypto.hmac_sha256("key", "The quick brown fox jumps over the lazy dog"),
                crypto.base64_encode("hello"),
                crypto.hex_encode(crypto.base64_decode("aGVsbG8=")),
                crypto.base64url_encode([251, 255]),
                crypto.hex_encode(crypto.base64url_decode("-_8")),
                crypto.hex_encode(crypto.hex_decode("6869")),
                crypto.constant_time_eq("a", "a"),
                crypto.constant_time_eq("a", "b"),
                crypto.sha256_bytes("abc").length,
                crypto.blake3_bytes("abc").length,
                crypto.sha512("abc").length,
                invalid,
            ])
        }
        "#,
        concat!(
            r#"["ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","#,
            r#""af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262","#,
            r#""f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8","#,
            r#""aGVsbG8=","68656c6c6f","-_8","fbff","6869",true,false,32,32,128,"bad base64"]"#
        ),
    );
}
