//! The web server, without anything of a script. It works on the thread of the network, see [`links`](crate::links).
//!
//! Static files, a page that only asks whether it may, and requests for what isn't there are answered here. Everything else
//! goes to the scripts as [`Asked`], and the answer comes back through a channel. So a slow client or a slow script holds up
//! nobody else.
use crate::http_client::add_header;
use crate::links::{Caps, End, Link, News, Office, config};
use crate::support::*;
use bytes::Bytes;
use futures_util::TryStreamExt;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{HOST, HeaderName, HeaderValue, ORIGIN, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_PROTOCOL, SEC_WEBSOCKET_VERSION, UPGRADE};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::fs::File;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tungstenite::protocol::Role;

/// Requests that may wait for the scripts before more are refused.
const MOST_PENDING: usize = 1024;
/// How long a client has to send what it says it will.
const PATIENCE: Duration = Duration::from_secs(30);
const MOST_IN_A_QUERY: usize = 65_536;

// ---- routes -------------------------------------------------------------------

#[derive(Clone)]
pub(crate) enum Segment {
    Literal(String),
    Param(String),
    Rest(String),
}

#[derive(Clone)]
pub(crate) struct Pattern {
    /// Upper case; `*` matches every method.
    method: String,
    segments: Vec<Segment>,
}

