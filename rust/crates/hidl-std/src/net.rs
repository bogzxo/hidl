//! `std.net`: TCP and UDP sockets.
//!
//! Sockets live in per-thread tables; scripts see sealed handle objects. Every
//! blocking operation is bounded by a timeout (connect 10 s, read, write,
//! accept and receive 30 s unless the script says otherwise). Name resolution
//! is bounded by the operating system only.
use crate::support::*;
use std::cell::RefCell;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::thread::LocalKey;
use std::time::{Duration, Instant};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const IO_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest timeout a script may ask for (one day).
const MAX_TIMEOUT_MS: i64 = 86_400_000;
/// Largest UDP datagram, and the largest single `read` syscall buffer.
const CHUNK: usize = 64 * 1024;

const STREAM: &str = "TcpStream";
const LISTENER: &str = "TcpListener";
const UDP: &str = "UdpSocket";

/// A connected stream and the bytes already received but not yet handed out.
struct Conn {
    socket: TcpStream,
    pending: Vec<u8>,
}

impl Conn {
    /// Receive once into `pending`. `Ok(0)` is the end of the stream.
    fn fill(&mut self) -> io::Result<usize> {
        let mut chunk = [0u8; 8192];
        loop {
            match self.socket.read(&mut chunk) {
                Ok(n) => {
                    self.pending
                        .extend_from_slice(chunk.get(..n).unwrap_or(&chunk));
                    return Ok(n);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Remove and return the first `n` pending bytes (all of them if fewer).
    fn take(&mut self, n: usize) -> Vec<u8> {
        let rest = self.pending.split_off(n.min(self.pending.len()));
        std::mem::replace(&mut self.pending, rest)
    }

    /// At most `max` bytes; empty at the end of the stream.
    fn read_some(&mut self, max: usize) -> io::Result<Vec<u8>> {
        if !self.pending.is_empty() {
            return Ok(self.take(max));
        }
        let mut buf = vec![0; max.min(CHUNK)];
        loop {
            match self.socket.read(&mut buf) {
                Ok(n) => {
                    buf.truncate(n);
                    return Ok(buf);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Exactly `n` bytes. Bytes received before a failure stay pending.
    fn read_exact(&mut self, n: usize) -> io::Result<Vec<u8>> {
        while self.pending.len() < n {
            if self.fill()? == 0 {
                return Err(io::Error::new(
                    ErrorKind::UnexpectedEof,
                    format!(
                        "connection closed after {} of {n} bytes",
                        self.pending.len()
                    ),
                ));
            }
        }
        Ok(self.take(n))
    }

    /// One line without its `\n` or `\r\n`, or `None` at the end of the stream.
    fn read_line(&mut self, limit: usize) -> io::Result<Option<Vec<u8>>> {
        let mut scanned = 0;
        loop {
            let found = self.pending.iter().skip(scanned).position(|&b| b == b'\n');
            if let Some(at) = found {
                let mut line = self.take(scanned + at + 1);
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(line));
            }
            scanned = self.pending.len();
            if scanned > limit {
                return Err(io::Error::new(ErrorKind::InvalidData, "line too long"));
            }
            if self.fill()? == 0 {
                if self.pending.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(self.take(usize::MAX)));
            }
        }
    }

    /// About `max` bytes of text (at least one whole character), never cutting
    /// a UTF-8 sequence that the next receive could complete.
    fn read_text(&mut self, max: usize) -> io::Result<Vec<u8>> {
        if self.pending.is_empty() && self.fill()? == 0 {
            return Ok(Vec::new());
        }
        let max = max.max(4);
        loop {
            let take = max.min(self.pending.len());
            let head = self.pending.get(..take).unwrap_or_default();
            let cut = match std::str::from_utf8(head) {
                Err(e) if e.error_len().is_none() => e.valid_up_to(),
                _ => take,
            };
            if cut > 0 {
                return Ok(self.take(cut));
            }
            if self.fill()? == 0 {
                return Ok(self.take(usize::MAX));
            }
        }
    }
}

thread_local! {
    static STREAMS: RefCell<Table<Conn>> = const { RefCell::new(Table::new()) };
    static LISTENERS: RefCell<Table<TcpListener>> = const { RefCell::new(Table::new()) };
    static SOCKETS: RefCell<Table<UdpSocket>> = const { RefCell::new(Table::new()) };
}

// ---- shared helpers -----------------------------------------------------------

/// A script timeout in milliseconds, at least one.
pub(crate) fn duration_ms(value: Option<i64>, default: Duration, context: &str) -> Result<Duration> {
    match value {
        None => Ok(default),
        Some(ms) if ms < 0 => Err(fail(context, "timeout must not be negative")),
        Some(ms) => Ok(Duration::from_millis(ms.clamp(1, MAX_TIMEOUT_MS) as u64)),
    }
}

pub(crate) fn is_timeout(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

pub(crate) fn io_fail(context: &str, e: io::Error) -> Error {
    if is_timeout(&e) {
        fail(context, "timed out")
    } else {
        fail(context, e)
    }
}

pub(crate) fn resolve_addrs(address: &str, context: &str) -> Result<Vec<SocketAddr>> {
    let found: Vec<SocketAddr> = address
        .to_socket_addrs()
        .map_err(|e| fail(context, format!("{address}: {e}")))?
        .collect();
    if found.is_empty() {
        return Err(fail(context, format!("{address}: no address found")));
    }
    Ok(found)
}

/// Connect to the first address of `address` that answers within `timeout`.
pub(crate) fn connect(address: &str, timeout: Duration, context: &str) -> Result<TcpStream> {
    let deadline = Instant::now() + timeout;
    let mut last = String::from("timed out");
    for candidate in resolve_addrs(address, context)? {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&candidate, left) {
            Ok(stream) => return Ok(stream),
            Err(e) if is_timeout(&e) => last = "timed out".to_owned(),
            Err(e) => last = e.to_string(),
        }
    }
    Err(fail(context, format!("{address}: {last}")))
}

fn listen_on(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = socket2::Socket::new(
        socket2::Domain::for_address(address),
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    // On Windows SO_REUSEADDR would let another process take over the port, and
    // rebinding after TIME_WAIT already works without it.
    #[cfg(not(windows))]
    socket.set_reuse_address(true)?;
    socket.bind(&address.into())?;
    socket.listen(128)?;
    Ok(socket.into())
}

/// A blocking listener on the first address of `address` that can be bound.
pub(crate) fn bind_tcp(address: &str, context: &str) -> Result<TcpListener> {
    let mut last = String::new();
    for candidate in resolve_addrs(address, context)? {
        match listen_on(candidate) {
            Ok(listener) => return Ok(listener),
            Err(e) => last = e.to_string(),
        }
    }
    Err(fail(context, format!("{address}: {last}")))
}

/// Run `f` on the live resource behind `handle`.
fn with<T: 'static, R>(
    table: &'static LocalKey<RefCell<Table<T>>>,
    h: &Heap,
    handle: &V,
    kind: &'static str,
    context: &str,
    f: impl FnOnce(&mut T) -> Result<R>,
) -> Result<R> {
    let id = handle_id(h, handle, kind)?;
    table.with(|table| {
        let mut table = table.borrow_mut();
        let item = table
            .get_mut(id)
            .ok_or_else(|| fail(context, format!("the {kind} is closed")))?;
        f(item)
    })
}

fn close_in<T: 'static>(
    table: &'static LocalKey<RefCell<Table<T>>>,
    h: &Heap,
    handle: &V,
    kind: &'static str,
) -> Result<V> {
    let id = handle_id(h, handle, kind)?;
    let item = table.with(|table| table.borrow_mut().remove(id));
    drop(item);
    Ok(V::Null)
}

/// A byte count argument in `min..=limit`, where larger values are clamped.
fn count(a: &[V], i: usize, min: usize, context: &str) -> Result<usize> {
    let n = usize::try_from(int(a, i)?).map_err(|_| fail(context, "size must not be negative"))?;
    if n < min {
        return Err(fail(context, format!("size must be at least {min}")));
    }
    Ok(n.min(limits().io_bytes))
}

fn prepare_stream(socket: TcpStream, context: &str) -> Result<Conn> {
    socket
        .set_nonblocking(false)
        .and_then(|()| socket.set_read_timeout(Some(IO_TIMEOUT)))
        .and_then(|()| socket.set_write_timeout(Some(IO_TIMEOUT)))
        .map_err(|e| io_fail(context, e))?;
    Ok(Conn {
        socket,
        pending: Vec::new(),
    })
}

fn stream_handle(h: &mut Heap, conn: Conn) -> Result<V> {
    let id = next_id();
    let handle = new_handle(h, STREAM, id, STREAM_METHODS, Vec::new())?;
    STREAMS.with(|t| t.borrow_mut().insert(id, conn));
    Ok(handle)
}

fn address_text(address: io::Result<SocketAddr>, context: &str) -> Result<V> {
    string(address.map_err(|e| io_fail(context, e))?.to_string())
}

// ---- free functions -----------------------------------------------------------

fn tcp_connect(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_connect";
    arity(a, 1, 2)?;
    let address = text(a, 0)?;
    let timeout = duration_ms(opt_int(a, 1)?, CONNECT_TIMEOUT, CTX)?;
    let conn = prepare_stream(connect(address, timeout, CTX)?, CTX)?;
    stream_handle(h, conn)
}

fn tcp_listen(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_listen";
    let listener = bind_tcp(text(a, 0)?, CTX)?;
    // Accept polls, so that it can be bounded by a timeout.
    listener.set_nonblocking(true).map_err(|e| io_fail(CTX, e))?;
    let local = listener.local_addr().map_err(|e| io_fail(CTX, e))?;
    let address = string(local.to_string())?;
    let id = next_id();
    let handle = new_handle(
        h,
        LISTENER,
        id,
        LISTENER_METHODS,
        vec![("addr", address), ("port", V::Int(i64::from(local.port())))],
    )?;
    LISTENERS.with(|t| t.borrow_mut().insert(id, listener));
    Ok(handle)
}

fn udp_bind(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.udp_bind";
    let socket = UdpSocket::bind(text(a, 0)?).map_err(|e| io_fail(CTX, e))?;
    socket
        .set_write_timeout(Some(IO_TIMEOUT))
        .map_err(|e| io_fail(CTX, e))?;
    let local = socket.local_addr().map_err(|e| io_fail(CTX, e))?;
    let address = string(local.to_string())?;
    let id = next_id();
    let handle = new_handle(
        h,
        UDP,
        id,
        UDP_METHODS,
        vec![("addr", address), ("port", V::Int(i64::from(local.port())))],
    )?;
    SOCKETS.with(|t| t.borrow_mut().insert(id, socket));
    Ok(handle)
}

fn resolve(h: &mut Heap, a: &[V]) -> Result<V> {
    let mut out: Vec<String> = Vec::new();
    for address in resolve_addrs(text(a, 0)?, "net.resolve")? {
        let address = address.to_string();
        if !out.contains(&address) {
            out.push(address);
        }
    }
    text_list_of(h, out)
}

// ---- TcpListener --------------------------------------------------------------

fn listener_accept(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_listener_accept";
    arity(a, 1, 2)?;
    let timeout = match opt_int(a, 1)? {
        Some(0) => Duration::ZERO,
        other => duration_ms(other, IO_TIMEOUT, CTX)?,
    };
    let accepted = with(&LISTENERS, h, &a[0], LISTENER, CTX, |listener| {
        let deadline = Instant::now() + timeout;
        loop {
            match listener.accept() {
                Ok((socket, _)) => return Ok(Some(socket)),
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock
                            | ErrorKind::Interrupted
                            | ErrorKind::ConnectionAborted
                            | ErrorKind::ConnectionReset
                    ) =>
                {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => return Err(io_fail(CTX, e)),
            }
        }
    })?;
    match accepted {
        Some(socket) => stream_handle(h, prepare_stream(socket, CTX)?),
        None => Ok(V::Null),
    }
}

fn listener_local_addr(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_listener_local_addr";
    with(&LISTENERS, h, &a[0], LISTENER, CTX, |listener| {
        address_text(listener.local_addr(), CTX)
    })
}

fn listener_close(h: &mut Heap, a: &[V]) -> Result<V> {
    close_in(&LISTENERS, h, &a[0], LISTENER)
}

// ---- TcpStream ----------------------------------------------------------------

fn tcp_read(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_read";
    let max = count(a, 1, 1, CTX)?;
    let data = with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.read_some(max).map_err(|e| io_fail(CTX, e))
    })?;
    buffer(h, data)
}

fn tcp_read_exact(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_read_exact";
    let n = usize::try_from(int(a, 1)?).map_err(|_| fail(CTX, "size must not be negative"))?;
    if n > limits().io_bytes {
        return Err(fail(CTX, "size exceeds the I/O limit"));
    }
    let data = with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.read_exact(n).map_err(|e| io_fail(CTX, e))
    })?;
    buffer(h, data)
}

fn tcp_read_line(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_read_line";
    let limit = limits().io_bytes.min(limits().text_bytes);
    let line = with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.read_line(limit).map_err(|e| io_fail(CTX, e))
    })?;
    match line {
        Some(line) => string(String::from_utf8_lossy(&line).into_owned()),
        None => Ok(V::Null),
    }
}

