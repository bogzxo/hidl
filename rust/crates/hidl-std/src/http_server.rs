//! `std.http` server, built on `tiny_http`.
//!
//! Two modes. A script either polls (`http.listen`, `next_request`, `respond`)
//! or registers handlers (`http.serve`), in which case the host runs
//! [`run_event_loop`] after the entry function returns. Static files and CORS
//! pre-flight requests are answered without reaching the script.
use crate::support::*;
use hidl_runtime::vm::{Reason, Status};
use hidl_runtime::{Closure, Root, Trap, Vm, bindings};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use crate::http_client::{add_header, lossy_text, text_map};
use crate::net::{IO_TIMEOUT, bind_tcp, duration_ms};

const KIND: &str = "HttpServer";
/// Requests a polled server may hold unanswered before it refuses more.
const MAX_PENDING: usize = 1024;
/// Collect between requests once the heap has grown past this.
const COLLECT_ABOVE: usize = 16 << 20;

// ---- routes -------------------------------------------------------------------

enum Segment {
    Literal(String),
    Param(String),
    Rest(String),
}

struct Pattern {
    /// Upper case; `*` matches every method.
    method: String,
    segments: Vec<Segment>,
}

impl Pattern {
    fn parse(method: &str, pattern: &str, context: &str) -> Result<Self> {
        let method = method.trim().to_ascii_uppercase();
        let method = if method == "ANY" {
            "*".to_owned()
        } else {
            method
        };
        if method.is_empty() || !pattern.starts_with('/') {
            return Err(fail(context, "a route needs a method and a pattern starting with '/'"));
        }
        let parts: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
        let mut segments = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            segments.push(if let Some(name) = part.strip_prefix(':') {
                Segment::Param(name.to_owned())
            } else if let Some(name) = part.strip_prefix('*') {
                if i + 1 != parts.len() {
                    return Err(fail(context, "'*name' must be the last segment"));
                }
                Segment::Rest(name.to_owned())
            } else {
                Segment::Literal((*part).to_owned())
            });
        }
        Ok(Self { method, segments })
    }

    /// The parameters, if this route matches. `HEAD` also matches `GET` routes.
    fn matches(&self, method: &str, path: &[String]) -> Option<Vec<(String, String)>> {
        let method_matches = self.method == "*"
            || self.method == method
            || (method == "HEAD" && self.method == "GET");
        if !method_matches {
            return None;
        }
        let mut params = Vec::new();
        let mut rest = path.iter();
        for segment in &self.segments {
            match segment {
                Segment::Literal(expected) => {
                    if rest.next()? != expected {
                        return None;
                    }
                }
                Segment::Param(name) => params.push((name.clone(), rest.next()?.clone())),
                Segment::Rest(name) => {
                    let tail: Vec<&str> = rest.by_ref().map(String::as_str).collect();
                    params.push((name.clone(), tail.join("/")));
                }
            }
        }
        rest.next().is_none().then_some(params)
    }

    /// Lower is more specific: literal before parameter before rest.
    fn rank(&self) -> (Vec<u8>, bool) {
        let kinds = self
            .segments
            .iter()
            .map(|s| match s {
                Segment::Literal(_) => 0,
                Segment::Param(_) => 1,
                Segment::Rest(_) => 2,
            })
            .collect();
        (kinds, self.method == "*")
    }
}

struct Route {
    pattern: Pattern,
    name: String,
}

struct Handler {
    pattern: Pattern,
    key: String,
    closure: Root<Closure>,
}

/// The script closures of `http.serve`, rooted so the collector keeps them.
struct Serving {
    handlers: Vec<Handler>,
    fallback: Option<Root<Closure>>,
}

impl Serving {
    /// Whether the closures live in this heap. Servers left behind by another
    /// VM on this thread are not served by this one.
    fn owned_by(&self, h: &Heap) -> bool {
        self.handlers
            .first()
            .map(|handler| &handler.closure)
            .or(self.fallback.as_ref())
            .is_some_and(|root| h.closure(root.handle()).is_ok())
    }
}

struct Mount {
    /// Without a trailing slash; empty for the root.
    prefix: String,
    folder: PathBuf,
}

struct Cors {
    origin: String,
    methods: String,
    /// Allowed request headers; `None` echoes what the pre-flight asks for.
    headers: Option<String>,
    expose: Option<String>,
    max_age: i64,
    credentials: bool,
}

impl Cors {
    /// Headers added to every response.
    fn common(&self) -> Vec<(String, String)> {
        let mut out = vec![(
            "access-control-allow-origin".to_owned(),
            self.origin.clone(),
        )];
        if self.origin != "*" {
            out.push(("vary".to_owned(), "Origin".to_owned()));
        }
        if self.credentials {
            out.push((
                "access-control-allow-credentials".to_owned(),
                "true".to_owned(),
            ));
        }
        if let Some(expose) = &self.expose {
            out.push(("access-control-expose-headers".to_owned(), expose.clone()));
        }
        out
    }

    fn preflight(&self, requested: Option<&str>) -> Vec<(String, String)> {
        let mut out = vec![
            (
                "access-control-allow-methods".to_owned(),
                self.methods.clone(),
            ),
            (
                "access-control-max-age".to_owned(),
                self.max_age.to_string(),
            ),
        ];
        let allowed = self
            .headers
            .clone()
            .or_else(|| requested.filter(|r| header_value_ok(r)).map(str::to_owned));
        if let Some(allowed) = allowed {
            out.push(("access-control-allow-headers".to_owned(), allowed));
        }
        out
    }
}

struct Server {
    http: tiny_http::Server,
    address: SocketAddr,
    routes: Vec<Route>,
    mounts: Vec<Mount>,
    cors: Option<Cors>,
    serving: Option<Serving>,
}

/// A request the script has and has not answered. Dropping one answers 500.
struct Pending {
    server: i64,
    request: tiny_http::Request,
    cors: Vec<(String, String)>,
}

