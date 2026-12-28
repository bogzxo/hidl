//! What the standard library has. The library itself stands on top of the compiler, so its names stand here once more,
//! and a test of hidl-std keeps them the same.
use crate::mir::{Def, InstData, Module, Op, Term, Value};
use crate::{Access, Diagnostic, Reference, STD_MODULES, Site, names};
use hidl_syntax::{Ast, NodeKind as N};
use std::collections::{BTreeMap, BTreeSet};

/// All functions without `core.`, one in each line, with what they take and give.
pub const FUNCTIONS: &str = include_str!("library.txt");

/// The functions behind the part of the library that is written in HIDL, in the same way. Nobody else can call them.
pub const INSIDE: &str = include_str!("inside.txt");

/// The functions without a module that calculate with any numbers, and how many.
pub(crate) const MATH: [(&str, usize); 17] = [
    ("abs", 1),
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
    ("asin", 1),
    ("acos", 1),
    ("atan", 1),
    ("sqrt", 1),
    ("floor", 1),
    ("ceil", 1),
    ("round", 1),
    ("min", 2),
    ("max", 2),
    ("atan2", 2),
    ("clamp", 3),
    ("lerp", 3),
    ("move_toward", 3),
];

/// The names that stand in the braces of a call such as `csv.parse(source, { headers: false })`. The library refuses any
/// other, so the check does too. A test of hidl-std tries those that need nothing outside of the program.
pub const OPTIONS: [(&str, &[&str]); 8] = [
    ("csv.parse", &["headers", "delimiter", "trim"]),
    ("csv.stringify", &["headers", "delimiter", "trim"]),
    ("json.encode", &["pretty", "bytes", "tagged"]),
    ("process.run", &["cwd", "env", "stdin", "timeout_ms"]),
    ("http.request", &["method", "url", "headers", "body", "json", "timeout_ms", "follow_redirects"]),
    ("http.response", &["status", "headers", "content_type", "body", "bytes", "json"]),
    ("http.server_cors", &["methods", "headers", "expose_headers", "max_age", "credentials"]),
    ("http.server_socket_limits", &["connections", "message_bytes", "waiting_bytes", "all_waiting_bytes"]),
];

/// Something a value of the library has.
pub struct Part {
    pub name: &'static str,
    /// Its type, or for a function the one of the library it stands for, such as `net.tcp_close`. That one takes the
    /// value itself first.
    of: &'static str,
    calls: bool,
    /// What it is. A function has the help of the one it stands for.
    pub doc: &'static str,
}
impl Part {
    /// The type of a field, `None` for a function.
    pub fn ty(&self) -> Option<&'static str> {
        (!self.calls).then_some(self.of)
    }
    /// The function of the library behind it, without `core.`.
    pub fn calls(&self) -> Option<&'static str> {
        self.calls.then_some(self.of)
    }
}
const fn has(name: &'static str, ty: &'static str, doc: &'static str) -> Part {
    Part { name, of: ty, calls: false, doc }
}
const fn does(name: &'static str, path: &'static str) -> Part {
    Part { name, of: path, calls: true, doc: "" }
}

/// A type whose values only the library or the language makes. A script can name it, as in
/// `func shown(answer: HttpResponse): text`.
pub struct Made {
    pub name: &'static str,
    pub doc: &'static str,
    pub parts: &'static [Part],
}
/// What `catch (error)` gives.
pub const ERROR: &str = "Error";
/// The one with this name.
pub fn made(name: &str) -> Option<&'static Made> {
    MADE.iter().find(|made| made.name == name)
}

