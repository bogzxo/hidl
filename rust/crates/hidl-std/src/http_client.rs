//! `std.http` client functions, built on `ureq` with `rustls`.
//!
//! An HTTP error status is a normal response (`ok` is false); only transport
//! failures fail the call. Response bodies are bounded by `limits().io_bytes`.
use crate::support::*;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;
use ureq::http;

use crate::beside::wait_for;
use crate::net::{CONNECT_TIMEOUT, IO_TIMEOUT, duration_ms};

struct Call {
    method: http::Method,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    /// Limit on the whole call, only when the script asks for one.
    timeout: Option<Duration>,
    follow_redirects: bool,
}

impl Call {
    fn new(method: http::Method, url: &str, headers: Vec<(String, String)>) -> Self {
        Self {
            method,
            url: url.to_owned(),
            headers,
            body: None,
            timeout: None,
            follow_redirects: true,
        }
    }

    /// Set `content-type` unless the script already did.
    fn default_type(&mut self, content_type: &str) {
        if !self
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        {
            self.headers
                .push(("content-type".to_owned(), content_type.to_owned()));
        }
    }
}

fn build_agent(timeout: Option<Duration>, follow_redirects: bool) -> ureq::Agent {
    let io = timeout.unwrap_or(IO_TIMEOUT);
    let connect = timeout.map_or(CONNECT_TIMEOUT, |t| t.min(CONNECT_TIMEOUT));
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .max_redirects(if follow_redirects { 10 } else { 0 })
        .timeout_global(timeout)
        .timeout_resolve(Some(connect))
        .timeout_connect(Some(connect))
        .timeout_recv_response(Some(io))
        .timeout_per_read(Some(io))
        .timeout_per_write(Some(io))
        .build()
        .new_agent()
}

thread_local! {
    /// Shared by calls with default options, so connections are reused.
    static AGENT: ureq::Agent = build_agent(None, true);
}

/// A call that only has to be sent, on whichever thread.
struct Ready {
    agent: ureq::Agent,
    request: http::Request<Option<Vec<u8>>>,
}

fn ready(context: &str, call: Call) -> Result<Ready> {
    let scheme_ok = ["http://", "https://"].iter().any(|scheme| {
        call.url
            .get(..scheme.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
    });
    if !scheme_ok {
        return Err(fail(context, "the URL must start with http:// or https://"));
    }
    let agent = if call.timeout.is_none() && call.follow_redirects {
        AGENT.with(Clone::clone)
    } else {
        build_agent(call.timeout, call.follow_redirects)
    };
    let mut builder = http::Request::builder()
        .method(call.method)
        .uri(call.url.as_str());
    for (name, value) in &call.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let request = builder.body(call.body).map_err(|e| fail(context, e))?;
    Ok(Ready { agent, request })
}

fn send(context: &str, Ready { agent, request }: Ready) -> Result<http::Response<ureq::Body>> {
    let (parts, body) = request.into_parts();
    let sent = match body {
        Some(body) => agent.run(http::Request::from_parts(parts, body)),
        None => agent.run(http::Request::from_parts(parts, ())),
    };
    sent.map_err(|e| fail(context, e))
}

// ---- responses ----------------------------------------------------------------

/// Add a header to an ordered list, joining repeated names with `, `.
pub(crate) fn add_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    let name = name.to_ascii_lowercase();
    match headers.iter_mut().find(|(n, _)| *n == name) {
        Some((_, existing)) => {
            existing.push_str(if name == "cookie" { "; " } else { ", " });
            existing.push_str(value);
        }
        None => headers.push((name, value.to_owned())),
    }
}

/// An ordered map of text to text.
pub(crate) fn text_map(h: &mut Heap, entries: Vec<(String, String)>) -> Result<V> {
    let mut out = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        out.push((key, string(value)?));
    }
    map_of(h, out)
}

/// The body as text (invalid UTF-8 replaced), or an empty one if it is longer than a text may be.
pub(crate) fn lossy_text(data: &[u8]) -> V {
    let fits = data.len() <= limits().text_bytes;
    let text = fits.then(|| string(String::from_utf8_lossy(data).into_owned()).ok());
    text.flatten().unwrap_or_else(|| V::Text("".into()))
}

struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn read(context: &str, mut response: http::Response<ureq::Body>) -> Result<Answer> {
    let status = response.status().as_u16();
    let mut headers = Vec::new();
    for (name, value) in response.headers().iter() {
        add_header(
            &mut headers,
            name.as_str(),
            &String::from_utf8_lossy(value.as_bytes()),
        );
    }
    // Bounded here, after decompression, so a small gzip body cannot expand
    // without limit.
    let limit = limits().io_bytes;
    let mut body = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut body)
        .map_err(|e| fail(context, e))?;
    if body.len() > limit {
        return Err(fail(context, "the response body exceeds the I/O limit"));
    }
    Ok(Answer { status, headers, body })
}