thread_local! {
    static SERVERS: RefCell<Table<Server>> = const { RefCell::new(Table::new()) };
    static PENDING: RefCell<BTreeMap<i64, Pending>> = const { RefCell::new(BTreeMap::new()) };
    /// The request whose handler is running; closing its server must not answer it.
    static HANDLING: Cell<i64> = const { Cell::new(0) };
    /// Paths issued by `http.file_response`. A response may only send these, so a
    /// script cannot read files by building a response object itself.
    static FILES: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

// ---- replies ------------------------------------------------------------------

enum Content {
    Bytes(Vec<u8>),
    File(File),
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    content: Content,
}

impl Reply {
    fn text(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![(
                "content-type".to_owned(),
                "text/plain; charset=utf-8".to_owned(),
            )],
            content: Content::Bytes(message.into().into_bytes()),
        }
    }
}

fn header_value_ok(value: &str) -> bool {
    value.bytes().all(|b| b == b'\t' || (0x20..0x7f).contains(&b))
}

fn header_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// `None` for anything that could split or corrupt the response head.
fn make_header(name: &str, value: &str) -> Option<tiny_http::Header> {
    if !header_name_ok(name) || !header_value_ok(value) {
        return None;
    }
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).ok()
}

fn respond_with<R: Read>(
    request: tiny_http::Request,
    mut response: tiny_http::Response<R>,
    headers: &[(String, String)],
    extra: &[(String, String)],
) -> std::io::Result<()> {
    for (name, value) in headers.iter().chain(extra) {
        if let Some(header) = make_header(name, value) {
            response.add_header(header);
        }
    }
    request.respond(response)
}

fn send(
    request: tiny_http::Request,
    reply: Reply,
    extra: &[(String, String)],
) -> std::io::Result<()> {
    match reply.content {
        Content::Bytes(data) => respond_with(
            request,
            tiny_http::Response::from_data(data).with_status_code(reply.status),
            &reply.headers,
            extra,
        ),
        Content::File(file) => respond_with(
            request,
            tiny_http::Response::from_file(file).with_status_code(reply.status),
            &reply.headers,
            extra,
        ),
    }
}

// ---- requests -----------------------------------------------------------------

/// A request read from the network and not yet visible to the script.
struct Incoming {
    request: tiny_http::Request,
    method: String,
    path: String,
    segments: Vec<String>,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    remote: String,
    cors: Vec<(String, String)>,
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Percent-decoding; a malformed escape stays as written.
fn percent_decode(text: &str, plus_is_space: bool) -> Vec<u8> {
    let data = text.as_bytes();
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while let Some(&byte) = data.get(i) {
        if byte == b'%'
            && let Some(high) = data.get(i + 1).copied().and_then(hex)
            && let Some(low) = data.get(i + 2).copied().and_then(hex)
        {
            out.push(high * 16 + low);
            i += 3;
            continue;
        }
        out.push(if byte == b'+' && plus_is_space {
            b' '
        } else {
            byte
        });
        i += 1;
    }
    out
}

fn decoded(text: &str, plus_is_space: bool) -> String {
    String::from_utf8_lossy(&percent_decode(text, plus_is_space)).into_owned()
}

/// `a=1&b=x+y`; a repeated name keeps its last value.
fn parse_query(query: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        if out.len() >= limits().items {
            break;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (key, value) = (decoded(key, true), decoded(value, true));
        match seen.get(&key).and_then(|&at| out.get_mut(at)) {
            Some(entry) => entry.1 = value,
            None => {
                seen.insert(key.clone(), out.len());
                out.push((key, value));
            }
        }
    }
    out
}

enum Found {
    File(File, String),
    Status(u16),
}

fn content_type_of(path: &Path) -> String {
    let guess = mime_guess::from_path(path)
        .first_raw()
        .unwrap_or("application/octet-stream");
    let textual = guess.starts_with("text/")
        || guess == "application/javascript"
        || guess == "application/json";
    if textual {
        format!("{guess}; charset=utf-8")
    } else {
        guess.to_owned()
    }
}

/// Resolve the decoded remainder of a URL path inside a mounted folder.
fn find_file(folder: &Path, rest: &str) -> Found {
    let mut parts = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => return Found::Status(403),
            p if p.contains(['\\', ':', '\0']) => return Found::Status(403),
            p => parts.push(p),
        }
    }
    let mut path = if parts.is_empty() {
        folder.to_path_buf()
    } else {
        match safe_join(folder, &parts.join("/")) {
            Ok(path) => path,
            Err(_) => return Found::Status(403),
        }
    };
    if path.is_dir() {
        path.push("index.html");
    }
    let (Ok(root), Ok(real)) = (folder.canonicalize(), path.canonicalize()) else {
        return Found::Status(404);
    };
    // A link inside the folder must not lead out of it.
    if !real.starts_with(&root) {
        return Found::Status(403);
    }
    if !real.is_file() {
        return Found::Status(404);
    }
    match File::open(&real) {
        Ok(file) => Found::File(file, content_type_of(&path)),
        Err(_) => Found::Status(404),
    }
}

/// The reply of the static mount covering `path`, if any.
fn static_reply(mounts: &[Mount], path: &str) -> Option<Reply> {
    let (mount, rest) = mounts
        .iter()
        .filter_map(|mount| {
            let rest = path.strip_prefix(mount.prefix.as_str())?;
            (rest.is_empty() || rest.starts_with('/')).then_some((mount, rest))
        })
        .max_by_key(|(mount, _)| mount.prefix.len())?;
    Some(match find_file(&mount.folder, rest) {
        Found::File(file, content_type) => Reply {
            status: 200,
            headers: vec![("content-type".to_owned(), content_type)],
            content: Content::File(file),
        },
        Found::Status(403) => Reply::text(403, "403 forbidden"),
        Found::Status(status) => Reply::text(status, "404 not found"),
    })
}

