//! `std.ws`: a WebSocket client for `ws://` and `wss://`.
//!
//! The library is `tungstenite` for the protocol. TLS is set up here with
//! `rustls`, the `ring` provider and the `webpki-roots` trust anchors.
//! Messages are bounded by `limits().io_bytes`.
use crate::support::*;
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{HeaderName, HeaderValue};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error as WsError, HandshakeError, Message, WebSocket};

use crate::net::{CONNECT_TIMEOUT, IO_TIMEOUT, connect, duration_ms, io_fail, is_timeout};

const KIND: &str = "WebSocket";
/// How long `close` waits for the server to finish the closing handshake.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

enum Transport {
    Plain(TcpStream),
    Tls(Box<Tls>),
}

impl Transport {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(stream) => stream,
            Self::Tls(stream) => &stream.sock,
        }
    }
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

struct Socket {
    ws: WebSocket<Transport>,
    /// The closing handshake started or the connection ended.
    closed: bool,
}

thread_local! {
    static SOCKETS: RefCell<Table<Socket>> = const { RefCell::new(Table::new()) };
}

// rustls marks the `ring` provider as deprecated because it has no post-quantum key
// exchange. The other provider, `aws-lc`, needs CMake to build.
#[allow(deprecated)]
fn tls(host: &str, socket: TcpStream, context: &str) -> Result<Transport> {
    let mut roots = rustls::RootCertStore::empty();
    roots.roots.extend_from_slice(webpki_roots::TLS_SERVER_ROOTS);
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| fail(context, e))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|e| fail(context, e))?;
    let session = rustls::ClientConnection::new(Arc::new(config), name)
        .map_err(|e| fail(context, e))?;
    Ok(Transport::Tls(Box::new(rustls::StreamOwned::new(
        session, socket,
    ))))
}

fn open(url: &str, headers: Vec<(String, String)>, context: &str) -> Result<(Socket, u16)> {
    let mut request = url.into_client_request().map_err(|e| fail(context, e))?;
    for (name, value) in headers {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|e| fail(context, e))?;
        let value = HeaderValue::from_str(&value).map_err(|e| fail(context, e))?;
        request.headers_mut().insert(name, value);
    }
    let uri = request.uri();
    let secure = match uri.scheme_str() {
        Some("ws") => false,
        Some("wss") => true,
        _ => return Err(fail(context, "the URL must start with ws:// or wss://")),
    };
    let host = uri
        .host()
        .ok_or_else(|| fail(context, "the URL has no host"))?
        .to_owned();
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    // `host` keeps the brackets of an IPv6 literal, which `ServerName` rejects.
    let socket = connect(&format!("{host}:{port}"), CONNECT_TIMEOUT, context)?;
    socket
        .set_read_timeout(Some(IO_TIMEOUT))
        .and_then(|()| socket.set_write_timeout(Some(IO_TIMEOUT)))
        .and_then(|()| socket.set_nodelay(true))
        .map_err(|e| io_fail(context, e))?;
    let transport = if secure {
        tls(host.trim_start_matches('[').trim_end_matches(']'), socket, context)?
    } else {
        Transport::Plain(socket)
    };
    let limit = limits().io_bytes;
    let config = WebSocketConfig::default()
        .max_message_size(Some(limit))
        .max_frame_size(Some(limit));
    let (ws, response) =
        tungstenite::client::client_with_config(request, transport, Some(config)).map_err(
            |e| match e {
                HandshakeError::Failure(WsError::Io(e)) => io_fail(context, e),
                HandshakeError::Failure(e) => fail(context, e),
                HandshakeError::Interrupted(_) => fail(context, "handshake timed out"),
            },
        )?;
    let status = response.status().as_u16();
    Ok((Socket { ws, closed: false }, status))
}

/// Run `f` on the socket behind `handle`.
fn with<R>(
    h: &Heap,
    handle: &V,
    context: &str,
    f: impl FnOnce(&mut Socket) -> Result<R>,
) -> Result<R> {
    let id = handle_id(h, handle, KIND)?;
    SOCKETS.with(|table| {
        let mut table = table.borrow_mut();
        let socket = table
            .get_mut(id)
            .ok_or_else(|| fail(context, "the WebSocket is closed"))?;
        f(socket)
    })
}

fn send(h: &Heap, handle: &V, message: Message, context: &str) -> Result<V> {
    with(h, handle, context, |socket| {
        socket
            .ws
            .get_ref()
            .tcp()
            .set_write_timeout(Some(IO_TIMEOUT))
            .map_err(|e| io_fail(context, e))?;
        socket.ws.send(message).map_err(|e| match e {
            WsError::Io(e) => io_fail(context, e),
            e => fail(context, e),
        })
    })?;
    Ok(V::Null)
}

fn ws_connect(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "ws.connect";
    arity(a, 1, 2)?;
    let url = text(a, 0)?;
    let headers = match a.get(1) {
        Some(value) => text_pairs(h, value)?,
        None => Vec::new(),
    };
    let (socket, status) = open(url, headers, CTX)?;
    let id = next_id();
    let url = string(url)?;
    let handle = new_handle(
        h,
        KIND,
        id,
        METHODS,
        vec![("url", url), ("status", V::Int(i64::from(status)))],
    )?;
    SOCKETS.with(|t| t.borrow_mut().insert(id, socket));
    Ok(handle)
}

