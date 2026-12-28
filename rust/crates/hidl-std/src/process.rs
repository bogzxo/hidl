//! `std.process`: run a program and capture its output. Needs the `process` capability.
//! Nothing goes through a shell: the program and every argument are passed separately.

use crate::support::*;
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Process], PROCESS)];

const PROCESS: &[Export] = &[
    export_opt!("process.run"(cmd: "text", args: "list<text>", options: "map?") -> "ProcessResult" => run),
    export!("process.id"() -> "int" => id),
];

pub(crate) const DOCS: &[Doc] = &[
    (
        "process.run",
        "Run a program and wait until it exits, without blocking other functions. Returns `{ status, ok, stdout, stderr }`. Options: `cwd`, `env`, `stdin`, `timeout_ms`.",
    ),
    ("process.id", "The id of this process."),
];

const CONTEXT: &str = "process.run";

#[derive(Default)]
struct Options {
    cwd: Option<String>,
    env: Vec<(String, String)>,
    stdin: Option<Vec<u8>>,
    timeout: Option<Duration>,
}

// Another name here has to go into `library::OPTIONS` of the compiler, or the check refuses it. So it is with http.
fn options(h: &Heap, value: &V) -> Result<Options> {
    let mut out = Options::default();
    for (key, value) in pairs(h, value)? {
        if matches!(value, V::Null) {
            continue;
        }
        let value = std::slice::from_ref(&value);
        match key.as_str() {
            "cwd" => out.cwd = Some(text(value, 0)?.to_owned()),
            "env" => out.env = text_pairs(h, &value[0])?,
            "stdin" => out.stdin = Some(bytes(h, value, 0)?),
            "timeout_ms" => {
                let ms = u64::try_from(int(value, 0)?)
                    .map_err(|_| fail(CONTEXT, "timeout_ms must not be negative"))?;
                out.timeout = Some(Duration::from_millis(ms));
            }
            other => return Err(fail(CONTEXT, format!("unknown option `{other}`"))),
        }
    }
    Ok(out)
}

/// The pipe's whole content, sent once it closes. `overflow` is raised, and nothing is
/// sent, when it holds more than `cap` bytes.
fn capture(
    mut pipe: impl Read + Send + 'static,
    cap: usize,
    overflow: Arc<AtomicBool>,
) -> std::io::Result<Receiver<std::io::Result<Vec<u8>>>> {
    let (send, receive) = channel();
    std::thread::Builder::new().spawn(move || {
        let mut out = Vec::new();
        let read = pipe
            .by_ref()
            .take(cap as u64 + 1)
            .read_to_end(&mut out);
        if out.len() > cap {
            overflow.store(true, Ordering::Release);
            return;
        }
        let _ = send.send(read.map(|_| out));
    })?;
    Ok(receive)
}

/// Kills and reaps the child if it is still running when the call leaves early.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

struct Finished {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Whether this process has a console, which a program it starts shares, so that
/// Ctrl-C reaches both. In a game without one, Windows would open a window for
/// every console program. The output goes through pipes either way.
#[cfg(windows)]
fn has_console() -> bool {
    std::fs::File::open("CONOUT$").is_ok()
}

fn execute(program: &str, args: &[String], options: Options) -> Result<Finished> {
    let at = |e: std::io::Error| fail(CONTEXT, format!("{program}: {e}"));
    // Windows runs batch files through `cmd.exe`, which would be a shell.
    let lower = program.to_ascii_lowercase();
    let lower = lower.trim_end_matches(['.', ' ']);
    if cfg!(windows) && (lower.ends_with(".bat") || lower.ends_with(".cmd")) {
        return Err(fail(CONTEXT, format!("{program}: batch files require a shell")));
    }
    // Names the system would misread, or that cannot be passed on at all.
    if options
        .env
        .iter()
        .any(|(name, value)| name.is_empty() || name.contains(['=', '\0']) || value.contains('\0'))
    {
        return Err(fail(CONTEXT, "invalid environment variable"));
    }
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(options.env.iter().map(|(name, value)| (name, value)))
        .stdin(if options.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = &options.cwd {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    if !has_console() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let deadline = options
        .timeout
        .and_then(|timeout| Instant::now().checked_add(timeout));
    let mut running = Running(command.spawn().map_err(at)?);

    if let Some(input) = options.stdin
        && let Some(mut pipe) = running.0.stdin.take()
    {
        std::thread::Builder::new()
            .spawn(move || {
                // A program may exit without reading all of its input.
                let _ = pipe.write_all(&input);
            })
            .map_err(at)?;
    }
    let limits = limits();
    let cap = limits.io_bytes.min(limits.text_bytes);
    let overflow = Arc::new(AtomicBool::new(false));
    let missing = || fail(CONTEXT, "the output pipe is missing");
    let stdout = running.0.stdout.take().ok_or_else(missing)?;
    let stderr = running.0.stderr.take().ok_or_else(missing)?;
    let stdout = capture(stdout, cap, overflow.clone()).map_err(at)?;
    let stderr = capture(stderr, cap, overflow.clone()).map_err(at)?;

    let (mut status, mut out, mut err) = (None, None, None);
    let mut pause = Duration::from_millis(1);
    loop {
        if overflow.load(Ordering::Acquire) {
            return Err(fail(
                CONTEXT,
                format!("{program}: more than {cap} bytes of output"),
            ));
        }
        if status.is_none() {
            status = running.0.try_wait().map_err(at)?;
        }
        if out.is_none() {
            out = stdout.try_recv().ok().transpose().map_err(at)?;
        }
        if err.is_none() {
            err = stderr.try_recv().ok().transpose().map_err(at)?;
        }
        if let Some(status) = status
            && out.is_some()
            && err.is_some()
        {
            return Ok(Finished {
                status,
                stdout: out.unwrap_or_default(),
                stderr: err.unwrap_or_default(),
            });
        }
        // This also bounds the wait for a pipe that a grandchild keeps open.
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(fail(CONTEXT, format!("{program}: timed out")));
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(10));
    }
}

fn run(h: &mut Heap, a: &[V]) -> Result<V> {
    arity(a, 2, 3)?;
    let program = text(a, 0)?;
    let args = text_list(h, &a[1])?;
    let options = if present(a, 2) {
        options(h, &a[2])?
    } else {
        Options::default()
    };
    let program = program.to_owned();
    crate::beside::wait_for(h, CONTEXT, move || execute(&program, &args, options), result)
}

fn result(h: &mut Heap, finished: Finished) -> Result<V> {
    let stdout = string(String::from_utf8_lossy(&finished.stdout).into_owned())?;
    let stderr = string(String::from_utf8_lossy(&finished.stderr).into_owned())?;
    object_of(
        h,
        vec![
            // A process ended by a signal has no exit code.
            (
                "status",
                V::Int(finished.status.code().map_or(-1, i64::from)),
            ),
            ("ok", V::Bool(finished.status.success())),
            ("stdout", stdout),
            ("stderr", stderr),
        ],
    )
}

fn id(_: &mut Heap, _: &[V]) -> Result<V> {
    Ok(V::Int(i64::from(std::process::id())))
}