fn tcp_read_text(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_read_text";
    let max = count(a, 1, 1, CTX)?.min(limits().text_bytes);
    let data = with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.read_text(max).map_err(|e| io_fail(CTX, e))
    })?;
    string(String::from_utf8_lossy(&data).into_owned())
}

fn send_all(h: &Heap, a: &[V], context: &str) -> Result<V> {
    let data = bytes(h, a, 1)?;
    with(&STREAMS, h, &a[0], STREAM, context, |c| {
        c.socket.write_all(&data).map_err(|e| io_fail(context, e))
    })?;
    Ok(V::Int(data.len() as i64))
}

fn tcp_write(h: &mut Heap, a: &[V]) -> Result<V> {
    send_all(h, a, "net.tcp_write")
}

fn tcp_write_bytes(h: &mut Heap, a: &[V]) -> Result<V> {
    send_all(h, a, "net.tcp_write_bytes")
}

fn tcp_flush(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_flush";
    with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.socket.flush().map_err(|e| io_fail(CTX, e))
    })?;
    Ok(V::Null)
}

fn tcp_set_timeout(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_set_timeout";
    let timeout = duration_ms(Some(int(a, 1)?), IO_TIMEOUT, CTX)?;
    with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.socket
            .set_read_timeout(Some(timeout))
            .and_then(|()| c.socket.set_write_timeout(Some(timeout)))
            .map_err(|e| io_fail(CTX, e))
    })?;
    Ok(V::Null)
}

