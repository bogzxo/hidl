//! Every function of the library does the same in a `thread func` as elsewhere, or the compiler refuses it there.
use hidl_aot::{LoadedAotImage, compile_aot_image};
use hidl_compiler::{Module, Profile, Program, compile, isolation::stays, mir::FnId};
use hidl_native::JitModule;
use hidl_runtime::vm::native::{NativeCompiler, NativeOutcome, NativeTier, Stop};
use hidl_runtime::{Closure, Handle, Trap, Value, Vm};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A call of each function. `DIR` is a folder and `WEB` a server. What changes from call to call is made a thing that
/// doesn't, such as its type.
const CALLS: &str = r#"
math.exp | math.exp(0.5)
math.exp2 | math.exp2(0.5)
math.log | math.log(5.0)
math.log2 | math.log2(5.0)
math.log10 | math.log10(5.0)
math.cbrt | math.cbrt(2.0)
math.trunc | math.trunc(-2.5)
math.pow | math.pow(2.0, 0.5)
math.hypot | math.hypot(3.0, 4.0)
random.int | let n = random.int(1, 6); n >= 1 && n <= 6
random.float | let x = random.float(2.0, 3.0); x >= 2.0 && x < 3.0
random.pick | random.pick(["a", "a"])
random.shuffle | random.shuffle(["a", "a"])
random.seed | random.seed(7); [random.int(0, 1000), random.int(0, 1000)]
random.bits | random.bits(7, 3)
random.unit | random.unit(7, 3)
value.typeof | core.value.typeof("a")
format.render | core.format.render("{} of {}", [1, 2])
text.trim | core.text.trim("  a ")
text.upper | core.text.upper("ab")
text.lower | core.text.lower("AB")
text.slice | core.text.slice("abcd", 1, 3)
text.starts_with | core.text.starts_with("abc", "ab")
text.ends_with | core.text.ends_with("abc", "bc")
text.replace | core.text.replace("abc", "b", "x")
text.index_of | core.text.index_of("abc", "c")
text.int | core.text.int("12")
text.float | core.text.float("1.5")
text.to_fixed | core.text.to_fixed(2.5, 2)
text.pad_end | core.text.pad_end("ab", 4) + "|"
text.pad_start | core.text.pad_start("7", 3, "0")
text.split | core.text.split("a,b", ",")
text.join | core.text.join(["a", "b"], "-")
text.repeat | core.text.repeat("ab", 2)
list.slice | core.list.slice([1, 2, 3], 1, 3)
list.concat | core.list.concat([1], [2])
list.equal | core.list.equal([1, [2]], [1, [2]])
list.reverse | core.list.reverse([1, 2])
list.index_of | core.list.index_of([1, 2], 2)
list.sort | core.list.sort([3, 1, 2])
map.keys | core.map.keys({"a": 1, "b": 2})
map.values | core.map.values({"a": 1, "b": 2})
map.with | core.map.with({"a": 1}, "b", 2)
map.without | core.map.without({"a": 1, "b": 2}, "a")
map.equal | core.map.equal({"a": 1, "b": 2}, {"b": 2, "a": 1})
color.from_hex | core.color.from_hex(0xff8800)
color.oklch | core.color.oklch(0.7, 0.1, 40deg)
color.to_oklch | core.color.to_oklch(core.color.from_hex(0xff8800))
color.lighter | core.color.lighter(core.color.from_hex(0xff8800), 0.1)
color.darker | core.color.darker(core.color.from_hex(0xff8800), 0.1)
color.gradient | core.color.gradient(core.color.from_hex(0xff8800), core.color.from_hex(0x0088ff), 3)
hidl.parse | hidl.parse("[1, 2]")
hidl.stringify | hidl.stringify([1, "a"])
read_line | read_line() == null
print | print("a"); 1
println | println("b"); 1
log.info | log.info("c"); 1
log.warn | log.warn("d"); 1
log.error | log.error("e"); 1
json.parse | json.parse("{\"a\": [1, 2.5]}")
json.try_parse | json.try_parse("{")
json.stringify | json.stringify([1, "a"])
json.stringify_pretty | json.stringify_pretty([1, "a"])
json.encode | json.encode([1], {"pretty": true})
json.get_path | json.get_path(json.parse("{\"a\": [1, 2]}"), "/a/1")
json.read_file | fs.write_text("DIR/a.json", "[1]"); json.read_file("DIR/a.json")
json.write_file | json.write_file("DIR/b.json", [1, 2]); fs.read_text("DIR/b.json")
hor.encode | hor.encode([1, "a"])
hor.encode_pretty | hor.encode_pretty([1, "a"])
hor.decode | hor.decode("[1, 2]")
hor.try_decode | hor.try_decode("[")
hor.apply | hor.apply({"a": 1, "b": 2}, {"a": 5})
hor.save | hor.save("DIR/c.hor", [1]); fs.read_text("DIR/c.hor")
hor.load | hor.save("DIR/d.hor", [1, 2]); hor.load("DIR/d.hor")
hor.try_load | hor.try_load("DIR/none.hor")
toml.parse | toml.parse("a = 1")
toml.try_parse | toml.try_parse("a = ")
toml.stringify | toml.stringify({"a": 1})
csv.parse | csv.parse("a,b\n1,2")
csv.stringify | csv.stringify([["a", "b"], ["1", "2"]])
compress.gzip | compress.to_text(compress.gunzip(compress.gzip("abc")))
compress.gunzip | compress.to_text(compress.gunzip(compress.gzip("abcd")))
compress.deflate | compress.to_text(compress.inflate(compress.deflate("abc")))
compress.inflate | compress.to_text(compress.inflate(compress.deflate("abcd")))
compress.zlib | compress.to_text(compress.unzlib(compress.zlib("abc")))
compress.unzlib | compress.to_text(compress.unzlib(compress.zlib("abcd")))
compress.lz4 | compress.to_text(compress.unlz4(compress.lz4("abc")))
compress.unlz4 | compress.to_text(compress.unlz4(compress.lz4("abcd")))
compress.to_text | compress.to_text(crypto.hex_decode("6162"))
archive.create_zip | core.map.keys(archive.read_zip(archive.create_zip({"a.txt": "abc"})))
archive.read_zip | compress.to_text(archive.read_zip(archive.create_zip({"a.txt": "abc"}))["a.txt"])
archive.zip_dir | FILES archive.zip_dir("DIR/in", "DIR/in.zip")
archive.unzip | FILES archive.zip_dir("DIR/in", "DIR/in.zip"); archive.unzip("DIR/in.zip", "DIR/out")
archive.list_zip | FILES archive.zip_dir("DIR/in", "DIR/in.zip"); archive.list_zip("DIR/in.zip").length
archive.read_zip_entry | FILES archive.zip_dir("DIR/in", "DIR/in.zip"); compress.to_text(archive.read_zip_entry("DIR/in.zip", "a.txt"))
archive.read_zip_text | FILES archive.zip_dir("DIR/in", "DIR/in.zip"); archive.read_zip_text("DIR/in.zip", "a.txt")
archive.tar_gz_dir | FILES archive.tar_gz_dir("DIR/in", "DIR/in.tgz")
archive.tar_dir | FILES archive.tar_dir("DIR/in", "DIR/in.tar")
archive.untar_gz | FILES archive.tar_gz_dir("DIR/in", "DIR/in.tgz"); archive.untar_gz("DIR/in.tgz", "DIR/out2")
archive.untar | FILES archive.tar_dir("DIR/in", "DIR/in.tar"); archive.untar("DIR/in.tar", "DIR/out3")
archive.list_tar_gz | FILES archive.tar_gz_dir("DIR/in", "DIR/in.tgz"); archive.list_tar_gz("DIR/in.tgz").length
archive.list_tar | FILES archive.tar_dir("DIR/in", "DIR/in.tar"); archive.list_tar("DIR/in.tar").length
regex.is_match | regex.is_match("b+", "abbc")
regex.find | regex.find("b+", "abbc")
regex.find_all | regex.find_all("b", "abbc")
regex.captures | regex.captures("(a)(b)", "abc")
regex.captures_all | regex.captures_all("(b)", "abbc")
regex.replace | regex.replace("b", "abbc", "x")
regex.replace_all | regex.replace_all("b", "abbc", "x")
regex.split | regex.split(",", "a,b")
regex.escape | regex.escape("a.b")
crypto.sha256 | crypto.sha256("a")
crypto.sha512 | crypto.sha512("a")
crypto.blake3 | crypto.blake3("a")
crypto.sha256_bytes | crypto.hex_encode(crypto.sha256_bytes("a"))
crypto.blake3_bytes | crypto.hex_encode(crypto.blake3_bytes("a"))
crypto.hmac_sha256 | crypto.hmac_sha256("k", "a")
crypto.base64_encode | crypto.base64_encode("ab?")
crypto.base64_decode | compress.to_text(crypto.base64_decode("YWI/"))
crypto.base64url_encode | crypto.base64url_encode("ab?")
crypto.base64url_decode | compress.to_text(crypto.base64url_decode("YWI_"))
crypto.hex_encode | crypto.hex_encode("ab")
crypto.hex_decode | compress.to_text(crypto.hex_decode("6162"))
crypto.constant_time_eq | crypto.constant_time_eq("a", "a")
crypto.uuid_v4 | crypto.uuid_v4().length
crypto.random_bytes | crypto.random_bytes(4).length
crypto.random_int | crypto.random_int(5, 5)
crypto.random_float | crypto.random_float() < 1.0
path.join | path.join("a", "b")
path.join_all | path.join_all(["a", "b", "c"])
path.dirname | path.dirname("a/b.c")
path.basename | path.basename("a/b.c")
path.stem | path.stem("a/b.c")
path.ext | path.ext("a/b.c")
path.with_ext | path.with_ext("a/b.c", "d")
path.normalize | path.normalize("a/../b")
path.is_absolute | path.is_absolute("a")
path.relative | path.relative("a/b", "a")
path.separator | path.separator()
path.absolute | path.absolute("a")
fs.read_text | FILES fs.read_text("DIR/in/a.txt")
fs.try_read_text | fs.try_read_text("DIR/none")
fs.read_bytes | FILES compress.to_text(fs.read_bytes("DIR/in/a.txt"))
fs.read_lines | FILES fs.read_lines("DIR/in/a.txt")
fs.write_text | fs.write_text("DIR/w.txt", "w"); fs.read_text("DIR/w.txt")
fs.write_bytes | fs.write_bytes("DIR/x.txt", crypto.hex_decode("6162")); fs.read_text("DIR/x.txt")
fs.append_text | fs.write_text("DIR/y.txt", "a"); fs.append_text("DIR/y.txt", "b"); fs.read_text("DIR/y.txt")
fs.exists | fs.exists("DIR/none")
fs.is_file | FILES fs.is_file("DIR/in/a.txt")
fs.is_dir | fs.is_dir("DIR")
fs.mkdir_all | fs.mkdir_all("DIR/m/n"); fs.is_dir("DIR/m/n")
fs.remove_file | fs.write_text("DIR/z.txt", "a"); fs.remove_file("DIR/z.txt"); fs.exists("DIR/z.txt")
fs.remove_dir | fs.mkdir_all("DIR/r"); fs.remove_dir("DIR/r"); fs.exists("DIR/r")
fs.copy | FILES fs.copy("DIR/in/a.txt", "DIR/copy.txt"); fs.read_text("DIR/copy.txt")
fs.rename | fs.write_text("DIR/from.txt", "a"); fs.rename("DIR/from.txt", "DIR/to.txt"); fs.exists("DIR/from.txt")
fs.list_dir | FILES fs.list_dir("DIR/in")
fs.walk | FILES fs.walk("DIR/in")
fs.glob | FILES fs.glob("DIR/in/*.txt")
fs.stat | FILES fs.stat("DIR/in/a.txt").size
fs.data_dir | fs.is_dir(fs.data_dir("hidl-tests"))
fs.temp_dir | fs.is_dir(fs.temp_dir())
fs.temp_file | let made = fs.temp_file(); fs.remove_file(made); made.length > 0
time.now_ms | time.now_ms() > 0
time.now_iso | time.now_iso().length > 0
time.format | time.format(0, "%Y-%m-%d")
time.parse_iso | time.parse_iso("2024-01-01T00:00:00Z")
time.instant_ns | time.instant_ns() >= 0
time.elapsed_ms | time.elapsed_ms(time.instant_ns()) >= 0
time.sleep_ms | time.sleep_ms(1); 1
env.get | env.get("PATH")
env.vars | core.map.keys(env.vars())
env.args | env.args()
env.cwd | env.cwd()
env.exe | env.exe()
env.os | env.os()
env.arch | env.arch()
process.run | process.run(env.exe(), ["--list"]).status
process.id | process.id()
net.resolve | net.resolve("127.0.0.1:80")
http.get | http.get("WEB").status
http.delete | http.delete("WEB").status
http.head | http.head("WEB").status
http.post | http.post("WEB", "a").status
http.put | http.put("WEB", "a").status
http.patch | http.patch("WEB", "a").status
http.post_json | http.post_json("WEB", [1]).status
http.put_json | http.put_json("WEB", [1]).status
http.request | http.request({"url": "WEB", "method": "GET"}).status
http.response_json | http.response_json(http.get("WEB"))
http.download | http.download("WEB", "DIR/page"); fs.read_text("DIR/page")
http.text_response | http.text_response(200, "a")
http.html_response | http.html_response(200, "a")
http.json_response | http.json_response(200, [1])
http.hor_response | http.hor_response(200, [1])
http.bytes_response | http.bytes_response(200, "a", "text/plain").status
http.redirect | http.redirect("/a")
http.response | http.response({"status": 200, "body": "a"})
http.file_response | FILES http.file_response("DIR/in/a.txt")
"#;
/// The parts of the library, one test for each line. All of it in one test took over a minute beside other work.
const PARTS: [&[&str]; 5] = [
    &["math", "random", "value", "format", "text", "list", "map", "color", "hidl", "read_line", "print", "println", "log"],
    &["json", "hor", "toml", "csv", "regex", "crypto", "path", "time"],
    &["fs"],
    &["env", "process", "net", "http"],
    &["compress", "archive"],
];
const FILES: &str = r#"fs.mkdir_all("DIR/in"); fs.write_text("DIR/in/a.txt", "abc"); "#;

