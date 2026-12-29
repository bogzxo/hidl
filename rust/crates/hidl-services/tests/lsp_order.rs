//! What the server answers first.
use hidl_services::{
    lsp::{json::Json, read_message, write_message},
    serve_lsp_io,
};
use std::{
    io::{BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

fn message(text: &str) -> Json {
    Json::parse(text).unwrap()
}

/// A server on a thread, as an editor has one: the input stays open.
fn server() -> TcpStream {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let editor = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    // An answer that never comes ends the test, and doesn't hold up the others.
    editor.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let (stream, _) = listener.accept().unwrap();
    thread::spawn(move || serve_lsp_io(stream.try_clone().unwrap(), &stream));
    editor
}

#[test]
fn a_question_after_a_key_is_answered_before_the_file_is_checked() {
    let mut editor = server();
    let mut answers = BufReader::new(editor.try_clone().unwrap());
    let mut together = Vec::new();
    for text in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a/m.hor","languageId":"hidl","version":1,"text":"class A {\n    var x: int = 1;\n    func f(): int { this }\n}\n"}}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///a/m.hor","version":2},"contentChanges":[{"range":{"start":{"line":2,"character":24},"end":{"line":2,"character":24}},"text":"."}]}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":"file:///a/m.hor"},"position":{"line":2,"character":25}}}"#,
    ] {
        write_message(&mut together, &message(text)).unwrap();
    }
    editor.write_all(&together).unwrap();
    let mut order = Vec::new();
    while order.len() < 3 {
        let answer = read_message(&mut answers)
            .unwrap()
            .expect("the server stays");
        order.push(match answer.get("id").and_then(Json::as_i64) {
            Some(id) => format!("answer {id}"),
            None => "checked".into(),
        });
    }
    // The file is checked once nothing else comes in, and once for both.
    assert_eq!(order, ["answer 1", "answer 2", "checked"]);
}

/// A comma that is still to come isn't missing yet, and a hint about it would come and go.
#[test]
fn a_missing_comma_is_no_hint_on_the_line_that_is_written() {
    let mut editor = server();
    let mut answers = BufReader::new(editor.try_clone().unwrap());
    let change = |line: usize, character: usize, text: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"file:///a/m.scene.hor","version":2}},"contentChanges":[{{"range":{{"start":{{"line":{line},"character":{character}}},"end":{{"line":{line},"character":{character}}}}},"text":"{text}"}}]}}}}"#
        )
    };
    let mut hint = |text: &str, checked: bool| {
        write_message(&mut editor, &message(text)).unwrap();
        if !checked {
            return None;
        }
        loop {
            let answer = read_message(&mut answers)
                .unwrap()
                .expect("the server stays");
            let Some(all) = answer.get("params").and_then(|p| p.get("diagnostics")) else {
                continue;
            };
            let all = all.as_array().unwrap();
            let hint = all
                .iter()
                .find(|d| d.get("code").and_then(Json::as_str) == Some("P002"))?;
            let start = hint.get("range").unwrap().get("start").unwrap();
            return start.get("line").and_then(Json::as_i64);
        }
    };
    hint(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        false,
    );
    hint(
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
        false,
    );
    let open = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a/m.scene.hor","languageId":"hidl","version":1,"text":"scene 2d\nentity A {\n  \n  tags: [a],\n  layer: b,\n}\n"}}}"#;
    assert_eq!(hint(open, true), None);
    assert_eq!(hint(&change(2, 2, "size: (1, 2)"), true), None);
    // It is missing when the next line begins without it.
    assert_eq!(hint(&change(2, 14, "\\n  "), true), Some(2));
    assert_eq!(hint(&change(2, 14, ","), true), None);
    // In a file with others the hint stays, at one that isn't being written.
    assert_eq!(
        hint(&change(4, 9, "\\n  Body c { d: 1\\n e: 2\\n f: 3 }"), true),
        Some(5)
    );
}