/// Whether a `route` or a handler covers the request (the fallback does not count).
fn has_route(server: &Server, method: &str, segments: &[String]) -> bool {
    server
        .routes
        .iter()
        .any(|r| r.pattern.matches(method, segments).is_some())
        || server.serving.as_ref().is_some_and(|serving| {
            serving
                .handlers
                .iter()
                .any(|r| r.pattern.matches(method, segments).is_some())
        })
}

/// Answer from a helper thread: dropping an unread request body can block.
fn refuse(request: tiny_http::Request, status: u16, cors: Vec<(String, String)>) {
    std::thread::spawn(move || {
        let _ = send(request, Reply::text(status, status.to_string()), &cors);
    });
}

/// Read the body, bounded in size and time.
fn read_body(
    mut request: tiny_http::Request,
    cors: &[(String, String)],
) -> Option<(tiny_http::Request, Vec<u8>)> {
    let limit = limits().io_bytes;
    let expected = request.body_length();
    let has_body = expected.map_or_else(
        || {
            request
                .headers()
                .iter()
                .any(|h| h.field.equiv("Transfer-Encoding"))
        },
        |n| n > 0,
    );
    if !has_body {
        return Some((request, Vec::new()));
    }
    if expected.is_some_and(|n| n > limit) {
        refuse(request, 413, cors.to_vec());
        return None;
    }
    // `tiny_http` has no read timeout, so a stalled client is waited for on
    // another thread.
    let (sender, receiver) = sync_channel(1);
    std::thread::spawn(move || {
        let mut body = Vec::new();
        let read = Read::take(request.as_reader(), (limit as u64).saturating_add(1))
            .read_to_end(&mut body);
        let _ = sender.send((request, read.map(|_| body)));
    });
    match receiver.recv_timeout(IO_TIMEOUT) {
        Ok((request, Ok(body))) if body.len() <= limit => Some((request, body)),
        Ok((request, Ok(_))) => {
            refuse(request, 413, cors.to_vec());
            None
        }
        Ok((request, Err(_))) => {
            refuse(request, 400, cors.to_vec());
            None
        }
        Err(_) => None,
    }
}

/// Answer what can be answered natively; return the rest for the script.
fn prepare(server: &Server, id: i64, request: tiny_http::Request) -> Option<Incoming> {
    let method = request.method().as_str().to_ascii_uppercase();
    let url = request.url().to_owned();
    let (raw_path, raw_query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let mut headers = Vec::new();
    for header in request.headers() {
        add_header(
            &mut headers,
            header.field.as_str().as_str(),
            header.value.as_str(),
        );
    }
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let cors = server.cors.as_ref().map(Cors::common).unwrap_or_default();

    if method == "OPTIONS"
        && let Some(policy) = &server.cors
        && header("access-control-request-method").is_some()
    {
        let reply = Reply {
            status: 204,
            headers: policy.preflight(header("access-control-request-headers")),
            content: Content::Bytes(Vec::new()),
        };
        let _ = send(request, reply, &cors);
        return None;
    }

    let segments: Vec<String> = raw_path
        .split('/')
        .filter(|p| !p.is_empty())
        .map(|p| decoded(p, false))
        .collect();
    let path = decoded(raw_path, false);
    let routed = has_route(server, &method, &segments);
    if !routed
        && matches!(method.as_str(), "GET" | "HEAD")
        && let Some(reply) = static_reply(&server.mounts, &path)
    {
        let _ = send(request, reply, &cors);
        return None;
    }
    if !routed
        && server
            .serving
            .as_ref()
            .is_some_and(|serving| serving.fallback.is_none())
    {
        refuse(request, 404, cors);
        return None;
    }
    let waiting = PENDING.with(|p| p.borrow().values().filter(|p| p.server == id).count());
    if waiting >= MAX_PENDING {
        refuse(request, 503, cors);
        return None;
    }
    let remote = request
        .remote_addr()
        .map(ToString::to_string)
        .unwrap_or_default();
    let query = parse_query(raw_query);
    let (request, body) = read_body(request, &cors)?;
    Some(Incoming {
        request,
        method,
        path,
        segments,
        query,
        headers,
        body,
        remote,
        cors,
    })
}

/// The next request for the script, or `None` when `wait` passes first.
fn next_incoming(
    server: &Server,
    id: i64,
    wait: Duration,
    context: &str,
) -> Result<Option<Incoming>> {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Some(request) = server
            .http
            .recv_timeout(left)
            .map_err(|e| fail(context, e))?
        else {
            return Ok(None);
        };
        if let Some(incoming) = prepare(server, id, request) {
            return Ok(Some(incoming));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
    }
}

/// Build the request object and hold the request until it is answered.
fn admit(
    h: &mut Heap,
    server: i64,
    incoming: Incoming,
    params: Vec<(String, String)>,
    route: Option<String>,
) -> (i64, Result<V>) {
    let id = next_id();
    let Incoming {
        request,
        method,
        path,
        query,
        headers,
        body,
        remote,
        cors,
        segments: _,
    } = incoming;
    PENDING.with(|p| {
        p.borrow_mut().insert(
            id,
            Pending {
                server,
                request,
                cors,
            },
        )
    });
    let value = (|| -> Result<V> {
        let method = string(method)?;
        let path = string(path)?;
        let query = text_map(h, query)?;
        let params = text_map(h, params)?;
        let route = match route {
            Some(route) => string(route)?,
            None => V::Null,
        };
        let headers = text_map(h, headers)?;
        let as_text = lossy_text(&body);
        let data = buffer(h, body)?;
        let remote = string(remote)?;
        let object = object_of(
            h,
            vec![
                ("id", V::Int(id)),
                ("method", method),
                ("path", path),
                ("query", query),
                ("params", params),
                ("route", route),
                ("headers", headers),
                ("body", as_text),
                ("bytes", data),
                ("remote_addr", remote),
            ],
        )?;
        bind_method(h, &object, "json", "core.http.response_json")?;
        bind_method(h, &object, "respond", "core.http.request_respond")?;
        Ok(object)
    })();
    (id, value)
}

// ---- response objects ---------------------------------------------------------

/// The fields a response object may have. Anything else makes an object data.
const RESPONSE_FIELDS: &[&str] = &["status", "headers", "body", "bytes", "file", "ok", "json"];

fn lookup<'a>(entries: &'a [(String, V)], key: &str) -> Option<&'a V> {
    entries
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .filter(|v| **v != V::Null)
}

