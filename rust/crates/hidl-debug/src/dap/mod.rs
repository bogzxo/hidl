//! Debug Adapter Protocol for a host-selected Debug program.
mod eval;
mod costs;
mod history;
mod inspect;
mod launch;
mod pump;
mod tasks;
mod wire;
use hidl_compiler::{
    Slot,
    bytecode::Local,
    mir::{FnId, Global},
};
use hidl_runtime::{Trap, Value as V, Vm};
pub(crate) use history::Mark;
pub use history::Travel;
pub use launch::{Launch, LaunchRequest, program_path};
use pump::Tick;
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
    hits: u64,
    condition: Option<String>,
    count: Option<Hit>,
    log: Option<String>,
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
    Children(V),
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
    literals: std::cell::RefCell<BTreeMap<String, V>>,
    target: Target,
    running: Option<Run>,
    started: bool,
    ended: bool,
    early: bool,
    previous: Option<Point>,
    events: Vec<Json>,
    vars: Vec<BTreeMap<Slot, Local>>,
    refs: BTreeMap<usize, Scope>,
    data: BTreeMap<String, Location>,
    watches: Vec<Watch>,
    lines: Vec<Vec<usize>>,
    breaks: BTreeMap<usize, Vec<Breakpoint>>,
    next: usize,
    /// Debugger boundaries since the current entry started: the step half
    /// of a (tick, step) position.
    step: u64,
    /// Tick boundaries finished by a host-driven session.
    ticks: u64,
    origin: Option<history::Origin>,
    origin_error: Option<String>,
    forked: bool,
    scan: Option<Vec<history::Mark>>,
    timeline: Option<history::Timeline>,
    travel: Option<history::Travel>,
    /// Set when a host time-travel controller drives reverse execution
    /// across ticks; describes its snapshot ring.
    host_travel: Option<std::rc::Rc<dyn history::Describe>>,
    /// Rebuilds or recompiles the debuggee for zero-config sessions.
    launcher: Option<Box<dyn Launch>>,
    /// Position at each boundary of the current entry: `trace[step - 1]`.
    /// Re-execution is deterministic, so a replay rewrites equal values.
    trace: Vec<u32>,
    /// Heap allocations made between boundary `step - 1` and `step`, for
    /// the steps that allocated.
    allocs: BTreeMap<u64, u64>,
    /// Heap allocation counter at the previous boundary.
    alloc_mark: u64,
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
    /// Timeline events of the current entry by (step, kind): breakpoint,
    /// data breakpoint, fault, log, patch, fix, end.
    marks: BTreeMap<(u64, String), String>,
    /// Forward script `print` output as `output` events (stdio sessions;
    /// embedding hosts drain `Vm::take_output` themselves).
    capture_output: bool,
    /// The suspension the current entry is blocked on (`await`). It has no
    /// frames until [`Adapter::advance`] can resume it.
    waiting: Option<Wait>,
    /// Lines `thread func` tasks ran, by (file, line): the largest count any
    /// run of the current entry reported.
    worker_lines: BTreeMap<(usize, usize), u64>,
    costs: costs::Costs,
}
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
        let lines = Self::lines(&target.vm);
        Self {
            tick: Tick::Once,
            literals: Default::default(),
            target,
            lines,
            started: false,
            early: false,
            ended: false,
            running: None,
            previous: None,
            events: vec![],
            vars: vec![],
            refs: BTreeMap::new(),
            data: BTreeMap::new(),
            watches: vec![],
            breaks: BTreeMap::new(),
            next: 1,
            step: 0,
            ticks: 0,
            origin: None,
            origin_error: None,
            forked: false,
            scan: None,
            timeline: None,
            travel: None,
            host_travel: None,
            launcher: None,
            trace: vec![],
            allocs: BTreeMap::new(),
            alloc_mark: 0,
            fault_step: None,
            end_step: None,
            heatmap_on_stop: false,
            keep_alive: false,
            completed: None,
            marks: BTreeMap::new(),
            capture_output: false,
            waiting: None,
            worker_lines: BTreeMap::new(),
            costs: Default::default(),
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
        if self.scan.is_some() {
            return;
        }
        self.events
            .push(json!({"type":"event","event":name,"body":body}))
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
        Some(
            self.launcher
                .as_ref()
                .and_then(|l| l.absolute_path(path))
                .unwrap_or_else(|| path.clone()),
        )
    }
    /// 1-based line and character column of a byte offset in `file`.
    pub(super) fn line_column(&self, file: usize, offset: usize) -> (usize, usize) {
        let Some(starts) = self.lines.get(file) else { return (0, 0) };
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
        if self.scan.is_some() || self.marks.len() >= 4096 {
            return;
        }
        self.marks.insert((self.step, kind.to_owned()), detail);
    }
    /// Forward script output (`print`, `println`, `log.*`) as `output`
    /// events. Never writes to stdout, where the protocol runs.
    pub(super) fn drain_output(&mut self) {
        if !self.capture_output || self.scan.is_some() {
            return;
        }
        let out = self.target.vm.take_output();
        if out.is_empty() {
            return;
        }
        self.mark("print", out.chars().take(120).collect());
        self.event("output", json!({"category":"stdout","output":out}));
    }
    /// Forward VM log lines (abandoned faults, host messages) as output.
    fn drain_logs(&mut self) {
        self.drain_output();
        if self.scan.is_some() || self.vm().logs().is_empty() {
            return;
        }
        for line in self.target.vm.take_logs() {
            self.event("output", json!({"category":"console","output":format!("{line}\n")}));
        }
    }
    fn stop(&mut self, reason: &str, detail: Json) {
        if self.record_mark(reason) {
            return;
        }
        if matches!(reason, "breakpoint" | "data breakpoint") {
            let ids = detail["hitBreakpointIds"].to_string();
            self.mark(reason, ids);
        }
        self.drain_logs();
        self.harvest_workers();
        self.running = None;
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
            body["hidl"]["heatmap"] = self.heatmap(here.map(|p| p.file));
        }
        self.event("stopped", body);
    }
    /// The entry returned `code`. With `keepAliveOnExit`, pause on its
    /// last statement first.
    fn complete(&mut self, code: i64) {
        if self.scan.is_none() {
            // Tasks the script never awaited may still be running.
            self.target
                .vm
                .settle_worker_telemetry(std::time::Duration::from_millis(250));
            self.harvest_workers();
        }
        if self.scan.is_none()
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
        if self.record_mark("end") {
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
        self.running = None;
        self.ended = true;
        self.event("exited", json!({"exitCode":code}));
        self.event("terminated", json!({}));
    }
    fn position(&self) -> Option<Point> {
        let vm = self.vm();
        let frame = vm.frames().last()?;
        let site = vm
            .program()
            .entry(frame.function)?
            .debug_info
            .get(frame.pc as usize)?;
        Some(Point {
            file: site.file,
            line: self.lines[site.file].partition_point(|&b| b <= site.span.start),
            depth: vm.frames().len(),
            pc: frame.pc,
            start: site.span.start,
            end: site.span.end,
        })
    }
    fn boundary(&mut self, result: std::result::Result<V, Trap>) {
        // A suspension is not a boundary: the step is counted when the entry
        // resumes, so it does not depend on how long the wait took.
        if let Err(Trap::Suspended(handle)) = result
            && self.suspend_on(handle)
        {
            return;
        }
        self.step += 1;
        let allocations = self.vm().heap().allocations();
        let made = allocations.saturating_sub(self.alloc_mark);
        self.alloc_mark = allocations;
        if made > 0 {
            self.allocs.insert(self.step, made);
        }
        match result {
            Ok(v) => {
                self.end_step = Some(self.step);
                if matches!(self.tick, Tick::Active) {
                    self.tick = Tick::Returned(v);
                    self.running = None;
                } else {
                    self.complete(if let V::Int(code) = v { code } else { 0 });
                }
                return;
            }
            Err(Trap::DebugStop) => {}
            Err(Trap::Fault) => {
                if self.vm().fault().is_none() {
                    self.finish(1);
                    return;
                }
                self.fault_step = Some(self.step);
                if let Some(here) = self.position() {
                    self.record_trace(pack(here.file, here.line, false));
                }
                let f = self.vm().fault().expect("fault checked");
                let path = self.display_path(f.site.file);
                let (_, column) = self.line_column(f.site.file, f.site.span.start);
                let message = crate::describe_reason(&f.reason);
                let detail = json!({
                    "description":format!("{} {message}", f.reason.code()),
                    "text":message,
                    "exceptionId":f.reason.code(),
                    "line":f.line,
                    "column":column,
                    "path":path,
                    "step":self.step,
                    "tick":self.ticks,
                });
                self.mark("fault", format!("{} {message}", f.reason.code()));
                self.stop("exception", detail);
                return;
            }
            Err(e) => {
                self.event(
                    "output",
                    json!({"category":"stderr","output":format!("{e}\n")}),
                );
                self.finish(1);
                return;
            }
        }
        let Some(here) = self.position() else {
            self.finish(1);
            return;
        };
        self.vars.resize_with(here.depth, BTreeMap::new);
        let vm = &self.target.vm;
        let function = vm.frames()[here.depth - 1].function;
        if let Some(changes) = vm
            .program()
            .symbols()
            .and_then(|s| s.changes.get(&(function, here.pc)))
        {
            let locals = &mut self.vars[here.depth - 1];
            for local in changes {
                locals.insert(local.slot, local.clone());
            }
        }
        let old = self.previous.replace(here);
        self.costs.record(
            self.step,
            old.map_or(1, |p| p.depth),
            self.target.vm.frames().iter().map(|f| f.function),
        );
        let returned = old.is_some_and(|p| p.depth > here.depth);
        // Where this frame last was: for a return, its call instruction.
        let call_site = if returned && here.pc > 0 {
            self.vm()
                .program()
                .entry(function)
                .and_then(|e| e.debug_info.get(here.pc as usize - 1).copied())
        } else {
            None
        };
        let anchor = match old {
            Some(p) if p.depth == here.depth => Some((p.file, p.start)),
            _ => call_site.map(|s| (s.file, s.span.start)),
        };
        // A multi-line site that encloses that position is the join of an
        // `if` or a loop's jump back to its header: it does not run the
        // line again, so it neither counts nor stops.
        let structural = anchor.is_some_and(|(file, at)| {
            file == here.file
                && here.start <= at
                && at < here.end
                && self.lines[here.file].partition_point(|&b| b < here.end) > here.line
        });
        let crossed = !structural
            && old.is_none_or(|p| {
                p.file != here.file
                    || p.line != here.line
                    || p.depth != here.depth
                    || p.pc >= here.pc
            });
        // A call can end the line. Returning onto the call's own line does
        // not run it again.
        let same_caller_line = call_site.is_some_and(|call| {
            call.file == here.file
                && self.lines[here.file].partition_point(|&b| b <= call.span.start) == here.line
        });
        self.record_trace(pack(here.file, here.line, crossed && !same_caller_line));
        let mut hits = vec![];
        for i in 0..self.watches.len() {
            let value = self.fetch(&self.watches[i].target);
            let w = &mut self.watches[i];
            if !same(&w.previous, &value) {
                if value.is_some() {
                    hits.push(w.id)
                }
                w.previous = value;
            }
        }
        if !hits.is_empty() {
            self.stop("data breakpoint", json!({"hitBreakpointIds":hits}));
            return;
        }
        if !crossed {
            return;
        }
        // Suppress a second breakpoint on the call's line, but preserve the
        // first stop on its successor.
        if same_caller_line && matches!(self.running, Some(Run::Over(_))) {
            return;
        }
        let armed = self
            .breaks
            .get(&here.file)
            .is_some_and(|list| list.iter().any(|bp| bp.line == here.line));
        if armed && !same_caller_line && let Some(mut list) = self.breaks.remove(&here.file) {
            for bp in list.iter_mut().filter(|bp| bp.line == here.line) {
                bp.hits += 1;
                if bp.count.is_some_and(|h| !h.matches(bp.hits)) {
                    continue;
                }
                if let Some(cond) = &bp.condition {
                    match self.evaluate(cond, here.depth - 1) {
                        Ok(V::Bool(true)) => {}
                        Ok(V::Bool(false)) => continue,
                        _ => {
                            self.event("output",json!({"category":"stderr","output":format!("Invalid breakpoint condition: {cond}\n")}));
                            hits.push(bp.id);
                            continue;
                        }
                    }
                }
                if let Some(log) = &bp.log {
                    let line = self.interpolate(log, here.depth - 1);
                    if self.scan.is_none() && self.marks.len() < 4096 {
                        self.marks.insert((self.step, "log".into()), line.clone());
                    }
                    self.event(
                        "output",
                        json!({"category":"console","output":format!("{line}\n")}),
                    );
                } else {
                    hits.push(bp.id)
                }
            }
            self.breaks.insert(here.file, list);
        }
        if !hits.is_empty() {
            self.stop("breakpoint", json!({"hitBreakpointIds":hits}));
            return;
        }
        match self.running {
            Some(Run::Entry)
                if self.target.entry.is_none() || self.target.entry == Some(function) =>
            {
                self.stop("entry", json!({}))
            }
            Some(Run::In) => self.stop("step", json!({})),
            Some(Run::Over(depth)) if here.depth <= depth => self.stop("step", json!({})),
            Some(Run::Out(depth)) if here.depth < depth => self.stop("step", json!({})),
            _ => {}
        }
    }
    fn advance(&mut self) {
        if self.waiting.is_some() {
            self.poll_wait();
            return;
        }
        let result = self.target.vm.debug_step();
        self.boundary(result)
    }
    fn record_trace(&mut self, packed: u32) {
        let Some(i) = (self.step as usize).checked_sub(1) else {
            return;
        };
        if i < self.trace.len() {
            self.trace[i] = packed;
        } else if i == self.trace.len() && i < TRACE_LIMIT {
            self.trace.push(packed);
        }
    }
    fn interpolate(&self, input: &str, frame: usize) -> String {
        let mut rest = input;
        let mut out = String::new();
        while let Some((prefix, r)) = rest.split_once('{') {
            let Some((expr, suffix)) = r.split_once('}') else {
                break;
            };
            out.push_str(prefix);
            match self.evaluate(expr, frame) {
                Ok(v) => out.push_str(&eval::render(self.vm(), &v).0),
                Err(_) => out.push_str("<error>"),
            }
            rest = suffix;
        }
        out.push_str(rest);
        out
    }
    /// Program files a DAP source names: by path (`D:\\x\\a.hor`,
    /// `file:///d%3A/x/a.hor`, `src/a.hor`) or, failing that, by name.
    fn source_files(&self, a: &Json) -> Result<Vec<usize>> {
        let raw = a["source"]["path"]
            .as_str()
            .or_else(|| a["source"]["name"].as_str())
            .ok_or("source path")?;
        let files = &self.vm().program().mir().files;
        let mut found: Vec<usize> = files
            .iter()
            .filter(|(_, f)| paths_match(raw, &f.path))
            .map(|(id, _)| id.0 as usize)
            .collect();
        if found.is_empty()
            && let Some(r) = a["source"]["sourceReference"].as_u64()
            && r > 0
            && files.get(hidl_compiler::mir::Source((r - 1) as u32)).is_some()
        {
            found.push((r - 1) as usize);
        }
        Ok(found)
    }
    /// Lines with code in `file`, and for each bytecode entry the lines it
    /// covers, so a breakpoint can snap to the next statement of the same
    /// function.
    fn code_lines(&self, file: usize) -> (std::collections::BTreeSet<usize>, Vec<std::collections::BTreeSet<usize>>) {
        let mut all = std::collections::BTreeSet::new();
        let mut entries = vec![];
        for entry in self.vm().program().bytecode().iter() {
            let lines: std::collections::BTreeSet<usize> = entry
                .debug_info
                .iter()
                .filter(|site| site.file == file)
                .map(|site| self.lines[file].partition_point(|&b| b <= site.span.start))
                .collect();
            if !lines.is_empty() {
                all.extend(lines.iter().copied());
                entries.push(lines);
            }
        }
        (all, entries)
    }
    /// The executable line a breakpoint on `line` binds to: the line itself,
    /// else the next code line of the innermost function containing it,
    /// else the next code line in the file.
    fn snap(line: usize, all: &std::collections::BTreeSet<usize>, entries: &[std::collections::BTreeSet<usize>]) -> Option<usize> {
        if all.contains(&line) {
            return Some(line);
        }
        let inner = entries
            .iter()
            .filter(|l| l.first().is_some_and(|&a| a <= line) && l.last().is_some_and(|&b| b >= line))
            .min_by_key(|l| l.last().unwrap() - l.first().unwrap());
        match inner {
            Some(lines) => lines.range(line..).next().copied(),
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
        let [file] = files[..] else {
            let message = if files.is_empty() {
                "This file is not part of the program being debugged"
            } else {
                "Ambiguous source: more than one program file has this name"
            };
            let reported: Vec<Json> = requested
                .iter()
                .map(|req| json!({"id":take_id(self),"line":req["line"],"verified":false,"message":message}))
                .collect();
            return Ok(json!({"breakpoints":reported}));
        };
        let (all, entries) = self.code_lines(file);
        let mut list = vec![];
        let mut reported = vec![];
        for req in &requested {
            let id = take_id(self);
            let line = number(req, "line")?;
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
                        hits: 0,
                        count,
                        condition,
                        log,
                    })
                }
            }
            reported.push(body);
        }
        self.breaks.insert(file, list);
        Ok(json!({"breakpoints":reported}))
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
                self.begin_entry(match self.target.entry {
                    Some(id) => history::Call::Function(id, self.target.args.clone()),
                    None => history::Call::Initialize,
                });
                self.target.vm.debug_arm().map_err(|e| e.to_string())?;
                self.started = true;
                self.running = Some(if self.early {
                    Run::Entry
                } else {
                    Run::Continue
                });
                let result = match self.target.entry {
                    Some(id) => self.target.vm.call(id, &self.target.args),
                    None => self.target.vm.initialize(),
                };
                self.boundary(result);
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
            "setExceptionBreakpoints" => Ok(json!({})),
            "setFunctionBreakpoints" => Ok(json!({"breakpoints":a["breakpoints"].as_array().map_or(vec![], |l| l.iter().map(|_| json!({"verified":false,"message":"function breakpoints are not supported; use a line breakpoint"})).collect::<Vec<_>>())})),
            "pause" if self.running.is_some() => {
                self.stop("pause", json!({}));
                Ok(json!({}))
            }
            "hidl/timeline" if self.started && !self.ended => {
                self.harvest_workers();
                self.timeline_request(a)
            }
            "hidl/heatmap" | "hidl/executionCounts" if self.started => {
                self.harvest_workers();
                self.heatmap_request(a)
            }
            "hidl/functionCosts" if self.started => {
                self.harvest_workers();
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
                || self.running.is_some()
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
                self.running = Some(match cmd {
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
                let result = match self.target.vm.patch_value(v) {
                    Ok(v) => Ok(v),
                    Err(crate::ActionError::Execution(e)) => Err(e),
                    Err(e) => return Err(format!("the value cannot replace the faulting result: {e:?}")),
                };
                // Re-executing from the origin would not apply the patch.
                self.mark("patch", a["expression"].as_str().unwrap_or_default().to_owned());
                self.forked = true;
                self.running = Some(Run::Continue);
                self.boundary(result);
                Ok(json!({}))
            }
            _ => self.inspect(cmd, a),
        }
    }
}
/// The `initialize` response body.
pub(super) fn capabilities() -> Json {
    json!({
        "supportsConfigurationDoneRequest":true,"supportsConditionalBreakpoints":true,
        "supportsHitConditionalBreakpoints":true,"supportsLogPoints":true,
        "supportsDataBreakpoints":true,"supportsEvaluateForHovers":true,
        "supportsExceptionInfoRequest":true,"supportsTerminateRequest":true,
        "supportsStepBack":true,"supportsSetVariable":true,
        "supportsBreakpointLocationsRequest":true,
        "exceptionBreakpointFilters":[]
    })
}
fn normalize_dap_path(raw: &str) -> String {
    let trimmed = launch::program_path(raw, None).replace('\\', "/");
    let trimmed = trimmed.strip_prefix("./").unwrap_or(&trimmed).to_owned();
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed
    }
}

pub(super) fn paths_match(query: &str, file_path: &str) -> bool {
    let q = normalize_dap_path(query);
    let f = normalize_dap_path(file_path);
    q == f || q.ends_with(&format!("/{f}")) || f.ends_with(&format!("/{q}"))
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