fn response(h: &mut Heap, Answer { status, headers, body }: Answer) -> Result<V> {
    let headers = text_map(h, headers)?;
    let as_text = lossy_text(&body);
    let data = buffer(h, body)?;
    let object = object_of(
        h,
        vec![
            ("status", V::Int(i64::from(status))),
            ("ok", V::Bool((200..300).contains(&status))),
            ("headers", headers),
            ("body", as_text),
            ("bytes", data),
        ],
    )?;
    bind_method(h, &object, "json", "core.http.response_json")?;
    Ok(object)
}

fn perform(h: &mut Heap, context: &'static str, call: Call) -> Result<V> {
    let ready = ready(context, call)?;
    wait_for(h, context, move || read(context, send(context, ready)?), response)
}

// ---- functions ----------------------------------------------------------------

/// The optional headers argument at index `i`.
fn headers_arg(h: &Heap, a: &[V], i: usize) -> Result<Vec<(String, String)>> {
    match a.get(i) {
        Some(value) => text_pairs(h, value),
        None => Ok(Vec::new()),
    }
}

fn plain(h: &mut Heap, a: &[V], method: http::Method, context: &'static str) -> Result<V> {
    arity(a, 1, 2)?;
    let call = Call::new(method, text(a, 0)?, headers_arg(h, a, 1)?);
    perform(h, context, call)
}

fn get(h: &mut Heap, a: &[V]) -> Result<V> {
    plain(h, a, http::Method::GET, "http.get")
}

fn delete(h: &mut Heap, a: &[V]) -> Result<V> {
    plain(h, a, http::Method::DELETE, "http.delete")
}

fn head(h: &mut Heap, a: &[V]) -> Result<V> {
    plain(h, a, http::Method::HEAD, "http.head")
}

fn with_body(h: &mut Heap, a: &[V], method: http::Method, context: &'static str) -> Result<V> {
    arity(a, 2, 3)?;
    let mut call = Call::new(method, text(a, 0)?, headers_arg(h, a, 2)?);
    let (body, content_type) = match a.get(1) {
        Some(V::Null) => (Vec::new(), None),
        Some(V::Text(_)) => (bytes(h, a, 1)?, Some("text/plain; charset=utf-8")),
        _ => (bytes(h, a, 1)?, Some("application/octet-stream")),
    };
    if let Some(content_type) = content_type {
        call.default_type(content_type);
    }
    call.body = Some(body);
    perform(h, context, call)
}

fn post(h: &mut Heap, a: &[V]) -> Result<V> {
    with_body(h, a, http::Method::POST, "http.post")
}

fn put(h: &mut Heap, a: &[V]) -> Result<V> {
    with_body(h, a, http::Method::PUT, "http.put")
}

fn patch(h: &mut Heap, a: &[V]) -> Result<V> {
    with_body(h, a, http::Method::PATCH, "http.patch")
}

fn with_json(h: &mut Heap, a: &[V], method: http::Method, context: &'static str) -> Result<V> {
    arity(a, 2, 3)?;
    let mut call = Call::new(method, text(a, 0)?, headers_arg(h, a, 2)?);
    let value = a.get(1).ok_or_else(|| fail(context, "missing value"))?;
    call.body = Some(crate::json::to_json(h, value, false)?.into_bytes());
    call.default_type("application/json");
    perform(h, context, call)
}

fn post_json(h: &mut Heap, a: &[V]) -> Result<V> {
    with_json(h, a, http::Method::POST, "http.post_json")
}

fn put_json(h: &mut Heap, a: &[V]) -> Result<V> {
    with_json(h, a, http::Method::PUT, "http.put_json")
}

fn request(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.request";
    let mut method = None;
    let mut url = None;
    let mut headers = Vec::new();
    let mut body = None;
    let mut json = None;
    let mut timeout = None;
    let mut follow_redirects = true;
    for (key, value) in pairs(h, &a[0])? {
        if value == V::Null {
            continue;
        }
        match (key.as_str(), &value) {
            ("method", V::Text(s)) => method = Some(s.as_str().to_ascii_uppercase()),
            ("url", V::Text(s)) => url = Some(s.as_str().to_owned()),
            ("headers", _) => headers = text_pairs(h, &value)?,
            ("body", _) => body = Some(bytes(h, std::slice::from_ref(&value), 0)?),
            ("json", _) => json = Some(crate::json::to_json(h, &value, false)?),
            ("timeout_ms", V::Int(ms)) => {
                timeout = Some(duration_ms(Some(*ms), IO_TIMEOUT, CTX)?);
            }
            ("follow_redirects", V::Bool(follow)) => follow_redirects = *follow,
            _ => return Err(fail(CTX, format!("unknown or mistyped option '{key}'"))),
        }
    }
    let url = url.ok_or_else(|| fail(CTX, "missing option 'url'"))?;
    if body.is_some() && json.is_some() {
        return Err(fail(CTX, "give either 'body' or 'json', not both"));
    }
    let method = method.unwrap_or_else(|| {
        if body.is_some() || json.is_some() {
            "POST".to_owned()
        } else {
            "GET".to_owned()
        }
    });
    let method = http::Method::from_bytes(method.as_bytes()).map_err(|e| fail(CTX, e))?;
    let mut call = Call::new(method, &url, headers);
    call.timeout = timeout;
    call.follow_redirects = follow_redirects;
    if let Some(json) = json {
        call.body = Some(json.into_bytes());
        call.default_type("application/json");
    } else {
        call.body = body;
    }
    // ureq requires a body for these methods, if only an empty one.
    if call.body.is_none() && matches!(call.method.as_str(), "POST" | "PUT" | "PATCH") {
        call.body = Some(Vec::new());
    }
    perform(h, CTX, call)
}