fn status_code(value: i64, context: &str) -> Result<u16> {
    u16::try_from(value)
        .ok()
        .filter(|s| (100..=599).contains(s))
        .ok_or_else(|| fail(context, format!("invalid HTTP status {value}")))
}

/// Header pairs from a script value, refused if they could corrupt a response.
fn checked_headers(h: &Heap, value: &V, context: &str) -> Result<Vec<(String, String)>> {
    let headers = text_pairs(h, value)?;
    for (name, value) in &headers {
        if !header_name_ok(name) || !header_value_ok(value) {
            return Err(fail(context, format!("invalid header '{}'", name.escape_default())));
        }
    }
    Ok(headers)
}

fn has_type(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
}

fn object_reply(h: &Heap, entries: &[(String, V)], status: i64, context: &str) -> Result<Reply> {
    let status = status_code(status, context)?;
    let mut headers = match lookup(entries, "headers") {
        Some(value) => checked_headers(h, value, context)?,
        None => Vec::new(),
    };
    // A client response passed straight on: its body is already decompressed.
    let from_client = lookup(entries, "ok").is_some();
    headers.retain(|(name, _)| {
        !["content-length", "transfer-encoding", "connection"]
            .iter()
            .any(|hop| name.eq_ignore_ascii_case(hop))
            && !(from_client && name.eq_ignore_ascii_case("content-encoding"))
    });
    let (content, default_type) = if let Some(file) = lookup(entries, "file") {
        let V::Text(path) = file else {
            return Err(fail(context, "'file' must be a path"));
        };
        let path = path.as_str();
        if !FILES.with(|f| f.borrow().contains(path)) {
            return Err(fail(context, "file responses come from http.file_response"));
        }
        match File::open(path) {
            Ok(file) => (Content::File(file), Some(content_type_of(Path::new(path)))),
            Err(_) => return Ok(Reply::text(404, "404 not found")),
        }
    } else {
        let body = lookup(entries, "body");
        let (data, content_type) = match (lookup(entries, "bytes"), body) {
            (Some(raw), body) => {
                let raw = bytes(h, std::slice::from_ref(raw), 0)?;
                match body {
                    // The script replaced the text of a received response.
                    Some(V::Text(t)) if t.as_str() != String::from_utf8_lossy(&raw) => {
                        (t.as_str().as_bytes().to_vec(), "text/plain; charset=utf-8")
                    }
                    _ => (raw, "application/octet-stream"),
                }
            }
            (None, Some(body)) => (
                bytes(h, std::slice::from_ref(body), 0)?,
                if matches!(body, V::Text(_)) {
                    "text/plain; charset=utf-8"
                } else {
                    "application/octet-stream"
                },
            ),
            (None, None) => (Vec::new(), ""),
        };
        let default_type = (!data.is_empty()).then(|| content_type.to_owned());
        (Content::Bytes(data), default_type)
    };
    if let Some(content_type) = default_type
        && !has_type(&headers)
    {
        headers.push(("content-type".to_owned(), content_type));
    }
    Ok(Reply {
        status,
        headers,
        content,
    })
}

/// What a script value means as a response: a response object, a bare text, or
/// data sent as JSON.
fn outgoing(h: &Heap, value: &V, context: &str) -> Result<Reply> {
    match value {
        V::Text(message) => return Ok(Reply::text(200, message.as_str())),
        V::Object(_) | V::Map(_) => {
            let entries = pairs(h, value)?;
            if let Some(V::Int(status)) = lookup(&entries, "status")
                && entries
                    .iter()
                    .all(|(k, _)| RESPONSE_FIELDS.contains(&k.as_str()))
            {
                return object_reply(h, &entries, *status, context);
            }
        }
        _ => {}
    }
    Ok(Reply {
        status: 200,
        headers: vec![("content-type".to_owned(), "application/json".to_owned())],
        content: Content::Bytes(crate::json::to_json(h, value, false)?.into_bytes()),
    })
}

/// Build `{ status, headers, <key>: value }`.
fn response_object(
    h: &mut Heap,
    status: u16,
    headers: Vec<(String, String)>,
    key: &'static str,
    value: V,
) -> Result<V> {
    let headers = text_map(h, headers)?;
    object_of(
        h,
        vec![
            ("status", V::Int(i64::from(status))),
            ("headers", headers),
            (key, value),
        ],
    )
}

fn typed(content_type: &str) -> Vec<(String, String)> {
    vec![("content-type".to_owned(), content_type.to_owned())]
}

fn text_response(h: &mut Heap, a: &[V]) -> Result<V> {
    let status = status_code(int(a, 0)?, "http.text_response")?;
    let body = string(text(a, 1)?)?;
    response_object(h, status, typed("text/plain; charset=utf-8"), "body", body)
}

fn html_response(h: &mut Heap, a: &[V]) -> Result<V> {
    let status = status_code(int(a, 0)?, "http.html_response")?;
    let body = string(text(a, 1)?)?;
    response_object(h, status, typed("text/html; charset=utf-8"), "body", body)
}

fn json_response(h: &mut Heap, a: &[V]) -> Result<V> {
    let status = status_code(int(a, 0)?, "http.json_response")?;
    let body = string(crate::json::to_json(h, &a[1], false)?)?;
    response_object(h, status, typed("application/json"), "body", body)
}