fn compiled(source: &str, profile: Profile) -> Program {
    let module = Module {
        path: "a.hor",
        source,
    };
    compile(&[module], profile)
}

/// Answers every request with `[1]`.
fn web() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            std::thread::spawn(move || {
                let Ok(stream) = stream else { return };
                let mut lines = BufReader::new(stream);
                let (mut length, mut first) = (0, String::new());
                let _ = lines.read_line(&mut first);
                let mut line = first.clone();
                while line.trim() != "" {
                    line.clear();
                    let _ = lines.read_line(&mut line);
                    if let Some(given) = line.to_lowercase().strip_prefix("content-length:") {
                        length = given.trim().parse().unwrap();
                    }
                }
                let _ = lines.read_exact(&mut vec![0; length]);
                let body = if first.starts_with("HEAD") { "" } else { "[1]" };
                let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json";
                let _ = write!(lines.get_mut(), "{head}\r\nContent-Length: 3\r\n\r\n{body}");
            });
        }
    });
    at
}

fn machine(program: &Arc<Program>, threads: usize) -> Vm {
    let mut vm = Vm::from_shared(program.clone(), Default::default()).unwrap();
    furnish(&mut vm, threads);
    vm
}
fn furnish(vm: &mut Vm, threads: usize) {
    hidl_std::install(vm, hidl_std::Capabilities::full()).unwrap();
    vm.bindings_mut().install_math().unwrap();
    vm.set_worker_threads(threads);
}

