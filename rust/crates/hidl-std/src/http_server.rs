//! `std.http` server, what scripts see of it. [`server`](crate::server) does the work on the thread of the network.
//!
//! Two modes. A script either polls (`http.listen`, `next_request`, `respond`) or registers handlers (`http.serve`). The
//! handlers run in [`deliver`], each as a task of its own, so they may wait, and [`run_event_loop`] keeps a program going
//! after its entry function returns. Static files and CORS pre-flight requests are answered without reaching the script.
use crate::support::*;
use hidl_runtime::vm::Status;
use hidl_runtime::{Closure, Root, TaskId, Trap, Vm};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::http_client::{lossy_text, text_map};
use crate::links::Caps;
use crate::net::{IO_TIMEOUT, bind_tcp, duration_ms};
use crate::server::{Answer, Asked, Content, Cors, Listening, Mount, Pattern, Reply, Setup, Wanted, content_type_of, header_name_ok, header_value_ok};

const KIND: &str = "HttpServer";
/// How many web sockets a server has at the same time, unless `socket_limits` says something else.
const CONNECTIONS: usize = 256;
/// The method of a route for web sockets.
const SOCKET: &str = "WS";
/// Collect between requests once the heap has grown past this.
const COLLECT_ABOVE: usize = 16 << 20;

// ---- routes -------------------------------------------------------------------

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

struct Server {
    listening: Listening,
    routes: Vec<Route>,
    serving: Option<Serving>,
    /// What came and no script has seen yet.
    asked: VecDeque<Asked>,
}

/// A request the script has and has not answered. Dropping one answers 500.
struct Pending {
    server: i64,
    answer: Answer,
}

/// A handler that runs or waits.
struct Running {
    task: TaskId,
    /// The number of its request, or nothing for a web socket.
    request: Option<i64>,
    /// It shows which machine the task belongs to.
    closure: Root<Closure>,
}