fn hor_response(h: &mut Heap, a: &[V]) -> Result<V> {
    let status = status_code(int(a, 0)?, "http.hor_response")?;
    let body = string(crate::hor::to_hor(h, &a[1], false)?)?;
    response_object(
        h,
        status,
        typed("application/x-hor; charset=utf-8"),
        "body",
        body,
    )
}

fn bytes_response(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.bytes_response";
    let status = status_code(int(a, 0)?, CTX)?;
    let data = bytes(h, a, 1)?;
    let content_type = text(a, 2)?;
    if !header_value_ok(content_type) {
        return Err(fail(CTX, "invalid content type"));
    }
    let data = buffer(h, data)?;
    response_object(h, status, typed(content_type), "bytes", data)
}

fn file_response(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.file_response";
    let path = std::path::absolute(text(a, 0)?).map_err(|e| fail(CTX, e))?;
    if !path.is_file() {
        return Err(fail(CTX, format!("{}: not a file", path.display())));
    }
    let name = path
        .to_str()
        .ok_or_else(|| fail(CTX, "the path is not valid UTF-8"))?
        .to_owned();
    let content_type = content_type_of(&path);
    FILES.with(|f| f.borrow_mut().insert(name.clone()));
    let name = string(name)?;
    response_object(h, 200, typed(&content_type), "file", name)
}

fn redirect(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.redirect";
    arity(a, 1, 2)?;
    let url = text(a, 0)?;
    if !header_value_ok(url) {
        return Err(fail(CTX, "invalid URL"));
    }
    let status = status_code(opt_int(a, 1)?.unwrap_or(302), CTX)?;
    let body = string("")?;
    let headers = vec![("location".to_owned(), url.to_owned())];
    response_object(h, status, headers, "body", body)
}

fn response(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.response";
    let entries = pairs(h, &a[0])?;
    if let Some((key, _)) = entries.iter().find(|(k, _)| {
        !["status", "headers", "body", "bytes", "json", "content_type"].contains(&k.as_str())
    }) {
        return Err(fail(CTX, format!("unknown option '{key}'")));
    }
    let status = match lookup(&entries, "status") {
        Some(V::Int(status)) => status_code(*status, CTX)?,
        None => 200,
        Some(_) => return Err(fail(CTX, "'status' must be an int")),
    };
    let mut headers = match lookup(&entries, "headers") {
        Some(value) => checked_headers(h, value, CTX)?,
        None => Vec::new(),
    };
    if let Some(value) = lookup(&entries, "content_type") {
        let V::Text(content_type) = value else {
            return Err(fail(CTX, "'content_type' must be text"));
        };
        if !header_value_ok(content_type.as_str()) {
            return Err(fail(CTX, "invalid content type"));
        }
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
        headers.push((
            "content-type".to_owned(),
            content_type.as_str().to_owned(),
        ));
    }
    let given = ["body", "bytes", "json"]
        .iter()
        .filter(|key| lookup(&entries, key).is_some())
        .count();
    if given > 1 {
        return Err(fail(CTX, "give one of 'body', 'bytes' or 'json'"));
    }
    let (key, value) = if let Some(data) = lookup(&entries, "json") {
        if !has_type(&headers) {
            headers.push(("content-type".to_owned(), "application/json".to_owned()));
        }
        ("body", string(crate::json::to_json(h, data, false)?)?)
    } else if let Some(data) = lookup(&entries, "bytes") {
        let data = bytes(h, std::slice::from_ref(data), 0)?;
        ("bytes", buffer(h, data)?)
    } else {
        match lookup(&entries, "body") {
            Some(body @ V::Text(_)) => ("body", body.clone()),
            Some(body) => {
                let data = bytes(h, std::slice::from_ref(body), 0)?;
                ("bytes", buffer(h, data)?)
            }
            None => ("body", string("")?),
        }
    };
    response_object(h, status, headers, key, value)
}

// ---- servers ------------------------------------------------------------------

/// Run `f` on the server behind `handle`. `f` must not call back into the VM.
fn with_server<R>(
    h: &Heap,
    handle: &V,
    context: &str,
    f: impl FnOnce(i64, &mut Server) -> Result<R>,
) -> Result<R> {
    let id = handle_id(h, handle, KIND)?;
    SERVERS.with(|table| {
        let mut table = table.borrow_mut();
        let server = table
            .get_mut(id)
            .ok_or_else(|| fail(context, "the HttpServer is closed"))?;
        f(id, server)
    })
}

/// Create a server, keep it, and return its handle.
fn create(h: &mut Heap, address: &str, serving: Option<Serving>, context: &str) -> Result<V> {
    let listener = bind_tcp(address, context)?;
    let local = listener.local_addr().map_err(|e| fail(context, e))?;
    let http = tiny_http::Server::from_listener(listener, None).map_err(|e| fail(context, e))?;
    let mut reachable = local;
    if reachable.ip().is_unspecified() {
        reachable.set_ip(loopback(local));
    }
    let id = next_id();
    let addr = string(local.to_string())?;
    let url = string(format!("http://{reachable}"))?;
    let handle = new_handle(
        h,
        KIND,
        id,
        METHODS,
        vec![
            ("addr", addr),
            ("port", V::Int(i64::from(local.port()))),
            ("url", url),
        ],
    )?;
    let server = Server {
        http,
        address: local,
        routes: Vec::new(),
        mounts: Vec::new(),
        cors: None,
        serving,
    };
    SERVERS.with(|t| t.borrow_mut().insert(id, server));
    Ok(handle)
}

fn loopback(address: SocketAddr) -> std::net::IpAddr {
    if address.is_ipv4() {
        Ipv4Addr::LOCALHOST.into()
    } else {
        Ipv6Addr::LOCALHOST.into()
    }
}