/// All types of the library. A test of hidl-std looks at values of each to keep this the same.
pub const MADE: [Made; 17] = [
    Made {
        name: ERROR,
        doc: "The error passed to `catch (error)`.",
        parts: &[
            has("message", "text", "The description of the error. After `throw`, it is the text given there."),
            has("code", "text", "Error code, for example `V003` for an index out of range. `V010` after `throw`, `V013` after a failed `assert`."),
            has("file", "text", "File where the error occurred."),
            has("line", "int", "Line where the error occurred, starting at 1."),
        ],
    },
    Made {
        name: "HttpResponse",
        doc: "Response of a server.",
        parts: &[
            has("status", "int", "HTTP status code, for example 200 for success or 404 for not found."),
            has("ok", "bool", "Whether the status is from 200 to 299."),
            has("headers", "map<text, text>", "Response headers by lowercase name."),
            has("body", "text", "Response body as text. Empty if it is larger than 64 MB. In that case, use `bytes`."),
            has("bytes", "Buffer<u8>", "Response body as bytes, for example for a file or an image."),
            does("json", "http.response_json"),
        ],
    },
    Made {
        name: "HttpDownload",
        doc: "Result of a download.",
        parts: &[
            has("status", "int", "HTTP status code."),
            has("ok", "bool", "Whether the status is from 200 to 299. Otherwise, there is no file."),
            has("bytes", "int", "Number of bytes written."),
            has("path", "text", "Path of the file."),
        ],
    },
    Made {
        name: "HttpRequest",
        doc: "Request received by a web server.",
        parts: &[
            has("id", "int", "Request number, for `respond` of the server."),
            has("method", "text", "HTTP method, for example `GET` or `POST`."),
            has("path", "text", "Path without the query after `?`."),
            has("query", "map<text, text>", "Query parameters after `?`, by name."),
            has("params", "map<text, text>", "Values of route parameters, for example `:id`."),
            has("route", "text?", "Name of the matching route, or `null` if none matches."),
            has("headers", "map<text, text>", "Response headers by lowercase name."),
            has("body", "text", "Request body as text. Empty if it is larger than 64 MB. In that case, use `bytes`."),
            has("bytes", "Buffer<u8>", "Request body as bytes."),
            has("remote_addr", "text", "Address of the client."),
            does("json", "http.response_json"),
            does("respond", "http.request_respond"),
        ],
    },
    Made {
        name: "HttpServer",
        doc: "Web server of the program.",
        parts: &[
            has("addr", "text", "Address and port the server listens on."),
            has("port", "int", "Port the server listens on."),
            has("url", "text", "URL to open in a browser."),
            does("route", "http.server_route"),
            does("static_dir", "http.server_static_dir"),
            does("cors", "http.server_cors"),
            does("socket_limits", "http.server_socket_limits"),
            does("next_request", "http.server_next_request"),
            does("respond", "http.server_respond"),
            does("pending", "http.server_pending"),
            does("close", "http.server_close"),
        ],
    },
    Made {
        name: "ProcessResult",
        doc: "Result of a program started with `process.run`.",
        parts: &[
            has("status", "int", "Exit code. 0 for success, -1 if it was terminated."),
            has("ok", "bool", "Whether the exit code is 0."),
            has("stdout", "text", "Text written to standard output."),
            has("stderr", "text", "Text written to standard error."),
        ],
    },
    Made {
        name: "FileInfo",
        doc: "Information about a file or directory.",
        parts: &[
            has("size", "int", "Size in bytes."),
            has("modified_ms", "int?", "Time of the last change, in the same format as `time.now_ms`."),
            has("created_ms", "int?", "Creation time, or `null` if the system doesn't provide it."),
            has("is_file", "bool", "Whether it is a file."),
            has("is_dir", "bool", "Whether it is a directory."),
            has("readonly", "bool", "Whether it is read-only."),
        ],
    },
    Made {
        name: "FileEntry",
        doc: "File or directory found by `fs.walk`.",
        parts: &[
            has("path", "text", "Path."),
            has("is_dir", "bool", "Whether it is a directory."),
            has("size", "int", "Size in bytes, 0 for a directory."),
        ],
    },
    Made {
        name: "ArchiveEntry",
        doc: "File or directory in an archive.",
        parts: &[
            has("name", "text", "Path in the archive."),
            has("size", "int", "Uncompressed size in bytes."),
            has("compressed_size", "int?", "Compressed size in bytes in a zip. `null` in a tar, which is compressed as a whole."),
            has("is_dir", "bool", "Whether it is a directory."),
        ],
    },
    Made {
        name: "RegexMatch",
        doc: "Match of a pattern in text.",
        parts: &[
            has("text", "text", "The matched text."),
            has("start", "int", "Number of letters before the match."),
            has("end", "int", "Number of letters up to the end of the match."),
        ],
    },
    Made {
        name: "RegexCaptures",
        doc: "Groups of a match.",
        parts: &[
            has("text", "text", "The whole match."),
            has("groups", "list<text?>", "Text of each group, without the whole match. `null` for a group that isn't part of the match."),
            has("named", "map<text, text?>", "Text of named groups, for example `(?<year>…)`."),
        ],
    },
    Made {
        name: "TcpStream",
        doc: "Connection to another program.",
        parts: &[
            does("read", "net.tcp_read"),
            does("read_exact", "net.tcp_read_exact"),
            does("read_line", "net.tcp_read_line"),
            does("read_text", "net.tcp_read_text"),
            does("write", "net.tcp_write"),
            does("write_bytes", "net.tcp_write_bytes"),
            does("flush", "net.tcp_flush"),
            does("set_timeout", "net.tcp_set_timeout"),
            does("set_nodelay", "net.tcp_set_nodelay"),
            does("peer_addr", "net.tcp_peer_addr"),
            does("local_addr", "net.tcp_local_addr"),
            does("shutdown", "net.tcp_shutdown"),
            does("close", "net.tcp_close"),
        ],
    },
    Made {
        name: "TcpListener",
        doc: "Listens for connections from other programs.",
        parts: &[
            has("addr", "text", "Address and port the server listens on."),
            has("port", "int", "Port the server listens on."),
            does("accept", "net.tcp_listener_accept"),
            does("local_addr", "net.tcp_listener_local_addr"),
            does("close", "net.tcp_listener_close"),
        ],
    },
    Made {
        name: "UdpSocket",
        doc: "Sends and receives datagrams.",
        parts: &[
            has("addr", "text", "Address and port the socket receives on."),
            has("port", "int", "Port the socket receives on."),
            does("send_to", "net.udp_send_to"),
            does("recv_from", "net.udp_recv_from"),
            does("set_broadcast", "net.udp_set_broadcast"),
            does("local_addr", "net.udp_local_addr"),
            does("close", "net.udp_close"),
        ],
    },
    Made {
        name: "Datagram",
        doc: "Datagram received by a `UdpSocket`.",
        parts: &[
            has("data", "Buffer<u8>", "Request body as bytes."),
            has("text", "text", "The data as text."),
            has("addr", "text", "Address of the client."),
        ],
    },
    Made {
        name: "WebSocketMessage",
        doc: "Message received by a `WebSocket`.",
        parts: &[
            has("text", "text", "The message as text."),
            has("bytes", "Buffer<u8>", "Request body as bytes."),
            has("is_binary", "bool", "Whether it was sent as bytes instead of text."),
            does("json", "http.response_json"),
        ],
    },
    Made {
        name: "Library",
        doc: "Plugin opened by `ffi.plugin` or `ffi.load`.",
        parts: &[
            has("name", "text", "Name of the plugin."),
            has("version", "text", "Version of the plugin."),
            has("path", "text", "Path of its file."),
            does("call", "ffi.library_call"),
            does("functions", "ffi.library_functions"),
            does("has", "ffi.library_has"),
            does("close", "ffi.library_close"),
        ],
    },
];