impl Pattern {
    pub(crate) fn parse(method: &str, pattern: &str, context: &str) -> Result<Self> {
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
    pub(crate) fn matches(&self, method: &str, path: &[String]) -> Option<Vec<(String, String)>> {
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

    pub(crate) fn method(&self) -> &str {
        &self.method
    }

    /// Lower is more specific: literal before parameter before rest.
    pub(crate) fn rank(&self) -> (Vec<u8>, bool) {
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

#[derive(Clone)]
pub(crate) struct Mount {
    /// Without a trailing slash; empty for the root.
    pub(crate) prefix: String,
    pub(crate) folder: PathBuf,
}

#[derive(Clone)]
pub(crate) struct Cors {
    pub(crate) origin: String,
    pub(crate) methods: String,
    /// Allowed request headers; `None` echoes what the pre-flight asks for.
    pub(crate) headers: Option<String>,
    pub(crate) expose: Option<String>,
    pub(crate) max_age: i64,
    pub(crate) credentials: bool,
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

// ---- replies ------------------------------------------------------------------

pub(crate) enum Content {
    Bytes(Vec<u8>),
    File(File),
}

pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) content: Content,
}

impl Reply {
    pub(crate) fn text(status: u16, message: impl Into<String>) -> Self {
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

pub(crate) fn header_value_ok(value: &str) -> bool {
    value.bytes().all(|b| b == b'\t' || (0x20..0x7f).contains(&b))
}

pub(crate) fn header_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

// ---- requests -----------------------------------------------------------------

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
        if out.len() >= MOST_IN_A_QUERY {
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

pub(crate) fn content_type_of(path: &Path) -> String {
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


// ---- what a server is set up with -----------------------------------------------------------------------------------------

pub(crate) struct Setup {
    /// What the scripts answer.
    pub(crate) routes: Vec<Pattern>,
    /// The routes with `WS`, by their place among the handlers.
    pub(crate) sockets: Vec<(usize, Pattern)>,
    pub(crate) mounts: Vec<Mount>,
    pub(crate) cors: Option<Cors>,
    /// Whether the scripts get what no route is there for.
    pub(crate) takes_all: bool,
    pub(crate) caps: Caps,
    /// How many web sockets there may be at the same time.
    pub(crate) connections: usize,
    /// How many bytes a body may have.
    pub(crate) body: usize,
}

struct Shared {
    server: i64,
    setup: Mutex<Setup>,
    office: Office,
    pending: Arc<AtomicUsize>,
    sockets: Arc<AtomicUsize>,
    /// Whether only this computer can reach it.
    is_local: bool,
    /// Who was refused a web socket, so that the terminal says it once for each.
    refused: Mutex<BTreeSet<String>>,
}

impl Shared {
    fn setup(&self) -> MutexGuard<'_, Setup> {
        self.setup.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A server that listens. It stops with this.
pub(crate) struct Listening {
    pub(crate) local: SocketAddr,
    shared: Arc<Shared>,
    /// Those who serve hear of it when this is dropped.
    _stop: watch::Sender<()>,
}

impl Listening {
    /// What came goes into the mailbox of `office`.
    pub(crate) fn start(server: i64, listener: std::net::TcpListener, setup: Setup, office: Office) -> std::io::Result<Self> {
        let network = crate::links::network()?;
        let local = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let listener = {
            let _inside = network.enter();
            TcpListener::from_std(listener)?
        };
        let shared = Arc::new(Shared {
            server,
            setup: Mutex::new(setup),
            office,
            pending: Arc::default(),
            sockets: Arc::default(),
            is_local: local.ip().is_loopback(),
            refused: Mutex::default(),
        });
        let (stop, stopped) = watch::channel(());
        network.spawn(accept(listener, shared.clone(), stopped));
        Ok(Self { local, shared, _stop: stop })
    }
    pub(crate) fn set_up<R>(&self, change: impl FnOnce(&mut Setup) -> R) -> R {
        change(&mut self.shared.setup())
    }
}

/// Counts something for as long as it is there.
struct Seat(Arc<AtomicUsize>);

impl Seat {
    /// `None` if all are taken.
    fn take(count: &Arc<AtomicUsize>, most: usize) -> Option<Self> {
        let taken = count.fetch_add(1, Ordering::Relaxed);
        let seat = Self(count.clone());
        (taken < most).then_some(seat)
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What somebody wants from the scripts.
pub(crate) struct Asked {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) segments: Vec<String>,
    pub(crate) query: Vec<(String, String)>,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
    pub(crate) remote: String,
    pub(crate) wants: Wanted,
}

pub(crate) enum Wanted {
    /// Whoever drops this answers with 500.
    Answer(Answer),
    /// A web socket is already on its way.
    Socket(Box<Socket>),
    /// It has what it wanted.
    Nothing,
}

pub(crate) struct Answer {
    to: oneshot::Sender<Reply>,
    _seat: Seat,
}

impl Answer {
    pub(crate) fn give(self, reply: Reply) {
        // The client may be gone, and that is no mistake of the server.
        let _ = self.to.send(reply);
    }
}

pub(crate) struct Socket {
    pub(crate) id: i64,
    pub(crate) link: Link,
    pub(crate) caps: Caps,
    pub(crate) address: String,
    /// Which handler it is for.
    pub(crate) handler: usize,
    pub(crate) params: Vec<(String, String)>,
}

// ---- on the thread of the network -----------------------------------------------------------------------------------------

type Out = UnsyncBoxBody<Bytes, std::io::Error>;

async fn accept(listener: TcpListener, shared: Arc<Shared>, mut stopped: watch::Receiver<()>) {
    loop {
        let client = tokio::select! {
            client = listener.accept() => client,
            _ = stopped.changed() => return,
        };
        match client {
            Ok((stream, remote)) => _ = tokio::spawn(serve(stream, remote, shared.clone(), stopped.clone())),
            // Too many files are open, for example. That passes.
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

async fn serve(stream: TcpStream, remote: SocketAddr, shared: Arc<Shared>, mut stopped: watch::Receiver<()>) {
    // A program that ends waits for the last answers.
    let _busy = shared.office.busy();
    let _ = stream.set_nodelay(true);
    let service = hyper::service::service_fn(move |request| {
        let shared = shared.clone();
        async move { Ok::<_, Infallible>(answer(&shared, request, remote).await) }
    });
    let mut http = hyper::server::conn::http1::Builder::new();
    // A client that says it sends no more still gets its answer.
    http.timer(TokioTimer::new()).header_read_timeout(PATIENCE).half_close(true);
    let connection = http.serve_connection(TokioIo::new(stream), service).with_upgrades();
    let mut connection = std::pin::pin!(connection);
    tokio::select! {
        _ = connection.as_mut() => return,
        _ = stopped.changed() => connection.as_mut().graceful_shutdown(),
    }
    let _ = timeout(PATIENCE, connection).await;
}

/// The response with its headers. Those that could spoil it are left out.
fn respond(reply: Reply, more: &[(String, String)]) -> Response<Out> {
    let Reply { status, headers, content } = reply;
    let (body, length) = match content {
        Content::Bytes(bytes) => (Full::new(Bytes::from(bytes)).map_err(|never| match never {}).boxed_unsync(), None),
        Content::File(file) => {
            let length = file.metadata().ok().map(|file| file.len());
            let parts = tokio_util::io::ReaderStream::with_capacity(tokio::fs::File::from_std(file), 64 << 10);
            (StreamBody::new(parts.map_ok(Frame::data)).boxed_unsync(), length)
        }
    };
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let length = length.map(|length| ("content-length".to_owned(), length.to_string()));
    for (name, value) in headers.iter().chain(more).chain(&length) {
        if let (Ok(name), Ok(value)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(value)) {
            response.headers_mut().append(name, value);
        }
    }
    response
}

fn refused(status: u16) -> Reply {
    let reason = StatusCode::from_u16(status).ok().and_then(|status| status.canonical_reason()).unwrap_or_default();
    Reply::text(status, format!("{status} {}", reason.to_ascii_lowercase()))
}

async fn answer(shared: &Shared, mut request: Request<Incoming>, remote: SocketAddr) -> Response<Out> {
    let method = request.method().as_str().to_ascii_uppercase();
    let raw_path = request.uri().path().to_owned();
    let segments: Vec<String> = raw_path.split('/').filter(|part| !part.is_empty()).map(|part| decoded(part, false)).collect();
    let path = decoded(&raw_path, false);
    let mut headers = Vec::new();
    for (name, value) in request.headers() {
        add_header(&mut headers, name.as_str(), &String::from_utf8_lossy(value.as_bytes()));
    }
    let query = parse_query(request.uri().query().unwrap_or_default());
    let asked = |wants, body| Asked { method: method.clone(), path: path.clone(), segments: segments.clone(), query, headers, body, remote: remote.to_string(), wants };

    let wants_socket = request.headers().get(UPGRADE).is_some_and(|to| to.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let socket = wants_socket.then(|| shared.setup().socket(&segments)).flatten();
    if let Some((handler, params)) = socket {
        return match shared.open(&mut request, &path) {
            Ok((response, socket, far)) => {
                let socket = Socket { handler, params, ..socket };
                // The scripts have to know of it before anything else of it reaches them.
                shared.tell(asked(Wanted::Socket(Box::new(socket)), Vec::new()));
                tokio::spawn(far);
                response
            }
            Err(reply) => respond(reply, &[]),
        };
    }

    let (cors, routed, mounts, takes_all, limit) = {
        let setup = shared.setup();
        let header = |name: &str| request.headers().get(name).and_then(|value| value.to_str().ok());
        let cors = setup.cors.as_ref().map(Cors::common).unwrap_or_default();
        if method == "OPTIONS"
            && let Some(policy) = &setup.cors
            && header("access-control-request-method").is_some()
        {
            let headers = policy.preflight(header("access-control-request-headers"));
            return respond(Reply { status: 204, headers, content: Content::Bytes(Vec::new()) }, &cors);
        }
        let routed = setup.routes.iter().any(|route| route.matches(&method, &segments).is_some());
        (cors, routed, setup.mounts.clone(), setup.takes_all, setup.body)
    };
    if !routed && matches!(method.as_str(), "GET" | "HEAD") && !mounts.is_empty() {
        let path = path.clone();
        // The disk may take its time.
        let found = tokio::task::spawn_blocking(move || static_reply(&mounts, &path)).await;
        if let Ok(Some(reply)) = found {
            return respond(reply, &cors);
        }
    }
    if !routed && !takes_all {
        return respond(refused(404), &cors);
    }
    let Some(seat) = Seat::take(&shared.pending, MOST_PENDING) else {
        return respond(refused(503), &cors);
    };
    let body = match timeout(PATIENCE, Limited::new(request.into_body(), limit).collect()).await {
        Ok(Ok(body)) => body.to_bytes().to_vec(),
        Ok(Err(why)) if why.is::<LengthLimitError>() => return respond(refused(413), &cors),
        Ok(Err(_)) => return respond(refused(400), &cors),
        Err(_) => return respond(refused(408), &cors),
    };
    let (to, comes) = oneshot::channel();
    shared.tell(asked(Wanted::Answer(Answer { to, _seat: seat }), body));
    respond(comes.await.unwrap_or_else(|_| Reply::text(500, "500 the server gave no answer")), &cors)
}

impl Setup {
    /// The handler for a web socket at this path, and what stands in it for its parameters.
    fn socket(&self, segments: &[String]) -> Option<(usize, Vec<(String, String)>)> {
        let fits = |(at, route): &(usize, Pattern)| Some((route.rank(), *at, route.matches("WS", segments)?));
        let (_, at, params) = self.sockets.iter().filter_map(fits).min_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)))?;
        Some((at, params))
    }
}

// ---- web sockets ----------------------------------------------------------------------------------------------------------

impl Shared {
    fn tell(&self, asked: Asked) {
        self.office.mailbox.put(self.server, News::Asked(Box::new(asked)));
    }

    /// Whether this one gets a web socket. Then the response that says so, the end for the scripts and the work of the other.
    fn open(&self, request: &mut Request<Incoming>, path: &str) -> std::result::Result<(Response<Out>, Socket, impl Future<Output = ()> + use<>), Reply> {
        let headers = request.headers();
        let text = |name: HeaderName| headers.get(name).and_then(|value| value.to_str().ok());
        if text(SEC_WEBSOCKET_VERSION) != Some("13") {
            let mut reply = refused(426);
            reply.headers.push(("sec-websocket-version".into(), "13".into()));
            return Err(reply);
        }
        let Some(key) = headers.get(SEC_WEBSOCKET_KEY) else { return Err(refused(400)) };
        let host = text(HOST).unwrap_or_default().to_ascii_lowercase();
        self.may_come(&host, text(ORIGIN))?;
        let (caps, connections) = {
            let setup = self.setup();
            (setup.caps, setup.connections)
        };
        let Some(seat) = Seat::take(&self.sockets, connections) else {
            return Err(Reply::text(503, format!("503 there are {connections} connections already")));
        };
        let empty = Full::new(Bytes::new()).map_err(|never| match never {}).boxed_unsync();
        let mut response = Response::new(empty);
        *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
        let protocol = text(SEC_WEBSOCKET_PROTOCOL).and_then(|all| all.split(',').next()).map(str::trim);
        let answers = [
            ("connection", Some("upgrade")),
            ("upgrade", Some("websocket")),
            (SEC_WEBSOCKET_ACCEPT.as_str(), Some(accept.as_str())),
            // A browser that names some goes away if the server takes none.
            (SEC_WEBSOCKET_PROTOCOL.as_str(), protocol),
        ];
        for (name, value) in answers {
            if let (Ok(name), Some(Ok(value))) = (HeaderName::from_bytes(name.as_bytes()), value.map(HeaderValue::from_str)) {
                response.headers_mut().insert(name, value);
            }
        }
        let id = next_id();
        let (link, far) = self.office.link(id, caps);
        let socket = Socket { id, link, caps, address: format!("ws://{host}{path}"), handler: 0, params: Vec::new() };
        let upgrade = hyper::upgrade::on(request);
        let work = async move {
            let _seat = seat;
            match upgrade.await {
                Ok(stream) => {
                    let stream = TokioIo::new(stream);
                    far.serve(WebSocketStream::from_raw_socket(stream, Role::Server, Some(config(&caps))).await).await;
                }
                Err(why) => far.tell(News::End(End::lost(format!("The connection broke: {why}")))),
            }
        };
        Ok((response, socket, work))
    }

    /// Any page in a browser can call a server on this computer, also one that is somebody else's. So a page only gets a web
    /// socket if it comes from this server, or if `server.cors` names it. What isn't a browser says nothing of a page.
    fn may_come(&self, host: &str, origin: Option<&str>) -> std::result::Result<(), Reply> {
        let allowed = self.setup().cors.as_ref().map(|cors| cors.origin.to_ascii_lowercase());
        let is_allowed = |page: &str| allowed.as_deref().is_some_and(|allowed| allowed == "*" || allowed == page);
        let refuse = |who: &str, line: &str| {
            let mut known = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
            if known.len() < 100 && known.insert(who.to_owned()) {
                eprintln!("{who} asked for a web socket and got none. `{line}` allows it");
            }
            Err(refused(403))
        };
        if let Some(origin) = origin.map(str::to_ascii_lowercase) {
            let place = origin.split_once("://").map_or("", |(_, place)| place);
            if (place.is_empty() || place != host) && !is_allowed(&origin) {
                return refuse(&format!("A page of {origin}"), &format!("server.cors(\"{origin}\")"));
            }
        }
        // A name of somebody else that leads here, so that their page looks like one of this server.
        if self.is_local && !is_name_of_this_computer(host) && !["http", "https"].iter().any(|scheme| is_allowed(&format!("{scheme}://{host}"))) {
            return refuse(&format!("A page under the name {host}"), &format!("server.cors(\"https://{host}\")"));
        }
        Ok(())
    }
}

fn is_name_of_this_computer(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => host,
    };
    let name = name.trim_start_matches('[').trim_end_matches(']');
    name == "localhost" || name.ends_with(".localhost") || name.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_somebody_else_gets_no_web_socket() {
        let shared = |cors: Option<&str>| {
            let cors = cors.map(|origin| Cors { origin: origin.into(), methods: String::new(), headers: None, expose: None, max_age: 0, credentials: false });
            let setup = Setup { routes: vec![], sockets: vec![], mounts: vec![], cors, takes_all: false, caps: Caps::default(), connections: 1, body: 0 };
            Shared {
                server: 1,
                setup: Mutex::new(setup),
                office: Office::default(),
                pending: Arc::default(),
                sockets: Arc::default(),
                is_local: true,
                refused: Mutex::default(),
            }
        };
        let own = shared(None);
        for (host, origin, comes) in [
            ("127.0.0.1:80", None, true),
            ("localhost:8080", Some("http://localhost:8080"), true),
            ("[::1]:8080", Some("http://[::1]:8080"), true),
            ("localhost:8080", Some("http://localhost:3000"), false),
            ("localhost:8080", Some("https://evil.example"), false),
            ("localhost:8080", Some("null"), false),
            ("evil.example:8080", Some("http://evil.example:8080"), false),
            ("evil.example", None, false),
        ] {
            assert_eq!(own.may_come(host, origin).is_ok(), comes, "{host} {origin:?}");
        }
        let open = shared(Some("https://app.example"));
        assert!(open.may_come("localhost:1", Some("https://app.example")).is_ok());
        assert!(open.may_come("app.example", Some("https://app.example")).is_ok());
        assert!(open.may_come("localhost:1", Some("https://evil.example")).is_err());
        assert!(shared(Some("*")).may_come("evil.example", Some("https://evil.example")).is_ok());
    }

    #[test]
    fn a_seat_is_free_again() {
        let count = Arc::<AtomicUsize>::default();
        let first = Seat::take(&count, 1);
        assert!(first.is_some() && Seat::take(&count, 1).is_none());
        drop(first);
        assert!(Seat::take(&count, 1).is_some());
    }
}