thread_local! {
    static SERVERS: RefCell<Table<Server>> = const { RefCell::new(Table::new()) };
    static PENDING: RefCell<BTreeMap<i64, Pending>> = const { RefCell::new(BTreeMap::new()) };
    static RUNNING: RefCell<Vec<Running>> = const { RefCell::new(Vec::new()) };
    /// The request whose handler is just being called and has no task yet.
    static BEGINS: Cell<Option<i64>> = const { Cell::new(None) };
    /// Paths issued by `http.file_response`. A response may only send these, so a
    /// script cannot read files by building a response object itself.
    static FILES: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

// ---- requests -----------------------------------------------------------------

/// Build the request object. One that wants an answer is held until it has it.
fn admit(
    h: &mut Heap,
    server: i64,
    asked: Asked,
    params: Vec<(String, String)>,
    route: Option<String>,
) -> (i64, Result<V>) {
    let id = next_id();
    let Asked { method, path, query, headers, body, remote, wants, segments: _ } = asked;
    if let Wanted::Answer(answer) = wants {
        PENDING.with(|p| p.borrow_mut().insert(id, Pending { server, answer }));
    }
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
    let id = next_id();
    let own = |handler: &&Handler| handler.pattern.method() != SOCKET;
    let handlers = serving.as_ref().map_or(&[][..], |serving| &serving.handlers);
    let sockets = handlers.iter().enumerate().filter(|(_, handler)| !own(handler));
    let setup = Setup {
        routes: handlers.iter().filter(own).map(|handler| handler.pattern.clone()).collect(),
        sockets: sockets.map(|(at, handler)| (at, handler.pattern.clone())).collect(),
        mounts: Vec::new(),
        cors: None,
        takes_all: serving.as_ref().is_none_or(|serving| serving.fallback.is_some()),
        caps: Caps::default(),
        connections: CONNECTIONS,
        body: limits().io_bytes,
    };
    let listening = Listening::start(id, listener, setup, crate::ws::office()).map_err(|e| fail(context, e))?;
    let local = listening.local;
    let mut reachable = local;
    if reachable.ip().is_unspecified() {
        reachable.set_ip(loopback(local));
    }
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
    let server = Server { listening, routes: Vec::new(), serving, asked: VecDeque::new() };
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

/// Close one server. Its unanswered requests get 500, except those whose handler is running, which are still answered with
/// what that gives. Its web sockets hear a goodbye.
fn shut(id: i64) {
    let Some(server) = SERVERS.with(|t| t.borrow_mut().remove(id)) else {
        return;
    };
    let runs = RUNNING.with(|all| all.borrow().iter().filter_map(|one| one.request).collect::<Vec<i64>>());
    let runs: BTreeSet<i64> = runs.into_iter().chain(BEGINS.get()).collect();
    let abandoned: Vec<Pending> = PENDING.with(|p| {
        let mut pending = p.borrow_mut();
        let of_this = pending.iter().filter(|(request, p)| p.server == id && !runs.contains(request));
        let ids: Vec<i64> = of_this.map(|(&request, _)| request).collect();
        ids.iter().filter_map(|i| pending.remove(i)).collect()
    });
    let unseen = server.asked.into_iter().filter_map(|asked| match asked.wants {
        Wanted::Answer(answer) => Some(answer),
        Wanted::Socket(_) | Wanted::Nothing => None,
    });
    for answer in abandoned.into_iter().map(|pending| pending.answer).chain(unseen) {
        answer.give(Reply::text(500, "500 the server closed"));
    }
    crate::ws::close_server(id);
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
    if pattern.method() == SOCKET {
        return Err(fail(CTX, "web sockets need `http.serve`, with a route such as `\"WS /chat\": socket => chat(socket)`"));
    }
    with_server(h, &a[0], CTX, |_, server| {
        server.listening.set_up(|setup| setup.routes.push(pattern.clone()));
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
        server.listening.set_up(|setup| setup.mounts.push(Mount { prefix, folder }));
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
        server.listening.set_up(|setup| setup.cors = Some(cors));
        Ok(())
    })?;
    Ok(V::Null)
}

fn server_socket_limits(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.server_socket_limits";
    let mut given = BTreeMap::new();
    for (key, value) in pairs(h, &a[1])? {
        let V::Int(most) = value else { return Err(fail(CTX, format!("'{key}' must be an int"))) };
        let most = usize::try_from(most).ok().filter(|&most| most > 0);
        given.insert(key.clone(), most.ok_or_else(|| fail(CTX, format!("'{key}' must be more than 0")))?);
    }
    with_server(h, &a[0], CTX, |_, server| {
        server.listening.set_up(|setup| {
            for (key, most) in given {
                match key.as_str() {
                    "connections" => setup.connections = most,
                    "message_bytes" => setup.caps.message = most,
                    "waiting_bytes" => setup.caps.each = most,
                    "all_waiting_bytes" => setup.caps.all = most,
                    _ => return Err(fail(CTX, format!("unknown option '{key}'"))),
                }
            }
            Ok(())
        })
    })?;
    Ok(V::Null)
}

fn server_next_request(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.server_next_request";
    let wait = match int(a, 1)? {
        0 => Duration::ZERO,
        ms => duration_ms(Some(ms), IO_TIMEOUT, CTX)?,
    };
    let until = Instant::now() + wait;
    let found = loop {
        crate::ws::sort();
        let found = with_server(h, &a[0], CTX, |id, server| {
            let Some(asked) = server.asked.pop_front() else {
                return Ok(None);
            };
            let matched = server
                .routes
                .iter()
                .filter_map(|route| {
                    let params = route.pattern.matches(&asked.method, &asked.segments)?;
                    Some((route, params))
                })
                .min_by_key(|(route, _)| route.pattern.rank());
            let (name, params) = match matched {
                Some((route, params)) => (Some(route.name.clone()), params),
                None => (None, Vec::new()),
            };
            Ok(Some((id, asked, params, name)))
        })?;
        let left = until.saturating_duration_since(Instant::now());
        if found.is_some() || left.is_zero() {
            break found;
        }
        crate::ws::rest(left);
    };
    let Some((server, asked, params, name)) = found else {
        return Ok(V::Null);
    };
    let (request, value) = admit(h, server, asked, params, name);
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
    pending.answer.give(reply);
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

/// Keeps what somebody wants until its server is looked at.
pub(crate) fn arrive(server: i64, asked: Asked) {
    SERVERS.with(|t| {
        if let Some(server) = t.borrow_mut().get_mut(server) {
            server.asked.push_back(asked);
        }
    });
}

/// Whether the client with this number for the network waits for the handler of its web socket.
pub(crate) fn is_asked_by(number: i64) -> bool {
    let is_it = |asked: &Asked| matches!(&asked.wants, Wanted::Socket(socket) if socket.id == number);
    SERVERS.with(|t| t.borrow().values().any(|server| server.asked.iter().any(is_it)))
}

/// A request matched to the closure that handles it.
struct Job {
    server: i64,
    asked: Asked,
    closure: Root<Closure>,
    params: Vec<(String, String)>,
    /// What stands in front of the handler, such as `GET /`.
    route: Option<String>,
}

/// The servers of this thread whose handlers live in `vm`.
fn serving_ids(vm: &Vm) -> Vec<i64> {
    SERVERS.with(|t| {
        let mut table = t.borrow_mut();
        let mut ids = table.ids();
        ids.retain(|&id| {
            let serving = table.get_mut(id).and_then(|server| server.serving.as_ref());
            serving.is_some_and(|serving| serving.owned_by(vm.heap()))
        });
        ids
    })
}

/// The next request of a server.
fn take_job(id: i64) -> Option<Job> {
    SERVERS.with(|t| {
        let mut table = t.borrow_mut();
        let server = table.get_mut(id)?;
        loop {
            let asked = server.asked.pop_front()?;
            let serving = server.serving.as_ref()?;
            let handlers = serving.handlers.iter();
            let found = match &asked.wants {
                Wanted::Socket(socket) => serving.handlers.get(socket.handler).map(|handler| (handler, socket.params.clone())),
                Wanted::Nothing => None,
                Wanted::Answer(_) => handlers
                    .filter_map(|handler| Some((handler, handler.pattern.matches(&asked.method, &asked.segments)?)))
                    .min_by_key(|(handler, _)| handler.pattern.rank()),
            };
            let (closure, params, route) = match (found, &serving.fallback) {
                (Some((handler, params)), _) => (handler.closure.clone(), params, Some(handler.key.clone())),
                (None, Some(closure)) => (closure.clone(), Vec::new(), None),
                (None, None) => continue,
            };
            return Some(Job { server: id, asked, closure, params, route });
        }
    })
}

/// Starts the handlers for what came, and answers those who are through. Whether there was anything.
pub(crate) fn deliver(vm: &mut Vm) -> std::result::Result<bool, Trap> {
    let mut any = finish(vm);
    for id in serving_ids(vm) {
        while let Some(job) = take_job(id) {
            any = true;
            start(vm, job);
            finish(vm);
            // A mistake stops the machine where somebody may want to look at it, and so does a debugger.
            vm.is_ready()?;
        }
    }
    Ok(any)
}

/// Calls the handler as a task of its own.
fn start(vm: &mut Vm, mut job: Job) {
    let name = job.route.clone().unwrap_or_else(|| format!("{} {}", job.asked.method, job.asked.path));
    let socket = match &mut job.asked.wants {
        Wanted::Socket(_) => {
            let wants = std::mem::replace(&mut job.asked.wants, Wanted::Nothing);
            let Wanted::Socket(socket) = wants else { return };
            Some(socket)
        }
        _ => None,
    };
    let (id, request) = admit(vm.heap_mut(), job.server, job.asked, job.params, job.route);
    let request = match request {
        Ok(request) => request,
        Err(why) => return fail_request(id, &reason(&why)),
    };
    BEGINS.set(Some(id));
    let started = match socket {
        None => vm.start(&name, job.closure.handle(), &[request]).map(|task| (task, Some(id))),
        Some(socket) => crate::ws::greet(vm, job.server, *socket, job.closure.handle(), request, &name).map(|task| (task, None)),
    };
    BEGINS.set(None);
    match started {
        Ok((task, request)) => RUNNING.with(|all| all.borrow_mut().push(Running { task, request, closure: job.closure })),
        Err(why) => fail_request(id, &why),
    }
}

fn reason(why: &Error) -> String {
    match why {
        Error::Failed(message) => message.clone(),
        other => format!("{other:?}"),
    }
}

fn fail_request(id: i64, why: &str) {
    if let Some(pending) = PENDING.with(|p| p.borrow_mut().remove(&id)) {
        pending.answer.give(Reply::text(500, format!("500 internal server error: {why}")));
    }
}

/// Answers with what the handlers gave that are through. Whether there was one.
fn finish(vm: &mut Vm) -> bool {
    let mut all = RUNNING.with(RefCell::take);
    let before = all.len();
    all.retain(|one| {
        if vm.heap().closure(one.closure.handle()).is_err() {
            // Of another machine on this thread, or of one that is gone.
            return true;
        }
        let Some(given) = vm.take_started(one.task) else { return true };
        // A web socket has said goodbye already, and a handler may have answered through `req.respond`.
        let Some(id) = one.request else { return false };
        let reply = match given {
            Ok(value) => outgoing(vm.heap(), &value, "http.serve").map_err(|why| reason(&why)),
            Err(why) => Err(why.text),
        };
        match (reply, PENDING.with(|p| p.borrow_mut().remove(&id))) {
            (Ok(reply), Some(pending)) => pending.answer.give(reply),
            (Err(why), Some(pending)) => pending.answer.give(Reply::text(500, format!("500 internal server error: {why}"))),
            (_, None) => {}
        }
        false
    });
    let any = all.len() < before;
    RUNNING.with(|running| running.borrow_mut().extend(all));
    any
}

/// Whether `vm` has a server with handlers, or one that still works on an answer although its server is closed.
pub(crate) fn is_serving(vm: &Vm) -> bool {
    let owes = |one: &Running| {
        let is_open = one.request.is_some_and(|id| PENDING.with(|p| p.borrow().contains_key(&id)));
        is_open && vm.heap().closure(one.closure.handle()).is_ok()
    };
    !serving_ids(vm).is_empty() || RUNNING.with(|all| all.borrow().iter().any(owes))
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
    if !is_serving(vm) {
        return Ok(());
    }
    let mut collected_at = 0;
    let mut since = Instant::now();
    while is_serving(vm) && !vm.cancellation().is_cancelled() {
        if vm.status() != Status::Ready {
            return Err("the VM is paused, so its web servers cannot run".to_owned());
        }
        crate::rest(vm);
        if let Err(trap) = vm.go_on_unhosted(&mut since)
            && !vm.fail_started()
        {
            return Err(trap.to_string());
        }
        // Large requests can fill the heap long before the allocation count makes a collection due.
        let used = vm.heap().used_bytes();
        if used > COLLECT_ABOVE && used / 2 > collected_at {
            let interval = vm.heap().gc_interval();
            vm.heap_mut().set_gc_interval(std::num::NonZeroU64::MIN);
            let finished = vm.finish_tick();
            vm.heap_mut().set_gc_interval(interval);
            finished.map_err(|e| e.to_string())?;
            collected_at = vm.heap().used_bytes();
        } else {
            vm.finish_tick().map_err(|e| e.to_string())?;
        }
        between(vm);
    }
    // The last answers are on their way.
    crate::ws::settle();
    Ok(())
}

// ---- tables -------------------------------------------------------------------

const METHODS: &[(&str, &str)] = &[
    ("route", "core.http.server_route"),
    ("static_dir", "core.http.server_static_dir"),
    ("cors", "core.http.server_cors"),
    ("socket_limits", "core.http.server_socket_limits"),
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
    export!("http.server_socket_limits"(server: "HttpServer", options: "map") -> "unit" => server_socket_limits),
    export!("http.server_next_request"(server: "HttpServer", timeout_ms: "int") -> "HttpRequest?" => server_next_request),
    export!("http.server_respond"(server: "HttpServer", request_id: "int", response: "dynamic") -> "unit" => server_respond),
    export!("http.server_pending"(server: "HttpServer") -> "int" => server_pending),
    export!("http.server_close"(server: "HttpServer") -> "unit" => server_close),
    export!("http.request_respond"(request: "HttpRequest", response: "dynamic") -> "unit" => request_respond),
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
    ("http.serve", "Start a web server with a function for each route. The functions run while `main` waits and after it is through, and may wait themselves."),
    ("http.stop_all", "Close every web server of this thread."),
    ("http.server_route", "Name a method and pattern; requests carry the name and parameters."),
    ("http.server_static_dir", "Serve the files of a directory below a URL prefix."),
    ("http.server_cors", "Allow cross-origin requests and answer pre-flight requests."),
    ("http.server_socket_limits", "How many web sockets there may be, and how much may wait at them. Takes `connections`, `message_bytes`, `waiting_bytes` and `all_waiting_bytes`."),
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
