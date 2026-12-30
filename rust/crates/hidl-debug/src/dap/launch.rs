//! Zero-config launch: the adapter builds the debuggee when `launch`
//! arrives, so an editor can start `hidl dap` (or `hidl debug --dap FILE`)
//! before it knows which `.hor` file the user pressed F5 on. Breakpoints
//! and `configurationDone` that arrive before `launch` are buffered and
//! resolved once the program compiles.
use super::*;

/// The parts of a DAP `launch`/`attach` request a [`Launch`] needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    /// `program`, decoded from a `file://` URI when needed and resolved
    /// against `cwd` when relative. `None` when the request named none.
    pub program: Option<String>,
    /// `cwd`, decoded like `program`.
    pub cwd: Option<String>,
    /// `args`: strings passed to `main(args: list<text>)`.
    pub args: Vec<String>,
    pub stop_on_entry: bool,
    /// `source`: unsaved editor text to debug instead of the file on
    /// disk. `program` (if any) names it and anchors its imports.
    pub source: Option<String>,
    /// `stepLimit`: the VM instruction budget per entry, after which an
    /// infinite loop traps with V006. `None` keeps the host default.
    pub step_limit: Option<u64>,
    /// `input`: what `read_line` gives, line by line, and `null` behind the last one.
    pub input: Option<String>,
    /// `test`: the sentence of a test, which runs in place of `main`.
    pub test: Option<String>,
    /// `seed`: which values a test with parameters is tried with, as `hidl test` told it.
    pub seed: Option<u64>,
}