/// Close one server. Its unanswered requests get 500, except the one whose
/// handler is running, which is still answered with the handler's result.
fn shut(id: i64) {
    let Some(server) = SERVERS.with(|t| t.borrow_mut().remove(id)) else {
        return;
    };
    let handling = HANDLING.with(Cell::get);
    let abandoned: Vec<Pending> = PENDING.with(|p| {
        let mut pending = p.borrow_mut();
        let ids: Vec<i64> = pending
            .iter()
            .filter(|(request, p)| p.server == id && **request != handling)
            .map(|(&request, _)| request)
            .collect();
        ids.iter().filter_map(|i| pending.remove(i)).collect()
    });
    for pending in abandoned {
        let _ = send(
            pending.request,
            Reply::text(500, "500 the server closed"),
            &pending.cors,
        );
    }
    let address = server.address;
    drop(server);
    // `tiny_http` wakes its accept thread by connecting to the listening
    // address, which fails for 0.0.0.0 on Windows.
    if address.ip().is_unspecified() {
        let target = SocketAddr::new(loopback(address), address.port());
        let _ = TcpStream::connect_timeout(&target, Duration::from_millis(200));
    }
}

fn listen(h: &mut Heap, a: &[V]) -> Result<V> {
    create(h, text(a, 0)?, None, "http.listen")
}

fn serve(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.serve";
    let address = text(a, 0)?;
    let serving = match &a[1] {
        V::Closure(handler) => Serving {
            handlers: Vec::new(),
            fallback: Some(h.root(*handler)?),
        },
        routes => {
            let mut handlers = Vec::new();
            for (key, value) in pairs(h, routes)? {
                let (method, pattern) = key
                    .trim()
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| fail(CTX, format!("'{key}' is not \"METHOD /pattern\"")))?;
                let pattern = Pattern::parse(method, pattern.trim(), CTX)?;
                let V::Closure(handler) = value else {
                    return Err(fail(CTX, format!("'{key}' needs a function")));
                };
                let closure = h.root(handler)?;
                handlers.push(Handler {
                    pattern,
                    key,
                    closure,
                });
            }
            if handlers.is_empty() {
                return Err(fail(CTX, "no routes"));
            }
            Serving {
                handlers,
                fallback: None,
            }
        }
    };
    create(h, address, Some(serving), CTX)
}

fn stop_all(_h: &mut Heap, _a: &[V]) -> Result<V> {
    for id in SERVERS.with(|t| t.borrow().ids()) {
        shut(id);
    }
    Ok(V::Null)
}

fn server_route(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.server_route";
    let pattern = Pattern::parse(text(a, 1)?, text(a, 2)?, CTX)?;
    let name = text(a, 3)?.to_owned();
    with_server(h, &a[0], CTX, |_, server| {
        server.routes.push(Route { pattern, name });
        Ok(())
    })?;
    Ok(V::Null)
}

fn server_static_dir(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.server_static_dir";
    let prefix = text(a, 1)?;
    if !prefix.starts_with('/') {
        return Err(fail(CTX, "the URL prefix must start with '/'"));
    }
    let prefix = prefix.trim_end_matches('/').to_owned();
    let folder = std::path::absolute(text(a, 2)?).map_err(|e| fail(CTX, e))?;
    if !folder.is_dir() {
        return Err(fail(CTX, format!("{}: not a directory", folder.display())));
    }
    with_server(h, &a[0], CTX, |_, server| {
        server.mounts.push(Mount { prefix, folder });
        Ok(())
    })?;
    Ok(V::Null)
}

/// A text, or a list of texts joined with `, `.
fn joined(h: &Heap, value: &V, context: &str) -> Result<String> {
    let out = match value {
        V::Text(s) => s.as_str().to_owned(),
        other => text_list(h, other)?.join(", "),
    };
    if !header_value_ok(&out) {
        return Err(fail(context, "invalid header value"));
    }
    Ok(out)
}

fn server_cors(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.server_cors";
    arity(a, 2, 3)?;
    let origin = text(a, 1)?;
    if !header_value_ok(origin) {
        return Err(fail(CTX, "invalid origin"));
    }
    let mut cors = Cors {
        origin: origin.to_owned(),
        methods: "GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS".to_owned(),
        headers: None,
        expose: None,
        max_age: 600,
        credentials: false,
    };
    let options = match a.get(2) {
        Some(value) => pairs(h, value)?,
        None => Vec::new(),
    };
    for (key, value) in options {
        match (key.as_str(), &value) {
            (_, V::Null) => {}
            ("methods", _) => cors.methods = joined(h, &value, CTX)?,
            ("headers", _) => cors.headers = Some(joined(h, &value, CTX)?),
            ("expose_headers", _) => cors.expose = Some(joined(h, &value, CTX)?),
            ("max_age", V::Int(seconds)) => cors.max_age = (*seconds).max(0),
            ("credentials", V::Bool(allow)) => cors.credentials = *allow,
            _ => return Err(fail(CTX, format!("unknown or mistyped option '{key}'"))),
        }
    }
    with_server(h, &a[0], CTX, |_, server| {
        server.cors = Some(cors);
        Ok(())
    })?;
    Ok(V::Null)
}

fn server_next_request(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.server_next_request";
    let wait = match int(a, 1)? {
        0 => Duration::ZERO,
        ms => duration_ms(Some(ms), IO_TIMEOUT, CTX)?,
    };
    let found = with_server(h, &a[0], CTX, |id, server| {
        let Some(incoming) = next_incoming(server, id, wait, CTX)? else {
            return Ok(None);
        };
        let matched = server
            .routes
            .iter()
            .filter_map(|route| {
                let params = route.pattern.matches(&incoming.method, &incoming.segments)?;
                Some((route, params))
            })
            .min_by_key(|(route, _)| route.pattern.rank());
        let (name, params) = match matched {
            Some((route, params)) => (Some(route.name.clone()), params),
            None => (None, Vec::new()),
        };
        Ok(Some((id, incoming, params, name)))
    })?;
    let Some((server, incoming, params, name)) = found else {
        return Ok(V::Null);
    };
    let (request, value) = admit(h, server, incoming, params, name);
    if value.is_err() {
        // Dropping it answers 500; the script never learns the id.
        drop(PENDING.with(|p| p.borrow_mut().remove(&request)));
    }
    value
}