fn run(vm: &mut Vm, name: &str) -> String {
    let id = vm.program().lookup("a.hor", name).unwrap();
    let mut given = vm.call(id, &[]);
    let mut since = std::time::Instant::now();
    while let Err(Trap::Suspended(waiting)) = given {
        std::thread::sleep(std::time::Duration::from_micros(50));
        let Some(resumed) = vm.poll_task_waiter_unhosted(waiting, &mut since).unwrap() else {
            continue;
        };
        given = resumed;
    }
    if let Some(fault) = vm.fault() {
        return format!("fault {:?}", fault.reason);
    }
    let shown = vm.heap().show(&given.unwrap());
    format!("{shown} {:?}", vm.take_output())
}

/// A worker only gets the functions that the program can reach, however it comes to them.
#[test]
fn a_worker_finds_the_library_on_every_way_to_it() {
    for body in [
        "core.text.upper(\"a\")",
        "let t = core.text; t.upper(\"a\")",
        "let c = core; c.text.upper(\"a\")",
        "let up = core.text.upper; up(\"a\")",
        "let t = if [1].length == 1 { core.text } else { core.list }; t.upper(\"a\")",
        "[core.text][0].upper(\"a\")",
        "core.value.typeof(core)",
        "core.value.typeof(core.text)",
        "print(\"a\"); 1",
    ] {
        let source = format!(
            "func here(): dynamic {{ {body} }}\n\
             thread func work(): dynamic {{ {body} }}\n\
             func there(): dynamic => await work();\n"
        );
        let program = Arc::new(compiled(&source, Profile::Dev));
        assert!(program.error().is_none(), "{body}: {:?}", program.error());
        let mut vm = machine(&program, 1);
        let here = run(&mut vm, "here");
        assert!(!here.contains("fault"), "{body}: {here}");
        // The second one gets a worker that was used before.
        for _ in 0..2 {
            assert_eq!(run(&mut vm, "there"), here, "{body}");
        }
    }
}