impl LaunchRequest {
    pub fn from_json(a: &Json) -> Self {
        let cwd = a["cwd"].as_str().map(|s| program_path(s, None));
        Self {
            program: a["program"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(|s| program_path(s, cwd.as_deref())),
            args: a["args"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            stop_on_entry: a["stopOnEntry"].as_bool().unwrap_or(false),
            step_limit: a["stepLimit"].as_u64().filter(|&n| n > 0),
            source: a["source"].as_str().map(str::to_owned),
            input: a["input"].as_str().map(str::to_owned),
            test: a["test"].as_str().map(str::to_owned),
            seed: a["seed"].as_u64(),
            cwd,
        }
    }
}

/// Builds the debuggee for a session. Implemented by hosts that know how to
/// compile a `.hor` file or project and install its capabilities.
pub trait Launch {
    /// Whether [`Launch::fresh`] and [`Launch::recompile`] work, so
    /// reverse execution and fix-and-resume can rebuild the debuggee.
    fn rebuilds(&self) -> bool {
        false
    }
    /// Whether `await` takes no time in the program that was launched, as in a test.
    fn skips_waits(&self) -> bool {
        false
    }
    /// Gives the thread away for a moment while the program waits. Whoever has windows shows them meanwhile, and what somebody
    /// does there calls the scripts. False if nobody had it.
    fn rest(&mut self, vm: &mut Vm) -> bool {
        let _ = vm;
        false
    }
    /// The absolute file system path of a program file (as the VM names
    /// it), for every answer that names a file.
    fn absolute_path(&self, program_path: &str) -> Option<String> {
        let _ = program_path;
        None
    }
    /// Compile and load the debuggee for this launch request. The error is
    /// shown to the user as the failed `launch` response, so it should name
    /// `file:line:col` for compile errors.
    fn launch(&mut self, request: &LaunchRequest) -> std::result::Result<Target, String>;
    /// A fresh, not yet started copy of the current debuggee with the same
    /// entry arguments. Reverse execution re-runs the entry on it when the
    /// VM cannot be checkpointed (for example when UI capabilities are
    /// installed). Replays are deterministic for pure scripts.
    fn fresh(&mut self) -> std::result::Result<Target, String> {
        Err("this host cannot rebuild the debuggee".into())
    }
    /// Recompile the debuggee with `path` (a program file path as the VM
    /// names it) replaced by `source`, and return a fresh target. Later
    /// [`Launch::fresh`] calls build the changed program.
    fn recompile(&mut self, path: &str, source: &str) -> std::result::Result<Target, String> {
        let _ = (path, source);
        Err("this host cannot recompile the debuggee".into())
    }
}

/// A host-selected debuggee that ignores `program`.
pub(super) struct Fixed(pub(super) Option<Target>);
impl Launch for Fixed {
    fn launch(&mut self, _: &LaunchRequest) -> std::result::Result<Target, String> {
        self.0.take().ok_or_else(|| "the debuggee was already launched".into())
    }
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decode `%XX` escapes. Invalid escapes stay as written.
pub(super) fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
                        && let (Some(h), Some(l)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_owned())
}

/// Turn a DAP path or `file://` URI into a file system path. A relative
/// path is joined to `cwd` when given. `file:///d%3A/My%20Game/a.hor`
/// becomes `d:/My Game/a.hor`.
pub fn program_path(raw: &str, cwd: Option<&str>) -> String {
    let raw = raw.trim();
    let path = if let Some(rest) = raw
        .strip_prefix("file://")
        .or_else(|| raw.strip_prefix("FILE://"))
    {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let decoded = percent_decode(rest);
        // `/d:/x` on Windows is the drive path `d:/x`.
        let b = decoded.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
            decoded[1..].to_owned()
        } else {
            decoded
        }
    } else {
        raw.to_owned()
    };
    let absolute = path.starts_with('/')
        || path.starts_with('\\')
        || (path.len() >= 2 && path.as_bytes()[0].is_ascii_alphabetic() && path.as_bytes()[1] == b':');
    match cwd {
        Some(dir) if !absolute && !dir.is_empty() => {
            let dir = dir.trim_end_matches(['/', '\\']);
            format!("{dir}/{path}")
        }
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_and_budget_are_independent() {
        use hidl_compiler::{Module, bytecode::compile_debug, resolve};
        use hidl_runtime::vm::Limits;

        let source = "func main(): int { var i = 0; while i >= 0 { i += 1; } i }";
        let program = compile_debug(&resolve(&[Module { path: "loop.hor", source }])).unwrap();
        let vm = Vm::with_limits(program, Limits { steps: 1_000, ..Limits::default() }).unwrap();
        let entry = vm.program().lookup("loop.hor", "main").expect("the entry point");
        let mut dap = Adapter::new(Target { vm, entry: Some(entry), args: Vec::new() });
        let args = json!({"threadId": 1});
        dap.request("configurationDone", &args).unwrap();

        // Run a bounded slice so the pause arrives before the instruction budget is exhausted.
        dap.go(Some(32));
        dap.request("pause", &args).unwrap();
        let reason = |event: &Json| event["event"] == "stopped" && event["body"]["reason"] == "pause";
        assert!(dap.stops.events.iter().any(reason));

        dap.request("continue", &args).unwrap();
        dap.go(Some(2_000));
        assert_eq!(dap.request("exceptionInfo", &args).unwrap()["exceptionId"], "V006");
    }

    #[test]
    fn uris_drive_letters_spaces_and_relative_paths() {
        assert_eq!(
            program_path("file:///d%3A/My%20Game/a.hor", None),
            "d:/My Game/a.hor"
        );
        assert_eq!(
            program_path("file:///D:/My Game/a.hor", None),
            "D:/My Game/a.hor"
        );
        assert_eq!(program_path("file:///home/u/a.hor", None), "/home/u/a.hor");
        assert_eq!(program_path("a.hor", Some("D:\\work\\")), "D:\\work/a.hor");
        assert_eq!(program_path("C:\\x\\a.hor", Some("D:\\w")), "C:\\x\\a.hor");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
        let r = LaunchRequest::from_json(&json!({
            "program": "file:///c%3A/p/main.hor",
            "args": ["a", 1, "b"],
            "stopOnEntry": true
        }));
        assert_eq!(r.program.as_deref(), Some("c:/p/main.hor"));
        assert_eq!(r.args, ["a", "b"]);
        assert!(r.stop_on_entry);
        assert_eq!(LaunchRequest::from_json(&json!({"program":" "})).program, None);
    }
}