#[test]
fn a_space_or_a_bracket_asks_for_a_value_an_event_or_a_name_and_nothing_else() {
    let mut editor = server();
    let mut answers = BufReader::new(editor.try_clone().unwrap());
    let ask = |id: usize, file: &str, line: usize, character: usize, typed: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/completion","params":{{"textDocument":{{"uri":"file:///a/{file}"}},"position":{{"line":{line},"character":{character}}},"context":{{"triggerKind":2,"triggerCharacter":"{typed}"}}}}}}"#
        )
    };
    let open = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a/m.scene.hor","languageId":"hidl","version":1,"text":"scene 2d\nentity A {\n  enabled: \n  \n}\n"}}}"#;
    let script = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a/m.hor","languageId":"hidl","version":1,"text":"behaviour A {\n    on \n    func f(): float { clamp( }\n    func g() { feel( }\n}\nenum Mood { calm, angry }\nfunc feel(mood: Mood) { }\n"}}}"#;
    let mut together = Vec::new();
    for text in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_owned(),
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#.to_owned(),
        open.to_owned(),
        script.to_owned(),
        ask(2, "m.scene.hor", 2, 11, " "),
        ask(3, "m.scene.hor", 3, 2, " "),
        ask(4, "m.hor", 1, 7, " "),
        ask(5, "m.hor", 2, 28, "("),
        ask(6, "m.hor", 3, 20, "("),
    ] {
        write_message(&mut together, &message(&text)).unwrap();
    }
    editor.write_all(&together).unwrap();
    let mut found = Vec::new();
    while found.len() < 5 {
        let answer = read_message(&mut answers)
            .unwrap()
            .expect("the server stays");
        if matches!(answer.get("id").and_then(Json::as_i64), Some(2..=6)) {
            let items = answer.get("result").and_then(|result| result.get("items"));
            found.push(
                items
                    .and_then(Json::as_array)
                    .map_or(0, |items| items.len()),
            );
        }
    }
    assert_eq!(found, [2, 0, 8, 0, 2]);
}