fn part_of(name: &str) -> &str {
    name.split('.').next().unwrap()
}

#[test]
fn every_function_of_the_library_is_tried_or_refused_in_a_thread() {
    let tried: BTreeSet<&str> = CALLS.lines().filter_map(|line| line.split_once(" | ")).map(|(name, _)| name).collect();
    for name in &tried {
        let tests = PARTS.iter().filter(|parts| parts.contains(&part_of(name))).count();
        assert_eq!(tests, 1, "{name} belongs to one line of PARTS");
    }
    for entry in hidl_std::catalog() {
        let name = entry.name.strip_prefix("core.").unwrap();
        assert_ne!(tried.contains(name), stays(entry.name), "{name}");
        if stays(entry.name) {
            for written in [
                name.to_owned(),
                format!("core.{name}"),
                format!("std.{name}"),
            ] {
                for source in [
                    format!("thread func f() {{ {written}(1); }} func main() {{ f(); }}"),
                    format!(
                        "func g() {{ {written}(1); }} thread func f() {{ g(); }} func main() {{ f(); }}"
                    ),
                    format!(
                        "thread func f() {{ let g = {written}; g(1); }} func main() {{ f(); }}"
                    ),
                    format!("func main() {{ par map([1, 2], n => {written}(n)); }}"),
                ] {
                    let program = compiled(&source, Profile::Dev);
                    let error = format!("{:?}", program.error());
                    assert!(
                        error.contains("C003") && error.contains(name),
                        "{source} {error}"
                    );
                }
            }
        }
    }
}

