//! `test "…"` in the debugger, in place of a `main`. It is found, given values and timed as `hidl test` does it.
use super::dap_zero_config::{Client, scratch, start};
use serde_json::json;
use std::{fs, path::{Path, PathBuf}, process::Command, time::{Duration, Instant}};

const BASKET: &str = "namespace Shop;

public class Basket(limit: int) {
    var items: list<text> = [];
public:
    count: int => items.length;
    func add(name: text) {
        if items.length >= limit { return; }
        items.push(name);
    }
}
";
const TESTS: &str = "namespace Shop;

test \"a full basket takes nothing more\" {
    let basket = Basket(2);
    for name in [\"bread\", \"milk\", \"salt\"] {
        basket.add(name);
        await 3600s;
        await 1fr;
    }
    assert basket.count == 3;
}

test \"a basket has room\" (limit: int in 0 to 20, count: int in 0 to 100000) {
    let basket = Basket(limit);
    for i in 0..count % 30 { basket.add($\"thing {i}\"); }
    assert basket.count < 15;
}

test \"it is empty at first\" (limit: int in 3 to 9) {
    let basket = Basket(limit);
    assert basket.count == 0;
}
";

/// A project with two scripts, of which one needs the other.
fn shop(name: &str, project: &str, more: &[(&str, &str)]) -> PathBuf {
    let dir = scratch(name, &[("project.hor", project)]);
    for (file, text) in [("scripts/Basket.hor", BASKET), ("scripts/Tests.hor", TESTS)].iter().chain(more) {
        fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
        fs::write(dir.join(file), text).unwrap();
    }
    dir
}
const SHOP: &str = "project { name: \"Shop\", namespace: Shop, version: 1.0.0 }\n";

fn tests(dir: &Path) -> String {
    dir.join("scripts").join("Tests.hor").display().to_string()
}

fn frame_file(c: &mut Client) -> PathBuf {
    PathBuf::from(c.top()["source"]["path"].as_str().unwrap())
}

#[test]
fn a_test_sees_its_project_and_stops_where_it_fails() {
    let dir = shop("test", SHOP, &[]);
    let began = Instant::now();
    let mut c = start(&dir);
    let basket = dir.join("scripts").join("Basket.hor");
    c.ok("setBreakpoints", json!({"source":{"path":basket},"breakpoints":[{"line":9}]}));
    c.ok("launch", json!({"program":tests(&dir),"test":"a full basket takes nothing more"}));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    assert_eq!((c.line(), frame_file(&mut c).canonicalize().unwrap()), (9, basket.canonicalize().unwrap()));
    assert_eq!(c.eval("name"), "\"bread\"");
    c.ok("setBreakpoints", json!({"source":{"path":basket},"breakpoints":[]}));
    c.ok("continue", json!({"threadId":1}));

    // Three hours went by in no time.
    let stop = c.stop("exception");
    assert!(began.elapsed() < Duration::from_secs(50));
    assert_eq!(stop["line"], 10);
    let info = c.ok("exceptionInfo", json!({"threadId":1}));
    let why = info["details"]["message"].as_str().unwrap();
    assert!(why.contains("`basket.count == 3` is false"), "{why}");
    c.ok("stepBack", json!({"threadId":1}));
    c.stop("step");
    assert_eq!(c.eval("basket.count"), "2");

    // A change while it stands there starts the same test again.
    let gone = c.fail("hidl/patch", json!({"source":TESTS.replace("a full basket", "a basket")}));
    assert!(gone.contains("Test \"a full basket takes nothing more\" not found in 'scripts/Tests.hor'. Available:"), "{gone}");
    c.ok("hidl/patch", json!({"source":TESTS.replace("count == 3", "count == 2")}));
    c.event("continued");
    c.finish(0);
    fs::remove_dir_all(&dir).unwrap();
}

