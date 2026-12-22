use super::*;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::mpsc::{TryRecvError, sync_channel};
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
fn send(output: &mut impl Write, seq: &mut u64, mut message: Json) -> io::Result<()> {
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

impl Adapter {
    pub(super) fn process(
        &mut self,
        req: Json,
        output: &mut impl Write,
        seq: &mut u64,
    ) -> io::Result<bool> {
        let cmd = req["command"].as_str().ok_or(ErrorKind::InvalidData)?;
        let mut res =
            json!({"type":"response","request_seq":req["seq"],"command":cmd,"success":true});
        match self.request(cmd, &req["arguments"]) {
            Ok(body) => res["body"] = body,
            Err(e) => {
                res["success"] = json!(false);
                res["message"] = json!(e)
            }
        }
        send(output, seq, res)?;
        Ok(cmd == "disconnect")
    }
    pub(super) fn flush_events(
        &mut self,
        output: &mut impl Write,
        seq: &mut u64,
    ) -> io::Result<()> {
        for event in self.events.drain(..) {
            send(output, seq, event)?
        }
        Ok(())
    }
}

/// One fixed, host-selected debuggee. DAP clients cannot launch executables
/// or ask the adapter to read arbitrary source paths: `program` in the
/// launch request is ignored.
pub fn serve_dap_io(
    input: impl Read + Send + 'static,
    output: impl Write,
    target: Target,
) -> io::Result<()> {
    serve_dap_launch(input, output, Box::new(super::launch::Fixed(Some(target))))
}

/// Requests that arrive before `launch` has built the debuggee.
#[derive(Default)]
struct Pending {
    /// Last `setBreakpoints` per source, with the IDs already reported.
    breakpoints: Vec<(String, Json, Vec<usize>)>,
    configured: bool,
    next: usize,
}

fn respond(output: &mut impl Write, seq: &mut u64, req: &Json, body: Result<Json>) -> io::Result<()> {
    let mut res = json!({"type":"response","request_seq":req["seq"],"command":req["command"],"success":true});
    match body {
        Ok(body) => res["body"] = body,
        Err(e) => {
            res["success"] = json!(false);
            res["message"] = json!(e)
        }
    }
    send(output, seq, res)
}
fn event(output: &mut impl Write, seq: &mut u64, name: &str, body: Json) -> io::Result<()> {
    send(output, seq, json!({"type":"event","event":name,"body":body}))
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
    mut output: impl Write,
    launcher: Box<dyn Launch>,
) -> io::Result<()> {
    if cfg!(target_arch = "wasm32") {
        return Err(ErrorKind::Unsupported.into());
    }
    let (tx, rx) = sync_channel(8);
    std::thread::spawn(move || {
        let mut input = BufReader::new(input);
        loop {
            match read_packet(&mut input) {
                Ok(Some(req)) => {
                    if tx.send(Ok(req)).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        }
    });
    let mut launcher = Some(launcher);
    let mut pending = Pending::default();
    let mut seq = 0;
    let mut session: Option<Adapter> = None;
    loop {
        let running = session.as_ref().is_some_and(|s| s.running.is_some());
        let next = if running {
            match rx.try_recv() {
                Ok(req) => Some(req?),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        } else {
            match rx.recv() {
                Ok(req) => Some(req?),
                Err(_) => return Ok(()),
            }
        };
        match (&mut session, next) {
            (Some(s), Some(req)) => {
                if s.process(req, &mut output, &mut seq)? {
                    return Ok(());
                }
            }
            (Some(s), None) => {
                // Check for requests (pause) every few hundred boundaries.
                for _ in 0..256 {
                    s.advance();
                    if s.running.is_none() || s.ended || !s.events.is_empty() {
                        break;
                    }
                    // A task is still running: yield, then look for requests.
                    if s.waiting.is_some() {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        break;
                    }
                }
                s.drain_output();
            }
            (None, Some(req)) => {
                if let Some(adapter) =
                    prelaunch(req, &mut pending, &mut launcher, &mut output, &mut seq)?
                {
                    session = Some(adapter);
                } else if launcher.is_none() && session.is_none() {
                    // `disconnect` before a launch.
                    return Ok(());
                }
            }
            (None, None) => {}
        }
        if let Some(s) = &mut session {
            s.flush_events(&mut output, &mut seq)?;
        }
    }
}

/// Handle a request before the debuggee exists. Returns the session once
/// `launch` built it. Takes `launcher` on `disconnect` to end the loop.
fn prelaunch(
    req: Json,
    pending: &mut Pending,
    launcher: &mut Option<Box<dyn Launch>>,
    output: &mut impl Write,
    seq: &mut u64,
) -> io::Result<Option<Adapter>> {
    let cmd = req["command"].as_str().unwrap_or_default().to_owned();
    let a = &req["arguments"];
    match cmd.as_str() {
        "initialize" => {
            respond(output, seq, &req, Ok(capabilities()))?;
            event(output, seq, "initialized", json!({}))?;
        }
        "setBreakpoints" => {
            let key = a["source"]["path"]
                .as_str()
                .or_else(|| a["source"]["name"].as_str())
                .map(normalize_dap_path)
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
                return respond(output, seq, &req, Err("breakpoint limit".into())).map(|_| None);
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
            respond(output, seq, &req, Ok(json!({"breakpoints":reported})))?;
        }
        "setExceptionBreakpoints" => respond(output, seq, &req, Ok(json!({})))?,
        "setFunctionBreakpoints" | "setDataBreakpoints" => {
            let n = a["breakpoints"].as_array().map_or(0, Vec::len);
            let list: Vec<Json> = (0..n).map(|_| json!({"verified":false})).collect();
            respond(output, seq, &req, Ok(json!({"breakpoints":list})))?
        }
        "configurationDone" => {
            pending.configured = true;
            respond(output, seq, &req, Ok(json!({})))?;
        }
        "threads" => respond(output, seq, &req, Ok(json!({"threads":[{"id":1,"name":"HIDL VM"}]})))?,
        "disconnect" | "terminate" => {
            respond(output, seq, &req, Ok(json!({})))?;
            if cmd == "terminate" {
                event(output, seq, "terminated", json!({}))?;
            }
            *launcher = None;
        }
        "launch" | "attach" => {
            let Some(l) = launcher.as_mut() else {
                return respond(output, seq, &req, Err("the session ended".into())).map(|_| None);
            };
            let request = LaunchRequest::from_json(a);
            match l.launch(&request) {
                Err(message) => {
                    // Emit a single failed launch response (avoid duplicating the same diagnostic
                    // as both an `output` stderr event and a response error message).
                    respond(output, seq, &req, Err(message))?;
                }
                Ok(target) => {
                    let mut adapter = Adapter::new(target);
                    let l = launcher.take().expect("launcher present");
                    if l.rebuilds() {
                        adapter.launcher = Some(l);
                    }
                    adapter.next = adapter.next.max(pending.next);
                    adapter.heatmap_on_stop = a["heatmapOnStop"].as_bool().unwrap_or(false);
                    adapter.keep_alive = a["keepAliveOnExit"].as_bool().unwrap_or(false);
                    adapter.capture_output = true;
                    if a["enableTimeTravel"].as_bool() != Some(false) {
                        // Snapshot ring for `hidl/timeline`, `hidl/jumpToTick`
                        // and `stepBack` from step 0.
                        let _ = adapter.enable_timeline(crate::ring::Retention::default(), None);
                    }
                    if adapter.process(req, output, seq)? {
                        return Ok(None);
                    }
                    for (_, args, ids) in std::mem::take(&mut pending.breakpoints) {
                        match adapter.set_breakpoints_with(&args, Some(&ids)) {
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
                    return Ok(Some(adapter));
                }
            }
        }
        _ => respond(
            output,
            seq,
            &req,
            Err(format!("{cmd}: the program has not been launched yet")),
        )?,
    }
    Ok(None)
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
        let result = serve_dap_io(stream.try_clone()?, &stream, target);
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