/// Send `value` as the answer to a pending request.
fn answer(h: &Heap, id: i64, value: &V, context: &str) -> Result<V> {
    // Converted first, so a bad value leaves the request answerable.
    let reply = outgoing(h, value, context)?;
    let pending = PENDING
        .with(|p| p.borrow_mut().remove(&id))
        .ok_or_else(|| {
            fail(
                context,
                format!("request {id} is not pending (already answered?)"),
            )
        })?;
    send(pending.request, reply, &pending.cors).map_err(|e| fail(context, e))?;
    Ok(V::Null)
}

fn server_respond(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.server_respond";
    let server = handle_id(h, &a[0], KIND)?;
    let id = int(a, 1)?;
    let foreign = PENDING.with(|p| p.borrow().get(&id).is_some_and(|p| p.server != server));
    if foreign {
        return Err(fail(CTX, format!("request {id} belongs to another server")));
    }
    answer(h, id, &a[2], CTX)
}

fn request_respond(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.request_respond";
    let id = match field(h, &a[0], "id")? {
        Some(V::Int(id)) => *id,
        _ => return Err(fail(CTX, "not a server request")),
    };
    answer(h, id, &a[1], CTX)
}

fn server_pending(h: &mut Heap, a: &[V]) -> Result<V> {
    let server = handle_id(h, &a[0], KIND)?;
    let waiting = PENDING.with(|p| p.borrow().values().filter(|p| p.server == server).count());
    Ok(V::Int(waiting as i64))
}

fn server_close(h: &mut Heap, a: &[V]) -> Result<V> {
    shut(handle_id(h, &a[0], KIND)?);
    Ok(V::Null)
}

// ---- event loop ---------------------------------------------------------------

/// The servers of this thread whose handlers live in `vm`.
fn serving_ids(vm: &Vm) -> Vec<i64> {
    SERVERS.with(|t| {
        let mut table = t.borrow_mut();
        let ids = table.ids();
        ids.into_iter()
            .filter(|&id| {
                table
                    .get_mut(id)
                    .and_then(|server| server.serving.as_ref())
                    .is_some_and(|serving| serving.owned_by(vm.heap()))
            })
            .collect()
    })
}

fn describe_fault(vm: &Vm) -> Option<String> {
    let fault = vm.fault()?;
    let detail = match &fault.reason {
        Reason::Host {
            name,
            error: bindings::Error::Failed(message),
            ..
        } => format!("{name}: {message}"),
        Reason::Host { name, error, .. } => format!("{name}: {error:?}"),
        other => format!("{other:?}"),
    };
    Some(format!(
        "{} at line {}: {detail}",
        fault.reason.code(),
        fault.line
    ))
}

/// A request matched to the closure that handles it.
struct Job {
    incoming: Incoming,
    closure: Root<Closure>,
    params: Vec<(String, String)>,
    route: Option<String>,
}

/// Wait briefly for one request of a serving server.
fn take_job(id: i64, wait: Duration) -> Result<Option<Job>> {
    SERVERS.with(|t| {
        let mut table = t.borrow_mut();
        let Some(server) = table.get_mut(id) else {
            return Ok(None);
        };
        let Some(incoming) = next_incoming(server, id, wait, "http.serve")? else {
            return Ok(None);
        };
        let Some(serving) = &server.serving else {
            return Ok(None);
        };
        let matched = serving
            .handlers
            .iter()
            .filter_map(|handler| {
                let params = handler
                    .pattern
                    .matches(&incoming.method, &incoming.segments)?;
                Some((handler, params))
            })
            .min_by_key(|(handler, _)| handler.pattern.rank());
        let (closure, params, route) = match matched {
            Some((handler, params)) => {
                (handler.closure.clone(), params, Some(handler.key.clone()))
            }
            None => match &serving.fallback {
                Some(closure) => (closure.clone(), Vec::new(), None),
                None => return Ok(None),
            },
        };
        Ok(Some(Job {
            incoming,
            closure,
            params,
            route,
        }))
    })
}

/// Call the handler and send what it returns, or 500 with the reason.
fn run_job(vm: &mut Vm, server: i64, job: Job) {
    let (id, request) = admit(
        vm.heap_mut(),
        server,
        job.incoming,
        job.params,
        job.route,
    );
    let outcome: std::result::Result<V, String> = match request {
        Err(e) => Err(format!("{e:?}")),
        Ok(request) => {
            HANDLING.with(|c| c.set(id));
            let returned = vm.call_closure(job.closure.handle(), &[request]);
            HANDLING.with(|c| c.set(0));
            let fault = describe_fault(vm);
            let outcome = match (returned, fault) {
                (_, Some(fault)) => Err(fault),
                (Ok(value), None) => Ok(value),
                (Err(Trap::Suspended(waiting)), None) => {
                    // Nothing will resume it: free the coroutine.
                    let _ = vm.heap_mut().release(&V::Coroutine(waiting));
                    Err("the handler suspended; await is not supported in handlers".to_owned())
                }
                (Err(trap), None) => Err(trap.to_string()),
            };
            // Leaves a paused or faulted entry; does nothing when ready.
            vm.abandon();
            outcome
        }
    };
    // The handler may have answered already through `req.respond`.
    let Some(pending) = PENDING.with(|p| p.borrow_mut().remove(&id)) else {
        return;
    };
    let reply = outcome
        .and_then(|value| {
            outgoing(vm.heap(), &value, "http.serve").map_err(|e| match e {
                Error::Failed(message) => message,
                other => format!("{other:?}"),
            })
        })
        .unwrap_or_else(|reason| Reply::text(500, format!("500 internal server error: {reason}")));
    // A client that went away is not the server's problem.
    let _ = send(pending.request, reply, &pending.cors);
}