struct Saved {
    status: u16,
    ok: bool,
    bytes: u64,
    path: String,
}

fn download(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "http.download";
    let ready = ready(CTX, Call::new(http::Method::GET, text(a, 0)?, Vec::new()))?;
    let path = text(a, 1)?.to_owned();
    wait_for(h, CTX, move || save(CTX, ready, path), saved)
}

fn save(context: &str, ready: Ready, destination: String) -> Result<Saved> {
    let mut response = send(context, ready)?;
    let status = response.status().as_u16();
    let ok = (200..300).contains(&status);
    let mut written = 0u64;
    if ok {
        let path = Path::new(&destination);
        let folder = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        // Removed on drop unless it is renamed into place.
        let mut file = tempfile::NamedTempFile::new_in(folder).map_err(|e| fail(context, e))?;
        let limit = limits().io_bytes as u64;
        let mut source = response
            .body_mut()
            .as_reader()
            .take(limit.saturating_add(1));
        written = std::io::copy(&mut source, file.as_file_mut()).map_err(|e| fail(context, e))?;
        if written > limit {
            return Err(fail(context, "the response body exceeds the I/O limit"));
        }
        file.as_file_mut().flush().map_err(|e| fail(context, e))?;
        file.persist(path).map_err(|e| fail(context, e.error))?;
    }
    Ok(Saved { status, ok, bytes: written, path: destination })
}

fn saved(h: &mut Heap, Saved { status, ok, bytes, path }: Saved) -> Result<V> {
    let path = string(path)?;
    object_of(
        h,
        vec![
            ("status", V::Int(i64::from(status))),
            ("ok", V::Bool(ok)),
            ("bytes", V::Int(i64::try_from(bytes).unwrap_or(i64::MAX))),
            ("path", path),
        ],
    )
}

// ---- tables -------------------------------------------------------------------

const FUNCTIONS: &[Export] = &[
    export_opt!("http.get"(url: "text", headers: "map?") -> "HttpResponse" => get),
    export_opt!("http.delete"(url: "text", headers: "map?") -> "HttpResponse" => delete),
    export_opt!("http.head"(url: "text", headers: "map?") -> "HttpResponse" => head),
    export_opt!("http.post"(url: "text", body: "dynamic", headers: "map?") -> "HttpResponse" => post),
    export_opt!("http.put"(url: "text", body: "dynamic", headers: "map?") -> "HttpResponse" => put),
    export_opt!("http.patch"(url: "text", body: "dynamic", headers: "map?") -> "HttpResponse" => patch),
    export_opt!("http.post_json"(url: "text", value: "dynamic", headers: "map?") -> "HttpResponse" => post_json),
    export_opt!("http.put_json"(url: "text", value: "dynamic", headers: "map?") -> "HttpResponse" => put_json),
    export!("http.request"(options: "map") -> "HttpResponse" => request),
];

const FILE_FUNCTIONS: &[Export] = &[
    export!("http.download"(url: "text", dest_path: "text") -> "HttpDownload" => download),
];

pub(crate) const GROUPS: &[Group] = &[
    (&[Capability::Net], FUNCTIONS),
    (&[Capability::Net, Capability::Fs], FILE_FUNCTIONS),
];

pub(crate) const DOCS: &[Doc] = &[
    ("http.get", "Send a GET request."),
    ("http.delete", "Send a DELETE request."),
    ("http.head", "Send a HEAD request."),
    ("http.post", "Send a POST request with a text or byte body."),
    ("http.put", "Send a PUT request with a text or byte body."),
    ("http.patch", "Send a PATCH request with a text or byte body."),
    ("http.post_json", "POST a value as JSON."),
    ("http.put_json", "PUT a value as JSON."),
    ("http.request", "Send a request described by { method, url, headers, body, json, timeout_ms, follow_redirects }."),
    ("http.download", "Save the body of a successful GET to a file, replacing it atomically."),
];
