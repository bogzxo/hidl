//! `std.compress` and `std.archive` driven from HIDL source.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::buffer::BufferElem;
use hidl_runtime::{BufferData, Trap, Value as V, Vm};
use hidl_std::{Capabilities, install};
use std::io::{Cursor, Write};
use std::path::Path;

const SOURCE: &str = r#"
func text_of(data: dynamic): text => core.compress.to_text(data);
func gzip(s: text): text => text_of(core.compress.gunzip(core.compress.gzip(s, 9)));
func deflate(s: text): text => text_of(core.compress.inflate(core.compress.deflate(s)));
func zlib(s: text): text => text_of(core.compress.unzlib(core.compress.zlib(s)));
func lz4(s: text): text => text_of(core.compress.unlz4(core.compress.lz4(s)));
func gunzip(data: dynamic): dynamic => core.compress.gunzip(data);
func unlz4(data: dynamic): dynamic => core.compress.unlz4(data);

func memory(): text => core.json.stringify(core.archive.read_zip(
    core.archive.create_zip(core.json.parse("{\"a.txt\":\"hello\",\"dir/b.txt\":\"x\"}"))));

func zip_dir(src: text, dst: text): int => core.archive.zip_dir(src, dst);
func unzip(src: text, dst: text): text => core.json.stringify(core.archive.unzip(src, dst));
func list_zip(src: text): text => core.json.stringify(core.archive.list_zip(src));
func zip_text(src: text, entry: text): text => core.archive.read_zip_text(src, entry);
func zip_bytes(src: text, entry: text): text => text_of(core.archive.read_zip_entry(src, entry));

func tar_gz_dir(src: text, dst: text): int => core.archive.tar_gz_dir(src, dst);
func tar_dir(src: text, dst: text): int => core.archive.tar_dir(src, dst);
func untar_gz(src: text, dst: text): text => core.json.stringify(core.archive.untar_gz(src, dst));
func untar(src: text, dst: text): text => core.json.stringify(core.archive.untar(src, dst));
func list_tar_gz(src: text): text => core.json.stringify(core.archive.list_tar_gz(src));
func list_tar(src: text): text => core.json.stringify(core.archive.list_tar(src));
"#;

fn vm() -> Vm {
    let program = try_compile(
        &[Module {
            path: "test.hor",
            source: SOURCE,
        }],
        Profile::Debug,
    )
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    let mut caps = Capabilities::default();
    caps.fs = true;
    install(&mut vm, caps).unwrap();
    vm
}

fn call(vm: &mut Vm, name: &str, args: &[V]) -> Result<V, Trap> {
    let id = vm.program().lookup("test.hor", name).unwrap();
    vm.call(id, args)
}

fn s(value: &str) -> V {
    V::Text(value.into())
}

fn p(path: &Path) -> V {
    s(path.to_str().unwrap())
}

#[track_caller]
fn check(vm: &mut Vm, name: &str, args: &[V], want: V) {
    let got = call(vm, name, args);
    assert_eq!(got, Ok(want), "{name}: {:?}", vm.fault());
}

#[track_caller]
fn faults(vm: &mut Vm, name: &str, args: &[V]) {
    assert_eq!(call(vm, name, args), Err(Trap::Fault), "{name} {args:?}");
    vm.abandon();
    vm.finish_tick().unwrap();
}

fn buffer(vm: &mut Vm, bytes: Vec<u8>) -> V {
    let data = BufferData {
        elem: BufferElem::U8,
        bytes,
    };
    V::Buffer(vm.heap_mut().alloc_buffer_data(data).unwrap())
}

fn source_tree(root: &Path) -> std::path::PathBuf {
    let src = root.join("src");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    std::fs::write(src.join("a.txt"), "alpha").unwrap();
    std::fs::write(src.join("sub").join("b.txt"), "beta").unwrap();
    src
}

#[track_caller]
fn extracted(dir: &Path) {
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "alpha");
    assert_eq!(
        std::fs::read_to_string(dir.join("sub").join("b.txt")).unwrap(),
        "beta"
    );
}

#[test]
fn compression_round_trips() {
    let mut v = vm();
    let input = "hidl ".repeat(200);
    for name in ["gzip", "deflate", "zlib", "lz4"] {
        check(&mut v, name, &[s(&input)], s(&input));
    }
    check(
        &mut v,
        "memory",
        &[],
        s(r#"{"a.txt":"aGVsbG8=","dir/b.txt":"eA=="}"#),
    );
}

#[test]
fn decompression_is_bounded() {
    let mut v = vm();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&vec![0; (1 << 20) + 1]).unwrap();
    let bomb = buffer(&mut v, encoder.finish().unwrap());
    faults(&mut v, "gunzip", &[bomb]);
    let huge = buffer(&mut v, vec![0xff, 0xff, 0xff, 0x7f, 0]);
    faults(&mut v, "unlz4", &[huge]);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bomb.zip");
    let zeros = vec![0; (1 << 20) + 1];
    std::fs::write(&path, zip_of(&[("zeros", &zeros)], None)).unwrap();
    let out = dir.path().join("out");
    faults(&mut v, "unzip", &[p(&path), p(&out)]);
    assert!(!out.join("zeros").exists());
}

