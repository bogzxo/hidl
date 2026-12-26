//! `std.ws` driven from HIDL source against a `tungstenite` echo server.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Value as V, Vm};
use hidl_std::{Capabilities, install};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::Message;

use crate::made;

const WAIT: Duration = Duration::from_secs(10);

const SOURCE: &str = r#"
func chat(url: text) {
    let sock = core.ws.connect(url, new { "x-test": "1" });
    sock.send_text("hello");
    let first = sock.recv(5000);
    core.ws.send_bytes(sock, "raw");
    let second = core.ws.recv(sock, 5000);
    sock.ping();
    let quiet = sock.recv(100);
    sock.close();
    sock.close();
    let after = try sock.recv(10) else "closed";
    if (first == null || second == null) { return ["nothing came"]; }
    [sock.status, first.kind, first.text, second.kind, second.bytes, quiet, after]
}

func received(url: text) {
    let sock = ws.connect(url);
    sock.send_text("hello");
    [sock, sock.recv(5000)]
}

func refused(url: text) => try core.ws.connect(url) else "refused";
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
    caps.net = true;
    install(&mut vm, caps).unwrap();
    vm
}

#[track_caller]
fn call(vm: &mut Vm, name: &str, args: &[V]) -> V {
    let id = vm.program().lookup("test.hor", name).unwrap();
    match vm.call(id, args) {
        Ok(value) => value,
        Err(trap) => panic!("{name}: {trap} {:?}", vm.fault()),
    }
}

#[track_caller]
fn text(value: &V) -> String {
    match value {
        V::Text(t) => t.as_str().to_owned(),
        other => panic!("not a text: {other:?}"),
    }
}

/// Accept one connection within [`WAIT`].
fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(WAIT)).unwrap();
                stream.set_write_timeout(Some(WAIT)).unwrap();
                return stream;
            }
            Err(e) => {
                assert!(Instant::now() < deadline, "no connection: {e}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// A server that sends back what it gets, and at the end says how many messages that were.
fn echo() -> (V, std::thread::JoinHandle<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/echo", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut socket = tungstenite::accept(accept(&listener)).unwrap();
        let mut seen = 0;
        while let Ok(message) = socket.read() {
            if matches!(message, Message::Text(_) | Message::Binary(_)) {
                seen += 1;
                if socket.send(message).is_err() {
                    break;
                }
            }
        }
        seen
    });
    (V::Text(url.into()), server)
}

#[track_caller]
fn items(vm: &Vm, value: &V) -> Vec<V> {
    let V::List(list) = value else {
        panic!("not a list: {value:?}")
    };
    vm.heap().list(*list).unwrap().to_vec()
}

#[test]
fn a_socket_and_a_message_have_their_parts() {
    let mut vm = vm();
    let (url, _) = echo();
    let got = call(&mut vm, "received", &[url]);
    let got = items(&vm, &got);
    made::has_its_parts(vm.heap(), "WebSocket", &got[0]);
    made::has_its_parts(vm.heap(), "WebSocketMessage", &got[1]);
}

#[test]
fn text_and_binary_messages_are_echoed() {
    // Compiled before the server waits for it.
    let mut vm = vm();
    let (url, server) = echo();
    let got = call(&mut vm, "chat", &[url]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Int(101));
    assert_eq!(text(&got[1]), "text");
    assert_eq!(text(&got[2]), "hello");
    assert_eq!(text(&got[3]), "binary");
    let V::Buffer(buffer) = got[4] else {
        panic!("not a buffer: {:?}", got[4])
    };
    assert_eq!(vm.heap().buffer(buffer).unwrap().bytes, b"raw");
    assert_eq!(got[5], V::Null);
    assert_eq!(text(&got[6]), "closed");

    assert_eq!(server.join().unwrap(), 2);
}

#[test]
fn connecting_to_a_closed_port_fails() {
    // Bound and dropped, so nothing listens there.
    let address = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut vm = vm();
    let got = call(
        &mut vm,
        "refused",
        &[V::Text(format!("ws://{address}/").into())],
    );
    assert_eq!(text(&got), "refused");
}