fn tcp_set_nodelay(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_set_nodelay";
    let enabled = boolean(a, 1)?;
    with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.socket.set_nodelay(enabled).map_err(|e| io_fail(CTX, e))
    })?;
    Ok(V::Null)
}

fn tcp_peer_addr(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_peer_addr";
    with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        address_text(c.socket.peer_addr(), CTX)
    })
}

fn tcp_local_addr(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_local_addr";
    with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        address_text(c.socket.local_addr(), CTX)
    })
}

/// Half-close: the peer sees the end of the stream, this side can still read.
fn tcp_shutdown(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.tcp_shutdown";
    with(&STREAMS, h, &a[0], STREAM, CTX, |c| {
        c.socket
            .shutdown(Shutdown::Write)
            .map_err(|e| io_fail(CTX, e))
    })?;
    Ok(V::Null)
}

fn tcp_close(h: &mut Heap, a: &[V]) -> Result<V> {
    close_in(&STREAMS, h, &a[0], STREAM)
}

// ---- UdpSocket ----------------------------------------------------------------

fn udp_send_to(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.udp_send_to";
    let data = bytes(h, a, 1)?;
    let targets = resolve_addrs(text(a, 2)?, CTX)?;
    let sent = with(&SOCKETS, h, &a[0], UDP, CTX, |socket| {
        // An IPv4 socket cannot send to an IPv6 address, and `localhost`
        // may list that one first.
        let v4 = socket.local_addr().map_err(|e| io_fail(CTX, e))?.is_ipv4();
        let target = targets
            .iter()
            .find(|t| t.is_ipv4() == v4)
            .or_else(|| targets.first())
            .copied()
            .ok_or_else(|| fail(CTX, "no address found"))?;
        socket.send_to(&data, target).map_err(|e| io_fail(CTX, e))
    })?;
    Ok(V::Int(sent as i64))
}