#[test]
fn zip_files_pack_list_read_and_unpack() {
    let dir = tempfile::tempdir().unwrap();
    let src = source_tree(dir.path());
    let zip = dir.path().join("out.zip");
    let out = dir.path().join("out");
    let mut v = vm();
    check(&mut v, "zip_dir", &[p(&src), p(&zip)], V::Int(2));
    let listing = match call(&mut v, "list_zip", &[p(&zip)]) {
        Ok(V::Text(t)) => t.as_str().to_owned(),
        other => panic!("{other:?} {:?}", v.fault()),
    };
    assert!(listing.contains(r#""name":"a.txt","size":5"#), "{listing}");
    assert!(listing.contains(r#""name":"sub/b.txt""#), "{listing}");
    check(&mut v, "zip_text", &[p(&zip), s("sub/b.txt")], s("beta"));
    check(&mut v, "zip_bytes", &[p(&zip), s("a.txt")], s("alpha"));
    faults(&mut v, "zip_text", &[p(&zip), s("missing")]);
    check(
        &mut v,
        "unzip",
        &[p(&zip), p(&out)],
        s(r#"["a.txt","sub/b.txt"]"#),
    );
    extracted(&out);
}

#[test]
fn tar_files_pack_list_and_unpack() {
    let dir = tempfile::tempdir().unwrap();
    let src = source_tree(dir.path());
    let mut v = vm();
    for (pack, list, unpack, file) in [
        ("tar_gz_dir", "list_tar_gz", "untar_gz", "out.tar.gz"),
        ("tar_dir", "list_tar", "untar", "out.tar"),
    ] {
        let archive = dir.path().join(file);
        let out = dir.path().join(unpack);
        check(&mut v, pack, &[p(&src), p(&archive)], V::Int(2));
        check(
            &mut v,
            list,
            &[p(&archive)],
            s(r#"[{"name":"a.txt","size":5,"compressed_size":null,"is_dir":false},{"name":"sub/b.txt","size":4,"compressed_size":null,"is_dir":false}]"#),
        );
        check(
            &mut v,
            unpack,
            &[p(&archive), p(&out)],
            s(r#"["a.txt","sub/b.txt"]"#),
        );
        extracted(&out);
    }
}

/// A zip with the given files and, optionally, a link entry, names unchecked.
fn zip_of(files: &[(&str, &[u8])], link: Option<(&str, &str)>) -> Vec<u8> {
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    if let Some((name, target)) = link {
        writer.add_symlink(name, target, options).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A tar whose second entry has a raw name and type the builder would refuse.
fn tar_of(name: &str, kind: tar::EntryType) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut good = tar::Header::new_gnu();
    good.set_size(2);
    good.set_mode(0o644);
    builder
        .append_data(&mut good, "good.txt", &b"ok"[..])
        .unwrap();
    let mut header = tar::Header::new_gnu();
    header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
    header.set_entry_type(kind);
    header.set_mode(0o644);
    header.set_size(0);
    if kind.is_symlink() || kind.is_hard_link() {
        header.set_link_name("good.txt").unwrap();
    }
    header.set_cksum();
    builder.append(&header, std::io::empty()).unwrap();
    builder.into_inner().unwrap()
}

#[test]
fn unsafe_entries_are_rejected_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("jail").join("out");
    let mut v = vm();
    let good: (&str, &[u8]) = ("good.txt", b"ok");
    let zips = [
        zip_of(&[good, ("../evil.txt", b"x")], None),
        zip_of(&[good, ("a/../../evil.txt", b"x")], None),
        zip_of(&[good, ("..\\evil.txt", b"x")], None),
        zip_of(&[good, ("/evil.txt", b"x")], None),
        zip_of(&[good, ("C:/evil.txt", b"x")], None),
        zip_of(&[good], Some(("link", "../evil.txt"))),
    ];
    for (i, data) in zips.into_iter().enumerate() {
        let path = dir.path().join(format!("{i}.zip"));
        std::fs::write(&path, data).unwrap();
        faults(&mut v, "unzip", &[p(&path), p(&out)]);
        assert!(!out.join("good.txt").exists(), "zip {i}");
    }
    let tars = [
        tar_of("../evil.txt", tar::EntryType::file()),
        tar_of("/evil.txt", tar::EntryType::file()),
        tar_of("link", tar::EntryType::symlink()),
        tar_of("hard", tar::EntryType::hard_link()),
    ];
    for (i, data) in tars.into_iter().enumerate() {
        let path = dir.path().join(format!("{i}.tar"));
        std::fs::write(&path, data).unwrap();
        faults(&mut v, "untar", &[p(&path), p(&out)]);
        assert!(!out.join("good.txt").exists(), "tar {i}");
    }
    assert!(!dir.path().join("jail").join("evil.txt").exists());
    assert!(!dir.path().join("evil.txt").exists());
}
