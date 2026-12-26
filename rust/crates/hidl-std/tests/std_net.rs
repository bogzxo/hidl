//! `std.net` driven from HIDL source over the loopback interface.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{Value as V, Vm};
use hidl_std::{Capabilities, install};
use std::sync::mpsc;
use std::time::Duration;

use crate::made;

const WAIT: Duration = Duration::from_secs(20);

const SOURCE: &str = r#"
func listen(addr: text) => core.net.tcp_listen(addr);
func addr_of(listener: dynamic) => listener.addr;

func serve(listener: dynamic) {
    let stream = listener.accept(10000);
    stream.set_timeout(10000);
    let first = stream.read_line();
    stream.write("echo:");
    stream.write(first);
    stream.write("\n");
    let exact = stream.read_exact(4);
    stream.write_bytes(exact);
    let rest = core.net.tcp_read_line(stream);
    core.net.tcp_write(stream, "\n");
    core.net.tcp_write(stream, rest);
    core.net.tcp_write(stream, "\n");
    stream.close();
    [first, rest]
}

func talk(addr: text) {
    let stream = core.net.tcp_connect(addr, 5000);
    stream.set_timeout(10000);
    stream.write("hello\nABCDworld\n");
    let echo = stream.read_line();
    let exact = stream.read_exact(4);
    let gap = stream.read_line();
    let world = stream.read_line();
    let done = stream.read_line();
    let tail = stream.read(16);
    stream.close();
    stream.close();
    [echo, exact, gap, world, done, tail]
}

func datagrams() {
    let left = core.net.udp_bind("127.0.0.1:0");
    let right = core.net.udp_bind("127.0.0.1:0");
    let sent = left.send_to("ping", right.addr);
    let got = right.recv_from(64, 5000);
    if (got == null) { return ["nothing came"]; }
    core.net.udp_send_to(right, got.data, got.addr);
    let back = core.net.udp_recv_from(left, 64, 5000);
    if (back == null) { return ["nothing came back"]; }
    let nothing = left.recv_from(64, 50);
    left.close();
    right.close();
    [sent, got.text, got.addr == left.addr, back.text, nothing]
}

func timeouts() {
    let listener = core.net.tcp_listen("127.0.0.1:0");
    let nobody = listener.accept(50);
    let client = core.net.tcp_connect(listener.addr, 5000);
    client.set_timeout(50);
    let stalled = try client.read_line() else "timed out";
    client.close();
    let after_close = try client.read_line() else "closed";
    let peer = listener.accept(1000);
    if (peer == null) { return ["nobody connected"]; }
    let eof = peer.read_line();
    peer.close();
    listener.close();
    let gone = try listener.accept(10) else "closed";
    [nobody, stalled, after_close, eof, gone]
}

func wrong_kind() {
    let socket = core.net.udp_bind("127.0.0.1:0");
    let outcome = try core.net.tcp_local_addr(socket) else "wrong kind";
    socket.close();
    outcome
}

func ends() {
    let listener = net.tcp_listen("127.0.0.1:0");
    let client = net.tcp_connect(listener.addr, 5000);
    let socket = net.udp_bind("127.0.0.1:0");
    socket.send_to("ping", socket.addr);
    [listener, client, listener.accept(5000), socket, socket.recv_from(64, 5000)]
}

func addresses() => core.net.resolve("127.0.0.1:80");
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

#[track_caller]
fn items(vm: &Vm, value: &V) -> Vec<V> {
    let V::List(list) = value else {
        panic!("not a list: {value:?}")
    };
    vm.heap().list(*list).unwrap().to_vec()
}

#[track_caller]
fn data(vm: &Vm, value: &V) -> Vec<u8> {
    let V::Buffer(buffer) = value else {
        panic!("not a buffer: {value:?}")
    };
    vm.heap().buffer(*buffer).unwrap().bytes.clone()
}

#[test]
fn connections_and_datagrams_have_their_parts() {
    let mut vm = vm();
    let made = call(&mut vm, "ends", &[]);
    let made = items(&vm, &made);
    let names = ["TcpListener", "TcpStream", "TcpStream", "UdpSocket", "Datagram"];
    assert_eq!(made.len(), names.len());
    for (name, value) in names.into_iter().zip(&made) {
        made::has_its_parts(vm.heap(), name, value);
    }
}

#[test]
fn tcp_echo_between_two_scripts() {
    let (sender, receiver) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut vm = vm();
        let listener = call(&mut vm, "listen", &[V::Text("127.0.0.1:0".into())]);
        let address = text(&call(&mut vm, "addr_of", std::slice::from_ref(&listener)));
        sender.send(address).unwrap();
        let heard = call(&mut vm, "serve", &[listener]);
        items(&vm, &heard).iter().map(text).collect::<Vec<_>>()
    });
    let address = receiver.recv_timeout(WAIT).unwrap();

    let mut vm = vm();
    let got = call(&mut vm, "talk", &[V::Text(address.into())]);
    let got = items(&vm, &got);
    assert_eq!(got.len(), 6);
    assert_eq!(text(&got[0]), "echo:hello");
    assert_eq!(data(&vm, &got[1]), b"ABCD");
    assert_eq!(text(&got[2]), "");
    assert_eq!(text(&got[3]), "world");
    assert_eq!(got[4], V::Null);
    assert!(data(&vm, &got[5]).is_empty());

    assert_eq!(server.join().unwrap(), ["hello", "world"]);
}

#[test]
fn udp_datagrams_go_both_ways() {
    let mut vm = vm();
    let got = call(&mut vm, "datagrams", &[]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Int(4));
    assert_eq!(text(&got[1]), "ping");
    assert_eq!(got[2], V::Bool(true));
    assert_eq!(text(&got[3]), "ping");
    assert_eq!(got[4], V::Null);
}

#[test]
fn every_wait_is_bounded_and_closed_handles_fail() {
    let mut vm = vm();
    let got = call(&mut vm, "timeouts", &[]);
    let got = items(&vm, &got);
    assert_eq!(got[0], V::Null);
    assert_eq!(text(&got[1]), "timed out");
    assert_eq!(text(&got[2]), "closed");
    assert_eq!(got[3], V::Null);
    assert_eq!(text(&got[4]), "closed");
}

#[test]
fn a_handle_of_another_kind_is_refused() {
    let mut vm = vm();
    let got = call(&mut vm, "wrong_kind", &[]);
    assert_eq!(text(&got), "wrong kind");
}

#[test]
fn resolve_lists_socket_addresses() {
    let mut vm = vm();
    let got = call(&mut vm, "addresses", &[]);
    let got: Vec<String> = items(&vm, &got).iter().map(text).collect();
    assert_eq!(got, ["127.0.0.1:80"]);
}