fn udp_recv_from(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.udp_recv_from";
    arity(a, 2, 3)?;
    let max = count(a, 1, 1, CTX)?;
    let timeout = duration_ms(opt_int(a, 2)?, IO_TIMEOUT, CTX)?;
    let received = with(&SOCKETS, h, &a[0], UDP, CTX, |socket| {
        let deadline = Instant::now() + timeout;
        // Always a full-size buffer: a short one is an error on Windows.
        let mut datagram = vec![0; CHUNK];
        loop {
            let left = deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1));
            socket
                .set_read_timeout(Some(left))
                .map_err(|e| io_fail(CTX, e))?;
            match socket.recv_from(&mut datagram) {
                Ok((n, from)) => {
                    datagram.truncate(n.min(max));
                    return Ok(Some((datagram, from)));
                }
                Err(e) if is_timeout(&e) => return Ok(None),
                // Windows reports an earlier ICMP "port unreachable" here.
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::ConnectionReset | ErrorKind::Interrupted
                    ) =>
                {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                }
                Err(e) => return Err(io_fail(CTX, e)),
            }
        }
    })?;
    let Some((data, from)) = received else {
        return Ok(V::Null);
    };
    let lossy = string(String::from_utf8_lossy(&data).into_owned()).unwrap_or(V::Null);
    let data = buffer(h, data)?;
    let from = string(from.to_string())?;
    object_of(h, vec![("data", data), ("text", lossy), ("addr", from)])
}

