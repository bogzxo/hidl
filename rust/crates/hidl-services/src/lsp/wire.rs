//! LSP `Content-Length` wire framing over stdio, generic `Read`/`Write`, and loopback TCP (WP-3.7).
use super::{LspServer, json::Json};
use crate::analysis::{Mistakes, Scripts};
use std::{
    io::{self, BufRead, BufReader, Error, ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

/// How long nothing may come in before changed files are checked. What an editor asks for after a key comes
/// sooner, and must not wait until the whole file is checked.
const REST: Duration = Duration::from_millis(30);
/// After this long they are checked even if something always comes in.
const LONGEST_WAIT: Duration = Duration::from_millis(400);
/// How long no file may change before the types in all scripts are checked. What is half written has mistakes that
/// nobody wants to hear about.
const TYPES_REST: Duration = Duration::from_millis(300);

/// What the server is woken for.
enum Incoming {
    Message(io::Result<Json>),
    /// Nobody will ask for anything any more.
    End,
    Types(Option<Mistakes>),
}

/// When the types of all scripts are checked.
struct TypeCheck {
    /// The files as they were last seen, and since when.
    seen: (u64, Instant),
    /// The files that were checked last.
    checked: u64,
    running: bool,
}

impl TypeCheck {
    /// How long until the next check. Nothing while one runs, or if the last one was about the same files.
    fn wait(&mut self, server: &LspServer) -> Option<Duration> {
        let now = server.analysis.revision();
        if self.seen.0 != now {
            self.seen = (now, Instant::now());
        }
        let wanted = !self.running && self.checked != now && !server.open_docs.is_empty();
        wanted.then(|| TYPES_REST.saturating_sub(self.seen.1.elapsed()))
    }

    fn start(&mut self, scripts: Option<Scripts>, found: mpsc::Sender<Incoming>) -> io::Result<()> {
        self.checked = self.seen.0;
        let Some(scripts) = scripts else {
            return Ok(());
        };
        self.running = true;
        // What the compiler goes into may be deeper than what a thread has room for otherwise.
        let thread = thread::Builder::new().name("lsp types".into()).stack_size(16 << 20);
        thread.spawn(move || {
            // Without an answer there would be no check any more.
            let mistakes = catch_unwind(AssertUnwindSafe(|| scripts.check()));
            let _ = found.send(Incoming::Types(mistakes.ok().flatten()));
        })?;
        Ok(())
    }
}

const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_HEADER_BYTES: u64 = 8192;

/// Read one framed JSON-RPC 2.0 LSP message, returning `Ok(None)` on clean EOF.
pub fn read_message(input: &mut impl BufRead) -> io::Result<Option<Json>> {
    let mut remaining = MAX_HEADER_BYTES;
    let mut content_length: Option<usize> = None;
    let mut saw_any = false;
    loop {
        let mut line = String::new();
        let n = input.take(remaining).read_line(&mut line)?;
        if n == 0 {
            if !saw_any {
                return Ok(None);
            }
            return Err(Error::new(
                ErrorKind::UnexpectedEof,
                "truncated LSP headers",
            ));
        }
        saw_any = true;
        remaining = remaining.saturating_sub(n as u64);
        if remaining == 0 || !line.ends_with("\r\n") {
            return Err(Error::new(ErrorKind::InvalidData, "invalid LSP headers"));
        }
        if line == "\r\n" {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| Error::new(ErrorKind::InvalidData, "malformed LSP header"))?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if content_length.is_some() {
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    "duplicate Content-Length header",
                ));
            }
            let parsed = value
                .trim()
                .parse::<usize>()
                .map_err(|_| Error::new(ErrorKind::InvalidData, "invalid Content-Length"))?;
            content_length = Some(parsed);
        }
    }
    let len = content_length
        .filter(|&n| n > 0 && n <= MAX_MESSAGE_BYTES)
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, "missing or out-of-range Content-Length"))?;
    let mut bytes = vec![0u8; len];
    input.read_exact(&mut bytes)?;
    let text = String::from_utf8(bytes)
        .map_err(|e| Error::new(ErrorKind::InvalidData, format!("non-UTF-8 LSP payload: {e}")))?;
    let msg = Json::parse(&text)
        .map_err(|e| Error::new(ErrorKind::InvalidData, format!("invalid JSON-RPC payload: {e}")))?;
    Ok(Some(msg))
}

