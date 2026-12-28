//! `ws.connect` and `WebSocket` in the editor. They are written in HIDL, in a file that nobody has in a folder.
use hidl_services::{Analysis, analysis::Position};

const GAME: &str = "project {\n    name: \"meadow\",\n    namespace: Meadow,\n    version: 1.0.0,\n    typing: strict,\n    uses: [net],\n}\n";

/// A game with one script, and the place of `|` in it.
fn open(script: &str) -> (Analysis, Position) {
    let caret = script.find('|').expect("a caret");
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&[""]).unwrap();
    analysis.set_file("project.hor", GAME).unwrap();
    analysis.set_file("main.hor", script.replacen('|', "", 1)).unwrap();
    let place = analysis.position("main.hor", caret).unwrap();
    (analysis, place)
}

#[track_caller]
fn offers(script: &str, wanted: &[&str], not: &[&str]) {
    let (analysis, place) = open(script);
    let items = analysis.completions("main.hor", place).unwrap();
    let labels: Vec<_> = items.iter().map(|item| item.candidate.label.as_str()).collect();
    for name in wanted {
        assert!(labels.contains(name), "{script}\n{name} {labels:?}");
    }
    for name in not {
        assert!(!labels.contains(name), "{script}\n{name} {labels:?}");
    }
}

#[test]
fn what_a_connection_can_do_is_offered() {
    offers("namespace Meadow;\nfunc main() { let socket = await ws.con| }\n", &["connect"], &["greet", "_greets"]);
    offers("namespace Meadow;\nfunc main() { let socket = await ws.| }\n", &["connect"], &["greet", "_greets"]);
    offers("namespace Meadow;\nfunc main() { w| }\n", &["ws"], &[]);
    let parts = ["send", "receive", "close", "state", "reason", "code", "url", "request"];
    // What stands behind them is nobody's affair.
    offers("namespace Meadow;\nfunc f(socket: WebSocket) { socket.| }\n", &parts, &["id", "address", "asked"]);
    offers("namespace Meadow;\nfunc f() { let socket = await ws.connect(\"ws://a\"); socket.| }\n", &parts, &["id"]);
    offers("namespace Meadow;\nfunc f(socket: WebSocket) { let one = await socket.receive(); one?.| }\n", &["text", "bytes", "is_binary", "json"], &[]);
    offers("namespace Meadow;\nfunc f(socket: WebSocket) { println(match socket.state { | }); }\n", &["open", "closed", "lost", "failed"], &[]);
    offers("namespace Meadow;\nfunc f(socket: WebSock|) { }\n", &["WebSocket", "WebSocketState", "WebSocketMessage"], &[]);
}

#[test]
fn what_it_does_is_told_and_there_is_no_file_to_go_to() {
    for (script, says) in [
        ("func f() { await ws.con|nect(\"ws://a\"); }", "Opens a connection to an address"),
        ("func f(socket: Web|Socket) { }", "Connection over which both sides can send at any time."),
        ("func f(socket: WebSocket) { socket.se|nd(1); }", "Sends text as text"),
        ("func f(socket: WebSocket) { println(socket.rea|son); }", "Reason why the connection was closed"),
    ] {
        let (analysis, place) = open(&format!("namespace Meadow;\n{script}\n"));
        assert_eq!(analysis.diagnostics("main.hor").unwrap(), [], "{script}");
        let hover = analysis.hover("main.hor", place).unwrap().unwrap_or_else(|| panic!("no text for {script}"));
        assert!(hover.documentation.as_deref().is_some_and(|text| text.starts_with(says)), "{script}\n{hover:?}");
        assert_eq!(analysis.goto("main.hor", place).unwrap(), None, "{script}");
        assert_eq!(analysis.rename("main.hor", place, "tell").unwrap(), None, "{script}");
        assert_eq!(analysis.file_paths(), ["main.hor", "project.hor"]);
    }
}

#[test]
fn a_mistake_with_a_connection_is_found_while_somebody_types() {
    let script = "namespace Meadow;\nfunc f() { let socket = await ws.connect(\"ws://a\"); let one = await socket.receive(); println(one.text); }\n|";
    let (mut analysis, _) = open(script);
    let codes = |analysis: &mut Analysis| {
        analysis.check_types();
        let names = analysis.diagnostics("main.hor").unwrap().into_iter().map(|found| found.code.to_string());
        names.chain(analysis.type_mistakes("main.hor").into_iter().map(|found| found.code.to_string())).collect::<Vec<_>>()
    };
    assert_eq!(codes(&mut analysis), ["T016"]);
    analysis.set_file("main.hor", script.replace("one.text", "one?.text").replace('|', "")).unwrap();
    assert_eq!(codes(&mut analysis), Vec::<String>::new());
    // The file comes with the first script that names it, also behind one that didn't.
    analysis.set_file("main.hor", "namespace Meadow;\nfunc f() { }\n").unwrap();
    assert_eq!(codes(&mut analysis), Vec::<String>::new());
    analysis.set_file("main.hor", "namespace Meadow;\nfunc f(socket: WebSocket) { socket.recv(); }\n").unwrap();
    assert_eq!(codes(&mut analysis).len(), 1);
}

/// Two projects are still two, though both use the same file of the library.
#[test]
fn a_connection_joins_no_projects() {
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&["one", "two"]).unwrap();
    for dir in ["one", "two"] {
        analysis.set_file(&format!("{dir}/project.hor"), GAME).unwrap();
        let wrong = if dir == "one" { "socket.recv();" } else { "" };
        analysis.set_file(&format!("{dir}/a.hor"), format!("namespace Meadow;\nfunc f(socket: WebSocket) {{ {wrong} }}\n")).unwrap();
    }
    analysis.check_types();
    let found = |path: &str| analysis.diagnostics(path).unwrap().len() + analysis.type_mistakes(path).len();
    assert_eq!([found("one/a.hor"), found("two/a.hor")], [1, 0]);
}

#[test]
fn a_project_with_the_name_keeps_its_own() {
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&[""]).unwrap();
    analysis.set_file("project.hor", GAME.replace("Meadow", "ws")).unwrap();
    analysis.set_file("a.hor", "namespace ws;\npublic func mine(): int => 1;\n").unwrap();
    analysis.set_file("b.hor", "namespace ws.Other;\nfunc f(): int => ws.mine();\n").unwrap();
    analysis.check_types();
    assert_eq!(analysis.diagnostics("b.hor").unwrap(), []);
    assert_eq!(analysis.type_mistakes("b.hor").len(), 0);
}