fn udp_set_broadcast(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.udp_set_broadcast";
    let enabled = boolean(a, 1)?;
    with(&SOCKETS, h, &a[0], UDP, CTX, |socket| {
        socket.set_broadcast(enabled).map_err(|e| io_fail(CTX, e))
    })?;
    Ok(V::Null)
}

fn udp_local_addr(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "net.udp_local_addr";
    with(&SOCKETS, h, &a[0], UDP, CTX, |socket| {
        address_text(socket.local_addr(), CTX)
    })
}

fn udp_close(h: &mut Heap, a: &[V]) -> Result<V> {
    close_in(&SOCKETS, h, &a[0], UDP)
}

// ---- tables -------------------------------------------------------------------

const STREAM_METHODS: &[(&str, &str)] = &[
    ("read", "core.net.tcp_read"),
    ("read_exact", "core.net.tcp_read_exact"),
    ("read_line", "core.net.tcp_read_line"),
    ("read_text", "core.net.tcp_read_text"),
    ("write", "core.net.tcp_write"),
    ("write_bytes", "core.net.tcp_write_bytes"),
    ("flush", "core.net.tcp_flush"),
    ("set_timeout", "core.net.tcp_set_timeout"),
    ("set_nodelay", "core.net.tcp_set_nodelay"),
    ("peer_addr", "core.net.tcp_peer_addr"),
    ("local_addr", "core.net.tcp_local_addr"),
    ("shutdown", "core.net.tcp_shutdown"),
    ("close", "core.net.tcp_close"),
];

const LISTENER_METHODS: &[(&str, &str)] = &[
    ("accept", "core.net.tcp_listener_accept"),
    ("local_addr", "core.net.tcp_listener_local_addr"),
    ("close", "core.net.tcp_listener_close"),
];

const UDP_METHODS: &[(&str, &str)] = &[
    ("send_to", "core.net.udp_send_to"),
    ("recv_from", "core.net.udp_recv_from"),
    ("set_broadcast", "core.net.udp_set_broadcast"),
    ("local_addr", "core.net.udp_local_addr"),
    ("close", "core.net.udp_close"),
];