/// Write one framed JSON-RPC 2.0 LSP message with `Content-Length` header and flush.
pub fn write_message(output: &mut impl Write, message: &Json) -> io::Result<()> {
    let bytes = message.to_bytes();
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "outgoing LSP message exceeds size cap",
        ));
    }
    write!(output, "Content-Length: {}\r\n\r\n", bytes.len())?;
    output.write_all(&bytes)?;
    output.flush()
}

/// Serve the HIDL LSP over standard input and standard output (`hidl lsp --stdio`).
pub fn serve_lsp() -> io::Result<()> {
    serve_lsp_io(io::stdin(), io::stdout().lock())
}

/// Serve the HIDL LSP over arbitrary `Read` and `Write` streams until `exit` or EOF. A thread reads the
/// input, so that questions are answered before changed files are checked.
pub fn serve_lsp_io(input: impl Read + Send + 'static, mut output: impl Write) -> io::Result<()> {
    let (sender, messages) = mpsc::channel();
    let found = sender.clone();
    // It ends with the input, or at the next message once nobody listens any more.
    thread::Builder::new()
        .name("lsp input".into())
        .spawn(move || {
            let mut reader = BufReader::new(input);
            while let Some(message) = read_message(&mut reader).transpose() {
                let failed = message.is_err();
                if sender.send(Incoming::Message(message)).is_err() || failed {
                    return;
                }
            }
            let _ = sender.send(Incoming::End);
        })?;
    let mut server = LspServer::new();
    server.checks_later = true;
    let mut types = TypeCheck { seen: (0, Instant::now()), checked: 0, running: false };
    let mut waiting_since = None;
    loop {
        let wait = if server.unchecked.is_empty() {
            waiting_since = None;
            types.wait(&server)
        } else {
            let since = *waiting_since.get_or_insert_with(Instant::now);
            Some(REST.min(LONGEST_WAIT.saturating_sub(since.elapsed())))
        };
        let message = match wait {
            Some(wait) => messages.recv_timeout(wait),
            None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(Incoming::Message(message)) => {
                if server.handle_message(message?, &mut output)? {
                    return server.check_changed(&mut output);
                }
            }
            Ok(Incoming::Types(mistakes)) => {
                types.running = false;
                if let Some(mistakes) = mistakes {
                    server.show_mistakes(mistakes, &mut output)?;
                }
            }
            Err(RecvTimeoutError::Timeout) if server.unchecked.is_empty() => {
                types.start(server.analysis.scripts(), found.clone())?;
            }
            Err(RecvTimeoutError::Timeout) => {
                server.check_changed(&mut output)?;
            }
            Ok(Incoming::End) | Err(RecvTimeoutError::Disconnected) => return server.check_changed(&mut output),
        }
    }
}

/// Bind a loopback-only TCP listener for local editor connections (`hidl lsp --tcp 127.0.0.1:PORT`).
pub fn serve_lsp_tcp(addr: SocketAddr) -> io::Result<LspListener> {
    if !addr.ip().is_loopback() {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "HIDL LSP TCP listener binds loopback addresses only",
        ));
    }
    Ok(LspListener(TcpListener::bind(addr)?))
}

pub struct LspListener(TcpListener);

impl LspListener {
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.0.local_addr()
    }

    /// Accept and serve one LSP client session on this loopback listener.
    pub fn serve_one(self) -> io::Result<()> {
        let (stream, _) = self.0.accept()?;
        let result = serve_lsp_io(stream.try_clone()?, &stream);
        let _ = stream.shutdown(std::net::Shutdown::Both);
        result
    }
}
