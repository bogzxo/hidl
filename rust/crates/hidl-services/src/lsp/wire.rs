//! LSP `Content-Length` wire framing over stdio, generic `Read`/`Write`, and loopback TCP (WP-3.7).
use super::{LspServer, json::Json};
use std::{
    io::{self, BufRead, BufReader, Error, ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener},
};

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
    let stdin = io::stdin();
    let stdout = io::stdout();
    serve_lsp_io(stdin.lock(), stdout.lock())
}

/// Serve the HIDL LSP over arbitrary `Read` and `Write` streams until `exit` or EOF.
pub fn serve_lsp_io(input: impl Read, mut output: impl Write) -> io::Result<()> {
    let mut reader = BufReader::new(input);
    let mut server = LspServer::new();
    while let Some(msg) = read_message(&mut reader)? {
        let should_exit = server.handle_message(msg, &mut output)?;
        if should_exit {
            break;
        }
    }
    Ok(())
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
