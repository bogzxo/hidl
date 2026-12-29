use super::*;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Write};
use std::collections::VecDeque;
use std::net::{SocketAddr, TcpListener};
use std::sync::Mutex;
use std::sync::mpsc::{TryRecvError, sync_channel};
use stops::Port;
const MAX: usize = 1 << 20;

pub(super) fn read_packet(input: &mut impl BufRead) -> io::Result<Option<Json>> {
    let mut remaining = 8192;
    let mut size = None;
    loop {
        let mut line = String::new();
        let n = input.take(remaining).read_line(&mut line)?;
        if n == 0 && remaining == 8192 {
            return Ok(None);
        }
        remaining -= n as u64;
        if remaining == 0 || !line.ends_with("\r\n") {
            return Err(Error::new(ErrorKind::InvalidData, "invalid DAP headers"));
        }
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').ok_or(ErrorKind::InvalidData)?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if size.is_some() {
                return Err(ErrorKind::InvalidData.into());
            }
            size = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| ErrorKind::InvalidData)?,
            );
        }
    }
    let n = size
        .filter(|&n| n > 0 && n <= MAX)
        .ok_or(ErrorKind::InvalidData)?;
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    let packet: Json = serde_json::from_slice(&bytes)?;
    if packet["type"] != "request"
        || packet["seq"].as_u64().is_none()
        || !packet["command"].is_string()
    {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Some(packet))
}
pub(super) fn send(output: &mut impl Write, seq: &mut u64, mut message: Json) -> io::Result<()> {
    *seq += 1;
    message["seq"] = json!(*seq);
    let bytes = serde_json::to_vec(&message)?;
    if bytes.len() > MAX {
        return Err(ErrorKind::InvalidData.into());
    }
    write!(output, "Content-Length: {}\r\n\r\n", bytes.len())?;
    output.write_all(&bytes)?;
    output.flush()
}

impl Port {
    /// Send one message. After an error nothing more goes out, and the session
    /// ends with it.
    pub(super) fn send(&mut self, message: Json) {
        if self.failed.is_none() {
            self.failed = send(&mut self.output, &mut self.seq, message).err();
        }
    }
    fn respond(&mut self, req: &Json, body: Result<Json>) {
        self.send(response(req, body));
    }
    fn event(&mut self, name: &str, body: Json) {
        self.send(json!({"type":"event","event":name,"body":body}));
    }
}
pub(super) fn response(req: &Json, body: Result<Json>) -> Json {
    let mut res = json!({"type":"response","request_seq":req["seq"],"command":req["command"],"success":true});
    match body {
        Ok(body) => res["body"] = body,
        Err(e) => {
            res["success"] = json!(false);
            res["message"] = json!(e)
        }
    }
    res
}

impl Adapter {
    /// Answer a request. The second value says that the session is over.
    pub(super) fn process(&mut self, req: &Json) -> (Json, bool) {
        let cmd = req["command"].as_str().unwrap_or_default();
        let res = response(req, self.request(cmd, &req["arguments"]));
        (res, cmd == "disconnect")
    }
}

/// One fixed, host-selected debuggee. DAP clients cannot launch executables
/// or ask the adapter to read arbitrary source paths: `program` in the
/// launch request is ignored.
pub fn serve_dap_io(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    target: Target,
) -> io::Result<()> {
    serve_dap_launch(input, output, Box::new(super::launch::Fixed(Some(target))))
}

/// Requests that arrive before `launch` has built the debuggee.
#[derive(Default)]
struct Pending {
    /// Last `setBreakpoints` per source, with the IDs already reported.
    breakpoints: Vec<(String, Json, Vec<usize>)>,
    /// The same of `setFunctionBreakpoints`.
    functions: Option<(Json, Vec<usize>)>,
    /// The errors to stop at, if that was said already.
    errors: Option<Errors>,
    configured: bool,
    next: usize,
}

