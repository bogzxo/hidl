//! Debug Adapter Protocol for a host-selected Debug program.
mod eval;
mod costs;
mod counts;
mod guest;
mod history;
mod inspect;
mod launch;
mod paths;
mod pump;
mod record;
mod run;
mod stops;
mod tasks;
mod watch;
mod wire;
mod worked_out;
use hidl_compiler::{
    Site, Slot,
    bytecode::{Program, readable},
    mir::{FnId, Global},
};
use hidl_compiler::packages::written;
use hidl_runtime::{Trap, Value as V, Vm};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
pub(crate) use history::Mark;
pub use guest::Guest;
pub use history::Travel;
pub use launch::{Launch, LaunchRequest, program_path};
use costs::{COLUMNS, Only, line_hits};
use pump::Tick;
use stops::{Methods, Stops};
pub use pump::{Pump, PumpCheckpoint, State};
use tasks::Wait;
use serde_json::{Value as Json, json};
use std::{collections::BTreeMap, io};
pub use wire::{Listener, serve_dap, serve_dap_io, serve_dap_launch};
type Result<T> = std::result::Result<T, String>;

pub struct Target {
    pub vm: Vm,
    pub entry: Option<FnId>,
    pub args: Vec<V>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Point {
    file: usize,
    line: usize,
    depth: usize,
    pc: u32,
    /// Byte span of the instruction's source site.
    start: usize,
    end: usize,
}
#[derive(Clone, Copy)]
enum Run {
    Continue,
    In,
    Over(usize),
    Out(usize),
    Entry,
}
/// A DAP `hitCondition`: `N` or `==N` (exactly the Nth hit), `>=N`, `>N`,
/// `<=N`, `<N`, or `%N` (every Nth hit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Eq(u64),
    Ge(u64),
    Gt(u64),
    Le(u64),
    Lt(u64),
    Every(u64),
}
impl Hit {
    fn parse(raw: &str) -> Result<Self> {
        let s = raw.trim();
        let (make, rest): (fn(u64) -> Hit, &str) = if let Some(r) = s.strip_prefix(">=") {
            (Hit::Ge, r)
        } else if let Some(r) = s.strip_prefix("<=") {
            (Hit::Le, r)
        } else if let Some(r) = s.strip_prefix("==") {
            (Hit::Eq, r)
        } else if let Some(r) = s.strip_prefix('>') {
            (Hit::Gt, r)
        } else if let Some(r) = s.strip_prefix('<') {
            (Hit::Lt, r)
        } else if let Some(r) = s.strip_prefix('%') {
            (Hit::Every, r)
        } else if let Some(r) = s.strip_prefix('=') {
            (Hit::Eq, r)
        } else {
            (Hit::Eq, s)
        };
        let n = rest
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("invalid hit condition '{raw}': expected N, >=N, >N, <=N, <N or %N"))?;
        let hit = make(n);
        if matches!(hit, Hit::Eq(0) | Hit::Every(0) | Hit::Lt(0 | 1) | Hit::Le(0)) {
            return Err(format!("hit condition '{raw}' can never be met"));
        }
        Ok(hit)
    }
    fn matches(self, hits: u64) -> bool {
        match self {
            Hit::Eq(n) => hits == n,
            Hit::Ge(n) => hits >= n,
            Hit::Gt(n) => hits > n,
            Hit::Le(n) => hits <= n,
            Hit::Lt(n) => hits < n,
            Hit::Every(n) => hits.is_multiple_of(n),
        }
    }
    fn encode(self, out: &mut Vec<u8>) {
        let (tag, n) = match self {
            Hit::Eq(n) => (1, n),
            Hit::Ge(n) => (2, n),
            Hit::Gt(n) => (3, n),
            Hit::Le(n) => (4, n),
            Hit::Lt(n) => (5, n),
            Hit::Every(n) => (6, n),
        };
        out.push(tag);
        out.extend_from_slice(&n.to_le_bytes());
    }
}
#[derive(Clone)]
struct Breakpoint {
    id: usize,
    line: usize,
    /// Stops where this function starts, and nowhere else on the line.
    function: Option<FnId>,
    hits: u64,
    /// Whether it was said that its condition can not be answered.
    wrong: bool,
    rule: Rule,
}
/// When a breakpoint stops, and what it prints instead.
#[derive(Clone, Default)]
struct Rule {
    condition: Option<String>,
    count: Option<Hit>,
    log: Option<String>,
}
impl Rule {
    /// And what is wrong with it.
    fn read(req: &Json) -> (Self, Option<String>) {
        let mut problem: Option<String> = None;
        let count = match req["hitCondition"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(s) => match Hit::parse(s) {
                Ok(h) => Some(h),
                Err(e) => {
                    problem = Some(e);
                    None
                }
            },
            None => None,
        };
        let condition = req["condition"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let log = req["logMessage"].as_str().map(str::to_owned);
        if log.as_ref().is_some_and(|s| s.len() > 1024 || s.matches('{').count() > 16) {
            problem = Some("log message too long or has more than 16 {expressions}".into());
        }
        if condition.as_ref().is_some_and(|s| s.len() > 2048) {
            problem = Some("condition too long".into());
        }
        if let Some(cond) = &condition
            && problem.is_none()
        {
            let parsed = hidl_syntax::parse(&format!("let watch = {cond};"), Default::default());
            if !parsed.errors.is_empty() {
                problem = Some(format!("condition '{cond}' is not an expression"));
            }
        }
        (Self { condition, count, log }, problem)
    }
}
/// Packed per-boundary position for the step trace: bit 31 marks a line
/// entry (a boundary that crossed onto a line), bits 20..31 the file and
/// bits 0..20 the 1-based line. Positions that do not fit are `UNKNOWN`.
const UNKNOWN: u32 = 0x7fff_ffff;
const CROSSED: u32 = 1 << 31;
/// Largest step trace kept per entry (4 bytes a step).
const TRACE_LIMIT: usize = 4 << 20;
fn pack(file: usize, line: usize, crossed: bool) -> u32 {
    let base = if file < (1 << 11) && line < (1 << 20) {
        (file as u32) << 20 | line as u32
    } else {
        UNKNOWN
    };
    if crossed { base | CROSSED } else { base }
}
fn unpack(v: u32) -> Option<(usize, usize, bool)> {
    let base = v & !CROSSED;
    (base != UNKNOWN).then_some(((base >> 20) as usize, (base & 0xf_ffff) as usize, v & CROSSED != 0))
}
#[derive(Clone)]
enum Scope {
    Locals(usize),
    Globals(usize),
    /// Parts of a value, which may be in the machine of a watch.
    Children(watch::Answer),
}
#[derive(Clone)]
enum Location {
    Local(usize, Slot),
    Global(Global),
    Field(V, String),
}
#[derive(Clone)]
struct Watch {
    target: Location,
    previous: Option<V>,
    id: usize,
}
struct Adapter {
    tick: Tick,
    target: Target,
    stops: Stops,
    started: bool,
    ended: bool,
    early: bool,
    refs: BTreeMap<usize, Scope>,
    data: BTreeMap<String, Location>,
    next: usize,
    /// Debugger boundaries since the current entry started: the step half
    /// of a (tick, step) position.
    step: u64,
    /// The furthest boundary of the entry this session was at.
    furthest: u64,
    /// Tick boundaries finished by a host-driven session.
    ticks: u64,
    origin: Option<history::Origin>,
    /// The entry before, once it is over.
    last: Option<history::Origin>,
    origin_error: Option<String>,
    forked: bool,
    /// The function the current entry called.
    called: Option<u32>,
    /// An entry that has yet to run its first instruction.
    pending: Option<history::Call>,
    /// Another machine that ran the entry again, to tell what it did.
    scratch: Option<Box<Adapter>>,
    /// Whether this is such a machine, and may take its time.
    follower: bool,
    /// Whether the machine is a running game's (`guest.rs`).
    guest: bool,
    /// The program before this one, if it is the same without symbols.
    before: Option<Arc<Program>>,
    /// Whether requests come in while others are answered (`wire.rs`).
    yields: bool,
    /// The errors to stop at, as the client chose.
    errors: Errors,
    /// The breakpoints of files the program does not have yet, as they were
    /// asked for, and their numbers.
    unmet: Vec<(Json, Vec<usize>)>,
    /// The breakpoints on functions as they were asked for, and their numbers.
    functions: Vec<(Json, usize)>,
    /// Which functions have breakpoints, until those change.
    watched: Option<Arc<[bool]>>,
    /// Pauses a run where it can, from any thread.
    attention: Arc<AtomicBool>,
    timeline: Option<history::Timeline>,
    travel: Option<history::Travel>,
    /// Set when a host time-travel controller drives reverse execution
    /// across ticks; describes its snapshot ring.
    host_travel: Option<std::rc::Rc<dyn history::Describe>>,
    /// Rebuilds or recompiles the debuggee for zero-config sessions.
    launcher: Option<Box<dyn Launch>>,
    /// Boundary where the current entry faulted or ended, if seen.
    fault_step: Option<u64>,
    end_step: Option<u64>,
    /// Attach the current file's heatmap to every `stopped` event.
    heatmap_on_stop: bool,
    /// `keepAliveOnExit`: when the entry returns, pause on its last
    /// statement instead of ending, so the run stays inspectable and
    /// rewindable. `completed` holds the result once that happened.
    keep_alive: bool,
    completed: Option<i64>,
    /// The suspension the current entry is blocked on (`await`). It has no
    /// frames until [`Adapter::go`] can resume it.
    waiting: Option<Wait>,
    /// The same while a call that was started beside it stands still.
    beside: Option<Wait>,
    /// The clocks go on to the next thing that somebody waits for.
    skips_waits: bool,
    /// Lines `thread func` tasks ran, by (file, line): the largest count any
    /// run of the current entry reported.
    worker_lines: BTreeMap<(usize, usize), u64>,
    /// Calls and steps of `thread func` work by function, likewise.
    worker_costs: BTreeMap<u32, (u64, u64)>,
}
/// The line on which a function begins, and those with code of it.
type Covered = (usize, std::collections::BTreeSet<usize>);

impl Adapter {
    fn lines(vm: &Vm) -> Vec<Vec<usize>> {
        vm.program()
            .mir()
            .files
            .values()
            .map(|f| {
                std::iter::once(0)
                    .chain(f.text.match_indices('\n').map(|(n, _)| n + 1))
                    .collect()
            })
            .collect()
    }
    fn new(target: Target) -> Self {
        let stops = Stops {
            lines: Self::lines(&target.vm),
            methods: Methods::of(&target.vm),
            ..Stops::default()
        };
        Self {
            tick: Tick::Once,
            attention: target.vm.attention(),
            target,
            stops,
            started: false,
            early: false,
            ended: false,
            refs: BTreeMap::new(),
            data: BTreeMap::new(),
            next: 1,
            step: 0,
            furthest: 0,
            ticks: 0,
            origin: None,
            last: None,
            origin_error: None,
            forked: false,
            scratch: None,
            called: None,
            pending: None,
            follower: false,
            guest: false,
            before: None,
            yields: false,
            errors: Errors::default(),
            unmet: vec![],
            functions: vec![],
            watched: None,
            timeline: None,
            travel: None,
            host_travel: None,
            launcher: None,
            fault_step: None,
            end_step: None,
            heatmap_on_stop: false,
            keep_alive: false,
            completed: None,
            waiting: None,
            beside: None,
            skips_waits: false,
            worker_lines: BTreeMap::new(),
            worker_costs: BTreeMap::new(),
        }
    }
    fn vm(&self) -> &Vm {
        &self.target.vm
    }
    fn id(&mut self) -> usize {
        self.next += 1;
        self.next
    }
    fn event(&mut self, name: &str, body: Json) {
        self.stops.event(name, body)
    }
    /// Whether `file` is of the library, which is in no folder.
    pub(super) fn is_library(&self, file: usize) -> bool {
        let file = self.vm().program().mir().files.get(hidl_compiler::mir::Source(file as u32));
        file.is_some_and(|file| written::ALL.iter().any(|one| one.library.script.source == &*file.text))
    }
    /// Program path of `file`, made absolute by the launcher when it can,
    /// so editors open the right tab.
    pub(super) fn display_path(&self, file: usize) -> Option<String> {
        let path = &self
            .vm()
            .program()
            .mir()
            .files
            .get(hidl_compiler::mir::Source(file as u32))?
            .path;
        if self.is_library(file) {
            return Some(path.clone());
        }
        Some(
            self.launcher
                .as_ref()
                .and_then(|l| l.absolute_path(path))
                .unwrap_or_else(|| path.clone()),
        )
    }
    /// 1-based line and character column of a byte offset in `file`.
    pub(super) fn line_column(&self, file: usize, offset: usize) -> (usize, usize) {
        let Some(starts) = self.stops.lines.get(file) else { return (0, 0) };
        let line = starts.partition_point(|&b| b <= offset);
        let text = &self.vm().program().mir().files[hidl_compiler::mir::Source(file as u32)].text;
        let start = starts[line.saturating_sub(1)];
        let col = text
            .get(start..offset.min(text.len()))
            .map_or(1, |s| s.chars().count() + 1);
        (line, col)
    }
    /// Record a timeline event at the current step (forward runs only).
    pub(super) fn mark(&mut self, kind: &str, detail: String) {
        self.stops.mark(self.step, kind, detail)
    }
    /// Forward what the script wrote where no run could.
    pub(super) fn drain_output(&mut self) {
        if self.stops.capture_output && !self.stops.quiet {
            let out = self.target.vm.take_output();
            self.stops.say(self.step, out);
        }
    }
    /// Forward VM log lines (abandoned faults, host messages) as output.
    fn drain_logs(&mut self) {
        self.drain_output();
        if self.stops.quiet || self.vm().logs().is_empty() {
            return;
        }
        for line in self.target.vm.take_logs() {
            self.event("output", json!({"category":"console","output":format!("{line}\n")}));
        }
    }
    fn stop(&mut self, reason: &str, detail: Json) {
        if self.stops.quiet {
            self.stops.pass(self.step, reason);
            if reason == "exception" {
                self.stops.running = None;
            }
            return;
        }
        if matches!(reason, "breakpoint" | "data breakpoint") {
            let ids = detail["hitBreakpointIds"].to_string();
            self.mark(reason, ids);
        }
        self.drain_logs();
        self.harvest_workers();
        self.stops.running = None;
        self.refs.clear();
        let mut body = json!({"reason":reason,"threadId":1,"allThreadsStopped":true});
        if let Some(o) = detail.as_object() {
            for (k, v) in o {
                body[k] = v.clone()
            }
        }
        let here = self.position();
        body["hidl"] = json!({"tick":self.ticks,"step":self.step,"line":here.map(|p| p.line)});
        if self.heatmap_on_stop {
            self.catch_up();
            body["hidl"]["heatmap"] = self.heatmap(here.map(|p| p.file));
        }
        self.event("stopped", body);
    }
    /// The entry returned `code`. With `keepAliveOnExit`, pause on its
    /// last statement first.
    fn complete(&mut self, code: i64) {
        if !self.stops.quiet {
            // Tasks the script never awaited may still be running.
            self.target
                .vm
                .settle_worker_telemetry(std::time::Duration::from_millis(250));
            self.harvest_workers();
        }
        if !self.stops.quiet
            && self.keep_alive
            && self.completed.is_none()
            && self.step > 1
            && self.reverse_unavailable().is_none()
        {
            self.drain_logs();
            self.mark("end", format!("exit code {code}"));
            self.event(
                "output",
                json!({"category":"console","output":format!("Program finished after {} steps: main returned {code}\n", self.step)}),
            );
            self.completed = Some(code);
            let last = self.step - 1;
            if self.replay_to(last).is_ok() {
                self.stop(
                    "completed",
                    json!({"description":format!("Finished with exit code {code}; paused on the last statement (step {last}). Continue to end the session."),"exitCode":code}),
                );
                return;
            }
        }
        self.finish(code)
    }
    fn finish(&mut self, code: i64) {
        if self.stops.quiet {
            self.stops.pass(self.step, "end");
            self.stops.running = None;
            return;
        }
        self.drain_logs();
        if self.completed.is_none() {
            self.mark("end", format!("exit code {code}"));
            if matches!(self.tick, Tick::Once) {
                self.event(
                    "output",
                    json!({"category":"console","output":format!("Program finished after {} steps: main returned {code}\n", self.step)}),
                );
            }
        }
        self.stops.running = None;
        self.ended = true;
        for failure in self.target.vm.unheard_failures(true) {
            self.event("output", json!({"category":"stderr","output":format!("{failure}\n")}));
        }
        self.event("exited", json!({"exitCode":code}));
        self.event("terminated", json!({}));
    }
    fn position(&self) -> Option<Point> {
        stops::position(self.vm(), &self.stops.lines)
    }
    /// The files of the program that a path of the editor may mean. A script of a project begins with the name of its
    /// package, and the folder of the project may be called otherwise. Only the launcher knows where it is then.
    pub(super) fn files_named(&self, path: &str) -> Vec<usize> {
        let files = &self.vm().program().mir().files;
        let found = paths::find(path, files.values().map(|file| file.path.as_str()));
        if !found.is_empty() {
            return found;
        }
        let shown: Vec<String> = (0..files.len()).map(|file| self.display_path(file).unwrap_or_default()).collect();
        let found = paths::find(path, shown.iter().map(String::as_str));
        if !found.is_empty() {
            return found;
        }
        paths::find_on_disk(path, &shown)
    }
    /// Program files a DAP source names: by path (`D:\\x\\a.hor`,
    /// `file:///d%3A/x/a.hor`, `src/a.hor`) or, failing that, by name.
    fn source_files(&self, a: &Json) -> Result<Vec<usize>> {
        let raw = a["source"]["path"]
            .as_str()
            .or_else(|| a["source"]["name"].as_str())
            .ok_or("source path")?;
        let mut found = self.files_named(raw);
        if found.is_empty()
            && let Some(r) = a["source"]["sourceReference"].as_u64()
            && r > 0
            && self.vm().program().mir().files.get(hidl_compiler::mir::Source((r - 1) as u32)).is_some()
        {
            found.push((r - 1) as usize);
        }
        Ok(found)
    }
    /// Lines with code in `file`, and for each bytecode entry where it begins
    /// and the lines it covers, so a breakpoint can snap to the next statement
    /// of the same function. The first line of a method is only code if
    /// something of the method itself is on it, but the method begins there.
    fn code_lines(&self, file: usize) -> (std::collections::BTreeSet<usize>, Vec<Covered>) {
        let mut all = std::collections::BTreeSet::new();
        let mut entries = vec![];
        let line_of = |place: usize| self.stops.lines[file].partition_point(|&b| b <= place);
        let methods = self.stops.methods.begin_in(file);
        for (id, entry) in self.vm().newest_program().bytecode().iter().enumerate() {
            let id = FnId(id as u32);
            let lines: std::collections::BTreeSet<usize> = entry
                .debug_info
                .iter()
                .filter(|site| site.file == file && !self.stops.methods.gives(id, file, site.span.start, site.span.end))
                .map(|site| line_of(site.span.start))
                .collect();
            if let Some(&first) = lines.first() {
                all.extend(lines.iter().copied());
                let begins = methods.iter().find(|(method, _)| *method == id);
                entries.push((begins.map_or(first, |&(_, at)| first.min(line_of(at))), lines));
            }
        }
        (all, entries)
    }
    /// The executable line a breakpoint on `line` binds to: the line itself,
    /// else the next code line of the innermost function containing it,
    /// else the next code line in the file.
    fn snap(line: usize, all: &std::collections::BTreeSet<usize>, entries: &[Covered]) -> Option<usize> {
        if all.contains(&line) {
            return Some(line);
        }
        let inner = entries
            .iter()
            .filter(|(begins, lines)| *begins <= line && lines.last().is_some_and(|&last| last >= line))
            .min_by_key(|(begins, lines)| lines.last().unwrap() - begins);
        match inner {
            Some((_, lines)) => lines.range(line..).next().copied(),
            None => all.range(line..).next().copied(),
        }
    }
    fn set_breakpoints(&mut self, a: &Json) -> Result<Json> {
        self.set_breakpoints_with(a, None)
    }
    /// `setBreakpoints`. `ids` keeps the IDs reported before `launch` so
    /// later `breakpoint` and `stopped` events name the same breakpoints.
    pub(super) fn set_breakpoints_with(&mut self, a: &Json, ids: Option<&[usize]>) -> Result<Json> {
        let requested: Vec<Json> = match a["breakpoints"].as_array() {
            Some(list) => list.clone(),
            None => a["lines"]
                .as_array()
                .map(|lines| lines.iter().map(|l| json!({"line":l})).collect())
                .ok_or("breakpoints")?,
        };
        if requested.len() > 256 {
            return Err("breakpoint limit".into());
        }
        let files = self.source_files(a)?;
        let mut take_id = {
            let mut given = ids.unwrap_or(&[]).iter().copied();
            move |this: &mut Self| given.next().unwrap_or_else(|| this.id())
        };
        let of = |unmet: &(Json, Vec<usize>)| unmet.0["source"] == a["source"];
        self.unmet.retain(|unmet| !of(unmet));
        let [file] = files[..] else {
            let message = if files.is_empty() {
                "This file is not part of the program being debugged"
            } else {
                "Ambiguous source: more than one program file has this name"
            };
            let reported = requested
                .iter()
                .map(|req| json!({"id":take_id(self),"line":req["line"],"verified":false,"message":message}))
                .collect::<Vec<Json>>();
            if files.is_empty() && !requested.is_empty() {
                let ids = reported.iter().filter_map(|bp| number(bp, "id").ok()).collect();
                self.unmet.push((a.clone(), ids));
            }
            return Ok(json!({"breakpoints":reported}));
        };
        let (all, entries) = self.code_lines(file);
        let mut list = vec![];
        let mut reported = vec![];
        for req in &requested {
            let id = take_id(self);
            let line = number(req, "line")?;
            let (rule, problem) = Rule::read(req);
            let bound = Self::snap(line, &all, &entries);
            let mut body = json!({"id":id,"line":bound.unwrap_or(line),"verified":false});
            match (bound, problem) {
                (_, Some(why)) => body["message"] = json!(why),
                (None, None) => body["message"] = json!("No executable code at or after this line"),
                (Some(at), None) => {
                    body["verified"] = json!(true);
                    if at != line {
                        body["message"] = json!(format!("Moved from line {line} to the next statement on line {at}"));
                    }
                    list.push(Breakpoint {
                        id,
                        line: at,
                        function: None,
                        hits: 0,
                        wrong: false,
                        rule,
                    })
                }
            }
            reported.push(body);
        }
        let before = self.stops.breaks.remove(&file).into_iter().flatten();
        list.extend(before.filter(|bp| bp.function.is_some()));
        self.stops.breaks.insert(file, list);
        self.watched = None;
        Ok(json!({"breakpoints":reported}))
    }
    /// `setFunctionBreakpoints`. `ids` as for [`Self::set_breakpoints_with`].
    pub(super) fn set_function_breakpoints(&mut self, a: &Json, ids: Option<&[usize]>) -> Result<Json> {
        let asked = a["breakpoints"].as_array().ok_or("breakpoints")?;
        if asked.len() > 256 {
            return Err("breakpoint limit".into());
        }
        let mut given = ids.unwrap_or(&[]).iter().copied();
        self.functions = asked
            .iter()
            .map(|req| (req.clone(), given.next().unwrap_or_else(|| self.id())))
            .collect();
        Ok(json!({"breakpoints":self.find_functions()}))
    }
    /// Binds the breakpoints on functions to the program there is now.
    fn find_functions(&mut self) -> Vec<Json> {
        let mut hits = BTreeMap::new();
        for list in self.stops.breaks.values_mut() {
            let old = list.extract_if(.., |bp| bp.function.is_some());
            hits.extend(old.map(|bp| (bp.id, bp.hits)));
        }
        self.watched = None;
        let mut reported = vec![];
        for (req, id) in std::mem::take(&mut self.functions) {
            let name = req["name"].as_str().unwrap_or_default().trim().to_owned();
            let (rule, problem) = Rule::read(&req);
            let mut body = json!({"id":id,"verified":false});
            let program = self.vm().newest_program();
            let mut starts = vec![];
            let mir = program.mir();
            for (function, entry) in mir.functions.iter() {
                let is_own = match mir.twins.get(&function) {
                    Some(of) => mir.starts.get(of) == Some(&function),
                    None => !mir.starts.contains_key(&function),
                };
                if is_own
                    && (named(&readable(&entry.name), &name) || method(mir, function, &name))
                    && let Some(code) = program.entry(function)
                    && let Some(site) = code.debug_info.first()
                {
                    let line = self.stops.lines[site.file].partition_point(|&b| b <= site.span.start);
                    starts.push((site.file, line, function));
                }
            }
            match (starts.first(), problem) {
                (_, Some(why)) => body["message"] = json!(why),
                (None, None) => body["message"] = json!(format!("Unknown function '{name}'")),
                (Some(&(file, line, _)), None) => {
                    body["verified"] = json!(true);
                    body["line"] = json!(line);
                    if let Some(path) = self.display_path(file) {
                        body["source"] = json!({"path":path});
                    }
                    for (file, line, function) in starts {
                        self.stops.breaks.entry(file).or_default().push(Breakpoint {
                            id,
                            line,
                            function: Some(function),
                            hits: hits.get(&id).copied().unwrap_or(0),
                            wrong: false,
                            rule: rule.clone(),
                        });
                    }
                }
            }
            reported.push(body);
            self.functions.push((req, id));
        }
        reported
    }
    /// `breakpointLocations`: the executable lines in `line..=endLine`.
    fn breakpoint_locations(&self, a: &Json) -> Result<Json> {
        let files = self.source_files(a)?;
        let [file] = files[..] else {
            return Ok(json!({"breakpoints":[]}));
        };
        let line = number(a, "line")?;
        let end = number(a, "endLine").unwrap_or(line).max(line);
        let (all, _) = self.code_lines(file);
        let lines: Vec<Json> = all.range(line..=end).take(1024).map(|l| json!({"line":l})).collect();
        Ok(json!({"breakpoints":lines}))
    }
    fn request(&mut self, cmd: &str, a: &Json) -> Result<Json> {
        match cmd {
            "initialize" => {
                self.event("initialized", json!({}));
                Ok(capabilities())
            }
            "launch" | "attach" if !self.started => {
                self.early = a["stopOnEntry"].as_bool().unwrap_or(false);
                Ok(json!({}))
            }
            "configurationDone" if !self.started => {
                if matches!(self.tick, Tick::Idle) {
                    self.started = true;
                    return Ok(json!({}));
                }
                let call = match self.target.entry {
                    Some(id) => history::Call::Function(id, self.target.args.clone()),
                    None => history::Call::Initialize,
                };
                self.begin_entry(call.clone());
                self.target.vm.debug_arm().map_err(|e| e.to_string())?;
                self.started = true;
                self.stops.running = Some(if self.early {
                    Run::Entry
                } else {
                    Run::Continue
                });
                self.start(call);
                Ok(json!({}))
            }
            "disconnect" => Ok(json!({})),
            "terminate" => {
                self.cancel_wait();
                self.target.vm.abandon();
                self.completed.get_or_insert(1);
                self.finish(1);
                Ok(json!({}))
            }
            "threads" => {
                let mut threads = vec![json!({"id":1,"name":"HIDL VM"})];
                for (idx, (_, label)) in self.target.vm.active_workers().into_iter().enumerate() {
                    threads.push(json!({"id": 100 + idx, "name": label}));
                }
                Ok(json!({"threads": threads}))
            },
            "setBreakpoints" => self.set_breakpoints(a),
            "breakpointLocations" => self.breakpoint_locations(a),
            "setExceptionBreakpoints" => {
                self.errors = Errors::chosen(a);
                Ok(json!({}))
            }
            "setFunctionBreakpoints" => self.set_function_breakpoints(a, None),
            "pause" if self.stops.running.is_some() => {
                self.begin_pending();
                if self.stops.running.is_some() {
                    self.stop("pause", json!({}));
                }
                Ok(json!({}))
            }
            "hidl/timeline" if self.started && !self.ended => {
                self.harvest_workers();
                if Self::timeline_in_detail(a) {
                    self.catch_up_or_yield()?;
                }
                self.timeline_request(a)
            }
            "hidl/heatmap" | "hidl/executionCounts" if self.started => {
                self.harvest_workers();
                self.catch_up_or_yield()?;
                self.heatmap_request(a)
            }
            "hidl/countCosts" => Err("only running games are counted. For the whole run of this program, use `hidl/functionCosts`".into()),
            "hidl/functionCosts" if self.started => {
                self.harvest_workers();
                self.catch_up_or_yield()?;
                self.function_costs_request(a)
            }
            "hidl/jumpToTick" | "hidl/jumpToStep" | "hidl/jumpTo" if self.started && !self.ended => {
                self.jump_request(a)
            }
            "hidl/fixAndResume" | "hidl/fix" if self.started && !self.ended => self.fix_request(a),
            "hidl/patch" if self.started && !self.ended && a.get("source").is_some() => {
                self.fix_request(a)
            }
            _ if !self.started
                || self.ended
                || self.stops.running.is_some()
                || matches!(self.tick, Tick::Idle | Tick::Returned(_)) =>
            {
                Err("debuggee is not stopped".into())
            }
            "next" | "stepIn" | "stepOut" | "continue" => {
                if self.vm().fault().is_some() {
                    return Err("resolve or abandon the current fault".into());
                }
                let depth = self
                    .waiting
                    .map_or_else(|| self.vm().frames().len(), |w| w.depth);
                self.stops.within = Some(stops::Within::here(self.vm()));
                self.stops.running = Some(match cmd {
                    "next" => Run::Over(depth),
                    "stepIn" => Run::In,
                    "stepOut" => Run::Out(depth),
                    _ => Run::Continue,
                });
                self.event(
                    "continued",
                    json!({"threadId":1,"allThreadsContinued":true}),
                );
                Ok(json!({"allThreadsContinued":true}))
            }
            "stepBack" | "reverseContinue" => self.reverse(cmd),
            "hidl/lastWrite" | "hidl/provenance" => self.last_write(a),
            "hidl/inlineValues" => self.inline_values(a),
            "exceptionInfo" => self.exception_info(),
            "hidl/abandon" | "hidl/abandonEntry" => {
                self.cancel_wait();
                self.target.vm.abandon();
                self.completed.get_or_insert(1);
                self.finish(1);
                Ok(json!({}))
            }
            "hidl/patch" | "hidl/patchFault" => {
                let frame = self
                    .vm()
                    .frames()
                    .len()
                    .checked_sub(1)
                    .ok_or("missing frame")?;
                let v = self.evaluate(a["expression"].as_str().ok_or("expression")?, frame)?;
                // Re-executing from the origin would not apply the patch.
                self.follow();
                let result = match self.target.vm.patch_value(v) {
                    Ok(v) => Ok(v),
                    Err(crate::ActionError::Execution(e)) => Err(e),
                    Err(e) => return Err(format!("the value can't replace the result that failed: {e:?}")),
                };
                self.mark("patch", a["expression"].as_str().unwrap_or_default().to_owned());
                self.forked = true;
                self.stops.running = Some(Run::Continue);
                // The fault had a boundary of its own.
                self.stops.clock.extra += 1;
                self.boundary(result);
                Ok(json!({}))
            }
            _ => self.inspect(cmd, a),
        }
    }
}
/// Whether somebody who writes `asked` means `full`, whose first parts may be missing.
fn named(full: &str, asked: &str) -> bool {
    let before = full.strip_suffix(asked).filter(|_| !asked.is_empty());
    before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
}
/// Whether `asked` is the function as a method of its class. Its own name has no class.
fn method(mir: &hidl_compiler::mir::Module, function: FnId, asked: &str) -> bool {
    let Some((class, method)) = asked.rsplit_once('.') else {
        return false;
    };
    mir.classes
        .iter()
        .filter(|layout| named(&readable(&layout.name), class))
        .any(|layout| layout.methods.iter().any(|(name, id)| *id == function && name == method))
}
/// The `initialize` response body.
pub(super) fn capabilities() -> Json {
    json!({
        "supportsConfigurationDoneRequest":true,"supportsConditionalBreakpoints":true,
        "supportsHitConditionalBreakpoints":true,"supportsLogPoints":true,
        "supportsDataBreakpoints":true,"supportsEvaluateForHovers":true,
        "supportsExceptionInfoRequest":true,"supportsTerminateRequest":true,
        "supportsStepBack":true,"supportsSetVariable":true,
        "supportsBreakpointLocationsRequest":true,"supportsFunctionBreakpoints":true,
        "exceptionBreakpointFilters":[{
            "filter":UNCAUGHT,"label":"Uncaught Errors","default":true,
            "description":"Stops at errors that no `try` handles, before the program or game receives them",
        },{
            "filter":CAUGHT,"label":"Caught Errors","default":false,
            "description":"Also stops at errors inside a `try`, before it handles them",
        }]
    })
}
/// The filters of `setExceptionBreakpoints`.
const UNCAUGHT: &str = "uncaught";
const CAUGHT: &str = "caught";
/// The errors of a script to stop at.
#[derive(Clone, Copy)]
pub(super) struct Errors {
    pub uncaught: bool,
    /// Those that a `try` takes.
    pub caught: bool,
}
impl Default for Errors {
    fn default() -> Self {
        Self { uncaught: true, caught: false }
    }
}
impl Errors {
    /// What the arguments of `setExceptionBreakpoints` say.
    pub fn chosen(a: &Json) -> Self {
        let has = |name: &str| a["filters"].as_array().into_iter().flatten().any(|filter| filter == name);
        Self { uncaught: has(UNCAUGHT), caught: has(CAUGHT) }
    }
}
fn number(a: &Json, key: &str) -> Result<usize> {
    a[key]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| format!("expected {key}"))
}
fn same(a: &Option<V>, b: &Option<V>) -> bool {
    match (a, b) {
        (Some(V::F64(x)), Some(V::F64(y))) => x.to_bits() == y.to_bits(),
        (Some(V::F32(x)), Some(V::F32(y))) => x.to_bits() == y.to_bits(),
        _ => a == b,
    }
}