/// Functions and whole modules that reach out of the program, to its files, the network, the clock and so on. A game has
/// none of them, because the same input has to give the same game. A test of hidl-std keeps them the same as there.
pub const OUTSIDE: [&str; 30] = [
    "archive.list_tar",
    "archive.list_tar_gz",
    "archive.list_zip",
    "archive.read_zip_entry",
    "archive.read_zip_text",
    "archive.tar_dir",
    "archive.tar_gz_dir",
    "archive.untar",
    "archive.untar_gz",
    "archive.unzip",
    "archive.zip_dir",
    "crypto.random_bytes",
    "crypto.random_float",
    "crypto.random_int",
    "crypto.uuid_v4",
    "env",
    "ffi",
    "fs",
    "hor.load",
    "hor.save",
    "hor.try_load",
    "http",
    "json.read_file",
    "json.write_file",
    "net",
    "path.absolute",
    "process",
    "time",
    "ui",
    "ws",
];

/// Whether a function, named without `core.`, reaches out of the program.
pub fn is_outside(path: &str) -> bool {
    let module = path.split_once('.').map_or(path, |(module, _)| module);
    OUTSIDE.contains(&path) || OUTSIDE.contains(&module)
}

/// The functions that wait for an answer from outside while everything else goes on, as a function of a script with an `await`
/// does. The host gives a token for them, see `Heap::can_wait` of the runtime.
pub const WAITS: [&str; 11] = [
    "http.delete",
    "http.download",
    "http.get",
    "http.head",
    "http.patch",
    "http.post",
    "http.post_json",
    "http.put",
    "http.put_json",
    "http.request",
    "process.run",
];