fn send_text(h: &mut Heap, a: &[V]) -> Result<V> {
    let message = Message::Text(text(a, 1)?.into());
    send(h, &a[0], message, "ws.send_text")
}

fn send_bytes(h: &mut Heap, a: &[V]) -> Result<V> {
    let message = Message::Binary(bytes(h, a, 1)?.into());
    send(h, &a[0], message, "ws.send_bytes")
}

fn ping(h: &mut Heap, a: &[V]) -> Result<V> {
    send(h, &a[0], Message::Ping(Default::default()), "ws.ping")
}

/// One received message as the script sees it.
struct Received {
    kind: &'static str,
    text: Vec<u8>,
    data: Vec<u8>,
}

fn closed_message(reason: Vec<u8>) -> Received {
    Received {
        kind: "close",
        text: reason,
        data: Vec::new(),
    }
}

fn receive(socket: &mut Socket, timeout: Duration, context: &str) -> Result<Option<Received>> {
    if socket.closed {
        return Ok(Some(closed_message(Vec::new())));
    }
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        socket
            .ws
            .get_ref()
            .tcp()
            .set_read_timeout(Some(left))
            .map_err(|e| io_fail(context, e))?;
        match socket.ws.read() {
            Ok(Message::Text(message)) => {
                let data = message.as_str().as_bytes().to_vec();
                return Ok(Some(Received {
                    kind: "text",
                    text: data.clone(),
                    data,
                }));
            }
            Ok(Message::Binary(message)) => {
                let data = message.to_vec();
                return Ok(Some(Received {
                    kind: "binary",
                    text: data.clone(),
                    data,
                }));
            }
            Ok(Message::Close(frame)) => {
                socket.closed = true;
                // Send the reply to the close frame; the peer may be gone.
                let _ = socket.ws.flush();
                let reason = frame.map_or_else(Vec::new, |f| f.reason.as_str().as_bytes().to_vec());
                return Ok(Some(closed_message(reason)));
            }
            // Pings are answered by the library; keep waiting for data.
            Ok(_) => {}
            Err(WsError::Io(e)) if is_timeout(&e) => return Ok(None),
            Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                socket.closed = true;
                return Ok(Some(closed_message(Vec::new())));
            }
            Err(WsError::Io(e)) => return Err(io_fail(context, e)),
            Err(e) => return Err(fail(context, e)),
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
    }
}

fn recv(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "ws.recv";
    arity(a, 1, 2)?;
    let timeout = duration_ms(opt_int(a, 1)?, IO_TIMEOUT, CTX)?;
    let received = with(h, &a[0], CTX, |socket| receive(socket, timeout, CTX))?;
    let Some(message) = received else {
        return Ok(V::Null);
    };
    let kind = string(message.kind)?;
    let as_text = crate::http_client::lossy_text(&message.text);
    let data = buffer(h, message.data)?;
    object_of(h, vec![("kind", kind), ("text", as_text), ("bytes", data)])
}

fn close(h: &mut Heap, a: &[V]) -> Result<V> {
    let id = handle_id(h, &a[0], KIND)?;
    let socket = SOCKETS.with(|t| t.borrow_mut().remove(id));
    if let Some(mut socket) = socket
        && !socket.closed
    {
        let tcp = socket.ws.get_ref().tcp();
        // Best effort: a peer that does not answer must not hold the script.
        let _ = tcp.set_read_timeout(Some(CLOSE_TIMEOUT));
        let _ = tcp.set_write_timeout(Some(CLOSE_TIMEOUT));
        if socket.ws.close(None).is_ok() {
            let deadline = Instant::now() + CLOSE_TIMEOUT;
            while Instant::now() < deadline && socket.ws.read().is_ok() {}
        }
    }
    Ok(V::Null)
}

const METHODS: &[(&str, &str)] = &[
    ("send_text", "core.ws.send_text"),
    ("send_bytes", "core.ws.send_bytes"),
    ("recv", "core.ws.recv"),
    ("ping", "core.ws.ping"),
    ("close", "core.ws.close"),
];

const FUNCTIONS: &[Export] = &[
    export_opt!("ws.connect"(url: "text", headers: "map?") -> "WebSocket" => ws_connect),
    export!("ws.send_text"(socket: "WebSocket", text: "text") -> "unit" => send_text),
    export!("ws.send_bytes"(socket: "WebSocket", data: "dynamic") -> "unit" => send_bytes),
    export_opt!("ws.recv"(socket: "WebSocket", timeout_ms: "int?") -> "dynamic" => recv),
    export!("ws.ping"(socket: "WebSocket") -> "unit" => ping),
    export!("ws.close"(socket: "WebSocket") -> "unit" => close),
];

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Net], FUNCTIONS)];

pub(crate) const HANDLES: &[HandleKind] = &[(KIND, METHODS)];

pub(crate) const DOCS: &[Doc] = &[
    ("ws.connect", "Open a WebSocket to a ws:// or wss:// URL."),
    ("ws.send_text", "Send a text message."),
    ("ws.send_bytes", "Send a binary message."),
    ("ws.recv", "Receive the next message as { kind, text, bytes }, or null on timeout."),
    ("ws.ping", "Send a ping."),
    ("ws.close", "Close the connection."),
];