const FUNCTIONS: &[Export] = &[
    export_opt!("net.tcp_connect"(addr: "text", timeout_ms: "int?") -> "TcpStream" => tcp_connect),
    export!("net.tcp_listen"(addr: "text") -> "TcpListener" => tcp_listen),
    export!("net.udp_bind"(addr: "text") -> "UdpSocket" => udp_bind),
    export!("net.resolve"(host_port: "text") -> "list<text>" => resolve),
    export_opt!("net.tcp_listener_accept"(listener: "TcpListener", timeout_ms: "int?") -> "TcpStream" => listener_accept),
    export!("net.tcp_listener_local_addr"(listener: "TcpListener") -> "text" => listener_local_addr),
    export!("net.tcp_listener_close"(listener: "TcpListener") -> "unit" => listener_close),
    export!("net.tcp_read"(stream: "TcpStream", max_bytes: "int") -> "Buffer<u8>" => tcp_read),
    export!("net.tcp_read_exact"(stream: "TcpStream", n: "int") -> "Buffer<u8>" => tcp_read_exact),
    export!("net.tcp_read_line"(stream: "TcpStream") -> "text" => tcp_read_line),
    export!("net.tcp_read_text"(stream: "TcpStream", max_bytes: "int") -> "text" => tcp_read_text),
    export!("net.tcp_write"(stream: "TcpStream", data: "dynamic") -> "int" => tcp_write),
    export!("net.tcp_write_bytes"(stream: "TcpStream", buffer: "Buffer<u8>") -> "int" => tcp_write_bytes),
    export!("net.tcp_flush"(stream: "TcpStream") -> "unit" => tcp_flush),
    export!("net.tcp_set_timeout"(stream: "TcpStream", ms: "int") -> "unit" => tcp_set_timeout),
    export!("net.tcp_set_nodelay"(stream: "TcpStream", enabled: "bool") -> "unit" => tcp_set_nodelay),
    export!("net.tcp_peer_addr"(stream: "TcpStream") -> "text" => tcp_peer_addr),
    export!("net.tcp_local_addr"(stream: "TcpStream") -> "text" => tcp_local_addr),
    export!("net.tcp_shutdown"(stream: "TcpStream") -> "unit" => tcp_shutdown),
    export!("net.tcp_close"(stream: "TcpStream") -> "unit" => tcp_close),
    export!("net.udp_send_to"(socket: "UdpSocket", data: "dynamic", addr: "text") -> "int" => udp_send_to),
    export_opt!("net.udp_recv_from"(socket: "UdpSocket", max_bytes: "int", timeout_ms: "int?") -> "dynamic" => udp_recv_from),
    export!("net.udp_set_broadcast"(socket: "UdpSocket", enabled: "bool") -> "unit" => udp_set_broadcast),
    export!("net.udp_local_addr"(socket: "UdpSocket") -> "text" => udp_local_addr),
    export!("net.udp_close"(socket: "UdpSocket") -> "unit" => udp_close),
];

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Net], FUNCTIONS)];

pub(crate) const HANDLES: &[HandleKind] = &[
    (STREAM, STREAM_METHODS),
    (LISTENER, LISTENER_METHODS),
    (UDP, UDP_METHODS),
];

pub(crate) const DOCS: &[Doc] = &[
    ("net.tcp_connect", "Open a TCP connection to host:port, within 10 s unless told otherwise."),
    ("net.tcp_listen", "Listen for TCP connections on host:port; port 0 picks a free one."),
    ("net.udp_bind", "Bind a UDP socket to host:port; port 0 picks a free one."),
    ("net.resolve", "Resolve host:port to a list of socket addresses."),
    ("net.tcp_listener_accept", "Wait for a connection; null when the timeout passes first."),
    ("net.tcp_listener_local_addr", "The address the listener is bound to."),
    ("net.tcp_listener_close", "Stop listening."),
    ("net.tcp_read", "Read up to max_bytes; an empty buffer means the stream ended."),
    ("net.tcp_read_exact", "Read exactly n bytes, failing if the stream ends first."),
    ("net.tcp_read_line", "Read one line without its ending, or null at the end of the stream."),
    ("net.tcp_read_text", "Read up to about max_bytes of UTF-8 text; empty at the end of the stream."),
    ("net.tcp_write", "Send all of a text or byte buffer and return the byte count."),
    ("net.tcp_write_bytes", "Send all of a byte buffer and return the byte count."),
    ("net.tcp_flush", "Flush buffered output."),
    ("net.tcp_set_timeout", "Set the read and write timeout in milliseconds."),
    ("net.tcp_set_nodelay", "Enable or disable Nagle's algorithm (true disables it)."),
    ("net.tcp_peer_addr", "The address of the other end."),
    ("net.tcp_local_addr", "The address of this end."),
    ("net.tcp_shutdown", "Stop sending; the peer sees the end of the stream and reading still works."),
    ("net.tcp_close", "Close the connection."),
    ("net.udp_send_to", "Send one datagram to host:port and return the byte count."),
    ("net.udp_recv_from", "Receive one datagram as { data, text, addr }, or null on timeout."),
    ("net.udp_set_broadcast", "Allow or forbid sending to broadcast addresses."),
    ("net.udp_local_addr", "The address the socket is bound to."),
    ("net.udp_close", "Close the socket."),
];