/// Whether a function waits, by its name with or without `core.`.
pub fn waits(path: &str) -> bool {
    let path = path.strip_prefix("core.").or_else(|| path.strip_prefix("std.")).unwrap_or(path);
    WAITS.contains(&path)
}

/// What somebody who looks for this in a game wants instead.
fn in_a_game(path: &str) -> &'static str {
    match path.split_once('.') {
        Some(("time", _)) => ". Use `await 2s` to wait, or `dt` in `on fixed_tick(dt)` to measure time",
        Some(("crypto", _)) => ". Use `random.int(1, 6)` or `random.float(0, 1)`",
        _ => "",
    }
}

fn names() -> impl Iterator<Item = &'static str> {
    FUNCTIONS.lines().filter_map(|line| Some(line.split_once('(')?.0))
}

/// What a function of the library takes and gives, in the words of the library.
pub(crate) struct Signature {
    /// Those that end with `?` may be left out.
    pub params: Vec<&'static str>,
    pub result: &'static str,
    /// It takes any number of further values.
    pub open: bool,
}
/// The function with this name without `core.`, such as `math.pow`.
pub(crate) fn signature(path: &str) -> Option<Signature> {
    let of = |line: &'static str| line.strip_prefix(path)?.strip_prefix('(');
    let (params, result) = FUNCTIONS.lines().chain(INSIDE.lines()).find_map(of)?.rsplit_once(") ")?;
    let mut params: Vec<_> = params.split(", ").filter(|word| !word.is_empty()).collect();
    // Those with values that may be left out say how many there are.
    let more = params.last() == Some(&"..");
    if more {
        params.pop();
    }
    let open = more && !params.last().is_some_and(|word| word.ends_with('?'));
    Some(Signature { params, result, open })
}

/// The function of `core.text`, `core.list` or `core.map` that somebody looks for as a member `name` of such a value.
pub fn beside(module: &str, name: &str) -> Option<String> {
    let of = |path: &'static str| path.strip_prefix(module)?.strip_prefix('.');
    let own = names::typo(&name.replace("to_", "").replace("Case", ""), names().filter_map(of));
    let own = names::typo(name, names().filter_map(of)).or(own)?;
    (own != "length").then(|| format!("core.{module}.{own}"))
}

/// What of the library a program can get at.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reached {
    /// Modules, and functions that belong to none, that are looked up in `core`.
    looked_up: BTreeSet<String>,
    /// Functions as `math.pow`, and modules that the program does more with than to look up a function.
    used: BTreeSet<String>,
}

