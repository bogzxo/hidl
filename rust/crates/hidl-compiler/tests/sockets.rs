//! `ws.connect` and `WebSocket`, which are written in HIDL, as a script sees them before it runs.
use hidl_compiler::{
    Module, Profile, TypingMode, compile_report,
    packages::{Package, resolve_packages, sockets},
    resolve, resolve_with_effects,
};

/// What is wrong in a script, with the place.
fn errors(source: &str) -> Vec<String> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let errors = output.diagnostics.into_iter().filter(|d| d.severity.is_error());
    errors.map(|d| format!("{}: {} {}", d.site.span.text(source).unwrap_or_default(), d.code, d.message)).collect()
}

fn body(source: &str) -> Vec<String> {
    errors(&format!("func main() {{ {source} }}"))
}

#[test]
fn a_client_and_a_server_are_right() {
    let source = r#"
struct Line { who: text, words: text }
var everybody: list<WebSocket> = [];
func main() {
    http.serve("127.0.0.1:0", new { "WS /chat": socket => chat(socket) });
    let socket = await ws.connect("ws://127.0.0.1:1/chat", new { "x-key": "1" });
    let is_sent: bool = socket.send(Line { who: "Ann", words: "hi" });
    let message = await socket.receive() within 5s;
    if message != null && !message.is_binary { println(message.text); }
    println(match socket.state { open => "open", closed => "closed", lost => "lost", failed => socket.reason });
    socket.close(4000, "enough");
}
func chat(socket: WebSocket) {
    everybody.push(socket);
    while true {
        let message = await socket.receive();
        if message == null { break; }
        let line: Line? = try message.json() else null;
        if line == null { continue; }
        for other in everybody { other.send(line); }
    }
    everybody = everybody.filter(other => other != socket);
}
"#;
    assert_eq!(errors(source), Vec::<String>::new());
}

#[test]
fn a_mistake_with_them_is_told() {
    for (source, says) in [
        ("let socket = await ws.connect(\"ws://a\"); socket.recv();", "WebSocket has no member 'recv'"),
        ("let socket = ws.connect(\"ws://a\"); socket.send(\"b\");", "send"),
        ("let socket = await ws.connect(\"ws://a\"); let message = await socket.receive(); println(message.text);", "'message' may be null here"),
        ("let socket = await ws.connect(\"ws://a\"); if socket.state == opened { }", "opened"),
        ("let socket = await ws.connect(3);", "Expected text, found int"),
        ("let socket = await ws.conect(\"ws://a\");", "conect"),
        ("core.ws.send(1, \"a\");", "Write `ws.connect(url)`, without `core.`"),
        ("let socket: WebSocket = 3;", "Expected WebSocket, found int"),
    ] {
        let found = body(source);
        assert!(matches!(&found[..], [one] if one.contains(says)), "{source}\n{found:#?}");
    }
}

#[test]
fn a_name_of_the_script_comes_first() {
    for source in [
        "let ws = [1]; ws.push(2);",
        "let ws = { connect: 1 }; println(ws.connect);",
    ] {
        assert_eq!(body(source), Vec::<String>::new(), "{source}");
    }
    let own = "class WebSocket { public: var n: int = 1; }\nfunc f(socket: WebSocket): int => socket.n;";
    assert_eq!(errors(own), Vec::<String>::new());
}

/// The library file stands behind those of the program, and only a program that names web sockets has it.
#[test]
fn the_file_is_there_where_it_is_named() {
    let of = |source: &str| resolve(&[Module { path: "zz.hor", source }]).files.len();
    assert_eq!(of("func main() { println(1); }"), 1);
    assert_eq!(of("func main() { await ws.connect(\"ws://a\"); }"), 2);
    let both = resolve(&[Module { path: "zz.hor", source: "func f(socket: WebSocket) { }" }]);
    assert!(sockets::is_ours(&both.files[1]) && both.errors.is_empty(), "{:?}", both.errors);
}

const GAME: &str = "namespace Meadow.Main;\nbehaviour Friend() { on ready { let socket = await ws.connect(\"ws://a\"); socket.send(1); } }\n";
const HELPER: &str = "namespace Meadow.Talk;\nfunc talk() { await ws.connect(\"ws://b\"); }\n";

fn wrong_in(scripts: &[&str], uses: &str) -> Vec<(String, usize)> {
    let manifest = format!("project {{\n    name: \"meadow\",\n    namespace: Meadow,\n    version: 1.0.0,\n{uses}}}\n");
    let paths = ["a.hor", "b.hor"];
    let modules: Vec<_> = scripts.iter().zip(paths).map(|(source, path)| Module { path, source }).collect();
    let packages = [Package { manifest: Module { path: "project.hor", source: &manifest }, modules: &modules }];
    let resolution = resolve_packages(&packages).unwrap();
    resolution.errors.iter().map(|error| (error.message.clone(), error.site.span.start)).collect()
}

#[test]
fn a_game_has_to_say_that_it_uses_the_network() {
    let says = "This game may not use the network. Write `uses: [net]` in project.hor to allow it";
    let at = |source: &str| (says.to_owned(), source.find("connect").unwrap());
    assert_eq!(wrong_in(&[GAME], ""), [at(GAME)]);
    assert_eq!(wrong_in(&[GAME, HELPER], "    uses: [fs],\n"), [at(GAME), at(HELPER)]);
    assert_eq!(wrong_in(&[GAME, HELPER], "    uses: [net],\n"), []);
    // A syntax error elsewhere is told and nothing else, since nobody has looked at the packages by then.
    let broken = wrong_in(&[GAME, "namespace Meadow.Talk;\nfunc talk() { let n = ; }\n"], "");
    assert!(matches!(&broken[..], [(one, _)] if one == "Expected an expression"), "{broken:?}");
    // A program may do everything unless it says less.
    assert_eq!(wrong_in(&[HELPER], ""), []);
}

/// An engine reads the scripts without the project, and says itself whether the game may.
#[test]
fn an_engine_says_whether_a_game_may() {
    let source = "behaviour Friend() { on ready { await ws.connect(\"ws://a\"); } }";
    let errors = |names: &[&'static str]| resolve_with_effects(&[Module { path: "a.hor", source }], names).errors.len();
    assert_eq!([errors(&["shake"]), errors(&["shake", sockets::NETWORK])], [1, 0]);
}
