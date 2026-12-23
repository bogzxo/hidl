//! What the server answers first.
use hidl_services::{
    lsp::{json::Json, read_message, write_message},
    serve_lsp_io,
};
use std::{
    io::{BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
};

fn message(text: &str) -> Json {
    Json::parse(text).unwrap()
}

/// A server on a thread, as an editor has one: the input stays open.
fn server() -> TcpStream {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let editor = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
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

#[test]
fn a_space_or_a_bracket_asks_for_a_value_or_an_event_and_nothing_else() {
    let mut editor = server();
    let mut answers = BufReader::new(editor.try_clone().unwrap());
    let ask = |id: usize, file: &str, line: usize, character: usize, typed: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/completion","params":{{"textDocument":{{"uri":"file:///a/{file}"}},"position":{{"line":{line},"character":{character}}},"context":{{"triggerKind":2,"triggerCharacter":"{typed}"}}}}}}"#
        )
    };
    let open = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a/m.scene.hor","languageId":"hidl","version":1,"text":"scene 2d\nentity A {\n  enabled: \n  \n}\n"}}}"#;
    let script = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a/m.hor","languageId":"hidl","version":1,"text":"behaviour A {\n    on \n    func f(): float { clamp( }\n}\n"}}}"#;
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
    ] {
        write_message(&mut together, &message(&text)).unwrap();
    }
    editor.write_all(&together).unwrap();
    let mut found = Vec::new();
    while found.len() < 4 {
        let answer = read_message(&mut answers)
            .unwrap()
            .expect("the server stays");
        if matches!(answer.get("id").and_then(Json::as_i64), Some(2..=5)) {
            let items = answer.get("result").and_then(|result| result.get("items"));
            found.push(
                items
                    .and_then(Json::as_array)
                    .map_or(0, |items| items.len()),
            );
        }
    }
    assert_eq!(found, [2, 0, 7, 0]);
}