impl Reached {
    /// `None` if the program does more with `core` than to look something up in it, and so could reach everything.
    pub fn of(module: &Module) -> Option<Self> {
        let mut found = Self::default();
        for f in module.functions.values() {
            let made = |value: Value| match f.values[value].def {
                Def::Inst(inst) => Some(&f.insts[inst]),
                Def::Param(..) => None,
            };
            let is_core = |value| made(value).is_some_and(|inst| inst.op == Op::Core);
            // The module or function that was looked up in `core`.
            let part = |value| match made(value) {
                Some(InstData { op: Op::Member(name), args, .. }) if is_core(args[0]) => Some(name.as_str()),
                _ => None,
            };
            for inst in f.insts.values() {
                for (place, &arg) in inst.args.iter().enumerate() {
                    let member = match &inst.op {
                        Op::Member(name) if place == 0 => Some(name),
                        _ => None,
                    };
                    match (is_core(arg), part(arg), member) {
                        (true, _, None) => return None,
                        (true, _, Some(name)) => {
                            found.looked_up.insert(name.to_string());
                        }
                        (_, Some(module), Some(name)) => {
                            found.used.insert(format!("{module}.{name}"));
                        }
                        (_, Some(module), None) => {
                            found.used.insert(module.to_owned());
                        }
                        _ => {}
                    }
                }
            }
            for end in f.blocks.values().filter_map(|block| block.end.as_ref()) {
                let edges = end.term.edges().iter().flat_map(|edge| edge.args.iter().copied());
                let own = match end.term {
                    Term::Branch(value, _) | Term::Return(Some(value)) => Some(value),
                    _ => None,
                };
                for value in edges.chain(own) {
                    if is_core(value) {
                        return None;
                    }
                    found.used.extend(part(value).map(str::to_owned));
                }
            }
        }
        Some(found)
    }

    /// Those of these functions, named without `core.`, that a program needs. It finds the same as with all of them,
    /// also where it looks for one that isn't there.
    pub fn choose<'a>(&self, all: &[&'a str]) -> BTreeSet<&'a str> {
        let module = |path: &'a str| path.split_once('.').map_or(path, |(module, _)| module);
        let is_used = |path: &str| self.used.contains(path);
        let mut chosen: BTreeSet<&str> =
            all.iter().copied().filter(|path| is_used(path) || is_used(module(path))).collect();
        let known: BTreeSet<&str> = chosen.iter().map(|path| module(path)).collect();
        let bare = |path: &&'a str| self.looked_up.contains(module(path)) && !known.contains(module(path));
        chosen.extend(all.iter().copied().filter(bare));
        chosen
    }
}