/// A mistake about a type shows while the script is written, without anything being saved or run.
#[test]
fn a_wrong_type_shows_after_a_pause_and_goes_when_it_is_right() {
    let folder = std::env::temp_dir().join(format!("hidl types {}", std::process::id()));
    std::fs::create_dir_all(folder.join("scripts")).unwrap();
    let project = "project { name: \"Types\", namespace: Types, version: 1.0.0, typing: checked }";
    std::fs::write(folder.join("project.hor"), project).unwrap();
    let hero = "class Hero {\npublic:\n    var hp: int = 3;\n}\n";
    std::fs::write(folder.join("scripts/Hero.hor"), hero).unwrap();
    let uri = |path: &str| hidl_services::lsp::uri::path_to_file_uri(&folder.join(path));

    let mut editor = server();
    let mut answers = BufReader::new(editor.try_clone().unwrap());
    let mut send = |text: String| write_message(&mut editor, &message(&text)).unwrap();
    // The errors of the next answer about a file that has `count` of them.
    let mut last = String::new();
    let mut errors = |path: &str, count: usize| loop {
        let answer = read_message(&mut answers);
        let answer = answer.unwrap_or_else(|error| panic!("{error}, and {count} errors in {path} were asked for. The last answer was {last}"));
        let answer = answer.expect("the server stays");
        let Some(params) = answer.get("params") else {
            continue;
        };
        let all = params.get("diagnostics").and_then(Json::as_array).unwrap();
        // Warnings, such as the one about a name that nothing reads, don't count.
        let all: Vec<_> = all.iter().filter(|d| d.get("severity").and_then(Json::as_i64) == Some(1)).collect();
        last = format!("{params:?}");
        if params.get("uri").and_then(Json::as_str) == Some(uri(path).as_str())
            && all.len() == count
        {
            let of = |d: &Json| {
                let line = d.get("range")?.get("start")?.get("line")?.as_i64()?;
                Some((line, d.get("message")?.as_str()?.to_owned()))
            };
            break all.iter().map(|d| of(d).unwrap()).collect::<Vec<_>>();
        }
    };
    let change = |path: &str, line: usize, from: usize, to: usize, text: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{}","version":2}},"contentChanges":[{{"range":{{"start":{{"line":{line},"character":{from}}},"end":{{"line":{line},"character":{to}}}}},"text":"{text}"}}]}}}}"#,
            uri(path)
        )
    };
    let open = |path: &str, text: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"hidl","version":1,"text":"{}"}}}}}}"#,
            uri(path),
            text.replace('\n', "\\n").replace('"', "\\\"")
        )
    };
    let root = hidl_services::lsp::uri::path_to_file_uri(&folder);
    send(format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{root}"}}}}"#
    ));
    send(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#.to_owned());
    send(open("scripts/Hero.hor", hero));
    let main = "func main(args: list<text>): int {\n    let x: int = \"a\";\n    let hero = Hero();\n    let hp: int = hero.hp;\n    return true;\n}\n";
    send(open("scripts/Main.hor", main));
    let found = errors("scripts/Main.hor", 2);
    assert_eq!(
        found.iter().map(|(line, _)| *line).collect::<Vec<_>>(),
        [1, 4],
        "{found:?}"
    );
    assert!(found[0].1.contains("Expected int, found text"), "{found:?}");
    // The one that is written at is gone at once, and the other one moves with its line.
    send(change("scripts/Main.hor", 1, 17, 20, "1;\\n    //"));
    assert_eq!(errors("scripts/Main.hor", 1)[0].0, 5);
    // Another script makes something wrong in this one.
    send(change("scripts/Hero.hor", 2, 12, 19, "text = \\\"3\\\""));
    let found = errors("scripts/Main.hor", 2);
    assert_eq!(
        found.iter().map(|(line, _)| *line).collect::<Vec<_>>(),
        [4, 5],
        "{found:?}"
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The server looks into the folder itself, and a scene names files of every kind.
#[test]
fn files_that_are_there_are_not_reported_as_missing() {
    let folder = std::env::temp_dir().join(format!("hidl files {}", std::process::id()));
    for file in ["models/figure.glb", "models/figure.groom", "looks/warm.cube", "looks/dirt.png", "sounds/wind.ogg"] {
        let file = folder.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let project = "project { name: \"Files\", namespace: Files, version: 1.0.0, typing: strict }";
    std::fs::write(folder.join("project.hor"), project).unwrap();
    let mut editor = server();
    let mut answers = BufReader::new(editor.try_clone().unwrap());
    let mut send = |text: String| write_message(&mut editor, &message(&text)).unwrap();
    let uri = |path: &str| hidl_services::lsp::uri::path_to_file_uri(&folder.join(path));
    let root = hidl_services::lsp::uri::path_to_file_uri(&folder);
    send(format!(r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{root}"}}}}"#));
    send(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#.to_owned());
    let mut errors = |name: &str, groom: &str, table: &str| {
        let scene = format!(
            "scene 3d\nentity Sky {{ Environment3D sky {{ grading: {{ lut: \"{table}\" }} }} }}\nentity Woman {{\n    Mesh3D mesh {{ asset: \"models/figure.glb\" }},\n    Animator3D animator {{}},\n    Hair3D hair {{ groom: \"{groom}\" }},\n    AudioSource3D wind {{ audio: \"sounds/wind.ogg\" }},\n    Camera3D eye {{ lens_dirt_texture: \"looks/dirt.png\" }},\n}}\n"
        );
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","languageId":"hidl","version":1,"text":"{}"}}}}}}"#,
            uri(name),
            scene.replace('\n', "\\n").replace('"', "\\\"")
        ));
        loop {
            let answer = read_message(&mut answers).unwrap().expect("the server stays");
            let Some(params) = answer.get("params") else { continue };
            if params.get("uri").and_then(Json::as_str) == Some(uri(name).as_str()) {
                let all = params.get("diagnostics").and_then(Json::as_array).unwrap();
                let all = all.iter().filter(|one| one.get("severity").and_then(Json::as_i64) == Some(1));
                break all.map(|one| one.get("message").and_then(Json::as_str).unwrap().to_owned()).collect::<Vec<_>>();
            }
        }
    };
    let fine = errors("scenes/Fine.scene.hor", "models/figure.groom", "looks/warm.cube");
    let wrong = errors("scenes/Wrong.scene.hor", "models/figur.groom", "looks/wram.cube");
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(fine, [""; 0]);
    assert!(wrong.len() == 2 && wrong[0].contains("looks/wram.cube") && wrong[1].contains("Did you mean 'models/figure.groom'"), "{wrong:?}");
}

/// Somebody who types a `;` has finished one statement. What stands elsewhere keeps its form, and the caret its place.
#[test]
fn a_typed_sign_formats_only_what_it_ends() {
    let mut editor = server();
    let mut answers = BufReader::new(editor.try_clone().unwrap());
    let mut first = Vec::new();
    for text in [
        r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a/m.hor","languageId":"hidl","version":1,"text":"func one() { }\nfunc two() {\nlet a=1;\n}\n"}}}"#,
    ] {
        write_message(&mut first, &message(text)).unwrap();
    }
    editor.write_all(&first).unwrap();
    let mut ask = |id: i64, method: &str, asked: &str| {
        let text = format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///a/m.hor"}},{asked}}}}}"#
        );
        write_message(&mut editor, &message(&text)).unwrap();
        loop {
            let answer = read_message(&mut answers).unwrap().expect("the server stays");
            if answer.get("id").and_then(Json::as_i64) == Some(id) {
                return answer.get("result").unwrap().clone();
            }
        }
    };
    let edits = concat!(
        r#"[{"range":{"start":{"line":2,"character":0},"end":{"line":2,"character":0}},"newText":"    "},"#,
        r#"{"range":{"start":{"line":2,"character":5},"end":{"line":2,"character":5}},"newText":" "},"#,
        r#"{"range":{"start":{"line":2,"character":6},"end":{"line":2,"character":6}},"newText":" "}]"#
    );
    let edits = Json::parse(edits).unwrap();
    assert_eq!(ask(1, "onTypeFormatting", r#""position":{"line":2,"character":8},"ch":";""#), edits);
    let selected = r#""range":{"start":{"line":2,"character":0},"end":{"line":2,"character":8}}"#;
    assert_eq!(ask(2, "rangeFormatting", selected), edits);
}