#[test]
fn values_and_texts_are_the_same_in_a_thread() {
    same_in_a_thread(0);
}
#[test]
fn formats_and_hashes_are_the_same_in_a_thread() {
    same_in_a_thread(1);
}
#[test]
fn files_are_the_same_in_a_thread() {
    same_in_a_thread(2);
}
#[test]
fn programs_and_the_web_are_the_same_in_a_thread() {
    same_in_a_thread(3);
}
#[test]
fn archives_are_the_same_in_a_thread() {
    same_in_a_thread(4);
}

fn same_in_a_thread(test: usize) {
    let dir = std::env::temp_dir().join(format!("hidl-workers-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let place = dir.to_str().unwrap().replace('\\', "/");
    let web = web();
    hidl_std::env::set_script_args(vec!["one".into(), "two".into()]);

    let calls: Vec<(&str, String)> = CALLS
        .lines()
        .filter_map(|line| line.split_once(" | "))
        .filter(|(name, _)| PARTS[test].contains(&part_of(name)))
        .map(|(name, body)| {
            let body = body.replacen("FILES ", FILES, 1);
            (name, body.replace("DIR", &place).replace("WEB", &web))
        })
        .collect();
    assert!(!calls.is_empty());

    let mut source = String::new();
    for (at, (_, body)) in calls.iter().enumerate() {
        source.push_str(&format!(
            "func here_{at}(): dynamic {{ {body} }}\n\
             thread func work_{at}(): dynamic {{ {body} }}\n\
             func there_{at}(): dynamic => await work_{at}();\n"
        ));
    }
    let mut wrong = vec![];
    for profile in [Profile::Dev, Profile::Release] {
        let program = compiled(&source, profile);
        assert!(program.error().is_none(), "{:?}", program.error());
        let program = Arc::new(program);
        let jit = JitModule::compile(program.clone()).unwrap();
        let image = compile_aot_image(&program).unwrap();
        let image = LoadedAotImage::from_bytes(&image.image_bytes).unwrap();
        for threads in [0, 4] {
            let mut machines = [machine(&program, threads), machine(&program, threads), {
                let mut vm =
                    Vm::from_shared(image.program().clone(), Default::default()).unwrap();
                furnish(&mut vm, threads);
                vm
            }];
            assert!(jit.install(&mut machines[1]));
            assert!(image.install(&mut machines[2]));
            for (at, (name, body)) in calls.iter().enumerate() {
                let expected = run(&mut machines[0], &format!("here_{at}"));
                assert!(!expected.starts_with("fault"), "{body} {expected}");
                for (vm, kind) in machines.iter_mut().zip(["interpreter", "JIT", "image"]) {
                    let seen = run(vm, &format!("there_{at}"));
                    if seen != expected {
                        wrong.push(format!(
                            "{name} {kind} {profile:?} {threads}: {body}\n   here {expected}\n  there {seen}"
                        ));
                    }
                }
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    let count = wrong.len();
    wrong.truncate(25);
    assert!(wrong.is_empty(), "{count}\n{}", wrong.join("\n"));
}

#[test]
fn chance_and_prints_of_threads_are_the_same_every_time() {
    let source = r#"
thread func dice(): text { println("thrown"); $"{random.int(0, 1000000)} {random.int(0, 1000000)}" }
func faces(n: int): list { var all = []; for i in 0..n { all.push(i); } all }
func throws(seed: int): dynamic {
    random.seed(seed);
    let first = dice();
    let second = dice();
    let more = par map(faces(700), i => { if i % 300 == 0 { println(i); } random.int(0, 1000000) });
    let others = par map(faces(700), i => random.int(0, 1000000));
    let end = random.int(0, 1000000);
    [await first, await second, more, others, end]
}
func seven(): dynamic => throws(7);
func eight(): dynamic => throws(8);
func apart(): dynamic { let all = seven(); [all[0] != all[1], all[2][0] != all[3][0], all[2][0] != all[2][1]] }
"#;
    let program = Arc::new(compiled(source, Profile::Release));
    assert!(program.error().is_none(), "{:?}", program.error());
    let seen = [0, 1, 4].map(|threads| {
        let mut vm = machine(&program, threads);
        ["seven", "eight", "seven", "apart"].map(|name| run(&mut vm, name))
    });
    assert_eq!(seen[0][0], seen[0][2]);
    assert_eq!(seen[0], seen[1]);
    assert_eq!(seen[0], seen[2]);
    assert_ne!(seen[0][0], seen[0][1]);
    assert!(
        seen[0][3].starts_with("[true, true, true]"),
        "{}",
        seen[0][3]
    );
    assert!(
        seen[0][0].ends_with(r#""0\n300\n600\nthrown\nthrown\n""#),
        "{:?}",
        &seen[0][0][seen[0][0].len() - 60..]
    );
}

/// Counts the calls that compiled code took, and those that it left to the interpreter.
struct Counted(Arc<dyn NativeTier>, Arc<[AtomicUsize; 2]>);
impl NativeTier for Counted {
    fn program(&self) -> &Program {
        self.0.program()
    }
    fn runs(&self, id: FnId) -> bool {
        self.0.runs(id)
    }
    fn call(&self, vm: &mut Vm, id: FnId, args: &[Value], closure: Option<Handle<Closure>>) -> NativeOutcome {
        let outcome = self.0.call(vm, id, args, closure);
        self.1[usize::from(matches!(outcome, NativeOutcome::Declined))].fetch_add(1, Relaxed);
        outcome
    }
}

/// A worker makes its `core` when somebody asks for it. Compiled code once refused to run there until it was made, in every
/// program with a compiled function that uses the library, and nobody heard that the interpreter did all the work.
#[test]
fn work_on_other_threads_is_as_fast_as_a_plain_call() {
    let sum = "{ var sum = 0; for i in 0..n { sum = (sum * 31 + i) % 1000003; } sum }";
    for (more, last) in [
        ("", ""),
        ("func hash(t: text): text => crypto.sha256(t);", ""),
        ("thread func hash(t: text): text => crypto.sha256(t);", ""),
        ("func now(): int => time.instant_ns();", ""),
        ("", "core.text.upper(\"a\");"),
    ] {
        let work = sum.replace("} sum }", &format!("}} {last} sum }}"));
        let source = format!(
            "{more} thread func work(n: int): int {work} func here(n: int): int {work}
             func plain(): int => here(2000000); func task(): int => await work(2000000);
             func each(): int => par map([2000000], n => here(n))[0];"
        );
        let program = Arc::new(compiled(&source, Profile::Release));
        assert!(program.error().is_none(), "{source}: {:?}", program.error());
        let tier = hidl_native::Compiler.compile(program.clone(), &Default::default()).unwrap();
        let counts = Arc::new([const { AtomicUsize::new(0) }; 2]);
        let mut vm = machine(&program, 2);
        assert!(vm.install_native(Arc::new(Counted(tier, counts.clone()))));
        let mut fastest = |name| {
            let once = |_| {
                let started = std::time::Instant::now();
                (run(&mut vm, name), started.elapsed())
            };
            let all: Vec<_> = (0..5).map(once).collect();
            (all[0].0.clone(), all.iter().map(|one| one.1).min().unwrap())
        };
        let (plain, task, each) = (fastest("plain"), fastest("task"), fastest("each"));
        println!("{more}{last} plain {:?}, task {:?}, par map {:?}", plain.1, task.1, each.1);
        assert_eq!([&task.0, &each.0], [&plain.0; 2], "{source}");
        assert_eq!(counts[1].load(Relaxed), 0, "left to the interpreter: {source}");
        // The interpreter takes 25 times as long.
        for (name, took) in [("task", task.1), ("par map", each.1)] {
            assert!(took < plain.1 * 6, "{name} {took:?}, a plain call {:?}: {source}", plain.1);
        }
    }
}

/// Compiles as soon as it may.
struct Late(Mutex<Receiver<()>>, Arc<[AtomicUsize; 2]>);
impl NativeCompiler for Late {
    fn compile(&self, program: Arc<Program>, stop: &Stop) -> Option<Arc<dyn NativeTier>> {
        self.0.lock().unwrap().recv().ok()?;
        let tier = hidl_native::Compiler.compile(program, stop)?;
        Some(Arc::new(Counted(tier, self.1.clone())))
    }
}

/// A program that does nothing but give work away looks for its code as well.
#[test]
fn work_that_starts_later_runs_in_code_that_came_later() {
    let program = Arc::new(compiled("thread func work(n: int): int => n * 2;", Profile::Release));
    let id = program.lookup("a.hor", "work").unwrap();
    let mut vm = machine(&program, 1);
    let (allow, may) = channel();
    let counts = Arc::new([const { AtomicUsize::new(0) }; 2]);
    vm.compile_with(Arc::new(Late(Mutex::new(may), counts.clone())));
    assert!(!vm.await_native(Duration::from_millis(1)));
    let mut work = || {
        let Value::Task(task) = vm.spawn_task_fn(id, &[Value::Int(21)]).unwrap() else { panic!("a task") };
        let task = vm.heap().task(task).unwrap().id;
        vm.wait_and_drain_tasks(&[task], Duration::from_secs(60)).unwrap();
        assert!(format!("{:?}", vm.task_status(task)).contains("Int(42)"));
    };
    work();
    assert_eq!(counts[0].load(Relaxed), 0, "there was no code yet");
    allow.send(()).unwrap();
    let started = std::time::Instant::now();
    while counts[0].load(Relaxed) == 0 {
        assert!(started.elapsed() < Duration::from_secs(60), "nobody took the code");
        work();
    }
}

/// What a task costs that asks for the library, which it gets made anew.
#[test]
#[ignore = "a measurement"]
fn cost_of_the_library_in_a_task() {
    let source = "thread func plain(): int => 1; thread func asks(): dynamic { let m = core.math; m.exp(0.5) }
        thread func calls(): float => math.exp(0.5);
        func many_plain() { for i in 0..2000 { await plain(); } } func many_asks() { for i in 0..2000 { await asks(); } }
        func many_calls() { for i in 0..2000 { await calls(); } }";
    let program = Arc::new(compiled(source, Profile::Release));
    assert!(program.error().is_none(), "{:?}", program.error());
    for native in [false, true] {
        for name in ["many_plain", "many_asks", "many_calls"] {
            let mut vm = machine(&program, 0);
            let jit = JitModule::compile(program.clone()).unwrap();
            assert!(!native || jit.install(&mut vm));
            let started = std::time::Instant::now();
            let id = vm.program().lookup("a.hor", name).unwrap();
            let mut given = vm.call(id, &[]);
            let mut since = started;
            while let Err(Trap::Suspended(waiting)) = given {
                if let Some(resumed) = vm.poll_task_waiter_unhosted(waiting, &mut since).unwrap() {
                    given = resumed;
                }
            }
            println!("{name} {native} {:?} a task", started.elapsed() / 2000);
        }
    }
}