/// Calls into the library that nothing in it answers. `references` are those of this file.
pub(crate) fn mistakes(ast: &Ast, file: usize, references: &[Reference], game: bool) -> Vec<Diagnostic> {
    // What a name or a path stands for, "" for `core` itself.
    let mut paths = BTreeMap::new();
    for reference in references.iter().rev() {
        if let Access::Builtin(name) = reference.access {
            match name {
                "core" | "std" => paths.insert(reference.node, String::new()),
                _ if STD_MODULES.contains(&name) => paths.insert(reference.node, name.to_owned()),
                _ => None,
            };
        }
    }
    let mut found = vec![];
    // A type is no function either.
    let types = references.iter().rev().filter_map(|r| match r.access {
        Access::Builtin(name @ ("int" | "f32" | "f64" | "float" | "text" | "bool")) => Some((r.node, name)),
        _ => None,
    });
    let types: BTreeMap<_, _> = types.collect();
    for node in ast.nodes.iter().filter(|n| n.kind == N::Call && !types.is_empty()) {
        let Some(name) = node.children.first().and_then(|called| types.get(called)) else { continue };
        let message = match *name {
            "text" => "Use `$\"{value}\"` to convert a value to text".into(),
            "bool" => "Use a comparison, for example `value != 0`".into(),
            "int" => format!("Use `value as int`, or `core.text.int(value)` for {IN_TEXT}"),
            _ => format!("Use `value as {name}`, or `core.text.float(value)` for {IN_TEXT}"),
        };
        found.push(Site { file, span: node.span }.error("R001", message));
    }
    if paths.is_empty() {
        return found;
    }
    // The parts of a path come before the path.
    for (id, node) in ast.nodes.iter().enumerate().filter(|(_, n)| n.kind == N::Member) {
        let of = node.children.first().and_then(|of| paths.get(of));
        let (Some(of), Some(at)) = (of, node.name) else { continue };
        let Some(name) = at.text(ast.source()) else { continue };
        let of = if of.is_empty() { String::new() } else { format!("{of}.") };
        let below: BTreeSet<_> = names()
            .filter_map(|line| line.strip_prefix(&of))
            .map(|rest| rest.split('.').next().unwrap_or(rest))
            .collect();
        let path = format!("{of}{name}");
        if below.contains(name) {
            if !names().any(|line| line == path) {
                paths.insert(id, path);
            } else if game && is_outside(&path) {
                let message = format!("`{path}` isn't available in games, only in programs and tests{}", in_a_game(&path));
                found.push(Site { file, span: node.span }.error("R001", message));
            }
            continue;
        }
        let module = of.trim_end_matches('.');
        let message = if path == "ws" {
            "Use `ws.connect(url)` without `core.`".into()
        } else if path == "ui" {
            "Use `ui.run(app, layouts.main)` without `core.`".into()
        } else if module.is_empty() {
            format!("Unknown library name '{name}'")
        } else {
            format!("`{module}` has no function '{name}'{}", if game { in_a_game(&path) } else { "" })
        };
        if module == "math" && matches!(name, "random" | "pick") {
            let message = if name == "pick" { "Use `random.pick(items)`" } else { RANDOM };
            found.push(Site { file, span: node.span }.error("R001", message));
            continue;
        }
        if module == "random" && matches!(name, "range" | "Range" | "next" | "randint" | "uniform" | "number" | "value") {
            found.push(Site { file, span: node.span }.error("R001", RANDOM));
            continue;
        }
        // `clamp`, `min` and the like need no module.
        if module == "math" && crate::walk::BUILTINS.contains(&&*name.to_ascii_lowercase()) {
            let message = match name.to_ascii_lowercase().as_str() {
                "pi" => "Use `pi` without `math.`".into(),
                name => format!("Use `{name}(…)` without `math.`"),
            };
            found.push(Site { file, span: node.span }.error("P007", message));
            continue;
        }
        if name == "contains" && matches!(module, "text" | "list" | "map") {
            let message = "Use `in`, for example `2 in numbers`";
            found.push(Site { file, span: node.span }.error("P007", message));
            continue;
        }
        // What stood here once.
        if path == "list.sum" {
            found.push(Site { file, span: node.span }.error("P007", "Use the function of the list, for example `numbers.sum()`"));
            continue;
        }
        if path == "text.fixed" {
            let mut error = Site { file, span: at }.error("P007", "Use 'to_fixed' instead of 'fixed'");
            error.suggestion = Some("to_fixed".into());
            found.push(error);
            continue;
        }
        let mut error = Site { file, span: at }.error("R001", message);
        if path == "time.sleep" && !game {
            error.message.push_str(". Use `await 500ms`, which doesn't block the program");
        } else if !game || !is_outside(&path) {
            let near = names::typo(name, below.iter().copied()).or_else(|| names::longer(name, below.iter().copied()));
            // With several of them somebody has to choose.
            if near.is_none()
                && let related = names::related(name, below.into_iter())
                && let [first @ .., last] = &related[..]
                && (1..5).contains(&first.len())
            {
                error.message.push_str(&format!(". It has {} and {last}", first.join(", ")));
            }
            error.suggestion = near;
        }
        found.push(error);
    }
    // A module is no function.
    for node in ast.nodes.iter().filter(|n| n.kind == N::Call) {
        let Some(&called) = node.children.first() else { continue };
        let Some(path) = paths.get(&called).filter(|path| !names().any(|line| line == *path)) else { continue };
        let message = match path.as_str() {
            "random" => RANDOM.into(),
            "log" => "'log' isn't a function. Use `math.log(x)` for a logarithm or `log.info(text)` for a message".into(),
            _ => match names().find(|line| line.strip_prefix(path.as_str()).is_some_and(|rest| rest.starts_with('.'))) {
                Some(one) => format!("'{path}' isn't a function. Use one of its functions, for example `{path}{}`", &one[path.len()..]),
                None => continue,
            },
        };
        found.push(Site { file, span: ast.nodes[called].span }.error("R001", message));
    }
    found
}