/// Serve one DAP session on a stream, building the debuggee with
/// `launcher` when `launch` (or `attach`) arrives. Breakpoints and
/// `configurationDone` sent earlier are kept and applied after the
/// program compiles; resolved breakpoints are reported with `breakpoint`
/// events under the IDs first returned. A failed launch (for example a
/// compile error) is a failed `launch` response with the diagnostics, and
/// the session stays open for another `launch` or `disconnect`.
pub fn serve_dap_launch(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    launcher: Box<dyn Launch>,
) -> io::Result<()> {
    if cfg!(target_arch = "wasm32") {
        return Err(ErrorKind::Unsupported.into());
    }
    let (tx, rx) = sync_channel(8);
    // A request interrupts a run wherever that is, also in compiled code.
    let attention = Arc::new(AtomicBool::new(false));
    let interrupt = attention.clone();
    std::thread::spawn(move || {
        let mut input = BufReader::new(input);
        loop {
            let (message, more) = match read_packet(&mut input) {
                Ok(Some(req)) => (Ok(req), true),
                Ok(None) => break,
                Err(e) => (Err(e), false),
            };
            let received = tx.send(message).is_ok();
            interrupt.store(true, Ordering::Release);
            if !received || !more {
                break;
            }
        }
        drop(tx);
        interrupt.store(true, Ordering::Release);
    });
    let port = Arc::new(Mutex::new(Port {
        output: Box::new(output),
        seq: 0,
        failed: None,
    }));
    let locked = || port.lock().unwrap_or_else(|e| e.into_inner());
    let mut launcher = Some(launcher);
    let mut pending = Pending::default();
    let mut session: Option<Adapter> = None;
    // Requests that take long and let others go first.
    let mut later = VecDeque::new();
    loop {
        let running = session.as_ref().is_some_and(|s| s.stops.running.is_some());
        let next = if running || !later.is_empty() {
            // Whatever comes after this interrupts what follows.
            attention.store(false, Ordering::Release);
            match rx.try_recv() {
                Ok(req) => Some(req?),
                Err(TryRecvError::Empty) => later.pop_front(),
                Err(TryRecvError::Disconnected) => match later.pop_front() {
                    Some(req) if !running => Some(req),
                    _ => return Ok(()),
                },
            }
        } else {
            match rx.recv() {
                Ok(req) => Some(req?),
                Err(_) => return Ok(()),
            }
        };
        match (&mut session, next) {
            (Some(s), Some(req)) => {
                let place = |s: &Adapter| (s.step, s.ticks, s.ended);
                let before = place(s);
                let (res, over) = s.process(&req);
                if res["message"] == record::OVERTAKEN {
                    later.push_back(req);
                } else {
                    locked().send(res);
                }
                if over {
                    return locked().failed.take().map_or(Ok(()), Err);
                }
                // They asked about a place the session is no longer at.
                if s.stops.running.is_some() || before != place(s) {
                    for req in later.drain(..) {
                        locked().respond(&req, Err(record::OVERTAKEN.into()));
                    }
                }
            }
            (Some(s), None) => {
                // What it prints shows at once, however long it runs.
                s.stops.port = Some(port.clone());
                s.go(None);
                s.drain_output();
                s.stops.port = None;
                // A task is still running: yield, then look for requests.
                if s.waiting.is_some() && !s.skips_waits && !s.rest() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            (None, Some(req)) => {
                if let Some(mut adapter) =
                    prelaunch(req, &mut pending, &mut launcher, &mut locked())
                {
                    adapter.attention = attention.clone();
                    adapter.yields = true;
                    session = Some(adapter);
                } else if launcher.is_none() {
                    // `disconnect` before a launch.
                    return locked().failed.take().map_or(Ok(()), Err);
                }
            }
            (None, None) => {}
        }
        let mut port = locked();
        if let Some(s) = &mut session {
            for event in s.stops.events.drain(..) {
                port.send(event);
            }
        }
        if let Some(error) = port.failed.take() {
            return Err(error);
        }
    }
}

/// Handle a request before the debuggee exists. Returns the session once
/// `launch` built it. Takes `launcher` on `disconnect` to end the loop.
fn prelaunch(
    req: Json,
    pending: &mut Pending,
    launcher: &mut Option<Box<dyn Launch>>,
    port: &mut Port,
) -> Option<Adapter> {
    let cmd = req["command"].as_str().unwrap_or_default().to_owned();
    let a = &req["arguments"];
    match cmd.as_str() {
        "initialize" => {
            port.respond(&req, Ok(capabilities()));
            port.event("initialized", json!({}));
        }
        "setBreakpoints" => {
            let key = a["source"]["path"]
                .as_str()
                .or_else(|| a["source"]["name"].as_str())
                .map(paths::plain)
                .unwrap_or_default();
            let requested: Vec<Json> = a["breakpoints"]
                .as_array()
                .cloned()
                .or_else(|| {
                    a["lines"]
                        .as_array()
                        .map(|l| l.iter().map(|n| json!({"line":n})).collect())
                })
                .unwrap_or_default();
            if requested.len() > 256 {
                port.respond(&req, Err("breakpoint limit".into()));
                return None;
            }
            let ids: Vec<usize> = requested
                .iter()
                .map(|_| {
                    pending.next += 1;
                    pending.next
                })
                .collect();
            let reported: Vec<Json> = requested
                .iter()
                .zip(&ids)
                .map(|(r, id)| json!({"id":id,"line":r["line"],"verified":false,"message":"Resolved when the program is launched"}))
                .collect();
            pending.breakpoints.retain(|(k, _, _)| k != &key);
            pending.breakpoints.push((key, a.clone(), ids));
            port.respond(&req, Ok(json!({"breakpoints":reported})));
        }
        "setExceptionBreakpoints" => {
            pending.errors = Some(Errors::chosen(a));
            port.respond(&req, Ok(json!({})))
        }
        "setFunctionBreakpoints" => {
            let asked = a["breakpoints"].as_array().map_or(0, Vec::len);
            let ids: Vec<usize> = (pending.next + 1..=pending.next + asked).collect();
            pending.next += asked;
            let unknown = |id| json!({"id":id,"verified":false,"message":"Resolved when the program is launched"});
            let list: Vec<Json> = ids.iter().map(unknown).collect();
            pending.functions = Some((a.clone(), ids));
            port.respond(&req, Ok(json!({"breakpoints":list})))
        }
        "setDataBreakpoints" => {
            let n = a["breakpoints"].as_array().map_or(0, Vec::len);
            let list: Vec<Json> = (0..n).map(|_| json!({"verified":false})).collect();
            port.respond(&req, Ok(json!({"breakpoints":list})))
        }
        "configurationDone" => {
            pending.configured = true;
            port.respond(&req, Ok(json!({})));
        }
        "threads" => port.respond(&req, Ok(json!({"threads":[{"id":1,"name":"HIDL VM"}]}))),
        "disconnect" | "terminate" => {
            port.respond(&req, Ok(json!({})));
            if cmd == "terminate" {
                port.event("terminated", json!({}));
            }
            *launcher = None;
        }
        "launch" | "attach" => {
            let Some(l) = launcher.as_mut() else {
                port.respond(&req, Err("the session has ended".into()));
                return None;
            };
            let request = LaunchRequest::from_json(a);
            match l.launch(&request) {
                Err(message) => {
                    // Emit a single failed launch response (avoid duplicating the same diagnostic
                    // as both an `output` stderr event and a response error message).
                    port.respond(&req, Err(message));
                }
                Ok(target) => {
                    let mut adapter = Adapter::new(target);
                    let l = launcher.take().expect("launcher present");
                    adapter.skips_waits = l.skips_waits();
                    if l.rebuilds() {
                        adapter.launcher = Some(l);
                    }
                    adapter.next = adapter.next.max(pending.next);
                    adapter.heatmap_on_stop = a["heatmapOnStop"].as_bool().unwrap_or(false);
                    adapter.keep_alive = a["keepAliveOnExit"].as_bool().unwrap_or(false);
                    adapter.stops.capture_output = true;
                    adapter.errors = pending.errors.unwrap_or_default();
                    if a["enableTimeTravel"].as_bool() != Some(false) {
                        // Snapshot ring for `hidl/timeline`, `hidl/jumpToTick`
                        // and `stepBack` from step 0.
                        let _ = adapter.enable_timeline(crate::ring::Retention::default(), None);
                    }
                    let (res, _) = adapter.process(&req);
                    port.send(res);
                    let of_files = std::mem::take(&mut pending.breakpoints).into_iter();
                    let of_files = of_files.map(|(_, args, ids)| (args, ids, false));
                    let of_functions = pending.functions.take().map(|(args, ids)| (args, ids, true));
                    for (args, ids, functions) in of_files.chain(of_functions) {
                        let set = match functions {
                            true => adapter.set_function_breakpoints(&args, Some(&ids)),
                            false => adapter.set_breakpoints_with(&args, Some(&ids)),
                        };
                        match set {
                            Ok(body) => {
                                for bp in body["breakpoints"].as_array().into_iter().flatten() {
                                    adapter.event("breakpoint", json!({"reason":"changed","breakpoint":bp}));
                                }
                            }
                            Err(e) => adapter.event(
                                "output",
                                json!({"category":"stderr","output":format!("Breakpoints not set: {e}\n")}),
                            ),
                        }
                    }
                    if pending.configured
                        && let Err(e) = adapter.request("configurationDone", &json!({}))
                    {
                        adapter.event(
                            "output",
                            json!({"category":"stderr","output":format!("{e}\n")}),
                        );
                    }
                    return Some(adapter);
                }
            }
        }
        _ => port.respond(
            &req,
            Err(format!("{cmd}: the program has not been launched yet")),
        ),
    }
    None
}
/// Bind a single local DAP connection. For editor subprocesses use stdio.
pub fn serve_dap(addr: SocketAddr) -> io::Result<Listener> {
    if cfg!(target_arch = "wasm32") {
        return Err(ErrorKind::Unsupported.into());
    }
    if !addr.ip().is_loopback() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(Listener(TcpListener::bind(addr)?))
}
pub struct Listener(TcpListener);
impl Listener {
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.0.local_addr()
    }
    pub fn serve(self, target: Target) -> io::Result<()> {
        let (stream, _) = self.0.accept()?;
        let result = serve_dap_io(stream.try_clone()?, stream.try_clone()?, target);
        let _ = stream.shutdown(std::net::Shutdown::Both);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_truncation_duplicate_and_size() {
        for input in [
            "Content-Length: 1\r\n\r\n",
            "Content-Length: 1\r\nContent-Length: 1\r\n\r\n0",
            "Content-Length: 1048577\r\n\r\n",
            "Content-Length: 2\r\n\r\n{}",
        ] {
            assert!(read_packet(&mut input.as_bytes()).is_err())
        }
    }
}