/// Serve every server registered with `http.serve` until none is left. Returns
/// at once when there is none. Hosts call this after the entry function returns.
/// Setting the VM's cancellation flag also ends it.
pub fn run_event_loop(vm: &mut Vm) -> std::result::Result<(), String> {
    run_event_loop_with(vm, |_| {})
}

/// [`run_event_loop`], calling `between` after each round so the host can drain
/// script output and logs.
pub fn run_event_loop_with(
    vm: &mut Vm,
    mut between: impl FnMut(&mut Vm),
) -> std::result::Result<(), String> {
    let mut collected_at = 0;
    loop {
        let ids = serving_ids(vm);
        if ids.is_empty() || vm.cancellation().load(Ordering::Relaxed) {
            return Ok(());
        }
        if vm.status() != Status::Ready {
            return Err("the VM is paused, so its web servers cannot run".to_owned());
        }
        let wait = Duration::from_millis(if ids.len() == 1 { 50 } else { 5 });
        for id in ids {
            match take_job(id, wait) {
                Ok(Some(job)) => run_job(vm, id, job),
                Ok(None) => continue,
                Err(e) => {
                    shut(id);
                    return Err(match e {
                        Error::Failed(message) => message,
                        other => format!("{other:?}"),
                    });
                }
            }
            // Large requests can fill the heap long before the allocation
            // count makes a collection due.
            let used = vm.heap().used_bytes();
            if used > COLLECT_ABOVE && used / 2 > collected_at {
                let interval = vm.heap().gc_interval();
                vm.heap_mut()
                    .set_gc_interval(std::num::NonZeroU64::MIN);
                let finished = vm.finish_tick();
                vm.heap_mut().set_gc_interval(interval);
                finished.map_err(|e| e.to_string())?;
                collected_at = vm.heap().used_bytes();
            } else {
                vm.finish_tick().map_err(|e| e.to_string())?;
            }
        }
        between(vm);
    }
}

// ---- tables -------------------------------------------------------------------

const METHODS: &[(&str, &str)] = &[
    ("route", "core.http.server_route"),
    ("static_dir", "core.http.server_static_dir"),
    ("cors", "core.http.server_cors"),
    ("next_request", "core.http.server_next_request"),
    ("respond", "core.http.server_respond"),
    ("pending", "core.http.server_pending"),
    ("close", "core.http.server_close"),
];

const FUNCTIONS: &[Export] = &[
    export!("http.listen"(addr: "text") -> "HttpServer" => listen),
    export!("http.serve"(addr: "text", routes_or_handler: "dynamic") -> "HttpServer" => serve),
    export!("http.stop_all"() -> "unit" => stop_all),
    export!("http.server_route"(server: "HttpServer", method: "text", pattern: "text", name: "text") -> "unit" => server_route),
    export_opt!("http.server_cors"(server: "HttpServer", origin: "text", options: "map?") -> "unit" => server_cors),
    export!("http.server_next_request"(server: "HttpServer", timeout_ms: "int") -> "dynamic" => server_next_request),
    export!("http.server_respond"(server: "HttpServer", request_id: "int", response: "dynamic") -> "unit" => server_respond),
    export!("http.server_pending"(server: "HttpServer") -> "int" => server_pending),
    export!("http.server_close"(server: "HttpServer") -> "unit" => server_close),
    export!("http.request_respond"(request: "dynamic", response: "dynamic") -> "unit" => request_respond),
    export!("http.text_response"(status: "int", text: "text") -> "dynamic" => text_response),
    export!("http.html_response"(status: "int", html: "text") -> "dynamic" => html_response),
    export!("http.json_response"(status: "int", value: "dynamic") -> "dynamic" => json_response),
    export!("http.hor_response"(status: "int", value: "dynamic") -> "dynamic" => hor_response),
    export!("http.bytes_response"(status: "int", data: "dynamic", content_type: "text") -> "dynamic" => bytes_response),
    export_opt!("http.redirect"(url: "text", status: "int?") -> "dynamic" => redirect),
    export!("http.response"(options: "map") -> "dynamic" => response),
];

const FILE_FUNCTIONS: &[Export] = &[
    export!("http.server_static_dir"(server: "HttpServer", url_prefix: "text", dir: "text") -> "unit" => server_static_dir),
    export!("http.file_response"(path: "text") -> "dynamic" => file_response),
];

pub(crate) const GROUPS: &[Group] = &[
    (&[Capability::Net], FUNCTIONS),
    (&[Capability::Net, Capability::Fs], FILE_FUNCTIONS),
];

pub(crate) const HANDLES: &[HandleKind] = &[(KIND, METHODS)];

pub(crate) const DOCS: &[Doc] = &[
    ("http.listen", "Start a web server that the script polls with next_request."),
    ("http.serve", "Start a web server whose handlers run after the entry function returns."),
    ("http.stop_all", "Close every web server of this thread."),
    ("http.server_route", "Name a method and pattern; requests carry the name and parameters."),
    ("http.server_static_dir", "Serve the files of a directory below a URL prefix."),
    ("http.server_cors", "Allow cross-origin requests and answer pre-flight requests."),
    ("http.server_next_request", "Wait for the next request; null when the timeout passes first."),
    ("http.server_respond", "Answer the request with this id."),
    ("http.server_pending", "How many requests are waiting for an answer."),
    ("http.server_close", "Close the server; unanswered requests get status 500."),
    ("http.request_respond", "Answer this request; the same as its respond() method."),
    ("http.text_response", "A plain text response."),
    ("http.html_response", "An HTML response."),
    ("http.json_response", "A response with a value encoded as JSON."),
    ("http.hor_response", "A response with a value encoded as HIDL data."),
    ("http.bytes_response", "A response with raw bytes and a content type."),
    ("http.file_response", "A response that sends a file."),
    ("http.redirect", "A redirect to another URL, 302 unless told otherwise."),
    ("http.response", "A response from { status, headers, content_type, body, bytes, json }."),
];