/// What is wrong with values that are written out in a call of the library and with which it stops every time. `given` is each
/// of them as it stands there. Gives which one it is as well.
pub(crate) fn never_works(path: &str, given: &[&str]) -> Option<(usize, String)> {
    let number = |at: usize| given.get(at).and_then(|value| value.parse::<f64>().ok());
    let text = |at: usize| given.get(at).and_then(|value| value.strip_prefix('"')?.strip_suffix('"')).filter(|text| !text.contains('\\'));
    match path {
        "random.int" if number(0)? > number(1)? => Some((0, format!("The minimum comes first: `random.int({}, {})`.", given[1], given[0]))),
        "random.pick" if *given.first()? == "[]" => Some((0, "Can't pick from an empty list.".into())),
        "text.to_fixed" if !(0.0..=15.0).contains(&number(1)?) => Some((1, "The number of decimals must be from 0 to 15.".into())),
        "text.split" if text(1)?.is_empty() => {
            Some((1, "The separator can't be empty. Use `for letter in name` to iterate over the letters of text.".into()))
        }
        "text.replace" if text(1)?.is_empty() => Some((1, "The text to replace can't be empty.".into())),
        "text.pad_start" | "text.pad_end" if text(2)?.chars().count() != 1 => Some((2, "The padding must be a single letter, for example `\" \"`.".into())),
        "list.slice" if number(1)? > number(2)? && number(2)? >= 0.0 => {
            Some((1, format!("The start comes before the end: `core.list.slice({}, {}, {})`.", given[0], given[2], given[1])))
        }
        _ => None,
    }
}

const IN_TEXT: &str = "text that contains a number";
const RANDOM: &str = "Use `random.int(1, 6)` for an integer or `random.float(0, 1)` for a float in that range";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Profile, compile};

    const ALL: [&str; 6] = ["list.sort", "math.pow", "print", "text.lower", "text.slice", "text.upper"];

    fn chosen(body: &str) -> Option<Vec<&'static str>> {
        let source = format!("func f(name: dynamic): dynamic {{ {body} }}");
        let program = compile(&[crate::Module { path: "a.hor", source: &source }], Profile::Dev);
        assert!(program.error().is_none(), "{body}: {:?}", program.error());
        Some(Reached::of(program.mir())?.choose(&ALL).into_iter().collect())
    }

    #[test]
    fn a_program_reaches_what_it_names() {
        assert_eq!(chosen("1"), Some(vec![]));
        assert_eq!(chosen("core.text.upper(name)"), Some(vec!["text.upper"]));
        assert_eq!(chosen("print(name); core.text.lower(name)"), Some(vec!["print", "text.lower"]));
        assert_eq!(chosen("core.value.typeof(core.text)"), Some(vec!["text.lower", "text.slice", "text.upper"]));
        assert_eq!(chosen("core.value.typeof(core)"), None);
        // To look for one that isn't there fails as it does beside all the others.
        let typo = Reached { looked_up: ["text".into()].into(), used: ["text.uper".into()].into() };
        assert_eq!(typo.choose(&ALL).into_iter().collect::<Vec<_>>(), ["text.lower", "text.slice", "text.upper"]);
    }
}