/// The scripts of a project have the name of its package in front, and its folder may be called otherwise.
#[test]
fn a_breakpoint_holds_whatever_the_folder_of_the_project_is_called() {
    let main = "namespace Shop;\nfunc main() {\n    let basket = Basket(2);\n    basket.add(\"bread\");\n}\n";
    let dir = shop("folder", &SHOP.replace("version", "entry: Shop.main, version"), &[("scripts/Main.hor", main)]);
    let basket = dir.join("scripts").join("Basket.hor");
    let mut c = start(&dir);
    c.ok("setBreakpoints", json!({"source":{"path":basket},"breakpoints":[{"line":9}]}));
    c.ok("launch", json!({"program":dir}));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    assert_eq!((c.line(), c.eval("name")), (9, "\"bread\"".into()));
    c.ok("continue", json!({"threadId":1}));
    c.finish(0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_test_with_parameters_gets_the_values_that_fail() {
    let dir = shop("values", SHOP, &[]);
    let told = Command::new(env!("CARGO_BIN_EXE_hidl"))
        .args(["test", "--seed", "7", "--only", "a basket has room", "scripts/Tests.hor"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&told.stderr).into_owned();
    assert!(told.contains("given: limit: 15, count: 15"), "{told}");

    let mut c = start(&dir);
    c.ok("launch", json!({"program":tests(&dir),"test":"a basket has room","seed":7}));
    c.ok("configurationDone", json!({}));
    assert_eq!(c.stop("exception")["line"], 16);
    assert_eq!((c.eval("limit"), c.eval("count")), ("15".into(), "15".into()));
    c.ok("stepBack", json!({"threadId":1}));
    c.stop("step");
    assert_eq!((c.eval("limit"), c.eval("count")), ("15".into(), "15".into()));

    // The values stay, although nothing fails with them any more.
    c.ok("setBreakpoints", json!({"source":{"path":tests(&dir)},"breakpoints":[{"line":16}]}));
    c.ok("hidl/patch", json!({"source":TESTS.replace("count < 15", "count < 25")}));
    c.stop("breakpoint");
    assert_eq!((c.eval("limit"), c.eval("count")), ("15".into(), "15".into()));
    c.ok("continue", json!({"threadId":1}));
    c.finish(0);

    // Where nothing fails it is the first case. The folder does as well as the file, and so does the command line.
    let mut c = Client::spawn(&["debug", ".", "--test", "it is empty at first", "--seed", "7"], &dir);
    c.ok("initialize", json!({"adapterID":"hidl"}));
    c.event("initialized");
    c.ok("setBreakpoints", json!({"source":{"path":tests(&dir)},"breakpoints":[{"line":21}]}));
    c.ok("launch", json!({}));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    assert_eq!(c.eval("limit"), "3");
    c.ok("continue", json!({"threadId":1}));
    c.finish(0);
    fs::remove_dir_all(&dir).unwrap();
}

/// The editor names a script by the way it came to it, and the debugger by where it is.
#[test]
fn a_breakpoint_finds_its_script_through_a_link_to_the_folder() {
    let dir = shop("linked", SHOP, &[]);
    let link = dir.with_file_name(format!("a link {}", std::process::id()));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    // Windows asks for no rights for this kind.
    #[cfg(windows)]
    assert!(Command::new("cmd").args(["/c", "mklink", "/J"]).args([&link, &dir]).output().unwrap().status.success());

    let mut c = Client::spawn(&["debug", ".", "--test", "it is empty at first", "--seed", "7"], &dir);
    c.ok("initialize", json!({"adapterID":"hidl"}));
    c.event("initialized");
    c.ok("setBreakpoints", json!({"source":{"path":tests(&link)},"breakpoints":[{"line":21}]}));
    c.ok("launch", json!({}));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    c.ok("continue", json!({"threadId":1}));
    c.finish(0);
    #[cfg(unix)]
    fs::remove_file(&link).unwrap();
    #[cfg(windows)]
    fs::remove_dir(&link).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_test_that_is_not_there_names_those_that_are() {
    let dir = shop("none", SHOP, &[("scripts/More.hor", "namespace Shop;\ntest \"it is empty at first\" { assert true; }\n")]);
    let mut c = start(&dir);
    let why = c.fail("launch", json!({"program":tests(&dir),"test":"a full basket"}));
    assert_eq!(
        why,
        "Test \"a full basket\" not found in 'scripts/Tests.hor'. Available: \"a full basket takes nothing more\", \"a basket has room\", \"it is empty at first\""
    );
    let why = c.fail("launch", json!({"program":dir,"test":"it is empty at first"}));
    assert_eq!(why, "Test \"it is empty at first\" exists in scripts/More.hor and in scripts/Tests.hor. Specify the script");
    let why = c.fail("launch", json!({"program":dir.join("scripts").join("Basket.hor"),"test":"any"}));
    assert_eq!(why, "No tests in 'scripts/Basket.hor'");
    // And the session still takes one that is there.
    c.ok("launch", json!({"program":dir.join("scripts").join("More.hor"),"test":"it is empty at first"}));
    c.ok("configurationDone", json!({}));
    c.finish(0);
    fs::remove_dir_all(&dir).unwrap();
}

/// What a test begins ends with it, where a program would go on for its clients.
#[test]
fn a_test_with_a_server_is_over_when_it_is_through() {
    let answers = "namespace Shop;
test \"it answers\" {
    let server = http.serve(\"127.0.0.1:0\", new { \"WS /\": socket => socket.send(\"hello\") });
    let socket = await ws.connect(core.text.replace(server.url, \"http\", \"ws\"));
    let message = await socket.receive();
    assert message?.text == \"hello\";
}
";
    let dir = shop("server", SHOP, &[("scripts/Answers.hor", answers)]);
    let file = dir.join("scripts").join("Answers.hor");
    let mut c = start(&dir);
    c.ok("setBreakpoints", json!({"source":{"path":file},"breakpoints":[{"line":6}]}));
    c.ok("launch", json!({"program":file,"test":"it answers"}));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    assert_eq!(c.eval("message?.text"), "\"hello\"");
    c.ok("continue", json!({"threadId":1}));
    c.finish(0);
    fs::remove_dir_all(&dir).unwrap();
}

/// A game has no `main`, and what its scripts take from the running game isn't there.
#[test]
fn a_test_of_a_game_runs_without_the_game() {
    let project = "project { name: \"Shop\", namespace: Shop, version: 1.0.0, entry_scene: \"scenes/Main.scene.hor\" }\n";
    let game = "namespace Shop;
let first = scenes.Main;
@scene(scenes.Main) test \"in the game\" { await 1fr; }
test \"without it\" { let two = 1 + 1; assert two == 3; }
test \"with what isn't there\" { assert first != null; }
";
    let scene = "scene \"Main\" { }\n";
    let dir = shop("game", project, &[("scripts/Game.hor", game), ("scenes/Main.scene.hor", scene)]);
    let file = dir.join("scripts").join("Game.hor");
    let mut c = start(&dir);
    let why = c.fail("launch", json!({"program":file,"test":"in the game"}));
    assert_eq!(why, "Test \"in the game\" runs in scenes.Main and can only be debugged in the player");
    c.ok("launch", json!({"program":file,"test":"without it"}));
    c.ok("configurationDone", json!({}));
    assert_eq!(c.stop("exception")["line"], 4);
    assert_eq!(c.eval("two"), "2");
    c.ok("stepBack", json!({"threadId":1}));
    c.stop("step");
    drop(c);
    let mut c = start(&dir);
    c.ok("launch", json!({"program":file,"test":"with what isn't there"}));
    c.ok("configurationDone", json!({}));
    assert_eq!(c.stop("exception")["line"], 2);
    drop(c);
    fs::remove_dir_all(&dir).unwrap();
}

/// Every answer that names a file says where it is, so that somebody can open it.
#[test]
fn every_answer_says_where_a_file_is() {
    let dir = shop("places", SHOP, &[]);
    let mut c = start(&dir);
    c.ok("launch", json!({"program":tests(&dir),"test":"a full basket takes nothing more"}));
    c.ok("configurationDone", json!({}));
    c.stop("exception");
    let is_there = |path: &str| assert!(Path::new(path).is_absolute() && Path::new(path).is_file(), "{path}");
    let write = c.ok("hidl/lastWrite", json!({"name":"basket"}));
    is_there(write["path"].as_str().unwrap());
    is_there(write["chain"][0]["path"].as_str().unwrap());
    let costs = c.ok("hidl/functionCosts", json!({}));
    let costs = costs["functions"].as_array().unwrap();
    costs.iter().for_each(|row| is_there(row["path"].as_str().unwrap()));
    let add = costs.iter().find(|row| row["name"] == "add").unwrap();
    // All of them, and what runs for that a second time doesn't wait for the hours of the test either.
    assert_eq!((&add["calls"], &add["line"]), (&json!(3), &json!(7)), "{add}");
    for (format, field) in [(json!(null), "files"), (json!("lineHits"), "lineHits")] {
        let heat = c.ok("hidl/heatmap", json!({"format":format}));
        let files = heat[field].as_object().unwrap();
        assert!(files.len() == 2, "{heat}");
        files.keys().for_each(|path| is_there(path));
        // What it said is what it understands.
        let one = files.keys().find(|path| path.ends_with("Basket.hor")).unwrap();
        assert_eq!(c.ok("hidl/heatmap", json!({"format":format,"path":one}))[field].as_object().unwrap().len(), 1);
    }
}

/// The parts of a namespace are no folders, however many of them there are.
#[test]
fn a_long_namespace_does_not_get_into_the_path_of_a_file() {
    let project = "project { name: \"Ball\", namespace: Studio.Games.Ball, version: 1.0.0, entry: Studio.Games.Ball.play.Main.main }\n";
    let main = "namespace Studio.Games.Ball.play.Main;\nfunc up(height: int): int {\n    return height + 1;\n}\n\
                func main() {\n    let first = up(1);\n    let second = up(first);\n    println(second);\n}\n";
    let dir = scratch("long", &[("project.hor", project)]);
    let file = dir.join("scripts").join("play").join("Main.hor");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, main).unwrap();
    let is_it = |path: &str| assert_eq!(Path::new(path).canonicalize().ok(), file.canonicalize().ok(), "{path}");

    let mut c = start(&dir);
    c.ok("setBreakpoints", json!({"source":{"path":file},"breakpoints":[{"line":8}]}));
    c.ok("launch", json!({"program":dir}));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    assert_eq!(c.line(), 8);
    is_it(c.top()["source"]["path"].as_str().unwrap());
    is_it(c.ok("hidl/lastWrite", json!({"name":"second"}))["path"].as_str().unwrap());
    let costs = c.ok("hidl/functionCosts", json!({}));
    costs["functions"].as_array().unwrap().iter().for_each(|row| is_it(row["path"].as_str().unwrap()));
    c.ok("hidl/heatmap", json!({}))["files"].as_object().unwrap().keys().for_each(|path| is_it(path));
    c.ok("continue", json!({"threadId":1}));
    c.finish(0);
    fs::remove_dir_all(&dir).unwrap();
}

/// The debugger speaks its protocol where a program would read, so whoever starts it says what is typed.
#[test]
fn a_program_reads_what_the_launch_says() {
    let asks = "namespace Shop;
func main() {
    var sum = 0;
    while true {
        let line = read_line();
        if line == null { break; }
        sum += core.text.int(line);
    }
    let after = read_line();
    println($\"{sum} {after}\");
}
";
    let dir = shop("reads", &SHOP.replace("namespace: Shop,", "namespace: Shop, entry: Shop.main,"), &[("scripts/Main.hor", asks)]);
    let mut c = start(&dir);
    let main = dir.join("scripts").join("Main.hor");
    c.ok("setBreakpoints", json!({"source":{"path":main},"breakpoints":[{"line":7}]}));
    c.ok("launch", json!({"program":dir,"input":"30\r\n4\n5"}));
    c.ok("configurationDone", json!({}));
    for (line, sum) in [("30", "0"), ("4", "30"), ("5", "34")] {
        c.stop("breakpoint");
        assert_eq!((c.eval("line"), c.eval("sum")), (format!("\"{line}\""), sum.to_owned()));
        c.ok("continue", json!({"threadId":1}));
    }
    assert_eq!(c.event("output")["output"], "39 null\n");

    // Going back reads the same lines again.
    let mut c = start(&dir);
    c.ok("setBreakpoints", json!({"source":{"path":main},"breakpoints":[{"line":7}]}));
    c.ok("launch", json!({"program":dir,"input":"1\n2\n"}));
    c.ok("configurationDone", json!({}));
    c.stop("breakpoint");
    c.ok("continue", json!({"threadId":1}));
    c.stop("breakpoint");
    c.ok("reverseContinue", json!({"threadId":1}));
    c.stop("breakpoint");
    assert_eq!(c.eval("line"), "\"1\"");
    c.ok("continue", json!({"threadId":1}));
    c.stop("breakpoint");
    assert_eq!((c.eval("line"), c.eval("sum")), ("\"2\"".to_owned(), "1".to_owned()));
}

/// A script that isn't on the disk sees the project it would belong to.
#[test]
fn a_script_that_is_not_saved_yet_belongs_to_its_project() {
    let dir = shop("unsaved", SHOP, &[]);
    let mut c = start(&dir);
    let new = dir.join("scripts").join("Tried.hor");
    let source = "namespace Shop;\ntest \"tried\" { let basket = Basket(2); basket.add(\"milk\"); }\n";
    c.ok("launch", json!({"program":new,"source":source,"test":"tried","stopOnEntry":true}));
    c.ok("configurationDone", json!({}));
    c.stop("entry");
    assert_eq!(c.eval("Basket(3).count"), "0");
    assert!(!new.exists());

    // It says which rule a line breaks, and not that a test without `assert` is none.
    let mut child = Command::new(env!("CARGO_BIN_EXE_hidl"));
    let source = "namespace Shop;\ntest \"tried\" { let share: int in 0 to 100 = 140; }\n";
    let request = json!({"seq":1,"type":"request","command":"launch","arguments":{"program":new,"source":source,"test":"tried"}}).to_string();
    child.arg("dap").current_dir(&dir).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = child.spawn().unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), format!("Content-Length: {}\r\n\r\n{request}", request.len()).as_bytes()).unwrap();
    let said = child.wait_with_output().unwrap();
    let answer = String::from_utf8_lossy(&said.stdout);
    assert!(answer.contains("'share' must be from 0 to 100, found 140"), "{answer}");
    let beside = String::from_utf8_lossy(&said.stderr);
    assert!(!beside.contains("W0"), "{beside}");
}

/// The library of Hex is among the files of an extension, and calls functions that only Hex has.
#[test]
fn a_question_in_an_extension_knows_what_its_script_knows() {
    let project = "project { name: \"Counter\", namespace: Counter, version: 1.0.0, extension: { about: \"Counts.\" } }\n";
    let script = "namespace Counter;
struct Words { count: int }
func words(line: text): Words { return Words { count: core.text.split(line, \" \").length }; }
@command(\"Count\")
func count() { hex.say($\"{words(\"a b\").count}\"); }
test \"it counts\" { assert words(\"a b c\").count == 3; }
";
    let dir = scratch("extension", &[("project.hor", project), ("Main.hor", script)]);
    let mut c = start(&dir);
    c.ok("launch", json!({"program":dir.join("Main.hor"),"test":"it counts","stopOnEntry":true}));
    c.ok("configurationDone", json!({}));
    c.stop("entry");
    assert_eq!(c.eval("words(\"a b\").count + 1"), "3");
}
